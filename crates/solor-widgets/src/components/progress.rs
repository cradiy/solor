//! Accessible, theme-aware [`Progress`] indicator widget supporting linear bars,
//! circular rings, determinate progress, and animated indeterminate states.
use std::{
    cell::Cell,
    f32::consts::{FRAC_PI_2, TAU},
    rc::Rc,
    time::Duration,
};

use anyhow::Result;
use solor::{
    AbsoluteLength, Context, Fill, IntoElement, Length, ReadContext, Render, Rgba, SharedString,
    Signal, Styled, div,
    layout::{Origin, Size},
    px, rgb,
    semantics::Role,
    style::{Corners, Property},
    text,
};

use super::shared::{
    PatchValidationCache, build_resolve_context, build_state_selector, circle_points,
    read_dynamic_style, resolve_material_mode, resolve_with_layers, resolved_color,
    resolved_opacity, resolved_px, validate_component_style,
};
use crate::{
    style::{ControlSize, MaterialMode, Part, Resolved, StylePatch, WidgetStyled},
    theme::{
        MaterialPreference, ResolveContext, StyleError, ThemeRuntime, ThemeScope, resolve_runtime,
        resolve_scope_stack,
    },
};

/// Visual geometry presented by [`Progress`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ProgressShape {
    /// Horizontal progress bar with an optional trailing percentage label.
    #[default]
    Bar,
    /// Circular progress ring with an optional centered percentage label.
    Ring,
    /// Material 3 Expressive horizontal wavy progress indicator.
    Wavy,
    /// Circular wavy progress indicator with a flowing radial sine wave (flattens when paused).
    WavyRing,
}

/// Sub-part selectors exposed by [`Progress`] through [`WidgetStyled::part`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ProgressPart {
    /// Background track bar or ring stroke.
    Track,
    /// Active filled indicator segment or arc.
    Fill,
    /// Optional numeric percentage label text.
    Label,
}

impl Part for ProgressPart {
    fn name(&self) -> &str {
        match self {
            Self::Track => "track",
            Self::Fill => "fill",
            Self::Label => "label",
        }
    }
}

#[derive(Clone)]
enum ProgressValueSource {
    Fixed(Option<f32>),
    SignalF32(Signal<f32>),
    SignalF64(Signal<f64>),
    SignalOptF32(Signal<Option<f32>>),
    SignalOptF64(Signal<Option<f64>>),
    PropertyF32(Property<f32>),
    PropertyF64(Property<f64>),
}

/// Reactive determinate (`0.0..=1.0`) or indeterminate (`None`) progress source passed to [`Progress::new`].
#[derive(Clone)]
pub struct ProgressValue(ProgressValueSource);

fn normalize_f64(value: f64) -> Option<f32> {
    value.is_finite().then_some((value as f32).clamp(0.0, 1.0))
}

fn normalize_f32(value: f32) -> Option<f32> {
    value.is_finite().then_some(value.clamp(0.0, 1.0))
}

impl ProgressValue {
    fn read(&self, r: &ReadContext<'_>) -> Result<Option<f32>> {
        Ok(match &self.0 {
            ProgressValueSource::Fixed(v) => *v,
            ProgressValueSource::SignalF32(sig) => normalize_f32(*r.read(*sig)?),
            ProgressValueSource::SignalF64(sig) => normalize_f64(*r.read(*sig)?),
            ProgressValueSource::SignalOptF32(sig) => r.read(*sig)?.and_then(normalize_f32),
            ProgressValueSource::SignalOptF64(sig) => r.read(*sig)?.and_then(normalize_f64),
            ProgressValueSource::PropertyF32(prop) => normalize_f32(r.read_prop(prop)?),
            ProgressValueSource::PropertyF64(prop) => normalize_f64(r.read_prop(prop)?),
        })
    }

    fn always_has_numeric(&self) -> bool {
        match &self.0 {
            ProgressValueSource::Fixed(v) => v.is_some(),
            ProgressValueSource::SignalF32(_)
            | ProgressValueSource::SignalF64(_)
            | ProgressValueSource::PropertyF32(_)
            | ProgressValueSource::PropertyF64(_) => true,
            ProgressValueSource::SignalOptF32(_) | ProgressValueSource::SignalOptF64(_) => false,
        }
    }
}

/// Conversions into a reactive [`ProgressValue`] accepted by [`Progress::new`].
pub trait IntoProgressValue {
    /// Converts `self` into a normalized progress source (`0.0..=1.0` or indeterminate `None`).
    fn into_progress_value(self) -> ProgressValue;
}

impl IntoProgressValue for ProgressValue {
    fn into_progress_value(self) -> ProgressValue {
        self
    }
}

impl IntoProgressValue for f32 {
    fn into_progress_value(self) -> ProgressValue {
        ProgressValue(ProgressValueSource::Fixed(normalize_f32(self)))
    }
}

impl IntoProgressValue for f64 {
    fn into_progress_value(self) -> ProgressValue {
        ProgressValue(ProgressValueSource::Fixed(normalize_f64(self)))
    }
}

impl IntoProgressValue for Option<f32> {
    fn into_progress_value(self) -> ProgressValue {
        ProgressValue(ProgressValueSource::Fixed(self.and_then(normalize_f32)))
    }
}

impl IntoProgressValue for Option<f64> {
    fn into_progress_value(self) -> ProgressValue {
        ProgressValue(ProgressValueSource::Fixed(self.and_then(normalize_f64)))
    }
}

impl IntoProgressValue for Signal<f32> {
    fn into_progress_value(self) -> ProgressValue {
        ProgressValue(ProgressValueSource::SignalF32(self))
    }
}

impl IntoProgressValue for Signal<f64> {
    fn into_progress_value(self) -> ProgressValue {
        ProgressValue(ProgressValueSource::SignalF64(self))
    }
}

impl IntoProgressValue for Signal<Option<f32>> {
    fn into_progress_value(self) -> ProgressValue {
        ProgressValue(ProgressValueSource::SignalOptF32(self))
    }
}

impl IntoProgressValue for Signal<Option<f64>> {
    fn into_progress_value(self) -> ProgressValue {
        ProgressValue(ProgressValueSource::SignalOptF64(self))
    }
}

impl IntoProgressValue for Property<f32> {
    fn into_progress_value(self) -> ProgressValue {
        ProgressValue(ProgressValueSource::PropertyF32(self))
    }
}

impl IntoProgressValue for Property<f64> {
    fn into_progress_value(self) -> ProgressValue {
        ProgressValue(ProgressValueSource::PropertyF64(self))
    }
}

#[derive(Clone, Debug, PartialEq)]
struct ProgressVisual {
    graphic_width: Length,
    graphic_height: Length,
    gap: AbsoluteLength,
    opacity: f32,
    thickness: f32,
    track_radius: f32,
    track_fill: Fill,
    track_color: Rgba,
    fill_fill: Fill,
    fill_color: Rgba,
    label_fg: Rgba,
    label_font_size: AbsoluteLength,
    label_font_weight: u16,
    animate_indeterminate: bool,
}

impl ProgressVisual {
    fn error_fallback(shape: ProgressShape) -> Self {
        let err = rgb(0xb91c1c);
        let is_ring = matches!(shape, ProgressShape::Ring | ProgressShape::WavyRing);
        Self {
            graphic_width: Length::from(px(if is_ring { 52.0 } else { 240.0 })),
            graphic_height: Length::from(px(if is_ring { 52.0 } else { 12.0 })),
            gap: px(10.0).into(),
            opacity: 1.0,
            thickness: 6.0,
            track_radius: 999.0,
            track_fill: Fill::Solid(rgb(0xe5e7eb)),
            track_color: rgb(0xe5e7eb),
            fill_fill: Fill::Solid(err),
            fill_color: err,
            label_fg: err,
            label_font_size: px(12.5).into(),
            label_font_weight: 500,
            animate_indeterminate: false,
        }
    }
}

fn progress_recipe_name(shape: ProgressShape) -> &'static str {
    match shape {
        ProgressShape::Bar | ProgressShape::Wavy => "progress",
        ProgressShape::Ring | ProgressShape::WavyRing => "progress_ring",
    }
}

#[allow(clippy::too_many_arguments)]
fn compute_progress_visual(
    r: &ReadContext<'_>,
    runtime: ThemeRuntime,
    ancestor_scopes: &[ThemeScope],
    instance_scopes: &[ThemeScope],
    variant: Option<&str>,
    size: Option<ControlSize>,
    instance_patch: &StylePatch,
    validation_cache: &PatchValidationCache,
    dynamic_patch: Option<Signal<StylePatch>>,
    material_pref: MaterialPreference,
    indeterminate_sig: Signal<bool>,
    shape: ProgressShape,
    animated: bool,
) -> Result<ProgressVisual> {
    let state = r.read(runtime.state_signal())?;
    let indeterminate = *r.read(indeterminate_sig)?;
    let material_mode = resolve_material_mode(r, runtime, material_pref)?;
    let dynamic_style = read_dynamic_style(r, dynamic_patch)?;

    let build_visual = || -> std::result::Result<ProgressVisual, StyleError> {
        let recipe = state.styles.recipe(progress_recipe_name(shape))?;
        let part_names = ["track", "fill", "label"];
        if recipe
            .parts
            .iter()
            .any(|part| !part_names.contains(&part.as_str()))
        {
            return Err(StyleError::new(
                "progress.parts",
                "unsupported progress part",
            ));
        }

        let context = build_resolve_context(state, ancestor_scopes, instance_scopes)?;
        validation_cache.validate(state.revision, instance_patch, &context, &part_names)?;
        if let Some(dynamic) = dynamic_style {
            dynamic.validate(&context, &part_names)?;
        }

        let states = build_state_selector(false, false, false, false, false, indeterminate);
        let size_layer = recipe.size(size);

        let root = resolve_with_layers(
            recipe,
            variant,
            material_mode,
            size_layer,
            instance_patch,
            dynamic_style,
            &context,
            &states,
            None,
        )?;
        let track = resolve_with_layers(
            recipe,
            variant,
            material_mode,
            size_layer,
            instance_patch,
            dynamic_style,
            &context,
            &states,
            Some("track"),
        )?;
        let fill = resolve_with_layers(
            recipe,
            variant,
            material_mode,
            size_layer,
            instance_patch,
            dynamic_style,
            &context,
            &states,
            Some("fill"),
        )?;
        let label = resolve_with_layers(
            recipe,
            variant,
            material_mode,
            size_layer,
            instance_patch,
            dynamic_style,
            &context,
            &states,
            Some("label"),
        )?;

        let transparent = Rgba::new(0, 0, 0, 0);
        let fill_pair = |gradient: &Option<crate::style::ResolvedGradient>,
                         bg: &Resolved<Rgba>,
                         default: Rgba| {
            let color = resolved_color(bg, default);
            let fill = if let Some(grad) = gradient {
                Fill::Gradient(grad.to_solor(0.0))
            } else {
                Fill::Solid(color)
            };
            (fill, color)
        };

        let (track_fill, track_color) =
            fill_pair(&track.background_gradient, &track.background, transparent);
        let (fill_fill, fill_color) = fill_pair(
            &fill.background_gradient,
            &fill.background,
            Rgba::new(22, 119, 255, 255),
        );

        let is_ring = matches!(shape, ProgressShape::Ring | ProgressShape::WavyRing);
        let default_w = if is_ring { 52.0 } else { 240.0 };
        let thickness = resolved_px(&track.height, if is_ring { 5.0 } else { 6.0 })
            .get()
            .max(2.0);
        let default_h = match shape {
            ProgressShape::Ring | ProgressShape::WavyRing => 52.0,
            ProgressShape::Wavy => (thickness + 10.0).max(16.0),
            ProgressShape::Bar => thickness.max(12.0),
        };

        let graphic_w = match root.width {
            Resolved::Value(v) => v,
            _ => px(default_w),
        };
        let graphic_h = match root.height {
            Resolved::Value(v) => v,
            _ => px(default_h),
        };

        let root_fg = resolved_color(&root.foreground, Rgba::new(32, 33, 38, 255));
        let root_font_size = resolved_px(&root.font_size, 12.5);
        let root_font_weight = root.font_weight.unwrap_or(500);

        Ok(ProgressVisual {
            graphic_width: Length::from(graphic_w),
            graphic_height: Length::from(graphic_h),
            gap: resolved_px(&root.gap, 10.0).into(),
            opacity: resolved_opacity(&root.opacity, 1.0),
            thickness,
            track_radius: resolved_px(&track.radius, thickness * 0.5).get().max(0.0),
            track_fill,
            track_color,
            fill_fill,
            fill_color,
            label_fg: resolved_color(&label.foreground, root_fg),
            label_font_size: resolved_px(&label.font_size, root_font_size.get()).into(),
            label_font_weight: label.font_weight.unwrap_or(root_font_weight),
            animate_indeterminate: animated && !state.reduced_motion,
        })
    };

    Ok(match build_visual() {
        Ok(visual) => visual,
        Err(error) => {
            log::warn!("Progress style error: {error}");
            ProgressVisual::error_fallback(shape)
        }
    })
}

/// Non-interactive determinate or indeterminate progress bar/ring indicator.
pub struct Progress {
    value: ProgressValue,
    shape: ProgressShape,
    show_value: bool,
    animated: Property<bool>,
    accessible_label: Option<Property<SharedString>>,
    variant: Option<String>,
    size: Option<ControlSize>,
    material: MaterialPreference,
    scopes: Vec<ThemeScope>,
    theme: Option<ThemeRuntime>,
    style: StylePatch,
    dynamic_style: Option<Signal<StylePatch>>,
}

impl Progress {
    /// Creates a progress indicator displaying `value` (`0.0..=1.0`, or `None` / non-finite for indeterminate).
    pub fn new(value: impl IntoProgressValue) -> Self {
        Self {
            value: value.into_progress_value(),
            shape: ProgressShape::Bar,
            show_value: false,
            animated: true.into(),
            accessible_label: None,
            variant: None,
            size: None,
            material: MaterialPreference::Follow,
            scopes: Vec::new(),
            theme: None,
            style: StylePatch::default(),
            dynamic_style: None,
        }
    }

    /// Chooses linear [`ProgressShape::Bar`] or circular [`ProgressShape::Ring`] rendering.
    pub fn shape(mut self, shape: ProgressShape) -> Self {
        self.shape = shape;
        self
    }

    /// Controls whether a percentage label (`"42%"`) is rendered while determinate.
    pub fn show_value(mut self, show: bool) -> Self {
        self.show_value = show;
        self
    }

    /// Controls whether indeterminate or wavy progress animates continuously (`true` by default).
    ///
    /// For [`ProgressShape::Wavy`], setting this to `false` flattens the wave into a straight
    /// track and stops requesting animation frames, matching Material 3's paused state.
    pub fn animated(mut self, animated: impl Into<Property<bool>>) -> Self {
        self.animated = animated.into();
        self
    }

    /// Sets the accessible label exposed on the [`Role::ProgressBar`] node.
    pub fn accessible_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }

    /// Alias for [`Self::accessible_label`] setting the assistive label.
    pub fn label(self, label: impl Into<Property<SharedString>>) -> Self {
        self.accessible_label(label)
    }

    /// Selects a named recipe variant (such as `"success"`, `"warning"`, or `"error"`).
    pub fn variant(mut self, variant: impl Into<String>) -> Self {
        self.variant = Some(variant.into());
        self
    }

    /// Selects a preset control size (`Sm`, `Md`, or `Lg`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = Some(size);
        self
    }

    /// Pins this progress indicator to a fixed [`MaterialMode`].
    pub fn material_mode(mut self, mode: MaterialMode) -> Self {
        self.material = MaterialPreference::Fixed(mode);
        self
    }

    /// Binds a reactive `Option<MaterialMode>` signal (`None` follows global material).
    pub fn material_mode_signal(mut self, signal: Signal<Option<MaterialMode>>) -> Self {
        self.material = MaterialPreference::Dynamic(signal);
        self
    }

    /// Pushes an instance-level [`ThemeScope`] override.
    pub fn scope(mut self, scope: ThemeScope) -> Self {
        self.scopes.push(scope);
        self
    }

    /// Overrides the [`ThemeRuntime`] instead of reading the nearest ancestor [`crate::provide_theme`].
    pub fn theme(mut self, runtime: ThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Attaches a live reactive [`StylePatch`] signal layered above static overrides.
    pub fn dynamic_style(mut self, patch: Signal<StylePatch>) -> Self {
        self.dynamic_style = Some(patch);
        self
    }

    /// Validates this progress indicator's scopes, instance style patch, and optional variant.
    pub fn validate(
        &self,
        context: &ResolveContext<'_>,
        styles: &crate::style::ComponentStyles,
    ) -> std::result::Result<(), StyleError> {
        validate_component_style(
            context,
            styles,
            progress_recipe_name(self.shape),
            &["track", "fill", "label"],
            &self.scopes,
            &self.style,
            self.variant.as_deref(),
        )
    }
}

impl WidgetStyled for Progress {
    type Part = ProgressPart;

    fn style_mut(&mut self) -> &mut StylePatch {
        &mut self.style
    }
}

impl Render for Progress {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_runtime(cx, self.theme);
        let ancestor_scopes = resolve_scope_stack(cx).unwrap_or_else(|| Rc::from([]));
        let has_numeric = self.value.always_has_numeric();
        let value = self.value;
        let normalized = cx
            .derived(move |r| value.read(r))
            .expect("progress normalized signal");
        let is_indeterminate = cx
            .derived(move |r| Ok(r.read(normalized)?.is_none()))
            .expect("progress indeterminate signal");
        let show_value = self.show_value;
        let show_pct = cx
            .derived(move |r| Ok(show_value && r.read(normalized)?.is_some()))
            .expect("progress show_pct signal");
        let pct_text = cx
            .derived(move |r| match *r.read(normalized)? {
                Some(v) => Ok(SharedString::from(format!(
                    "{}%",
                    (v * 100.0).round() as u32
                ))),
                None => Ok(SharedString::from_static("")),
            })
            .expect("progress pct_text signal");

        let shape = self.shape;
        let animated = self.animated;
        let variant = self.variant;
        let size = self.size;
        let instance_scopes = self.scopes;
        let instance_patch = self.style;
        let dynamic_patch = self.dynamic_style;
        let material_pref = self.material;
        let validation_cache = PatchValidationCache::default();

        let visual = cx
            .derived(move |r| {
                let is_animated = r.read_prop(&animated)?;
                compute_progress_visual(
                    r,
                    runtime,
                    &ancestor_scopes,
                    &instance_scopes,
                    variant.as_deref(),
                    size,
                    &instance_patch,
                    &validation_cache,
                    dynamic_patch,
                    material_pref,
                    is_indeterminate,
                    shape,
                    is_animated,
                )
            })
            .expect("progress derived visual signal");

        let phase = cx.signal(0.25_f32);
        let phase_active = cx
            .derived(move |r| {
                let indeterminate = *r.read(is_indeterminate)?;
                let wavy_moving = matches!(shape, ProgressShape::Wavy | ProgressShape::WavyRing)
                    && r.read(normalized)?.is_some_and(|v| v > 0.0 && v < 1.0);
                Ok((indeterminate || wavy_moving) && r.read(visual)?.animate_indeterminate)
            })
            .expect("progress phase_active signal");
        let anim_start = Rc::new(Cell::new(None::<Duration>));

        let graphic = div()
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink(0.0)
            .w(Property::from_signal(visual, |v| v.graphic_width))
            .h(Property::from_signal(visual, |v| v.graphic_height))
            .paint(move |paint_cx| {
                let v = paint_cx.read(visual)?.clone();
                let current_val = *paint_cx.read(normalized)?;
                let cur_phase = if v.animate_indeterminate {
                    *paint_cx.read(phase)?
                } else {
                    0.25
                };
                let w = paint_cx.size.width.get();
                let h = paint_cx.size.height.get();
                if w <= 0.0 || h <= 0.0 {
                    return Ok(());
                }

                match shape {
                    ProgressShape::Bar => {
                        let thickness = v.thickness.min(h).min(w);
                        if thickness <= 0.0 {
                            return Ok(());
                        }
                        let y = (h - thickness) * 0.5;
                        let radius = v.track_radius.min(thickness * 0.5);
                        paint_cx.fill_rounded_rect(
                            Origin {
                                x: px(0.0),
                                y: px(y),
                            },
                            Size {
                                width: px(w),
                                height: px(thickness),
                            },
                            Corners::all(px(radius)),
                            v.track_fill,
                        )?;

                        let (start_frac, end_frac) = match current_val {
                            Some(val) => (0.0, val),
                            None => {
                                let center = (1.0 - (cur_phase * TAU).cos()) * 0.5;
                                (center * 0.68, center * 0.68 + 0.32)
                            }
                        };
                        if end_frac > start_frac {
                            let fill_w = (w * (end_frac - start_frac)).max(0.0);
                            if fill_w > 0.0 {
                                paint_cx.fill_rounded_rect(
                                    Origin {
                                        x: px(w * start_frac),
                                        y: px(y),
                                    },
                                    Size {
                                        width: px(fill_w),
                                        height: px(thickness),
                                    },
                                    Corners::all(px(radius.min(fill_w * 0.5))),
                                    v.fill_fill,
                                )?;
                            }
                        }
                    }
                    ProgressShape::Wavy => {
                        let stroke = v.thickness.min(h * 0.45).max(2.0);
                        let cap_r = stroke * 0.5;
                        let center_y = h * 0.5;
                        let amp = ((h - stroke) * 0.42).clamp(2.0, 4.0);
                        let wavelength = 28.0_f32;
                        let gap = 6.0_f32;

                        let (start_frac, end_frac) = match current_val {
                            Some(val) => (0.0, val),
                            None => {
                                let center = (1.0 - (cur_phase * TAU).cos()) * 0.5;
                                (center * 0.65, center * 0.65 + 0.35)
                            }
                        };

                        let active_start = (w * start_frac + cap_r).min(w - cap_r);
                        let active_end = (w * end_frac - cap_r).max(0.0);

                        // Active segment: flowing sine wave when active, flattened straight bar when paused or complete.
                        let wave_flowing = v.animate_indeterminate
                            && current_val.is_none_or(|val| val > 0.0 && val < 1.0);
                        if active_end > active_start + 1.0 {
                            if wave_flowing {
                                let span = active_end - active_start;
                                let steps = (span / 3.0).ceil().max(4.0) as usize;
                                let pts: Vec<Origin> = (0..=steps)
                                    .map(|i| {
                                        let t = i as f32 / steps as f32;
                                        let x = active_start + span * t;
                                        // Smoothly damp wave amplitude at the end so it meets the gap cleanly.
                                        let edge = ((active_end - x) / 6.0).clamp(0.0, 1.0);
                                        let y = center_y
                                            + amp
                                                * edge
                                                * ((x / wavelength - cur_phase) * TAU).sin();
                                        Origin { x: px(x), y: px(y) }
                                    })
                                    .collect();
                                if let Some(&first) = pts.first() {
                                    paint_cx.fill_circle(first, px(cap_r), v.fill_color)?;
                                }
                                if let Some(&last) = pts.last() {
                                    paint_cx.fill_circle(last, px(cap_r), v.fill_color)?;
                                }
                                paint_cx.stroke_polyline(pts, px(stroke), v.fill_color)?;
                            } else {
                                let bar_x = w * start_frac;
                                let bar_w = (w * end_frac - bar_x).max(0.0);
                                if bar_w > 0.0 {
                                    paint_cx.fill_rounded_rect(
                                        Origin {
                                            x: px(bar_x),
                                            y: px(center_y - stroke * 0.5),
                                        },
                                        Size {
                                            width: px(bar_w),
                                            height: px(stroke),
                                        },
                                        Corners::all(px(cap_r.min(bar_w * 0.5))),
                                        v.fill_fill,
                                    )?;
                                }
                            }
                        }

                        // Straight inactive track after the gap.
                        let inactive_start = if end_frac > 0.0 {
                            (w * end_frac + gap).clamp(0.0, w)
                        } else {
                            0.0
                        };
                        let inactive_w = (w - inactive_start).max(0.0);
                        if inactive_w > 0.0 {
                            let y = center_y - stroke * 0.5;
                            let r = v.track_radius.min(cap_r).min(inactive_w * 0.5);
                            paint_cx.fill_rounded_rect(
                                Origin {
                                    x: px(inactive_start),
                                    y: px(y),
                                },
                                Size {
                                    width: px(inactive_w),
                                    height: px(stroke),
                                },
                                Corners::all(px(r)),
                                v.track_fill.clone(),
                            )?;
                            // Material 3 end-stop dot on the inactive track.
                            if current_val.is_some() && inactive_w >= stroke * 2.5 {
                                paint_cx.fill_circle(
                                    Origin {
                                        x: px(w - cap_r),
                                        y: px(center_y),
                                    },
                                    px(cap_r),
                                    v.fill_color,
                                )?;
                            }
                        }

                        // Leading inactive segment for indeterminate wavy progress.
                        if current_val.is_none() && start_frac > 0.0 {
                            let lead_w = (w * start_frac - gap).max(0.0);
                            if lead_w > 0.0 {
                                let y = center_y - stroke * 0.5;
                                let r = v.track_radius.min(cap_r).min(lead_w * 0.5);
                                paint_cx.fill_rounded_rect(
                                    Origin {
                                        x: px(0.0),
                                        y: px(y),
                                    },
                                    Size {
                                        width: px(lead_w),
                                        height: px(stroke),
                                    },
                                    Corners::all(px(r)),
                                    v.track_fill,
                                )?;
                            }
                        }
                    }
                    ProgressShape::Ring | ProgressShape::WavyRing => {
                        let diameter = w.min(h);
                        let stroke = v.thickness.min(diameter * 0.4).max(1.5);
                        let is_wavy_ring = shape == ProgressShape::WavyRing
                            && v.animate_indeterminate
                            && current_val.is_none_or(|val| val > 0.0 && val < 1.0);
                        let wave_amp = if is_wavy_ring {
                            (diameter * 0.055).clamp(1.6, 2.8)
                        } else {
                            0.0
                        };
                        let ring_radius = (diameter - stroke) * 0.5 - wave_amp;
                        if ring_radius <= 0.0 {
                            return Ok(());
                        }
                        let cx_pt = w * 0.5;
                        let cy_pt = h * 0.5;
                        let cap_r = stroke * 0.5;

                        let full_ring = circle_points(cx_pt, cy_pt, ring_radius, 48);
                        paint_cx.stroke_polygon(full_ring, px(stroke), v.track_color)?;

                        let (start_angle, sweep) = match current_val {
                            Some(val) => (-FRAC_PI_2, val * TAU),
                            None => (
                                cur_phase * TAU - FRAC_PI_2,
                                (0.20 + 0.22 * (1.0 - (cur_phase * TAU).cos()) * 0.5) * TAU,
                            ),
                        };
                        if sweep >= TAU - 1e-3 && !is_wavy_ring {
                            let arc_pts = circle_points(cx_pt, cy_pt, ring_radius, 48);
                            paint_cx.stroke_polygon(arc_pts, px(stroke), v.fill_color)?;
                        } else if sweep > 1e-3 {
                            let sample_count = if is_wavy_ring { 72.0 } else { 48.0 };
                            let steps = ((sweep / TAU) * sample_count).ceil().max(6.0) as usize;
                            let lobes = 8.0_f32;
                            let pts: Vec<Origin> = (0..=steps)
                                .map(|i| {
                                    let t = i as f32 / steps as f32;
                                    let angle = start_angle + sweep * t;
                                    let edge = if is_wavy_ring {
                                        let lead = (t * 8.0).clamp(0.0, 1.0);
                                        let trail = ((1.0 - t) * 8.0).clamp(0.0, 1.0);
                                        lead.min(trail)
                                    } else {
                                        0.0
                                    };
                                    let r = ring_radius
                                        + wave_amp
                                            * edge
                                            * (lobes * angle - cur_phase * TAU * 2.0).sin();
                                    Origin {
                                        x: px(cx_pt + r * angle.cos()),
                                        y: px(cy_pt + r * angle.sin()),
                                    }
                                })
                                .collect();
                            if is_wavy_ring {
                                if let Some(&first) = pts.first() {
                                    paint_cx.fill_circle(first, px(cap_r), v.fill_color)?;
                                }
                                if let Some(&last) = pts.last() {
                                    paint_cx.fill_circle(last, px(cap_r), v.fill_color)?;
                                }
                            }
                            paint_cx.stroke_polyline(pts, px(stroke), v.fill_color)?;
                        }
                    }
                }
                Ok(())
            })
            .on_frame_when(phase_active, move |now, cx| {
                let origin = match anim_start.get() {
                    Some(t) => t,
                    None => {
                        anim_start.set(Some(now));
                        now
                    }
                };
                let elapsed = now.saturating_sub(origin).as_secs_f32();
                cx.set(phase, (elapsed / 1.4).rem_euclid(1.0))
            });

        let pct_label = move || {
            text(Property::from_signal(pct_text, Clone::clone))
                .text_color(Property::from_signal(visual, |v| v.label_fg))
                .text_size(Property::from_signal(visual, |v| v.label_font_size))
                .font_weight(Property::from_signal(visual, |v| v.label_font_weight))
        };

        let mut root = match shape {
            ProgressShape::Bar | ProgressShape::Wavy => div()
                .flex()
                .flex_row()
                .items_center()
                .flex_shrink(0.0)
                .gap(Property::from_signal(visual, |v| v.gap))
                .opacity(Property::from_signal(visual, |v| v.opacity))
                .child(graphic)
                .child_when(show_pct, pct_label),
            ProgressShape::Ring | ProgressShape::WavyRing => div()
                .flex()
                .items_center()
                .justify_center()
                .flex_shrink(0.0)
                .opacity(Property::from_signal(visual, |v| v.opacity))
                .child(graphic.child_when(show_pct, pct_label)),
        }
        .role(Role::ProgressBar)
        .value_range(0.0, 1.0)
        .value(Property::from_signal(pct_text, Clone::clone));

        if has_numeric {
            root = root.numeric_value(Property::from_signal(normalized, |v| {
                f64::from(v.unwrap_or(0.0))
            }));
        }

        if let Some(a11y_label) = self.accessible_label {
            root = root.label(a11y_label);
        }

        root
    }
}
