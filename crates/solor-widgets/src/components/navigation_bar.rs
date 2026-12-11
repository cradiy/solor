//! Horizontal [`NavigationBar`] widget styled through the `"navigation_bar"` recipe.
//!
//! Renders top-level destinations in a horizontal bar. When the `"indicator"` sub-part defines
//! positive width and height, wraps each icon/glyph in an indicator container above the label;
//! otherwise highlights the destination item container as a whole.
use std::{rc::Rc, time::Duration};

use crate::{Interactive, Pressable};
use anyhow::Result;
use solor::{
    AbsoluteLength, Context, Fill, IntoElement, Length, ReadContext, Render, Rgba, SharedString,
    Signal, Styled, Transition, TransitionProperty, div,
    platform::WindowInsets,
    px, rgb,
    semantics::Role,
    style::{Background, BorderStyle, Cursor, Property},
    text,
};

use super::{
    interaction::{FeedbackLayer, FeedbackSpec},
    shared::{
        build_resolve_context, focus_ring_from, resolve_with_layers, resolved_color, resolved_px,
    },
};
use crate::{
    icon::{IconContext, IconSource},
    style::{Resolved, State, StateSelector, StylePatch},
    theme::{
        ThemeRuntime, ThemeScope, resolve_runtime, resolve_scope_stack, resolve_window_insets,
    },
};

type ChangeCallback<T> = Rc<dyn Fn(&T, &mut Context<'_>) -> Result<()>>;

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

#[derive(Clone, Copy, Debug, PartialEq)]
struct BarContainerVisual {
    height: f32,
    pad_x: f32,
    gap: f32,
    radius: f32,
    bg: Rgba,
    border_width: f32,
    border_color: Rgba,
    animations_enabled: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct BarItemVisual {
    pad_x: f32,
    pad_y: f32,
    gap: f32,
    radius: f32,
    bg: Rgba,
    fg: Rgba,
    font_size: f32,
    font_weight: u16,
    opacity: f32,
    ind_w: f32,
    ind_h: f32,
    ind_radius: f32,
    ind_bg: Rgba,
    outline_style: BorderStyle,
    outline_width: AbsoluteLength,
    outline_offset: AbsoluteLength,
    outline_color: Rgba,
    feedback: FeedbackSpec,
}

fn compute_bar_container(
    r: &ReadContext<'_>,
    runtime: ThemeRuntime,
    scopes: &[ThemeScope],
) -> Result<BarContainerVisual> {
    let state = r.read(runtime.state_signal())?;
    let fallback = BarContainerVisual {
        height: 60.0,
        pad_x: 8.0,
        gap: 4.0,
        radius: 12.0,
        bg: rgb(0xffffff),
        border_width: 1.0,
        border_color: rgb(0xdadce0),
        animations_enabled: !state.reduced_motion,
    };
    let (Ok(recipe), Ok(ctx)) = (
        state.styles.recipe("navigation_bar"),
        build_resolve_context(state, scopes, &[]),
    ) else {
        return Ok(fallback);
    };
    let Ok(root) = resolve_with_layers(
        recipe,
        None,
        None,
        &StylePatch::default(),
        None,
        &ctx,
        &StateSelector::default(),
        None,
    ) else {
        return Ok(fallback);
    };
    Ok(BarContainerVisual {
        height: resolved_px(&root.height, 60.0).get(),
        pad_x: resolved_px(&root.padding_left, 8.0).get(),
        gap: resolved_px(&root.gap, 4.0).get(),
        radius: resolved_px(&root.radius, 12.0).get(),
        bg: resolved_color(&root.background, rgb(0xffffff)),
        border_width: resolved_px(&root.border_width, 0.0).get(),
        border_color: resolved_color(&root.border_color, Rgba::new(0, 0, 0, 0)),
        animations_enabled: !state.reduced_motion,
    })
}

#[allow(clippy::too_many_arguments)]
fn compute_bar_item(
    r: &ReadContext<'_>,
    runtime: ThemeRuntime,
    scopes: &[ThemeScope],
    selected: bool,
    hovered: bool,
    pressed: bool,
    focus_visible: bool,
    disabled: bool,
) -> Result<BarItemVisual> {
    let state = r.read(runtime.state_signal())?;
    let fallback = BarItemVisual {
        pad_x: 12.0,
        pad_y: 6.0,
        gap: 4.0,
        radius: 8.0,
        bg: Rgba::new(0, 0, 0, 0),
        fg: rgb(0x49454f),
        font_size: 12.0,
        font_weight: 500,
        opacity: if disabled { 0.45 } else { 1.0 },
        ind_w: 0.0,
        ind_h: 0.0,
        ind_radius: 8.0,
        ind_bg: Rgba::new(0, 0, 0, 0),
        outline_style: BorderStyle::None,
        outline_width: px(0.0).into(),
        outline_offset: px(0.0).into(),
        outline_color: Rgba::new(0, 0, 0, 0),
        feedback: FeedbackSpec::default(),
    };
    let (Ok(recipe), Ok(ctx)) = (
        state.styles.recipe("navigation_bar"),
        build_resolve_context(state, scopes, &[]),
    ) else {
        return Ok(fallback);
    };
    let mut sel = StateSelector::default();
    if selected {
        sel.0.insert(State::Selected);
    }
    if disabled {
        sel.0.insert(State::Disabled);
    } else {
        if hovered {
            sel.0.insert(State::Hovered);
        }
        if pressed {
            sel.0.insert(State::Pressed);
        }
        if focus_visible {
            sel.0.insert(State::FocusVisible);
        }
    }
    let (Ok(item), Ok(ind)) = (
        resolve_with_layers(
            recipe,
            None,
            None,
            &StylePatch::default(),
            None,
            &ctx,
            &sel,
            Some("item"),
        ),
        resolve_with_layers(
            recipe,
            None,
            None,
            &StylePatch::default(),
            None,
            &ctx,
            &sel,
            Some("indicator"),
        ),
    ) else {
        return Ok(fallback);
    };
    let radius = resolved_px(&item.radius, 8.0).get();
    let (outline_style, outline_width, outline_offset, outline_color) =
        focus_ring_from(focus_visible, disabled, &item);
    let opacity = match item.opacity {
        Resolved::Value(o) => o,
        Resolved::Clear | Resolved::Unset => {
            if disabled {
                0.45
            } else {
                1.0
            }
        }
    };
    let state_opacity = match item.state_layer_opacity {
        Resolved::Value(o) => o,
        Resolved::Clear | Resolved::Unset => 0.0,
    };
    let ind_w = resolved_px(&ind.width, 0.0).get();
    let ind_h = resolved_px(&ind.height, 0.0).get();
    let ind_radius = resolved_px(&ind.radius, 8.0).get();
    let feedback_radius = if ind_w > 0.0 && ind_h > 0.0 {
        ind_radius
    } else {
        radius
    };
    let feedback = FeedbackSpec {
        color: resolved_color(&item.state_layer_color, Rgba::new(0, 0, 0, 0)),
        state_opacity: if disabled { 0.0 } else { state_opacity },
        ripple: if disabled { None } else { item.ripple },
        radius: px(feedback_radius).into(),
        animations_enabled: !state.reduced_motion && !disabled,
    };
    Ok(BarItemVisual {
        pad_x: resolved_px(&item.padding_left, 12.0).get(),
        pad_y: resolved_px(&item.padding_top, 6.0).get(),
        gap: resolved_px(&item.gap, 4.0).get(),
        radius,
        bg: resolved_color(&item.background, Rgba::new(0, 0, 0, 0)),
        fg: resolved_color(&item.foreground, rgb(0x525866)),
        font_size: resolved_px(&item.font_size, 12.0).get(),
        font_weight: item.font_weight.unwrap_or(500),
        opacity,
        ind_w,
        ind_h,
        ind_radius,
        ind_bg: resolved_color(&ind.background, Rgba::new(0, 0, 0, 0)),
        outline_style,
        outline_width,
        outline_offset,
        outline_color,
        feedback,
    })
}

/// Horizontal navigation bar adapting to the active design pack (`"navigation_bar"` recipe).
pub struct NavigationBar<T: Clone + PartialEq + 'static> {
    selected: Signal<T>,
    items: Vec<NavigationBarItem<T>>,
    on_change: Option<ChangeCallback<T>>,
    theme: Option<ThemeRuntime>,
    safe_area: bool,
    insets: Option<Signal<WindowInsets>>,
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
        }
    }

    /// Registers a callback invoked whenever the active destination changes.
    pub fn on_change(mut self, f: impl Fn(&T, &mut Context<'_>) -> Result<()> + 'static) -> Self {
        self.on_change = Some(Rc::new(f));
        self
    }

    /// Binds this navigation bar to an explicit [`ThemeRuntime`].
    pub fn theme(mut self, theme: ThemeRuntime) -> Self {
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
}

impl<T: Clone + PartialEq + 'static> Render for NavigationBar<T> {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_runtime(cx, self.theme);
        let ancestor_scopes = resolve_scope_stack(cx).unwrap_or_else(|| Rc::from([]));
        let insets_sig = self
            .safe_area
            .then(|| resolve_window_insets(cx, self.insets));
        let scopes_bar = Rc::clone(&ancestor_scopes);
        let container = cx
            .derived(move |r| compute_bar_container(r, runtime, &scopes_bar))
            .expect("navigation bar container visual");
        let initial = *cx.read(container).expect("bar container");
        let timing = if initial.animations_enabled {
            Transition::new(Duration::from_millis(160)).ease_out()
        } else {
            Transition::new(Duration::ZERO)
        };

        let mut bar_row = div()
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .h(Property::from_signal(container, |v| {
                Length::from(px(v.height))
            }))
            .px(Property::from_signal(container, |v| {
                AbsoluteLength::from(px(v.pad_x))
            }))
            .gap(Property::from_signal(container, |v| {
                AbsoluteLength::from(px(v.gap))
            }))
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

            let scopes = Rc::clone(&ancestor_scopes);
            let item_visual = cx
                .derived(move |r| {
                    compute_bar_item(
                        r,
                        runtime,
                        &scopes,
                        *r.read(is_selected)?,
                        *r.read(hovered)?,
                        *r.read(pressed)?,
                        *r.read(focus_visible)?,
                        item_disabled,
                    )
                })
                .expect("bar item visual");

            let fb_spec = cx.derived(move |r| Ok(r.read(item_visual)?.feedback)).ok();
            let feedback = fb_spec.and_then(|s| FeedbackLayer::mount(cx, s, pressed).ok());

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

            let mut indicator = div()
                .relative()
                .overflow_hidden()
                .flex()
                .items_center()
                .justify_center()
                .w(Property::from_signal(item_visual, |v| {
                    Length::from(px(if v.ind_w > 0.0 { v.ind_w } else { 20.0 }))
                }))
                .h(Property::from_signal(item_visual, |v| {
                    Length::from(px(if v.ind_h > 0.0 { v.ind_h } else { 20.0 }))
                }))
                .rounded(Property::from_signal(item_visual, |v| {
                    AbsoluteLength::from(px(if v.ind_w > 0.0 && v.ind_h > 0.0 {
                        v.ind_radius
                    } else {
                        0.0
                    }))
                }))
                .bg(Property::from_signal(item_visual, |v| {
                    Background::Fixed(Fill::Solid(if v.ind_w > 0.0 && v.ind_h > 0.0 {
                        v.ind_bg
                    } else {
                        Rgba::new(0, 0, 0, 0)
                    }))
                }))
                .transition([TransitionProperty::BackgroundColor], timing);

            if let Some(icon) = item.icon {
                let icon_fg = cx
                    .derived(move |r| Ok(r.read(item_visual)?.fg))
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
                        .text_color(Property::from_signal(item_visual, |v| v.fg)),
                );
            }

            let label = item.label.clone();
            let mut btn = div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(64.0))
                .items_center()
                .justify_center()
                .px(Property::from_signal(item_visual, |v| {
                    AbsoluteLength::from(px(v.pad_x))
                }))
                .py(Property::from_signal(item_visual, |v| {
                    AbsoluteLength::from(px(v.pad_y))
                }))
                .gap(Property::from_signal(item_visual, |v| {
                    AbsoluteLength::from(px(v.gap))
                }))
                .rounded(Property::from_signal(item_visual, |v| {
                    AbsoluteLength::from(px(v.radius))
                }))
                .bg(Property::from_signal(item_visual, |v| {
                    Background::Fixed(Fill::Solid(v.bg))
                }))
                .opacity(Property::from_signal(item_visual, |v| v.opacity))
                .outline_style(Property::from_signal(item_visual, |v| v.outline_style))
                .outline_width(Property::from_signal(item_visual, |v| v.outline_width))
                .outline_offset(Property::from_signal(item_visual, |v| v.outline_offset))
                .outline_color(Property::from_signal(item_visual, |v| v.outline_color))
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
                .pressable(press);

            if let Some(layer) = feedback {
                btn = layer.attach_pointer(btn);
                indicator =
                    layer.attach_layers(indicator, initial.animations_enabled && !item_disabled);
            }

            btn = btn.child(indicator).child(
                text(label)
                    .whitespace_nowrap()
                    .text_size(Property::from_signal(item_visual, |v| {
                        AbsoluteLength::from(px(v.font_size))
                    }))
                    .font_weight(Property::from_signal(item_visual, |v| v.font_weight))
                    .text_color(Property::from_signal(item_visual, |v| v.fg))
                    .transition([TransitionProperty::TextColor], timing),
            );

            bar_row = bar_row.child(btn);
        }

        let apply_chrome = |node: solor::Div| {
            node.rounded(Property::from_signal(container, |v| {
                AbsoluteLength::from(px(v.radius))
            }))
            .bg(Property::from_signal(container, |v| {
                Background::Fixed(Fill::Solid(v.bg))
            }))
            .border(Property::from_signal(container, |v| {
                AbsoluteLength::from(px(v.border_width))
            }))
            .border_style(BorderStyle::Solid)
            .border_color(Property::from_signal(container, |v| v.border_color))
        };

        if let Some(insets) = insets_sig {
            let total_height = cx
                .derived(move |r| {
                    let h = r.read(container)?.height;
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
        }
    }
}
