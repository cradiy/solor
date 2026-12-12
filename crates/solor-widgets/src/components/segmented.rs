//! Equal-width, sliding-indicator [`Segmented`] selection widget.
use std::{cell::RefCell, rc::Rc, time::Duration};

use crate::{Interactive, Pressable, RovingFocus, RovingItem, RovingOrientation};
use anyhow::Result;
use solor::{
    Context, Div, Fill, FocusHandle, IntoElement, Length, ReadContext, Render, SharedString,
    Styled, Transition, TransitionProperty, div,
    layout::{Origin, Size},
    px,
    semantics::{Checked, Orientation, Role},
    style::{Background, BorderStyle, Corners, Property, StyleRefinement},
    text,
};

use super::{
    interaction::LazyFeedback,
    shared::{IntoSelectionValue, SelectionValue, ValueTransition},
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

/// Choice entry inside a [`Segmented`] control.
#[derive(Clone, Debug)]
pub struct Segment {
    /// Unique value emitted when this segment becomes active.
    pub value: SharedString,
    /// Display and accessible label for this segment.
    pub label: SharedString,
    /// Optional icon rendered before (or instead of) the text label.
    pub icon: Option<IconSource>,
    /// Whether the visible text label is rendered (`false` keeps `label` for accessibility).
    pub show_label: bool,
    /// Disables interaction and navigation for this individual segment.
    pub disabled: bool,
}

impl Segment {
    /// Creates an enabled segment with `value` and display `label`.
    pub fn new(value: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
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
        let anim_needs_tick = cx
            .derived(move |r| {
                if !r.read(root_visual)?.sliding_indicator {
                    return Ok(false);
                }
                let Some(target) = *r.read(selected_index)? else {
                    return Ok(false);
                };
                Ok(*r.read(animations_enabled)?
                    && (*r.read(anim_index)? - target as f32).abs() > 1e-3)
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
        let count = self.segments.len();

        let mut container = div()
            .overflow_hidden()
            .flex()
            .flex_row()
            .flex_shrink(0.0)
            .items_stretch()
            .bind_base_style(root_visual, true, |v, s| {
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
            .on_frame_when(anim_needs_tick, move |now, cx| {
                let Some(target_idx) = *cx.read(selected_index)? else {
                    return Ok(());
                };
                let target = target_idx as f32;
                let current = *cx.read(anim_index)?;
                let next = slide_state
                    .borrow_mut()
                    .step(now, current, target, timing_duration);
                cx.set(anim_index, next)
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
                    for shadow in rv.indicator_shadows.iter().filter(|s| !s.inset) {
                        paint_cx.paint_shadow(ind_origin, ind_size, ind_radii, *shadow)?;
                    }
                    paint_cx.fill_rounded_rect(ind_origin, ind_size, ind_radii, rv.indicator_bg)?;
                    for shadow in rv.indicator_shadows.iter().filter(|s| s.inset) {
                        paint_cx.paint_shadow(ind_origin, ind_size, ind_radii, *shadow)?;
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
                        let st = SegmentState {
                            selected: *r.read(is_selected)?,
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
                        Ok(resolved)
                    }
                })
                .expect("segmented item visual signal");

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
            .pressed_signal(pressed);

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
                .on_pointer_down(move |event, cx| {
                    if event.is_primary_action() {
                        let spec = cx.read(visual)?.feedback;
                        feedback_down.begin(spec, Some(event.local_position()), cx)?;
                    }
                    Ok(())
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
                item = item.child(
                    text(segment.label)
                        .whitespace_nowrap()
                        .bind_base_style(visual, true, |v, s| {
                            s.text_color(v.fg)
                                .text_size(v.font_size)
                                .font_weight(v.font_weight)
                        })
                        .transition([TransitionProperty::TextColor], timing),
                );
            }

            container = container.child(item);
        }

        if let Some(decorator) = self.decorator {
            container = decorator(container, cx);
        }
        container.style().refine(&self.user_style);
        container
    }
}
