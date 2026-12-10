//! Structured list row [`ListItem`] widget styled through the `"list_item"` recipe.
//!
//! Supports optional leading/trailing slots, overline/headline/supporting text lines, reactive
//! selection and disabled states, and recipe-driven hover/press/ripple/focus-ring feedback.
use std::{rc::Rc, time::Duration};

use anyhow::Result;
use solor::{
    AbsoluteLength, AnyElement, Context, Fill, IntoElement, Length, Pressable, ReadContext, Render,
    Rgba, SharedString, Styled, Transition, TransitionProperty, div, px, rgb,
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
    style::{MaterialMode, Resolved, State, StateSelector, StylePatch},
    theme::{ThemeRuntime, ThemeScope, resolve_runtime, resolve_scope_stack},
};

type PressCallback = Rc<dyn Fn(&mut Context<'_>) -> Result<()>>;

#[derive(Clone, Copy, Debug, PartialEq)]
struct ListItemVisual {
    min_height: f32,
    pad_x: f32,
    pad_y: f32,
    gap: f32,
    radius: f32,
    bg: Rgba,
    fg: Rgba,
    opacity: f32,
    overline_fg: Rgba,
    overline_size: f32,
    overline_weight: u16,
    headline_fg: Rgba,
    headline_size: f32,
    headline_weight: u16,
    supporting_fg: Rgba,
    supporting_size: f32,
    supporting_weight: u16,
    outline_style: BorderStyle,
    outline_width: AbsoluteLength,
    outline_offset: AbsoluteLength,
    outline_color: Rgba,
    feedback: FeedbackSpec,
    animations_enabled: bool,
}

#[allow(clippy::too_many_arguments)]
fn compute_list_item_visual(
    r: &ReadContext<'_>,
    runtime: ThemeRuntime,
    scopes: &[ThemeScope],
    interactive: bool,
    selected: bool,
    hovered: bool,
    pressed: bool,
    focus_visible: bool,
    disabled: bool,
) -> Result<ListItemVisual> {
    let state = r.read(runtime.state_signal())?;
    let fallback = ListItemVisual {
        min_height: 44.0,
        pad_x: 12.0,
        pad_y: 8.0,
        gap: 12.0,
        radius: 8.0,
        bg: Rgba::new(0, 0, 0, 0),
        fg: rgb(0x1d1b20),
        opacity: if disabled { 0.45 } else { 1.0 },
        overline_fg: rgb(0x6b7280),
        overline_size: 11.0,
        overline_weight: 500,
        headline_fg: rgb(0x1d1b20),
        headline_size: 14.0,
        headline_weight: 500,
        supporting_fg: rgb(0x5f6368),
        supporting_size: 12.0,
        supporting_weight: 400,
        outline_style: BorderStyle::None,
        outline_width: px(0.0).into(),
        outline_offset: px(0.0).into(),
        outline_color: Rgba::new(0, 0, 0, 0),
        feedback: FeedbackSpec::default(),
        animations_enabled: !state.reduced_motion && !disabled,
    };
    let (Ok(recipe), Ok(ctx)) = (
        state.styles.recipe("list_item"),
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
    } else if interactive {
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
    let (Ok(root), Ok(overline), Ok(headline), Ok(supporting)) = (
        resolve_with_layers(
            recipe,
            None,
            MaterialMode::Plain,
            None,
            &StylePatch::default(),
            None,
            &ctx,
            &sel,
            None,
        ),
        resolve_with_layers(
            recipe,
            None,
            MaterialMode::Plain,
            None,
            &StylePatch::default(),
            None,
            &ctx,
            &sel,
            Some("overline"),
        ),
        resolve_with_layers(
            recipe,
            None,
            MaterialMode::Plain,
            None,
            &StylePatch::default(),
            None,
            &ctx,
            &sel,
            Some("headline"),
        ),
        resolve_with_layers(
            recipe,
            None,
            MaterialMode::Plain,
            None,
            &StylePatch::default(),
            None,
            &ctx,
            &sel,
            Some("supporting"),
        ),
    ) else {
        return Ok(fallback);
    };
    let radius = resolved_px(&root.radius, 8.0).get();
    let opacity = match root.opacity {
        Resolved::Value(o) => o,
        Resolved::Clear | Resolved::Unset => {
            if disabled {
                0.45
            } else {
                1.0
            }
        }
    };
    let (outline_style, outline_width, outline_offset, outline_color) =
        focus_ring_from(focus_visible && interactive, disabled, &root);
    let state_opacity = match root.state_layer_opacity {
        Resolved::Value(o) => o,
        Resolved::Clear | Resolved::Unset => 0.0,
    };
    let feedback = FeedbackSpec {
        color: resolved_color(&root.state_layer_color, Rgba::new(0, 0, 0, 0)),
        state_opacity: if interactive && !disabled {
            state_opacity
        } else {
            0.0
        },
        ripple: if interactive && !disabled {
            root.ripple
        } else {
            None
        },
        radius: px(radius).into(),
        animations_enabled: !state.reduced_motion && interactive && !disabled,
    };
    Ok(ListItemVisual {
        min_height: resolved_px(&root.min_height, 44.0).get(),
        pad_x: resolved_px(&root.padding_left, 12.0).get(),
        pad_y: resolved_px(&root.padding_top, 8.0).get(),
        gap: resolved_px(&root.gap, 12.0).get(),
        radius,
        bg: resolved_color(&root.background, Rgba::new(0, 0, 0, 0)),
        fg: resolved_color(&root.foreground, rgb(0x1d1b20)),
        opacity,
        overline_fg: resolved_color(&overline.foreground, rgb(0x6b7280)),
        overline_size: resolved_px(&overline.font_size, 11.0).get(),
        overline_weight: overline.font_weight.unwrap_or(500),
        headline_fg: resolved_color(&headline.foreground, rgb(0x1d1b20)),
        headline_size: resolved_px(&headline.font_size, 14.0).get(),
        headline_weight: headline.font_weight.unwrap_or(500),
        supporting_fg: resolved_color(&supporting.foreground, rgb(0x5f6368)),
        supporting_size: resolved_px(&supporting.font_size, 12.0).get(),
        supporting_weight: supporting.font_weight.unwrap_or(400),
        outline_style,
        outline_width,
        outline_offset,
        outline_color,
        feedback,
        animations_enabled: !state.reduced_motion && !disabled,
    })
}

/// Structured list row adapting to the active design pack (`"list_item"` recipe).
pub struct ListItem {
    headline: Property<SharedString>,
    overline: Option<Property<SharedString>>,
    supporting: Option<Property<SharedString>>,
    leading: Option<AnyElement>,
    trailing: Option<AnyElement>,
    selected: Property<bool>,
    disabled: Property<bool>,
    on_press: Option<PressCallback>,
    theme: Option<ThemeRuntime>,
}

impl ListItem {
    /// Creates a list item displaying `headline`.
    pub fn new(headline: impl Into<Property<SharedString>>) -> Self {
        Self {
            headline: headline.into(),
            overline: None,
            supporting: None,
            leading: None,
            trailing: None,
            selected: Property::from(false),
            disabled: Property::from(false),
            on_press: None,
            theme: None,
        }
    }

    /// Sets an optional small overline label rendered above the headline.
    pub fn overline(mut self, text: impl Into<Property<SharedString>>) -> Self {
        self.overline = Some(text.into());
        self
    }

    /// Sets optional supporting text rendered below the headline.
    pub fn supporting(mut self, text: impl Into<Property<SharedString>>) -> Self {
        self.supporting = Some(text.into());
        self
    }

    /// Sets an optional leading slot (e.g. avatar, icon, or checkbox).
    pub fn leading(mut self, element: impl IntoElement) -> Self {
        self.leading = Some(element.into_element());
        self
    }

    /// Sets an optional trailing slot (e.g. metadata, badge, or switch).
    pub fn trailing(mut self, element: impl IntoElement) -> Self {
        self.trailing = Some(element.into_element());
        self
    }

    /// Marks the row as selected reactively.
    pub fn selected(mut self, selected: impl Into<Property<bool>>) -> Self {
        self.selected = selected.into();
        self
    }

    /// Disables interaction on this row reactively.
    pub fn disabled(mut self, disabled: impl Into<Property<bool>>) -> Self {
        self.disabled = disabled.into();
        self
    }

    /// Makes the row interactive and registers an activation callback.
    pub fn on_press(mut self, f: impl Fn(&mut Context<'_>) -> Result<()> + 'static) -> Self {
        self.on_press = Some(Rc::new(f));
        self
    }

    /// Binds this list item to an explicit [`ThemeRuntime`].
    pub fn theme(mut self, theme: ThemeRuntime) -> Self {
        self.theme = Some(theme);
        self
    }
}

impl Render for ListItem {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_runtime(cx, self.theme);
        let ancestor_scopes = resolve_scope_stack(cx).unwrap_or_else(|| Rc::from([]));
        let interactive = self.on_press.is_some();
        let hovered = cx.signal(false);
        let pressed = cx.signal(false);
        let focus_visible = cx.signal(false);
        let selected_prop = self.selected;
        let disabled_prop = self.disabled;

        let visual = cx
            .derived({
                let selected_prop = selected_prop.clone();
                let disabled_prop = disabled_prop.clone();
                move |r| {
                    compute_list_item_visual(
                        r,
                        runtime,
                        &ancestor_scopes,
                        interactive,
                        r.read_prop(&selected_prop)?,
                        *r.read(hovered)?,
                        *r.read(pressed)?,
                        *r.read(focus_visible)?,
                        r.read_prop(&disabled_prop)?,
                    )
                }
            })
            .expect("list item visual");
        let initial = *cx.read(visual).expect("list item visual");
        let timing = if initial.animations_enabled {
            Transition::new(Duration::from_millis(140)).ease_out()
        } else {
            Transition::new(Duration::ZERO)
        };

        let mut text_col = div().flex().flex_col().flex_1().min_w(px(0.0)).gap(px(2.0));
        if let Some(overline) = self.overline {
            text_col = text_col.child(
                text(overline)
                    .text_color(Property::from_signal(visual, |v| v.overline_fg))
                    .text_size(Property::from_signal(visual, |v| {
                        AbsoluteLength::from(px(v.overline_size))
                    }))
                    .font_weight(Property::from_signal(visual, |v| v.overline_weight)),
            );
        }
        text_col = text_col.child(
            text(self.headline.clone())
                .text_color(Property::from_signal(visual, |v| v.headline_fg))
                .text_size(Property::from_signal(visual, |v| {
                    AbsoluteLength::from(px(v.headline_size))
                }))
                .font_weight(Property::from_signal(visual, |v| v.headline_weight)),
        );
        if let Some(supporting) = self.supporting {
            text_col = text_col.child(
                text(supporting)
                    .text_color(Property::from_signal(visual, |v| v.supporting_fg))
                    .text_size(Property::from_signal(visual, |v| {
                        AbsoluteLength::from(px(v.supporting_size))
                    }))
                    .font_weight(Property::from_signal(visual, |v| v.supporting_weight)),
            );
        }

        let mut row = div()
            .relative()
            .overflow_hidden()
            .flex()
            .flex_row()
            .items_center()
            .min_h(Property::from_signal(visual, |v| {
                Length::from(px(v.min_height))
            }))
            .px(Property::from_signal(visual, |v| {
                AbsoluteLength::from(px(v.pad_x))
            }))
            .py(Property::from_signal(visual, |v| {
                AbsoluteLength::from(px(v.pad_y))
            }))
            .gap(Property::from_signal(visual, |v| {
                AbsoluteLength::from(px(v.gap))
            }))
            .rounded(Property::from_signal(visual, |v| {
                AbsoluteLength::from(px(v.radius))
            }))
            .bg(Property::from_signal(visual, |v| {
                Background::Fixed(Fill::Solid(v.bg))
            }))
            .text_color(Property::from_signal(visual, |v| v.fg))
            .opacity(Property::from_signal(visual, |v| v.opacity))
            .outline_style(Property::from_signal(visual, |v| v.outline_style))
            .outline_width(Property::from_signal(visual, |v| v.outline_width))
            .outline_offset(Property::from_signal(visual, |v| v.outline_offset))
            .outline_color(Property::from_signal(visual, |v| v.outline_color))
            .transition([TransitionProperty::BackgroundColor], timing);

        if let Some(on_press) = self.on_press {
            let fb_spec = cx.derived(move |r| Ok(r.read(visual)?.feedback)).ok();
            let feedback = fb_spec.and_then(|s| FeedbackLayer::mount(cx, s, pressed).ok());
            let dis_for_press = disabled_prop.clone();
            let press = Pressable::new(move |cx| {
                if dis_for_press.read_in(cx)? {
                    return Ok(());
                }
                on_press(cx)
            })
            .pressed_signal(pressed);
            row = row
                .cursor(disabled_prop.clone().map(|d| {
                    if d {
                        Cursor::NotAllowed
                    } else {
                        Cursor::Pointer
                    }
                }))
                .role(Role::Button)
                .label(self.headline)
                .disabled(disabled_prop.clone())
                .tab_stop(disabled_prop.map(|d| !d))
                .on_hover(move |entered, cx| cx.set(hovered, entered))
                .on_focus_visible(move |visible, cx| cx.set(focus_visible, visible))
                .pressable(press);
            if let Some(layer) = feedback {
                row = layer.attach_pointer(row);
                row = layer.attach_layers(row, initial.animations_enabled);
            }
        }

        if let Some(leading) = self.leading {
            row = row.child(leading);
        }
        row = row.child(text_col);
        if let Some(trailing) = self.trailing {
            row = row.child(trailing);
        }
        row
    }
}
