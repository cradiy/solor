//! Vertical [`NavigationRail`] widget styled through [`crate::WidgetTheme`].
use std::{rc::Rc, time::Duration};

use crate::{Interactive, Pressable};
use anyhow::Result;
use solor::{
    AnyElement, Context, Div, IntoElement, Length, ReadContext, Render, SharedString, Signal,
    Styled, Transition, TransitionProperty, div, px,
    semantics::Role,
    style::{Background, BorderStyle, Cursor, PointerEvents, Property, StyleRefinement},
    text,
};

use super::{interaction::LazyFeedback, shared::ActiveIndicatorMotion};
use crate::{
    appearance::{
        NavigationItemState, NavigationRailItemStyle, NavigationRailStyle, WidgetThemeRuntime,
        resolve_widget_theme,
    },
    icon::{IconContext, IconSource},
};

type ChangeCallback<T> = Rc<dyn Fn(&T, &mut Context<'_>) -> Result<()>>;
type NavRailStyleFn = Rc<dyn Fn(&mut NavigationRailStyle)>;
type NavRailItemStyleFn = Rc<dyn Fn(&mut NavigationRailItemStyle, NavigationItemState)>;
type NavRailItemStyleCxFn =
    Rc<dyn Fn(&mut NavigationRailItemStyle, NavigationItemState, &ReadContext<'_>) -> Result<()>>;
type NavRailDecoratorFn = Box<dyn FnOnce(Div, &mut Context<'_>) -> Div>;

/// A single destination entry inside a [`NavigationRail`].
#[derive(Clone)]
pub struct NavigationRailItem<T> {
    value: T,
    label: Property<SharedString>,
    icon: Option<IconSource>,
    disabled: bool,
}

impl<T> NavigationRailItem<T> {
    /// Creates a navigation rail destination with its selection `value` and visible `label`.
    pub fn new(value: T, label: impl Into<Property<SharedString>>) -> Self {
        Self {
            value,
            label: label.into(),
            icon: None,
            disabled: false,
        }
    }

    /// Adds a monochrome icon to this destination.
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

/// Vertical navigation rail adapting to the active [`crate::WidgetTheme`].
pub struct NavigationRail<T: Clone + PartialEq + 'static> {
    selected: Signal<T>,
    items: Vec<NavigationRailItem<T>>,
    header: Option<AnyElement>,
    on_change: Option<ChangeCallback<T>>,
    theme: Option<WidgetThemeRuntime>,
    user_style: StyleRefinement,
    style_override: Option<NavRailStyleFn>,
    item_override: Option<NavRailItemStyleFn>,
    item_cx_override: Option<NavRailItemStyleCxFn>,
    decorator: Option<NavRailDecoratorFn>,
}

impl<T: Clone + PartialEq + 'static> NavigationRail<T> {
    /// Creates a navigation rail bound to `selected`.
    pub fn new(
        selected: Signal<T>,
        items: impl IntoIterator<Item = NavigationRailItem<T>>,
    ) -> Self {
        Self {
            selected,
            items: items.into_iter().collect(),
            header: None,
            on_change: None,
            theme: None,
            user_style: StyleRefinement::default(),
            style_override: None,
            item_override: None,
            item_cx_override: None,
            decorator: None,
        }
    }

    /// Places a header element (such as an action button or FAB) above the destinations.
    pub fn header(mut self, header: impl IntoElement) -> Self {
        self.header = Some(header.into_element());
        self
    }

    /// Registers a callback invoked whenever the selected destination changes.
    pub fn on_change(mut self, f: impl Fn(&T, &mut Context<'_>) -> Result<()> + 'static) -> Self {
        self.on_change = Some(Rc::new(f));
        self
    }

    /// Binds this navigation rail to an explicit [`WidgetThemeRuntime`].
    pub fn theme(mut self, theme: WidgetThemeRuntime) -> Self {
        self.theme = Some(theme);
        self
    }

    /// Customizes the rail container's [`NavigationRailStyle`] in pure Rust.
    pub fn style_with(mut self, f: impl Fn(&mut NavigationRailStyle) + 'static) -> Self {
        self.style_override = Some(Rc::new(f));
        self
    }

    /// Customizes each destination item's [`NavigationRailItemStyle`].
    pub fn item_style_with(
        mut self,
        f: impl Fn(&mut NavigationRailItemStyle, NavigationItemState) + 'static,
    ) -> Self {
        self.item_override = Some(Rc::new(f));
        self
    }

    /// Customizes each destination item's [`NavigationRailItemStyle`] with reactive [`ReadContext`].
    pub fn item_style_with_cx(
        mut self,
        f: impl Fn(&mut NavigationRailItemStyle, NavigationItemState, &ReadContext<'_>) -> Result<()>
        + 'static,
    ) -> Self {
        self.item_cx_override = Some(Rc::new(f));
        self
    }

    /// Applies a structural or custom-paint decorator to the navigation rail's root [`Div`].
    pub fn decorate(mut self, f: impl FnOnce(Div, &mut Context<'_>) -> Div + 'static) -> Self {
        self.decorator = Some(Box::new(f));
        self
    }
}

impl<T: Clone + PartialEq + 'static> Styled for NavigationRail<T> {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.user_style
    }
}

impl<T: Clone + PartialEq + 'static> Render for NavigationRail<T> {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let theme_runtime = resolve_widget_theme(cx, self.theme);
        let style_override = self.style_override;
        let item_override = self.item_override;
        let item_cx_override = self.item_cx_override;

        let container = cx
            .derived(move |r| {
                let mut resolved = match theme_runtime {
                    Some(rt) => r.read(rt.state_signal())?.theme.navigation_rail_style(),
                    None => NavigationRailStyle::unstyled(),
                };
                if let Some(f) = &style_override {
                    f(&mut resolved);
                }
                Ok(resolved)
            })
            .expect("navigation rail container visual");

        let reduced_motion = theme_runtime
            .and_then(|rt| cx.read(rt.state_signal()).ok().map(|s| s.reduced_motion))
            .unwrap_or(false);
        let animate_sig = cx
            .derived(move |r| match theme_runtime {
                Some(rt) => Ok(!r.read(rt.state_signal())?.reduced_motion),
                None => Ok(true),
            })
            .expect("rail animate signal");
        let timing = if !reduced_motion {
            Transition::new(Duration::from_millis(160)).ease_out()
        } else {
            Transition::new(Duration::ZERO)
        };

        let mut rail = div()
            .flex()
            .flex_col()
            .items_stretch()
            .bind_base_style(container, true, |v, s| {
                s.w(v.width)
                    .p(v.padding)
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
            })
            .role(Role::Group);

        if let Some(header) = self.header {
            rail = rail.child(div().pb(px(8.0)).child(header));
        }

        for item in self.items {
            let hovered = cx.signal(false);
            let pressed = cx.signal(false);
            let focus_visible = cx.signal(false);
            let selected_sig = self.selected;
            let item_value = item.value.clone();
            let item_disabled = item.disabled;
            let is_selected = cx
                .derived(move |r| Ok(*r.read(selected_sig)? == item_value))
                .expect("rail item selected");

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
                                    state.theme.navigation_rail_item_style(st),
                                    state.reduced_motion,
                                )
                            }
                            None => (NavigationRailItemStyle::unstyled(st), false),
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
                .expect("rail item visual");

            let feedback = LazyFeedback::new(cx);
            let feedback_down = feedback.clone();

            let indicator_active = cx
                .derived(move |r| Ok(r.read(item_visual)?.indicator_active))
                .expect("rail indicator active");
            let indicator_motion = ActiveIndicatorMotion::new(cx, indicator_active, animate_sig);
            let indicator_pill = div()
                .absolute()
                .inset(px(0.0))
                .pointer_events(PointerEvents::None)
                .bind_base_style(item_visual, true, |v, s| {
                    s.rounded(v.radius)
                        .bg(Background::Fixed(v.indicator_bg.clone()))
                })
                .opacity(indicator_motion.opacity())
                .transform(indicator_motion.transform())
                .on_frame_when(indicator_motion.needs_frame(), {
                    let motion = indicator_motion.clone();
                    move |now, cx| motion.step(now, cx)
                });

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

            let label = item.label.clone();
            let mut row = div()
                .relative()
                .overflow_hidden()
                .flex()
                .flex_row()
                .items_center()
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
                        TransitionProperty::BorderRadius,
                    ],
                    timing,
                )
                .on_hover(move |entered, cx| cx.set(hovered, entered))
                .on_focus_visible(move |visible, cx| cx.set(focus_visible, visible))
                .on_pointer_down(move |event, cx| {
                    if event.is_primary_action() {
                        let spec = cx.read(item_visual)?.feedback;
                        feedback_down.begin(spec, Some(event.local_position()), cx)?;
                    }
                    Ok(())
                })
                .pressable(press)
                .child(indicator_pill);

            row = feedback.attach(
                row,
                item_visual,
                |v| v.feedback,
                move |cx| Ok(*cx.read(pressed)?),
                cx,
            );

            if let Some(icon) = item.icon {
                let icon_fg = cx
                    .derived(move |r| Ok(r.read(item_visual)?.fg))
                    .expect("rail icon fg");
                let icon_ctx = IconContext {
                    size: Property::from(Length::from(px(20.0))),
                    color: icon_fg,
                };
                row = row.child(icon.render(&icon_ctx, cx));
            }

            row = row.child(
                text(label)
                    .whitespace_nowrap()
                    .bind_base_style(item_visual, true, |v, s| {
                        s.text_size(v.font_size)
                            .font_weight(v.font_weight)
                            .text_color(v.fg)
                    })
                    .transition([TransitionProperty::TextColor], timing),
            );

            rail = rail.child(row);
        }

        if let Some(decorator) = self.decorator {
            rail = decorator(rail, cx);
        }
        rail.style().refine(&self.user_style);
        rail
    }
}
