//! Device pixel coordinates shared by renderers and presentation targets.
mod border_marks;
mod box_shadow;
pub use border_marks::BorderMarks;
pub use box_shadow::{BoxShadowGeometry, RoundedBox};
#[cfg(feature = "glyph-raster")]
mod colr;
#[cfg(feature = "glyph-raster")]
pub mod glyphs;
#[cfg(feature = "svg-raster")]
pub mod svg;
pub use crate::fill::OpaqueLinearGradient;
pub use crate::frame::{same_draw, shift_draws, visible_draw_start};
pub use solor_base::{Clip, DeviceSize, RasterScale};
use std::io::{Error, Result};

/// Returns the immutable fragment program for a renderer drawing this effect.
#[cfg(feature = "shader")]
pub fn shader_program(shader: &crate::EffectShader) -> &solor_shader::Program {
    &shader.0
}

/// Default maximum device pixels per CPU raster target (64 MiB for RGBA8).
pub const DEFAULT_CPU_PIXEL_BUDGET: u64 = 16 * 1024 * 1024;

/// Clips device bounds to independently constrained logical axes.
pub fn clip_to_content(
    mut bounds: Clip,
    clip: Option<&crate::ContentClip>,
    scale: RasterScale,
) -> Clip {
    if let Some(clip) = clip {
        if let Some(x) = &clip.x {
            bounds.left = bounds.left.max(scale.edge(f64::from(x.start)));
            bounds.right = bounds.right.min(scale.edge(f64::from(x.end)));
        }
        if let Some(y) = &clip.y {
            bounds.top = bounds.top.max(scale.edge(f64::from(y.start)));
            bounds.bottom = bounds.bottom.min(scale.edge(f64::from(y.end)));
        }
    }
    bounds
}

/// Changed device-pixel rectangles since a buffer was last brought up to date.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Damage {
    rects: smallvec::SmallVec<[Clip; 16]>,
}

impl Damage {
    /// Damage covering a single rectangle. Empty rectangles cover no pixels.
    pub fn from_rect(rect: Clip) -> Self {
        let mut damage = Self::default();
        damage.include(rect);
        damage
    }

    /// Returns the rectangles to repair, which may overlap.
    pub fn rects(&self) -> &[Clip] {
        &self.rects
    }

    /// Whether all previously submitted pixels remain current.
    pub fn is_empty(&self) -> bool {
        self.rects.is_empty()
    }

    /// Smallest rectangle containing every change.
    pub fn bounds(&self) -> Option<Clip> {
        self.rects.iter().copied().reduce(Clip::union)
    }

    /// Includes every pixel in a rectangle, with bounded storage for scattered changes.
    pub fn include(&mut self, rect: Clip) {
        self.include_with_gap(rect, 128);
    }

    pub(crate) fn include_with_gap(&mut self, rect: Clip, gap_area: u128) {
        if rect.empty() {
            return;
        }
        let area =
            |r: Clip| u128::from(r.right.abs_diff(r.left)) * u128::from(r.bottom.abs_diff(r.top));
        let mut nearest = None;
        for (index, &old) in self.rects.iter().enumerate() {
            let merged = old.union(rect);
            if merged == old {
                return;
            }
            let extra = area(merged) - area(old);
            if nearest.is_none_or(|(_, cost)| extra < cost) {
                nearest = Some((index, extra));
            }
        }
        // Combine nearby edits when their gap costs less than another small repair.
        if let Some((index, cost)) = nearest
            && (cost <= area(rect).saturating_add(gap_area)
                || self.rects.len() == self.rects.inline_size())
        {
            let merged = self.rects[index].union(rect);
            self.rects[index] = merged;
            // A growing chart span may absorb several earlier edits.
            let mut i = self.rects.len();
            while i > 0 {
                i -= 1;
                if i != index && self.rects[i].intersect(merged) == self.rects[i] {
                    self.rects.remove(i);
                }
            }
        } else {
            self.rects.push(rect);
        }
    }
}

/// Presentation of a complete RGBA8 image with optional partial damage.
pub struct Rgba8;

impl crate::platform::Presentation for Rgba8 {
    type Frame<'a> = RasterFrame<'a>;
}

/// A complete, tightly packed RGBA8 image and its damage since the last submission.
pub struct RasterFrame<'a> {
    /// Physical dimensions of the image.
    pub size: DeviceSize,
    /// Four bytes per pixel in RGBA order. Transparent targets require premultiplied RGB.
    /// Opaque targets ignore the alpha byte.
    pub rgba: &'a [u8],
    /// Physical regions changed since the last submission.
    pub damage: Damage,
    /// Request a frame callback even if the buffer contents are unchanged.
    pub request_callback: bool,
}

impl RasterFrame<'_> {
    /// Checks image length, device extent and damage before upload.
    pub fn validate(&self, expected: DeviceSize) -> Result<()> {
        let canvas = Clip::canvas(expected);
        let len = (expected.width as usize)
            .checked_mul(expected.height as usize)
            .and_then(|n| n.checked_mul(4));
        if self.size != expected || len != Some(self.rgba.len()) {
            return Err(Error::other(
                "frame size differs from the configured target",
            ));
        }
        if self
            .damage
            .rects()
            .iter()
            .any(|&a| a.intersect(canvas) != a)
        {
            return Err(Error::other(
                "invalid frame damage for the configured target",
            ));
        }
        Ok(())
    }
}
