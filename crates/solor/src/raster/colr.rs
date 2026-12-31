//! OpenType COLRv0 and COLRv1 color glyph rasterization into premultiplied RGBA8.

use super::glyphs::{GlyphContent, GlyphMask};
use read_fonts::TableProvider as _;
use skrifa::{
    FontRef, GlyphId, MetadataProvider as _,
    color::{
        Brush, Color, ColorGlyph, ColorGlyphCollection, ColorPainter, ColorPalettes, ColorStop,
        CompositeMode, Extend, Transform as ColrTransform,
    },
    instance::{Location, LocationRef, Size},
    outline::{DrawSettings, OutlineGlyphCollection, OutlinePen},
};
use std::io::{Error, Result};
use tiny_skia::{
    BlendMode, Color as SkiaColor, FillRule, GradientStop, LinearGradient, Mask, Paint, Path,
    PathBuilder, Pixmap, PixmapPaint, Point as SkiaPoint, RadialGradient, Rect as SkiaRect, Shader,
    SpreadMode, SweepGradient, Transform as SkiaTransform,
};

const MAX_COLOR_GLYPH_SIDE: u32 = 4096;
const FOREGROUND_PALETTE_INDEX: u16 = 0xFFFF;
const FALLBACK_FOREGROUND: Color = Color {
    blue: 0,
    green: 0,
    red: 0,
    alpha: 255,
};

/// Per-run OpenType COLR/CPAL state, instantiated only for faces with a `COLR` table.
pub(super) struct ColrFace<'a> {
    color_glyphs: ColorGlyphCollection<'a>,
    palettes: ColorPalettes<'a>,
    outlines: OutlineGlyphCollection<'a>,
    location: Location,
    upem: u16,
}

impl<'a> ColrFace<'a> {
    pub(super) fn new(data: &'a [u8], index: u32, weight: u16) -> Option<Self> {
        let font = FontRef::from_index(data, index).ok()?;
        // Fast path: skip faces without a COLR table.
        font.colr().ok()?;
        let upem = font.head().ok()?.units_per_em();
        if upem == 0 {
            return None;
        }
        let location = if font.axes().is_empty() {
            Location::default()
        } else {
            font.axes().location([("wght", f32::from(weight))])
        };
        let color_glyphs = font.color_glyphs();
        let palettes = font.color_palettes();
        let outlines = font.outline_glyphs();
        Some(Self {
            color_glyphs,
            palettes,
            outlines,
            location,
            upem,
        })
    }

    /// Attempts to rasterize `glyph_id` from the `COLR` table into `mask` as premultiplied RGBA8.
    ///
    /// Returns `Ok(true)` when the glyph is defined in `COLR` (even if its painted area is empty),
    /// and `Ok(false)` when the glyph has no `COLR` definition and should fall back to outlines/bitmaps.
    pub(super) fn rasterize(
        &self,
        glyph_id: u16,
        device_em: f32,
        y_phase_px: f32,
        mask: &mut GlyphMask,
    ) -> Result<bool> {
        let Some(color_glyph) = self.color_glyphs.get(GlyphId::from(glyph_id)) else {
            return Ok(false);
        };
        if !device_em.is_finite() || device_em <= 0.0 {
            mask.clear();
            return Ok(true);
        }

        let location = LocationRef::from(&self.location);
        let scale = device_em / f32::from(self.upem);
        let Some((x_min, y_min, x_max, y_max)) =
            self.scaled_bounds(&color_glyph, location, device_em, scale)
        else {
            mask.clear();
            return Ok(true);
        };

        let screen_left = x_min.floor() as i32;
        let screen_right = x_max.ceil() as i32;
        let screen_top = (-y_max + y_phase_px).floor() as i32;
        let screen_bottom = (-y_min + y_phase_px).ceil() as i32;
        let width = u32::try_from(screen_right.saturating_sub(screen_left)).unwrap_or(0);
        let height = u32::try_from(screen_bottom.saturating_sub(screen_top)).unwrap_or(0);
        if width == 0 || height == 0 {
            mask.clear();
            return Ok(true);
        }
        if width > MAX_COLOR_GLYPH_SIDE || height > MAX_COLOR_GLYPH_SIDE {
            return Err(Error::other("color glyph dimensions exceed limit"));
        }

        let Some(pixmap) = Pixmap::new(width, height) else {
            return Err(Error::other("color glyph pixmap allocation failed"));
        };

        // Map font coordinates (Y-up from baseline) to pixmap coordinates (Y-down from screen_top).
        let root_transform = SkiaTransform::from_row(
            scale,
            0.0,
            0.0,
            -scale,
            -(screen_left as f32),
            y_phase_px - (screen_top as f32),
        );

        let palette = self.palettes.get(0);
        let palette_colors = palette.as_ref().map_or(&[][..], |p| p.colors());

        let mut painter = SkiaColorPainter {
            outlines: &self.outlines,
            location,
            palette: palette_colors,
            transforms: vec![root_transform],
            clips: Vec::new(),
            layers: vec![pixmap],
            width,
            height,
        };

        if color_glyph.paint(location, &mut painter).is_err() {
            mask.clear();
            return Ok(true);
        }

        let final_pixmap = painter.finish();
        let data = final_pixmap.take();
        mask.content = GlyphContent::Color;
        mask.placement = zeno::Placement {
            left: screen_left,
            top: -screen_top,
            width,
            height,
        };
        mask.data = data;
        Ok(true)
    }

    fn scaled_bounds(
        &self,
        color_glyph: &ColorGlyph<'_>,
        location: LocationRef<'_>,
        device_em: f32,
        scale: f32,
    ) -> Option<(f32, f32, f32, f32)> {
        if let Some(bb) = color_glyph.bounding_box(location, Size::new(device_em)) {
            if bb.x_min.is_finite()
                && bb.y_min.is_finite()
                && bb.x_max.is_finite()
                && bb.y_max.is_finite()
                && bb.x_max > bb.x_min
                && bb.y_max > bb.y_min
            {
                return Some((bb.x_min, bb.y_min, bb.x_max, bb.y_max));
            }
            return None;
        }
        let mut bounds_painter = BoundsPainter {
            outlines: &self.outlines,
            location,
            transforms: vec![SkiaTransform::identity()],
            clip_bounds: Vec::new(),
            bounds: None,
        };
        color_glyph.paint(location, &mut bounds_painter).ok()?;
        let (x_min, y_min, x_max, y_max) = bounds_painter.bounds?;
        if x_max > x_min && y_max > y_min {
            Some((x_min * scale, y_min * scale, x_max * scale, y_max * scale))
        } else {
            None
        }
    }
}

struct SkiaPathPen(PathBuilder);

impl OutlinePen for SkiaPathPen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(x, y);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(x, y);
    }

    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        self.0.quad_to(cx0, cy0, x, y);
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.0.cubic_to(cx0, cy0, cx1, cy1, x, y);
    }

    fn close(&mut self) {
        self.0.close();
    }
}

fn outline_path(
    outlines: &OutlineGlyphCollection<'_>,
    location: LocationRef<'_>,
    glyph_id: GlyphId,
) -> Option<Path> {
    let glyph = outlines.get(glyph_id)?;
    let mut pen = SkiaPathPen(PathBuilder::new());
    glyph
        .draw(DrawSettings::unhinted(Size::unscaled(), location), &mut pen)
        .ok()?;
    pen.0.finish()
}

fn to_skia_transform(t: ColrTransform) -> SkiaTransform {
    SkiaTransform::from_row(t.xx, t.yx, t.xy, t.yy, t.dx, t.dy)
}

fn transform_rect_bounds(
    transform: SkiaTransform,
    x_min: f32,
    y_min: f32,
    x_max: f32,
    y_max: f32,
) -> Option<(f32, f32, f32, f32)> {
    let mut corners = [
        SkiaPoint::from_xy(x_min, y_min),
        SkiaPoint::from_xy(x_max, y_min),
        SkiaPoint::from_xy(x_min, y_max),
        SkiaPoint::from_xy(x_max, y_max),
    ];
    transform.map_points(&mut corners);
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for p in corners {
        if !p.x.is_finite() || !p.y.is_finite() {
            return None;
        }
        min_x = min_x.min(p.x);
        min_y = min_y.min(p.y);
        max_x = max_x.max(p.x);
        max_y = max_y.max(p.y);
    }
    (max_x > min_x && max_y > min_y).then_some((min_x, min_y, max_x, max_y))
}

fn intersect_bounds(
    a: (f32, f32, f32, f32),
    b: (f32, f32, f32, f32),
) -> Option<(f32, f32, f32, f32)> {
    let x_min = a.0.max(b.0);
    let y_min = a.1.max(b.1);
    let x_max = a.2.min(b.2);
    let y_max = a.3.min(b.3);
    (x_max > x_min && y_max > y_min).then_some((x_min, y_min, x_max, y_max))
}

fn union_bounds(acc: &mut Option<(f32, f32, f32, f32)>, rect: (f32, f32, f32, f32)) {
    *acc = Some(match *acc {
        Some(cur) => (
            cur.0.min(rect.0),
            cur.1.min(rect.1),
            cur.2.max(rect.2),
            cur.3.max(rect.3),
        ),
        None => rect,
    });
}

/// Lightweight pass that computes font-unit bounds for COLRv0 glyphs and COLRv1 glyphs without ClipList.
struct BoundsPainter<'a> {
    outlines: &'a OutlineGlyphCollection<'a>,
    location: LocationRef<'a>,
    transforms: Vec<SkiaTransform>,
    clip_bounds: Vec<Option<(f32, f32, f32, f32)>>,
    bounds: Option<(f32, f32, f32, f32)>,
}

impl BoundsPainter<'_> {
    fn current_transform(&self) -> SkiaTransform {
        self.transforms
            .last()
            .copied()
            .unwrap_or_else(SkiaTransform::identity)
    }

    fn glyph_bounds(&self, glyph_id: GlyphId) -> Option<(f32, f32, f32, f32)> {
        let path = outline_path(self.outlines, self.location, glyph_id)?;
        let transformed = path.transform(self.current_transform())?;
        let r = transformed.bounds();
        (r.right() > r.left() && r.bottom() > r.top()).then_some((
            r.left(),
            r.top(),
            r.right(),
            r.bottom(),
        ))
    }

    fn record_rect(&mut self, rect: (f32, f32, f32, f32)) {
        let clipped = match self.clip_bounds.last() {
            Some(Some(clip)) => intersect_bounds(rect, *clip),
            Some(None) => None,
            None => Some(rect),
        };
        if let Some(r) = clipped {
            union_bounds(&mut self.bounds, r);
        }
    }
}

impl ColorPainter for BoundsPainter<'_> {
    fn push_transform(&mut self, transform: ColrTransform) {
        let next = self
            .current_transform()
            .pre_concat(to_skia_transform(transform));
        self.transforms.push(next);
    }

    fn pop_transform(&mut self) {
        if self.transforms.len() > 1 {
            self.transforms.pop();
        }
    }

    fn push_clip_glyph(&mut self, glyph_id: GlyphId) {
        let next = self
            .glyph_bounds(glyph_id)
            .and_then(|r| match self.clip_bounds.last() {
                Some(Some(prev)) => intersect_bounds(*prev, r),
                Some(None) => None,
                None => Some(r),
            });
        self.clip_bounds.push(next);
    }

    fn push_clip_box(&mut self, clip_box: read_fonts::types::BoundingBox<f32>) {
        let next = transform_rect_bounds(
            self.current_transform(),
            clip_box.x_min,
            clip_box.y_min,
            clip_box.x_max,
            clip_box.y_max,
        )
        .and_then(|r| match self.clip_bounds.last() {
            Some(Some(prev)) => intersect_bounds(*prev, r),
            Some(None) => None,
            None => Some(r),
        });
        self.clip_bounds.push(next);
    }

    fn pop_clip(&mut self) {
        self.clip_bounds.pop();
    }

    fn fill(&mut self, _brush: Brush<'_>) {
        if let Some(Some(clip)) = self.clip_bounds.last().copied() {
            union_bounds(&mut self.bounds, clip);
        }
    }

    fn fill_glyph(
        &mut self,
        glyph_id: GlyphId,
        _brush_transform: Option<ColrTransform>,
        _brush: Brush<'_>,
    ) {
        if let Some(r) = self.glyph_bounds(glyph_id) {
            self.record_rect(r);
        }
    }

    fn push_layer(&mut self, _composite_mode: CompositeMode) {}
}

struct SkiaColorPainter<'a> {
    outlines: &'a OutlineGlyphCollection<'a>,
    location: LocationRef<'a>,
    palette: &'a [Color],
    transforms: Vec<SkiaTransform>,
    clips: Vec<Mask>,
    layers: Vec<Pixmap>,
    width: u32,
    height: u32,
}

impl SkiaColorPainter<'_> {
    fn current_transform(&self) -> SkiaTransform {
        self.transforms
            .last()
            .copied()
            .unwrap_or_else(SkiaTransform::identity)
    }

    fn push_clip_path(&mut self, path: Option<Path>) {
        let Some(mut mask) = self
            .clips
            .last()
            .cloned()
            .or_else(|| Mask::new(self.width, self.height))
        else {
            return;
        };
        let Some(path) = path.and_then(|p| p.transform(self.current_transform())) else {
            mask.clear();
            self.clips.push(mask);
            return;
        };
        if self.clips.is_empty() {
            mask.fill_path(&path, FillRule::Winding, true, SkiaTransform::identity());
        } else {
            mask.intersect_path(&path, FillRule::Winding, true, SkiaTransform::identity());
        }
        self.clips.push(mask);
    }

    fn resolve_color(&self, palette_index: u16, alpha: f32) -> SkiaColor {
        let color = if palette_index == FOREGROUND_PALETTE_INDEX {
            FALLBACK_FOREGROUND
        } else {
            self.palette
                .get(usize::from(palette_index))
                .copied()
                .unwrap_or(FALLBACK_FOREGROUND)
        };
        let a = (f32::from(color.alpha) / 255.0 * alpha).clamp(0.0, 1.0);
        SkiaColor::from_rgba(
            f32::from(color.red) / 255.0,
            f32::from(color.green) / 255.0,
            f32::from(color.blue) / 255.0,
            a,
        )
        .unwrap_or(SkiaColor::TRANSPARENT)
    }

    fn resolve_stops(&self, stops: &[ColorStop]) -> Vec<(f32, SkiaColor)> {
        stops
            .iter()
            .map(|stop| {
                (
                    stop.offset.clamp(0.0, 1.0),
                    self.resolve_color(stop.palette_index, stop.alpha),
                )
            })
            .collect()
    }

    fn build_shader(
        &self,
        brush: Brush<'_>,
        shader_transform: SkiaTransform,
    ) -> Option<Shader<'static>> {
        let to_skia_stops = |stops: Vec<(f32, SkiaColor)>| -> Vec<GradientStop> {
            stops
                .into_iter()
                .map(|(pos, color)| GradientStop::new(pos, color))
                .collect()
        };
        match brush {
            Brush::Solid {
                palette_index,
                alpha,
            } => Some(Shader::SolidColor(self.resolve_color(palette_index, alpha))),
            Brush::LinearGradient {
                p0,
                p1,
                color_stops,
                extend,
            } => {
                let stops = to_skia_stops(self.resolve_stops(color_stops));
                LinearGradient::new(
                    SkiaPoint::from_xy(p0.x, p0.y),
                    SkiaPoint::from_xy(p1.x, p1.y),
                    stops,
                    map_extend(extend),
                    shader_transform,
                )
            }
            Brush::RadialGradient {
                c0,
                r0,
                c1,
                r1,
                color_stops,
                extend,
            } => {
                let mut stops = self.resolve_stops(color_stops);
                let (c0, r0, c1, r1) = truncate_negative_radii(c0, r0, c1, r1, &mut stops)?;
                RadialGradient::new(
                    SkiaPoint::from_xy(c0.x, c0.y),
                    r0,
                    SkiaPoint::from_xy(c1.x, c1.y),
                    r1,
                    to_skia_stops(stops),
                    map_extend(extend),
                    shader_transform,
                )
            }
            Brush::SweepGradient {
                c0,
                mut start_angle,
                end_angle,
                color_stops,
                extend,
            } => {
                let stops = to_skia_stops(self.resolve_stops(color_stops));
                // skrifa converts COLRv1 counter-clockwise Y-up angles into clockwise angles;
                // flip Y locally around c0 so tiny-skia's atan2 sweeps in the matching direction.
                let sweep_transform = shader_transform
                    .pre_translate(c0.x, c0.y)
                    .pre_scale(1.0, -1.0);
                // Work around tiny-skia 0.12 skipping ApplyConcentricScaleBias when start_angle == 0
                // and end_angle != 360 (`scale != 1.0 && bias != 0.0`).
                if start_angle == 0.0 && (end_angle - 360.0).abs() > 1e-4 {
                    start_angle = 1e-4_f32.min(end_angle * 0.5);
                }
                SweepGradient::new(
                    SkiaPoint::zero(),
                    start_angle,
                    end_angle,
                    stops,
                    map_extend(extend),
                    sweep_transform,
                )
            }
        }
    }

    fn finish(mut self) -> Pixmap {
        while self.layers.len() > 1 {
            self.pop_layer_with_mode(CompositeMode::SrcOver);
        }
        self.layers.pop().expect("root color glyph pixmap")
    }
}

impl ColorPainter for SkiaColorPainter<'_> {
    fn push_transform(&mut self, transform: ColrTransform) {
        let next = self
            .current_transform()
            .pre_concat(to_skia_transform(transform));
        self.transforms.push(next);
    }

    fn pop_transform(&mut self) {
        if self.transforms.len() > 1 {
            self.transforms.pop();
        }
    }

    fn push_clip_glyph(&mut self, glyph_id: GlyphId) {
        let path = outline_path(self.outlines, self.location, glyph_id);
        self.push_clip_path(path);
    }

    fn push_clip_box(&mut self, clip_box: read_fonts::types::BoundingBox<f32>) {
        let path = SkiaRect::from_ltrb(
            clip_box.x_min,
            clip_box.y_min,
            clip_box.x_max,
            clip_box.y_max,
        )
        .map(PathBuilder::from_rect);
        self.push_clip_path(path);
    }

    fn pop_clip(&mut self) {
        self.clips.pop();
    }

    fn fill(&mut self, brush: Brush<'_>) {
        let Some(shader) = self.build_shader(brush, self.current_transform()) else {
            return;
        };
        let Some(rect) = SkiaRect::from_xywh(0.0, 0.0, self.width as f32, self.height as f32)
        else {
            return;
        };
        let paint = Paint {
            shader,
            anti_alias: true,
            ..Paint::default()
        };
        let clip = self.clips.last();
        if let Some(pixmap) = self.layers.last_mut() {
            pixmap.fill_rect(rect, &paint, SkiaTransform::identity(), clip);
        }
    }

    fn fill_glyph(
        &mut self,
        glyph_id: GlyphId,
        brush_transform: Option<ColrTransform>,
        brush: Brush<'_>,
    ) {
        let Some(path) = outline_path(self.outlines, self.location, glyph_id)
            .and_then(|p| p.transform(self.current_transform()))
        else {
            return;
        };
        let shader_transform = match brush_transform {
            Some(bt) => self.current_transform().pre_concat(to_skia_transform(bt)),
            None => self.current_transform(),
        };
        let Some(shader) = self.build_shader(brush, shader_transform) else {
            return;
        };
        let paint = Paint {
            shader,
            anti_alias: true,
            ..Paint::default()
        };
        let clip = self.clips.last();
        if let Some(pixmap) = self.layers.last_mut() {
            pixmap.fill_path(
                &path,
                &paint,
                FillRule::Winding,
                SkiaTransform::identity(),
                clip,
            );
        }
    }

    fn push_layer(&mut self, _composite_mode: CompositeMode) {
        if let Some(pixmap) = Pixmap::new(self.width, self.height) {
            self.layers.push(pixmap);
        }
    }

    fn pop_layer_with_mode(&mut self, composite_mode: CompositeMode) {
        if self.layers.len() <= 1 {
            return;
        }
        let Some(top) = self.layers.pop() else {
            return;
        };
        let paint = PixmapPaint {
            opacity: 1.0,
            blend_mode: map_composite_mode(composite_mode),
            quality: tiny_skia::FilterQuality::Nearest,
        };
        let clip = self.clips.last();
        if let Some(dst) = self.layers.last_mut() {
            dst.draw_pixmap(0, 0, top.as_ref(), &paint, SkiaTransform::identity(), clip);
        }
    }
}

fn map_extend(extend: Extend) -> SpreadMode {
    match extend {
        Extend::Pad => SpreadMode::Pad,
        Extend::Repeat => SpreadMode::Repeat,
        Extend::Reflect => SpreadMode::Reflect,
        _ => SpreadMode::Pad,
    }
}

fn map_composite_mode(mode: CompositeMode) -> BlendMode {
    match mode {
        CompositeMode::Clear => BlendMode::Clear,
        CompositeMode::Src => BlendMode::Source,
        CompositeMode::Dest => BlendMode::Destination,
        CompositeMode::SrcOver => BlendMode::SourceOver,
        CompositeMode::DestOver => BlendMode::DestinationOver,
        CompositeMode::SrcIn => BlendMode::SourceIn,
        CompositeMode::DestIn => BlendMode::DestinationIn,
        CompositeMode::SrcOut => BlendMode::SourceOut,
        CompositeMode::DestOut => BlendMode::DestinationOut,
        CompositeMode::SrcAtop => BlendMode::SourceAtop,
        CompositeMode::DestAtop => BlendMode::DestinationAtop,
        CompositeMode::Xor => BlendMode::Xor,
        CompositeMode::Plus => BlendMode::Plus,
        CompositeMode::Screen => BlendMode::Screen,
        CompositeMode::Overlay => BlendMode::Overlay,
        CompositeMode::Darken => BlendMode::Darken,
        CompositeMode::Lighten => BlendMode::Lighten,
        CompositeMode::ColorDodge => BlendMode::ColorDodge,
        CompositeMode::ColorBurn => BlendMode::ColorBurn,
        CompositeMode::HardLight => BlendMode::HardLight,
        CompositeMode::SoftLight => BlendMode::SoftLight,
        CompositeMode::Difference => BlendMode::Difference,
        CompositeMode::Exclusion => BlendMode::Exclusion,
        CompositeMode::Multiply => BlendMode::Multiply,
        CompositeMode::HslHue => BlendMode::Hue,
        CompositeMode::HslSaturation => BlendMode::Saturation,
        CompositeMode::HslColor => BlendMode::Color,
        CompositeMode::HslLuminosity => BlendMode::Luminosity,
        _ => BlendMode::SourceOver,
    }
}

/// Truncates a normalized radial gradient color line when either endpoint radius is negative.
fn truncate_negative_radii(
    c0: read_fonts::types::Point<f32>,
    r0: f32,
    c1: read_fonts::types::Point<f32>,
    r1: f32,
    stops: &mut Vec<(f32, SkiaColor)>,
) -> Option<(
    read_fonts::types::Point<f32>,
    f32,
    read_fonts::types::Point<f32>,
    f32,
)> {
    if r0 >= 0.0 && r1 >= 0.0 {
        return Some((c0, r0, c1, r1));
    }
    if r0 < 0.0 && r1 < 0.0 {
        return None;
    }
    let dr = r1 - r0;
    if dr == 0.0 || !dr.is_finite() {
        return None;
    }
    let t_zero = (-r0 / dr).clamp(0.0, 1.0);
    let c_zero =
        read_fonts::types::Point::new(c0.x + (c1.x - c0.x) * t_zero, c0.y + (c1.y - c0.y) * t_zero);
    let zero_color = sample_stops(stops, t_zero)?;

    if r0 < 0.0 {
        let span = 1.0 - t_zero;
        if span <= 0.0 {
            return None;
        }
        let mut trimmed = Vec::with_capacity(stops.len() + 1);
        trimmed.push((0.0, zero_color));
        for &(pos, color) in stops.iter() {
            if pos > t_zero {
                trimmed.push((((pos - t_zero) / span).clamp(0.0, 1.0), color));
            }
        }
        *stops = trimmed;
        Some((c_zero, 0.0, c1, r1))
    } else {
        let span = t_zero;
        if span <= 0.0 {
            return None;
        }
        let mut trimmed = Vec::with_capacity(stops.len() + 1);
        for &(pos, color) in stops.iter() {
            if pos < t_zero {
                trimmed.push(((pos / span).clamp(0.0, 1.0), color));
            }
        }
        trimmed.push((1.0, zero_color));
        *stops = trimmed;
        Some((c0, r0, c_zero, 0.0))
    }
}

fn sample_stops(stops: &[(f32, SkiaColor)], t: f32) -> Option<SkiaColor> {
    let &(first_pos, first_color) = stops.first()?;
    if t <= first_pos {
        return Some(first_color);
    }
    for pair in stops.windows(2) {
        let (pa, ca) = pair[0];
        let (pb, cb) = pair[1];
        if t <= pb {
            let span = pb - pa;
            let frac = if span > 0.0 {
                ((t - pa) / span).clamp(0.0, 1.0)
            } else {
                1.0
            };
            return SkiaColor::from_rgba(
                ca.red() + (cb.red() - ca.red()) * frac,
                ca.green() + (cb.green() - ca.green()) * frac,
                ca.blue() + (cb.blue() - ca.blue()) * frac,
                ca.alpha() + (cb.alpha() - ca.alpha()) * frac,
            );
        }
    }
    stops.last().map(|&(_, color)| color)
}
