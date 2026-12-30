use super::{Kind, Paint, Path};
use kurbo::{CubicBez, ParamCurve, Point, QuadBez};
use solor::{
    FillRule, Ink, Rgba, SvgAsset,
    layout::Origin,
    px,
    raster::{Clip, DeviceSize, RasterScale},
};
use std::rc::Rc;
use usvg::{
    Node, PaintOrder, Transform,
    tiny_skia_path::{self, PathSegment, PathStroker},
};

impl super::Renderer {
    pub(crate) fn record_svg(
        &self,
        asset: &SvgAsset,
        ink: Option<&Ink>,
        [x, y, width, height]: [f64; 4],
        (visible, size): (Clip, DeviceSize),
        quads: &mut Vec<[[f32; 4]; 6]>,
        edges: &mut Vec<[[f32; 4]; 2]>,
    ) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        let interactive = self.window_previews && self.svg_cache_pixels(ink.is_some()) > 0;
        #[cfg(not(target_arch = "wasm32"))]
        if interactive && self.pipelines.preparing_path() {
            return false;
        }
        // Translucent tints must be applied once to the combined silhouette.
        let tint = match ink {
            None => None,
            Some(Ink::Solid(c)) if c.alpha == 255 => Some(*c),
            _ => return false,
        };
        let tree = asset.tree();
        let transform = Transform::from_row(
            (width / f64::from(tree.size().width())) as f32,
            0.,
            0.,
            (height / f64::from(tree.size().height())) as f32,
            x as f32,
            y as f32,
        );
        let start = (quads.len(), edges.len());
        let mut preview = Preview {
            transform,
            tint,
            visible,
            size,
            quads,
            edges,
            // Bound subdivision memory separately from the area covered by overlapping paths.
            remaining_items: 32 * 1024,
            // Outlining dense linework can cost more than reusing a raster preview.
            remaining_stroke_segments: 96,
            remaining_edge_samples: 32.
                * (visible.right - visible.left) as f64
                * (visible.bottom - visible.top) as f64,
        };
        let complete = preview.group(tree.root()).is_some();
        #[cfg(not(target_arch = "wasm32"))]
        let complete = if interactive
            && (preview.remaining_items == 0
                || preview.remaining_stroke_segments < 0
                || preview.remaining_edge_samples < 0.
                || (complete && preview.quads.len() > start.0))
        {
            // A dense image can become a few visible paths as the user zooms in.
            self.pipelines.prepare_path(&self.device) && complete
        } else {
            complete
        };
        if !complete {
            quads.truncate(start.0);
            edges.truncate(start.1);
        }
        complete
    }
}

struct Preview<'a> {
    transform: Transform,
    tint: Option<Rgba>,
    visible: Clip,
    size: DeviceSize,
    quads: &'a mut Vec<[[f32; 4]; 6]>,
    edges: &'a mut Vec<[[f32; 4]; 2]>,
    remaining_items: usize,
    remaining_stroke_segments: isize,
    remaining_edge_samples: f64,
}

impl Preview<'_> {
    fn group(&mut self, group: &usvg::Group) -> Option<()> {
        let isolated = group.should_isolate();
        let start = self.quads.len();
        for node in group.children() {
            match node {
                Node::Group(child) => self.group(child)?,
                Node::Path(path) if !path.is_visible() => continue,
                Node::Path(path) => self.path(path)?,
                _ => return None,
            }
            // Widely separated children may surround the viewport without painting it.
            // Any visible paint in an isolated group needs the full SVG compositor.
            if isolated && self.quads.len() != start {
                return None;
            }
        }
        Some(())
    }

    fn path(&mut self, path: &usvg::Path) -> Option<()> {
        let transform = self.transform.pre_concat(path.abs_transform());
        let b = path.stroke_bounding_box().transform(transform)?;
        let clip = self.visible.intersect(Clip {
            left: b.left().floor() as i64,
            top: b.top().floor() as i64,
            right: b.right().ceil() as i64,
            bottom: b.bottom().ceil() as i64,
        });
        if clip.empty() {
            return Some(());
        }
        if !path.rendering_mode().use_shape_antialiasing() {
            return None;
        }
        if path.paint_order() == PaintOrder::StrokeAndFill {
            self.stroke(path, transform, clip)?;
        }
        if let Some(fill) = path.fill() {
            let rule = match fill.rule() {
                usvg::FillRule::NonZero => FillRule::NonZero,
                usvg::FillRule::EvenOdd => FillRule::EvenOdd,
            };
            self.paint(
                path.data(),
                transform,
                clip,
                fill.paint(),
                fill.opacity(),
                rule,
            )?;
        }
        if path.paint_order() == PaintOrder::FillAndStroke {
            self.stroke(path, transform, clip)?;
        }
        Some(())
    }

    fn stroke(&mut self, path: &usvg::Path, transform: Transform, clip: Clip) -> Option<()> {
        let Some(stroke) = path.stroke() else {
            return Some(());
        };
        if stroke.dasharray().is_some() {
            return None;
        }
        self.remaining_stroke_segments -= path.data().len() as isize;
        if self.remaining_stroke_segments < 0 {
            return None;
        }
        // Build the outline before applying the SVG transform so skew and nonuniform
        // scaling also affect the pen, caps and joins.
        let scale = PathStroker::compute_resolution_scale(&transform);
        let outline = path.data().stroke(&stroke.to_tiny_skia(), scale)?;
        self.paint(
            &outline,
            transform,
            clip,
            stroke.paint(),
            stroke.opacity(),
            FillRule::NonZero,
        )
    }

    fn paint(
        &mut self,
        path: &tiny_skia_path::Path,
        transform: Transform,
        clip: Clip,
        paint: &usvg::Paint,
        opacity: usvg::Opacity,
        rule: FillRule,
    ) -> Option<()> {
        let contours = contours(path, transform, clip, &mut self.remaining_items)?;
        let first = self.quads.len();
        let paint = match paint {
            usvg::Paint::Color(c) => Paint::Solid(self.color(*c, opacity)),
            _ => Paint::SvgGradient(self.gradient(paint, opacity, transform)?),
        };
        Path {
            origin: Origin::default(),
            contours: &contours,
            clip: None,
            paint,
            kind: Kind::Fill(rule),
        }
        .record_clipped(clip, self.size, RasterScale::ONE, self.quads, self.edges)
        .ok()?;
        // The fragment shader scans each strip's edge list at every covered pixel.
        for quad in &self.quads[first..] {
            self.remaining_edge_samples -= f64::from(quad[0][2] * quad[0][3] * quad[5][1].max(1.));
        }
        (self.remaining_edge_samples >= 0.).then_some(())
    }

    fn color(&self, c: usvg::Color, opacity: usvg::Opacity) -> Rgba {
        Rgba {
            alpha: opacity.to_u8(),
            ..self.tint.unwrap_or(Rgba::new(c.red, c.green, c.blue, 255))
        }
    }

    fn gradient(
        &mut self,
        paint: &usvg::Paint,
        opacity: usvg::Opacity,
        path: Transform,
    ) -> Option<Gradient> {
        // Map device pixels back through the SVG paint transform before projecting
        // onto the gradient axis. Projecting the transformed endpoints loses skew.
        let (base, projection, kind): (&usvg::BaseGradient, _, _) = match paint {
            usvg::Paint::LinearGradient(g) => {
                let (dx, dy) = (g.x2() - g.x1(), g.y2() - g.y1());
                let len2 = dx * dx + dy * dy;
                let axis = Transform::from_row(dx / len2, 0., dy / len2, 0., 0., 0.)
                    .pre_translate(-g.x1(), -g.y1());
                (g, axis, -1.)
            }
            usvg::Paint::RadialGradient(g)
                if g.cx() == g.fx() && g.cy() == g.fy() && g.fr().get() == 0. =>
            {
                let scale = g.r().get().recip();
                let circle = Transform::from_scale(scale, scale).pre_translate(-g.cx(), -g.cy());
                (g, circle, -2.)
            }
            _ => return None,
        };
        let transform = projection.pre_concat(path.pre_concat(base.transform()).invert()?);
        let stops = base.stops();
        if !transform.is_finite() || stops.is_empty() {
            return None;
        }
        self.remaining_items = self.remaining_items.checked_sub(stops.len())?;
        let first = self.edges.len();
        for stop in stops {
            let color = self.color(stop.color(), stop.opacity() * opacity);
            self.edges
                .push([crate::rgba(color), [stop.offset().get(), 1., 0., 0.]]);
        }
        let spread = match base.spread_method() {
            usvg::SpreadMethod::Pad => 0.,
            usvg::SpreadMethod::Repeat => 1.,
            usvg::SpreadMethod::Reflect => 2.,
        };
        let index = self.edges.len();
        self.edges.push([
            [first as f32, stops.len() as f32, spread, 0.],
            [1., kind, 0., 0.],
        ]);
        Some(Gradient { transform, index })
    }
}

#[derive(Clone, Copy)]
pub(super) struct Gradient {
    pub transform: Transform,
    pub index: usize,
}

fn contours(
    path: &tiny_skia_path::Path,
    transform: Transform,
    clip: Clip,
    vertices: &mut usize,
) -> Option<Vec<Rc<[Origin]>>> {
    // Keep subpixel precision and bound the subdivision of each individual curve.
    let b = path.bounds().transform(transform)?;
    if [b.left(), b.top(), b.right(), b.bottom()]
        .iter()
        .any(|v| v.abs() >= (1 << 20) as f32)
    {
        return None;
    }
    let map = |mut p| {
        transform.map_point(&mut p);
        kurbo::Point::new(f64::from(p.x), f64::from(p.y))
    };
    let mut contours = Vec::new();
    let mut points = Vec::new();
    let mut from = Point::ZERO;
    for segment in path.segments() {
        let to = match segment {
            PathSegment::MoveTo(p) => {
                if !points.is_empty() {
                    contours.push(Rc::from(std::mem::take(&mut points)));
                }
                map(p)
            }
            PathSegment::LineTo(p) => map(p),
            PathSegment::QuadTo(c, p) => {
                let curve = QuadBez::new(from, map(c), map(p)).raise();
                flatten(curve, clip, &mut points, vertices)?;
                from = curve.p3;
                continue;
            }
            PathSegment::CubicTo(a, b, p) => {
                let curve = CubicBez::new(from, map(a), map(b), map(p));
                flatten(curve, clip, &mut points, vertices)?;
                from = curve.p3;
                continue;
            }
            PathSegment::Close => continue,
        };
        *vertices = vertices.checked_sub(1)?;
        points.push(origin(to));
        from = to;
    }
    contours.push(Rc::from(points));
    Some(contours)
}

fn origin(p: Point) -> Origin {
    Origin {
        x: px(p.x as f32),
        y: px(p.y as f32),
    }
}

fn flatten(
    curve: CubicBez,
    clip: Clip,
    points: &mut Vec<Origin>,
    vertices: &mut usize,
) -> Option<()> {
    let CubicBez { p0, p1, p2, p3 } = curve;
    let hull = [p0, p1, p2, p3];
    // Outside one clip edge, replacing the curve with its chord preserves winding.
    let outside = hull.iter().all(|p| p.x <= clip.left as f64)
        || hull.iter().all(|p| p.x >= clip.right as f64)
        || hull.iter().all(|p| p.y <= clip.top as f64)
        || hull.iter().all(|p| p.y >= clip.bottom as f64);
    let chord = p3 - p0;
    let d1 = (p1 - p0) * 3. - chord;
    let d2 = (p2 - p3) * 3. + chord;
    // The deviation from the chord is at most max(|d1|, |d2|) / 4.
    if outside || d1.hypot2().max(d2.hypot2()) <= (4. * 0.125_f64).powi(2) {
        *vertices = vertices.checked_sub(1)?;
        points.push(origin(p3));
        return Some(());
    }
    let (left, right) = curve.subdivide();
    flatten(left, clip, points, vertices)?;
    flatten(right, clip, points, vertices)
}
