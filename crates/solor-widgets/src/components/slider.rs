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

use super::shared::{IntoValueBinding, ValueBinding, ValueTransition, circle_points};
use crate::{
    appearance::{SliderSpec, SliderState, SliderStyle, WidgetThemeRuntime, resolve_widget_theme},
    style::ControlSize,
};

type ChangeCallback = Rc<dyn Fn(f64, &mut Context<'_>) -> Result<()>>;
type SliderStyleFn = Rc<dyn Fn(&mut SliderStyle, SliderState)>;
type SliderStyleCxFn = Rc<dyn Fn(&mut SliderStyle, SliderState, &ReadContext<'_>) -> Result<()>>;
type SliderDecoratorFn =
    Box<dyn FnOnce(Div, Signal<SliderState>, Signal<SliderStyle>, &mut Context<'_>) -> Div>;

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
                if dragging.is_some() {
                    return Ok(false);
                }
                let target = range.fraction(*r.read(snapped_value)?);
                Ok((*r.read(anim_frac)? - target).abs() > 1e-3)
            })
            .expect("slider anim tick signal");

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
                let on_change = on_change.clone();
                move |event, cx| {
                    if !event.is_primary_action() || *cx.read(is_disabled)? {
                        return Ok(());
                    }
                    cx.capture_pointer();
                    cx.set(pressed, true)?;

                    let v = cx.read(visual)?;
                    let thumb_w = v.thumb_width.get().max(2.0);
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
                let anim_on = *paint_cx.read(animations_enabled)?;
                let w = paint_cx.size.width.get();
                let h = paint_cx.size.height.get();
                if w <= 0.0 || h <= 0.0 {
                    return Ok(());
                }
                let frac = match *paint_cx.read(drag_frac)? {
                    Some(p) => p.clamp(0.0, 1.0),
                    None if anim_on => paint_cx.read(anim_frac)?.clamp(0.0, 1.0),
                    None => range.fraction(*paint_cx.read(snapped_value)?),
                };

                let thumb_w = v.thumb_width.get().max(2.0).min(w);
                let thumb_h = if wavy {
                    v.thumb_height.get().max(10.0).min(h).min(28.0)
                } else {
                    v.thumb_height.get().max(10.0).min(h)
                };
                let pad_x = thumb_w * 0.5;
                let track_w = (w - thumb_w).max(0.0);
                let center_y = h * 0.5;
                let track_h = v.track_height.get().max(2.0).min(h);
                let track_r = v.track_radius.get().max(0.0);
                let thumb_r = v.thumb_radius.get().max(0.0);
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
                            // End-stop dot on the inactive track when split around a vertical bar handle.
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
                            Corners::all(px(track_r)),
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
                                Corners::all(px(track_r)),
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
                let thumb_radii = Corners::all(px(thumb_r));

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

                for shadow in v.thumb_shadows.iter().filter(|s| !s.inset) {
                    paint_cx.paint_shadow(thumb_origin, thumb_size, thumb_radii, *shadow)?;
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

        if let Some(decorator) = self.decorator {
            node = decorator(node, state_sig, visual, cx);
        }
        node.style().refine(&self.user_style);
        node
    }
}
