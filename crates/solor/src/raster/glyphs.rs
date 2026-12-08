//! Device-pixel outline masks shared by text renderers.
use super::{Clip, RasterScale};
use crate::{layout::Origin, text::Paragraph};
use std::io::{Error, Result};
/// Grayscale outline coverage and its offset from the glyph baseline.
pub use swash::scale::image::{Content as GlyphContent, Image as GlyphMask};
use swash::{
    FontRef,
    scale::{ScaleContext, StrikeWith, outline::Outline},
};
use zeno::{Mask, Origin as MaskOrigin, Scratch, Vector};

/// Identity of a rasterized outline at one device size and baseline phase.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GlyphKey {
    /// Face identity, including its variation settings.
    pub face: u64,
    /// IEEE 754 bits of the device em size.
    pub size_bits: u32,
    /// Glyph index in the face.
    pub glyph: u16,
    /// Fraction of a device pixel below the integral baseline in thirty-seconds.
    pub y_phase: u8,
}

/// Reuses outline scaling state across shaped glyph runs.
#[derive(Default)]
pub struct GlyphRasterizer {
    context: ScaleContext,
    outline: Outline,
    scratch: Scratch,
}
impl GlyphRasterizer {
    /// Visits glyphs in paint order with their device-space baseline and a mask producer
    /// that the renderer calls on a cache miss. The horizontal clip includes glyph overhang.
    pub fn visit(
        &mut self,
        paragraph: &Paragraph,
        span: Option<&crate::text::GlyphSpan>,
        at: Origin,
        scale: RasterScale,
        bounds: Clip,
        mut visit: impl FnMut(
            GlyphKey,
            [i64; 2],
            &mut dyn FnMut(&mut GlyphMask) -> Result<()>,
        ) -> Result<()>,
    ) -> Result<()> {
        const Y_PHASES: i64 = 32;
        let factor = scale.0 as f32;
        let lines = match span {
            Some(s) => std::slice::from_ref(
                paragraph
                    .lines
                    .get(s.line)
                    .ok_or_else(|| Error::other("invalid glyph line"))?,
            ),
            None => paragraph.lines.as_slice(),
        };
        for line in lines {
            let glyphs = match span {
                Some(s) => line
                    .glyphs
                    .get(s.glyphs.clone())
                    .ok_or_else(|| Error::other("invalid glyph span"))?,
                None => &line.glyphs,
            };
            for run in glyphs.chunk_by(|a, b| a.face == b.face && a.font_size == b.font_size) {
                let em = run[0].font_size.get();
                let device_em = em * factor;
                let face = paragraph
                    .faces
                    .get(run[0].face)
                    .ok_or_else(|| Error::other("invalid glyph face index"))?;
                let font = FontRef::from_index(face.data(), face.index() as usize)
                    .ok_or_else(|| Error::other("invalid paragraph font"))?;
                let mut scaler = self
                    .context
                    .builder_with_id(font, [face.cache_key(), 0])
                    .size(device_em)
                    .variations([("wght", f32::from(face.weight()))])
                    .hint(false)
                    .build();
                // Invert the clip using the full outline box, including overhang and
                // a device pixel of raster rounding on either edge.
                let visible_origins = face.horizontal_outline_bounds().map(|(left, right)| {
                    let min = bounds
                        .left
                        .saturating_sub((right * device_em).ceil() as i64)
                        .saturating_sub(1);
                    let max = bounds
                        .right
                        .saturating_sub((left * device_em).floor() as i64)
                        .saturating_add(1);
                    min..max
                });
                for glyph in run {
                    let glyph_x =
                        scale.edge(f64::from(at.x) + f64::from(glyph.x + em * glyph.x_offset));
                    if visible_origins
                        .as_ref()
                        .is_some_and(|range| !range.contains(&glyph_x))
                    {
                        continue;
                    }

                    let baseline =
                        f64::from(at.y) + f64::from(line.baseline + glyph.y - em * glyph.y_offset);
                    let fixed_y = (baseline * scale.0 * Y_PHASES as f64).round() as i64;
                    let baseline_y = fixed_y.div_euclid(Y_PHASES);
                    let y_phase = fixed_y.rem_euclid(Y_PHASES) as u8;

                    let key = GlyphKey {
                        face: face.cache_key(),
                        size_bits: device_em.to_bits(),
                        glyph: glyph.id,
                        y_phase,
                    };
                    let mut rasterize = |mask: &mut GlyphMask| {
                        mask.clear();
                        if scaler.scale_outline_into(glyph.id, &mut self.outline) {
                            // Outline coordinates grow upward from the baseline.
                            let offset = Vector::new(0., -f32::from(y_phase) / Y_PHASES as f32);
                            let mut outline =
                                Mask::with_scratch(self.outline.path(), &mut self.scratch);
                            let mut pixels = None;
                            outline
                                .origin(MaskOrigin::BottomLeft)
                                .offset(offset)
                                .render_offset(offset)
                                .inspect(|_, w, h| pixels = w.checked_mul(h));
                            let bytes = pixels
                                .ok_or_else(|| Error::other("glyph mask dimensions overflow"))?
                                as usize;
                            mask.data.try_reserve(bytes).map_err(Error::other)?;
                            mask.data.resize(bytes, 0);
                            mask.placement = outline.render_into(&mut mask.data, None);
                            return Ok(());
                        }
                        if scaler.scale_color_bitmap_into(glyph.id, StrikeWith::BestFit, mask)
                            || scaler.scale_bitmap_into(glyph.id, StrikeWith::BestFit, mask)
                        {
                            normalize_bitmap_mask(mask);
                            return Ok(());
                        }
                        mask.clear();
                        Ok(())
                    };
                    visit(key, [glyph_x, baseline_y], &mut rasterize)?;
                }
            }
        }
        Ok(())
    }
}

fn normalize_bitmap_mask(mask: &mut GlyphMask) {
    let Some(pixels) = usize::try_from(mask.placement.width).ok().and_then(|w| {
        usize::try_from(mask.placement.height)
            .ok()
            .and_then(|h| w.checked_mul(h))
    }) else {
        mask.clear();
        return;
    };
    match mask.content {
        GlyphContent::Mask => {
            if mask.data.len() != pixels {
                mask.clear();
            }
        }
        GlyphContent::Color => {
            if mask.data.len() != pixels.saturating_mul(4) {
                mask.clear();
                return;
            }
            for i in 0..pixels {
                mask.data[i] = mask.data[i * 4 + 3];
            }
            mask.data.truncate(pixels);
            mask.content = GlyphContent::Mask;
        }
        GlyphContent::SubpixelMask => {
            if mask.data.len() != pixels.saturating_mul(3) {
                mask.clear();
                return;
            }
            for i in 0..pixels {
                let base = i * 3;
                mask.data[i] = ((u16::from(mask.data[base])
                    + u16::from(mask.data[base + 1])
                    + u16::from(mask.data[base + 2])
                    + 1)
                    / 3) as u8;
            }
            mask.data.truncate(pixels);
            mask.content = GlyphContent::Mask;
        }
    }
}
