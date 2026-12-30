mod svg;

pub(super) use svg::record_svg;

use super::{FrameImages, Material, Renderer, TextureSource, brush::Brush, effect};
use anyhow::{Result, ensure};
use solor::{
    ContentClip, Fill, FillRule, Ink, Rgba,
    layout::{Origin, Size},
    px,
    raster::{Clip, DeviceSize, RasterScale},
};
use std::rc::Rc;

enum Kind {
    Fill(FillRule),
    Stroke { width: f32, closed: bool },
}

enum Paint<'a> {
    Solid(Rgba),
    Brush(Brush<'a>),
    SvgGradient(svg::Gradient),
    Image(&'a solor::ImageFill),
    Shader(&'a solor::ShaderFill),
}

pub(super) struct Path<'a> {
    origin: Origin,
    contours: &'a [Rc<[Origin]>],
    clip: Option<&'a ContentClip>,
    paint: Paint<'a>,
    kind: Kind,
}

impl<'a> Path<'a> {
    pub(super) fn polygon(
        origin: Origin,
        contours: &'a [Rc<[Origin]>],
        clip: Option<&'a ContentClip>,
        fill: &'a Fill,
        rule: FillRule,
    ) -> Result<Self> {
        let paint = match fill {
            Fill::Solid(color) => Paint::Solid(*color),
            Fill::Shader(fill) => Paint::Shader(fill),
            Fill::Image(image) => Paint::Image(image),
            other => Paint::Brush(
                Brush::from_fill(other)
                    .ok_or_else(|| anyhow::anyhow!("unsupported polygon fill"))?,
            ),
        };
        Ok(Self {
            origin,
            contours,
            clip,
            paint,
            kind: Kind::Fill(rule),
        })
    }

    pub(super) fn stroke(
        origin: Origin,
        contours: &'a [Rc<[Origin]>],
        clip: Option<&'a ContentClip>,
        ink: &'a Ink,
        width: f32,
        closed: bool,
    ) -> Result<Self> {
        let paint = match ink {
            Ink::Solid(color) => Paint::Solid(*color),
            Ink::Gradient(gradient) => Paint::Brush(Brush::Gradient(gradient)),
            Ink::Shader(fill) => Paint::Shader(fill),
            _ => anyhow::bail!("unsupported polyline ink"),
        };
        Ok(Self {
            origin,
            contours,
            clip,
            paint,
            kind: Kind::Stroke { width, closed },
        })
    }

    pub(super) fn material(
        &self,
        renderer: &mut Renderer,
        images: &mut FrameImages,
    ) -> Result<Material> {
        Ok(match self.paint {
            Paint::Image(image) => {
                Material::ImagePath(images.index(TextureSource::Bitmap(image.asset().clone())))
            }
            Paint::Shader(fill) => {
                Material::Effect(renderer.effect_pipeline(&fill.shader, effect::Target::Path)?)
            }
            Paint::Solid(_) | Paint::Brush(_) | Paint::SvgGradient(_) => Material::Path,
        })
    }

    pub(super) fn record(
        &self,
        size: DeviceSize,
        scale: RasterScale,
        quads: &mut Vec<[[f32; 4]; 6]>,
        edges: &mut Vec<[[f32; 4]; 2]>,
    ) -> Result<()> {
        let mut clip = Clip::canvas(size);
        if let Some(c) = self.clip {
            if let Some(x) = &c.x {
                clip.left = clip.left.max(scale.edge(x.start.into()));
                clip.right = clip.right.min(scale.edge(x.end.into()));
            }
            if let Some(y) = &c.y {
                clip.top = clip.top.max(scale.edge(y.start.into()));
                clip.bottom = clip.bottom.min(scale.edge(y.end.into()));
            }
        }
        self.record_clipped(clip, size, scale, quads, edges)
    }

    fn record_clipped(
        &self,
        clip: Clip,
        size: DeviceSize,
        scale: RasterScale,
        quads: &mut Vec<[[f32; 4]; 6]>,
        edges: &mut Vec<[[f32; 4]; 2]>,
    ) -> Result<()> {
        if clip.empty() || matches!(self.paint, Paint::Solid(c) if c.alpha == 0) {
            return Ok(());
        }
        let (mode, radius, closed) = match self.kind {
            Kind::Fill(FillRule::EvenOdd) => (0., 0., true),
            Kind::Fill(FillRule::NonZero) => (1., 0., true),
            Kind::Stroke { width, closed } => (2., f64::from(width) * scale.0 * 0.5, closed),
        };
        let reach = if mode == 2. { radius + 0.5 } else { 0. };
        // Bin by device x so graph pixels scan only nearby edges. Limit duplication for long edges.
        let vertices: usize = self.contours.iter().map(|c| c.len()).sum();
        let width = (clip.right - clip.left) as usize;
        let strip_count = width.div_ceil(16).min((65536 / vertices.max(1)).max(1));
        let strip_width = width.div_ceil(strip_count) as i64;
        let mut strips: Vec<Strip> = (0..strip_count).map(|_| Strip::default()).collect();
        let device = |p: Origin| {
            [
                (f64::from(self.origin.x) + f64::from(p.x)) * scale.0,
                (f64::from(self.origin.y) + f64::from(p.y)) * scale.0,
            ]
        };
        for contour in self.contours {
            let Some(first) = contour.first() else {
                continue;
            };
            let mut a = device(*first);
            for &point in contour.iter().skip(1).chain(closed.then_some(first)) {
                let b = device(point);
                if mode == 2. || a != b {
                    let left = ((a[0].min(b[0]) - reach).floor() as i64).max(clip.left);
                    let right = ((a[0].max(b[0]) + reach).ceil() as i64).min(clip.right);
                    if left < right {
                        let start = ((left - clip.left) / strip_width) as usize;
                        let end = ((right - 1 - clip.left) / strip_width) as usize;
                        let edge = [a[0] as f32, a[1] as f32, b[0] as f32, b[1] as f32];
                        let (lo, hi) = (a[1].min(b[1]), a[1].max(b[1]));
                        // A diagonal may span the entire viewport, but only a few rows per strip.
                        let slope =
                            (reach == 0. && start < end).then(|| (b[1] - a[1]) / (b[0] - a[0]));
                        let mut x = clip.left + start as i64 * strip_width;
                        for strip in &mut strips[start..=end] {
                            strip.edges.push(edge);
                            let (top, bottom) = if let Some(slope) = slope {
                                let y = a[1] + (x as f64 - a[0]) * slope;
                                let next = y + strip_width as f64 * slope;
                                (lo.max(y.min(next)), hi.min(y.max(next)))
                            } else {
                                (lo - reach, hi + reach)
                            };
                            strip.top = strip.top.min(top.floor() as i64);
                            strip.bottom = strip.bottom.max(bottom.ceil() as i64);
                            x += strip_width;
                        }
                    }
                }
                a = b;
            }
        }
        let paint_box = match self.paint {
            Paint::Solid(_) => [0.; 4],
            Paint::SvgGradient(g) => [g.transform.tx, g.transform.ty, 0., 0.],
            _ => {
                if !strips
                    .iter()
                    .any(|s| s.top.max(clip.top) < s.bottom.min(clip.bottom))
                {
                    return Ok(());
                }
                let mut min = [f64::INFINITY; 2];
                let mut max = [f64::NEG_INFINITY; 2];
                for p in self.contours.iter().flat_map(|c| c.iter()) {
                    let [x, y] = device(*p);
                    min = [min[0].min(x), min[1].min(y)];
                    max = [max[0].max(x), max[1].max(y)];
                }
                if radius == 0. && (min[0] == max[0] || min[1] == max[1]) {
                    return Ok(());
                }
                [
                    (min[0] - radius) as f32,
                    (min[1] - radius) as f32,
                    ((max[0] - min[0] + 2. * radius) / scale.0) as f32,
                    ((max[1] - min[1] + 2. * radius) / scale.0) as f32,
                ]
            }
        };
        let (params, paint_arg) = match self.paint {
            Paint::Solid(c) => (super::rgba(c), 0.),
            Paint::SvgGradient(g) => {
                let t = g.transform;
                ([t.sx, t.kx, t.ky, t.sy], g.index as f32)
            }
            Paint::Brush(brush) => {
                let extent = Size {
                    width: px(paint_box[2]),
                    height: px(paint_box[3]),
                };
                let (color, ramp, kind) = brush.parameters(extent, scale, edges);
                let index = edges.len();
                edges.push([ramp, [scale.0 as f32, kind, 0., 0.]]);
                (color, index as f32)
            }
            Paint::Image(image) => {
                let extent = Size {
                    width: px(paint_box[2]),
                    height: px(paint_box[3]),
                };
                let Some(params) = super::images::ImageParams::new(image, extent)? else {
                    return Ok(());
                };
                let index = edges.len();
                edges.push([params.source, [scale.0 as f32, params.sampling, 0., 0.]]);
                (params.fit, index as f32)
            }
            Paint::Shader(fill) => (fill.params, scale.0 as f32),
        };
        for (i, mut strip) in strips.into_iter().enumerate() {
            let top = strip.top.max(clip.top);
            let bottom = strip.bottom.min(clip.bottom);
            if top >= bottom {
                continue;
            }
            let left = clip.left + i as i64 * strip_width;
            let right = (left + strip_width).min(clip.right);
            if let Kind::Fill(rule) = self.kind
                && let Some(winding) = strip.uniform_winding(left, top, right, bottom)
            {
                if winding == 0 || (rule == FillRule::EvenOdd && winding % 2 == 0) {
                    continue;
                }
                strip.edges.clear();
            }
            let base = edges.len();
            // The quad stores exact integer indices as f32.
            ensure!(
                base + strip.edges.len().div_ceil(2) < 1 << 24,
                "path edges exceed GPU address range"
            );
            for pair in strip.edges.chunks(2) {
                edges.push([pair[0], pair.get(1).copied().unwrap_or_default()]);
            }
            quads.push([
                [
                    left as f32,
                    top as f32,
                    (right - left) as f32,
                    (bottom - top) as f32,
                ],
                paint_box,
                [left as f32, top as f32, right as f32, bottom as f32],
                params,
                [size.width as f32, size.height as f32, 1., mode],
                [
                    base as f32,
                    strip.edges.len() as f32,
                    radius as f32,
                    paint_arg,
                ],
            ]);
        }
        Ok(())
    }
}

struct Strip {
    edges: Vec<[f32; 4]>,
    top: i64,
    bottom: i64,
}

impl Strip {
    fn uniform_winding(&self, left: i64, top: i64, right: i64, bottom: i64) -> Option<i32> {
        let mut winding = 0;
        for &[x, y, u, v] in &self.edges {
            if y.min(v) >= bottom as f32 {
                continue;
            }
            if x.min(u) > left as f32 || x.max(u) < right as f32 {
                return None;
            }
            if y.max(v) > top as f32 {
                let slope = (f64::from(v) - f64::from(y)) / (f64::from(u) - f64::from(x));
                let at = |t: i64| f64::from(y) + (t as f64 - f64::from(x)) * slope;
                let (a, b) = (at(left), at(right));
                if a.min(b) >= bottom as f64 {
                    continue;
                }
                if a.max(b) > top as f64 {
                    return None;
                }
            }
            winding += if x < u { 1 } else { -1 };
        }
        Some(winding)
    }
}

impl Default for Strip {
    fn default() -> Self {
        Self {
            edges: Vec::new(),
            top: i64::MAX,
            bottom: i64::MIN,
        }
    }
}
