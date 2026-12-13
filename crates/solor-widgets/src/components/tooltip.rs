//! Delayed hover and keyboard-focus hint bubble ([`Tooltip`]) anchored via viewport overlay.
use std::{cell::RefCell, rc::Rc, time::Duration};

use anyhow::Result;
use solor::{
    AnchorHandle, AnchorOptions, AnyElement, Context, Div, IntoElement, Overlay, OverlayAlignment,
    OverlayPlacement, ParentElement, Pixels, ReadContext, SharedString, Signal, Styled, TaskHandle,
    component, div,
    keyboard::{Key, NamedKey},
    layout::Origin,
    px,
    semantics::Role,
    sleep,
    style::{Background, BorderStyle, Corners, Property, StyleRefinement},
    text,
};

use super::shared::{EntranceMotion, ShortcutHint};
use crate::appearance::{TooltipSpec, TooltipStyle, WidgetThemeRuntime, resolve_widget_theme};

type TooltipStyleFn = Rc<dyn Fn(&mut TooltipStyle)>;
type TooltipStyleCxFn = Rc<dyn Fn(&mut TooltipStyle, &ReadContext<'_>) -> Result<()>>;
type TooltipDecoratorFn = Rc<dyn Fn(Div, &mut Context<'_>) -> Div>;

/// Preferred side of the target element on which a [`Tooltip`] opens.
///
/// The overlay may flip to the opposite side if viewport space is constrained.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TooltipSide {
    /// Above the wrapped target.
    #[default]
    Top,
    /// Below the wrapped target.
    Bottom,
    /// To the left of the wrapped target.
    Left,
    /// To the right of the wrapped target.
    Right,
}

impl TooltipSide {
    fn to_overlay_placement(self) -> OverlayPlacement {
        match self {
            Self::Top => OverlayPlacement::Above,
            Self::Bottom => OverlayPlacement::Below,
            Self::Left => OverlayPlacement::Left,
            Self::Right => OverlayPlacement::Right,
        }
    }
}

/// Handle for observing or imperatively dismissing a mounted [`Tooltip`].
#[derive(Clone)]
pub struct TooltipHandle {
    visible: Signal<bool>,
    state: Rc<RefCell<Option<Rc<RefCell<TooltipState>>>>>,
}

impl TooltipHandle {
    /// Creates a detached handle bound when passed to [`Tooltip::handle`].
    pub fn new(cx: &mut Context<'_>) -> Self {
        Self {
            visible: cx.signal(false),
            state: Rc::new(RefCell::new(None)),
        }
    }

    /// Returns whether the tooltip bubble is currently visible.
    pub fn is_visible(&self, r: &ReadContext<'_>) -> Result<bool> {
        Ok(*r.read(self.visible)?)
    }

    /// Returns the reactive visibility signal for observing tooltip state outside [`ReadContext`].
    pub fn visible_signal(&self) -> Signal<bool> {
        self.visible
    }

    /// Dismisses the tooltip immediately and suppresses re-opening until hover/focus leaves.
    pub fn dismiss(&self, cx: &mut Context<'_>) -> Result<()> {
        if let Some(state) = self.state.borrow().as_ref().cloned() {
            TooltipState::dismiss(&state, cx)?;
        } else {
            cx.set(self.visible, false)?;
        }
        Ok(())
    }
}

struct TooltipState {
    visible: Signal<bool>,
    hovered: bool,
    popup_hovered: bool,
    focused: bool,
    dismissed: bool,
    pending: Option<bool>,
    timer_gen: u64,
    timer_task: Option<TaskHandle>,
    show_delay: Duration,
    hide_delay: Duration,
    text: Property<SharedString>,
    disabled: Property<bool>,
}

impl TooltipState {
    fn cancel(&mut self) {
        self.timer_gen = self.timer_gen.wrapping_add(1);
        self.pending = None;
        if let Some(task) = self.timer_task.take() {
            task.cancel();
        }
    }

    fn dismiss(state: &Rc<RefCell<Self>>, cx: &mut Context<'_>) -> Result<()> {
        let visible_sig = {
            let mut inner = state.borrow_mut();
            inner.dismissed = true;
            inner.popup_hovered = false;
            inner.cancel();
            inner.visible
        };
        if *cx.read(visible_sig)? {
            cx.set(visible_sig, false)?;
        }
        Ok(())
    }

    fn sync(state: &Rc<RefCell<Self>>, cx: &mut Context<'_>) -> Result<()> {
        let (text_prop, disabled_prop, visible_sig) = {
            let inner = state.borrow();
            (inner.text.clone(), inner.disabled.clone(), inner.visible)
        };
        let disabled = disabled_prop.read_in(cx)?;
        let empty = text_prop.read_in(cx)?.is_empty();
        let currently_visible = *cx.read(visible_sig)?;

        enum Transition {
            None,
            Immediate(bool),
            Delayed {
                wanted: bool,
                delay: Duration,
                generation: u64,
            },
        }

        let action = {
            let mut inner = state.borrow_mut();
            let interested = inner.hovered || inner.popup_hovered || inner.focused;
            if !interested {
                inner.dismissed = false;
            }
            let wanted = interested && !inner.dismissed && !disabled && !empty;
            if wanted == currently_visible {
                inner.cancel();
                Transition::None
            } else if inner.pending == Some(wanted) && !(wanted && inner.focused) {
                Transition::None
            } else {
                inner.cancel();
                let delay = if wanted && !inner.focused {
                    inner.show_delay
                } else if !wanted && !disabled && !empty {
                    inner.hide_delay
                } else {
                    Duration::ZERO
                };
                if delay.is_zero() {
                    if !wanted {
                        inner.popup_hovered = false;
                    }
                    Transition::Immediate(wanted)
                } else {
                    inner.pending = Some(wanted);
                    let generation = inner.timer_gen;
                    Transition::Delayed {
                        wanted,
                        delay,
                        generation,
                    }
                }
            }
        };

        match action {
            Transition::None => {}
            Transition::Immediate(next) => {
                cx.set(visible_sig, next)?;
            }
            Transition::Delayed {
                wanted,
                delay,
                generation,
            } => {
                let weak = Rc::downgrade(state);
                let task = cx.spawn(move |async_cx| async move {
                    sleep(delay).await?;
                    let Some(strong) = weak.upgrade() else {
                        return Ok(());
                    };
                    let should_apply = {
                        let mut inner = strong.borrow_mut();
                        if inner.timer_gen != generation {
                            false
                        } else {
                            inner.pending = None;
                            inner.timer_task = None;
                            if !wanted {
                                inner.popup_hovered = false;
                            }
                            true
                        }
                    };
                    if should_apply && async_cx.read(visible_sig, |&v| v)? != wanted {
                        async_cx.set(visible_sig, wanted)?;
                    }
                    Ok(())
                });
                let mut inner = state.borrow_mut();
                if inner.timer_gen == generation && inner.pending == Some(wanted) {
                    inner.timer_task = Some(task);
                } else {
                    task.cancel();
                }
            }
        }

        Ok(())
    }
}

#[derive(Clone, PartialEq)]
struct TooltipVisual {
    style: TooltipStyle,
    animations_enabled: bool,
}

/// Hover and keyboard-focus hint bubble wrapping an existing UI element.
pub struct Tooltip {
    target: AnyElement,
    text: Property<SharedString>,
    shortcut: Option<ShortcutHint>,
    side: TooltipSide,
    gap: Pixels,
    max_width: Pixels,
    show_delay: Duration,
    hide_delay: Duration,
    transition_duration: Duration,
    disabled: Property<bool>,
    handle: Option<TooltipHandle>,
    variant: Option<String>,
    theme: Option<WidgetThemeRuntime>,
    user_style: StyleRefinement,
    style_override: Option<TooltipStyleFn>,
    style_cx_override: Option<TooltipStyleCxFn>,
    decorator: Option<TooltipDecoratorFn>,
}

impl Tooltip {
    /// Creates a tooltip displaying `text` when `target` is hovered or receives keyboard focus.
    pub fn new(text: impl Into<Property<SharedString>>, target: impl IntoElement) -> Self {
        Self {
            target: target.into_element(),
            text: text.into(),
            shortcut: None,
            side: TooltipSide::Top,
            gap: px(8.0),
            max_width: px(300.0),
            show_delay: Duration::from_millis(500),
            hide_delay: Duration::from_millis(120),
            transition_duration: Duration::from_millis(120),
            disabled: false.into(),
            handle: None,
            variant: None,
            theme: None,
            user_style: StyleRefinement::default(),
            style_override: None,
            style_cx_override: None,
            decorator: None,
        }
    }

    /// Appends an optional trailing shortcut hint (such as `"Ctrl+S"` or `Key::S.with(Modifier::Secondary)`).
    pub fn shortcut(mut self, shortcut: impl Into<ShortcutHint>) -> Self {
        self.shortcut = Some(shortcut.into());
        self
    }

    /// Sets the preferred side of the target on which the tooltip bubble appears.
    pub fn side(mut self, side: TooltipSide) -> Self {
        self.side = side;
        self
    }

    /// Sets spacing between the target element and the tooltip bubble (`0px` minimum).
    pub fn gap(mut self, gap: Pixels) -> Self {
        self.gap = gap.max(px(0.0));
        self
    }

    /// Sets the maximum width of the tooltip bubble (`1px` minimum, defaults to `300px`).
    pub fn max_width(mut self, width: Pixels) -> Self {
        self.max_width = width.max(px(1.0));
        self
    }

    /// Sets the pointer hover delay before showing (`500ms` by default).
    pub fn show_delay(mut self, delay: Duration) -> Self {
        self.show_delay = delay;
        self
    }

    /// Sets the delay before hiding when pointer leaves (`120ms` by default).
    pub fn hide_delay(mut self, delay: Duration) -> Self {
        self.hide_delay = delay;
        self
    }

    /// Sets the opacity fade-in duration (`120ms` by default; `Duration::ZERO` disables).
    pub fn transition_duration(mut self, duration: Duration) -> Self {
        self.transition_duration = duration;
        self
    }

    /// Suppresses the tooltip hint without disabling the wrapped target control.
    pub fn disabled(mut self, disabled: impl Into<Property<bool>>) -> Self {
        self.disabled = disabled.into();
        self
    }

    /// Attaches a [`TooltipHandle`] to inspect visibility or dismiss the tooltip imperatively.
    pub fn handle(mut self, handle: TooltipHandle) -> Self {
        self.handle = Some(handle);
        self
    }

    /// Selects a named variant.
    pub fn variant(mut self, variant: impl Into<String>) -> Self {
        self.variant = Some(variant.into());
        self
    }

    /// Overrides the [`WidgetThemeRuntime`] used to resolve this tooltip's styles.
    pub fn theme(mut self, theme: WidgetThemeRuntime) -> Self {
        self.theme = Some(theme);
        self
    }

    /// Customizes the resolved [`TooltipStyle`] in pure Rust.
    pub fn style_with(mut self, f: impl Fn(&mut TooltipStyle) + 'static) -> Self {
        self.style_override = Some(Rc::new(f));
        self
    }

    /// Customizes the resolved [`TooltipStyle`] with reactive [`ReadContext`] access.
    pub fn style_with_cx(
        mut self,
        f: impl Fn(&mut TooltipStyle, &ReadContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.style_cx_override = Some(Rc::new(f));
        self
    }

    /// Applies a structural or custom-paint decorator to the tooltip bubble [`Div`].
    pub fn decorate(mut self, f: impl Fn(Div, &mut Context<'_>) -> Div + 'static) -> Self {
        self.decorator = Some(Rc::new(f));
        self
    }
}

impl Styled for Tooltip {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.user_style
    }
}

impl IntoElement for Tooltip {
    fn into_element(self) -> AnyElement {
        component(move |cx| {
            let theme_runtime = resolve_widget_theme(cx, self.theme);
            let variant: Option<Rc<str>> = self.variant.map(Rc::from);
            let style_override = self.style_override;
            let style_cx_override = self.style_cx_override;
            let decorator = self.decorator;
            let user_style = Rc::new(self.user_style);

            let handle = self.handle.unwrap_or_else(|| TooltipHandle::new(cx));
            let visible_sig = handle.visible;
            let state = Rc::new(RefCell::new(TooltipState {
                visible: visible_sig,
                hovered: false,
                popup_hovered: false,
                focused: false,
                dismissed: false,
                pending: None,
                timer_gen: 0,
                timer_task: None,
                show_delay: self.show_delay,
                hide_delay: self.hide_delay,
                text: self.text.clone(),
                disabled: self.disabled.clone(),
            }));
            *handle.state.borrow_mut() = Some(Rc::clone(&state));

            let overlay_open = cx
                .derived({
                    let text_prop = self.text.clone();
                    let disabled_prop = self.disabled.clone();
                    move |r| {
                        let visible = *r.read(visible_sig)?;
                        let disabled = r.read_prop(&disabled_prop)?;
                        let empty = r.read_prop(&text_prop)?.is_empty();
                        Ok(visible && !disabled && !empty)
                    }
                })
                .expect("tooltip overlay open");

            let anchor = AnchorHandle::new();
            let max_width = self.max_width;
            let transition_duration = self.transition_duration;
            let text_prop = self.text;
            let shortcut_hint = self.shortcut;

            let popup_overlay = Overlay::new(Property::from_signal(overlay_open, |&open| open), {
                let state = Rc::clone(&state);
                move || {
                    let state = Rc::clone(&state);
                    let variant = variant.clone();
                    let style_override = style_override.clone();
                    let style_cx_override = style_cx_override.clone();
                    let decorator = decorator.clone();
                    let user_style = Rc::clone(&user_style);
                    let text_prop = text_prop.clone();
                    let shortcut_prop = shortcut_hint.as_ref().map(ShortcutHint::to_property);

                    component(move |cx| {
                        let visual = cx
                            .derived(move |r| {
                                let spec = TooltipSpec {
                                    variant: variant.as_deref(),
                                };
                                let (mut resolved, reduced) = match theme_runtime {
                                    Some(rt) => {
                                        let st = r.read(rt.state_signal())?;
                                        (st.theme.tooltip_style(spec), st.reduced_motion)
                                    }
                                    None => (TooltipStyle::unstyled(spec), false),
                                };
                                if let Some(f) = &style_override {
                                    f(&mut resolved);
                                }
                                if let Some(f) = &style_cx_override {
                                    f(&mut resolved, r)?;
                                }
                                Ok(TooltipVisual {
                                    style: resolved,
                                    animations_enabled: !reduced,
                                })
                            })
                            .expect("tooltip visual");

                        let initial = cx.read(visual).expect("tooltip visual");
                        let has_backdrop = initial.style.backdrop.is_some();
                        let entrance = EntranceMotion::new(
                            cx,
                            initial.animations_enabled,
                            transition_duration,
                        );
                        let fade = entrance.progress();

                        let effective_opacity = cx
                            .derived(move |r| {
                                let base_opacity = r.read(visual)?.style.opacity;
                                let fade_t = *r.read(fade)?;
                                Ok((base_opacity * fade_t).clamp(0.0, 1.0))
                            })
                            .expect("tooltip effective opacity");

                        let mut label_el =
                            text(text_prop.clone()).bind_base_style(visual, true, |v, s| {
                                s.text_color(v.style.text_color)
                                    .text_size(v.style.font_size)
                                    .font_weight(v.style.font_weight)
                            });
                        label_el.style().refine_text(&user_style);

                        let mut bubble = div()
                            .role(Role::Tooltip)
                            .label(text_prop)
                            .flex()
                            .flex_row()
                            .items_center()
                            .max_w(max_width)
                            .bind_base_style(visual, true, move |v, s| {
                                let st = &v.style;
                                let s = s
                                    .pt(st.padding.top)
                                    .pr(st.padding.right)
                                    .pb(st.padding.bottom)
                                    .pl(st.padding.left)
                                    .gap(st.gap)
                                    .rounded(st.radius)
                                    .bg(Background::Fixed(st.bg.clone()))
                                    .border(st.border_width)
                                    .border_style(if st.border_width.get() > 0.0 {
                                        st.border_style
                                    } else {
                                        BorderStyle::None
                                    })
                                    .border_color(st.border_color);
                                if !has_backdrop {
                                    s.shadow(Rc::clone(&st.shadows))
                                } else {
                                    s
                                }
                            })
                            .on_frame_when(entrance.active(), {
                                let entrance = entrance.clone();
                                move |now, cx| entrance.step(now, cx)
                            })
                            .on_hover({
                                let state = Rc::clone(&state);
                                move |entered, cx| {
                                    state.borrow_mut().popup_hovered = entered;
                                    TooltipState::sync(&state, cx)
                                }
                            });

                        if has_backdrop {
                            bubble = bubble.paint(move |paint_cx| {
                                let v = paint_cx.read(visual)?;
                                let fade_t = *paint_cx.read(effective_opacity)?;
                                let pad = v.style.padding;
                                let box_origin = Origin {
                                    x: px(-pad.left.get()),
                                    y: px(-pad.top.get()),
                                };
                                let box_size = solor::layout::Size {
                                    width: px(paint_cx.size.width.get()
                                        + pad.left.get()
                                        + pad.right.get()),
                                    height: px(paint_cx.size.height.get()
                                        + pad.top.get()
                                        + pad.bottom.get()),
                                };
                                let radii = Corners::all(v.style.radius);
                                if fade_t > 0.01 {
                                    for shadow in v.style.shadows.iter().filter(|s| !s.inset) {
                                        let mut s = *shadow;
                                        s.color.alpha =
                                            (f32::from(s.color.alpha) * fade_t).round() as u8;
                                        if s.color.alpha > 0 {
                                            paint_cx
                                                .paint_shadow(box_origin, box_size, radii, s)?;
                                        }
                                    }
                                }
                                if let Some(backdrop) = &v.style.backdrop {
                                    backdrop.paint_in_transformed(
                                        paint_cx, box_origin, box_size, 1.0, 1.0, None, fade_t,
                                    )?;
                                }
                                Ok(())
                            });
                            bubble = bubble.child(
                                div()
                                    .min_w(px(0.0))
                                    .flex_shrink(1.0)
                                    .opacity(Property::from_signal(effective_opacity, |&o| o))
                                    .child(label_el),
                            );
                        } else {
                            bubble = bubble
                                .opacity(Property::from_signal(effective_opacity, |&o| o))
                                .child(div().min_w(px(0.0)).flex_shrink(1.0).child(label_el));
                        }

                        if let Some(shortcut_prop) = shortcut_prop {
                            let has_shortcut = cx
                                .derived({
                                    let shortcut_prop = shortcut_prop.clone();
                                    move |r| Ok(!r.read_prop(&shortcut_prop)?.is_empty())
                                })
                                .expect("tooltip has shortcut");
                            bubble = bubble.child_when(has_shortcut, move || {
                                let mut shortcut_wrap = div().flex_shrink(0.0).child(
                                    text(shortcut_prop.clone())
                                        .whitespace_nowrap()
                                        .bind_base_style(visual, true, |v, s| {
                                            let st = &v.style;
                                            s.text_color(st.shortcut_color)
                                                .text_size(st.shortcut_font_size)
                                                .font_weight(st.shortcut_font_weight)
                                        }),
                                );
                                if has_backdrop {
                                    shortcut_wrap = shortcut_wrap
                                        .opacity(Property::from_signal(effective_opacity, |&o| o));
                                }
                                shortcut_wrap
                            });
                        }

                        if let Some(decorator) = decorator {
                            bubble = decorator(bubble, cx);
                        }
                        bubble.style().refine(&user_style);
                        bubble
                    })
                }
            })
            .anchored(
                anchor,
                AnchorOptions::new()
                    .placement(self.side.to_overlay_placement())
                    .alignment(OverlayAlignment::Center)
                    .gap(self.gap)
                    .viewport_padding(px(8.0))
                    .flip(true)
                    .clamp(true),
            )
            .modal(false)
            .restore_focus(false)
            .dismiss_on_escape(true)
            .dismiss_on_outside_pointer(true)
            .consume_outside_pointer(false)
            .on_dismiss({
                let state = Rc::clone(&state);
                move |cx| TooltipState::dismiss(&state, cx)
            });

            let hover_state = Rc::clone(&state);
            let focus_state = Rc::clone(&state);
            let down_state = Rc::clone(&state);
            let key_state = Rc::clone(&state);

            div()
                .relative()
                .flex()
                .items_center()
                .flex_shrink(0.0)
                .track_anchor(anchor)
                .on_hover(move |entered, cx| {
                    hover_state.borrow_mut().hovered = entered;
                    TooltipState::sync(&hover_state, cx)
                })
                .on_focus_within_visible(move |focused, cx| {
                    focus_state.borrow_mut().focused = focused;
                    TooltipState::sync(&focus_state, cx)
                })
                .on_pointer_down(move |_, cx| TooltipState::dismiss(&down_state, cx))
                .on_key_down(move |event, cx| {
                    if !event.repeat && matches!(event.key, Key::Named(NamedKey::Escape)) {
                        let has_pending_or_visible = {
                            let inner = key_state.borrow();
                            inner.pending.is_some() || *cx.read(inner.visible)?
                        };
                        if has_pending_or_visible {
                            TooltipState::dismiss(&key_state, cx)?;
                            cx.prevent_default();
                        }
                    }
                    Ok(())
                })
                .child(self.target)
                .overlay(popup_overlay)
        })
        .into_element()
    }
}
