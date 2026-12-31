//! Device-pixel outline masks and premultiplied RGBA8 color glyphs shared by text renderers.
use super::{Clip, RasterScale, colr::ColrFace};
use crate::{layout::Origin, text::Paragraph};
use std::collections::{HashMap, VecDeque};
use std::io::{Error, Result};
/// Rasterized glyph image (grayscale coverage mask or premultiplied RGBA8 color glyph)
/// and its offset from the glyph baseline.
pub use swash::scale::image::{Content as GlyphContent, Image as GlyphMask};
use swash::{
    FontRef,
    scale::{ScaleContext, StrikeWith, outline::Outline},
};
use zeno::{Bounds, Mask, Origin as MaskOrigin, Placement, Point, Scratch, Vector, Verb};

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
    outlines: OutlineCache,
    half_pixel_text: bool,
}

struct CachedOutline {
    points: Box<[Point]>,
    verbs: Box<[Verb]>,
    bounds: Bounds,
}

#[derive(Default)]
struct OutlineCache {
    entries: HashMap<GlyphKey, CachedOutline>,
    order: VecDeque<(GlyphKey, usize)>,
    remaining: usize,
    budget: usize,
}

impl OutlineCache {
    fn clear(&mut self) {
        self.entries.clear();
        self.entries.shrink_to_fit();
        self.order.clear();
        self.order.shrink_to_fit();
        self.remaining = self.budget;
    }

    fn usage(&self) -> (usize, usize) {
        (
            self.entries.len(),
            self.budget.saturating_sub(self.remaining),
        )
    }

    fn insert(&mut self, key: GlyphKey, points: &[Point], verbs: &[Verb], bounds: Bounds) {
        let bytes = size_of_val(points)
            + size_of_val(verbs)
            + size_of::<(GlyphKey, CachedOutline)>()
            + size_of::<(GlyphKey, usize)>();
        if bytes > self.budget {
            return;
        }
        while self.remaining < bytes {
            let (oldest, size) = self.order.pop_front().expect("nonempty outline cache");
            self.entries.remove(&oldest);
            self.remaining += size;
        }
        self.entries.insert(
            key,
            CachedOutline {
                points: points.into(),
                verbs: verbs.into(),
                bounds,
            },
        );
        self.order.push_back((key, bytes));
        self.remaining -= bytes;
    }
}

impl GlyphRasterizer {
    /// Align vertical text origins to half device pixels at 2x density and above.
    pub fn with_half_pixel_text(mut self) -> Self {
        self.half_pixel_text = true;
        self
    }

    /// Retains scaled outlines across baseline phases within the given byte budget.
    pub fn with_outline_cache(bytes: usize) -> Self {
        Self {
            outlines: OutlineCache {
                remaining: bytes,
                budget: bytes,
                ..Default::default()
            },
            ..Default::default()
        }
    }

    /// Releases cached glyph outlines and temporary rasterization state while preserving settings.
    pub fn clear_cache(&mut self) {
        self.context = ScaleContext::default();
        self.outline = Outline::default();
        self.scratch = Scratch::default();
        self.outlines.clear();
    }

    /// Returns the number of cached outlines and their estimated retained bytes.
    pub fn outline_cache_usage(&self) -> (usize, usize) {
        self.outlines.usage()
    }

    /// Visits glyphs in paint order with their device-space baseline and a mask producer
    /// that the renderer calls on a cache miss. The horizontal clip includes glyph overhang.
    pub fn visit(
        &mut self,
        paragraph: &Paragraph,
        span: Option<&crate::text::GlyphSpan>,
        mut at: Origin,
        scale: RasterScale,
        bounds: Clip,
        mut visit: impl FnMut(
            GlyphKey,
            [i64; 2],
            &mut dyn FnMut(&mut GlyphMask) -> Result<()>,
        ) -> Result<()>,
    ) -> Result<()> {
        const Y_PHASES: i64 = 32;
        if self.half_pixel_text && scale.0 >= 2. {
            let steps = scale.0 * 2.;
            at.y = crate::px(((f64::from(at.y) * steps).round() / steps) as f32);
        }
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
                let colr = ColrFace::new(face.data(), face.index(), face.weight());
                let has_color_bitmaps = scaler.has_color_bitmaps();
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
                        if let Some(colr) = &colr
                            && colr.rasterize(
                                glyph.id,
                                device_em,
                                f32::from(y_phase) / Y_PHASES as f32,
                                mask,
                            )?
                        {
                            return Ok(());
                        }
                        if has_color_bitmaps
                            && scaler.scale_color_bitmap_into(glyph.id, StrikeWith::BestFit, mask)
                        {
                            normalize_bitmap_mask(mask);
                            return Ok(());
                        }
                        let outline_key = GlyphKey { y_phase: 0, ..key };
                        let (points, verbs, bounds) =
                            if let Some(path) = self.outlines.entries.get(&outline_key) {
                                (&*path.points, &*path.verbs, path.bounds)
                            } else if scaler.scale_outline_into(glyph.id, &mut self.outline) {
                                let points = self.outline.points();
                                let verbs = self.outline.verbs();
                                let bounds = self.outline.bounds();
                                self.outlines.insert(outline_key, points, verbs, bounds);
                                (points, verbs, bounds)
                            } else {
                                if scaler.scale_bitmap_into(glyph.id, StrikeWith::BestFit, mask) {
                                    normalize_bitmap_mask(mask);
                                } else {
                                    mask.clear();
                                }
                                return Ok(());
                            };
                        // Outline coordinates grow upward from the baseline.
                        let offset = Vector::new(0., -f32::from(y_phase) / Y_PHASES as f32);
                        let (shift, placement) =
                            Placement::compute(MaskOrigin::BottomLeft, offset, &bounds);
                        let bytes = placement
                            .width
                            .checked_mul(placement.height)
                            .ok_or_else(|| Error::other("glyph mask dimensions overflow"))?
                            as usize;
                        mask.data.try_reserve(bytes).map_err(Error::other)?;
                        mask.data.resize(bytes, 0);
                        Mask::with_scratch((points, verbs), &mut self.scratch)
                            .origin(MaskOrigin::BottomLeft)
                            .size(placement.width, placement.height)
                            .offset(shift)
                            .render_offset(offset)
                            .render_into(&mut mask.data, None);
                        mask.placement = placement;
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
            // Bitmap strikes decode to straight RGBA8; premultiply to match COLR and renderers.
            for px in mask.data.as_chunks_mut::<4>().0 {
                let a = u16::from(px[3]);
                if a == 0 {
                    px[0] = 0;
                    px[1] = 0;
                    px[2] = 0;
                } else if a < 255 {
                    px[0] = ((u16::from(px[0]) * a + 127) / 255) as u8;
                    px[1] = ((u16::from(px[1]) * a + 127) / 255) as u8;
                    px[2] = ((u16::from(px[2]) * a + 127) / 255) as u8;
                }
            }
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
