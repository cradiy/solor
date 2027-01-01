//! Generic optional GPU/CPU backdrop effect hook for themed widget surfaces.
use anyhow::Result;
use solor::{
    Context, CpuSubtreeFilter, Div, LayerShader, PaintContext, Signal, Styled, div,
    layout::{Origin, Size},
    px,
    style::PointerEvents,
};

/// Optional spring-driven liquid gel wobble configuration for [`SurfaceBackdrop`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BackdropMotion {
    /// Target horizontal expansion multiplier on pointer hover.
    pub hover_scale_x: f32,
    /// Target vertical expansion multiplier on pointer hover.
    pub hover_scale_y: f32,
    /// Target uniform expansion multiplier on pointer press.
    pub press_scale: f32,
}

impl BackdropMotion {
    /// Out-of-phase liquid gel hover wobble + tactile press swell tuned after Apple Liquid Glass.
    pub const fn jelly() -> Self {
        Self {
            hover_scale_x: 1.032,
            hover_scale_y: 1.044,
            press_scale: 1.145,
        }
    }
}

/// Function signature updating shader parameters for dynamic press light `(params, x, y, glow)`.
pub type BackdropLightParamsFn = fn([f32; 4], f32, f32, f32) -> [f32; 4];

/// Function signature updating shader parameters for cursor-aimed rim light
/// `(params, dir_x, dir_y, lean)`.
pub type BackdropCursorLightParamsFn = fn([f32; 4], f32, f32, f32) -> [f32; 4];

/// Function signature scaling shader parameters smoothly during fade-in or dissolve-out.
pub type BackdropFadeParamsFn = fn([f32; 4], f32) -> [f32; 4];

/// Function signature overriding the shader corner radius in logical pixels during morph transitions.
pub type BackdropRadiusParamsFn = fn([f32; 4], f32) -> [f32; 4];

/// Function signature updating horizontal elliptical end-cap stretch (`1.0..=2.0`) on a lens droplet.
pub type BackdropStretchParamsFn = fn([f32; 4], f32) -> [f32; 4];

/// CPU filter callback signature matching [`solor::subtree_filter_with_params`].
pub type SubtreeCpuFilterFn = fn(&mut [[u8; 4]], solor::FilterRegion, [f32; 4]);

/// Paired GPU/CPU foreground subtree filters attached to a clear optical droplet indicator:
/// - `exterior_cutout` masks unselected items cleanly outside the curved or elliptical droplet arc;
/// - `interior_lens` radially stretches and chromatically disperses selected items near the rim.
#[derive(Clone, Debug)]
pub struct DropletOverlay {
    /// Single-pass GPU inverse-capsule cutout shader for unselected exterior items.
    pub exterior_cutout_shader: LayerShader,
    /// Matching CPU inverse-capsule cutout callback.
    pub exterior_cutout_cpu: SubtreeCpuFilterFn,
    /// Single-pass GPU inward edge-magnification & prismatic dispersion shader for interior items.
    pub interior_lens_shader: LayerShader,
    /// Matching CPU inward edge-magnification & prismatic dispersion callback.
    pub interior_lens_cpu: SubtreeCpuFilterFn,
    /// Interior content edge-magnification bevel width in logical pixels.
    pub content_bevel: f32,
    /// Interior content peak radial pull in logical pixels.
    pub content_refraction: f32,
    /// Interior content RGB chromatic dispersion spread in logical pixels.
    pub content_dispersion: f32,
}

impl PartialEq for DropletOverlay {
    fn eq(&self, other: &Self) -> bool {
        self.exterior_cutout_shader == other.exterior_cutout_shader
            && std::ptr::fn_addr_eq(self.exterior_cutout_cpu, other.exterior_cutout_cpu)
            && self.interior_lens_shader == other.interior_lens_shader
            && std::ptr::fn_addr_eq(self.interior_lens_cpu, other.interior_lens_cpu)
            && self.content_bevel == other.content_bevel
            && self.content_refraction == other.content_refraction
            && self.content_dispersion == other.content_dispersion
    }
}

impl DropletOverlay {
    /// Packs droplet center `(cx, cy)`, half-extents `(half_w, half_h)`, and `cap_stretch`
    /// (`1.0..=2.0`) into `[f32; 4]` uniform parameters for `exterior_cutout`.
    pub fn pack_cutout_params(
        cx: f32,
        cy: f32,
        half_w: f32,
        half_h: f32,
        cap_stretch: f32,
    ) -> [f32; 4] {
        let s = if cap_stretch.is_finite() {
            cap_stretch.clamp(1.0, 2.0)
        } else {
            1.0
        };
        let s_idx = ((s - 1.0) * 100.0).round().clamp(0.0, 100.0);
        let hh = if half_h.is_finite() {
            half_h.clamp(0.0, 512.0)
        } else {
            0.0
        };
        let hw = if half_w.is_finite() {
            half_w.max(0.0)
        } else {
            0.0
        };
        [cx, cy, hw, s_idx * 1024.0 + hh]
    }
}

/// Optional GPU shader + CPU fallback backdrop filter attached by themes to widget surfaces.
#[derive(Clone, Debug)]
pub struct SurfaceBackdrop {
    /// Multi-pass or single-pass GPU backdrop shader chain.
    pub shader: LayerShader,
    /// Packed shader uniform parameters.
    pub params: [f32; 4],
    /// Optional software fallback filter executed on the CPU renderer.
    pub cpu: Option<CpuSubtreeFilter>,
    /// Symmetric horizontal surface scale multiplier (`1.0` = nominal bounds). Scaled surfaces expand
    /// without wrapping the backdrop in an isolated `Draw::Group`.
    pub scale: f32,
    /// Optional distinct vertical surface scale multiplier (`None` reuses `scale`).
    pub scale_y: Option<f32>,
    /// Optional spring-driven hover wobble and press swell behavior.
    pub motion: Option<BackdropMotion>,
    /// Optional parameter updater for dynamic press light `(x, y, glow) -> params`.
    pub light_params: Option<BackdropLightParamsFn>,
    /// Optional parameter updater for cursor-aimed rim light `(dir_x, dir_y, lean) -> params`.
    pub cursor_light_params: Option<BackdropCursorLightParamsFn>,
    /// Optional parameter updater for smooth surface fade-in/dissolve `(params, alpha) -> params`.
    pub fade_params: Option<BackdropFadeParamsFn>,
    /// Optional parameter updater overriding the corner radius in logical pixels.
    pub radius_params: Option<BackdropRadiusParamsFn>,
    /// Optional parameter updater applying horizontal elliptical water-drop stretch (`1.0..=2.0`).
    pub stretch_params: Option<BackdropStretchParamsFn>,
    /// Optional foreground subtree filters separating unselected cutout and selected prism stretch.
    pub droplet_overlay: Option<DropletOverlay>,
}

impl PartialEq for SurfaceBackdrop {
    fn eq(&self, other: &Self) -> bool {
        let eq_light = match (self.light_params, other.light_params) {
            (Some(a), Some(b)) => std::ptr::fn_addr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        let eq_cursor_light = match (self.cursor_light_params, other.cursor_light_params) {
            (Some(a), Some(b)) => std::ptr::fn_addr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        let eq_fade = match (self.fade_params, other.fade_params) {
            (Some(a), Some(b)) => std::ptr::fn_addr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        let eq_radius = match (self.radius_params, other.radius_params) {
            (Some(a), Some(b)) => std::ptr::fn_addr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        let eq_stretch = match (self.stretch_params, other.stretch_params) {
            (Some(a), Some(b)) => std::ptr::fn_addr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        self.shader == other.shader
            && self.params == other.params
            && self.cpu == other.cpu
            && self.scale == other.scale
            && self.scale_y == other.scale_y
            && self.motion == other.motion
            && eq_light
            && eq_cursor_light
            && eq_fade
            && eq_radius
            && eq_stretch
            && self.droplet_overlay == other.droplet_overlay
    }
}

impl SurfaceBackdrop {
    /// Creates a [`SurfaceBackdrop`] with no CPU fallback and unit scale.
    pub fn new(shader: impl Into<LayerShader>, params: [f32; 4]) -> Self {
        Self {
            shader: shader.into(),
            params,
            cpu: None,
            scale: 1.0,
            scale_y: None,
            motion: None,
            light_params: None,
            cursor_light_params: None,
            fade_params: None,
            radius_params: None,
            stretch_params: None,
            droplet_overlay: None,
        }
    }

    /// Attaches a matching software filter for CPU offscreen and fallback rendering.
    pub fn with_cpu(mut self, cpu: CpuSubtreeFilter) -> Self {
        self.cpu = Some(cpu);
        self
    }

    /// Sets the symmetric scale factor around the surface center (`0.5..=2.0`).
    pub fn with_scale(mut self, scale: f32) -> Self {
        self.scale = scale;
        self.scale_y = None;
        self
    }

    /// Sets independent horizontal and vertical scale multipliers around the surface center.
    pub fn with_scale_xy(mut self, scale_x: f32, scale_y: f32) -> Self {
        self.scale = scale_x;
        self.scale_y = Some(scale_y);
        self
    }

    /// Enables spring-driven hover wobble and press swell animations on supporting widgets.
    pub fn with_motion(mut self, motion: BackdropMotion) -> Self {
        self.motion = Some(motion);
        self
    }

    /// Attaches a callback updating shader parameters for dynamic press light `(x, y, glow)`.
    pub fn with_light_params(mut self, f: BackdropLightParamsFn) -> Self {
        self.light_params = Some(f);
        self
    }

    /// Attaches a callback updating shader parameters for cursor-aimed rim light
    /// `(dir_x, dir_y, lean)`.
    pub fn with_cursor_light_params(mut self, f: BackdropCursorLightParamsFn) -> Self {
        self.cursor_light_params = Some(f);
        self
    }

    /// Attaches a callback scaling shader parameters smoothly during fade-in or dissolve-out.
    pub fn with_fade_params(mut self, f: BackdropFadeParamsFn) -> Self {
        self.fade_params = Some(f);
        self
    }

    /// Attaches a callback overriding the packed corner radius during morph transitions.
    pub fn with_radius_params(mut self, f: BackdropRadiusParamsFn) -> Self {
        self.radius_params = Some(f);
        self
    }

    /// Attaches a callback updating horizontal elliptical end-cap stretch (`1.0..=2.0`) during fast motion.
    pub fn with_stretch_params(mut self, f: BackdropStretchParamsFn) -> Self {
        self.stretch_params = Some(f);
        self
    }

    /// Attaches foreground subtree cutout and content-prism filters for optical droplet indicators.
    pub fn with_droplet_overlay(mut self, overlay: DropletOverlay) -> Self {
        self.droplet_overlay = Some(overlay);
        self
    }

    /// Records the backdrop pass over the current paint context bounds.
    pub fn paint(&self, cx: &mut PaintContext<'_>) -> Result<()> {
        self.paint_in(cx, Origin::default(), cx.size)
    }

    /// Records the backdrop pass within an explicit local rectangle (`origin`, `size`).
    pub fn paint_in(&self, cx: &mut PaintContext<'_>, origin: Origin, size: Size) -> Result<()> {
        self.paint_in_scaled(
            cx,
            origin,
            size,
            self.scale,
            self.scale_y.unwrap_or(self.scale),
        )
    }

    /// Records the backdrop pass within (`origin`, `size`) using explicit `(scale_x, scale_y)`.
    pub fn paint_in_scaled(
        &self,
        cx: &mut PaintContext<'_>,
        origin: Origin,
        size: Size,
        scale_x: f32,
        scale_y: f32,
    ) -> Result<()> {
        self.paint_in_transformed(cx, origin, size, scale_x, scale_y, None, 1.0)
    }

    /// Records the backdrop pass within (`origin`, `size`) with explicit scale, optional dynamic
    /// press light `(x, y, glow)`, and surface fade (`0.0..=1.0`).
    #[allow(clippy::too_many_arguments)]
    pub fn paint_in_transformed(
        &self,
        cx: &mut PaintContext<'_>,
        origin: Origin,
        size: Size,
        scale_x: f32,
        scale_y: f32,
        light: Option<(f32, f32, f32)>,
        fade: f32,
    ) -> Result<()> {
        self.paint_in_morphed_scaled(cx, origin, size, scale_x, scale_y, None, 1.0, light, fade)
    }

    /// Records the backdrop pass within (`origin`, `size`) with explicit `(scale_x, scale_y)`,
    /// elliptical end-cap stretch (`1.0..=2.0`), optional dynamic press light, and fade (`0..=1`).
    #[allow(clippy::too_many_arguments)]
    pub fn paint_in_deformed(
        &self,
        cx: &mut PaintContext<'_>,
        origin: Origin,
        size: Size,
        scale_x: f32,
        scale_y: f32,
        cap_stretch: f32,
        light: Option<(f32, f32, f32)>,
        fade: f32,
    ) -> Result<()> {
        self.paint_in_morphed_scaled(
            cx,
            origin,
            size,
            scale_x,
            scale_y,
            None,
            cap_stretch,
            light,
            fade,
        )
    }

    /// Records the backdrop pass within (`origin`, `size`) with optional dynamic corner radius
    /// override (`Some(127.0)` for pill, or logical px), optional press light, and fade (`0..=1`).
    #[allow(clippy::too_many_arguments)]
    pub fn paint_in_morphed(
        &self,
        cx: &mut PaintContext<'_>,
        origin: Origin,
        size: Size,
        radius_override: Option<f32>,
        light: Option<(f32, f32, f32)>,
        fade: f32,
    ) -> Result<()> {
        self.paint_in_morphed_scaled(
            cx,
            origin,
            size,
            1.0,
            1.0,
            radius_override,
            1.0,
            light,
            fade,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_in_morphed_scaled(
        &self,
        cx: &mut PaintContext<'_>,
        origin: Origin,
        size: Size,
        scale_x: f32,
        scale_y: f32,
        radius_override: Option<f32>,
        cap_stretch: f32,
        light: Option<(f32, f32, f32)>,
        fade: f32,
    ) -> Result<()> {
        let fade = if fade.is_finite() {
            fade.clamp(0.0, 1.0)
        } else {
            1.0
        };
        if fade <= 0.01 {
            return Ok(());
        }
        let w = size.width.get();
        let h = size.height.get();
        if !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 {
            return Ok(());
        }
        let sx = if scale_x.is_finite() {
            scale_x.clamp(0.5, 2.0)
        } else {
            1.0
        };
        let sy = if scale_y.is_finite() {
            scale_y.clamp(0.5, 2.0)
        } else {
            1.0
        };
        let (draw_origin, draw_size) = if (sx - 1.0).abs() < 1e-4 && (sy - 1.0).abs() < 1e-4 {
            (origin, size)
        } else {
            let dx = w * (sx - 1.0) * 0.5;
            let dy = h * (sy - 1.0) * 0.5;
            (
                Origin {
                    x: px(origin.x.get() - dx),
                    y: px(origin.y.get() - dy),
                },
                Size {
                    width: px(w * sx),
                    height: px(h * sy),
                },
            )
        };
        let mut params = self.params;
        if let Some(update_cursor_light) = self.cursor_light_params
            && let Some(mouse) = cx.mouse_position()?
        {
            let view_bounds = cx.view_bounds();
            let center_x =
                view_bounds.origin.x.get() + draw_origin.x.get() + draw_size.width.get() * 0.5;
            let center_y =
                view_bounds.origin.y.get() + draw_origin.y.get() + draw_size.height.get() * 0.5;
            let dx = mouse.x.get() - center_x;
            let dy = mouse.y.get() - center_y;
            let dist = dx.hypot(dy);
            if dist > 0.5 {
                // Quantize direction to 3° increments (matches 6-bit packed direction precision)
                // so distant controls do not churn on sub-step mouse jitter.
                const STEPS_PER_PI: f32 = 60.0;
                let aim = (dy.atan2(dx) * (STEPS_PER_PI / std::f32::consts::PI)).round()
                    * (std::f32::consts::PI / STEPS_PER_PI);
                let edge_dx = (dx.abs() - draw_size.width.get() * 0.5).max(0.0);
                let edge_dy = (dy.abs() - draw_size.height.get() * 0.5).max(0.0);
                let edge_dist = edge_dx.hypot(edge_dy);
                let near = 1.0 - (edge_dist / 220.0).clamp(0.0, 1.0);
                let lean = 0.45 + 0.35 * near * near;
                params = update_cursor_light(params, aim.cos(), aim.sin(), lean);
            }
        }
        if let (Some((lx, ly, glow)), Some(update_light)) = (light, self.light_params) {
            params = update_light(params, lx, ly, glow);
        }
        if let (Some(radius), Some(update_radius)) = (radius_override, self.radius_params) {
            params = update_radius(params, radius);
        }
        if cap_stretch > 1.005
            && let Some(update_stretch) = self.stretch_params
        {
            params = update_stretch(params, cap_stretch);
        }
        if fade < 0.999
            && let Some(update_fade) = self.fade_params
        {
            params = update_fade(params, fade);
        }
        match &self.cpu {
            Some(cpu) => cx.backdrop_effect_in_with_cpu(
                draw_origin,
                draw_size,
                self.shader.clone(),
                params,
                cpu.clone(),
            ),
            None => cx.backdrop_effect_in(draw_origin, draw_size, self.shader.clone(), params),
        }
    }
}

/// Lazily mounts a zero-cost background [`SurfaceBackdrop`] child before foreground widget content.
///
/// When `get_backdrop` evaluates to `None`, no extra element node is mounted.
pub(crate) fn attach_surface_backdrop<S: 'static>(
    mut node: Div,
    style_sig: Signal<S>,
    get_backdrop: fn(&S) -> Option<&SurfaceBackdrop>,
    cx: &mut Context<'_>,
) -> Div {
    let has_backdrop = cx
        .derived(move |r| Ok(get_backdrop(r.read(style_sig)?).is_some()))
        .expect("surface backdrop visibility");
    if node
        .style()
        .layout
        .as_deref()
        .and_then(|l| l.position)
        .is_none()
    {
        node = node.relative();
    }
    node.child_when(has_backdrop, move || {
        div()
            .absolute()
            .inset(px(0.0))
            .pointer_events(PointerEvents::None)
            .paint(move |paint_cx| {
                let state = paint_cx.read(style_sig)?;
                if let Some(backdrop) = get_backdrop(state) {
                    backdrop.paint(paint_cx)?;
                }
                Ok(())
            })
    })
}
