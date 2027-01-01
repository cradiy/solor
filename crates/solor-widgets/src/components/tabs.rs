//! Accessible horizontal [`Tabs`] and [`Tab`] navigation widget with roving focus,
//! automatic or manual activation, and retained panels.
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

use crate::{Interactive, Pressable, RovingFocus, RovingItem, RovingOrientation};
use anyhow::Result;
use solor::{
    AnyElement, Context, Div, Fill, FocusHandle, IntoElement, Length, ReadContext, Render, Rgba,
    SemanticHandle, SharedString, Signal, Styled, Transition, TransitionProperty, component, div,
    layout::{Origin, Size},
    pointer::PointerId,
    px,
    semantics::{Orientation, Role},
    style::{Background, BorderStyle, Corners, Display, PointerEvents, Property, StyleRefinement},
    text,
};

use super::{
    interaction::LazyFeedback,
    shared::{
        ActiveIndicatorMotion, IntoSelectionValue, PillLensSpring, SelectionValue, key_context,
        pill_lens_crossfade, pill_thumb_lens_deformed_scale, scale_fill_alpha,
    },
};
use crate::{
    appearance::{
        TabItemState, TabItemStyle, TabsSpec, TabsStyle, WidgetThemeRuntime, resolve_widget_theme,
    },
    icon::{IconContext, IconSource},
    style::ControlSize,
};

type ChangeCallback = Rc<dyn Fn(SharedString, &mut Context<'_>) -> Result<()>>;
type TabsStyleFn = Rc<dyn Fn(&mut TabsStyle)>;
type TabItemStyleFn = Rc<dyn Fn(&mut TabItemStyle, TabItemState)>;
type TabItemStyleCxFn = Rc<dyn Fn(&mut TabItemStyle, TabItemState, &ReadContext<'_>) -> Result<()>>;
type TabsDecoratorFn = Box<dyn FnOnce(Div, &mut Context<'_>) -> Div>;

struct TabHighlightEntry {
    label: Property<SharedString>,
    icon: Option<IconSource>,
    disabled: bool,
}

#[derive(Clone, Copy, Debug)]
struct TabDrag {
    pointer_id: PointerId,
    start_x: f32,
    content_origin_x: f32,
    dragging: bool,
}

fn interpolate_tab_rect(rects: &[(f32, f32)], pos: f32) -> (f32, f32) {
    if rects.is_empty() {
        return (0.0, 0.0);
    }
    let max_idx = rects.len() - 1;
    let clamped = pos.clamp(0.0, max_idx as f32);
    let lo = (clamped.floor() as usize).min(max_idx);
    let hi = (lo + 1).min(max_idx);
    let t = clamped - (lo as f32);
    let (x0, w0) = rects[lo];
    let (x1, w1) = rects[hi];
    (x0 + (x1 - x0) * t, w0 + (w1 - w0) * t)
}

fn tab_pos_from_x(rects: &[(f32, f32)], rel_x: f32) -> f32 {
    if rects.len() <= 1 {
        return 0.0;
    }
    let centers: Vec<f32> = rects.iter().map(|&(x, w)| x + w * 0.5).collect();
    if rel_x <= centers[0] {
        return 0.0;
    }
    let last = centers.len() - 1;
    if rel_x >= centers[last] {
        return last as f32;
    }
    for i in 0..last {
        let c0 = centers[i];
        let c1 = centers[i + 1];
        if rel_x <= c1 {
            let span = (c1 - c0).max(1.0);
            return (i as f32) + ((rel_x - c0) / span).clamp(0.0, 1.0);
        }
    }
    last as f32
}

/// Single tab entry with an optional retained panel element.
pub struct Tab {
    /// Unique identifier emitted when this tab is selected.
    pub value: SharedString,
    /// Visible and accessible label for the tab trigger.
    pub label: Property<SharedString>,
    /// Optional leading icon displayed before the tab label.
    pub icon: Option<IconSource>,
    /// Disables interaction and navigation for this tab.
    pub disabled: bool,
    panel: Option<AnyElement>,
}

impl Tab {
    /// Creates an enabled tab entry with `value` and display `label`.
    pub fn new(value: impl Into<SharedString>, label: impl Into<Property<SharedString>>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            icon: None,
            disabled: false,
            panel: None,
        }
    }

    /// Places a leading icon before [`Self::label`].
    pub fn icon(mut self, icon: impl Into<IconSource>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Marks this individual tab as disabled.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Attaches a retained panel element shown when this tab is active.
    ///
    /// Inactive panels are hidden with `Display::None`, preserving their mounted state
    /// without layout or paint work.
    pub fn panel(mut self, panel: impl IntoElement) -> Self {
        self.panel = Some(panel.into_element());
        self
    }
}

/// Accessible horizontal tab strip and retained content panel container.
pub struct Tabs {
    tabs: Vec<Tab>,
    selected: SelectionValue,
    manual_activation: bool,
    accessible_label: Option<Property<SharedString>>,
    on_change: Option<ChangeCallback>,
    variant: Option<String>,
    size: ControlSize,
    focus_handles: Vec<Option<FocusHandle>>,
    transition_duration: Duration,
    theme: Option<WidgetThemeRuntime>,
    user_style: StyleRefinement,
    chrome_override: Option<TabsStyleFn>,
    item_override: Option<TabItemStyleFn>,
    item_cx_override: Option<TabItemStyleCxFn>,
    decorator: Option<TabsDecoratorFn>,
}

impl Tabs {
    /// Creates a tab navigation container displaying `tabs` bound to `selected`.
    pub fn new(tabs: impl IntoIterator<Item = Tab>, selected: impl IntoSelectionValue) -> Self {
        let tabs: Vec<Tab> = tabs.into_iter().collect();
        let focus_handles = vec![None; tabs.len()];
        Self {
            tabs,
            selected: selected.into_selection_value(),
            manual_activation: false,
            accessible_label: None,
            on_change: None,
            variant: None,
            size: ControlSize::Md,
            focus_handles,
            transition_duration: Duration::from_millis(140),
            theme: None,
            user_style: StyleRefinement::default(),
            chrome_override: None,
            item_override: None,
            item_cx_override: None,
            decorator: None,
        }
    }

    /// Sets the callback invoked when a tab is activated.
    pub fn on_change(
        mut self,
        callback: impl Fn(SharedString, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_change = Some(Rc::new(callback));
        self
    }

    /// Controls whether arrow keys only move focus (`true`) or immediately select (`false`, default).
    ///
    /// When `true`, `Space`, `Enter`, pointer click, or semantic `Click` activates the focused tab.
    pub fn manual_activation(mut self, manual: bool) -> Self {
        self.manual_activation = manual;
        self
    }

    /// Sets the accessible label on the [`Role::TabList`] bar.
    pub fn accessible_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }

    /// Selects a named variant (`"underline"`, `"pill"`, or custom).
    pub fn variant(mut self, variant: impl Into<String>) -> Self {
        self.variant = Some(variant.into());
        self
    }

    /// Selects a preset control size (`Sm`, `Md`, or `Lg`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    /// Attaches an explicit [`FocusHandle`] for a specific tab index.
    pub fn option_focus_handle(mut self, index: usize, handle: FocusHandle) -> Self {
        if let Some(slot) = self.focus_handles.get_mut(index) {
            *slot = Some(handle);
        }
        self
    }

    /// Sets the transition duration (`Duration::ZERO` disables transitions).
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

    /// Customizes the container and panel [`TabsStyle`] in pure Rust.
    pub fn style_with(mut self, f: impl Fn(&mut TabsStyle) + 'static) -> Self {
        self.chrome_override = Some(Rc::new(f));
        self
    }

    /// Customizes each tab trigger's [`TabItemStyle`] based on its live [`TabItemState`].
    pub fn item_style_with(
        mut self,
        f: impl Fn(&mut TabItemStyle, TabItemState) + 'static,
    ) -> Self {
        self.item_override = Some(Rc::new(f));
        self
    }

    /// Customizes each tab trigger's [`TabItemStyle`] with reactive [`ReadContext`] access.
    pub fn item_style_with_cx(
        mut self,
        f: impl Fn(&mut TabItemStyle, TabItemState, &ReadContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.item_cx_override = Some(Rc::new(f));
        self
    }

    /// Applies a structural or custom-paint decorator to the tabs root [`Div`].
    pub fn decorate(mut self, f: impl FnOnce(Div, &mut Context<'_>) -> Div + 'static) -> Self {
        self.decorator = Some(Box::new(f));
        self
    }
}

impl Styled for Tabs {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.user_style
    }
}

impl Render for Tabs {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let theme_runtime = resolve_widget_theme(cx, self.theme);
        let variant: Option<Rc<str>> = self.variant.map(Rc::from);
        let size = self.size;
        let chrome_override = self.chrome_override;
        let item_override = self.item_override;
        let item_cx_override = self.item_cx_override;

        let selected_prop = self.selected;
        let selected_writer = selected_prop.clone();
        let selected_sig = cx
            .derived(move |r| selected_prop.read(r))
            .expect("tabs selected signal");

        let chrome = cx
            .derived({
                let variant = variant.clone();
                move |r| {
                    let spec = TabsSpec {
                        variant: variant.as_deref(),
                        size,
                    };
                    let mut resolved = match theme_runtime {
                        Some(rt) => r.read(rt.state_signal())?.theme.tabs_style(spec),
                        None => TabsStyle::unstyled(spec),
                    };
                    if let Some(f) = &chrome_override {
                        f(&mut resolved);
                    }
                    Ok(resolved)
                }
            })
            .expect("tabs chrome visual signal");

        let tab_meta: Rc<[(SharedString, bool)]> = self
            .tabs
            .iter()
            .map(|tab| (tab.value.clone(), tab.disabled))
            .collect();

        let first_enabled = self.tabs.iter().position(|tab| !tab.disabled).unwrap_or(0);
        let initial_focused = cx
            .read(selected_sig)
            .ok()
            .and_then(|sel| {
                sel.as_ref()
                    .and_then(|val| tab_meta.iter().position(|(v, dis)| !*dis && v == val))
            })
            .unwrap_or(first_enabled);
        let focused_index = cx.signal(initial_focused);

        let manual = self.manual_activation;
        let effective_active = cx
            .derived({
                let tab_meta = Rc::clone(&tab_meta);
                move |r| {
                    if !manual {
                        let current = r.read(selected_sig)?;
                        if let Some(val) = current.as_ref()
                            && let Some(idx) =
                                tab_meta.iter().position(|(v, dis)| !*dis && v == val)
                        {
                            return Ok(idx);
                        }
                    }
                    let fb = *r.read(focused_index)?;
                    if tab_meta.get(fb).is_some_and(|(_, dis)| !*dis) {
                        return Ok(fb);
                    }
                    Ok(tab_meta.iter().position(|(_, dis)| !*dis).unwrap_or(0))
                }
            })
            .expect("tabs effective active index signal");

        let on_change = self.on_change;
        let roving = RovingFocus::new(effective_active, {
            let tab_meta = Rc::clone(&tab_meta);
            let on_change = on_change.clone();
            let selected_writer = selected_writer.clone();
            move |target_index, cx| {
                cx.set(focused_index, target_index)?;
                if manual {
                    return Ok(());
                }
                let Some((val, tab_disabled)) = tab_meta.get(target_index) else {
                    return Ok(());
                };
                if *tab_disabled {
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
            self.transition_duration
        };
        let timing = Transition::new(timing_duration).ease_out();
        let transition_duration = self.transition_duration;
        let animate_sig = cx
            .derived(move |r| {
                if transition_duration.is_zero() {
                    return Ok(false);
                }
                match theme_runtime {
                    Some(rt) => Ok(!r.read(rt.state_signal())?.reduced_motion),
                    None => Ok(true),
                }
            })
            .expect("tabs animate signal");

        let initial_chrome = cx.read(chrome).expect("tabs chrome visual").clone();
        let use_glass_capsule = initial_chrome.sliding_indicator;
        let count = self.tabs.len();
        let selected_tab_index = cx
            .derived({
                let tab_meta = Rc::clone(&tab_meta);
                move |r| {
                    let current = r.read(selected_sig)?;
                    Ok(current
                        .as_ref()
                        .and_then(|val| tab_meta.iter().position(|(v, _)| v == val)))
                }
            })
            .expect("tabs selected index signal");
        let initial_tab_index = cx
            .read(selected_tab_index)
            .ok()
            .and_then(|v| *v)
            .unwrap_or(initial_focused) as f32;
        let anim_index = cx.signal(initial_tab_index);
        let drag_index: Signal<Option<f32>> = cx.signal(None);
        let travel_val = cx.signal(0.0_f32);
        let deform_val = cx.signal(0.0_f32);
        let settle_glow = cx.signal(0.0_f32);
        let hold_pending = cx.signal(false);
        let spring_active = cx.signal(false);
        let pressed_count = cx.signal(0_usize);
        let measure_ready = cx.signal(!use_glass_capsule || count == 0);
        type MeasuredTabs = (Vec<(f32, f32)>, f32, f32);
        type TabRectsCell = Rc<RefCell<Vec<Option<(f32, f32, f32)>>>>;
        let measured_tabs: Signal<Option<MeasuredTabs>> = cx.signal(None);
        let list_origin: Rc<Cell<(f32, f32)>> = Rc::new(Cell::new((0.0, 0.0)));
        let list_size: Rc<Cell<(f32, f32)>> = Rc::new(Cell::new((0.0, 0.0)));
        let tab_rects_cell: TabRectsCell = Rc::new(RefCell::new(vec![None; count]));
        let spring_state = Rc::new(RefCell::new(PillLensSpring::new(initial_tab_index)));
        let drag_state: Rc<RefCell<Option<TabDrag>>> = Rc::new(RefCell::new(None));
        let highlight_entries: Rc<[TabHighlightEntry]> = self
            .tabs
            .iter()
            .map(|tab| TabHighlightEntry {
                label: tab.label.clone(),
                icon: tab.icon.clone(),
                disabled: tab.disabled,
            })
            .collect();

        let has_lens_sig = cx
            .derived(move |r| {
                let c = r.read(chrome)?;
                Ok(c.sliding_indicator && c.indicator_lens_backdrop.is_some())
            })
            .expect("tabs lens visibility");
        let lens_clip_active = cx
            .derived(move |r| {
                let anim_pos = *r.read(anim_index)?;
                let pos_diff = r
                    .read(selected_tab_index)?
                    .map_or(0.0_f32, |idx| (idx as f32 - anim_pos).abs());
                Ok(use_glass_capsule
                    && *r.read(has_lens_sig)?
                    && *r.read(animate_sig)?
                    && (*r.read(travel_val)? > 0.005 || pos_diff > 0.02)
                    && r.read(measured_tabs)?.is_some()
                    && count > 0)
            })
            .expect("tabs lens clip active");
        let lens_geom = cx
            .derived(move |r| {
                let c = r.read(chrome)?;
                let pad_x = c.list_padding_x.get().max(0.0);
                let pad_y = c.list_padding_y.get().max(0.0);
                let Some((rects, outer_w, inner_h)) = r.read(measured_tabs)?.as_ref() else {
                    return Ok((
                        0.0_f32, 0.0_f32, 0.0_f32, 0.0_f32, pad_x, pad_y, 0.0_f32, 0.0_f32,
                    ));
                };
                if rects.is_empty() || *outer_w <= 0.0 || *inner_h <= 0.0 {
                    return Ok((0.0, 0.0, 0.0, 0.0, pad_x, pad_y, *outer_w, *inner_h));
                }
                let inner_w = (*outer_w - 2.0 * pad_x).max(0.0);
                let outer_h = *inner_h + 2.0 * pad_y;
                let pos = *r.read(anim_index)?;
                let (ind_x, ind_w) = interpolate_tab_rect(rects, pos);
                let (sx, sy) = pill_thumb_lens_deformed_scale(
                    outer_h,
                    *inner_h,
                    ind_w,
                    pad_x,
                    *r.read(travel_val)?,
                    *r.read(deform_val)?,
                );
                let clip_w = ind_w * sx;
                let clip_h = *inner_h * sy;
                let clip_left = pad_x + ind_x - (clip_w - ind_w) * 0.5;
                let clip_top = pad_y - (clip_h - *inner_h) * 0.5;
                Ok((
                    clip_left, clip_top, clip_w, clip_h, pad_x, pad_y, inner_w, *inner_h,
                ))
            })
            .expect("tabs lens geometry");
        let anim_needs_tick = cx
            .derived(move |r| {
                if !use_glass_capsule {
                    return Ok(false);
                }
                if !*r.read(measure_ready)? {
                    return Ok(true);
                }
                if !*r.read(animate_sig)? {
                    return Ok(false);
                }
                let drag = *r.read(drag_index)?;
                let pressed_any = *r.read(pressed_count)? > 0;
                let target_idx = match *r.read(selected_tab_index)? {
                    Some(idx) => idx,
                    None => {
                        return Ok(*r.read(spring_active)?
                            || *r.read(hold_pending)?
                            || drag.is_some()
                            || pressed_any);
                    }
                };
                let cur_pos = *r.read(anim_index)?;
                let target_pos = drag.unwrap_or(target_idx as f32);
                let travelling =
                    drag.is_some() || (cur_pos - target_pos).abs() > 0.05 || pressed_any;
                let travel_target = if travelling { 1.0_f32 } else { 0.0_f32 };
                Ok(*r.read(spring_active)?
                    || *r.read(hold_pending)?
                    || *r.read(settle_glow)? > 0.005
                    || r.read(deform_val)?.abs() > 0.002
                    || (cur_pos - target_pos).abs() > 1e-3
                    || (*r.read(travel_val)? - travel_target).abs() > 1e-3)
            })
            .expect("tabs capsule anim tick signal");

        let mut list = if use_glass_capsule {
            div()
                .self_start()
                .relative()
                .flex()
                .flex_row()
                .items_center()
                .bind_base_style(chrome, true, |c, s| {
                    let s = if c.indicator_lens_backdrop.is_some() {
                        s.overflow_visible()
                    } else {
                        s
                    };
                    s.px(c.list_padding_x)
                        .py(c.list_padding_y)
                        .gap(c.list_gap)
                        .rounded(c.list_radius)
                        .bg(Background::Fixed(c.list_bg.clone()))
                })
                .on_frame_when(anim_needs_tick, {
                    let spring_state = Rc::clone(&spring_state);
                    let list_origin = Rc::clone(&list_origin);
                    let list_size = Rc::clone(&list_size);
                    let tab_rects_cell = Rc::clone(&tab_rects_cell);
                    move |now, cx| {
                        let c = cx.read(chrome)?.clone();
                        let pad_x = c.list_padding_x.get().max(0.0);
                        let raw_rects = tab_rects_cell.borrow();
                        if count > 0 && raw_rects.iter().all(Option::is_some) {
                            let (ox, _) = list_origin.get();
                            let (ow, _) = list_size.get();
                            let rects: Vec<(f32, f32)> = raw_rects
                                .iter()
                                .filter_map(|item| *item)
                                .map(|(ax, w, _)| (ax - ox - pad_x, w))
                                .collect();
                            let inner_h = raw_rects
                                .iter()
                                .filter_map(|item| *item)
                                .map(|(_, _, h)| h)
                                .fold(0.0_f32, f32::max);
                            if ow > 0.0 && inner_h > 0.0 {
                                let should_update = match cx.read(measured_tabs)? {
                                    None => true,
                                    Some((prev_rects, prev_ow, prev_ih)) => {
                                        (prev_ow - ow).abs() > 0.5
                                            || (prev_ih - inner_h).abs() > 0.5
                                            || prev_rects.len() != rects.len()
                                            || prev_rects.iter().zip(rects.iter()).any(
                                                |(&(ax, aw), &(bx, bw))| {
                                                    (ax - bx).abs() > 0.5 || (aw - bw).abs() > 0.5
                                                },
                                            )
                                    }
                                };
                                if should_update {
                                    cx.set(measured_tabs, Some((rects, ow, inner_h)))?;
                                }
                                if !*cx.read(measure_ready)? {
                                    cx.set(measure_ready, true)?;
                                }
                            }
                        }
                        drop(raw_rects);

                        if let Some(target_idx) = *cx.read(selected_tab_index)?
                            && *cx.read(animate_sig)?
                        {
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
                            cx.set(spring_active, moving)?;
                        }
                        Ok(())
                    }
                })
                .paint({
                    let list_origin = Rc::clone(&list_origin);
                    let list_size = Rc::clone(&list_size);
                    let tab_rects_cell = Rc::clone(&tab_rects_cell);
                    move |paint_cx| {
                        let vb = paint_cx.view_bounds();
                        let outer_w = paint_cx.size.width.get();
                        let outer_h = paint_cx.size.height.get();
                        if outer_w <= 0.0 || outer_h <= 0.0 {
                            return Ok(());
                        }
                        let c = paint_cx.read(chrome)?.clone();
                        let pad_x = c.list_padding_x.get().max(0.0);
                        let pad_y = c.list_padding_y.get().max(0.0);
                        let track_w = outer_w + 2.0 * pad_x;
                        let track_h = outer_h + 2.0 * pad_y;
                        list_origin.set((vb.origin.x.get() - pad_x, vb.origin.y.get() - pad_y));
                        list_size.set((track_w, track_h));
                        let anim_on = *paint_cx.read(animate_sig)?;
                        let has_above_lens = c.indicator_lens_backdrop.is_some();
                        let travel = if has_above_lens && anim_on {
                            paint_cx.read(travel_val)?.clamp(0.0, 1.25)
                        } else {
                            0.0
                        };
                        let track_radii = Corners::all(c.list_radius);
                        let track_origin = Origin {
                            x: px(-pad_x),
                            y: px(-pad_y),
                        };
                        let track_size = Size {
                            width: px(track_w),
                            height: px(track_h),
                        };
                        for shadow in c.list_shadows.iter().filter(|s| !s.inset) {
                            paint_cx.paint_shadow(
                                track_origin,
                                track_size,
                                track_radii,
                                *shadow,
                            )?;
                        }
                        if let Some(backdrop) = &c.list_backdrop {
                            backdrop.paint_in(paint_cx, track_origin, track_size)?;
                        }

                        if count > 0
                            && let Some(target_idx) = *paint_cx.read(selected_tab_index)?
                        {
                            let rects_opt: Option<(Vec<(f32, f32)>, f32)> =
                                if let Some((rects, _, inner_h)) = paint_cx.read(measured_tabs)? {
                                    Some((rects.clone(), *inner_h))
                                } else {
                                    let raw = tab_rects_cell.borrow();
                                    if raw.iter().all(Option::is_some) {
                                        let rects = raw
                                            .iter()
                                            .filter_map(|r| *r)
                                            .map(|(ax, w, _)| (ax - vb.origin.x.get(), w))
                                            .collect();
                                        let ih = raw
                                            .iter()
                                            .filter_map(|r| *r)
                                            .map(|(_, _, h)| h)
                                            .fold(0.0_f32, f32::max);
                                        Some((rects, ih))
                                    } else {
                                        None
                                    }
                                };
                            if let Some((rects, inner_h)) = rects_opt
                                && !rects.is_empty()
                                && inner_h > 0.0
                            {
                                let pos = if anim_on {
                                    *paint_cx.read(anim_index)?
                                } else {
                                    target_idx as f32
                                };
                                let (ind_x, ind_w) = interpolate_tab_rect(&rects, pos);
                                let ind_origin = Origin {
                                    x: px(ind_x),
                                    y: px(0.0),
                                };
                                let ind_size = Size {
                                    width: px(ind_w),
                                    height: px(inner_h),
                                };
                                let ind_r = c.indicator_radius.get().max(0.0).min(inner_h * 0.5);
                                let ind_radii = Corners::all(px(ind_r));
                                let (rest_fade, _) = if has_above_lens {
                                    pill_lens_crossfade(travel)
                                } else {
                                    (1.0, 0.0)
                                };
                                if has_above_lens && travel > 0.005 {
                                    let deform = *paint_cx.read(deform_val)?;
                                    let (lsx, lsy) = pill_thumb_lens_deformed_scale(
                                        track_h, inner_h, ind_w, pad_x, travel, deform,
                                    );
                                    let sw = ind_w * lsx;
                                    let sh = inner_h * lsy;
                                    let shadow_origin = Origin {
                                        x: px(ind_x - (sw - ind_w) * 0.5),
                                        y: px(-(sh - inner_h) * 0.5),
                                    };
                                    let shadow_size = Size {
                                        width: px(sw),
                                        height: px(sh),
                                    };
                                    let shadow_radii = Corners::all(px(c
                                        .indicator_radius
                                        .get()
                                        .max(0.0)
                                        .min(sh * 0.5)));
                                    for shadow in c.indicator_shadows.iter().filter(|s| !s.inset) {
                                        if shadow.color.alpha > 0 {
                                            paint_cx.paint_shadow(
                                                shadow_origin,
                                                shadow_size,
                                                shadow_radii,
                                                *shadow,
                                            )?;
                                        }
                                    }
                                }
                                if rest_fade > 0.005 {
                                    let (rest_origin, rest_size, rest_radii) =
                                        if has_above_lens && travel > 0.005 {
                                            let deform = *paint_cx.read(deform_val)?;
                                            let (lsx, lsy) = pill_thumb_lens_deformed_scale(
                                                track_h, inner_h, ind_w, pad_x, travel, deform,
                                            );
                                            let rsx = 1.0 + (lsx - 1.0) * 0.45;
                                            let rsy = 1.0 + (lsy - 1.0) * 0.45;
                                            let rw = ind_w * rsx;
                                            let rh = inner_h * rsy;
                                            (
                                                Origin {
                                                    x: px(ind_x - (rw - ind_w) * 0.5),
                                                    y: px(-(rh - inner_h) * 0.5),
                                                },
                                                Size {
                                                    width: px(rw),
                                                    height: px(rh),
                                                },
                                                Corners::all(px(c
                                                    .indicator_radius
                                                    .get()
                                                    .max(0.0)
                                                    .min(rh * 0.5))),
                                            )
                                        } else {
                                            (ind_origin, ind_size, ind_radii)
                                        };
                                    if !(has_above_lens && travel > 0.005) {
                                        for shadow in
                                            c.indicator_shadows.iter().filter(|s| !s.inset)
                                        {
                                            let mut s = *shadow;
                                            s.color.alpha = (f32::from(s.color.alpha) * rest_fade)
                                                .round()
                                                as u8;
                                            if s.color.alpha > 0 {
                                                paint_cx.paint_shadow(
                                                    rest_origin,
                                                    rest_size,
                                                    rest_radii,
                                                    s,
                                                )?;
                                            }
                                        }
                                    }
                                    paint_cx.fill_rounded_rect(
                                        rest_origin,
                                        rest_size,
                                        rest_radii,
                                        scale_fill_alpha(c.indicator_bg.clone(), rest_fade),
                                    )?;
                                    for shadow in c.indicator_shadows.iter().filter(|s| s.inset) {
                                        let mut s = *shadow;
                                        s.color.alpha =
                                            (f32::from(s.color.alpha) * rest_fade).round() as u8;
                                        if s.color.alpha > 0 {
                                            paint_cx.paint_shadow(
                                                rest_origin,
                                                rest_size,
                                                rest_radii,
                                                s,
                                            )?;
                                        }
                                    }
                                }
                            }
                        }
                        Ok(())
                    }
                })
        } else {
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_end()
                .bind_base_style(chrome, true, |c, s| {
                    s.gap(c.list_gap)
                        .border_b(px(1.0))
                        .border_bottom_style(BorderStyle::Solid)
                        .border_bottom_color(c.list_divider)
                })
        }
        .role(Role::TabList)
        .orientation(Orientation::Horizontal);

        if let Some(a11y_label) = self.accessible_label {
            list = list.label(a11y_label);
        }

        let mut panels: Vec<Div> = Vec::new();

        for (index, tab) in self.tabs.into_iter().enumerate() {
            let hovered = cx.signal(false);
            let pressed = cx.signal(false);
            let focus_visible = cx.signal(false);

            let tab_value = tab.value;
            let tab_disabled = tab.disabled;
            let item_disabled_prop: Property<bool> = tab_disabled.into();

            let is_selected = cx
                .derived({
                    let tab_value = tab_value.clone();
                    move |r| Ok(r.read(selected_sig)?.as_ref() == Some(&tab_value))
                })
                .expect("tab selected signal");

            let visual = cx
                .derived({
                    let variant = variant.clone();
                    let item_override = item_override.clone();
                    let item_cx_override = item_cx_override.clone();
                    move |r| {
                        let lens_on = use_glass_capsule && *r.read(lens_clip_active)?;
                        let st = TabItemState {
                            selected: !lens_on && *r.read(is_selected)?,
                            hovered: !tab_disabled && *r.read(hovered)?,
                            pressed: !tab_disabled && *r.read(pressed)?,
                            focused: !tab_disabled && *r.read(focus_visible)?,
                            disabled: tab_disabled,
                        };
                        let spec = TabsSpec {
                            variant: variant.as_deref(),
                            size,
                        };
                        let (mut resolved, reduced) = match theme_runtime {
                            Some(rt) => {
                                let state = r.read(rt.state_signal())?;
                                (state.theme.tab_item_style(spec, st), state.reduced_motion)
                            }
                            None => (TabItemStyle::unstyled(spec, st), false),
                        };
                        if reduced {
                            resolved.feedback.animations_enabled = false;
                        }
                        if tab_disabled {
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
                .expect("tab trigger visual signal");

            let feedback = LazyFeedback::new(cx);

            let tab_sem = SemanticHandle::new();
            let panel_sem = tab.panel.as_ref().map(|_| SemanticHandle::new());

            let was_pressed = Cell::new(false);
            let press_behavior = Pressable::new({
                let on_change = on_change.clone();
                let tab_value = tab_value.clone();
                let selected_writer = selected_writer.clone();
                move |cx| {
                    if tab_disabled {
                        return Ok(());
                    }
                    cx.set(focused_index, index)?;
                    let already = cx.read(selected_sig)?.as_ref() == Some(&tab_value);
                    if !already {
                        selected_writer.write(Some(tab_value.clone()), cx);
                        if let Some(cb) = &on_change {
                            cb(tab_value.clone(), cx)?;
                        }
                    }
                    Ok(())
                }
            })
            .pressed_signal(pressed)
            .on_pressed_change(move |is_p, cx| {
                let prev = was_pressed.replace(is_p);
                if prev != is_p {
                    let cur = *cx.read(pressed_count)?;
                    let next = if is_p {
                        cur.saturating_add(1)
                    } else {
                        cur.saturating_sub(1)
                    };
                    cx.set(pressed_count, next)?;
                }
                Ok(())
            });

            let mut roving_item = RovingItem::new(index).disabled(item_disabled_prop);
            if let Some(Some(handle)) = self.focus_handles.get(index) {
                roving_item = roving_item.handle(*handle);
            }

            let mut row = div()
                .flex()
                .flex_row()
                .items_center()
                .justify_center()
                .bind_base_style(visual, true, |v, s| {
                    s.h(v.height)
                        .px(v.padding_x)
                        .gap(v.gap)
                        .rounded(v.radius)
                        .bg(Background::Fixed(v.bg.clone()))
                })
                .transition([TransitionProperty::BackgroundColor], timing);

            row = feedback.attach(
                row,
                visual,
                |v| v.feedback,
                move |cx| Ok(*cx.read(pressed)?),
                cx,
            );

            if let Some(icon) = tab.icon {
                let icon_fg = cx
                    .derived(move |r| Ok(r.read(visual)?.icon_color))
                    .expect("tab icon_fg");
                let icon_cx = IconContext {
                    size: Property::from_signal(visual, |v| Length::from(v.icon_size)),
                    color: icon_fg,
                };
                row = row.child(icon.render(&icon_cx, cx));
            }

            row = row.child(text(tab.label.clone()).whitespace_nowrap().bind_base_style(
                visual,
                true,
                |v, s| {
                    s.text_color(v.fg)
                        .text_size(v.font_size)
                        .font_weight(v.font_weight)
                },
            ));

            let indicator_active = cx
                .derived(move |r| {
                    let v = r.read(visual)?;
                    Ok(v.indicator_color.alpha > 0 && v.indicator_height.get() > 0.0)
                })
                .expect("tab indicator active");
            let last_ind_color = Rc::new(std::cell::Cell::new(
                cx.read(visual)
                    .map(|v| v.indicator_color)
                    .unwrap_or(solor::Rgba::new(0, 0, 0, 0)),
            ));
            let indicator_motion = ActiveIndicatorMotion::new(cx, indicator_active, animate_sig);

            let indicator_bar = div()
                .w_full()
                .overflow_hidden()
                .bind_base_style(visual, true, |v, s| s.h(v.indicator_height))
                .child(
                    div()
                        .w_full()
                        .h_full()
                        .bind_base_style(visual, true, move |v, s| {
                            let color = if v.indicator_color.alpha > 0 {
                                last_ind_color.set(v.indicator_color);
                                v.indicator_color
                            } else {
                                last_ind_color.get()
                            };
                            s.rounded(v.indicator_radius)
                                .bg(Background::Fixed(Fill::Solid(color)))
                        })
                        .opacity(indicator_motion.opacity())
                        .transform(indicator_motion.transform())
                        .on_frame_when(indicator_motion.needs_frame(), {
                            let motion = indicator_motion.clone();
                            move |now, cx| motion.step(now, cx)
                        }),
                );

            let mut trigger = div()
                .flex()
                .flex_col()
                .items_stretch()
                .flex_shrink(0.0)
                .bind_base_style(visual, false, |v, s| {
                    s.opacity(v.opacity)
                        .outline_style(v.focus_ring.style)
                        .outline_width(v.focus_ring.width)
                        .outline_offset(v.focus_ring.offset)
                        .outline_color(v.focus_ring.color)
                        .cursor(v.cursor)
                })
                .transition([TransitionProperty::Opacity], timing)
                .role(Role::Tab)
                .selected(Property::from_signal(is_selected, |s| *s))
                .label(tab.label)
                .track_semantics(tab_sem)
                .touch_min_size(Size {
                    width: initial_touch,
                    height: initial_touch,
                })
                .pressable(press_behavior)
                .on_pointer_down({
                    let drag_state = Rc::clone(&drag_state);
                    let spring_state = Rc::clone(&spring_state);
                    let list_origin = Rc::clone(&list_origin);
                    move |event, cx| {
                        if event.is_primary_action() {
                            let spec = cx.read(visual)?.feedback;
                            feedback.begin(spec, Some(event.local_position()), cx)?;
                            if use_glass_capsule && count > 1 {
                                let has_lens = *cx.read(has_lens_sig)?;
                                if has_lens {
                                    if !*cx.read(is_selected)? {
                                        spring_state
                                            .borrow_mut()
                                            .start_hold(index, event.pointer_id());
                                        cx.set(hold_pending, true)?;
                                    }
                                    let pad_x = cx.read(chrome)?.list_padding_x.get().max(0.0);
                                    *drag_state.borrow_mut() = Some(TabDrag {
                                        pointer_id: event.pointer_id(),
                                        start_x: event.sample.position.x.get(),
                                        content_origin_x: list_origin.get().0 + pad_x,
                                        dragging: false,
                                    });
                                    cx.capture_pointer();
                                }
                            }
                        }
                        Ok(())
                    }
                })
                .roving_item(&roving, roving_item)
                .on_hover(move |entered, cx| cx.set(hovered, entered))
                .on_focus_visible(move |visible, cx| cx.set(focus_visible, visible))
                .on_blur(move |cx| cx.set(focus_visible, false))
                .child(row);

            if use_glass_capsule {
                let tab_rects_paint = Rc::clone(&tab_rects_cell);
                let drag_move = Rc::clone(&drag_state);
                let spring_move = Rc::clone(&spring_state);
                let drag_up = Rc::clone(&drag_state);
                let spring_up = Rc::clone(&spring_state);
                let drag_cancel = Rc::clone(&drag_state);
                let spring_cancel = Rc::clone(&spring_state);
                let tab_meta_up = Rc::clone(&tab_meta);
                let on_change_up = on_change.clone();
                let selected_writer_up = selected_writer.clone();
                let tab_value_up = tab_value.clone();
                trigger = trigger
                    .paint(move |paint_cx| {
                        let vb = paint_cx.view_bounds();
                        let mut guard = tab_rects_paint.borrow_mut();
                        if let Some(slot) = guard.get_mut(index) {
                            *slot = Some((
                                vb.origin.x.get(),
                                vb.size.width.get(),
                                vb.size.height.get(),
                            ));
                        }
                        Ok(())
                    })
                    .on_pointer_move(move |event, cx| {
                        let mut guard = drag_move.borrow_mut();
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
                            if spring_move.borrow_mut().clear_hold(event.pointer_id()) {
                                cx.set(hold_pending, false)?;
                            }
                        }
                        let pos = cx
                            .read(measured_tabs)?
                            .as_ref()
                            .map(|(rects, _, _)| {
                                tab_pos_from_x(rects, px_x - drag.content_origin_x)
                            })
                            .unwrap_or(index as f32);
                        drop(guard);
                        cx.set(drag_index, Some(pos))
                    })
                    .on_pointer_up(move |event, cx| {
                        if !event.is_primary_action() {
                            return Ok(());
                        }
                        if spring_up.borrow_mut().clear_hold(event.pointer_id()) {
                            cx.set(hold_pending, false)?;
                        }
                        let maybe = {
                            let mut guard = drag_up.borrow_mut();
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
                            let pos = cx
                                .read(measured_tabs)?
                                .as_ref()
                                .map(|(rects, _, _)| {
                                    tab_pos_from_x(
                                        rects,
                                        event.sample.position.x.get() - drag.content_origin_x,
                                    )
                                })
                                .unwrap_or(index as f32);
                            let nearest = (pos.round() as usize).min(count.saturating_sub(1));
                            let target_idx = if tab_meta_up.get(nearest).is_some_and(|(_, d)| !*d) {
                                Some(nearest)
                            } else {
                                tab_meta_up
                                    .iter()
                                    .enumerate()
                                    .filter(|(_, (_, d))| !*d)
                                    .min_by(|(a, _), (b, _)| {
                                        (*a as f32 - pos).abs().total_cmp(&(*b as f32 - pos).abs())
                                    })
                                    .map(|(i, _)| i)
                            };
                            if let Some(ti) = target_idx {
                                let (target_val, _) = &tab_meta_up[ti];
                                cx.set(focused_index, ti)?;
                                if cx.read(selected_sig)?.as_ref() != Some(target_val) {
                                    selected_writer_up.write(Some(target_val.clone()), cx);
                                    if let Some(cb) = &on_change_up {
                                        cb(target_val.clone(), cx)?;
                                    }
                                }
                            }
                        } else if !tab_disabled {
                            let bounds_size = event.bounds().size;
                            let local = event.local_position();
                            let inside = local.x.get() >= 0.0
                                && local.x.get() <= bounds_size.width.get()
                                && local.y.get() >= 0.0
                                && local.y.get() <= bounds_size.height.get();
                            if inside && cx.read(selected_sig)?.as_ref() != Some(&tab_value_up) {
                                cx.set(focused_index, index)?;
                                selected_writer_up.write(Some(tab_value_up.clone()), cx);
                                if let Some(cb) = &on_change_up {
                                    cb(tab_value_up.clone(), cx)?;
                                }
                            }
                        }
                        Ok(())
                    })
                    .on_pointer_cancel(move |pointer_id, cx| {
                        if spring_cancel.borrow_mut().clear_hold(pointer_id) {
                            cx.set(hold_pending, false)?;
                        }
                        let matched = {
                            let mut guard = drag_cancel.borrow_mut();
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
                    });
            } else {
                trigger = trigger.child(indicator_bar);
            }

            if let Some(p_sem) = panel_sem {
                trigger = trigger.controls(p_sem);
            }

            list = list.child(trigger);

            if let (Some(panel_el), Some(p_sem)) = (tab.panel, panel_sem) {
                let panel_node = div()
                    .w_full()
                    .flex_col()
                    .items_stretch()
                    .display(Property::from_signal(is_selected, |&s| {
                        if s { Display::Flex } else { Display::None }
                    }))
                    .bind_base_style(chrome, true, |c, s| {
                        s.p(c.panel_padding)
                            .rounded(c.panel_radius)
                            .bg(Background::Fixed(c.panel_bg.clone()))
                            .border(c.panel_border_width)
                            .border_style(if c.panel_border_width.get() > 0.0 {
                                c.panel_border_style
                            } else {
                                BorderStyle::None
                            })
                            .border_color(c.panel_border_color)
                    })
                    .text_color(Property::from_signal(chrome, |c| c.panel_fg))
                    .text_size(Property::from_signal(chrome, |c| {
                        solor::AbsoluteLength::from(c.panel_font_size)
                    }))
                    .role(Role::TabPanel)
                    .track_semantics(p_sem)
                    .labelled_by(tab_sem)
                    .child(panel_el);
                panels.push(panel_node);
            }
        }

        if use_glass_capsule {
            list = list
                .child_when(lens_clip_active, {
                    let highlight_entries = Rc::clone(&highlight_entries);
                    let item_override = item_override.clone();
                    let item_cx_override = item_cx_override.clone();
                    let variant = variant.clone();
                    move || {
                        let highlight_entries = Rc::clone(&highlight_entries);
                        let item_override = item_override.clone();
                        let item_cx_override = item_cx_override.clone();
                        let variant = variant.clone();
                        component(move |cx| {
                            let mut mirror_row = div()
                                .absolute()
                                .pointer_events(PointerEvents::None)
                                .bind_base_style(
                                    lens_geom,
                                    true,
                                    |&(lx, ly, _, _, px_pad, py_pad, iw, ih), s| {
                                        s.left(px(px_pad - lx))
                                            .top(px(py_pad - ly))
                                            .w(px(iw))
                                            .h(px(ih))
                                    },
                                );

                            for (index, entry) in highlight_entries.iter().enumerate() {
                                let entry_disabled = entry.disabled;
                                let item_rect = cx
                                    .derived(move |r| {
                                        if let Some((rects, _, ih)) =
                                            r.read(measured_tabs)?.as_ref()
                                            && let Some(&(rx, rw)) = rects.get(index)
                                        {
                                            return Ok((rx, rw, *ih));
                                        }
                                        Ok((0.0_f32, 0.0_f32, 0.0_f32))
                                    })
                                    .expect("tab mirror item rect");
                                let hl_visual = cx
                                    .derived({
                                        let item_override = item_override.clone();
                                        let item_cx_override = item_cx_override.clone();
                                        let variant = variant.clone();
                                        move |r| {
                                            let st = TabItemState {
                                                selected: !entry_disabled,
                                                hovered: false,
                                                pressed: false,
                                                focused: false,
                                                disabled: entry_disabled,
                                            };
                                            let spec = TabsSpec {
                                                variant: variant.as_deref(),
                                                size,
                                            };
                                            let mut resolved = match theme_runtime {
                                                Some(rt) => r
                                                    .read(rt.state_signal())?
                                                    .theme
                                                    .tab_item_style(spec, st),
                                                None => TabItemStyle::unstyled(spec, st),
                                            };
                                            if let Some(f) = &item_override {
                                                f(&mut resolved, st);
                                            }
                                            if let Some(f) = &item_cx_override {
                                                f(&mut resolved, st, r)?;
                                            }
                                            resolved.bg = Fill::Solid(Rgba::new(0, 0, 0, 0));
                                            Ok(resolved)
                                        }
                                    })
                                    .expect("tab highlight visual");

                                let mut item_row = div()
                                    .pointer_events(PointerEvents::None)
                                    .absolute()
                                    .top(px(0.0))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_center()
                                    .bind_base_style(item_rect, true, |&(rx, rw, ih), s| {
                                        s.left(px(rx)).w(px(rw)).h(px(ih))
                                    })
                                    .bind_base_style(hl_visual, true, |v, s| {
                                        s.px(v.padding_x).gap(v.gap).opacity(v.opacity)
                                    });
                                if let Some(icon) = entry.icon.clone() {
                                    let icon_fg = cx
                                        .derived(move |r| Ok(r.read(hl_visual)?.icon_color))
                                        .expect("tab hl icon fg");
                                    let icon_ctx = IconContext {
                                        size: Property::from_signal(hl_visual, |v| {
                                            Length::from(v.icon_size)
                                        }),
                                        color: icon_fg,
                                    };
                                    item_row =
                                        item_row.child(icon.render_non_interactive(&icon_ctx, cx));
                                }
                                item_row = item_row.child(
                                    text(entry.label.clone())
                                        .pointer_events(PointerEvents::None)
                                        .whitespace_nowrap()
                                        .bind_base_style(hl_visual, true, |v, s| {
                                            s.text_color(v.fg)
                                                .text_size(v.font_size)
                                                .font_weight(v.font_weight)
                                        }),
                                );
                                mirror_row = mirror_row.child(item_row);
                            }

                            div()
                                .absolute()
                                .pointer_events(PointerEvents::None)
                                .overflow_hidden()
                                .rounded(px(999.0))
                                .bind_base_style(
                                    lens_geom,
                                    true,
                                    |&(lx, ly, lw, lh, _, _, _, _), s| {
                                        s.left(px(lx)).top(px(ly)).w(px(lw)).h(px(lh))
                                    },
                                )
                                .child(mirror_row)
                        })
                    }
                })
                .child_when(has_lens_sig, move || {
                    div()
                        .absolute()
                        .inset(px(0.0))
                        .pointer_events(PointerEvents::None)
                        .paint(move |paint_cx| {
                            if count == 0 {
                                return Ok(());
                            }
                            let c = paint_cx.read(chrome)?;
                            let Some(lens) = &c.indicator_lens_backdrop else {
                                return Ok(());
                            };
                            if !*paint_cx.read(animate_sig)? {
                                return Ok(());
                            }
                            let travel = *paint_cx.read(travel_val)?;
                            let (_, lens_fade) = pill_lens_crossfade(travel);
                            if lens_fade <= 0.005 {
                                return Ok(());
                            }
                            if paint_cx.read(selected_tab_index)?.is_none() {
                                return Ok(());
                            }
                            let Some((rects, outer_w, inner_h)) = paint_cx.read(measured_tabs)?
                            else {
                                return Ok(());
                            };
                            let outer_h = paint_cx.size.height.get();
                            let pad_x = c.list_padding_x.get().max(0.0);
                            let pad_y = c.list_padding_y.get().max(0.0);
                            if *outer_w <= 0.0 || *inner_h <= 0.0 || rects.is_empty() {
                                return Ok(());
                            }
                            let pos = *paint_cx.read(anim_index)?;
                            let (ind_x, ind_w) = interpolate_tab_rect(rects, pos);
                            let deform = *paint_cx.read(deform_val)?;
                            let glow = *paint_cx.read(settle_glow)?;
                            let (sx, sy) = pill_thumb_lens_deformed_scale(
                                outer_h, *inner_h, ind_w, pad_x, travel, deform,
                            );
                            lens.paint_in_transformed(
                                paint_cx,
                                Origin {
                                    x: px(pad_x + ind_x),
                                    y: px(pad_y),
                                },
                                Size {
                                    width: px(ind_w),
                                    height: px(*inner_h),
                                },
                                sx,
                                sy,
                                (glow > 0.005).then_some((0.5, 0.5, glow)),
                                lens_fade,
                            )
                        })
                });
        }

        let mut container = div()
            .w_full()
            .flex()
            .flex_col()
            .items_stretch()
            .key_context(key_context::TABS)
            .bind_base_style(chrome, true, |c, s| s.gap(c.root_gap))
            .child(list);

        for panel in panels {
            container = container.child(panel);
        }

        if let Some(decorator) = self.decorator {
            container = decorator(container, cx);
        }
        container.style().refine(&self.user_style);
        container
    }
}
