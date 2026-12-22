//! Floating contextual [`FloatingToolbar`] widget styled through [`crate::WidgetTheme`].
use std::{rc::Rc, time::Duration};

use crate::{Interactive, Pressable};
use anyhow::Result;
use solor::{
    Context, Div, IntoElement, Length, ReadContext, Render, SharedString, Signal, Styled,
    Transition, TransitionProperty, div, px,
    semantics::Role,
    style::{Background, BorderStyle, Cursor, Property, StyleRefinement},
    text,
};

use super::interaction::LazyFeedback;
use crate::{
    appearance::{
        FloatingToolbarItemStyle, FloatingToolbarStyle, NavigationItemState, WidgetThemeRuntime,
        resolve_widget_theme,
    },
    icon::{IconContext, IconSource},
};

type ChangeCallback<T> = Rc<dyn Fn(&T, &mut Context<'_>) -> Result<()>>;
type ToolbarStyleFn = Rc<dyn Fn(&mut FloatingToolbarStyle)>;
type ToolbarItemStyleFn = Rc<dyn Fn(&mut FloatingToolbarItemStyle, NavigationItemState)>;
type ToolbarItemStyleCxFn =
    Rc<dyn Fn(&mut FloatingToolbarItemStyle, NavigationItemState, &ReadContext<'_>) -> Result<()>>;
type ToolbarDecoratorFn = Box<dyn FnOnce(Div, &mut Context<'_>) -> Div>;

/// A single action item inside a [`FloatingToolbar`].
#[derive(Clone)]
pub struct ToolbarItem<T> {
    value: T,
    label: Property<SharedString>,
    icon: Option<IconSource>,
    disabled: bool,
}

impl<T> ToolbarItem<T> {
    /// Creates a toolbar action with its selection `value` and accessible/visible `label`.
    pub fn new(value: T, label: impl Into<Property<SharedString>>) -> Self {
        Self {
            value,
            label: label.into(),
            icon: None,
            disabled: false,
        }
    }

    /// Adds a monochrome icon to this toolbar item.
    pub fn icon(mut self, icon: impl Into<IconSource>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Marks this toolbar item as disabled.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

/// Floating contextual toolbar adapting to the active [`crate::WidgetTheme`].
pub struct FloatingToolbar<T: Clone + PartialEq + 'static> {
    selected: Signal<T>,
    items: Vec<ToolbarItem<T>>,
    on_change: Option<ChangeCallback<T>>,
    theme: Option<WidgetThemeRuntime>,
    user_style: StyleRefinement,
    style_override: Option<ToolbarStyleFn>,
    item_override: Option<ToolbarItemStyleFn>,
    item_cx_override: Option<ToolbarItemStyleCxFn>,
    decorator: Option<ToolbarDecoratorFn>,
}

impl<T: Clone + PartialEq + 'static> FloatingToolbar<T> {
    /// Creates a floating toolbar bound to `selected`.
    pub fn new(selected: Signal<T>, items: impl IntoIterator<Item = ToolbarItem<T>>) -> Self {
        Self {
            selected,
            items: items.into_iter().collect(),
            on_change: None,
            theme: None,
            user_style: StyleRefinement::default(),
            style_override: None,
            item_override: None,
            item_cx_override: None,
            decorator: None,
        }
    }

    /// Registers a callback invoked when the active toolbar item changes.
    pub fn on_change(mut self, f: impl Fn(&T, &mut Context<'_>) -> Result<()> + 'static) -> Self {
        self.on_change = Some(Rc::new(f));
        self
    }

    /// Binds this toolbar to an explicit [`WidgetThemeRuntime`].
    pub fn theme(mut self, theme: WidgetThemeRuntime) -> Self {
        self.theme = Some(theme);
        self
    }

    /// Customizes the bar container's [`FloatingToolbarStyle`] in pure Rust.
    pub fn style_with(mut self, f: impl Fn(&mut FloatingToolbarStyle) + 'static) -> Self {
        self.style_override = Some(Rc::new(f));
        self
    }

    /// Customizes each toolbar item's [`FloatingToolbarItemStyle`].
    pub fn item_style_with(
        mut self,
        f: impl Fn(&mut FloatingToolbarItemStyle, NavigationItemState) + 'static,
    ) -> Self {
        self.item_override = Some(Rc::new(f));
        self
    }

    /// Customizes each toolbar item's [`FloatingToolbarItemStyle`] with reactive [`ReadContext`].
    pub fn item_style_with_cx(
        mut self,
        f: impl Fn(&mut FloatingToolbarItemStyle, NavigationItemState, &ReadContext<'_>) -> Result<()>
        + 'static,
    ) -> Self {
        self.item_cx_override = Some(Rc::new(f));
        self
    }

    /// Applies a structural or custom-paint decorator to the floating toolbar's root [`Div`].
    pub fn decorate(mut self, f: impl FnOnce(Div, &mut Context<'_>) -> Div + 'static) -> Self {
        self.decorator = Some(Box::new(f));
        self
    }
}

impl<T: Clone + PartialEq + 'static> Styled for FloatingToolbar<T> {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.user_style
    }
}

impl<T: Clone + PartialEq + 'static> Render for FloatingToolbar<T> {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let theme_runtime = resolve_widget_theme(cx, self.theme);
        let style_override = self.style_override;
        let item_override = self.item_override;
        let item_cx_override = self.item_cx_override;

        let bar_visual = cx
            .derived(move |r| {
                let mut resolved = match theme_runtime {
                    Some(rt) => r.read(rt.state_signal())?.theme.floating_toolbar_style(),
                    None => FloatingToolbarStyle::unstyled(),
                };
                if let Some(f) = &style_override {
                    f(&mut resolved);
                }
                Ok(resolved)
            })
            .expect("floating toolbar bar visual");

        let reduced_motion = theme_runtime
            .and_then(|rt| cx.read(rt.state_signal()).ok().map(|s| s.reduced_motion))
            .unwrap_or(false);
        let timing = if !reduced_motion {
            Transition::new(Duration::from_millis(160)).ease_out()
        } else {
            Transition::new(Duration::ZERO)
        };
        let shape_timing = if !reduced_motion {
            Transition::spring(1200.0, 0.85)
        } else {
            Transition::new(Duration::ZERO)
        };

        let mut bar = div()
            .flex()
            .flex_row()
            .items_center()
            .flex_shrink(0.0)
            .bind_base_style(bar_visual, true, |v, s| {
                s.p(v.padding)
                    .gap(v.gap)
                    .rounded(v.radius)
                    .bg(Background::Fixed(v.bg.clone()))
                    .border(v.border_width)
                    .border_style(if v.border_width.get() > 0.0 {
                        BorderStyle::Solid
                    } else {
                        BorderStyle::None
                    })
                    .border_color(v.border_color)
                    .shadow(Rc::clone(&v.shadows))
            })
            .role(Role::Group);
        bar = crate::appearance::attach_surface_backdrop(
            bar,
            bar_visual,
            |v| v.backdrop.as_ref(),
            cx,
        );

        for item in self.items {
            let hovered = cx.signal(false);
            let pressed = cx.signal(false);
            let focus_visible = cx.signal(false);
            let selected_sig = self.selected;
            let item_value = item.value.clone();
            let item_disabled = item.disabled;
            let is_selected = cx
                .derived(move |r| Ok(*r.read(selected_sig)? == item_value))
                .expect("toolbar item selected");

            let item_visual = cx
                .derived({
                    let item_override = item_override.clone();
                    let item_cx_override = item_cx_override.clone();
                    move |r| {
                        let st = NavigationItemState {
                            selected: *r.read(is_selected)?,
                            hovered: !item_disabled && *r.read(hovered)?,
                            pressed: !item_disabled && *r.read(pressed)?,
                            focused: !item_disabled && *r.read(focus_visible)?,
                            disabled: item_disabled,
                        };
                        let (mut resolved, reduced) = match theme_runtime {
                            Some(rt) => {
                                let state = r.read(rt.state_signal())?;
                                (
                                    state.theme.floating_toolbar_item_style(st),
                                    state.reduced_motion,
                                )
                            }
                            None => (FloatingToolbarItemStyle::unstyled(st), false),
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
                        Ok(resolved)
                    }
                })
                .expect("toolbar item visual");

            let feedback = LazyFeedback::new(cx);
            let feedback_down = feedback.clone();

            let on_change = self.on_change.clone();
            let click_value = item.value.clone();
            let press_behavior = Pressable::new(move |cx| {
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
            })
            .pressed_signal(pressed);

            let label = item.label.clone();
            let mut btn = div()
                .relative()
                .overflow_hidden()
                .flex()
                .flex_row()
                .items_center()
                .justify_center()
                .bind_base_style(item_visual, true, |v, s| {
                    s.h(v.height)
                        .px(v.padding_x)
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
                .transition(
                    [
                        TransitionProperty::BackgroundColor,
                        TransitionProperty::Padding,
                    ],
                    timing,
                )
                .transition([TransitionProperty::BorderRadius], shape_timing)
                .on_hover(move |entered, cx| cx.set(hovered, entered))
                .on_focus_visible(move |visible, cx| cx.set(focus_visible, visible))
                .on_pointer_down(move |event, cx| {
                    if event.is_primary_action() {
                        let spec = cx.read(item_visual)?.feedback;
                        feedback_down.begin(spec, Some(event.local_position()), cx)?;
                    }
                    Ok(())
                })
                .pressable(press_behavior);

            btn = feedback.attach(
                btn,
                item_visual,
                |v| v.feedback,
                move |cx| Ok(*cx.read(pressed)?),
                cx,
            );

            if let Some(icon) = item.icon {
                let icon_fg = cx
                    .derived(move |r| Ok(r.read(item_visual)?.fg))
                    .expect("toolbar icon fg");
                let icon_ctx = IconContext {
                    size: Property::from(Length::from(px(18.0))),
                    color: icon_fg,
                };
                btn = btn.child(icon.render(&icon_ctx, cx));
            } else {
                btn = btn.child(
                    text(label)
                        .whitespace_nowrap()
                        .bind_base_style(item_visual, true, |v, s| {
                            s.text_size(v.font_size)
                                .font_weight(v.font_weight)
                                .text_color(v.fg)
                        })
                        .transition([TransitionProperty::TextColor], timing),
                );
            }

            bar = bar.child(btn);
        }

        if let Some(decorator) = self.decorator {
            bar = decorator(bar, cx);
        }
        bar.style().refine(&self.user_style);
        bar
    }
}
