//! Top [`AppBar`] widget styled through [`crate::WidgetTheme`].
//!
//! Provides a horizontal header bar with optional leading navigation slot, left- or center-aligned
//! title, trailing action slots, and reactive `scrolled` surface elevation state.
use std::{rc::Rc, time::Duration};

use anyhow::Result;
use solor::{
    AbsoluteLength, AnyElement, Context, Div, IntoElement, Length, ReadContext, Render,
    SharedString, Signal, Styled, Transition, TransitionProperty, div,
    platform::WindowInsets,
    px,
    style::{Background, BorderStyle, Property, StyleRefinement},
    text,
};

use crate::appearance::{
    AppBarSpec, AppBarState, AppBarStyle, WidgetThemeRuntime, resolve_widget_theme,
    resolve_window_insets,
};

type AppBarStyleFn = Rc<dyn Fn(&mut AppBarStyle, AppBarState)>;
type AppBarStyleCxFn = Rc<dyn Fn(&mut AppBarStyle, AppBarState, &ReadContext<'_>) -> Result<()>>;
type AppBarDecoratorFn =
    Box<dyn FnOnce(Div, Signal<AppBarState>, Signal<AppBarStyle>, &mut Context<'_>) -> Div>;

/// Top application bar adapting to the active [`crate::WidgetTheme`].
pub struct AppBar {
    title: Property<SharedString>,
    center_title: bool,
    scrolled: Property<bool>,
    leading: Option<AnyElement>,
    actions: Vec<AnyElement>,
    variant: Option<String>,
    theme: Option<WidgetThemeRuntime>,
    safe_area: bool,
    insets: Option<Signal<WindowInsets>>,
    user_style: StyleRefinement,
    style_override: Option<AppBarStyleFn>,
    style_cx_override: Option<AppBarStyleCxFn>,
    decorator: Option<AppBarDecoratorFn>,
}

impl AppBar {
    /// Creates a top app bar displaying `title`.
    pub fn new(title: impl Into<Property<SharedString>>) -> Self {
        Self {
            title: title.into(),
            center_title: false,
            scrolled: Property::from(false),
            leading: None,
            actions: Vec::new(),
            variant: None,
            theme: None,
            safe_area: false,
            insets: None,
            user_style: StyleRefinement::default(),
            style_override: None,
            style_cx_override: None,
            decorator: None,
        }
    }

    /// Centers the title horizontally when `true`.
    pub fn center_title(mut self, center: bool) -> Self {
        self.center_title = center;
        self
    }

    /// Toggles the scrolled elevated state reactively.
    pub fn scrolled(mut self, scrolled: impl Into<Property<bool>>) -> Self {
        self.scrolled = scrolled.into();
        self
    }

    /// Sets an optional leading navigation element (e.g. menu or back button).
    pub fn leading(mut self, element: impl IntoElement) -> Self {
        self.leading = Some(element.into_element());
        self
    }

    /// Appends a trailing action element on the right side of the bar.
    pub fn action(mut self, element: impl IntoElement) -> Self {
        self.actions.push(element.into_element());
        self
    }

    /// Selects a named variant.
    pub fn variant(mut self, variant: impl Into<String>) -> Self {
        self.variant = Some(variant.into());
        self
    }

    /// Binds this app bar to an explicit [`WidgetThemeRuntime`].
    pub fn theme(mut self, theme: WidgetThemeRuntime) -> Self {
        self.theme = Some(theme);
        self
    }

    /// Pads top and horizontal safe-area insets from [`crate::provide_window_insets`] so the bar's
    /// surface extends behind status bars and display cutouts (`false` by default).
    pub fn safe_area(mut self, enabled: bool) -> Self {
        self.safe_area = enabled;
        self
    }

    /// Binds an explicit [`WindowInsets`] signal and enables top/horizontal safe-area padding.
    pub fn insets(mut self, insets: Signal<WindowInsets>) -> Self {
        self.safe_area = true;
        self.insets = Some(insets);
        self
    }

    /// Customizes the resolved [`AppBarStyle`] based on live [`AppBarState`].
    pub fn style_with(mut self, f: impl Fn(&mut AppBarStyle, AppBarState) + 'static) -> Self {
        self.style_override = Some(Rc::new(f));
        self
    }

    /// Customizes the resolved [`AppBarStyle`] with reactive [`ReadContext`] access.
    pub fn style_with_cx(
        mut self,
        f: impl Fn(&mut AppBarStyle, AppBarState, &ReadContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.style_cx_override = Some(Rc::new(f));
        self
    }

    /// Applies a structural or custom-paint decorator to the app bar's root [`Div`].
    pub fn decorate(
        mut self,
        f: impl FnOnce(Div, Signal<AppBarState>, Signal<AppBarStyle>, &mut Context<'_>) -> Div + 'static,
    ) -> Self {
        self.decorator = Some(Box::new(f));
        self
    }
}

impl Styled for AppBar {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.user_style
    }
}

impl Render for AppBar {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let theme_runtime = resolve_widget_theme(cx, self.theme);
        let insets_sig = self
            .safe_area
            .then(|| resolve_window_insets(cx, self.insets));
        let scrolled_prop = self.scrolled;
        let variant = self.variant;
        let custom_style = self.style_override;
        let custom_style_cx = self.style_cx_override;

        let state_sig = cx
            .derived(move |r| {
                Ok(AppBarState {
                    scrolled: r.read_prop(&scrolled_prop)?,
                })
            })
            .expect("app bar state");

        let visual = cx
            .derived(move |r| {
                let st = *r.read(state_sig)?;
                let spec = AppBarSpec {
                    variant: variant.as_deref(),
                };
                let mut resolved = match theme_runtime {
                    Some(rt) => r.read(rt.state_signal())?.theme.app_bar_style(spec, st),
                    None => AppBarStyle::unstyled(spec, st),
                };
                if let Some(f) = &custom_style {
                    f(&mut resolved, st);
                }
                if let Some(f) = &custom_style_cx {
                    f(&mut resolved, st, r)?;
                }
                Ok(resolved)
            })
            .expect("app bar visual");

        let reduced_motion = theme_runtime
            .and_then(|rt| cx.read(rt.state_signal()).ok().map(|s| s.reduced_motion))
            .unwrap_or(false);
        let timing = if !reduced_motion {
            Transition::new(Duration::from_millis(160)).ease_out()
        } else {
            Transition::new(Duration::ZERO)
        };

        let mut bar_row =
            div()
                .flex()
                .flex_row()
                .items_center()
                .bind_base_style(visual, true, |v, s| {
                    s.h(v.height).px(v.padding_x).gap(v.gap)
                });
        if insets_sig.is_none() {
            bar_row = crate::appearance::attach_surface_backdrop(
                bar_row,
                visual,
                |v| v.backdrop.as_ref(),
                cx,
            );
        }

        if let Some(leading) = self.leading {
            bar_row = bar_row.child(leading);
        }

        let mut title_slot = div()
            .flex()
            .flex_row()
            .flex_1()
            .min_w(px(0.0))
            .items_center();
        if self.center_title {
            title_slot = title_slot.justify_center();
        }
        let mut title_el =
            text(self.title)
                .whitespace_nowrap()
                .bind_base_style(visual, true, |v, s| {
                    s.text_color(v.title_color)
                        .text_size(v.title_size)
                        .font_weight(v.title_weight)
                });
        title_el.style().refine_text(&self.user_style);
        title_slot = title_slot.child(title_el);
        bar_row = bar_row.child(title_slot);

        if !self.actions.is_empty() {
            let mut actions_row = div().flex().flex_row().items_center().gap(px(6.0));
            for action in self.actions {
                actions_row = actions_row.child(action);
            }
            bar_row = bar_row.child(actions_row);
        }

        let apply_chrome = |node: Div| {
            node.bind_base_style(visual, true, |v, s| {
                s.rounded(v.radius)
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
            .text_color(Property::from_signal(visual, |v| v.fg))
            .transition(
                [
                    TransitionProperty::BackgroundColor,
                    TransitionProperty::BoxShadow,
                ],
                timing,
            )
        };

        let mut root = if let Some(insets) = insets_sig {
            let total_height = cx
                .derived(move |r| {
                    let h = r.read(visual)?.height.get();
                    let i = r.read(insets)?;
                    let top = i.safe_area.top.saturating_sub(i.consumed.top).get();
                    Ok(Length::from(px(h + top)))
                })
                .expect("app bar safe area height");
            let safe_wrapper = div()
                .w_full()
                .flex()
                .flex_col()
                .items_stretch()
                .h(Property::from_signal(total_height, |&h| h))
                .pt(Property::from_signal(insets, |i| {
                    AbsoluteLength::from(i.safe_area.top.saturating_sub(i.consumed.top))
                }))
                .pl(Property::from_signal(insets, |i| {
                    AbsoluteLength::from(i.safe_area.left.saturating_sub(i.consumed.left))
                }))
                .pr(Property::from_signal(insets, |i| {
                    AbsoluteLength::from(i.safe_area.right.saturating_sub(i.consumed.right))
                }));
            let safe_wrapper = crate::appearance::attach_surface_backdrop(
                safe_wrapper,
                visual,
                |v| v.backdrop.as_ref(),
                cx,
            );
            apply_chrome(safe_wrapper.child(bar_row.h(Length::Auto).flex_1()))
        } else {
            apply_chrome(bar_row)
        };

        if let Some(decorator) = self.decorator {
            root = decorator(root, state_sig, visual, cx);
        }
        root.style().refine(&self.user_style);
        root
    }
}
