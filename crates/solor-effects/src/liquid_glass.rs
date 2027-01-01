mod cpu;

use solor::{
    CpuSubtreeFilter, Div, IntoElement, LayerShader, PaintContext, Pixels, Rgba, Signal, Styled,
    div,
    layout::{Origin, Size},
    px, rgba,
    style::BoxShadow,
};
use std::{rc::Rc, sync::OnceLock};

const LIGHT_REGULAR_TINT: Rgba = Rgba::new(255, 255, 255, 112);
const DARK_REGULAR_TINT: Rgba = Rgba::new(26, 28, 34, 86);
const LIGHT_CLEAR_TINT: Rgba = Rgba::new(255, 255, 255, 20);
const DARK_CLEAR_TINT: Rgba = Rgba::new(255, 255, 255, 12);

/// Optical material preset for [`LiquidGlass`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GlassMaterial {
    /// Balanced frosted backdrop + rim refraction + legibility tint.
    #[default]
    Regular,
    /// Low-frost optical glass emphasizing edge refraction and chromatic dispersion.
    Clear,
    /// Accent-tinted translucent glass that thins slightly toward specular edges.
    Tinted,
}

/// Interactive light & press glow state driving specular direction and internal illumination.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlassLight {
    /// Normalized focus X inside the glass (`0.0..=1.0`, left to right).
    pub x: f32,
    /// Normalized focus Y inside the glass (`0.0..=1.0`, top to bottom).
    pub y: f32,
    /// How strongly rim highlights lean from studio upper-left toward `(x, y)` (`0.0..=1.0`).
    pub cursor_lean: f32,
    /// Internal press luminance glow + pointer highlight pool (`0.0..=1.0`).
    pub press_glow: f32,
}

impl Default for GlassLight {
    fn default() -> Self {
        Self::studio()
    }
}

impl GlassLight {
    /// Resting studio lighting from upper-left with no press glow.
    pub const fn studio() -> Self {
        Self {
            x: 0.25,
            y: 0.2,
            cursor_lean: 0.0,
            press_glow: 0.0,
        }
    }

    /// Creates a light centered at normalized coordinates `(x, y)` inside the glass.
    pub const fn at(x: f32, y: f32) -> Self {
        Self {
            x,
            y,
            cursor_lean: 0.35,
            press_glow: 0.0,
        }
    }

    /// Sets how strongly rim highlights lean toward `(x, y)` (`0.0..=1.0`).
    pub const fn cursor_lean(mut self, lean: f32) -> Self {
        self.cursor_lean = lean;
        self
    }

    /// Sets internal press glow intensity around `(x, y)` (`0.0..=1.0`).
    pub const fn press_glow(mut self, glow: f32) -> Self {
        self.press_glow = glow;
        self
    }
}

/// Either a fixed [`GlassLight`] value or a reactive [`Signal<GlassLight>`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GlassLightSource {
    /// Constant lighting state across frames.
    Fixed(GlassLight),
    /// Reactive lighting state sampled at paint time.
    Signal(Signal<GlassLight>),
}

impl From<GlassLight> for GlassLightSource {
    fn from(light: GlassLight) -> Self {
        Self::Fixed(light)
    }
}

impl From<Signal<GlassLight>> for GlassLightSource {
    fn from(signal: Signal<GlassLight>) -> Self {
        Self::Signal(signal)
    }
}

/// Analytical damped harmonic oscillator for spring-driven glass scale, light, and glow.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlassSpring {
    /// Current position.
    pub value: f32,
    /// Current velocity in units per second.
    pub velocity: f32,
}

impl GlassSpring {
    /// Creates a settled spring at `initial`.
    pub const fn settled(initial: f32) -> Self {
        Self {
            value: initial,
            velocity: 0.0,
        }
    }

    /// Advances the spring toward `target` over `dt` seconds with angular speed `omega` (rad/s)
    /// and damping ratio `zeta` (`< 1.0` bounces). Returns `true` while still in motion.
    pub fn step(&mut self, target: f32, omega: f32, zeta: f32, dt: f32) -> bool {
        if !dt.is_finite() || dt <= 0.0 || !omega.is_finite() || omega <= 0.0 {
            return (self.value - target).abs() > 1e-4;
        }
        let dt = dt.min(0.05);
        let d = self.value - target;
        if zeta > 0.9995 {
            let b = self.velocity + omega * d;
            let e = (-omega * dt).exp();
            self.value = target + (d + b * dt) * e;
            self.velocity = (self.velocity - omega * b * dt) * e;
        } else {
            let wd = omega * (1.0 - zeta * zeta).sqrt();
            let b = (self.velocity + zeta * omega * d) / wd;
            let e = (-zeta * omega * dt).exp();
            let cos = (wd * dt).cos();
            let sin = (wd * dt).sin();
            let x = (d * cos + b * sin) * e;
            self.value = target + x;
            self.velocity = e * wd * (b * cos - d * sin) - zeta * omega * x;
        }
        let scale = target.abs().max(1.0);
        let settled =
            (self.value - target).abs() < 5e-4 * scale && self.velocity.abs() < 0.005 * scale;
        if settled {
            self.value = target;
            self.velocity = 0.0;
        }
        !settled
    }
}

/// Cross-platform optical Liquid Glass backdrop material for GPU and CPU renderers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LiquidGlass {
    /// Material preset identity.
    pub material: GlassMaterial,
    /// Outer corner radius in logical pixels (use `.pill()` for full capsule rounding).
    pub radius: Pixels,
    /// Rim bevel width in logical pixels where bending, dispersion, and rim shading occur.
    pub bevel: Pixels,
    /// Frosted blur mix (`0.0` = sharp clear glass, `1.0` = full frost).
    pub frost: f32,
    /// Maximum rim-band backdrop displacement in logical pixels.
    pub refraction: Pixels,
    /// RGB chromatic aberration spread along the rim bend (`0.0..=1.0`).
    pub dispersion: f32,
    /// Center lens magnification (`0.0..=0.15`).
    pub magnification: f32,
    /// Specular rim highlight intensity (`0.0..=2.0`).
    pub rim_light: f32,
    /// Saturation boost applied to transmitted background colors (`0.8..=1.5`).
    pub saturation: f32,
    /// Glass body tint color and opacity.
    pub tint: Rgba,
    /// Whether lighting and default scrim adapt for dark mode surfaces.
    pub dark: bool,
    /// Isotropic 360° cubic meniscus lens mode (`6.75 * u^2 * (1 - u)`) for symmetric concentric
    /// outer-track indentation with zero corner discontinuity and an undistorted interior.
    pub convex_lens: bool,
}

impl Default for LiquidGlass {
    fn default() -> Self {
        Self::regular()
    }
}

impl LiquidGlass {
    /// Balanced frosted Liquid Glass preset suitable for floating toolbars, bars, and popovers.
    pub const fn regular() -> Self {
        Self {
            material: GlassMaterial::Regular,
            radius: px(22.0),
            bevel: px(16.0),
            frost: 0.80,
            refraction: px(7.5),
            dispersion: 0.22,
            magnification: 0.02,
            rim_light: 0.82,
            saturation: 1.28,
            tint: LIGHT_REGULAR_TINT,
            dark: false,
            convex_lens: false,
        }
    }

    /// Low-frost optical glass preset emphasizing crisp refraction and chromatic rim highlights.
    pub const fn clear() -> Self {
        Self {
            material: GlassMaterial::Clear,
            radius: px(22.0),
            bevel: px(18.0),
            frost: 0.08,
            refraction: px(14.5),
            dispersion: 0.40,
            magnification: 0.04,
            rim_light: 0.95,
            saturation: 1.18,
            tint: LIGHT_CLEAR_TINT,
            dark: false,
            convex_lens: false,
        }
    }

    /// Accent-tinted Liquid Glass preset for primary controls and emphasized pills.
    pub const fn tinted(accent: Rgba) -> Self {
        Self {
            material: GlassMaterial::Tinted,
            radius: px(22.0),
            bevel: px(15.0),
            frost: 0.45,
            refraction: px(9.0),
            dispersion: 0.18,
            magnification: 0.02,
            rim_light: 0.78,
            saturation: 1.40,
            tint: Rgba::new(accent.red, accent.green, accent.blue, 224),
            dark: false,
            convex_lens: false,
        }
    }

    /// Soft ambient + contact drop shadows pairing cleanly with floating Liquid Glass surfaces.
    pub fn elevation_shadows(dark: bool) -> Rc<[BoxShadow]> {
        let (far, near) = if dark {
            (rgba(0x0000004d), rgba(0x00000033))
        } else {
            (rgba(0x00000018), rgba(0x00000012))
        };
        Rc::from([
            BoxShadow::new(px(0.0), px(12.0), far).blur(px(30.0)),
            BoxShadow::new(px(0.0), px(2.0), near).blur(px(8.0)),
        ])
    }

    /// Adapts lighting and default preset tint for light (`false`) or dark (`true`) mode.
    pub fn dark(mut self, dark: bool) -> Self {
        self.dark = dark;
        match self.material {
            GlassMaterial::Regular
                if self.tint == LIGHT_REGULAR_TINT || self.tint == DARK_REGULAR_TINT =>
            {
                self.tint = if dark {
                    DARK_REGULAR_TINT
                } else {
                    LIGHT_REGULAR_TINT
                };
            }
            GlassMaterial::Clear
                if self.tint == LIGHT_CLEAR_TINT || self.tint == DARK_CLEAR_TINT =>
            {
                self.tint = if dark {
                    DARK_CLEAR_TINT
                } else {
                    LIGHT_CLEAR_TINT
                };
            }
            _ => {}
        }
        self
    }

    /// Sets corner radius in logical pixels.
    pub const fn radius(mut self, radius: Pixels) -> Self {
        self.radius = radius;
        self
    }

    /// Configures a full capsule/pill corner radius.
    pub const fn pill(mut self) -> Self {
        self.radius = px(9999.0);
        self
    }

    /// Enables isotropic 360° cubic meniscus lens optics (`6.75 * u^2 * (1 - u)`) creating
    /// symmetric concentric outer-track indentation with zero corner discontinuity and an undistorted interior.
    pub const fn lens(mut self) -> Self {
        self.convex_lens = true;
        self.radius = px(9999.0);
        self
    }

    /// Sets bevel width in logical pixels (`0.0..=31.0`).
    pub const fn bevel(mut self, bevel: Pixels) -> Self {
        self.bevel = bevel;
        self
    }

    /// Sets frosted blur mix (`0.0..=1.0`).
    pub const fn frost(mut self, frost: f32) -> Self {
        self.frost = frost;
        self
    }

    /// Sets rim refraction displacement in logical pixels (`0.0..=31.5`).
    pub const fn refraction(mut self, refraction: Pixels) -> Self {
        self.refraction = refraction;
        self
    }

    /// Sets chromatic dispersion amount (`0.0..=1.0`).
    pub const fn dispersion(mut self, dispersion: f32) -> Self {
        self.dispersion = dispersion;
        self
    }

    /// Sets center lens magnification (`0.0..=0.15`).
    pub const fn magnification(mut self, magnification: f32) -> Self {
        self.magnification = magnification;
        self
    }

    /// Sets specular rim intensity (`0.0..=2.0`).
    pub const fn rim_light(mut self, rim_light: f32) -> Self {
        self.rim_light = rim_light;
        self
    }

    /// Sets backdrop saturation multiplier (`0.8..=1.5`).
    pub const fn saturation(mut self, saturation: f32) -> Self {
        self.saturation = saturation;
        self
    }

    /// Sets glass tint color and opacity.
    pub const fn tint(mut self, tint: Rgba) -> Self {
        self.tint = tint;
        self
    }

    /// Builds the reusable GPU [`LayerShader`] pass chain for this glass configuration.
    pub fn into_shader(self) -> LayerShader {
        static FROSTED_SHADER: OnceLock<LayerShader> = OnceLock::new();
        static MEDIUM_FROST_SHADER: OnceLock<LayerShader> = OnceLock::new();
        static SOFT_CLEAR_SHADER: OnceLock<LayerShader> = OnceLock::new();
        static CLEAR_SHADER: OnceLock<LayerShader> = OnceLock::new();
        if self.frost > 0.62 {
            FROSTED_SHADER
                .get_or_init(|| {
                    let reduce = include_str!("liquid_glass/reduce.wgsl");
                    let blur = include_str!("liquid_glass/blur.wgsl");
                    LayerShader::new(reduce)
                        .at_downsample(2)
                        .then(reduce)
                        .at_downsample(4)
                        .then_with_params(blur, [1.05, 1.0, 0.0, 0.0])
                        .at_downsample(8)
                        .then_with_params(blur, [1.25, 1.0, 0.0, 0.0])
                        .at_downsample(16)
                        .then_with_params(blur, [1.35, 1.0, 0.0, 0.0])
                        .at_downsample(16)
                        .then_with_params(blur, [1.30, 1.0, 0.0, 0.0])
                        .at_downsample(8)
                        .then_with_params(blur, [1.15, 1.0, 0.0, 0.0])
                        .at_downsample(4)
                        .then(include_str!("liquid_glass/compose.wgsl"))
                })
                .clone()
        } else if self.frost > 0.30 {
            MEDIUM_FROST_SHADER
                .get_or_init(|| {
                    let reduce = include_str!("liquid_glass/reduce.wgsl");
                    let blur = include_str!("liquid_glass/blur.wgsl");
                    LayerShader::new(reduce)
                        .at_downsample(2)
                        .then(reduce)
                        .at_downsample(4)
                        .then_with_params(blur, [1.25, 0.0, 0.0, 0.0])
                        .at_downsample(4)
                        .then_with_params(blur, [2.15, 0.0, 0.0, 0.0])
                        .at_downsample(8)
                        .then_with_params(blur, [1.85, 0.0, 0.0, 0.0])
                        .at_downsample(8)
                        .then_with_params(blur, [1.40, 0.0, 0.0, 0.0])
                        .at_downsample(4)
                        .then(include_str!("liquid_glass/compose.wgsl"))
                })
                .clone()
        } else if self.frost > 0.005 {
            SOFT_CLEAR_SHADER
                .get_or_init(|| {
                    let reduce = include_str!("liquid_glass/reduce.wgsl");
                    let blur = include_str!("liquid_glass/blur.wgsl");
                    LayerShader::new(reduce)
                        .at_downsample(2)
                        .then_with_params(blur, [1.10, 0.0, 0.0, 0.0])
                        .at_downsample(2)
                        .then(include_str!("liquid_glass/compose.wgsl"))
                })
                .clone()
        } else {
            CLEAR_SHADER
                .get_or_init(|| LayerShader::new(include_str!("liquid_glass/compose.wgsl")))
                .clone()
        }
    }

    /// Packs this glass configuration and `light` into shader parameters.
    pub fn params(self, light: GlassLight) -> [f32; 4] {
        pack_params(self, light)
    }

    /// Replaces the normalized light point `(x, y)` and localized `press_glow` (`0.0..=1.0`)
    /// inside already-packed shader parameters while keeping cursor lean intact.
    pub fn with_light_params(mut params: [f32; 4], x: f32, y: f32, press_glow: f32) -> [f32; 4] {
        let p3_old = params[3].max(0.0) as u32;
        let lean_6 = (p3_old >> 6) & 63;
        let lx_6 = clamp_unit_u6(x);
        let ly_6 = clamp_unit_u6(y);
        let glow_6 = clamp_unit_u6(press_glow);
        params[3] = ((lx_6 << 18) | (ly_6 << 12) | (lean_6 << 6) | glow_6) as f32;
        params
    }

    /// Updates the directional cursor light vector `(dir_x, dir_y)` and blend weight `lean`
    /// (`0.0..=1.0`) inside already-packed shader parameters while preserving `press_glow`.
    ///
    /// `(dir_x, dir_y)` is normalized internally so callers may pass either a unit vector or a
    /// non-zero offset from the surface center toward the cursor.
    pub fn with_cursor_light_params(
        mut params: [f32; 4],
        dir_x: f32,
        dir_y: f32,
        lean: f32,
    ) -> [f32; 4] {
        if !dir_x.is_finite() || !dir_y.is_finite() || !lean.is_finite() || lean <= 0.005 {
            return params;
        }
        let len = dir_x.hypot(dir_y);
        if len <= 1e-4 {
            return params;
        }
        let nx = dir_x / len;
        let ny = dir_y / len;
        let p3_old = params[3].max(0.0) as u32;
        let glow_6 = p3_old & 63;
        let lx_6 = clamp_unit_u6(0.5 + 0.5 * nx);
        let ly_6 = clamp_unit_u6(0.5 + 0.5 * ny);
        let lean_6 = clamp_unit_u6(lean);
        params[3] = ((lx_6 << 18) | (ly_6 << 12) | (lean_6 << 6) | glow_6) as f32;
        params
    }

    /// Smoothly dissolves packed Liquid Glass parameters toward identity (`alpha = 0.0`) or keeps
    /// them untouched at `alpha >= 0.999`, enabling fade-in/fade-out without `Draw::Group` isolation.
    pub fn with_fade_params(params: [f32; 4], alpha: f32) -> [f32; 4] {
        if !alpha.is_finite() || alpha >= 0.999 {
            return params;
        }
        let a = alpha.clamp(0.0, 1.0);
        let p1 = params[1].max(0.0) as u32;
        let p2 = params[2].max(0.0) as u32;
        let p3 = params[3].max(0.0) as u32;

        let tint_a_6 = ((p1 >> 18) & 63) as f32 * a;
        let radius_and_bevel = p1 & ((127 << 11) | (31 << 6));
        let refract_6 = (p1 & 63) as f32 * a;
        let new_p1 =
            ((tint_a_6.round() as u32) << 18) | radius_and_bevel | (refract_6.round() as u32);

        let frost_6 = (((p2 >> 18) & 63) as f32 * a).round() as u32;
        let disp_5 = (((p2 >> 13) & 31) as f32 * a).round() as u32;
        let mag_4 = (((p2 >> 9) & 15) as f32 * a).round() as u32;
        let rim_5 = (((p2 >> 4) & 31) as f32 * a).round() as u32;
        let sat_3_cur = ((p2 >> 1) & 7) as f32;
        let sat_3 = (2.0 + (sat_3_cur - 2.0) * a).round().clamp(0.0, 7.0) as u32;
        let dark_1 = p2 & 1;
        let new_p2 =
            (frost_6 << 18) | (disp_5 << 13) | (mag_4 << 9) | (rim_5 << 4) | (sat_3 << 1) | dark_1;

        let glow_6 = ((p3 & 63) as f32 * a).round() as u32;
        let new_p3 = (p3 & !63) | glow_6;

        [params[0], new_p1 as f32, new_p2 as f32, new_p3 as f32]
    }

    /// Overrides the packed outer corner radius in logical pixels (passing `>= 126.5` selects
    /// full capsule pill rounding) without reallocating shaders.
    pub fn with_radius_params(params: [f32; 4], radius_px: f32) -> [f32; 4] {
        if !radius_px.is_finite() {
            return params;
        }
        let p1 = params[1].max(0.0) as u32;
        let radius_7 = if radius_px >= 126.5 {
            127
        } else if radius_px >= 96.0 {
            radius_px.round().clamp(96.0, 126.0) as u32
        } else {
            radius_px.clamp(0.0, 95.0).round() as u32
        };
        let new_p1 = (p1 & !(127 << 11)) | (radius_7 << 11);
        [params[0], new_p1 as f32, params[2], params[3]]
    }

    /// Updates the horizontal elliptical end-cap stretch ratio (`1.0..=2.0`) on a `.lens()`
    /// droplet so high-speed sliding lenses deform into tapered water droplets while keeping
    /// constant physical-pixel rim highlight thickness.
    pub fn with_stretch_params(params: [f32; 4], stretch: f32) -> [f32; 4] {
        let p1 = params[1].max(0.0) as u32;
        let cur_bits = (p1 >> 11) & 127;
        if !(96..=126).contains(&cur_bits) {
            return params;
        }
        let s = if stretch.is_finite() {
            stretch.clamp(1.0, 2.0)
        } else {
            1.0
        };
        let radius_7 = (126.0 - (s - 1.0) * 30.0).round().clamp(96.0, 126.0) as u32;
        let new_p1 = (p1 & !(127 << 11)) | (radius_7 << 11);
        [params[0], new_p1 as f32, params[2], params[3]]
    }

    /// Returns the CPU software fallback filter matching [`Self::into_shader`].
    pub fn cpu_filter() -> CpuSubtreeFilter {
        // Retained backdrop draws compare filters by identity. All optical state is in params.
        thread_local! {
            static FILTER: CpuSubtreeFilter = CpuSubtreeFilter::new(cpu::apply);
        }
        FILTER.with(Clone::clone)
    }

    /// Returns the single-pass GPU inverse-capsule cutout shader used to mask unselected
    /// foreground items cleanly outside an active curved or elliptical droplet indicator.
    pub fn droplet_cutout_shader() -> LayerShader {
        static SHADER: OnceLock<LayerShader> = OnceLock::new();
        SHADER
            .get_or_init(|| LayerShader::new(include_str!("liquid_glass/droplet_cutout.wgsl")))
            .clone()
    }

    /// CPU software filter matching [`Self::droplet_cutout_shader`].
    pub fn apply_droplet_cutout_cpu(
        pixels: &mut [[u8; 4]],
        region: solor::FilterRegion,
        params: [f32; 4],
    ) {
        cpu::droplet::apply_cutout(pixels, region, params);
    }

    /// Returns the single-pass GPU inward edge-magnification and chromatic-prism shader used to
    /// stretch and disperse selected foreground glyphs/icons inside a clear droplet indicator.
    pub fn droplet_content_shader() -> LayerShader {
        static SHADER: OnceLock<LayerShader> = OnceLock::new();
        SHADER
            .get_or_init(|| LayerShader::new(include_str!("liquid_glass/droplet_content.wgsl")))
            .clone()
    }

    /// CPU software filter matching [`Self::droplet_content_shader`].
    pub fn apply_droplet_content_cpu(
        pixels: &mut [[u8; 4]],
        region: solor::FilterRegion,
        params: [f32; 4],
    ) {
        cpu::droplet::apply_content(pixels, region, params);
    }

    /// Records the optical backdrop pass (GPU) and matching CPU software filter onto `cx`.
    pub fn paint(self, cx: &mut PaintContext<'_>, light: GlassLight) {
        cx.backdrop_effect_with_cpu(
            self.into_shader(),
            pack_params(self, light),
            Self::cpu_filter(),
        );
    }

    /// Records the optical backdrop pass scaled symmetrically around `cx.size` without creating an
    /// isolated `Draw::Group`, keeping the live page backdrop readable during hover/press swells.
    pub fn paint_scaled(
        self,
        cx: &mut PaintContext<'_>,
        light: GlassLight,
        scale: f32,
    ) -> anyhow::Result<()> {
        let s = if scale.is_finite() {
            scale.clamp(0.5, 2.0)
        } else {
            1.0
        };
        if (s - 1.0).abs() < 1e-4 {
            self.paint(cx, light);
            return Ok(());
        }
        let w = cx.size.width.get();
        let h = cx.size.height.get();
        let dx = w * (s - 1.0) * 0.5;
        let dy = h * (s - 1.0) * 0.5;
        let scaled_glass = if self.radius.get().is_finite() && self.radius.get() < 126.0 {
            self.radius(px(self.radius.get() * s))
        } else {
            self
        };
        cx.backdrop_effect_in_with_cpu(
            Origin {
                x: px(-dx),
                y: px(-dy),
            },
            Size {
                width: px(w * s),
                height: px(h * s),
            },
            scaled_glass.into_shader(),
            pack_params(scaled_glass, light),
            Self::cpu_filter(),
        )
    }

    /// Wraps `content` in a rounded Liquid Glass container with resting studio lighting.
    pub fn apply(self, content: impl IntoElement) -> Div {
        self.apply_with_light(content, GlassLight::default())
    }

    /// Wraps `content` in a rounded Liquid Glass container driven by a fixed or signal [`GlassLight`].
    pub fn apply_with_light(
        self,
        content: impl IntoElement,
        light: impl Into<GlassLightSource>,
    ) -> Div {
        let light = light.into();
        let shader = self.into_shader();
        let cpu = Self::cpu_filter();
        div()
            .w_full()
            .h_full()
            .items_stretch()
            .rounded(self.radius)
            .shadow(Self::elevation_shadows(self.dark))
            .paint(move |cx| {
                let current = match light {
                    GlassLightSource::Fixed(value) => value,
                    GlassLightSource::Signal(signal) => *cx.read(signal)?,
                };
                cx.backdrop_effect_with_cpu(
                    shader.clone(),
                    pack_params(self, current),
                    cpu.clone(),
                );
                Ok(())
            })
            .child(content)
    }
}

#[derive(Clone, Copy, Debug)]
struct UnpackedGlass {
    tint_rgb: [f32; 3],
    tint_alpha: f32,
    radius: f32,
    pill: bool,
    convex_lens: bool,
    cap_stretch: f32,
    bevel: f32,
    refraction: f32,
    frost: f32,
    dispersion: f32,
    magnification: f32,
    rim_light: f32,
    saturation: f32,
    dark: bool,
    light: GlassLight,
}

fn clamp_unit_u6(value: f32) -> u32 {
    if value.is_finite() {
        (value.clamp(0.0, 1.0) * 63.0).round() as u32
    } else {
        0
    }
}

fn clamp_range(value: f32, min: f32, max: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        min
    }
}

pub(crate) fn pack_params(glass: LiquidGlass, light: GlassLight) -> [f32; 4] {
    let p0 = (u32::from(glass.tint.red) << 16)
        | (u32::from(glass.tint.green) << 8)
        | u32::from(glass.tint.blue);

    let tint_a_6 = ((u32::from(glass.tint.alpha) * 63 + 127) / 255).min(63);
    let raw_radius = glass.radius.get();
    let radius_7 = if glass.convex_lens {
        126
    } else if raw_radius.is_finite() && raw_radius >= 126.0 {
        127
    } else {
        clamp_range(raw_radius, 0.0, 95.0).round() as u32
    };
    let bevel_5 = clamp_range(glass.bevel.get(), 0.0, 31.0).round() as u32;
    let refract_6 = (clamp_range(glass.refraction.get(), 0.0, 31.5) * 2.0).round() as u32;
    let p1 = (tint_a_6 << 18) | (radius_7 << 11) | (bevel_5 << 6) | refract_6;

    let frost_6 = clamp_unit_u6(glass.frost);
    let disp_5 = (clamp_range(glass.dispersion, 0.0, 1.0) * 31.0).round() as u32;
    let mag_4 = (clamp_range(glass.magnification, 0.0, 0.15) * 100.0).round() as u32;
    let rim_5 = (clamp_range(glass.rim_light, 0.0, 2.0) * 15.5).round() as u32;
    let sat_3 = ((clamp_range(glass.saturation, 0.8, 1.5) - 0.8) / 0.1).round() as u32;
    let dark_1 = u32::from(glass.dark);
    let p2 = (frost_6 << 18) | (disp_5 << 13) | (mag_4 << 9) | (rim_5 << 4) | (sat_3 << 1) | dark_1;

    let lx_6 = clamp_unit_u6(light.x);
    let ly_6 = clamp_unit_u6(light.y);
    let lean_6 = clamp_unit_u6(light.cursor_lean);
    let glow_6 = clamp_unit_u6(light.press_glow);
    let p3 = (lx_6 << 18) | (ly_6 << 12) | (lean_6 << 6) | glow_6;

    [p0 as f32, p1 as f32, p2 as f32, p3 as f32]
}

fn unpack_params(params: [f32; 4]) -> UnpackedGlass {
    let p0 = params[0].max(0.0) as u32;
    let p1 = params[1].max(0.0) as u32;
    let p2 = params[2].max(0.0) as u32;
    let p3 = params[3].max(0.0) as u32;

    let radius_bits = (p1 >> 11) & 127;
    let convex_lens = (96..=126).contains(&radius_bits);
    let cap_stretch = if convex_lens {
        1.0 + (126 - radius_bits) as f32 / 30.0
    } else {
        1.0
    };
    UnpackedGlass {
        tint_rgb: [
            ((p0 >> 16) & 255) as f32 / 255.0,
            ((p0 >> 8) & 255) as f32 / 255.0,
            (p0 & 255) as f32 / 255.0,
        ],
        tint_alpha: ((p1 >> 18) & 63) as f32 / 63.0,
        radius: radius_bits as f32,
        pill: radius_bits >= 96,
        convex_lens,
        cap_stretch,
        bevel: ((p1 >> 6) & 31) as f32,
        refraction: (p1 & 63) as f32 * 0.5,
        frost: ((p2 >> 18) & 63) as f32 / 63.0,
        dispersion: ((p2 >> 13) & 31) as f32 / 31.0,
        magnification: ((p2 >> 9) & 15) as f32 * 0.01,
        rim_light: ((p2 >> 4) & 31) as f32 / 15.5,
        saturation: 0.8 + ((p2 >> 1) & 7) as f32 * 0.1,
        dark: (p2 & 1) != 0,
        light: GlassLight {
            x: ((p3 >> 18) & 63) as f32 / 63.0,
            y: ((p3 >> 12) & 63) as f32 / 63.0,
            cursor_lean: ((p3 >> 6) & 63) as f32 / 63.0,
            press_glow: (p3 & 63) as f32 / 63.0,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pack_unpack_round_trips_presets_and_extremes_without_nan() {
        let cases = [
            (LiquidGlass::regular(), GlassLight::studio()),
            (
                LiquidGlass::clear().dark(true).pill(),
                GlassLight::at(0.85, 0.15).cursor_lean(0.9).press_glow(0.8),
            ),
            (
                LiquidGlass::tinted(Rgba::new(0, 122, 255, 255)).dark(true),
                GlassLight::at(0.0, 1.0).press_glow(1.0),
            ),
            (
                LiquidGlass::regular()
                    .radius(px(-5.0))
                    .bevel(px(99.0))
                    .refraction(px(99.0))
                    .frost(2.0)
                    .dispersion(-1.0)
                    .magnification(1.0)
                    .rim_light(5.0)
                    .saturation(3.0),
                GlassLight {
                    x: f32::NAN,
                    y: f32::INFINITY,
                    cursor_lean: -0.5,
                    press_glow: 2.0,
                },
            ),
        ];

        for (glass, light) in cases {
            let packed = pack_params(glass, light);
            for v in packed {
                assert!(v.is_finite() && v >= 0.0);
            }
            let unpacked = unpack_params(packed);
            assert_eq!(unpacked.dark, glass.dark);
            assert!(unpacked.tint_alpha >= 0.0 && unpacked.tint_alpha <= 1.0);
            assert!(unpacked.frost >= 0.0 && unpacked.frost <= 1.0);
            assert!(unpacked.refraction >= 0.0 && unpacked.refraction <= 31.5);
            assert!(unpacked.light.x >= 0.0 && unpacked.light.x <= 1.0);
            assert!(unpacked.light.press_glow >= 0.0 && unpacked.light.press_glow <= 1.0);
        }

        let pill = unpack_params(pack_params(
            LiquidGlass::clear().pill(),
            GlassLight::default(),
        ));
        assert!(pill.pill);
        assert!(!pill.convex_lens);
        let lens = unpack_params(pack_params(
            LiquidGlass::clear().lens(),
            GlassLight::default(),
        ));
        assert!(lens.pill);
        assert!(lens.convex_lens);
        assert_eq!(
            LiquidGlass::regular().params(GlassLight::studio()),
            pack_params(LiquidGlass::regular(), GlassLight::studio())
        );
        let _filter = LiquidGlass::cpu_filter();
    }

    #[test]
    fn glass_spring_overshoots_underdamped_and_settles_cleanly() {
        let mut s = GlassSpring::settled(1.0);
        let mut peak = 1.0_f32;
        let mut active = true;
        for _ in 0..180 {
            active = s.step(1.04, 16.0, 0.55, 1.0 / 60.0);
            peak = peak.max(s.value);
            if !active {
                break;
            }
        }
        assert!(peak > 1.04, "underdamped spring should overshoot slightly");
        assert!(!active, "spring should settle within 3s");
        assert_eq!(s.value, 1.04);
        assert_eq!(s.velocity, 0.0);
    }

    #[test]
    fn with_radius_params_updates_only_corner_radius_bits() {
        let light = GlassLight::at(0.3, 0.7).press_glow(0.45);
        let base = LiquidGlass::regular()
            .radius(px(18.0))
            .dark(true)
            .params(light);

        let pill = unpack_params(LiquidGlass::with_radius_params(base, 127.0));
        assert!(pill.pill);
        assert!(!pill.convex_lens);
        assert!(pill.dark);
        assert!((pill.frost - LiquidGlass::regular().frost).abs() < 0.02);
        assert!((pill.light.press_glow - 0.45).abs() < 0.02);

        let rounded = unpack_params(LiquidGlass::with_radius_params(
            LiquidGlass::with_radius_params(base, 127.0),
            24.0,
        ));
        assert!(!rounded.pill);
        assert!((rounded.radius - 24.0).abs() < 0.5);
        assert!((rounded.bevel - 16.0).abs() < 0.5);
    }
}
