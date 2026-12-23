use super::SurfaceRect;
use crate::{Pixels, Rgba, px, style::Corners};

/// Effects available behind a transparent surface. Capabilities may change while it is open.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BackdropCapabilities {
    /// Compositor-defined blur using a rectangular region mask.
    pub standard_blur: bool,
    /// Adjustable blur radius and frost weights.
    pub blur: bool,
    /// Curved edge displacement.
    pub refraction: bool,
    /// Chromatic separation.
    pub dispersion: bool,
    /// Saturation, brightness, contrast and tint.
    pub color_adjust: bool,
    /// Directional rim lighting.
    pub specular: bool,
    /// Independent radii and superellipse corners.
    pub per_corner_radius: bool,
    /// Fine luminance grain.
    pub noise: bool,
    /// Maximum number of optical regions when the host advertises a limit.
    pub max_regions: Option<usize>,
}

/// Shape of the displacement from the edge toward the interior.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BevelProfile {
    /// Smooth Hermite edge falloff.
    Smooth,
    /// Steep edge with a smooth transition to the interior.
    #[default]
    Spherical,
    /// A lens spanning the interior.
    Dome,
}

/// Treatment when the compositor cannot render optical regions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BackdropFallback {
    /// Request ordinary blur within this region when available.
    #[default]
    Blur,
    /// Leave the underlying desktop unchanged.
    None,
}

/// Optical adjustments to the desktop behind a surface, before compositing its contents.
/// Defaults are neutral. Distances are in surface-local logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BackdropMaterial {
    /// Blur radius in logical pixels.
    pub blur_radius: Pixels,
    /// Interior and edge blur weights independently range from zero to one.
    pub frost: f32,
    /// Minimum blur weight at the rim.
    pub edge_frost: f32,
    /// Width of the refractive edge band.
    pub bevel_width: Pixels,
    /// Signed displacement at the rim. Negative values magnify outward.
    pub refraction: Pixels,
    /// Shape of the refractive edge.
    pub bevel_profile: BevelProfile,
    /// Positive falloff exponent.
    pub bevel_power: f32,
    /// Red and blue channel separation at the rim.
    pub dispersion: Pixels,
    /// Nonnegative saturation multiplier.
    pub saturation: f32,
    /// Additive brightness in -1..=1.
    pub brightness: f32,
    /// Nonnegative contrast multiplier.
    pub contrast: f32,
    /// Straight RGBA tint mixed after color adjustment.
    pub tint: Rgba,
    /// Light-facing and opposite rim intensities independently range from zero to one.
    pub sheen: f32,
    /// Intensity opposite the light source.
    pub caustic: f32,
    /// Width of the highlighted rim.
    pub rim_width: Pixels,
    /// Clockwise degrees from the positive X axis.
    pub light_angle: f32,
    /// Luminance grain amplitude in 0..=0.25.
    pub noise: f32,
}

impl Default for BackdropMaterial {
    fn default() -> Self {
        Self {
            blur_radius: px(0.0),
            frost: 1.0,
            edge_frost: 0.0,
            bevel_width: px(0.0),
            refraction: px(0.0),
            bevel_profile: BevelProfile::Spherical,
            bevel_power: 1.0,
            dispersion: px(0.0),
            saturation: 1.0,
            brightness: 0.0,
            contrast: 1.0,
            tint: Rgba::new(0, 0, 0, 0),
            sheen: 0.0,
            caustic: 0.0,
            rim_width: px(2.0),
            light_angle: -90.0,
            noise: 0.0,
        }
    }
}

/// One independently styled area of the compositor backdrop.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BackdropRegion {
    /// Positive area in surface-local coordinates.
    pub bounds: SurfaceRect,
    /// Radii measured inward from the four corners.
    pub radii: Corners<Pixels>,
    /// Two gives circular corners. Larger values produce a superellipse.
    pub corner_exponent: f32,
    /// Optical parameters for this area.
    pub material: BackdropMaterial,
    /// Treatment when only standard blur is available.
    pub fallback: BackdropFallback,
}

impl BackdropRegion {
    /// Creates a rectangular region with ordinary blur as its fallback.
    pub fn new(bounds: SurfaceRect, material: BackdropMaterial) -> Self {
        Self {
            bounds,
            radii: Corners::default(),
            corner_exponent: 2.0,
            material,
            fallback: BackdropFallback::Blur,
        }
    }

    /// Accepts one radius or independently specified corner radii.
    pub fn rounded(mut self, radii: impl Into<Corners<Pixels>>) -> Self {
        self.radii = radii.into();
        self
    }
}
