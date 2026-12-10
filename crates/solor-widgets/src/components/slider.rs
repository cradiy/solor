//! Accessible, theme- and range-aware [`Slider`] numeric input widget.
use std::{
    cell::{Cell, RefCell},
    f32::consts::TAU,
    fmt,
    rc::Rc,
    time::Duration,
};

use anyhow::Result;
use solor::{
    Adjustable, Context, Fill, FocusHandle, IntoElement, Length, Pixels, ReadContext, Render, Rgba,
    SharedString, Signal, Styled, div,
    layout::{Origin, Size},
    pointer::PointerId,
    px, rgb,
    semantics::{Orientation, Role},
    style::{BoxShadow, Corners, Cursor, Property},
};

use super::shared::{
    PatchValidationCache, ValueTransition, build_resolve_context, build_state_selector,
    circle_points, read_dynamic_style, resolve_material_mode, resolve_with_layers, resolved_color,
    resolved_opacity, resolved_px, resolved_shadows, validate_component_style,
};
use crate::{
    style::{ControlSize, MaterialMode, Part, StylePatch, WidgetStyled},
    theme::{
        MaterialPreference, ResolveContext, StyleError, ThemeRuntime, ThemeScope, resolve_runtime,
        resolve_scope_stack,
    },
};

type ChangeCallback = Rc<dyn Fn(f64, &mut Context<'_>) -> Result<()>>;

/// Finite minimum, maximum, and optional step increment anchored at [`Self::min`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SliderRange {
    min: f64,
    max: f64,
    step: Option<f64>,
}

/// Error returned when constructing an invalid [`SliderRange`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidSliderRange;

impl fmt::Display for InvalidSliderRange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(
            "slider limits must be finite and increasing, with a finite representable positive step",
        )
    }
}

impl std::error::Error for InvalidSliderRange {}

impl Default for SliderRange {
    fn default() -> Self {
        Self {
            min: 0.0,
            max: 100.0,
            step: Some(1.0),
        }
    }
}

impl SliderRange {
    /// Builds a validated slider range (`min < max`, finite bounds, and positive step if given).
    pub fn new(
        min: f64,
        max: f64,
        step: Option<f64>,
    ) -> std::result::Result<Self, InvalidSliderRange> {
        let span = max - min;
        if !min.is_finite()
            || !max.is_finite()
            || !span.is_finite()
            || span <= 0.0
            || step.is_some_and(|step| {
                !step.is_finite()
                    || step <= 0.0
                    || !(span / step).is_finite()
                    || min + step == min
                    || max - step == max
            })
        {
            return Err(InvalidSliderRange);
        }
        Ok(Self { min, max, step })
    }

    /// Lower bound of the slider range.
    pub fn min(self) -> f64 {
        self.min
    }

    /// Upper bound of the slider range.
    pub fn max(self) -> f64 {
        self.max
    }

    /// Optional quantization step size anchored at [`Self::min`].
    pub fn step(self) -> Option<f64> {
        self.step
    }

    /// Clamps and optionally snaps `value` to the nearest step within `[min, max]`.
    pub fn snap(self, value: f64) -> f64 {
        if !value.is_finite() || value <= self.min {
            return self.min;
        }
        if value >= self.max {
            return self.max;
        }
        self.step.map_or(value, |step| {
            (self.min + ((value - self.min) / step).round() * step).clamp(self.min, self.max)
        })
    }

    /// Normalized `[0.0, 1.0]` position for `value` within this range.
    pub fn fraction(self, value: f64) -> f32 {
        (((self.snap(value) - self.min) / (self.max - self.min)) as f32).clamp(0.0, 1.0)
    }

    /// Computes and snaps the range value corresponding to normalized `position` in `[0.0, 1.0]`.
    pub fn value_at(self, position: f32) -> f64 {
        self.snap(self.min + f64::from(position.clamp(0.0, 1.0)) * (self.max - self.min))
    }

    /// Single-step increment used for arrow keys and semantic adjustments.
    pub fn increment(self) -> f64 {
        self.step.unwrap_or((self.max - self.min) / 100.0)
    }
}

/// Sub-part selectors exposed by [`Slider`] through [`WidgetStyled::part`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SliderPart {
    /// Background track bar spanning the slider travel range.
    Track,
    /// Active filled portion of the track from the minimum to the thumb.
    Fill,
    /// Draggable circular thumb handle positioned along the track.
    Thumb,
}

impl Part for SliderPart {
    fn name(&self) -> &str {
        match self {
            Self::Track => "track",
            Self::Fill => "fill",
            Self::Thumb => "thumb",
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct SliderDrag {
    pointer_id: PointerId,
    track_origin_x: f32,
    travel: f32,
    grab_offset: f32,
}

#[derive(Clone, Debug, PartialEq)]
struct SliderVisual {
    width: Length,
    height: Length,
    opacity: f32,
    track_height: f32,
    track_radius: f32,
    track_bg: Fill,
    fill_bg: Fill,
    thumb_width: f32,
    thumb_height: f32,
    thumb_radius: f32,
    thumb_bg: Fill,
    thumb_border_width: f32,
    thumb_border_color: Rgba,
    thumb_shadows: Rc<[BoxShadow]>,
    focus_ring_color: Option<Rgba>,
    cursor: Cursor,
    touch_min_target: Pixels,
    animations_enabled: bool,
}

impl SliderVisual {
    fn error_fallback() -> Self {
        let err = rgb(0xb91c1c);
        Self {
            width: Length::from(px(280.0)),
            height: Length::from(px(36.0)),
            opacity: 1.0,
            track_height: 6.0,
            track_radius: 999.0,
            track_bg: Fill::Solid(rgb(0xd9d9d9)),
            fill_bg: Fill::Solid(err),
            thumb_width: 20.0,
            thumb_height: 20.0,
            thumb_radius: 999.0,
            thumb_bg: Fill::Solid(rgb(0xffffff)),
            thumb_border_width: 2.0,
            thumb_border_color: err,
            thumb_shadows: Rc::from([]),
            focus_ring_color: None,
            cursor: Cursor::Default,
            touch_min_target: px(44.0),
            animations_enabled: false,
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn compute_slider_visual(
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
    disabled_sig: Signal<bool>,
    hovered: Signal<bool>,
    pressed: Signal<bool>,
    focus_visible: Signal<bool>,
    transition_duration: Duration,
) -> Result<SliderVisual> {
    let state = r.read(runtime.state_signal())?;
    let disabled = *r.read(disabled_sig)?;
    let is_hovered = !disabled && *r.read(hovered)?;
    let is_pressed = !disabled && *r.read(pressed)?;
    let is_focus_visible = !disabled && *r.read(focus_visible)?;
    let material_mode = resolve_material_mode(r, runtime, material_pref)?;
    let dynamic_style = read_dynamic_style(r, dynamic_patch)?;

    let build_visual = || -> std::result::Result<SliderVisual, StyleError> {
        let recipe = state.styles.recipe("slider")?;
        let part_names = ["track", "fill", "thumb"];
        if recipe
            .parts
            .iter()
            .any(|part| !part_names.contains(&part.as_str()))
        {
            return Err(StyleError::new("slider.parts", "unsupported slider part"));
        }

        let context = build_resolve_context(state, ancestor_scopes, instance_scopes)?;
        validation_cache.validate(state.revision, instance_patch, &context, &part_names)?;
        if let Some(dynamic) = dynamic_style {
            dynamic.validate(&context, &part_names)?;
        }

        let states = build_state_selector(
            disabled,
            is_hovered,
            is_pressed,
            is_focus_visible,
            false,
            false,
        );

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
        let thumb = resolve_with_layers(
            recipe,
            variant,
            material_mode,
            size_layer,
            instance_patch,
            dynamic_style,
            &context,
            &states,
            Some("thumb"),
        )?;

        let transparent = Rgba::new(0, 0, 0, 0);
        let fill_from = |gradient: &Option<crate::style::ResolvedGradient>, bg, default| {
            if let Some(grad) = gradient {
                Fill::Gradient(grad.to_solor(0.0))
            } else {
                Fill::Solid(resolved_color(bg, default))
            }
        };

        let thumb_w = resolved_px(&thumb.width, 20.0).get().max(2.0);
        let thumb_h = resolved_px(&thumb.height, thumb_w).get().max(10.0);
        let ring = if is_focus_visible && !disabled {
            Some(resolved_color(
                &thumb.focus_ring_color,
                resolved_color(&root.focus_ring_color, Rgba::new(40, 102, 199, 255)),
            ))
        } else {
            None
        };

        Ok(SliderVisual {
            width: match root.width {
                crate::style::Resolved::Value(v) => Length::from(v),
                _ => Length::from(px(280.0)),
            },
            height: match root.height {
                crate::style::Resolved::Value(v) => Length::from(v),
                _ => Length::from(px(36.0)),
            },
            opacity: resolved_opacity(&root.opacity, 1.0),
            track_height: resolved_px(&track.height, 6.0).get().max(2.0),
            track_radius: resolved_px(&track.radius, 999.0).get().max(0.0),
            track_bg: fill_from(&track.background_gradient, &track.background, transparent),
            fill_bg: fill_from(&fill.background_gradient, &fill.background, transparent),
            thumb_width: thumb_w,
            thumb_height: thumb_h,
            thumb_radius: resolved_px(&thumb.radius, thumb_h * 0.5).get().max(0.0),
            thumb_bg: fill_from(
                &thumb.background_gradient,
                &thumb.background,
                Rgba::new(255, 255, 255, 255),
            ),
            thumb_border_width: resolved_px(&thumb.border_width, 2.0).get().max(0.0),
            thumb_border_color: resolved_color(&thumb.border_color, transparent),
            thumb_shadows: resolved_shadows(&thumb.shadows),
            focus_ring_color: ring,
            cursor: if disabled {
                Cursor::NotAllowed
            } else {
                Cursor::Pointer
            },
            touch_min_target: state.touch_min_target,
            animations_enabled: !state.reduced_motion
                && !transition_duration.is_zero()
                && !disabled,
        })
    };

    Ok(match build_visual() {
        Ok(visual) => visual,
        Err(error) => {
            log::warn!("Slider style error: {error}");
            SliderVisual::error_fallback()
        }
    })
}

/// Interactive, keyboard-adjustable, theme-aware horizontal numeric slider widget.
pub struct Slider {
    value: Property<f64>,
    range: SliderRange,
    large_step: Option<f64>,
    accessible_label: Option<Property<SharedString>>,
    on_change: Option<ChangeCallback>,
    disabled: Property<bool>,
    variant: Option<String>,
    size: Option<ControlSize>,
    wavy: bool,
    wavy_animated: Property<bool>,
    focus_handle: Option<FocusHandle>,
    transition_duration: Duration,
    material: MaterialPreference,
    scopes: Vec<ThemeScope>,
    theme: Option<ThemeRuntime>,
    style: StylePatch,
    dynamic_style: Option<Signal<StylePatch>>,
}

impl Slider {
    /// Creates a horizontal slider bound to `value` with default range `0.0..=100.0` (step `1.0`).
    pub fn new(value: impl Into<Property<f64>>) -> Self {
        Self {
            value: value.into(),
            range: SliderRange::default(),
            large_step: None,
            accessible_label: None,
            on_change: None,
            disabled: false.into(),
            variant: None,
            size: None,
            wavy: false,
            wavy_animated: true.into(),
            focus_handle: None,
            transition_duration: Duration::from_millis(140),
            material: MaterialPreference::Follow,
            scopes: Vec::new(),
            theme: None,
            style: StylePatch::default(),
            dynamic_style: None,
        }
    }

    /// Configures the slider's minimum, maximum, and optional step quantization.
    pub fn range(mut self, range: SliderRange) -> Self {
        self.range = range;
        self
    }

    /// Sets the step increment used for `PageUp` and `PageDown` (defaults to `step * 10`).
    pub fn large_step(mut self, step: f64) -> Self {
        self.large_step = (step.is_finite() && step > 0.0).then_some(step);
        self
    }

    /// Sets the accessible name exposed on the slider semantic node.
    pub fn accessible_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }

    /// Sets the callback invoked whenever pointer scrubbing, keyboard keys, or semantic actions change the value.
    pub fn on_change(
        mut self,
        callback: impl Fn(f64, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_change = Some(Rc::new(callback));
        self
    }

    /// Controls whether the slider ignores pointer, keyboard, and semantic changes.
    pub fn disabled(mut self, disabled: impl Into<Property<bool>>) -> Self {
        self.disabled = disabled.into();
        self
    }

    /// Selects a named recipe variant (such as `"invalid"`).
    pub fn variant(mut self, variant: impl Into<String>) -> Self {
        self.variant = Some(variant.into());
        self
    }

    /// Selects a preset control size (`Sm`, `Md`, or `Lg`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = Some(size);
        self
    }

    /// Enables a Material 3 Expressive animated sine-wave active track while keeping full drag support.
    pub fn wavy(mut self, wavy: bool) -> Self {
        self.wavy = wavy;
        self
    }

    /// Controls whether the wavy active track animates (`true` by default when [`Self::wavy`] is enabled).
    ///
    /// When `false` (for example while media playback is paused), the active track flattens into
    /// a straight bar and stops requesting animation frames.
    pub fn wavy_animated(mut self, animated: impl Into<Property<bool>>) -> Self {
        self.wavy_animated = animated.into();
        self
    }

    /// Reuses an application-managed [`FocusHandle`].
    pub fn focus_handle(mut self, handle: FocusHandle) -> Self {
        self.focus_handle = Some(handle);
        self
    }

    /// Sets the thumb ease-out duration (`Duration::ZERO` snaps immediately).
    pub fn transition_duration(mut self, duration: Duration) -> Self {
        self.transition_duration = duration;
        self
    }

    /// Pins this slider to a fixed [`MaterialMode`].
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

    /// Validates this slider's scopes, instance style patch, and optional variant.
    pub fn validate(
        &self,
        context: &ResolveContext<'_>,
        styles: &crate::style::ComponentStyles,
    ) -> std::result::Result<(), StyleError> {
        validate_component_style(
            context,
            styles,
            "slider",
            &["track", "fill", "thumb"],
            &self.scopes,
            &self.style,
            self.variant.as_deref(),
        )
    }
}

impl WidgetStyled for Slider {
    type Part = SliderPart;

    fn style_mut(&mut self) -> &mut StylePatch {
        &mut self.style
    }
}

impl Render for Slider {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_runtime(cx, self.theme);
        let ancestor_scopes = resolve_scope_stack(cx).unwrap_or_else(|| Rc::from([]));
        let hovered = cx.signal(false);
        let pressed = cx.signal(false);
        let focus_visible = cx.signal(false);
        let drag_frac = cx.signal(None::<f32>);

        let range = self.range;
        let value_prop = self.value;
        let snapped_value = cx
            .derived({
                let value_prop = value_prop.clone();
                move |r| Ok(range.snap(r.read_prop(&value_prop)?))
            })
            .expect("slider snapped value signal");

        let disabled_prop = self.disabled;
        let is_disabled = cx
            .derived({
                let disabled_prop = disabled_prop.clone();
                move |r| Ok(r.read_prop(&disabled_prop)?)
            })
            .expect("slider disabled signal");

        let initial_frac = cx
            .read(snapped_value)
            .map(|v| range.fraction(*v))
            .unwrap_or(0.0);
        let anim_frac = cx.signal(initial_frac);

        let variant = self.variant;
        let size = self.size;
        let instance_scopes = self.scopes;
        let instance_patch = self.style;
        let dynamic_patch = self.dynamic_style;
        let material_pref = self.material;
        let transition_duration = self.transition_duration;
        let validation_cache = PatchValidationCache::default();

        let visual = cx
            .derived(move |r| {
                compute_slider_visual(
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
                    is_disabled,
                    hovered,
                    pressed,
                    focus_visible,
                    transition_duration,
                )
            })
            .expect("slider derived visual signal");

        let wavy = self.wavy;
        let wavy_animated = self.wavy_animated;
        let wavy_flowing = cx
            .derived(move |r| Ok(wavy && r.read_prop(&wavy_animated)?))
            .expect("slider wavy flowing signal");
        let wave_phase = cx.signal(0.0_f32);
        let wave_start = Rc::new(Cell::new(None::<Duration>));
        let anim_needs_tick = cx
            .derived(move |r| {
                let v = r.read(visual)?;
                if !v.animations_enabled {
                    return Ok(false);
                }
                let dragging = r.read(drag_frac)?;
                if *r.read(wavy_flowing)? {
                    let frac = dragging
                        .unwrap_or_else(|| range.fraction(*r.read(snapped_value).unwrap_or(&0.0)));
                    if frac > 0.0 {
                        return Ok(true);
                    }
                }
                if dragging.is_some() {
                    return Ok(false);
                }
                let target = range.fraction(*r.read(snapped_value)?);
                Ok((*r.read(anim_frac)? - target).abs() > 1e-3)
            })
            .expect("slider anim tick signal");

        let initial_touch = cx
            .read(visual)
            .map(|v| v.touch_min_target)
            .unwrap_or_else(|_| px(44.0));
        let initial_reduced_motion = cx
            .read(runtime.state_signal())
            .map(|s| s.reduced_motion)
            .unwrap_or(false);
        let timing_duration = if initial_reduced_motion {
            Duration::ZERO
        } else {
            transition_duration
        };

        let on_change = self.on_change;
        let drag_state: Rc<RefCell<Option<SliderDrag>>> = Rc::new(RefCell::new(None));
        let slide_state = Rc::new(RefCell::new(ValueTransition::new(initial_frac)));

        let adjustable_value = Property::from_signal(snapped_value, |v| *v);
        let mut adjustable = Adjustable::new(adjustable_value, {
            let on_change = on_change.clone();
            move |next, cx| {
                if *cx.read(is_disabled)? {
                    return Ok(());
                }
                let snapped = range.snap(next);
                let current = *cx.read(snapped_value)?;
                if (snapped - current).abs() > 0.0
                    && let Some(cb) = &on_change
                {
                    cb(snapped, cx)?;
                }
                Ok(())
            }
        })
        .range(range.min(), range.max())
        .step(range.increment())
        .orientation(Orientation::Horizontal);
        if let Some(large) = self.large_step {
            adjustable = adjustable.large_step(large);
        }

        let mut node = div()
            .flex_shrink(0.0)
            .w(Property::from_signal(visual, |v| v.width))
            .h(Property::from_signal(visual, |v| v.height))
            .opacity(Property::from_signal(visual, |v| v.opacity))
            .cursor(Property::from_signal(visual, |v| v.cursor))
            .role(Role::Slider)
            .touch_min_size(Size {
                width: initial_touch,
                height: initial_touch,
            })
            .disabled(disabled_prop.clone())
            .tab_stop(disabled_prop.map(|d| !d))
            .adjustable(adjustable)
            .on_hover(move |entered, cx| cx.set(hovered, entered))
            .on_focus_visible(move |visible, cx| cx.set(focus_visible, visible))
            .on_pointer_down({
                let drag_state = Rc::clone(&drag_state);
                let on_change = on_change.clone();
                move |event, cx| {
                    if !event.is_primary_action() || *cx.read(is_disabled)? {
                        return Ok(());
                    }
                    cx.capture_pointer();
                    cx.set(pressed, true)?;

                    let v = cx.read(visual)?;
                    let thumb_w = v.thumb_width;
                    let pad_x = thumb_w * 0.5;
                    let bounds = event.bounds();
                    let travel = (bounds.size.width.get() - thumb_w).max(0.0);
                    let track_origin_x = bounds.origin.x.get() + pad_x;
                    let local_x = event.sample.position.x.get() - track_origin_x;
                    let current_val = *cx.read(snapped_value)?;
                    let cur_frac = range.fraction(current_val);
                    let thumb_center = cur_frac * travel;

                    let grab_offset = if (local_x - thumb_center).abs() <= thumb_w * 0.65 {
                        local_x - thumb_center
                    } else {
                        if travel > 0.0 {
                            let frac = (local_x / travel).clamp(0.0, 1.0);
                            cx.set(drag_frac, Some(frac))?;
                            cx.set(anim_frac, frac)?;
                            let next = range.value_at(frac);
                            if (next - current_val).abs() > 0.0
                                && let Some(cb) = &on_change
                            {
                                cb(next, cx)?;
                            }
                        }
                        0.0
                    };

                    *drag_state.borrow_mut() = Some(SliderDrag {
                        pointer_id: event.pointer_id(),
                        track_origin_x,
                        travel,
                        grab_offset,
                    });
                    Ok(())
                }
            })
            .on_pointer_move({
                let drag_state = Rc::clone(&drag_state);
                let on_change = on_change;
                move |event, cx| {
                    let Some(drag) = *drag_state.borrow() else {
                        return Ok(());
                    };
                    if drag.pointer_id != event.pointer_id() || *cx.read(is_disabled)? {
                        return Ok(());
                    }
                    if drag.travel <= 0.0 {
                        return Ok(());
                    }
                    let frac =
                        ((event.sample.position.x.get() - drag.track_origin_x - drag.grab_offset)
                            / drag.travel)
                            .clamp(0.0, 1.0);
                    cx.set(drag_frac, Some(frac))?;
                    cx.set(anim_frac, frac)?;
                    let current_val = *cx.read(snapped_value)?;
                    let next = range.value_at(frac);
                    if (next - current_val).abs() > 0.0
                        && let Some(cb) = &on_change
                    {
                        cb(next, cx)?;
                    }
                    Ok(())
                }
            })
            .on_pointer_up({
                let drag_state = Rc::clone(&drag_state);
                move |event, cx| {
                    if !event.is_primary_action() {
                        return Ok(());
                    }
                    let matched = {
                        let mut guard = drag_state.borrow_mut();
                        if guard
                            .as_ref()
                            .is_some_and(|d| d.pointer_id == event.pointer_id())
                        {
                            *guard = None;
                            true
                        } else {
                            false
                        }
                    };
                    if matched {
                        cx.set(pressed, false)?;
                        cx.set(drag_frac, None)?;
                    }
                    Ok(())
                }
            })
            .on_pointer_cancel({
                let drag_state = Rc::clone(&drag_state);
                move |pointer_id, cx| {
                    let matched = {
                        let mut guard = drag_state.borrow_mut();
                        if guard.as_ref().is_some_and(|d| d.pointer_id == pointer_id) {
                            *guard = None;
                            true
                        } else {
                            false
                        }
                    };
                    if matched {
                        cx.set(pressed, false)?;
                        cx.set(drag_frac, None)?;
                    }
                    Ok(())
                }
            })
            .on_blur({
                let drag_state = Rc::clone(&drag_state);
                move |cx| {
                    *drag_state.borrow_mut() = None;
                    cx.set(pressed, false)?;
                    cx.set(drag_frac, None)?;
                    cx.set(focus_visible, false)
                }
            })
            .on_frame_when(anim_needs_tick, move |now, cx| {
                if wavy {
                    let origin = match wave_start.get() {
                        Some(t) => t,
                        None => {
                            wave_start.set(Some(now));
                            now
                        }
                    };
                    let elapsed = now.saturating_sub(origin).as_secs_f32();
                    cx.set(wave_phase, (elapsed / 1.4).rem_euclid(1.0))?;
                }
                if cx.read(drag_frac)?.is_none() {
                    let target = range.fraction(*cx.read(snapped_value)?);
                    let current = *cx.read(anim_frac)?;
                    if (current - target).abs() > 1e-3 {
                        let next =
                            slide_state
                                .borrow_mut()
                                .step(now, current, target, timing_duration);
                        cx.set(anim_frac, next)?;
                    }
                }
                Ok(())
            })
            .paint(move |paint_cx| {
                let v = paint_cx.read(visual)?.clone();
                let w = paint_cx.size.width.get();
                let h = paint_cx.size.height.get();
                if w <= 0.0 || h <= 0.0 {
                    return Ok(());
                }
                let frac = match *paint_cx.read(drag_frac)? {
                    Some(p) => p.clamp(0.0, 1.0),
                    None if v.animations_enabled => paint_cx.read(anim_frac)?.clamp(0.0, 1.0),
                    None => range.fraction(*paint_cx.read(snapped_value)?),
                };

                let thumb_w = v.thumb_width.min(w);
                let thumb_h = if wavy {
                    v.thumb_height.min(h).min(28.0)
                } else {
                    v.thumb_height.min(h)
                };
                let pad_x = thumb_w * 0.5;
                let track_w = (w - thumb_w).max(0.0);
                let center_y = h * 0.5;
                let track_h = v.track_height.min(h);
                let track_y = center_y - track_h * 0.5;

                let thumb_cx = pad_x + track_w * frac;
                let thumb_x = thumb_cx - thumb_w * 0.5;
                let thumb_y = center_y - thumb_h * 0.5;
                let bar_handle = thumb_h > thumb_w * 1.5;

                // Track background & fill
                if track_w > 0.0 {
                    if wavy {
                        let stroke = 4.0_f32.min(h * 0.35);
                        let cap_r = stroke * 0.5;
                        let gap = 6.0_f32;
                        let amp = ((h - stroke) * 0.28).clamp(2.0, 3.6);
                        let wavelength = 28.0_f32;
                        let cur_phase = if v.animations_enabled {
                            *paint_cx.read(wave_phase)?
                        } else {
                            0.25
                        };

                        let active_start = pad_x + cap_r;
                        let active_end = (thumb_x - gap - cap_r).max(active_start);
                        let is_flowing = *paint_cx.read(wavy_flowing)? && v.animations_enabled;
                        if active_end > active_start + 1.0
                            && let Fill::Solid(fill_color) = v.fill_bg
                        {
                            if is_flowing {
                                let span = active_end - active_start;
                                let steps = (span / 3.0).ceil().max(4.0) as usize;
                                let pts: Vec<Origin> = (0..=steps)
                                    .map(|i| {
                                        let t = i as f32 / steps as f32;
                                        let x = active_start + span * t;
                                        let edge = ((active_end - x) / 6.0).clamp(0.0, 1.0);
                                        let y = center_y
                                            + amp
                                                * edge
                                                * ((x / wavelength - cur_phase) * TAU).sin();
                                        Origin { x: px(x), y: px(y) }
                                    })
                                    .collect();
                                if let Some(&first) = pts.first() {
                                    paint_cx.fill_circle(first, px(cap_r), fill_color)?;
                                }
                                if let Some(&last) = pts.last() {
                                    paint_cx.fill_circle(last, px(cap_r), fill_color)?;
                                }
                                paint_cx.stroke_polyline(pts, px(stroke), fill_color)?;
                            } else {
                                let bar_w = (thumb_x - gap - pad_x).max(0.0);
                                if bar_w > 0.0 {
                                    paint_cx.fill_rounded_rect(
                                        Origin {
                                            x: px(pad_x),
                                            y: px(center_y - stroke * 0.5),
                                        },
                                        Size {
                                            width: px(bar_w),
                                            height: px(stroke),
                                        },
                                        Corners::all(px(cap_r.min(bar_w * 0.5))),
                                        v.fill_bg.clone(),
                                    )?;
                                }
                            }
                        }

                        let inactive_start =
                            (thumb_x + thumb_w + gap).clamp(pad_x, pad_x + track_w);
                        let inactive_w = (pad_x + track_w - inactive_start).max(0.0);
                        if inactive_w > 0.0 {
                            paint_cx.fill_rounded_rect(
                                Origin {
                                    x: px(inactive_start),
                                    y: px(center_y - stroke * 0.5),
                                },
                                Size {
                                    width: px(inactive_w),
                                    height: px(stroke),
                                },
                                Corners::all(px(cap_r.min(inactive_w * 0.5))),
                                v.track_bg.clone(),
                            )?;
                        }
                    } else if bar_handle {
                        let gap = 6.0_f32;
                        let outer_r = (track_h * 0.5).min(v.track_radius);
                        let inner_r = 2.0_f32.min(outer_r);
                        let active_end = (thumb_x - gap).clamp(pad_x, pad_x + track_w);
                        let active_w = (active_end - pad_x).max(0.0);
                        if active_w > 0.0 {
                            paint_cx.fill_rounded_rect(
                                Origin {
                                    x: px(pad_x),
                                    y: px(track_y),
                                },
                                Size {
                                    width: px(active_w),
                                    height: px(track_h),
                                },
                                Corners {
                                    top_left: px(outer_r),
                                    bottom_left: px(outer_r),
                                    top_right: px(inner_r),
                                    bottom_right: px(inner_r),
                                },
                                v.fill_bg.clone(),
                            )?;
                        }
                        let inactive_start =
                            (thumb_x + thumb_w + gap).clamp(pad_x, pad_x + track_w);
                        let inactive_w = (pad_x + track_w - inactive_start).max(0.0);
                        if inactive_w > 0.0 {
                            paint_cx.fill_rounded_rect(
                                Origin {
                                    x: px(inactive_start),
                                    y: px(track_y),
                                },
                                Size {
                                    width: px(inactive_w),
                                    height: px(track_h),
                                },
                                Corners {
                                    top_left: px(inner_r),
                                    bottom_left: px(inner_r),
                                    top_right: px(outer_r),
                                    bottom_right: px(outer_r),
                                },
                                v.track_bg.clone(),
                            )?;
                            // Material 3 end-stop dot on the inactive track.
                            if inactive_w >= 12.0
                                && let Fill::Solid(dot_color) = v.fill_bg
                            {
                                paint_cx.fill_circle(
                                    Origin {
                                        x: px(pad_x + track_w - outer_r.max(4.0)),
                                        y: px(center_y),
                                    },
                                    px(2.0),
                                    dot_color,
                                )?;
                            }
                        }
                    } else {
                        paint_cx.fill_rounded_rect(
                            Origin {
                                x: px(pad_x),
                                y: px(track_y),
                            },
                            Size {
                                width: px(track_w),
                                height: px(track_h),
                            },
                            Corners::all(px(v.track_radius)),
                            v.track_bg.clone(),
                        )?;
                        let fill_w = track_w * frac;
                        if fill_w > 0.0 {
                            paint_cx.fill_rounded_rect(
                                Origin {
                                    x: px(pad_x),
                                    y: px(track_y),
                                },
                                Size {
                                    width: px(fill_w),
                                    height: px(track_h),
                                },
                                Corners::all(px(v.track_radius)),
                                v.fill_bg.clone(),
                            )?;
                        }
                    }
                }

                let thumb_origin = Origin {
                    x: px(thumb_x),
                    y: px(thumb_y),
                };
                let thumb_size = Size {
                    width: px(thumb_w),
                    height: px(thumb_h),
                };
                let thumb_radii = Corners::all(px(v.thumb_radius));

                if let Some(ring_color) = v.focus_ring_color {
                    if bar_handle {
                        let expand = 3.0_f32;
                        paint_cx.fill_rounded_rect(
                            Origin {
                                x: px(thumb_x - expand),
                                y: px(thumb_y - expand),
                            },
                            Size {
                                width: px(thumb_w + expand * 2.0),
                                height: px(thumb_h + expand * 2.0),
                            },
                            Corners::all(px(v.thumb_radius + expand)),
                            Fill::Solid(Rgba::new(
                                ring_color.red,
                                ring_color.green,
                                ring_color.blue,
                                (f32::from(ring_color.alpha) * 0.28).round() as u8,
                            )),
                        )?;
                    } else {
                        let ring = circle_points(thumb_cx, center_y, thumb_w * 0.5 + 3.0, 24);
                        paint_cx.stroke_polygon(ring, px(2.0), ring_color)?;
                    }
                }

                for shadow in v.thumb_shadows.iter().filter(|s| !s.inset) {
                    paint_cx.paint_shadow(thumb_origin, thumb_size, thumb_radii, *shadow)?;
                }

                let border_w = v.thumb_border_width.min(thumb_w * 0.45);
                if border_w > 0.0 {
                    paint_cx.fill_rounded_rect(
                        thumb_origin,
                        thumb_size,
                        thumb_radii,
                        Fill::Solid(v.thumb_border_color),
                    )?;
                    let inner_w = (thumb_w - 2.0 * border_w).max(0.0);
                    let inner_h = (thumb_h - 2.0 * border_w).max(0.0);
                    if inner_w > 0.0 && inner_h > 0.0 {
                        paint_cx.fill_rounded_rect(
                            Origin {
                                x: px(thumb_x + border_w),
                                y: px(thumb_y + border_w),
                            },
                            Size {
                                width: px(inner_w),
                                height: px(inner_h),
                            },
                            Corners::all(px((v.thumb_radius - border_w).max(0.0))),
                            v.thumb_bg,
                        )?;
                    }
                } else {
                    paint_cx.fill_rounded_rect(
                        thumb_origin,
                        thumb_size,
                        thumb_radii,
                        v.thumb_bg,
                    )?;
                }

                for shadow in v.thumb_shadows.iter().filter(|s| s.inset) {
                    paint_cx.paint_shadow(thumb_origin, thumb_size, thumb_radii, *shadow)?;
                }

                Ok(())
            });

        if let Some(a11y_label) = self.accessible_label {
            node = node.label(a11y_label);
        }

        if let Some(handle) = self.focus_handle {
            node = node.track_focus(handle);
        }

        node
    }
}
