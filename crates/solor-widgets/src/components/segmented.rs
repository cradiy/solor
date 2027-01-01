//! Equal-width, sliding-indicator [`Segmented`] selection widget.
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

use crate::{Interactive, Pressable, RovingFocus, RovingItem, RovingOrientation};
use anyhow::Result;
use solor::{
    Context, Div, Fill, FocusHandle, IntoElement, Length, ReadContext, Render, Rgba, SharedString,
    Signal, Styled, Transition, TransitionProperty, component, div,
    layout::{Origin, Size},
    pointer::PointerId,
    px,
    semantics::{Checked, Orientation, Role},
    style::{Background, BorderStyle, Corners, PointerEvents, Property, StyleRefinement},
    text,
};

use super::{
    interaction::LazyFeedback,
    shared::{
        IntoSelectionValue, PillLensSpring, SelectionValue, ValueTransition, pill_lens_crossfade,
        pill_thumb_lens_deformed_scale, scale_fill_alpha,
    },
};
use crate::{
    appearance::{
        SegmentItemStyle, SegmentState, SegmentedSpec, SegmentedStyle, WidgetThemeRuntime,
        resolve_widget_theme,
    },
    icon::{IconContext, IconSource},
    style::ControlSize,
};

type ChangeCallback = Rc<dyn Fn(SharedString, &mut Context<'_>) -> Result<()>>;
type SegmentedStyleFn = Rc<dyn Fn(&mut SegmentedStyle)>;
type SegmentItemStyleFn = Rc<dyn Fn(&mut SegmentItemStyle, SegmentState)>;
type SegmentItemStyleCxFn =
    Rc<dyn Fn(&mut SegmentItemStyle, SegmentState, &ReadContext<'_>) -> Result<()>>;
type SegmentedDecoratorFn = Box<dyn FnOnce(Div, &mut Context<'_>) -> Div>;

#[derive(Clone)]
struct SegHighlightEntry {
    label: Property<SharedString>,
    icon: Option<IconSource>,
    show_label: bool,
    disabled: bool,
}

#[derive(Clone, Copy, Debug)]
struct SegmentedDrag {
    pointer_id: PointerId,
    start_x: f32,
    inner_x: f32,
    inner_w: f32,
    dragging: bool,
}

impl SegmentedDrag {
    fn slot_pos(&self, pointer_x: f32, count: usize) -> f32 {
        if count <= 1 || self.inner_w <= 0.0 {
            return 0.0;
        }
        let frac = ((pointer_x - self.inner_x) / self.inner_w).clamp(0.0, 1.0);
        (frac * count as f32 - 0.5).clamp(0.0, (count - 1) as f32)
    }
}

/// Choice entry inside a [`Segmented`] control.
#[derive(Clone, Debug)]
pub struct Segment {
    /// Unique value emitted when this segment becomes active.
    pub value: SharedString,
    /// Display and accessible label for this segment.
    pub label: Property<SharedString>,
    /// Optional icon rendered before (or instead of) the text label.
    pub icon: Option<IconSource>,
    /// Whether the visible text label is rendered (`false` keeps `label` for accessibility).
    pub show_label: bool,
    /// Disables interaction and navigation for this individual segment.
    pub disabled: bool,
}

impl Segment {
    /// Creates an enabled segment with `value` and display `label`.
    pub fn new(value: impl Into<SharedString>, label: impl Into<Property<SharedString>>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            icon: None,
            show_label: true,
            disabled: false,
        }
    }

    /// Adds a leading icon rendered alongside [`Self::label`].
    pub fn icon(mut self, icon: impl Into<IconSource>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Configures this segment as icon-only while preserving [`Self::label`] as accessible text.
    pub fn icon_only(mut self, icon: impl Into<IconSource>) -> Self {
        self.icon = Some(icon.into());
        self.show_label = false;
        self
    }

    /// Marks this individual segment as disabled.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

/// Equal-width horizontal segmented control with single-Tab roving focus and animated pill indicator.
pub struct Segmented {
    segments: Vec<Segment>,
    selected: SelectionValue,
    accessible_label: Option<Property<SharedString>>,
    disabled: Property<bool>,
    on_change: Option<ChangeCallback>,
    full_width: bool,
    variant: Option<String>,
    size: ControlSize,
    focus_handles: Vec<Option<FocusHandle>>,
    transition_duration: Duration,
    theme: Option<WidgetThemeRuntime>,
    user_style: StyleRefinement,
    style_override: Option<SegmentedStyleFn>,
    item_override: Option<SegmentItemStyleFn>,
    item_cx_override: Option<SegmentItemStyleCxFn>,
    decorator: Option<SegmentedDecoratorFn>,
}

impl Segmented {
    /// Creates a segmented control presenting `segments` bound to `selected`.
    pub fn new(
        segments: impl IntoIterator<Item = Segment>,
        selected: impl IntoSelectionValue,
    ) -> Self {
        let segments: Vec<Segment> = segments.into_iter().collect();
        let focus_handles = vec![None; segments.len()];
        Self {
            segments,
            selected: selected.into_selection_value(),
            accessible_label: None,
            disabled: false.into(),
            on_change: None,
            full_width: false,
            variant: None,
            size: ControlSize::Md,
            focus_handles,
            transition_duration: Duration::from_millis(160),
            theme: None,
            user_style: StyleRefinement::default(),
            style_override: None,
            item_override: None,
            item_cx_override: None,
            decorator: None,
        }
    }

    /// Sets the callback invoked when clicking or arrow-navigating selects a segment value.
    pub fn on_change(
        mut self,
        callback: impl Fn(SharedString, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_change = Some(Rc::new(callback));
        self
    }

    /// Disables all segments in the control.
    pub fn disabled(mut self, disabled: impl Into<Property<bool>>) -> Self {
        self.disabled = disabled.into();
        self
    }

    /// Sets an accessible group label on the control container.
    pub fn accessible_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }

    /// Expands the control to fill `100%` of its container width.
    pub fn full_width(mut self, full_width: bool) -> Self {
        self.full_width = full_width;
        self
    }

    /// Selects a named variant.
    pub fn variant(mut self, variant: impl Into<String>) -> Self {
        self.variant = Some(variant.into());
        self
    }

    /// Selects a preset control size (`Sm`, `Md`, or `Lg`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    /// Attaches an explicit [`FocusHandle`] for a specific segment index.
    pub fn option_focus_handle(mut self, index: usize, handle: FocusHandle) -> Self {
        if let Some(slot) = self.focus_handles.get_mut(index) {
            *slot = Some(handle);
        }
        self
    }

    /// Sets the sliding pill indicator duration (`Duration::ZERO` snaps immediately).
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

    /// Customizes the track and indicator [`SegmentedStyle`] in pure Rust.
    pub fn style_with(mut self, f: impl Fn(&mut SegmentedStyle) + 'static) -> Self {
        self.style_override = Some(Rc::new(f));
        self
    }

    /// Customizes each segment's [`SegmentItemStyle`] based on live [`SegmentState`].
    pub fn item_style_with(
        mut self,
        f: impl Fn(&mut SegmentItemStyle, SegmentState) + 'static,
    ) -> Self {
        self.item_override = Some(Rc::new(f));
        self
    }

    /// Customizes each segment's [`SegmentItemStyle`] with reactive [`ReadContext`] access.
    pub fn item_style_with_cx(
        mut self,
        f: impl Fn(&mut SegmentItemStyle, SegmentState, &ReadContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.item_cx_override = Some(Rc::new(f));
        self
    }

    /// Applies a structural or custom-paint decorator to the segmented container [`Div`].
    pub fn decorate(mut self, f: impl FnOnce(Div, &mut Context<'_>) -> Div + 'static) -> Self {
        self.decorator = Some(Box::new(f));
        self
    }
}

impl Styled for Segmented {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.user_style
    }
}

impl Render for Segmented {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let theme_runtime = resolve_widget_theme(cx, self.theme);
        let variant: Option<Rc<str>> = self.variant.map(Rc::from);
        let size = self.size;
        let full_width = self.full_width;
        let transition_duration = self.transition_duration;
        let style_override = self.style_override;
        let item_override = self.item_override;
        let item_cx_override = self.item_cx_override;
        let highlight_entries: Rc<[SegHighlightEntry]> = self
            .segments
            .iter()
            .map(|seg| SegHighlightEntry {
                label: seg.label.clone(),
                icon: seg.icon.clone(),
                show_label: seg.show_label,
                disabled: seg.disabled,
            })
            .collect();

        let selected_prop = self.selected;
        let selected_writer = selected_prop.clone();
        let selected_sig = cx
            .derived(move |r| selected_prop.read(r))
            .expect("segmented selected signal");

        let group_disabled_prop = self.disabled;
        let group_disabled_sig = cx
            .derived({
                let group_disabled_prop = group_disabled_prop.clone();
                move |r| Ok(r.read_prop(&group_disabled_prop)?)
            })
            .expect("segmented disabled signal");

        let segment_meta: Rc<[(SharedString, bool)]> = self
            .segments
            .iter()
            .map(|seg| (seg.value.clone(), seg.disabled))
            .collect();

        let selected_index = cx
            .derived({
                let segment_meta = Rc::clone(&segment_meta);
                move |r| {
                    let cur = r.read(selected_sig)?;
                    Ok(cur
                        .as_ref()
                        .and_then(|val| segment_meta.iter().position(|(v, _)| v == val)))
                }
            })
            .expect("segmented selected index signal");

        let root_visual = cx
            .derived({
                let variant = variant.clone();
                move |r| {
                    let dis = *r.read(group_disabled_sig)?;
                    let spec = SegmentedSpec {
                        variant: variant.as_deref(),
                        size,
                        full_width,
                    };
                    let mut resolved = match theme_runtime {
                        Some(rt) => r.read(rt.state_signal())?.theme.segmented_style(spec, dis),
                        None => SegmentedStyle::unstyled(spec, dis),
                    };
                    if let Some(f) = &style_override {
                        f(&mut resolved);
                    }
                    Ok(resolved)
                }
            })
            .expect("segmented root visual signal");

        let animations_enabled = cx
            .derived(move |r| {
                let dis = *r.read(group_disabled_sig)?;
                let reduced = match theme_runtime {
                    Some(rt) => r.read(rt.state_signal())?.reduced_motion,
                    None => false,
                };
                Ok(!reduced && !transition_duration.is_zero() && !dis)
            })
            .expect("segmented animations enabled");

        let initial_index = cx.read(selected_index).ok().and_then(|v| *v).unwrap_or(0) as f32;
        let anim_index = cx.signal(initial_index);
        let drag_index: Signal<Option<f32>> = cx.signal(None);
        let travel_val = cx.signal(0.0_f32);
        let deform_val = cx.signal(0.0_f32);
        let settle_glow = cx.signal(0.0_f32);
        let hold_pending = cx.signal(false);
        let spring_active = cx.signal(false);
        let pressed_count = cx.signal(0_usize);
        let measured_inner: Signal<Option<(f32, f32)>> = cx.signal(None);
        let seg_count = self.segments.len();
        let has_lens_sig = cx
            .derived(move |r| {
                let rv = r.read(root_visual)?;
                Ok(rv.sliding_indicator && rv.indicator_lens_backdrop.is_some())
            })
            .expect("segmented lens visibility");
        let has_lens_initial = cx.read(has_lens_sig).copied().unwrap_or(false);
        let lens_clip_active = cx
            .derived(move |r| {
                let anim_pos = *r.read(anim_index)?;
                let pos_diff = r
                    .read(selected_index)?
                    .map_or(0.0_f32, |idx| (idx as f32 - anim_pos).abs());
                Ok(*r.read(has_lens_sig)?
                    && *r.read(animations_enabled)?
                    && (*r.read(travel_val)? > 0.005 || pos_diff > 0.02)
                    && r.read(measured_inner)?.is_some()
                    && seg_count > 0)
            })
            .expect("segmented lens clip active");
        let has_droplet_sig = cx
            .derived(move |r| {
                let rv = r.read(root_visual)?;
                Ok(rv.sliding_indicator
                    && rv
                        .indicator_lens_backdrop
                        .as_ref()
                        .is_some_and(|b| b.droplet_overlay.is_some()))
            })
            .expect("segmented droplet overlay presence");
        let lens_geom = cx
            .derived(move |r| {
                let rv = r.read(root_visual)?;
                let pad_x = rv.padding_x.get().max(0.0);
                let pad_y = rv.padding_y.get().max(0.0);
                let Some((inner_w, inner_h)) = *r.read(measured_inner)? else {
                    return Ok((
                        0.0_f32, 0.0_f32, 0.0_f32, 0.0_f32, 1.0_f32, pad_x, pad_y, 0.0_f32, 0.0_f32,
                    ));
                };
                if seg_count == 0 || inner_w <= 0.0 || inner_h <= 0.0 {
                    return Ok((0.0, 0.0, 0.0, 0.0, 1.0, pad_x, pad_y, inner_w, inner_h));
                }
                let outer_h = inner_h + 2.0 * pad_y;
                let slot_w = inner_w / (seg_count as f32);
                let pos = *r.read(anim_index)?;
                let travel = *r.read(travel_val)?;
                let deform = *r.read(deform_val)?;
                let (sx, sy) =
                    pill_thumb_lens_deformed_scale(outer_h, inner_h, slot_w, pad_x, travel, deform);
                let cap_stretch =
                    (1.0 + 0.16 * travel.clamp(0.0, 1.0) + deform.clamp(0.0, 0.38) * 0.55)
                        .clamp(1.0, 1.85);
                let clip_w = slot_w * sx;
                let clip_h = inner_h * sy;
                let clip_left = pad_x + slot_w * pos - (clip_w - slot_w) * 0.5;
                let clip_top = pad_y - (clip_h - inner_h) * 0.5;
                Ok((
                    clip_left,
                    clip_top,
                    clip_w,
                    clip_h,
                    cap_stretch,
                    pad_x,
                    pad_y,
                    inner_w,
                    inner_h,
                ))
            })
            .expect("segmented lens geometry");
        let anim_needs_tick = cx
            .derived(move |r| {
                let rv = r.read(root_visual)?;
                if !rv.sliding_indicator {
                    return Ok(false);
                }
                let Some(target) = *r.read(selected_index)? else {
                    return Ok(false);
                };
                if !*r.read(animations_enabled)? {
                    return Ok(false);
                }
                let cur_pos = *r.read(anim_index)?;
                if rv.indicator_backdrop.is_some() || rv.indicator_lens_backdrop.is_some() {
                    let drag = *r.read(drag_index)?;
                    let target_pos = drag.unwrap_or(target as f32);
                    let pressed_any = *r.read(pressed_count)? > 0;
                    let travelling =
                        drag.is_some() || (cur_pos - target_pos).abs() > 0.05 || pressed_any;
                    let travel_target = if travelling { 1.0_f32 } else { 0.0_f32 };
                    return Ok(*r.read(spring_active)?
                        || *r.read(hold_pending)?
                        || *r.read(settle_glow)? > 0.005
                        || r.read(deform_val)?.abs() > 0.002
                        || (cur_pos - target_pos).abs() > 1e-3
                        || (*r.read(travel_val)? - travel_target).abs() > 1e-3);
                }
                Ok((cur_pos - target as f32).abs() > 1e-3)
            })
            .expect("segmented anim tick signal");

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
        let timing = Transition::new(timing_duration).ease_out();

        let first_enabled = self
            .segments
            .iter()
            .position(|seg| !seg.disabled)
            .unwrap_or(0);
        let fallback_active = cx.signal(first_enabled);
        let effective_active = cx
            .derived({
                let segment_meta = Rc::clone(&segment_meta);
                move |r| {
                    let current = r.read(selected_sig)?;
                    if let Some(val) = current.as_ref()
                        && let Some(idx) = segment_meta
                            .iter()
                            .position(|(opt_val, opt_disabled)| !*opt_disabled && opt_val == val)
                    {
                        return Ok(idx);
                    }
                    let fb = *r.read(fallback_active)?;
                    if segment_meta.get(fb).is_some_and(|(_, dis)| !*dis) {
                        return Ok(fb);
                    }
                    Ok(segment_meta.iter().position(|(_, dis)| !*dis).unwrap_or(0))
                }
            })
            .expect("segmented effective active index signal");

        let on_change = self.on_change;
        let roving = RovingFocus::new(effective_active, {
            let segment_meta = Rc::clone(&segment_meta);
            let on_change = on_change.clone();
            let selected_writer = selected_writer.clone();
            move |target_index, cx| {
                cx.set(fallback_active, target_index)?;
                if *cx.read(group_disabled_sig)? {
                    return Ok(());
                }
                let Some((val, seg_disabled)) = segment_meta.get(target_index) else {
                    return Ok(());
                };
                if *seg_disabled {
                    return Ok(());
                }
                let already = cx.read(selected_sig)?.as_ref() == Some(val);
                if !already {
                    selected_writer.write(Some(val.clone()), cx);
                    if let Some(cb) = &on_change {
                        cb(val.clone(), cx)?;
                    }
                }
                Ok(())
            }
        })
        .orientation(RovingOrientation::Horizontal)
        .loop_navigation(true)
        .home_end(true);

        let slide_state = Rc::new(RefCell::new(ValueTransition::new(initial_index)));
        let spring_state = Rc::new(RefCell::new(PillLensSpring::new(initial_index)));
        let drag_state: Rc<RefCell<Option<SegmentedDrag>>> = Rc::new(RefCell::new(None));
        let count = self.segments.len();

        let mut container = div()
            .relative()
            .flex()
            .flex_row()
            .flex_shrink(0.0)
            .items_stretch()
            .bind_base_style(root_visual, true, |v, s| {
                let has_any_lens =
                    v.indicator_backdrop.is_some() || v.indicator_lens_backdrop.is_some();
                let s = if v.divider_width.get() > 0.0 || !has_any_lens {
                    s.overflow_hidden()
                } else {
                    s.overflow_visible()
                };
                s.w(v.width)
                    .h(v.height)
                    .px(v.padding_x)
                    .py(v.padding_y)
                    .rounded(v.radius)
                    .bg(Background::Fixed(v.bg.clone()))
                    .border(v.border_width)
                    .border_style(if v.border_width.get() > 0.0 {
                        v.border_style
                    } else {
                        BorderStyle::None
                    })
                    .border_color(v.border_color)
                    .opacity(v.opacity)
            })
            .transition([TransitionProperty::Opacity], timing)
            .role(Role::Group)
            .orientation(Orientation::Horizontal)
            .on_frame_when(anim_needs_tick, {
                let spring_state = Rc::clone(&spring_state);
                move |now, cx| {
                    let Some(target_idx) = *cx.read(selected_index)? else {
                        return Ok(());
                    };
                    let rv = cx.read(root_visual)?;
                    let has_backdrop =
                        rv.indicator_backdrop.is_some() || rv.indicator_lens_backdrop.is_some();
                    if has_backdrop {
                        let drag = *cx.read(drag_index)?;
                        let was_active = *cx.read(spring_active)?;
                        let current = *cx.read(anim_index)?;
                        let pressed_any = *cx.read(pressed_count)? > 0;
                        let (
                            next_pos,
                            next_travel,
                            next_deform,
                            next_glow,
                            promoted_drag,
                            still_holding,
                            moving,
                        ) = spring_state.borrow_mut().step(
                            now,
                            target_idx,
                            count.saturating_sub(1) as f32,
                            current,
                            was_active,
                            drag,
                            pressed_any,
                        );
                        if let Some(pos) = promoted_drag {
                            cx.set(drag_index, Some(pos))?;
                        }
                        cx.set(anim_index, next_pos)?;
                        cx.set(travel_val, next_travel)?;
                        cx.set(deform_val, next_deform)?;
                        cx.set(settle_glow, next_glow)?;
                        cx.set(hold_pending, still_holding)?;
                        cx.set(spring_active, moving)
                    } else {
                        let target = target_idx as f32;
                        let current = *cx.read(anim_index)?;
                        let next =
                            slide_state
                                .borrow_mut()
                                .step(now, current, target, timing_duration);
                        cx.set(anim_index, next)
                    }
                }
            })
            .paint(move |paint_cx| {
                if count == 0 {
                    return Ok(());
                }
                let rv = paint_cx.read(root_visual)?.clone();
                let anim_on = *paint_cx.read(animations_enabled)?;
                let w = paint_cx.size.width.get();
                let h = paint_cx.size.height.get();
                if w <= 0.0 || h <= 0.0 {
                    return Ok(());
                }
                let has_above_lens = rv.indicator_lens_backdrop.is_some();
                let travel = if (rv.indicator_backdrop.is_some() || has_above_lens) && anim_on {
                    paint_cx.read(travel_val)?.clamp(0.0, 1.25)
                } else {
                    0.0
                };
                if let Some(backdrop) = &rv.backdrop {
                    let pad_x = rv.padding_x.get().max(0.0);
                    let pad_y = rv.padding_y.get().max(0.0);
                    let track_origin = Origin {
                        x: px(-pad_x),
                        y: px(-pad_y),
                    };
                    let track_size = Size {
                        width: px(w + 2.0 * pad_x),
                        height: px(h + 2.0 * pad_y),
                    };
                    backdrop.paint_in(paint_cx, track_origin, track_size)?;
                }
                let slot_w = w / (count as f32);
                let div_w = rv.divider_width.get().max(0.0);
                if rv.sliding_indicator
                    && let Some(target_idx) = *paint_cx.read(selected_index)?
                {
                    let pos = if anim_on {
                        *paint_cx.read(anim_index)?
                    } else {
                        target_idx as f32
                    };
                    let ind_origin = Origin {
                        x: px(slot_w * pos),
                        y: px(0.0),
                    };
                    let ind_size = Size {
                        width: px(slot_w),
                        height: px(h),
                    };
                    let outer_r = rv.indicator_radius.get().max(0.0).min(h * 0.5);
                    let ind_radii = if div_w > 0.0 && count > 1 {
                        let left_r = outer_r * (1.0 - pos.clamp(0.0, 1.0));
                        let right_r = outer_r * (1.0 - ((count - 1) as f32 - pos).clamp(0.0, 1.0));
                        Corners {
                            top_left: px(left_r),
                            top_right: px(right_r),
                            bottom_right: px(right_r),
                            bottom_left: px(left_r),
                        }
                    } else {
                        Corners::all(px(outer_r))
                    };
                    let rest_cross = if has_above_lens {
                        pill_lens_crossfade(travel).0
                    } else {
                        1.0
                    };
                    let shadow_fade = if has_above_lens {
                        rest_cross
                    } else {
                        (1.0 - travel.clamp(0.0, 1.0) * 0.5).clamp(0.0, 1.0)
                    };
                    let (rest_origin, rest_size, rest_radii) =
                        if has_above_lens && travel > 0.005 && rest_cross > 0.005 {
                            let pad_x = rv.padding_x.get().max(0.0);
                            let pad_y = rv.padding_y.get().max(0.0);
                            let deform = *paint_cx.read(deform_val)?;
                            let (lsx, lsy) = pill_thumb_lens_deformed_scale(
                                h + 2.0 * pad_y,
                                h,
                                slot_w,
                                pad_x,
                                travel,
                                deform,
                            );
                            let rsx = 1.0 + (lsx - 1.0) * 0.45;
                            let rsy = 1.0 + (lsy - 1.0) * 0.45;
                            let rw = slot_w * rsx;
                            let rh = h * rsy;
                            let r_outer = rv.indicator_radius.get().max(0.0).min(rh * 0.5);
                            let r_radii = if div_w > 0.0 && count > 1 {
                                let left_r = r_outer * (1.0 - pos.clamp(0.0, 1.0));
                                let right_r =
                                    r_outer * (1.0 - ((count - 1) as f32 - pos).clamp(0.0, 1.0));
                                Corners {
                                    top_left: px(left_r),
                                    top_right: px(right_r),
                                    bottom_right: px(right_r),
                                    bottom_left: px(left_r),
                                }
                            } else {
                                Corners::all(px(r_outer))
                            };
                            (
                                Origin {
                                    x: px(slot_w * pos - (rw - slot_w) * 0.5),
                                    y: px(-(rh - h) * 0.5),
                                },
                                Size {
                                    width: px(rw),
                                    height: px(rh),
                                },
                                r_radii,
                            )
                        } else {
                            (ind_origin, ind_size, ind_radii)
                        };
                    if has_above_lens && travel > 0.005 {
                        let pad_x = rv.padding_x.get().max(0.0);
                        let pad_y = rv.padding_y.get().max(0.0);
                        let deform = *paint_cx.read(deform_val)?;
                        let (lsx, lsy) = pill_thumb_lens_deformed_scale(
                            h + 2.0 * pad_y,
                            h,
                            slot_w,
                            pad_x,
                            travel,
                            deform,
                        );
                        let sw = slot_w * lsx;
                        let sh = h * lsy;
                        let shadow_origin = Origin {
                            x: px(slot_w * pos - (sw - slot_w) * 0.5),
                            y: px(-(sh - h) * 0.5),
                        };
                        let shadow_size = Size {
                            width: px(sw),
                            height: px(sh),
                        };
                        let shadow_radii =
                            Corners::all(px(rv.indicator_radius.get().max(0.0).min(sh * 0.5)));
                        for shadow in rv.indicator_shadows.iter().filter(|s| !s.inset) {
                            if shadow.color.alpha > 0 {
                                paint_cx.paint_shadow(
                                    shadow_origin,
                                    shadow_size,
                                    shadow_radii,
                                    *shadow,
                                )?;
                            }
                        }
                    } else if shadow_fade > 0.005 {
                        for shadow in rv.indicator_shadows.iter().filter(|s| !s.inset) {
                            let mut s = *shadow;
                            s.color.alpha = (f32::from(s.color.alpha) * shadow_fade).round() as u8;
                            if s.color.alpha > 0 {
                                paint_cx.paint_shadow(rest_origin, rest_size, rest_radii, s)?;
                            }
                        }
                    }
                    if let Some(backdrop) = &rv.indicator_backdrop {
                        let sx = (1.0 + 0.09 * travel).clamp(0.92, 1.3);
                        let sy = (1.0 + 0.24 * travel).clamp(0.92, 1.45);
                        backdrop.paint_in_scaled(paint_cx, ind_origin, ind_size, sx, sy)?;
                    }
                    let fill_alpha = if has_above_lens {
                        rest_cross
                    } else if rv.indicator_backdrop.is_some() {
                        (1.0 - 0.80 * travel.clamp(0.0, 1.0)).clamp(0.0, 1.0)
                    } else {
                        1.0
                    };
                    if fill_alpha > 0.005 {
                        paint_cx.fill_rounded_rect(
                            rest_origin,
                            rest_size,
                            rest_radii,
                            scale_fill_alpha(rv.indicator_bg, fill_alpha),
                        )?;
                    }
                    if !has_above_lens || fill_alpha > 0.005 {
                        let inset_fade = if has_above_lens { fill_alpha } else { 1.0 };
                        for shadow in rv.indicator_shadows.iter().filter(|s| s.inset) {
                            let mut s = *shadow;
                            s.color.alpha = (f32::from(s.color.alpha) * inset_fade).round() as u8;
                            if s.color.alpha > 0 {
                                paint_cx.paint_shadow(rest_origin, rest_size, rest_radii, s)?;
                            }
                        }
                    }
                }
                if rv.sliding_indicator && div_w > 0.0 && rv.border_color.alpha > 0 {
                    for split in 1..count {
                        let x = (slot_w * split as f32 - div_w * 0.5).round();
                        paint_cx.fill_rounded_rect(
                            Origin {
                                x: px(x),
                                y: px(0.0),
                            },
                            Size {
                                width: px(div_w),
                                height: px(h),
                            },
                            Corners::all(px(0.0)),
                            Fill::Solid(rv.border_color),
                        )?;
                    }
                }
                Ok(())
            });

        if let Some(a11y_label) = self.accessible_label {
            container = container.label(a11y_label);
        }

        for (index, segment) in self.segments.into_iter().enumerate() {
            let hovered = cx.signal(false);
            let pressed = cx.signal(false);
            let focus_visible = cx.signal(false);

            let seg_value = segment.value;
            let seg_disabled = segment.disabled;
            let item_disabled_prop: Property<bool> = if seg_disabled {
                true.into()
            } else {
                group_disabled_prop.clone()
            };
            let item_disabled_sig = cx
                .derived({
                    let item_disabled_prop = item_disabled_prop.clone();
                    move |r| Ok(r.read_prop(&item_disabled_prop)?)
                })
                .expect("segmented item disabled signal");

            let is_selected = cx
                .derived({
                    let seg_value = seg_value.clone();
                    move |r| Ok(r.read(selected_sig)?.as_ref() == Some(&seg_value))
                })
                .expect("segmented item selected signal");

            let visual = cx
                .derived({
                    let variant = variant.clone();
                    let item_override = item_override.clone();
                    let item_cx_override = item_cx_override.clone();
                    let is_first = index == 0;
                    let is_last = index + 1 == count;
                    move |r| {
                        let disabled = *r.read(item_disabled_sig)?;
                        let lens_on = *r.read(lens_clip_active)?;
                        let st = SegmentState {
                            selected: !lens_on && *r.read(is_selected)?,
                            hovered: !disabled && *r.read(hovered)?,
                            pressed: !disabled && *r.read(pressed)?,
                            focused: !disabled && *r.read(focus_visible)?,
                            disabled,
                            is_first,
                            is_last,
                        };
                        let spec = SegmentedSpec {
                            variant: variant.as_deref(),
                            size,
                            full_width,
                        };
                        let (mut resolved, reduced) = match theme_runtime {
                            Some(rt) => {
                                let state = r.read(rt.state_signal())?;
                                (
                                    state.theme.segment_item_style(spec, st),
                                    state.reduced_motion,
                                )
                            }
                            None => (SegmentItemStyle::unstyled(spec, st), false),
                        };
                        if reduced {
                            resolved.feedback.animations_enabled = false;
                        }
                        if disabled {
                            resolved.feedback.state_opacity = 0.0;
                            resolved.feedback.ripple = None;
                        }
                        if let Some(f) = &item_override {
                            f(&mut resolved, st);
                        }
                        if let Some(f) = &item_cx_override {
                            f(&mut resolved, st, r)?;
                        }
                        if lens_on && *r.read(has_droplet_sig)? {
                            let clear = Rgba::new(0, 0, 0, 0);
                            resolved.bg = clear;
                            resolved.fg = clear;
                            resolved.icon_color = clear;
                        }
                        Ok(resolved)
                    }
                })
                .expect("segmented item visual signal");

            let was_pressed = Cell::new(false);
            let press_behavior = Pressable::new({
                let on_change = on_change.clone();
                let seg_value = seg_value.clone();
                let selected_writer = selected_writer.clone();
                move |cx| {
                    if *cx.read(item_disabled_sig)? {
                        return Ok(());
                    }
                    cx.set(fallback_active, index)?;
                    let already = cx.read(selected_sig)?.as_ref() == Some(&seg_value);
                    if !already {
                        selected_writer.write(Some(seg_value.clone()), cx);
                        if let Some(cb) = &on_change {
                            cb(seg_value.clone(), cx)?;
                        }
                    }
                    Ok(())
                }
            })
            .on_pressed_change(move |is_p, cx| {
                cx.set(pressed, is_p)?;
                let active_sel = is_p && *cx.read(is_selected)?;
                if was_pressed.replace(active_sel) != active_sel {
                    let cur = *cx.read(pressed_count)?;
                    cx.set(
                        pressed_count,
                        if active_sel {
                            cur + 1
                        } else {
                            cur.saturating_sub(1)
                        },
                    )?;
                }
                Ok(())
            });

            let mut roving_item = RovingItem::new(index).disabled(item_disabled_prop);
            if let Some(Some(handle)) = self.focus_handles.get(index) {
                roving_item = roving_item.handle(*handle);
            }

            let feedback = LazyFeedback::new(cx);
            let feedback_down = feedback.clone();

            let mut item = div()
                .relative()
                .overflow_hidden()
                .flex()
                .flex_row()
                .flex_1()
                .min_w(px(0.0))
                .items_center()
                .justify_center()
                .bind_base_style(visual, true, |v, s| {
                    s.px(v.padding_x)
                        .gap(v.gap)
                        .rounded_tl(v.radius.top_left)
                        .rounded_tr(v.radius.top_right)
                        .rounded_br(v.radius.bottom_right)
                        .rounded_bl(v.radius.bottom_left)
                        .bg(Background::Fixed(Fill::Solid(v.bg)))
                        .outline_style(v.focus_ring.style)
                        .outline_width(v.focus_ring.width)
                        .outline_offset(v.focus_ring.offset)
                        .outline_color(v.focus_ring.color)
                        .cursor(v.cursor)
                })
                .bind_base_style(root_visual, true, move |rv, s| {
                    let show_div = !rv.sliding_indicator
                        && index > 0
                        && rv.divider_width.get() > 0.0
                        && rv.border_color.alpha > 0;
                    s.border_l(if show_div { rv.divider_width } else { px(0.0) })
                        .border_left_style(if show_div {
                            BorderStyle::Solid
                        } else {
                            BorderStyle::None
                        })
                        .border_left_color(rv.border_color)
                })
                .transition([TransitionProperty::BackgroundColor], timing)
                .role(Role::Radio)
                .checked(Property::from_signal(is_selected, |s| Checked::from(*s)))
                .selected(Property::from_signal(is_selected, |s| *s))
                .label(segment.label.clone())
                .touch_min_size(Size {
                    width: initial_touch,
                    height: initial_touch,
                })
                .pressable(press_behavior)
                .roving_item(&roving, roving_item)
                .on_hover(move |entered, cx| cx.set(hovered, entered))
                .on_focus_visible(move |visible, cx| cx.set(focus_visible, visible))
                .on_blur(move |cx| cx.set(focus_visible, false))
                .on_pointer_down({
                    let drag_state = Rc::clone(&drag_state);
                    let spring_state = Rc::clone(&spring_state);
                    move |event, cx| {
                        if !event.is_primary_action() {
                            return Ok(());
                        }
                        let spec = cx.read(visual)?.feedback;
                        feedback_down.begin(spec, Some(event.local_position()), cx)?;
                        if count > 1 && !*cx.read(group_disabled_sig)? {
                            let rv = cx.read(root_visual)?;
                            if rv.sliding_indicator && rv.indicator_lens_backdrop.is_some() {
                                if !*cx.read(is_selected)? {
                                    spring_state
                                        .borrow_mut()
                                        .start_hold(index, event.pointer_id());
                                    cx.set(hold_pending, true)?;
                                }
                                let bounds = event.bounds();
                                let slot_w = bounds.size.width.get();
                                if slot_w > 0.0 {
                                    let inner_w = slot_w * (count as f32);
                                    let inner_h = bounds.size.height.get();
                                    cx.set(measured_inner, Some((inner_w, inner_h)))?;
                                    *drag_state.borrow_mut() = Some(SegmentedDrag {
                                        pointer_id: event.pointer_id(),
                                        start_x: event.sample.position.x.get(),
                                        inner_x: bounds.origin.x.get() - (index as f32) * slot_w,
                                        inner_w,
                                        dragging: false,
                                    });
                                    cx.capture_pointer();
                                }
                            }
                        }
                        Ok(())
                    }
                })
                .on_pointer_move({
                    let drag_state = Rc::clone(&drag_state);
                    let spring_state = Rc::clone(&spring_state);
                    move |event, cx| {
                        let mut guard = drag_state.borrow_mut();
                        let Some(drag) = guard.as_mut() else {
                            return Ok(());
                        };
                        if drag.pointer_id != event.pointer_id() {
                            return Ok(());
                        }
                        let px_x = event.sample.position.x.get();
                        if !drag.dragging {
                            if (px_x - drag.start_x).abs() < 5.0 {
                                return Ok(());
                            }
                            drag.dragging = true;
                            if spring_state.borrow_mut().clear_hold(event.pointer_id()) {
                                cx.set(hold_pending, false)?;
                            }
                        }
                        let pos = drag.slot_pos(px_x, count);
                        drop(guard);
                        cx.set(drag_index, Some(pos))
                    }
                })
                .on_pointer_up({
                    let drag_state = Rc::clone(&drag_state);
                    let spring_state = Rc::clone(&spring_state);
                    let segment_meta = Rc::clone(&segment_meta);
                    let on_change = on_change.clone();
                    let selected_writer = selected_writer.clone();
                    let seg_value = seg_value.clone();
                    move |event, cx| {
                        if !event.is_primary_action() {
                            return Ok(());
                        }
                        if spring_state.borrow_mut().clear_hold(event.pointer_id()) {
                            cx.set(hold_pending, false)?;
                        }
                        let maybe = {
                            let mut guard = drag_state.borrow_mut();
                            if guard
                                .as_ref()
                                .is_some_and(|d| d.pointer_id == event.pointer_id())
                            {
                                guard.take()
                            } else {
                                None
                            }
                        };
                        let Some(drag) = maybe else {
                            return Ok(());
                        };
                        cx.set(drag_index, None)?;
                        if drag.dragging {
                            let pos = drag.slot_pos(event.sample.position.x.get(), count);
                            let nearest = (pos.round() as usize).min(count - 1);
                            let target_idx = if segment_meta.get(nearest).is_some_and(|(_, d)| !*d)
                            {
                                Some(nearest)
                            } else {
                                segment_meta
                                    .iter()
                                    .enumerate()
                                    .filter(|(_, (_, d))| !*d)
                                    .min_by_key(|(idx, _)| idx.abs_diff(nearest))
                                    .map(|(idx, _)| idx)
                            };
                            if let Some(idx) = target_idx
                                && let Some((val, _)) = segment_meta.get(idx)
                            {
                                cx.set(fallback_active, idx)?;
                                let already = cx.read(selected_sig)?.as_ref() == Some(val);
                                if !already {
                                    selected_writer.write(Some(val.clone()), cx);
                                    if let Some(cb) = &on_change {
                                        cb(val.clone(), cx)?;
                                    }
                                }
                            }
                        } else if !*cx.read(item_disabled_sig)? {
                            let local = event.local_position();
                            let bounds_size = event.bounds().size;
                            let inside = local.x.get() >= 0.0
                                && local.x.get() <= bounds_size.width.get()
                                && local.y.get() >= 0.0
                                && local.y.get() <= bounds_size.height.get();
                            if inside {
                                cx.set(fallback_active, index)?;
                                let already = cx.read(selected_sig)?.as_ref() == Some(&seg_value);
                                if !already {
                                    selected_writer.write(Some(seg_value.clone()), cx);
                                    if let Some(cb) = &on_change {
                                        cb(seg_value.clone(), cx)?;
                                    }
                                }
                            }
                        }
                        Ok(())
                    }
                })
                .on_pointer_cancel({
                    let drag_state = Rc::clone(&drag_state);
                    let spring_state = Rc::clone(&spring_state);
                    move |pointer_id, cx| {
                        if spring_state.borrow_mut().clear_hold(pointer_id) {
                            cx.set(hold_pending, false)?;
                        }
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
                            cx.set(drag_index, None)?;
                        }
                        Ok(())
                    }
                });

            item = feedback.attach(
                item,
                visual,
                |v| v.feedback,
                move |cx| Ok(*cx.read(pressed)?),
                cx,
            );

            if let Some(icon) = segment.icon {
                let icon_fg = cx
                    .derived(move |r| Ok(r.read(visual)?.icon_color))
                    .expect("segmented icon_fg");
                let icon_cx = IconContext {
                    size: Property::from_signal(visual, |v| Length::from(v.icon_size)),
                    color: icon_fg,
                };
                item = item.child(icon.render(&icon_cx, cx));
            }

            if segment.show_label {
                let mut label_el = text(segment.label).whitespace_nowrap().bind_base_style(
                    visual,
                    true,
                    |v, s| {
                        s.text_color(v.fg)
                            .text_size(v.font_size)
                            .font_weight(v.font_weight)
                    },
                );
                if !has_lens_initial {
                    label_el = label_el.transition([TransitionProperty::TextColor], timing);
                }
                item = item.child(label_el);
            }

            container = container.child(item);
        }

        let paint_above_lens = move |droplet_pass: bool| {
            div()
                .absolute()
                .inset(px(0.0))
                .pointer_events(PointerEvents::None)
                .paint(move |paint_cx| {
                    if count == 0 {
                        return Ok(());
                    }
                    let rv = paint_cx.read(root_visual)?;
                    let Some(lens) = &rv.indicator_lens_backdrop else {
                        return Ok(());
                    };
                    if lens.droplet_overlay.is_some() != droplet_pass {
                        return Ok(());
                    }
                    let anim_on = *paint_cx.read(animations_enabled)?;
                    if !anim_on {
                        return Ok(());
                    }
                    let travel = *paint_cx.read(travel_val)?;
                    let (_, lens_fade) = pill_lens_crossfade(travel);
                    if lens_fade <= 0.005 {
                        return Ok(());
                    }
                    if paint_cx.read(selected_index)?.is_none() {
                        return Ok(());
                    }
                    let pos = *paint_cx.read(anim_index)?;
                    let pad_x = rv.padding_x.get().max(0.0);
                    let pad_y = rv.padding_y.get().max(0.0);
                    let outer_w = paint_cx.size.width.get();
                    let outer_h = paint_cx.size.height.get();
                    let inner_w = (outer_w - 2.0 * pad_x).max(0.0);
                    let inner_h = (outer_h - 2.0 * pad_y).max(0.0);
                    if inner_w <= 0.0 || inner_h <= 0.0 {
                        return Ok(());
                    }
                    let slot_w = inner_w / (count as f32);
                    let deform = *paint_cx.read(deform_val)?;
                    let glow = *paint_cx.read(settle_glow)?;
                    let (sx, sy) = pill_thumb_lens_deformed_scale(
                        outer_h, inner_h, slot_w, pad_x, travel, deform,
                    );
                    let cap_stretch =
                        (1.0 + 0.16 * travel.clamp(0.0, 1.0) + deform.clamp(0.0, 0.38) * 0.55)
                            .clamp(1.0, 1.85);
                    lens.paint_in_deformed(
                        paint_cx,
                        Origin {
                            x: px(pad_x + slot_w * pos),
                            y: px(pad_y),
                        },
                        Size {
                            width: px(slot_w),
                            height: px(inner_h),
                        },
                        sx,
                        sy,
                        cap_stretch,
                        (glow > 0.005).then_some((0.5, 0.5, glow)),
                        lens_fade,
                    )
                })
        };

        container = container.child_when(has_lens_sig, move || paint_above_lens(true));

        container = container.child_when(lens_clip_active, {
            let highlight_entries = Rc::clone(&highlight_entries);
            let variant = variant.clone();
            let item_override = item_override.clone();
            let item_cx_override = item_cx_override.clone();
            move || {
                let highlight_entries = Rc::clone(&highlight_entries);
                let variant = variant.clone();
                let item_override = item_override.clone();
                let item_cx_override = item_cx_override.clone();
                component(move |cx| {
                    let droplet_overlay = cx.read(root_visual).ok().and_then(|rv| {
                        rv.indicator_lens_backdrop
                            .as_ref()
                            .and_then(|b| b.droplet_overlay.clone())
                    });

                    let build_row = |cx: &mut Context<'_>, selected_mode: bool| -> Div {
                        let mut row = div()
                            .absolute()
                            .pointer_events(PointerEvents::None)
                            .flex()
                            .flex_row()
                            .items_stretch();

                        for (index, entry) in highlight_entries.iter().enumerate() {
                            let entry_disabled = entry.disabled;
                            let is_first = index == 0;
                            let is_last = index + 1 == count;
                            let hl_visual = cx
                                .derived({
                                    let variant = variant.clone();
                                    let item_override = item_override.clone();
                                    let item_cx_override = item_cx_override.clone();
                                    move |r| {
                                        let disabled =
                                            entry_disabled || *r.read(group_disabled_sig)?;
                                        let st = SegmentState {
                                            selected: selected_mode && !disabled,
                                            hovered: false,
                                            pressed: false,
                                            focused: false,
                                            disabled,
                                            is_first,
                                            is_last,
                                        };
                                        let spec = SegmentedSpec {
                                            variant: variant.as_deref(),
                                            size,
                                            full_width,
                                        };
                                        let mut resolved = match theme_runtime {
                                            Some(rt) => r
                                                .read(rt.state_signal())?
                                                .theme
                                                .segment_item_style(spec, st),
                                            None => SegmentItemStyle::unstyled(spec, st),
                                        };
                                        if let Some(f) = &item_override {
                                            f(&mut resolved, st);
                                        }
                                        if let Some(f) = &item_cx_override {
                                            f(&mut resolved, st, r)?;
                                        }
                                        Ok(resolved)
                                    }
                                })
                                .expect("segmented highlight item visual");

                            let mut hl_item = div()
                                .pointer_events(PointerEvents::None)
                                .flex()
                                .flex_row()
                                .flex_1()
                                .min_w(px(0.0))
                                .items_center()
                                .justify_center()
                                .bind_base_style(hl_visual, true, |v, s| {
                                    s.px(v.padding_x).gap(v.gap)
                                });

                            if let Some(icon) = entry.icon.clone() {
                                let icon_fg = cx
                                    .derived(move |r| Ok(r.read(hl_visual)?.icon_color))
                                    .expect("segmented hl icon_fg");
                                let icon_cx = IconContext {
                                    size: Property::from_signal(hl_visual, |v| {
                                        Length::from(v.icon_size)
                                    }),
                                    color: icon_fg,
                                };
                                hl_item = hl_item.child(icon.render_non_interactive(&icon_cx, cx));
                            }

                            if entry.show_label {
                                hl_item = hl_item.child(
                                    text(entry.label.clone())
                                        .pointer_events(PointerEvents::None)
                                        .whitespace_nowrap()
                                        .bind_base_style(hl_visual, true, |v, s| {
                                            s.text_color(v.fg)
                                                .text_size(v.font_size)
                                                .font_weight(v.font_weight)
                                        }),
                                );
                            }

                            row = row.child(hl_item);
                        }
                        row
                    };

                    if let Some(overlay) = droplet_overlay {
                        let cutout_params = cx
                            .derived(move |r| {
                                let (lx, ly, lw, lh, cap_stretch, _, _, _, _) =
                                    *r.read(lens_geom)?;
                                Ok(crate::appearance::DropletOverlay::pack_cutout_params(
                                    lx + lw * 0.5,
                                    ly + lh * 0.5,
                                    lw * 0.5,
                                    lh * 0.5,
                                    cap_stretch,
                                ))
                            })
                            .expect("segmented droplet cutout params");
                        let exterior_row = build_row(cx, false).bind_base_style(
                            lens_geom,
                            true,
                            |&(_, _, _, _, _, px_pad, py_pad, iw, ih), s| {
                                s.left(px(px_pad)).top(px(py_pad)).w(px(iw)).h(px(ih))
                            },
                        );
                        let exterior_layer = div()
                            .absolute()
                            .pointer_events(PointerEvents::None)
                            .bind_base_style(
                                lens_geom,
                                true,
                                |&(_, _, _, _, _, px_pad, py_pad, iw, ih), s| {
                                    s.left(px(0.0))
                                        .top(px(0.0))
                                        .w(px(iw + 2.0 * px_pad))
                                        .h(px(ih + 2.0 * py_pad))
                                },
                            )
                            .child(solor::subtree_filter_with_params(
                                exterior_row,
                                overlay.exterior_cutout_shader,
                                Property::from_signal(cutout_params, |&p| p),
                                overlay.exterior_cutout_cpu,
                            ));

                        let c_bevel = overlay.content_bevel;
                        let c_refract = overlay.content_refraction;
                        let c_disp = overlay.content_dispersion;
                        let content_params = cx
                            .derived(move |r| {
                                let (_, _, _, _, cap_stretch, _, _, _, _) = *r.read(lens_geom)?;
                                let (_, lens_fade) = pill_lens_crossfade(*r.read(travel_val)?);
                                Ok([
                                    cap_stretch,
                                    c_bevel,
                                    c_refract * lens_fade,
                                    c_disp * lens_fade,
                                ])
                            })
                            .expect("segmented droplet content lens params");
                        let mirror_row = build_row(cx, false).bind_base_style(
                            lens_geom,
                            true,
                            |&(lx, ly, _, _, _, px_pad, py_pad, iw, ih), s| {
                                s.left(px(px_pad - lx))
                                    .top(px(py_pad - ly))
                                    .w(px(iw))
                                    .h(px(ih))
                            },
                        );
                        let mirror_interior = div()
                            .absolute()
                            .pointer_events(PointerEvents::None)
                            .bind_base_style(
                                lens_geom,
                                true,
                                |&(lx, ly, lw, lh, _, _, _, _, _), s| {
                                    s.left(px(lx))
                                        .top(px(ly))
                                        .w(px(lw.max(0.0)))
                                        .h(px(lh.max(0.0)))
                                },
                            )
                            .child(solor::subtree_filter_with_params(
                                mirror_row,
                                overlay.interior_lens_shader,
                                Property::from_signal(content_params, |&p| p),
                                overlay.interior_lens_cpu,
                            ));

                        div()
                            .absolute()
                            .inset(px(0.0))
                            .pointer_events(PointerEvents::None)
                            .overflow_visible()
                            .child(exterior_layer)
                            .child(mirror_interior)
                    } else {
                        let mirror_row = build_row(cx, true).bind_base_style(
                            lens_geom,
                            true,
                            |&(lx, ly, _, _, _, px_pad, py_pad, iw, ih), s| {
                                s.left(px(px_pad - lx))
                                    .top(px(py_pad - ly))
                                    .w(px(iw))
                                    .h(px(ih))
                            },
                        );
                        div()
                            .absolute()
                            .pointer_events(PointerEvents::None)
                            .overflow_hidden()
                            .rounded(px(999.0))
                            .bind_base_style(
                                lens_geom,
                                true,
                                |&(lx, ly, lw, lh, _, _, _, _, _), s| {
                                    s.left(px(lx)).top(px(ly)).w(px(lw)).h(px(lh))
                                },
                            )
                            .child(mirror_row)
                    }
                })
            }
        });

        container = container.child_when(has_lens_sig, move || paint_above_lens(false));

        if let Some(decorator) = self.decorator {
            container = decorator(container, cx);
        }
        container.style().refine(&self.user_style);
        container
    }
}
