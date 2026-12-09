mod blended;
mod cpu;
mod wide;

use solor::{IntoElement, LayerShader, Pixels, Rgba, subtree_filter};

/// A glow applied to the alpha silhouette of a subtree within its capture bounds.
#[derive(Clone, Copy, Debug)]
pub enum ContourGlow {
    /// Diffuses coverage so light from nearby shapes overlaps.
    Blended {
        /// Gaussian standard deviation in logical pixels.
        spread: Pixels,
        /// Light amplification before tinting.
        intensity: f32,
        /// Color and opacity of the emitted light.
        tint: Rgba,
    },
    /// Measures distance from the half-opacity contour for short, sharp glows.
    Compact {
        /// Falloff distance in logical pixels.
        radius: Pixels,
        /// Color and opacity of the emitted light.
        tint: Rgba,
    },
    /// Uses jump flooding to spread light from a configurable alpha contour.
    Wide {
        /// Falloff distance in device pixels, up to 64.
        radius_device_pixels: u8,
        /// Source alpha at the contour, from zero to one.
        threshold: f32,
        /// Color and opacity of the emitted light.
        tint: Rgba,
    },
}

impl ContourGlow {
    /// Wraps content in a composition filling its parent's available bounds.
    pub fn apply(self, content: impl IntoElement) -> impl IntoElement {
        let (shader, params) = self.into_shader();
        subtree_filter(content, shader, params, move |pixels, size, scale| {
            cpu::apply(self, pixels, size, scale)
        })
    }

    /// Returns the GPU pass chain and its draw parameters for custom layer composition.
    /// Supply the subtree as the first input. Parameter X controls spread for blended,
    /// radius for compact, or threshold for wide. Blended also uses Y for intensity.
    pub fn into_shader(self) -> (LayerShader, [f32; 4]) {
        match self {
            Self::Blended {
                spread,
                intensity,
                tint,
            } => (
                blended::shader(tint),
                [spread.get().max(0.), intensity.max(0.), 0., 0.],
            ),
            Self::Compact { radius, tint } => (
                LayerShader::new(include_str!("contour_glow/horizontal.wgsl")).then(concat!(
                    include_str!("contour_glow/tint.wgsl"),
                    include_str!("contour_glow/composite.wgsl")
                )),
                contour_params(radius.get().max(0.), tint),
            ),
            Self::Wide {
                radius_device_pixels,
                threshold,
                tint,
            } => (
                wide::shader(radius_device_pixels.min(64), tint),
                [threshold.clamp(0., 1.), 0., 0., 0.],
            ),
        }
    }
}

fn contour_params(radius: f32, tint: Rgba) -> [f32; 4] {
    let rgb = u32::from_be_bytes([0, tint.red, tint.green, tint.blue]);
    [radius, rgb as f32, f32::from(tint.alpha) / 255., 0.]
}
