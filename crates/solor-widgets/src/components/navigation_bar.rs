//! Horizontal [`NavigationBar`] widget styled through [`crate::WidgetTheme`].
//!
//! Renders top-level destinations in a horizontal bar. When `indicator_width` and `indicator_height`
//! are positive, wraps each icon/glyph in an indicator pill above the label; otherwise highlights
//! the destination item container as a whole.
use std::{rc::Rc, time::Duration};

use crate::{Interactive, Pressable};
use anyhow::Result;
use solor::{
    AbsoluteLength, Context, Div, Fill, IntoElement, Length, ReadContext, Render, Rgba,
    SharedString, Signal, Styled, Transition, TransitionProperty, div,
    platform::WindowInsets,
    px,
    semantics::Role,
    style::{Background, BorderStyle, Cursor, PointerEvents, Property, StyleRefinement},
    text,
};

use super::{interaction::LazyFeedback, shared::ActiveIndicatorMotion};
use crate::{
    appearance::{
        NavigationBarItemStyle, NavigationBarStyle, NavigationItemState, WidgetThemeRuntime,
        resolve_widget_theme,
    },
    icon::{IconContext, IconSource},
    theme::resolve_window_insets,
};

type ChangeCallback<T> = Rc<dyn Fn(&T, &mut Context<'_>) -> Result<()>>;
type NavBarStyleFn = Rc<dyn Fn(&mut NavigationBarStyle)>;
type NavBarItemStyleFn = Rc<dyn Fn(&mut NavigationBarItemStyle, NavigationItemState)>;
type NavBarItemStyleCxFn =
    Rc<dyn Fn(&mut NavigationBarItemStyle, NavigationItemState, &ReadContext<'_>) -> Result<()>>;
type NavBarDecoratorFn = Box<dyn FnOnce(Div, &mut Context<'_>) -> Div>;

/// A single destination entry inside a [`NavigationBar`].
#[derive(Clone)]
pub struct NavigationBarItem<T> {
    value: T,
    label: SharedString,
    glyph: Option<SharedString>,
    icon: Option<IconSource>,
    disabled: bool,
}

impl<T> NavigationBarItem<T> {
    /// Creates a navigation bar destination with its selection `value` and visible `label`.
    pub fn new(value: T, label: impl Into<SharedString>) -> Self {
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
        let timing = if !reduced_motion {
            Transition::new(Duration::from_millis(160)).ease_out()
        } else {
            Transition::new(Duration::ZERO)
        };

        let mut bar_row = div()
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .bind_base_style(container, true, |v, s| {
                s.h(v.height).px(v.padding_x).gap(v.gap)
            })
            .role(Role::Group);

        for item in self.items {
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
                        Ok(resolved)
                    }
                })
                .expect("bar item visual");

            let feedback = LazyFeedback::new(cx);

            let on_change = self.on_change.clone();
            let click_value = item.value.clone();
            let press = Pressable::new(move |cx| {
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
                    s.w(if v.indicator_width.get() > 0.0 {
                        v.indicator_width
                    } else {
                        px(20.0)
                    })
                    .h(if v.indicator_height.get() > 0.0 {
                        v.indicator_height
                    } else {
                        px(20.0)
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
                    size: Property::from(Length::from(px(20.0))),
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
                .on_pointer_down(move |event, cx| {
                    if event.is_primary_action() {
                        let spec = cx.read(item_visual)?.feedback;
                        feedback.begin(spec, None, cx)?;
                    }
                    Ok(())
                })
                .pressable(press)
                .child(indicator)
                .child(
                    text(label)
                        .whitespace_nowrap()
                        .bind_base_style(item_visual, true, |v, s| {
                            s.text_size(v.font_size)
                                .font_weight(v.font_weight)
                                .text_color(v.fg)
                        })
                        .transition([TransitionProperty::TextColor], timing),
                );

            bar_row = bar_row.child(btn);
        }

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
            apply_chrome(
                div()
                    .w_full()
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
                    }))
                    .child(bar_row.h(Length::Auto).flex_1()),
            )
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
