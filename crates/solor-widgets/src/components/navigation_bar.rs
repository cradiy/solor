//! Horizontal [`NavigationBar`] widget styled through [`crate::WidgetTheme`].
//!
//! Renders top-level destinations in a horizontal bar. When `indicator_width` and `indicator_height`
//! are positive, wraps each icon/glyph in an indicator pill above the label; otherwise highlights
//! the destination item container as a whole.
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

use crate::{Interactive, Pressable};
use anyhow::Result;
use solor::{
    AbsoluteLength, Context, Div, Fill, IntoElement, Length, ReadContext, Render, Rgba,
    SharedString, Signal, Styled, Transition, TransitionProperty, component, div,
    layout::{Origin, Size},
    platform::WindowInsets,
    pointer::PointerId,
    px,
    semantics::Role,
    style::{
        Background, BorderStyle, Corners, Cursor, PointerEvents, Property, StyleRefinement,
        Transform,
    },
    text,
};

use super::{
    interaction::LazyFeedback,
    shared::{
        ActiveIndicatorMotion, PILL_TRACK_SWELL_X, PILL_TRACK_SWELL_Y, PillLensSpring,
        ValueTransition, pill_lens_crossfade, pill_lens_deformed_scale, rubber_band,
        scale_fill_alpha,
    },
};
use crate::{
    appearance::{
        NavigationBarItemStyle, NavigationBarStyle, NavigationItemState, WidgetThemeRuntime,
        resolve_widget_theme, resolve_window_insets,
    },
    icon::{IconContext, IconSource},
};

type ChangeCallback<T> = Rc<dyn Fn(&T, &mut Context<'_>) -> Result<()>>;
type NavBarStyleFn = Rc<dyn Fn(&mut NavigationBarStyle)>;
type NavBarItemStyleFn = Rc<dyn Fn(&mut NavigationBarItemStyle, NavigationItemState)>;
type NavBarItemStyleCxFn =
    Rc<dyn Fn(&mut NavigationBarItemStyle, NavigationItemState, &ReadContext<'_>) -> Result<()>>;
type NavBarDecoratorFn = Box<dyn FnOnce(Div, &mut Context<'_>) -> Div>;

#[derive(Clone)]
struct NavHighlightEntry {
    label: Property<SharedString>,
    glyph: Option<SharedString>,
    icon: Option<IconSource>,
    disabled: bool,
}

#[derive(Clone, Copy, Debug)]
struct NavBarDrag {
    pointer_id: PointerId,
    start_x: f32,
    inner_x: f32,
    inner_w: f32,
    dragging: bool,
}

impl NavBarDrag {
    fn slot_pos(&self, pointer_x: f32, count: usize) -> f32 {
        if count <= 1 || self.inner_w <= 0.0 {
            return 0.0;
        }
        let max_slot = (count - 1) as f32;
        let raw = ((pointer_x - self.inner_x) / self.inner_w) * count as f32 - 0.5;
        if raw < 0.0 {
            -rubber_band(-raw, 0.24, 0.55)
        } else if raw > max_slot {
            max_slot + rubber_band(raw - max_slot, 0.24, 0.55)
        } else {
            raw
        }
    }
}

/// A single destination entry inside a [`NavigationBar`].
#[derive(Clone)]
pub struct NavigationBarItem<T> {
    value: T,
    label: Property<SharedString>,
    glyph: Option<SharedString>,
    icon: Option<IconSource>,
    disabled: bool,
}

impl<T> NavigationBarItem<T> {
    /// Creates a navigation bar destination with its selection `value` and visible `label`.
    pub fn new(value: T, label: impl Into<Property<SharedString>>) -> Self {
        Self {
            value,
            label: label.into(),
            glyph: None,
            icon: None,
            disabled: false,
        }
    }

    /// Sets a short Unicode symbol or glyph rendered inside the indicator pill when no icon is set.
    pub fn glyph(mut self, glyph: impl Into<SharedString>) -> Self {
        self.glyph = Some(glyph.into());
        self
    }

    /// Sets a monochrome icon rendered inside the indicator pill.
    pub fn icon(mut self, icon: impl Into<IconSource>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Marks this destination as disabled.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

/// Horizontal navigation bar adapting to the active [`crate::WidgetTheme`].
pub struct NavigationBar<T: Clone + PartialEq + 'static> {
    selected: Signal<T>,
    items: Vec<NavigationBarItem<T>>,
    on_change: Option<ChangeCallback<T>>,
    theme: Option<WidgetThemeRuntime>,
    safe_area: bool,
    insets: Option<Signal<WindowInsets>>,
    user_style: StyleRefinement,
    style_override: Option<NavBarStyleFn>,
    item_override: Option<NavBarItemStyleFn>,
    item_cx_override: Option<NavBarItemStyleCxFn>,
    decorator: Option<NavBarDecoratorFn>,
}

impl<T: Clone + PartialEq + 'static> NavigationBar<T> {
    /// Creates a navigation bar bound to `selected`.
    pub fn new(selected: Signal<T>, items: impl IntoIterator<Item = NavigationBarItem<T>>) -> Self {
        Self {
            selected,
            items: items.into_iter().collect(),
            on_change: None,
            theme: None,
            safe_area: false,
            insets: None,
            user_style: StyleRefinement::default(),
            style_override: None,
            item_override: None,
            item_cx_override: None,
            decorator: None,
        }
    }

    /// Registers a callback invoked whenever the active destination changes.
    pub fn on_change(mut self, f: impl Fn(&T, &mut Context<'_>) -> Result<()> + 'static) -> Self {
        self.on_change = Some(Rc::new(f));
        self
    }

    /// Binds this navigation bar to an explicit [`WidgetThemeRuntime`].
    pub fn theme(mut self, theme: WidgetThemeRuntime) -> Self {
        self.theme = Some(theme);
        self
    }

    /// Pads bottom and horizontal safe-area insets from [`crate::provide_window_insets`] so the
    /// bar's background extends behind system navigation bars (`false` by default).
    pub fn safe_area(mut self, enabled: bool) -> Self {
        self.safe_area = enabled;
        self
    }

    /// Binds an explicit [`WindowInsets`] signal and enables bottom/horizontal safe-area padding.
    pub fn insets(mut self, insets: Signal<WindowInsets>) -> Self {
        self.safe_area = true;
        self.insets = Some(insets);
        self
    }

    /// Customizes the bar container's [`NavigationBarStyle`] in pure Rust.
    pub fn style_with(mut self, f: impl Fn(&mut NavigationBarStyle) + 'static) -> Self {
        self.style_override = Some(Rc::new(f));
        self
    }

    /// Customizes each destination item's [`NavigationBarItemStyle`].
    pub fn item_style_with(
        mut self,
        f: impl Fn(&mut NavigationBarItemStyle, NavigationItemState) + 'static,
    ) -> Self {
        self.item_override = Some(Rc::new(f));
        self
    }

    /// Customizes each destination item's [`NavigationBarItemStyle`] with reactive [`ReadContext`].
    pub fn item_style_with_cx(
        mut self,
        f: impl Fn(&mut NavigationBarItemStyle, NavigationItemState, &ReadContext<'_>) -> Result<()>
        + 'static,
    ) -> Self {
        self.item_cx_override = Some(Rc::new(f));
        self
    }

    /// Applies a structural or custom-paint decorator to the navigation bar's root [`Div`].
    pub fn decorate(mut self, f: impl FnOnce(Div, &mut Context<'_>) -> Div + 'static) -> Self {
        self.decorator = Some(Box::new(f));
        self
    }
}

impl<T: Clone + PartialEq + 'static> Styled for NavigationBar<T> {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.user_style
    }
}

impl<T: Clone + PartialEq + 'static> Render for NavigationBar<T> {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let theme_runtime = resolve_widget_theme(cx, self.theme);
        let insets_sig = self
            .safe_area
            .then(|| resolve_window_insets(cx, self.insets));
        let style_override = self.style_override;
        let item_override = self.item_override;
        let item_cx_override = self.item_cx_override;

        let container = cx
            .derived(move |r| {
                let mut resolved = match theme_runtime {
                    Some(rt) => r.read(rt.state_signal())?.theme.navigation_bar_style(),
                    None => NavigationBarStyle::unstyled(),
                };
                if let Some(f) = &style_override {
                    f(&mut resolved);
                }
                Ok(resolved)
            })
            .expect("navigation bar container visual");

        let reduced_motion = theme_runtime
            .and_then(|rt| cx.read(rt.state_signal()).ok().map(|s| s.reduced_motion))
            .unwrap_or(false);
        let animate_sig = cx
            .derived(move |r| match theme_runtime {
                Some(rt) => Ok(!r.read(rt.state_signal())?.reduced_motion),
                None => Ok(true),
            })
            .expect("bar animate signal");
        let timing_duration = if !reduced_motion {
            Duration::from_millis(160)
        } else {
            Duration::ZERO
        };
        let timing = Transition::new(timing_duration).ease_out();

        let count = self.items.len();
        let item_meta: Rc<Vec<(T, bool)>> = Rc::new(
            self.items
                .iter()
                .map(|item| (item.value.clone(), item.disabled))
                .collect(),
        );
        let highlight_entries: Rc<[NavHighlightEntry]> = self
            .items
            .iter()
            .map(|item| NavHighlightEntry {
                label: item.label.clone(),
                glyph: item.glyph.clone(),
                icon: item.icon.clone(),
                disabled: item.disabled,
            })
            .collect();
        let selected_sig = self.selected;
        let selected_index = cx
            .derived({
                let item_meta = Rc::clone(&item_meta);
                move |r| {
                    let current = r.read(selected_sig)?;
                    Ok(item_meta.iter().position(|(val, _)| val == &*current))
                }
            })
            .expect("navigation bar selected index signal");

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
        let has_lens_sig = cx
            .derived(move |r| {
                let rv = r.read(container)?;
                Ok(rv.sliding_indicator && rv.indicator_lens_backdrop.is_some())
            })
            .expect("navigation bar lens visibility");
        let has_lens_initial = cx.read(has_lens_sig).copied().unwrap_or(false);
        let lens_clip_active = cx
            .derived(move |r| {
                let anim_pos = *r.read(anim_index)?;
                let pos_diff = r
                    .read(selected_index)?
                    .map_or(0.0_f32, |idx| (idx as f32 - anim_pos).abs());
                Ok(*r.read(has_lens_sig)?
                    && *r.read(animate_sig)?
                    && (*r.read(travel_val)? > 0.005 || pos_diff > 0.02)
                    && r.read(measured_inner)?.is_some()
                    && count > 0)
            })
            .expect("navigation bar lens clip active");
        let lens_geom = cx
            .derived(move |r| {
                let rv = r.read(container)?;
                let pad_x = rv.padding_x.get().max(0.0);
                let pad_y = rv.padding_y.get().max(0.0);
                let Some((inner_w, inner_h)) = *r.read(measured_inner)? else {
                    return Ok((
                        0.0_f32, 0.0_f32, 0.0_f32, 0.0_f32, 1.0_f32, pad_x, pad_y, 0.0_f32, 0.0_f32,
                    ));
                };
                if count == 0 || inner_w <= 0.0 || inner_h <= 0.0 {
                    return Ok((0.0, 0.0, 0.0, 0.0, 1.0, pad_x, pad_y, inner_w, inner_h));
                }
                let outer_w = inner_w + 2.0 * pad_x;
                let outer_h = inner_h + 2.0 * pad_y;
                let gap = rv.gap.get().max(0.0);
                let total_gap = gap * (count.saturating_sub(1) as f32);
                let slot_w = (inner_w - total_gap).max(0.0) / (count as f32);
                let stride = slot_w + gap;
                let pos = *r.read(anim_index)?;
                let (sx, sy, cap_stretch) = pill_lens_deformed_scale(
                    outer_w,
                    outer_h,
                    inner_h,
                    slot_w,
                    pad_x,
                    *r.read(travel_val)?,
                    *r.read(deform_val)?,
                );
                let raw_w = slot_w * sx;
                let clip_h = inner_h * sy;
                let drop_left = pad_x + stride * pos - (raw_w - slot_w) * 0.5;
                let drop_top = pad_y - (clip_h - inner_h) * 0.5;
                Ok((
                    drop_left,
                    drop_top,
                    raw_w,
                    clip_h,
                    cap_stretch,
                    pad_x,
                    pad_y,
                    inner_w,
                    inner_h,
                ))
            })
            .expect("navigation bar lens geometry");
        let anim_needs_tick = cx
            .derived(move |r| {
                let rv = r.read(container)?;
                if !rv.sliding_indicator {
                    return Ok(false);
                }
                let Some(target) = *r.read(selected_index)? else {
                    return Ok(false);
                };
                if !*r.read(animate_sig)? {
                    return Ok(false);
                }
                let cur_pos = *r.read(anim_index)?;
                if rv.indicator_lens_backdrop.is_some() {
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
            .expect("navigation bar anim tick signal");

        let slide_state = Rc::new(RefCell::new(ValueTransition::new(initial_index)));
        let spring_state = Rc::new(RefCell::new(PillLensSpring::new(initial_index)));
        let drag_state: Rc<RefCell<Option<NavBarDrag>>> = Rc::new(RefCell::new(None));
        let use_bar_paint = insets_sig.is_none();

        let mut bar_row = div()
            .relative()
            .w_full()
            .flex()
            .flex_row()
            .bind_base_style(container, true, move |v, s| {
                let s = if v.indicator_lens_backdrop.is_some() {
                    s.overflow_visible()
                } else {
                    s
                };
                let s = if v.sliding_indicator {
                    s.items_stretch()
                } else {
                    s.items_center()
                };
                s.h(v.height).px(v.padding_x).py(v.padding_y).gap(v.gap)
            })
            .role(Role::Group)
            .on_frame_when(anim_needs_tick, {
                let spring_state = Rc::clone(&spring_state);
                move |now, cx| {
                    let Some(target_idx) = *cx.read(selected_index)? else {
                        return Ok(());
                    };
                    let rv = cx.read(container)?;
                    if rv.indicator_lens_backdrop.is_some() {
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
                let rv = paint_cx.read(container)?.clone();
                let anim_on = *paint_cx.read(animate_sig)?;
                let w = paint_cx.size.width.get();
                let h = paint_cx.size.height.get();
                if w <= 0.0 || h <= 0.0 {
                    return Ok(());
                }
                let has_above_lens = rv.indicator_lens_backdrop.is_some();
                let travel = if has_above_lens && anim_on {
                    paint_cx.read(travel_val)?.clamp(0.0, 1.25)
                } else {
                    0.0
                };
                if use_bar_paint && let Some(backdrop) = &rv.backdrop {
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
                    if travel > 0.001 {
                        let track_sx = (1.0 + PILL_TRACK_SWELL_X * travel).clamp(1.0, 1.08);
                        let track_sy = (1.0 + PILL_TRACK_SWELL_Y * travel).clamp(1.0, 1.15);
                        let track_glow = (0.16 * travel).clamp(0.0, 0.25);
                        backdrop.paint_in_transformed(
                            paint_cx,
                            track_origin,
                            track_size,
                            track_sx,
                            track_sy,
                            (track_glow > 0.005).then_some((0.5, 0.5, track_glow)),
                            1.0,
                        )?;
                    } else {
                        backdrop.paint_in(paint_cx, track_origin, track_size)?;
                    }
                }
                if rv.sliding_indicator
                    && let Some(target_idx) = *paint_cx.read(selected_index)?
                {
                    let gap = rv.gap.get().max(0.0);
                    let total_gap = gap * (count.saturating_sub(1) as f32);
                    let slot_w = (w - total_gap).max(0.0) / (count as f32);
                    let stride = slot_w + gap;
                    let pos = if anim_on {
                        *paint_cx.read(anim_index)?
                    } else {
                        target_idx as f32
                    };
                    let ind_origin = Origin {
                        x: px(stride * pos),
                        y: px(0.0),
                    };
                    let ind_size = Size {
                        width: px(slot_w),
                        height: px(h),
                    };
                    let outer_r = rv.indicator_radius.get().max(0.0).min(h * 0.5);
                    let ind_radii = Corners::all(px(outer_r));
                    let (rest_fade, _) = if has_above_lens {
                        pill_lens_crossfade(travel)
                    } else {
                        (1.0, 0.0)
                    };
                    if rest_fade > 0.005 {
                        let (rest_origin, rest_size, rest_radii) = if has_above_lens
                            && travel > 0.005
                        {
                            let pad_x = rv.padding_x.get().max(0.0);
                            let pad_y = rv.padding_y.get().max(0.0);
                            let deform = *paint_cx.read(deform_val)?;
                            let (lsx, lsy, _) = pill_lens_deformed_scale(
                                w + 2.0 * pad_x,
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
                            (
                                Origin {
                                    x: px(stride * pos - (rw - slot_w) * 0.5),
                                    y: px(-(rh - h) * 0.5),
                                },
                                Size {
                                    width: px(rw),
                                    height: px(rh),
                                },
                                Corners::all(px(rv.indicator_radius.get().max(0.0).min(rh * 0.5))),
                            )
                        } else {
                            (ind_origin, ind_size, ind_radii)
                        };
                        for shadow in rv.indicator_shadows.iter().filter(|s| !s.inset) {
                            let mut s = *shadow;
                            s.color.alpha = (f32::from(s.color.alpha) * rest_fade).round() as u8;
                            if s.color.alpha > 0 {
                                paint_cx.paint_shadow(rest_origin, rest_size, rest_radii, s)?;
                            }
                        }
                        paint_cx.fill_rounded_rect(
                            rest_origin,
                            rest_size,
                            rest_radii,
                            scale_fill_alpha(rv.indicator_bg, rest_fade),
                        )?;
                        for shadow in rv.indicator_shadows.iter().filter(|s| s.inset) {
                            let mut s = *shadow;
                            s.color.alpha = (f32::from(s.color.alpha) * rest_fade).round() as u8;
                            if s.color.alpha > 0 {
                                paint_cx.paint_shadow(rest_origin, rest_size, rest_radii, s)?;
                            }
                        }
                    }
                }
                Ok(())
            });

        for (index, item) in self.items.into_iter().enumerate() {
            let hovered = cx.signal(false);
            let pressed = cx.signal(false);
            let focus_visible = cx.signal(false);
            let selected_sig = self.selected;
            let item_value = item.value.clone();
            let item_disabled = item.disabled;
            let is_selected = cx
                .derived(move |r| Ok(*r.read(selected_sig)? == item_value))
                .expect("bar item selected");

            let item_visual = cx
                .derived({
                    let item_override = item_override.clone();
                    let item_cx_override = item_cx_override.clone();
                    move |r| {
                        let lens_on = *r.read(lens_clip_active)?;
                        let st = NavigationItemState {
                            selected: !lens_on && *r.read(is_selected)?,
                            hovered: !item_disabled && *r.read(hovered)?,
                            pressed: !item_disabled && *r.read(pressed)?,
                            focused: !item_disabled && *r.read(focus_visible)?,
                            disabled: item_disabled,
                        };
                        let (mut resolved, reduced) = match theme_runtime {
                            Some(rt) => {
                                let state = r.read(rt.state_signal())?;
                                (
                                    state.theme.navigation_bar_item_style(st),
                                    state.reduced_motion,
                                )
                            }
                            None => (NavigationBarItemStyle::unstyled(st), false),
                        };
                        if reduced {
                            resolved.feedback.animations_enabled = false;
                        }
                        if item_disabled {
                            resolved.feedback.state_opacity = 0.0;
                            resolved.feedback.ripple = None;
                        }
                        if let Some(f) = &item_override {
                            f(&mut resolved, st);
                        }
                        if let Some(f) = &item_cx_override {
                            f(&mut resolved, st, r)?;
                        }
                        if lens_on {
                            let clear = Rgba::new(0, 0, 0, 0);
                            resolved.bg = Fill::Solid(clear);
                            resolved.fg = clear;
                            resolved.icon_color = clear;
                            resolved.indicator_bg = Fill::Solid(clear);
                        }
                        Ok(resolved)
                    }
                })
                .expect("bar item visual");

            let feedback = LazyFeedback::new(cx);

            let was_pressed = Cell::new(false);
            let on_change = self.on_change.clone();
            let click_value = item.value.clone();
            let press = Pressable::new({
                let on_change = on_change.clone();
                let click_value = click_value.clone();
                move |cx| {
                    if item_disabled {
                        return Ok(());
                    }
                    if *cx.read(selected_sig)? != click_value {
                        cx.set(selected_sig, click_value.clone())?;
                        if let Some(cb) = &on_change {
                            cb(&click_value, cx)?;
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

            let indicator_active = cx
                .derived(move |r| {
                    let v = r.read(item_visual)?;
                    Ok(v.indicator_active
                        && v.indicator_width.get() > 0.0
                        && v.indicator_height.get() > 0.0)
                })
                .expect("bar indicator active");
            let indicator_motion = ActiveIndicatorMotion::new(cx, indicator_active, animate_sig);

            let mut indicator = div()
                .relative()
                .overflow_hidden()
                .flex()
                .items_center()
                .justify_center()
                .bind_base_style(item_visual, true, |v, s| {
                    let has_ind = v.indicator_width.get() > 0.0 && v.indicator_height.get() > 0.0;
                    let icon_box = v.icon_size.max(px(16.0));
                    s.w(if v.indicator_width.get() > 0.0 {
                        v.indicator_width
                    } else {
                        icon_box
                    })
                    .h(if v.indicator_height.get() > 0.0 {
                        v.indicator_height
                    } else {
                        icon_box
                    })
                    .rounded(if has_ind {
                        v.indicator_radius
                    } else {
                        px(0.0)
                    })
                })
                .child(
                    div()
                        .absolute()
                        .inset(px(0.0))
                        .pointer_events(PointerEvents::None)
                        .bind_base_style(item_visual, true, |v, s| {
                            let has_ind =
                                v.indicator_width.get() > 0.0 && v.indicator_height.get() > 0.0;
                            s.rounded(if has_ind { v.indicator_radius } else { px(0.0) })
                                .bg(Background::Fixed(if has_ind {
                                    v.indicator_bg.clone()
                                } else {
                                    Fill::Solid(Rgba::new(0, 0, 0, 0))
                                }))
                        })
                        .opacity(indicator_motion.opacity())
                        .transform(indicator_motion.transform())
                        .on_frame_when(indicator_motion.needs_frame(), {
                            let motion = indicator_motion.clone();
                            move |now, cx| motion.step(now, cx)
                        }),
                );

            indicator = feedback.attach(
                indicator,
                item_visual,
                |v| v.feedback,
                move |cx| Ok(*cx.read(pressed)?),
                cx,
            );

            if let Some(icon) = item.icon {
                let icon_fg = cx
                    .derived(move |r| Ok(r.read(item_visual)?.icon_color))
                    .expect("bar icon fg");
                let icon_ctx = IconContext {
                    size: Property::from_signal(item_visual, |v| Length::from(v.icon_size)),
                    color: icon_fg,
                };
                indicator = indicator.child(icon.render(&icon_ctx, cx));
            } else {
                let glyph = item.glyph.unwrap_or_else(|| SharedString::from_static("●"));
                indicator = indicator.child(
                    text(glyph)
                        .whitespace_nowrap()
                        .text_size(px(14.0))
                        .bind_base_style(item_visual, false, |v, s| s.text_color(v.icon_color)),
                );
            }

            let label = item.label.clone();
            let btn = div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(64.0))
                .items_center()
                .justify_center()
                .bind_base_style(item_visual, true, |v, s| {
                    s.px(v.padding_x)
                        .py(v.padding_y)
                        .gap(v.gap)
                        .rounded(v.radius)
                        .bg(Background::Fixed(v.bg.clone()))
                        .opacity(v.opacity)
                        .outline_style(v.focus_ring.style)
                        .outline_width(v.focus_ring.width)
                        .outline_offset(v.focus_ring.offset)
                        .outline_color(v.focus_ring.color)
                })
                .cursor(if item_disabled {
                    Cursor::NotAllowed
                } else {
                    Cursor::Pointer
                })
                .role(Role::Button)
                .label(label.clone())
                .disabled(item_disabled)
                .tab_stop(!item_disabled)
                .transition([TransitionProperty::BackgroundColor], timing)
                .on_hover(move |entered, cx| cx.set(hovered, entered))
                .on_focus_visible(move |visible, cx| cx.set(focus_visible, visible))
                .pressable(press)
                .on_pointer_down({
                    let drag_state = Rc::clone(&drag_state);
                    let spring_state = Rc::clone(&spring_state);
                    move |event, cx| {
                        if !event.is_primary_action() {
                            return Ok(());
                        }
                        let spec = cx.read(item_visual)?.feedback;
                        feedback.begin(spec, None, cx)?;
                        if count > 1 {
                            let (has_lens, gap) = {
                                let rv = cx.read(container)?;
                                (
                                    rv.sliding_indicator && rv.indicator_lens_backdrop.is_some(),
                                    rv.gap.get().max(0.0),
                                )
                            };
                            if has_lens {
                                let bounds = event.bounds();
                                let slot_w = bounds.size.width.get();
                                if slot_w > 0.0 {
                                    let stride = slot_w + gap;
                                    let inner_w =
                                        slot_w * (count as f32) + gap * ((count - 1) as f32);
                                    let inner_h = bounds.size.height.get();
                                    cx.set(measured_inner, Some((inner_w, inner_h)))?;
                                    if !item_disabled {
                                        cx.set(drag_index, Some(index as f32))?;
                                    } else {
                                        spring_state
                                            .borrow_mut()
                                            .start_hold(index, event.pointer_id());
                                        cx.set(hold_pending, true)?;
                                    }
                                    *drag_state.borrow_mut() = Some(NavBarDrag {
                                        pointer_id: event.pointer_id(),
                                        start_x: event.sample.position.x.get(),
                                        inner_x: bounds.origin.x.get() - (index as f32) * stride,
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
                    let item_meta = Rc::clone(&item_meta);
                    let on_change = on_change.clone();
                    let click_value = click_value.clone();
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
                            let nearest =
                                pos.round().clamp(0.0, count.saturating_sub(1) as f32) as usize;
                            let target_idx = if item_meta.get(nearest).is_some_and(|(_, d)| !*d) {
                                Some(nearest)
                            } else {
                                item_meta
                                    .iter()
                                    .enumerate()
                                    .filter(|(_, (_, d))| !*d)
                                    .min_by_key(|(idx, _)| idx.abs_diff(nearest))
                                    .map(|(idx, _)| idx)
                            };
                            if let Some(idx) = target_idx
                                && let Some((val, _)) = item_meta.get(idx)
                                && *cx.read(selected_sig)? != *val
                            {
                                cx.set(selected_sig, val.clone())?;
                                if let Some(cb) = &on_change {
                                    cb(val, cx)?;
                                }
                            }
                        } else if !item_disabled {
                            let local = event.local_position();
                            let bounds_size = event.bounds().size;
                            let inside = local.x.get() >= 0.0
                                && local.x.get() <= bounds_size.width.get()
                                && local.y.get() >= 0.0
                                && local.y.get() <= bounds_size.height.get();
                            if inside && *cx.read(selected_sig)? != click_value {
                                cx.set(selected_sig, click_value.clone())?;
                                if let Some(cb) = &on_change {
                                    cb(&click_value, cx)?;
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
                })
                .child(indicator)
                .child({
                    let mut label_el = text(label).whitespace_nowrap().bind_base_style(
                        item_visual,
                        true,
                        |v, s| {
                            s.text_size(v.font_size)
                                .font_weight(v.font_weight)
                                .text_color(v.fg)
                        },
                    );
                    if !has_lens_initial {
                        label_el = label_el.transition([TransitionProperty::TextColor], timing);
                    }
                    label_el
                });

            bar_row = bar_row.child(btn);
        }

        bar_row = bar_row.child_when(has_lens_sig, move || {
            div()
                .absolute()
                .inset(px(0.0))
                .pointer_events(PointerEvents::None)
                .paint(move |paint_cx| {
                    if count == 0 {
                        return Ok(());
                    }
                    let rv = paint_cx.read(container)?;
                    let Some(lens) = &rv.indicator_lens_backdrop else {
                        return Ok(());
                    };
                    let anim_on = *paint_cx.read(animate_sig)?;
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
                    let gap = rv.gap.get().max(0.0);
                    let total_gap = gap * (count.saturating_sub(1) as f32);
                    let slot_w = (inner_w - total_gap).max(0.0) / (count as f32);
                    if slot_w <= 0.0 {
                        return Ok(());
                    }
                    let stride = slot_w + gap;
                    let deform = *paint_cx.read(deform_val)?;
                    let glow = *paint_cx.read(settle_glow)?;
                    let (sx, sy, cap_stretch) = pill_lens_deformed_scale(
                        outer_w, outer_h, inner_h, slot_w, pad_x, travel, deform,
                    );
                    let item_origin = Origin {
                        x: px(pad_x + stride * pos),
                        y: px(pad_y),
                    };
                    let item_size = Size {
                        width: px(slot_w),
                        height: px(inner_h),
                    };
                    lens.paint_in_deformed(
                        paint_cx,
                        item_origin,
                        item_size,
                        sx,
                        sy,
                        cap_stretch,
                        (glow > 0.005).then_some((0.5, 0.5, glow)),
                        lens_fade,
                    )?;
                    let shadow_alpha = (26.0 * lens_fade).round() as u8;
                    if shadow_alpha > 0 {
                        let drop_origin = Origin {
                            x: px(item_origin.x.get() - slot_w * (sx - 1.0) * 0.5),
                            y: px(item_origin.y.get() - inner_h * (sy - 1.0) * 0.5),
                        };
                        let drop_size = Size {
                            width: px(slot_w * sx),
                            height: px(inner_h * sy),
                        };
                        paint_cx.paint_shadow(
                            drop_origin,
                            drop_size,
                            Corners::all(px(999.0)),
                            solor::style::BoxShadow::new(
                                px(0.0),
                                px(4.0),
                                Rgba::new(0, 0, 0, shadow_alpha),
                            )
                            .blur(px(12.0)),
                        )?;
                    }
                    Ok(())
                })
        });

        bar_row = bar_row.child_when(lens_clip_active, {
            let highlight_entries = Rc::clone(&highlight_entries);
            let item_override = item_override.clone();
            let item_cx_override = item_cx_override.clone();
            move || {
                let highlight_entries = Rc::clone(&highlight_entries);
                let item_override = item_override.clone();
                let item_cx_override = item_cx_override.clone();
                component(move |cx| {
                    let droplet_overlay = cx.read(container).ok().and_then(|c| {
                        c.indicator_lens_backdrop
                            .as_ref()
                            .and_then(|b| b.droplet_overlay.clone())
                    });
                    let scale_gain = if droplet_overlay.is_some() {
                        0.08
                    } else {
                        0.15
                    };
                    let active_scale = cx
                        .derived(move |r| {
                            let t = r.read(travel_val)?.clamp(0.0, 1.15);
                            let s = 1.0 + scale_gain * t;
                            if (s - 1.0).abs() > 1e-4 {
                                Ok(Rc::<[Transform]>::from([Transform::Scale(s, s)]))
                            } else {
                                Ok(Rc::<[Transform]>::from([]))
                            }
                        })
                        .expect("navigation bar active item scale");

                    let build_row = |cx: &mut Context<'_>,
                                     selected_mode: bool,
                                     scale_sig: Option<Signal<Rc<[Transform]>>>|
                     -> Div {
                        let mut row = div()
                            .absolute()
                            .pointer_events(PointerEvents::None)
                            .flex()
                            .flex_row()
                            .items_stretch()
                            .bind_base_style(container, true, |v, s| s.gap(v.gap));

                        for entry in highlight_entries.iter() {
                            let entry_disabled = entry.disabled;
                            let row_visual = cx
                                .derived({
                                    let item_override = item_override.clone();
                                    let item_cx_override = item_cx_override.clone();
                                    move |r| {
                                        let st = NavigationItemState {
                                            selected: selected_mode && !entry_disabled,
                                            hovered: false,
                                            pressed: false,
                                            focused: false,
                                            disabled: entry_disabled,
                                        };
                                        let mut resolved = match theme_runtime {
                                            Some(rt) => r
                                                .read(rt.state_signal())?
                                                .theme
                                                .navigation_bar_item_style(st),
                                            None => NavigationBarItemStyle::unstyled(st),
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
                                .expect("navigation bar overlay item visual");

                            let mut ind_box = div()
                                .pointer_events(PointerEvents::None)
                                .flex()
                                .items_center()
                                .justify_center()
                                .bind_base_style(row_visual, true, |v, s| {
                                    let icon_box = v.icon_size.max(px(16.0));
                                    s.w(if v.indicator_width.get() > 0.0 {
                                        v.indicator_width
                                    } else {
                                        icon_box
                                    })
                                    .h(
                                        if v.indicator_height.get() > 0.0 {
                                            v.indicator_height
                                        } else {
                                            icon_box
                                        },
                                    )
                                });
                            if let Some(icon) = entry.icon.clone() {
                                let icon_fg = cx
                                    .derived(move |r| Ok(r.read(row_visual)?.icon_color))
                                    .expect("overlay bar icon fg");
                                let icon_ctx = IconContext {
                                    size: Property::from_signal(row_visual, |v| {
                                        Length::from(v.icon_size)
                                    }),
                                    color: icon_fg,
                                };
                                ind_box = ind_box.child(icon.render_non_interactive(&icon_ctx, cx));
                            } else {
                                let glyph_str = entry
                                    .glyph
                                    .clone()
                                    .unwrap_or_else(|| SharedString::from_static("●"));
                                ind_box = ind_box.child(
                                    text(glyph_str)
                                        .pointer_events(PointerEvents::None)
                                        .whitespace_nowrap()
                                        .text_size(px(14.0))
                                        .bind_base_style(row_visual, false, |v, s| {
                                            s.text_color(v.icon_color)
                                        }),
                                );
                            }

                            let mut cell = div()
                                .pointer_events(PointerEvents::None)
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w(px(64.0))
                                .items_center()
                                .justify_center()
                                .bind_base_style(row_visual, true, |v, s| {
                                    s.px(v.padding_x)
                                        .py(v.padding_y)
                                        .gap(v.gap)
                                        .opacity(v.opacity)
                                })
                                .child(ind_box)
                                .child(
                                    text(entry.label.clone())
                                        .pointer_events(PointerEvents::None)
                                        .whitespace_nowrap()
                                        .bind_base_style(row_visual, true, |v, s| {
                                            s.text_size(v.font_size)
                                                .font_weight(v.font_weight)
                                                .text_color(v.fg)
                                        }),
                                );
                            if !entry_disabled && let Some(sig) = scale_sig {
                                cell = cell.transform(Property::from_signal(sig, Clone::clone));
                            }
                            row = row.child(cell);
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
                            .expect("navigation bar droplet cutout params");
                        let exterior_row = build_row(cx, false, None).bind_base_style(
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
                            .expect("navigation bar droplet content lens params");
                        let mirror_row = build_row(cx, true, Some(active_scale)).bind_base_style(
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
                        let fallback_geom = cx
                            .derived(move |r| {
                                let (dl, dt, rw, ch, cs, px_pad, py_pad, iw, ih) =
                                    *r.read(lens_geom)?;
                                let chord = 0.22 * (ch * 0.5) * (cs - 1.0).max(0.0);
                                Ok((
                                    dl + chord,
                                    dt,
                                    (rw - 2.0 * chord).max(0.0),
                                    ch,
                                    px_pad,
                                    py_pad,
                                    iw,
                                    ih,
                                ))
                            })
                            .expect("navigation bar fallback clip geometry");
                        let left_row = build_row(cx, false, None).bind_base_style(
                            fallback_geom,
                            true,
                            |&(_, _, _, _, px_pad, py_pad, iw, ih), s| {
                                s.left(px(px_pad)).top(px(py_pad)).w(px(iw)).h(px(ih))
                            },
                        );
                        let left_exterior = div()
                            .absolute()
                            .pointer_events(PointerEvents::None)
                            .overflow_hidden()
                            .bind_base_style(
                                fallback_geom,
                                true,
                                |&(lx, _, _, _, px_pad, py_pad, iw, ih), s| {
                                    let outer_w = iw + 2.0 * px_pad;
                                    let outer_h = ih + 2.0 * py_pad;
                                    let clip_w = (lx + 0.4).clamp(0.0, outer_w);
                                    s.left(px(0.0)).top(px(0.0)).w(px(clip_w)).h(px(outer_h))
                                },
                            )
                            .child(left_row);

                        let right_row = build_row(cx, false, None).bind_base_style(
                            fallback_geom,
                            true,
                            |&(lx, _, lw, _, px_pad, py_pad, iw, ih), s| {
                                let outer_w = iw + 2.0 * px_pad;
                                let rx = (lx + lw - 0.4).clamp(0.0, outer_w);
                                s.left(px(px_pad - rx)).top(px(py_pad)).w(px(iw)).h(px(ih))
                            },
                        );
                        let right_exterior = div()
                            .absolute()
                            .pointer_events(PointerEvents::None)
                            .overflow_hidden()
                            .bind_base_style(
                                fallback_geom,
                                true,
                                |&(lx, _, lw, _, px_pad, py_pad, iw, ih), s| {
                                    let outer_w = iw + 2.0 * px_pad;
                                    let outer_h = ih + 2.0 * py_pad;
                                    let rx = (lx + lw - 0.4).clamp(0.0, outer_w);
                                    let rw = (outer_w - rx).max(0.0);
                                    s.left(px(rx)).top(px(0.0)).w(px(rw)).h(px(outer_h))
                                },
                            )
                            .child(right_row);

                        let mirror_clip_geom = cx
                            .derived(move |r| {
                                let (lx, ly, lw, lh, px_pad, py_pad, iw, ih) =
                                    *r.read(fallback_geom)?;
                                let inset = 0.55 * r.read(travel_val)?.clamp(0.0, 1.0);
                                let mx = lx + inset;
                                let my = ly + inset;
                                let mw = (lw - 2.0 * inset).max(0.0);
                                let mh = (lh - 2.0 * inset).max(0.0);
                                Ok((mx, my, mw, mh, px_pad, py_pad, iw, ih))
                            })
                            .expect("navigation bar mirror clip geometry");

                        let mirror_row = build_row(cx, true, Some(active_scale)).bind_base_style(
                            mirror_clip_geom,
                            true,
                            |&(mx, my, _, _, px_pad, py_pad, iw, ih), s| {
                                s.left(px(px_pad - mx))
                                    .top(px(py_pad - my))
                                    .w(px(iw))
                                    .h(px(ih))
                            },
                        );
                        let mirror_interior = div()
                            .absolute()
                            .pointer_events(PointerEvents::None)
                            .overflow_hidden()
                            .rounded(px(999.0))
                            .bind_base_style(
                                mirror_clip_geom,
                                true,
                                |&(mx, my, mw, mh, _, _, _, _), s| {
                                    s.left(px(mx)).top(px(my)).w(px(mw)).h(px(mh))
                                },
                            )
                            .child(mirror_row);

                        div()
                            .absolute()
                            .inset(px(0.0))
                            .pointer_events(PointerEvents::None)
                            .overflow_visible()
                            .child(left_exterior)
                            .child(right_exterior)
                            .child(mirror_interior)
                    }
                })
            }
        });

        let apply_chrome = |node: Div| {
            node.bind_base_style(container, true, |v, s| {
                s.rounded(v.radius)
                    .bg(Background::Fixed(v.bg.clone()))
                    .border(v.border_width)
                    .border_style(if v.border_width.get() > 0.0 {
                        BorderStyle::Solid
                    } else {
                        BorderStyle::None
                    })
                    .border_color(v.border_color)
            })
        };

        let mut root = if let Some(insets) = insets_sig {
            let total_height = cx
                .derived(move |r| {
                    let h = r.read(container)?.height.get();
                    let i = r.read(insets)?;
                    let bottom = i.safe_area.bottom.saturating_sub(i.consumed.bottom).get();
                    Ok(Length::from(px(h + bottom)))
                })
                .expect("navigation bar safe area height");
            let safe_wrapper = div()
                .w_full()
                .overflow_visible()
                .flex()
                .flex_col()
                .items_stretch()
                .h(Property::from_signal(total_height, |&h| h))
                .pb(Property::from_signal(insets, |i| {
                    AbsoluteLength::from(i.safe_area.bottom.saturating_sub(i.consumed.bottom))
                }))
                .pl(Property::from_signal(insets, |i| {
                    AbsoluteLength::from(i.safe_area.left.saturating_sub(i.consumed.left))
                }))
                .pr(Property::from_signal(insets, |i| {
                    AbsoluteLength::from(i.safe_area.right.saturating_sub(i.consumed.right))
                }));
            let safe_wrapper = crate::appearance::attach_surface_backdrop(
                safe_wrapper,
                container,
                |v| v.backdrop.as_ref(),
                cx,
            );
            apply_chrome(safe_wrapper.child(bar_row.h(Length::Auto).flex_1()))
        } else {
            apply_chrome(bar_row)
        };

        if let Some(decorator) = self.decorator {
            root = decorator(root, cx);
        }
        root.style().refine(&self.user_style);
        root
    }
}
