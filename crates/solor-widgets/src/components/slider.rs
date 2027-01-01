//! Accessible, theme- and range-aware [`Slider`] numeric input widget.
use std::{
    cell::{Cell, RefCell},
    f32::consts::TAU,
    fmt,
    rc::Rc,
    time::Duration,
};

use crate::{Adjustable, Interactive};
use anyhow::Result;
use solor::{
    Context, Div, Fill, FocusHandle, IntoElement, ReadContext, Render, Rgba, SharedString, Signal,
    Styled, div,
    layout::{Origin, Size},
    pointer::PointerId,
    px,
    semantics::{Orientation, Role},
    style::{Corners, Property, StyleRefinement},
};

use super::shared::{
    FrameClock, IntoValueBinding, SPRING_FOLLOW, SPRING_PRESS, SpringState, ValueBinding,
    ValueTransition, circle_points, scale_fill_alpha, smoothstep,
};
use crate::{
    appearance::{SliderSpec, SliderState, SliderStyle, WidgetThemeRuntime, resolve_widget_theme},
    style::ControlSize,
};

type ChangeCallback = Rc<dyn Fn(f64, &mut Context<'_>) -> Result<()>>;
type SliderStyleFn = Rc<dyn Fn(&mut SliderStyle, SliderState)>;
type SliderStyleCxFn = Rc<dyn Fn(&mut SliderStyle, SliderState, &ReadContext<'_>) -> Result<()>>;
type SliderDecoratorFn =
    Box<dyn FnOnce(Div, Signal<SliderState>, Signal<SliderStyle>, &mut Context<'_>) -> Div>;

struct SliderSpringState {
    val: SpringState,
    press: SpringState,
    stretch: f32,
    prev_frac: f32,
    clock: FrameClock,
}

impl SliderSpringState {
    fn settled(initial_frac: f32) -> Self {
        Self {
            val: SpringState::settled(initial_frac),
            press: SpringState::settled(0.0),
            stretch: 0.0,
            prev_frac: initial_frac,
            clock: FrameClock::default(),
        }
    }
}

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

#[derive(Clone, Copy, Debug)]
struct SliderDrag {
    pointer_id: PointerId,
    track_origin_x: f32,
    travel: f32,
    grab_offset: f32,
}

/// Interactive, keyboard-adjustable, theme-aware horizontal numeric slider widget.
pub struct Slider {
    value: ValueBinding<f64>,
    range: SliderRange,
    large_step: Option<f64>,
    accessible_label: Option<Property<SharedString>>,
    on_change: Option<ChangeCallback>,
    disabled: Property<bool>,
    invalid: Property<bool>,
    variant: Option<String>,
    size: ControlSize,
    wavy: bool,
    wavy_animated: Property<bool>,
    focus_handle: Option<FocusHandle>,
    transition_duration: Duration,
    theme: Option<WidgetThemeRuntime>,
    user_style: StyleRefinement,
    style_override: Option<SliderStyleFn>,
    style_cx_override: Option<SliderStyleCxFn>,
    decorator: Option<SliderDecoratorFn>,
}

impl Slider {
    /// Creates a horizontal slider bound to `value` (`Signal<f64>` binds two-way automatically).
    pub fn new(value: impl IntoValueBinding<f64>) -> Self {
        Self {
            value: value.into_value_binding(),
            range: SliderRange::default(),
            large_step: None,
            accessible_label: None,
            on_change: None,
            disabled: false.into(),
            invalid: false.into(),
            variant: None,
            size: ControlSize::Md,
            wavy: false,
            wavy_animated: true.into(),
            focus_handle: None,
            transition_duration: Duration::from_millis(140),
            theme: None,
            user_style: StyleRefinement::default(),
            style_override: None,
            style_cx_override: None,
            decorator: None,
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

    /// Marks the slider as invalid (for example after form validation fails).
    pub fn invalid(mut self, invalid: impl Into<Property<bool>>) -> Self {
        self.invalid = invalid.into();
        self
    }

    /// Selects a named variant (such as `"invalid"`).
    pub fn variant(mut self, variant: impl Into<String>) -> Self {
        self.variant = Some(variant.into());
        self
    }

    /// Selects a preset control size (`Sm`, `Md`, or `Lg`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    /// Enables an animated sine-wave active track while keeping full drag support.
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

    /// Overrides the [`WidgetThemeRuntime`] instead of reading the nearest ancestor
    /// [`crate::provide_widget_theme`].
    pub fn theme(mut self, runtime: WidgetThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Customizes the resolved [`SliderStyle`] based on live [`SliderState`].
    pub fn style_with(mut self, f: impl Fn(&mut SliderStyle, SliderState) + 'static) -> Self {
        self.style_override = Some(Rc::new(f));
        self
    }

    /// Customizes the resolved [`SliderStyle`] with live [`SliderState`] and [`ReadContext`] access.
    pub fn style_with_cx(
        mut self,
        f: impl Fn(&mut SliderStyle, SliderState, &ReadContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.style_cx_override = Some(Rc::new(f));
        self
    }

    /// Applies a structural or custom-paint decorator to the slider's root [`Div`].
    pub fn decorate(
        mut self,
        f: impl FnOnce(Div, Signal<SliderState>, Signal<SliderStyle>, &mut Context<'_>) -> Div + 'static,
    ) -> Self {
        self.decorator = Some(Box::new(f));
        self
    }
}

impl Styled for Slider {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.user_style
    }
}

impl Render for Slider {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let theme_runtime = resolve_widget_theme(cx, self.theme);
        let hovered = cx.signal(false);
        let pressed = cx.signal(false);
        let focus_visible = cx.signal(false);
        let drag_frac = cx.signal(None::<f32>);

        let range = self.range;
        let (value_prop, value_writer) = self.value.into_parts();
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

        let invalid_prop = self.invalid;
        let is_invalid = cx
            .derived(move |r| Ok(r.read_prop(&invalid_prop)?))
            .expect("slider invalid signal");

        let initial_frac = cx
            .read(snapped_value)
            .map(|v| range.fraction(*v))
            .unwrap_or(0.0);
        let anim_frac = cx.signal(initial_frac);
        let press_val = cx.signal(0.0_f32);
        let stretch_val = cx.signal(0.0_f32);
        let spring_active = cx.signal(false);

        let variant = self.variant;
        let size = self.size;
        let wavy = self.wavy;
        let transition_duration = self.transition_duration;
        let custom_style = self.style_override;
        let custom_style_cx = self.style_cx_override;

        let state_sig = cx
            .derived({
                let is_variant_invalid = variant.as_deref() == Some("invalid");
                move |r| {
                    let disabled = *r.read(is_disabled)?;
                    Ok(SliderState {
                        hovered: !disabled && *r.read(hovered)?,
                        pressed: !disabled && *r.read(pressed)?,
                        focused: !disabled && *r.read(focus_visible)?,
                        invalid: *r.read(is_invalid)? || is_variant_invalid,
                        disabled,
                    })
                }
            })
            .expect("slider state signal");

        let visual = cx
            .derived(move |r| {
                let st = *r.read(state_sig)?;
                let spec = SliderSpec {
                    variant: variant.as_deref(),
                    size,
                    wavy,
                };
                let mut resolved = match theme_runtime {
                    Some(rt) => r.read(rt.state_signal())?.theme.slider_style(spec, st),
                    None => SliderStyle::unstyled(spec, st),
                };
                if let Some(f) = &custom_style {
                    f(&mut resolved, st);
                }
                if let Some(f) = &custom_style_cx {
                    f(&mut resolved, st, r)?;
                }
                Ok(resolved)
            })
            .expect("slider derived visual signal");

        let animations_enabled = cx
            .derived(move |r| {
                let disabled = *r.read(is_disabled)?;
                let reduced = match theme_runtime {
                    Some(rt) => r.read(rt.state_signal())?.reduced_motion,
                    None => false,
                };
                Ok(!reduced && !transition_duration.is_zero() && !disabled)
            })
            .expect("slider animations enabled");

        let wavy_animated = self.wavy_animated;
        let wavy_flowing = cx
            .derived(move |r| Ok(wavy && r.read_prop(&wavy_animated)?))
            .expect("slider wavy flowing signal");
        let wave_phase = cx.signal(0.0_f32);
        let wave_start = Rc::new(Cell::new(None::<Duration>));
        let anim_needs_tick = cx
            .derived(move |r| {
                if !*r.read(animations_enabled)? {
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
                if v_has_lens(r.read(visual)?.thumb_lens_backdrop.as_ref()) {
                    let target_frac = dragging
                        .unwrap_or_else(|| range.fraction(*r.read(snapped_value).unwrap_or(&0.0)));
                    let press_target = if *r.read(pressed)? { 1.0_f32 } else { 0.0_f32 };
                    return Ok(*r.read(spring_active)?
                        || (*r.read(anim_frac)? - target_frac).abs() > 1e-4
                        || (*r.read(press_val)? - press_target).abs() > 1e-4
                        || r.read(stretch_val)?.abs() >= 5e-4);
                }
                if dragging.is_some() {
                    return Ok(false);
                }
                let target = range.fraction(*r.read(snapped_value)?);
                Ok((*r.read(anim_frac)? - target).abs() > 1e-3)
            })
            .expect("slider anim tick signal");

        fn v_has_lens(lens: Option<&crate::SurfaceBackdrop>) -> bool {
            lens.is_some()
        }

        let (initial_reduced_motion, initial_touch) = theme_runtime
            .and_then(|rt| {
                cx.read(rt.state_signal())
                    .ok()
                    .map(|s| (s.reduced_motion, s.touch_min_target))
            })
            .unwrap_or((false, px(44.0)));
        let timing_duration = if initial_reduced_motion {
            Duration::ZERO
        } else {
            transition_duration
        };

        let on_change = self.on_change;
        let drag_state: Rc<RefCell<Option<SliderDrag>>> = Rc::new(RefCell::new(None));
        let slide_state = Rc::new(RefCell::new(ValueTransition::new(initial_frac)));
        let spring_state = Rc::new(RefCell::new(SliderSpringState::settled(initial_frac)));

        let adjustable_value = Property::from_signal(snapped_value, |v| *v);
        let mut adjustable = Adjustable::new(adjustable_value, {
            let on_change = on_change.clone();
            move |next, cx| {
                if *cx.read(is_disabled)? {
                    return Ok(());
                }
                let snapped = range.snap(next);
                let current = *cx.read(snapped_value)?;
                if (snapped - current).abs() > 0.0 {
                    if let Some(sig) = value_writer {
                        let _ = cx.set(sig, snapped);
                    }
                    if let Some(cb) = &on_change {
                        cb(snapped, cx)?;
                    }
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
            .bind_base_style(visual, true, |v, s| {
                s.w(v.width).h(v.height).opacity(v.opacity).cursor(v.cursor)
            })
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
                let spring_state = Rc::clone(&spring_state);
                let on_change = on_change.clone();
                move |event, cx| {
                    if !event.is_primary_action() || *cx.read(is_disabled)? {
                        return Ok(());
                    }
                    cx.capture_pointer();
                    cx.set(pressed, true)?;

                    let v = cx.read(visual)?;
                    let bounds = event.bounds();
                    let full_w = bounds.size.width.get();
                    let thumb_w = v.thumb_width.get().max(0.0).min(full_w);
                    let thumb_h = v.thumb_height.get().max(0.0);
                    let has_thumb = thumb_w > 0.0 && thumb_h > 0.0;
                    let split_track = has_thumb && v.track_gap.get() > 0.0;
                    let current_val = *cx.read(snapped_value)?;
                    let cur_frac = range.fraction(current_val);
                    let (track_origin_x, travel, thumb_center) =
                        if v.inset_thumb && has_thumb && !wavy && !split_track {
                            let inset = (thumb_w * 0.5).min(full_w * 0.5);
                            (
                                bounds.origin.x.get(),
                                full_w.max(0.0),
                                (cur_frac * full_w).clamp(inset, (full_w - inset).max(inset)),
                            )
                        } else {
                            let pad_x = if has_thumb { thumb_w * 0.5 } else { 0.0 };
                            let tr = (full_w - pad_x * 2.0).max(0.0);
                            (bounds.origin.x.get() + pad_x, tr, cur_frac * tr)
                        };
                    let local_x = event.sample.position.x.get() - track_origin_x;

                    let has_lens_anim =
                        v.thumb_lens_backdrop.is_some() && *cx.read(animations_enabled)?;
                    let grab_offset =
                        if has_thumb && (local_x - thumb_center).abs() <= thumb_w * 0.65 {
                            let mut st = spring_state.borrow_mut();
                            st.val.snap(cur_frac);
                            st.prev_frac = cur_frac;
                            drop(st);
                            cx.set(drag_frac, Some(cur_frac))?;
                            cx.set(anim_frac, cur_frac)?;
                            if has_lens_anim {
                                cx.set(spring_active, true)?;
                            }
                            local_x - cur_frac * travel
                        } else {
                            if travel > 0.0 {
                                let frac = (local_x / travel).clamp(0.0, 1.0);
                                let mut st = spring_state.borrow_mut();
                                st.val.snap(frac);
                                st.prev_frac = frac;
                                drop(st);
                                cx.set(drag_frac, Some(frac))?;
                                cx.set(anim_frac, frac)?;
                                if has_lens_anim {
                                    cx.set(spring_active, true)?;
                                }
                                let next = range.value_at(frac);
                                if (next - current_val).abs() > 0.0 {
                                    if let Some(sig) = value_writer {
                                        let _ = cx.set(sig, next);
                                    }
                                    if let Some(cb) = &on_change {
                                        cb(next, cx)?;
                                    }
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
                let spring_state = Rc::clone(&spring_state);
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
                    let has_lens_anim = cx.read(visual)?.thumb_lens_backdrop.is_some()
                        && *cx.read(animations_enabled)?;
                    cx.set(drag_frac, Some(frac))?;
                    cx.set(anim_frac, frac)?;
                    spring_state.borrow_mut().val.snap(frac);
                    if has_lens_anim {
                        cx.set(spring_active, true)?;
                    }
                    let current_val = *cx.read(snapped_value)?;
                    let next = range.value_at(frac);
                    if (next - current_val).abs() > 0.0 {
                        if let Some(sig) = value_writer {
                            let _ = cx.set(sig, next);
                        }
                        if let Some(cb) = &on_change {
                            cb(next, cx)?;
                        }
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
                if cx.read(visual)?.thumb_lens_backdrop.is_some() {
                    let drag = *cx.read(drag_frac)?;
                    let target_frac = match drag {
                        Some(f) => f,
                        None => range.fraction(*cx.read(snapped_value)?),
                    };
                    let target_press = if *cx.read(pressed)? { 1.0_f32 } else { 0.0_f32 };
                    let was_active = *cx.read(spring_active)?;
                    let cur_frac = *cx.read(anim_frac)?;
                    let mut st = spring_state.borrow_mut();
                    if !was_active {
                        st.val.snap(cur_frac);
                        st.prev_frac = cur_frac;
                    }
                    let dt = st.clock.dt(now);
                    let (moving_val, vel, next_frac) = if drag.is_some() {
                        st.val.snap(target_frac);
                        let v = if dt > 1e-4 {
                            (target_frac - st.prev_frac) / dt
                        } else {
                            0.0
                        };
                        st.prev_frac = target_frac;
                        (false, v, target_frac)
                    } else {
                        let m = st
                            .val
                            .step(target_frac, SPRING_FOLLOW.0, SPRING_FOLLOW.1, dt);
                        st.prev_frac = st.val.value;
                        (m, st.val.velocity, st.val.value.clamp(0.0, 1.0))
                    };
                    let moving_press =
                        st.press
                            .step(target_press, SPRING_PRESS.0, SPRING_PRESS.1, dt);
                    let raw_stretch = (vel * 0.035).clamp(-0.045, 0.045);
                    st.stretch += (raw_stretch - st.stretch) * (dt * 14.0).min(1.0);
                    if !moving_val && vel.abs() < 1e-3 && st.stretch.abs() < 5e-4 {
                        st.stretch = 0.0;
                    }
                    let moving = moving_val
                        || moving_press
                        || st.stretch.abs() >= 5e-4
                        || (drag.is_some() && vel.abs() > 1e-3);
                    let next_press = st.press.value;
                    let next_stretch = st.stretch;
                    if !moving {
                        st.clock.reset();
                    }
                    drop(st);
                    cx.set(anim_frac, next_frac)?;
                    cx.set(press_val, next_press)?;
                    cx.set(stretch_val, next_stretch)?;
                    cx.set(spring_active, moving)?;
                } else if cx.read(drag_frac)?.is_none() {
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
                let anim_on = *paint_cx.read(animations_enabled)?;
                let w = paint_cx.size.width.get();
                let h = paint_cx.size.height.get();
                if w <= 0.0 || h <= 0.0 {
                    return Ok(());
                }
                let frac = match *paint_cx.read(drag_frac)? {
                    Some(p) => p.clamp(0.0, 1.0),
                    None if anim_on => paint_cx.read(anim_frac)?.clamp(0.0, 1.0),
                    None => range
                        .fraction(*paint_cx.read(snapped_value)?)
                        .clamp(0.0, 1.0),
                };

                let thumb_w = v.thumb_width.get().max(0.0).min(w);
                let thumb_h = v.thumb_height.get().max(0.0).min(h);
                let has_thumb = thumb_w > 0.0 && thumb_h > 0.0;
                let split_gap = if has_thumb {
                    v.track_gap.get().max(0.0)
                } else {
                    0.0
                };
                let split_track = split_gap > 0.0;
                let (pad_x, track_w, thumb_cx) =
                    if v.inset_thumb && has_thumb && !wavy && !split_track {
                        let inset = (thumb_w * 0.5).min(w * 0.5);
                        (0.0_f32, w, (w * frac).clamp(inset, (w - inset).max(inset)))
                    } else {
                        let px_pad = if has_thumb { thumb_w * 0.5 } else { 0.0 };
                        let tw = (w - px_pad * 2.0).max(0.0);
                        (px_pad, tw, px_pad + tw * frac)
                    };
                let center_y = h * 0.5;
                let track_h = v.track_height.get().max(0.0).min(h);
                let track_r = v.track_radius.get().max(0.0);
                let thumb_r = v.thumb_radius.get().max(0.0);
                let track_y = center_y - track_h * 0.5;

                let thumb_x = thumb_cx - thumb_w * 0.5;
                let thumb_y = center_y - thumb_h * 0.5;

                // Track background & fill
                if track_w > 0.0 && (wavy || track_h > 0.0) {
                    if wavy {
                        let stroke = 4.0_f32.min(h * 0.35);
                        let cap_r = stroke * 0.5;
                        let gap = split_gap;
                        let thumb_span_w = if has_thumb { thumb_w } else { 0.0 };
                        let amp = ((h - stroke) * 0.28).clamp(2.0, 3.6);
                        let wavelength = 28.0_f32;
                        let cur_phase = if anim_on {
                            *paint_cx.read(wave_phase)?
                        } else {
                            0.25
                        };

                        let active_start = pad_x + cap_r;
                        let active_end = (thumb_x - gap - cap_r).max(active_start);
                        let is_flowing = *paint_cx.read(wavy_flowing)? && anim_on;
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
                            (thumb_x + thumb_span_w + gap).clamp(pad_x, pad_x + track_w);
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
                    } else if split_track {
                        let gap = split_gap;
                        let outer_r = (track_h * 0.5).min(track_r);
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
                            // End-stop dot on the inactive track when split around the handle.
                            if v.track_end_dot
                                && inactive_w >= 12.0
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
                            Corners::all(px(track_r)),
                            v.track_bg.clone(),
                        )?;
                        let fill_w = track_w * frac;
                        if fill_w > 0.0 {
                            let draw_fill_w = if v.inset_thumb && has_thumb {
                                fill_w.max(track_h).min(track_w)
                            } else {
                                fill_w
                            };
                            paint_cx.fill_rounded_rect(
                                Origin {
                                    x: px(pad_x),
                                    y: px(track_y),
                                },
                                Size {
                                    width: px(draw_fill_w),
                                    height: px(track_h),
                                },
                                Corners::all(px(track_r)),
                                v.fill_bg.clone(),
                            )?;
                        }
                    }
                }

                if has_thumb {
                    let thumb_origin = Origin {
                        x: px(thumb_x),
                        y: px(thumb_y),
                    };
                    let thumb_size = Size {
                        width: px(thumb_w),
                        height: px(thumb_h),
                    };
                    let thumb_radii = Corners::all(px(thumb_r));

                    if let Some(ring_color) = v.focus_ring_color {
                        if split_track || (thumb_h - thumb_w).abs() > 0.5 {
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
                                Corners::all(px(thumb_r + expand)),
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

                    if let Some(lens) = &v.thumb_lens_backdrop {
                        let p = if anim_on {
                            *paint_cx.read(press_val)?
                        } else if *paint_cx.read(pressed)? {
                            1.0
                        } else {
                            0.0
                        };
                        let stretch = if anim_on {
                            *paint_cx.read(stretch_val)?
                        } else {
                            0.0
                        };
                        let p_clamped = p.clamp(-0.12, 1.18);
                        let p_unit = p_clamped.clamp(0.0, 1.0);
                        let shadow_fade = (1.0 - p_unit / 0.35).clamp(0.0, 1.0);
                        if shadow_fade > 0.01 {
                            for shadow in v.thumb_shadows.iter().filter(|s| !s.inset) {
                                let mut faded = *shadow;
                                faded.color.alpha =
                                    (f32::from(faded.color.alpha) * shadow_fade).round() as u8;
                                if faded.color.alpha > 0 {
                                    paint_cx.paint_shadow(
                                        thumb_origin,
                                        thumb_size,
                                        thumb_radii,
                                        faded,
                                    )?;
                                }
                            }
                        }
                        let lens_fade = smoothstep(0.0, 0.50, p_unit);
                        if lens_fade > 0.005 {
                            let base_sx = (1.0 + (lens.scale - 1.0) * p_clamped).clamp(0.85, 1.95);
                            let base_sy = (1.0
                                + (lens.scale_y.unwrap_or(lens.scale) - 1.0) * p_clamped)
                                .clamp(0.85, 1.95);
                            let sx = (base_sx * (1.0 + stretch.abs())).clamp(0.8, 2.0);
                            let sy = (base_sy * (1.0 - stretch.abs() * 0.45)).clamp(0.8, 2.0);
                            lens.paint_in_transformed(
                                paint_cx,
                                thumb_origin,
                                thumb_size,
                                sx,
                                sy,
                                None,
                                lens_fade,
                            )?;
                            let drop_fade = lens_fade * 0.75;
                            if drop_fade > 0.01 {
                                let drop_origin = Origin {
                                    x: px(thumb_x - thumb_w * (sx - 1.0) * 0.5),
                                    y: px(thumb_y - thumb_h * (sy - 1.0) * 0.5),
                                };
                                let drop_size = Size {
                                    width: px(thumb_w * sx),
                                    height: px(thumb_h * sy),
                                };
                                let drop_radii = Corners::all(px(999.0));
                                for shadow in v.thumb_shadows.iter().filter(|s| !s.inset) {
                                    let mut faded = *shadow;
                                    faded.color.alpha =
                                        (f32::from(faded.color.alpha) * drop_fade).round() as u8;
                                    if faded.color.alpha > 0 {
                                        paint_cx.paint_shadow(
                                            drop_origin,
                                            drop_size,
                                            drop_radii,
                                            faded,
                                        )?;
                                    }
                                }
                            }
                        }
                        let white_alpha = 1.0 - smoothstep(0.04, 0.72, p_unit);
                        if white_alpha > 0.005 {
                            paint_cx.fill_rounded_rect(
                                thumb_origin,
                                thumb_size,
                                thumb_radii,
                                scale_fill_alpha(v.thumb_bg.clone(), white_alpha),
                            )?;
                        }
                    } else {
                        for shadow in v.thumb_shadows.iter().filter(|s| !s.inset) {
                            paint_cx.paint_shadow(
                                thumb_origin,
                                thumb_size,
                                thumb_radii,
                                *shadow,
                            )?;
                        }
                        if let Some(backdrop) = &v.thumb_backdrop {
                            backdrop.paint_in(paint_cx, thumb_origin, thumb_size)?;
                        }

                        let border_w = v.thumb_border_width.get().max(0.0).min(thumb_w * 0.45);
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
                                    Corners::all(px((thumb_r - border_w).max(0.0))),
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
                            paint_cx.paint_shadow(
                                thumb_origin,
                                thumb_size,
                                thumb_radii,
                                *shadow,
                            )?;
                        }
                    }
                } else if let Some(ring_color) = v.focus_ring_color
                    && track_w > 0.0
                    && track_h > 0.0
                {
                    let expand = 3.0_f32;
                    paint_cx.fill_rounded_rect(
                        Origin {
                            x: px(pad_x - expand),
                            y: px(track_y - expand),
                        },
                        Size {
                            width: px(track_w + expand * 2.0),
                            height: px(track_h + expand * 2.0),
                        },
                        Corners::all(px(track_r + expand)),
                        Fill::Solid(Rgba::new(
                            ring_color.red,
                            ring_color.green,
                            ring_color.blue,
                            (f32::from(ring_color.alpha) * 0.28).round() as u8,
                        )),
                    )?;
                }

                Ok(())
            });

        if let Some(a11y_label) = self.accessible_label {
            node = node.label(a11y_label);
        }

        if let Some(handle) = self.focus_handle {
            node = node.track_focus(handle);
        }

        if let Some(decorator) = self.decorator {
            node = decorator(node, state_sig, visual, cx);
        }
        node.style().refine(&self.user_style);
        node
    }
}
