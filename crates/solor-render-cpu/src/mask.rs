use crate::pixels::{blend, blend_solid_span};
use solor::{
    Ink, Rgba,
    layout::{Origin, Size},
    raster::RasterScale,
};
use std::io::{Error, Result};

pub(super) trait MaskPainter {
    fn paint_row(&mut self, pixels: &mut [[u8; 4]], mask: &[u8], x: i64, y: i64) -> Result<()>;
}

enum Brush<F> {
    Solid(Rgba),
    Gradient {
        sample: F,
        vertical: bool,
    },
    #[cfg(feature = "shader")]
    Shader(Option<crate::bitmap::RegionSampler>),
}

impl<F: FnMut(i64, i64) -> Result<Rgba>> MaskPainter for Brush<F> {
    fn paint_row(&mut self, pixels: &mut [[u8; 4]], mask: &[u8], x: i64, y: i64) -> Result<()> {
        match self {
            Self::Solid(color) => tint_row(pixels, mask, *color),
            #[cfg(feature = "shader")]
            Self::Shader(shader) => {
                if let Some(shader) = shader {
                    shader.blend_shader_mask(pixels, mask, x, y);
                }
            }
            Self::Gradient { sample, vertical } => {
                for (i, &coverage) in mask.iter().enumerate() {
                    if coverage != 0 {
                        let color = sample(x + i as i64, y)?;
                        if *vertical {
                            tint_row(&mut pixels[i..], &mask[i..], color);
                            break;
                        }
                        blend(&mut pixels[i], color, coverage);
                    }
                }
            }
        }
        Ok(())
    }
}

/// Device-space mask rows share one sampler anchored to the complete paint box.
pub(super) fn painter(
    ink: &Ink,
    at: Origin,
    size: Size,
    scale: RasterScale,
    offset: (i64, i64),
    _clip: solor::raster::Clip,
) -> Result<impl MaskPainter + '_> {
    match ink {
        Ink::Solid(color) => Ok(Brush::Solid(*color)),
        #[cfg(feature = "shader")]
        Ink::Shader(fill) => {
            let origin = [
                f64::from(at.x) * scale.0 - offset.0 as f64,
                f64::from(at.y) * scale.0 - offset.1 as f64,
            ];
            Ok(Brush::Shader(crate::bitmap::RegionSampler::shader(
                fill, origin, size, scale, _clip,
            )?))
        }
        Ink::Gradient(g) => {
            let mut sample = g.sampler(size).map_err(Error::other)?;
            let local = move |device: i64, crop: i64, origin: solor::Pixels| {
                ((device as f64 + crop as f64 + 0.5) / scale.0 - f64::from(origin)) as f32
            };
            Ok(Brush::Gradient {
                vertical: crate::view::is_vertical_gradient(g),
                sample: move |x, y| {
                    sample(local(x, offset.0, at.x), local(y, offset.1, at.y)).map_err(Error::other)
                },
            })
        }
        _ => Err(Error::other("unsupported CPU foreground")),
    }
}

fn tint_row(row: &mut [[u8; 4]], mask: &[u8], ink: Rgba) {
    // Solid interiors and empty margins cover many consecutive pixels.
    let (blocks, tail) = row.as_chunks_mut::<8>();
    let (masks, tail_mask) = mask.as_chunks::<8>();
    for (pixels, coverage) in blocks.iter_mut().zip(masks) {
        match u64::from_ne_bytes(*coverage) {
            0 => {}
            u64::MAX => blend_solid_span(pixels, ink, 255),
            #[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
            _ => tint_block(pixels, coverage, ink),
            #[cfg(not(all(target_arch = "aarch64", target_feature = "neon")))]
            _ => tint_pixels(pixels, coverage, ink),
        }
    }
    tint_pixels(tail, tail_mask, ink);
}

fn tint_pixels(row: &mut [[u8; 4]], mask: &[u8], ink: Rgba) {
    for (dst, &coverage) in row.iter_mut().zip(mask) {
        blend(dst, ink, coverage);
    }
}

#[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
#[allow(unsafe_code)]
#[inline]
fn tint_block(pixels: &mut [[u8; 4]; 8], mask: &[u8; 8], ink: Rgba) {
    use core::arch::aarch64::*;

    // SAFETY: NEON is enabled for this target. The unaligned loads and store
    // cover exactly the 8 mask bytes and the 32 exclusively borrowed RGBA bytes.
    unsafe {
        let coverage = vld1_u8(mask.as_ptr());
        let dst = pixels.as_mut_ptr().cast::<u8>();
        let uint8x8x4_t(r, g, b, a) = vld4_u8(dst);
        // Round x/255 as (x + 128 + ((x + 128) >> 8)) >> 8 for x <= 255².
        let normalize = |x| vraddhn_u16(x, vrshrq_n_u16::<8>(x));
        let alpha = if ink.alpha == 255 {
            coverage
        } else {
            normalize(vmull_u8(coverage, vdup_n_u8(ink.alpha)))
        };
        let inverse = vmvn_u8(alpha);
        let channel =
            |base, color| normalize(vmlal_u8(vmull_u8(base, inverse), alpha, vdup_n_u8(color)));
        vst4_u8(
            dst,
            uint8x8x4_t(
                channel(r, ink.red),
                channel(g, ink.green),
                channel(b, ink.blue),
                channel(a, 255),
            ),
        );
    }
}
