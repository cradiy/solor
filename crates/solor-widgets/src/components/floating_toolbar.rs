//! Floating contextual [`FloatingToolbar`] widget styled through the `"floating_toolbar"` recipe.
use std::{rc::Rc, time::Duration};

use anyhow::Result;
use solor::{
    AbsoluteLength, Context, Fill, IntoElement, Length, Pressable, ReadContext, Render, Rgba,
    SharedString, Signal, Styled, Transition, TransitionProperty, div, px, rgb,
    semantics::Role,
    style::{Background, BorderStyle, BoxShadow, Cursor, Property},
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
    style::{MaterialMode, Resolved, State, StateSelector, StylePatch},
    theme::{ThemeRuntime, ThemeScope, resolve_runtime, resolve_scope_stack},
};

type ChangeCallback<T> = Rc<dyn Fn(&T, &mut Context<'_>) -> Result<()>>;

/// A single action item inside a [`FloatingToolbar`].
#[derive(Clone)]
pub struct ToolbarItem<T> {
    value: T,
    label: SharedString,
    icon: Option<IconSource>,
    disabled: bool,
}

impl<T> ToolbarItem<T> {
    /// Creates a toolbar action with its selection `value` and accessible/visible `label`.
    pub fn new(value: T, label: impl Into<SharedString>) -> Self {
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

#[derive(Clone, Debug, PartialEq)]
struct ToolbarBarVisual {
    padding: f32,
    gap: f32,
    radius: f32,
    bg: Rgba,
    border_width: f32,
    border_color: Rgba,
    shadows: Rc<[BoxShadow]>,
    animations_enabled: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct ToolbarItemVisual {
    height: f32,
    pad_x: f32,
    gap: f32,
    radius: f32,
    bg: Rgba,
    fg: Rgba,
    font_size: f32,
    font_weight: u16,
    opacity: f32,
    outline_style: BorderStyle,
    outline_width: AbsoluteLength,
    outline_offset: AbsoluteLength,
    outline_color: Rgba,
    feedback: FeedbackSpec,
}

fn compute_toolbar_bar(
    r: &ReadContext<'_>,
    runtime: ThemeRuntime,
    scopes: &[ThemeScope],
) -> Result<ToolbarBarVisual> {
    let state = r.read(runtime.state_signal())?;
    let fallback = ToolbarBarVisual {
        padding: 5.0,
        gap: 4.0,
        radius: 12.0,
        bg: rgb(0xffffff),
        border_width: 1.0,
        border_color: rgb(0xdadce0),
        shadows: Rc::from([]),
        animations_enabled: !state.reduced_motion,
    };
    let (Ok(recipe), Ok(ctx)) = (
        state.styles.recipe("floating_toolbar"),
        build_resolve_context(state, scopes, &[]),
    ) else {
        return Ok(fallback);
    };
    let Ok(root) = resolve_with_layers(
        recipe,
        None,
        MaterialMode::Plain,
        None,
        &StylePatch::default(),
        None,
        &ctx,
        &StateSelector::default(),
        None,
    ) else {
        return Ok(fallback);
    };
    let shadows = match &root.shadows {
        Resolved::Value(s) => Rc::clone(s),
        Resolved::Clear | Resolved::Unset => Rc::from([]),
    };
    Ok(ToolbarBarVisual {
        padding: resolved_px(&root.padding_top, 5.0).get(),
        gap: resolved_px(&root.gap, 4.0).get(),
        radius: resolved_px(&root.radius, 12.0).get(),
        bg: resolved_color(&root.background, rgb(0xffffff)),
        border_width: resolved_px(&root.border_width, 1.0).get(),
        border_color: resolved_color(&root.border_color, rgb(0xdadce0)),
        shadows,
        animations_enabled: !state.reduced_motion,
    })
}

#[allow(clippy::too_many_arguments)]
fn compute_toolbar_item(
    r: &ReadContext<'_>,
    runtime: ThemeRuntime,
    scopes: &[ThemeScope],
    selected: bool,
    hovered: bool,
    pressed: bool,
    focus_visible: bool,
    disabled: bool,
) -> Result<ToolbarItemVisual> {
    let state = r.read(runtime.state_signal())?;
    let fallback = ToolbarItemVisual {
        height: 34.0,
        pad_x: 12.0,
        gap: 6.0,
        radius: 8.0,
        bg: Rgba::new(0, 0, 0, 0),
        fg: rgb(0x49454f),
        font_size: 13.0,
        font_weight: 500,
        opacity: if disabled { 0.45 } else { 1.0 },
        outline_style: BorderStyle::None,
        outline_width: px(0.0).into(),
        outline_offset: px(0.0).into(),
        outline_color: Rgba::new(0, 0, 0, 0),
        feedback: FeedbackSpec::default(),
    };
    let (Ok(recipe), Ok(ctx)) = (
        state.styles.recipe("floating_toolbar"),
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
    let Ok(item) = resolve_with_layers(
        recipe,
        None,
        MaterialMode::Plain,
        None,
        &StylePatch::default(),
        None,
        &ctx,
        &sel,
        Some("item"),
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
    let feedback = FeedbackSpec {
        color: resolved_color(&item.state_layer_color, Rgba::new(0, 0, 0, 0)),
        state_opacity: if disabled { 0.0 } else { state_opacity },
        ripple: if disabled { None } else { item.ripple },
        radius: px(radius).into(),
        animations_enabled: !state.reduced_motion && !disabled,
    };
    Ok(ToolbarItemVisual {
        height: resolved_px(&item.height, 34.0).get(),
        pad_x: resolved_px(&item.padding_left, 12.0).get(),
        gap: resolved_px(&item.gap, 6.0).get(),
        radius,
        bg: resolved_color(&item.background, Rgba::new(0, 0, 0, 0)),
        fg: resolved_color(&item.foreground, rgb(0x49454f)),
        font_size: resolved_px(&item.font_size, 13.0).get(),
        font_weight: item.font_weight.unwrap_or(500),
        opacity,
        outline_style,
        outline_width,
        outline_offset,
        outline_color,
        feedback,
    })
}

/// Floating contextual toolbar adapting to the active design pack (`"floating_toolbar"` recipe).
pub struct FloatingToolbar<T: Clone + PartialEq + 'static> {
    selected: Signal<T>,
    items: Vec<ToolbarItem<T>>,
    on_change: Option<ChangeCallback<T>>,
    theme: Option<ThemeRuntime>,
}

impl<T: Clone + PartialEq + 'static> FloatingToolbar<T> {
    /// Creates a floating toolbar bound to `selected`.
    pub fn new(selected: Signal<T>, items: impl IntoIterator<Item = ToolbarItem<T>>) -> Self {
        Self {
            selected,
            items: items.into_iter().collect(),
            on_change: None,
            theme: None,
        }
    }

    /// Registers a callback invoked when the active toolbar item changes.
    pub fn on_change(mut self, f: impl Fn(&T, &mut Context<'_>) -> Result<()> + 'static) -> Self {
        self.on_change = Some(Rc::new(f));
        self
    }

    /// Binds this toolbar to an explicit [`ThemeRuntime`].
    pub fn theme(mut self, theme: ThemeRuntime) -> Self {
        self.theme = Some(theme);
        self
    }
}

impl<T: Clone + PartialEq + 'static> Render for FloatingToolbar<T> {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_runtime(cx, self.theme);
        let ancestor_scopes = resolve_scope_stack(cx).unwrap_or_else(|| Rc::from([]));
        let scopes_bar = Rc::clone(&ancestor_scopes);
        let bar_visual = cx
            .derived(move |r| compute_toolbar_bar(r, runtime, &scopes_bar))
            .expect("floating toolbar bar visual");
        let initial = cx.read(bar_visual).expect("toolbar bar").clone();
        let timing = if initial.animations_enabled {
            Transition::new(Duration::from_millis(160)).ease_out()
        } else {
            Transition::new(Duration::ZERO)
        };
        let shape_timing = if initial.animations_enabled {
            Transition::spring(1200.0, 0.85)
        } else {
            Transition::new(Duration::ZERO)
        };

        let mut bar = div()
            .flex()
            .flex_row()
            .items_center()
            .flex_shrink(0.0)
            .p(Property::from_signal(bar_visual, |v| {
                AbsoluteLength::from(px(v.padding))
            }))
            .gap(Property::from_signal(bar_visual, |v| {
                AbsoluteLength::from(px(v.gap))
            }))
            .rounded(Property::from_signal(bar_visual, |v| {
                AbsoluteLength::from(px(v.radius))
            }))
            .bg(Property::from_signal(bar_visual, |v| {
                Background::Fixed(Fill::Solid(v.bg))
            }))
            .border(Property::from_signal(bar_visual, |v| {
                AbsoluteLength::from(px(v.border_width))
            }))
            .border_style(BorderStyle::Solid)
            .border_color(Property::from_signal(bar_visual, |v| v.border_color))
            .shadow(Property::from_signal(bar_visual, |v| Rc::clone(&v.shadows)))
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
                .expect("toolbar item selected");

            let scopes = Rc::clone(&ancestor_scopes);
            let item_visual = cx
                .derived(move |r| {
                    compute_toolbar_item(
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
                .expect("toolbar item visual");

            let fb_spec = cx.derived(move |r| Ok(r.read(item_visual)?.feedback)).ok();
            let feedback = fb_spec.and_then(|spec| FeedbackLayer::mount(cx, spec, pressed).ok());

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
                .h(Property::from_signal(item_visual, |v| {
                    Length::from(px(v.height))
                }))
                .px(Property::from_signal(item_visual, |v| {
                    AbsoluteLength::from(px(v.pad_x))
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
                .pressable(press_behavior);

            if let Some(layer) = feedback {
                btn = layer.attach_pointer(btn);
                btn = layer.attach_layers(btn, initial.animations_enabled && !item_disabled);
            }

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
                        .text_size(Property::from_signal(item_visual, |v| {
                            AbsoluteLength::from(px(v.font_size))
                        }))
                        .font_weight(Property::from_signal(item_visual, |v| v.font_weight))
                        .text_color(Property::from_signal(item_visual, |v| v.fg))
                        .transition([TransitionProperty::TextColor], timing),
                );
            }

            bar = bar.child(btn);
        }

        bar
    }
}
