//! Top [`AppBar`] widget styled through the `"app_bar"` recipe.
//!
//! Provides a horizontal header bar with optional leading navigation slot, left- or center-aligned
//! title, trailing action slots, and reactive `"scrolled"` surface elevation state.
use std::{rc::Rc, time::Duration};

use anyhow::Result;
use solor::{
    AbsoluteLength, AnyElement, Context, Fill, IntoElement, Length, ReadContext, Render, Rgba,
    SharedString, Signal, Styled, Transition, TransitionProperty, div,
    platform::WindowInsets,
    px, rgb,
    style::{Background, BorderStyle, BoxShadow, Property},
    text,
};

use super::shared::{build_resolve_context, resolve_with_layers, resolved_color, resolved_px};
use crate::{
    style::{Resolved, StateSelector, StylePatch},
    theme::{
        ThemeRuntime, ThemeScope, resolve_runtime, resolve_scope_stack, resolve_window_insets,
    },
};

#[derive(Clone, Debug, PartialEq)]
struct AppBarVisual {
    height: f32,
    pad_x: f32,
    gap: f32,
    radius: f32,
    bg: Rgba,
    fg: Rgba,
    border_width: f32,
    border_color: Rgba,
    shadows: Rc<[BoxShadow]>,
    title_fg: Rgba,
    title_size: f32,
    title_weight: u16,
    animations_enabled: bool,
}

fn compute_app_bar_visual(
    r: &ReadContext<'_>,
    runtime: ThemeRuntime,
    scopes: &[ThemeScope],
    scrolled: bool,
) -> Result<AppBarVisual> {
    let state = r.read(runtime.state_signal())?;
    let fallback = AppBarVisual {
        height: 52.0,
        pad_x: 14.0,
        gap: 12.0,
        radius: 12.0,
        bg: rgb(0xffffff),
        fg: rgb(0x202126),
        border_width: 1.0,
        border_color: rgb(0xdadce0),
        shadows: Rc::from([]),
        title_fg: rgb(0x202126),
        title_size: 16.0,
        title_weight: 600,
        animations_enabled: !state.reduced_motion,
    };
    let (Ok(recipe), Ok(ctx)) = (
        state.styles.recipe("app_bar"),
        build_resolve_context(state, scopes, &[]),
    ) else {
        return Ok(fallback);
    };
    let variant = scrolled.then_some("scrolled");
    let (Ok(root), Ok(title)) = (
        resolve_with_layers(
            recipe,
            variant,
            None,
            &StylePatch::default(),
            None,
            &ctx,
            &StateSelector::default(),
            None,
        ),
        resolve_with_layers(
            recipe,
            variant,
            None,
            &StylePatch::default(),
            None,
            &ctx,
            &StateSelector::default(),
            Some("title"),
        ),
    ) else {
        return Ok(fallback);
    };
    let shadows = match &root.shadows {
        Resolved::Value(s) => Rc::clone(s),
        Resolved::Clear | Resolved::Unset => Rc::from([]),
    };
    Ok(AppBarVisual {
        height: resolved_px(&root.height, 52.0).get(),
        pad_x: resolved_px(&root.padding_left, 14.0).get(),
        gap: resolved_px(&root.gap, 12.0).get(),
        radius: resolved_px(&root.radius, 12.0).get(),
        bg: resolved_color(&root.background, rgb(0xffffff)),
        fg: resolved_color(&root.foreground, rgb(0x202126)),
        border_width: resolved_px(&root.border_width, 0.0).get(),
        border_color: resolved_color(&root.border_color, Rgba::new(0, 0, 0, 0)),
        shadows,
        title_fg: resolved_color(&title.foreground, rgb(0x202126)),
        title_size: resolved_px(&title.font_size, 16.0).get(),
        title_weight: title.font_weight.unwrap_or(600),
        animations_enabled: !state.reduced_motion,
    })
}

/// Top application bar adapting to the active design pack (`"app_bar"` recipe).
pub struct AppBar {
    title: Property<SharedString>,
    center_title: bool,
    scrolled: Property<bool>,
    leading: Option<AnyElement>,
    actions: Vec<AnyElement>,
    theme: Option<ThemeRuntime>,
    safe_area: bool,
    insets: Option<Signal<WindowInsets>>,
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
            theme: None,
            safe_area: false,
            insets: None,
        }
    }

    /// Centers the title horizontally when `true`.
    pub fn center_title(mut self, center: bool) -> Self {
        self.center_title = center;
        self
    }

    /// Toggles the `"scrolled"` elevated variant reactively.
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

    /// Binds this app bar to an explicit [`ThemeRuntime`].
    pub fn theme(mut self, theme: ThemeRuntime) -> Self {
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
}

impl Render for AppBar {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_runtime(cx, self.theme);
        let ancestor_scopes = resolve_scope_stack(cx).unwrap_or_else(|| Rc::from([]));
        let insets_sig = self
            .safe_area
            .then(|| resolve_window_insets(cx, self.insets));
        let scrolled_prop = self.scrolled;

        let visual = cx
            .derived(move |r| {
                compute_app_bar_visual(r, runtime, &ancestor_scopes, r.read_prop(&scrolled_prop)?)
            })
            .expect("app bar visual");
        let initial = cx.read(visual).expect("app bar visual").clone();
        let timing = if initial.animations_enabled {
            Transition::new(Duration::from_millis(160)).ease_out()
        } else {
            Transition::new(Duration::ZERO)
        };

        let mut bar_row = div()
            .flex()
            .flex_row()
            .items_center()
            .h(Property::from_signal(visual, |v| {
                Length::from(px(v.height))
            }))
            .px(Property::from_signal(visual, |v| {
                AbsoluteLength::from(px(v.pad_x))
            }))
            .gap(Property::from_signal(visual, |v| {
                AbsoluteLength::from(px(v.gap))
            }));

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
        title_slot = title_slot.child(
            text(self.title)
                .whitespace_nowrap()
                .text_color(Property::from_signal(visual, |v| v.title_fg))
                .text_size(Property::from_signal(visual, |v| {
                    AbsoluteLength::from(px(v.title_size))
                }))
                .font_weight(Property::from_signal(visual, |v| v.title_weight)),
        );
        bar_row = bar_row.child(title_slot);

        if !self.actions.is_empty() {
            let mut actions_row = div().flex().flex_row().items_center().gap(px(6.0));
            for action in self.actions {
                actions_row = actions_row.child(action);
            }
            bar_row = bar_row.child(actions_row);
        }

        let apply_chrome = |node: solor::Div| {
            node.rounded(Property::from_signal(visual, |v| {
                AbsoluteLength::from(px(v.radius))
            }))
            .bg(Property::from_signal(visual, |v| {
                Background::Fixed(Fill::Solid(v.bg))
            }))
            .text_color(Property::from_signal(visual, |v| v.fg))
            .border(Property::from_signal(visual, |v| {
                AbsoluteLength::from(px(v.border_width))
            }))
            .border_style(BorderStyle::Solid)
            .border_color(Property::from_signal(visual, |v| v.border_color))
            .shadow(Property::from_signal(visual, |v| Rc::clone(&v.shadows)))
            .transition(
                [
                    TransitionProperty::BackgroundColor,
                    TransitionProperty::BoxShadow,
                ],
                timing,
            )
        };

        if let Some(insets) = insets_sig {
            let total_height = cx
                .derived(move |r| {
                    let h = r.read(visual)?.height;
                    let i = r.read(insets)?;
                    let top = i.safe_area.top.saturating_sub(i.consumed.top).get();
                    Ok(Length::from(px(h + top)))
                })
                .expect("app bar safe area height");
            apply_chrome(
                div()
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
                    }))
                    .child(bar_row.h(Length::Auto).flex_1()),
            )
        } else {
            apply_chrome(bar_row)
        }
    }
}
