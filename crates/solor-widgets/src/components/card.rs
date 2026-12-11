//! Structured surface container [`Card`] widget styled through the `"card"` recipe.
//!
//! Supports `"outlined"` (default), `"elevated"`, and `"filled"` variants, optional title/subtitle
//! headers, arbitrary body/footer children, and optional pressable interaction with recipe-driven
//! hover/press state layer, ripple, and focus ring.
use std::{rc::Rc, time::Duration};

use crate::{Interactive, Pressable};
use anyhow::Result;
use solor::{
    AbsoluteLength, AnyElement, Context, Fill, IntoElement, ReadContext, Render, Rgba,
    SharedString, Styled, Transition, TransitionProperty, div, px, rgb,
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
    style::{Resolved, State, StateSelector, StylePatch},
    theme::{ThemeRuntime, ThemeScope, resolve_runtime, resolve_scope_stack},
};

type PressCallback = Rc<dyn Fn(&mut Context<'_>) -> Result<()>>;

#[derive(Clone, Debug, PartialEq)]
struct CardVisual {
    padding: f32,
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
    subtitle_fg: Rgba,
    subtitle_size: f32,
    subtitle_weight: u16,
    outline_style: BorderStyle,
    outline_width: AbsoluteLength,
    outline_offset: AbsoluteLength,
    outline_color: Rgba,
    feedback: FeedbackSpec,
    animations_enabled: bool,
}

#[allow(clippy::too_many_arguments)]
fn compute_card_visual(
    r: &ReadContext<'_>,
    runtime: ThemeRuntime,
    scopes: &[ThemeScope],
    variant: Option<&str>,
    interactive: bool,
    hovered: bool,
    pressed: bool,
    focus_visible: bool,
) -> Result<CardVisual> {
    let state = r.read(runtime.state_signal())?;
    let fallback = CardVisual {
        padding: 16.0,
        gap: 10.0,
        radius: 12.0,
        bg: rgb(0xffffff),
        fg: rgb(0x202126),
        border_width: 1.0,
        border_color: rgb(0xdadce0),
        shadows: Rc::from([]),
        title_fg: rgb(0x202126),
        title_size: 15.0,
        title_weight: 600,
        subtitle_fg: rgb(0x5f6368),
        subtitle_size: 13.0,
        subtitle_weight: 400,
        outline_style: BorderStyle::None,
        outline_width: px(0.0).into(),
        outline_offset: px(0.0).into(),
        outline_color: Rgba::new(0, 0, 0, 0),
        feedback: FeedbackSpec::default(),
        animations_enabled: !state.reduced_motion,
    };
    let (Ok(recipe), Ok(ctx)) = (
        state.styles.recipe("card"),
        build_resolve_context(state, scopes, &[]),
    ) else {
        return Ok(fallback);
    };
    let effective_variant = variant.filter(|v| recipe.variants.contains_key(*v));
    let mut sel = StateSelector::default();
    if interactive {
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
    let (Ok(root), Ok(title), Ok(subtitle)) = (
        resolve_with_layers(
            recipe,
            effective_variant,
            None,
            &StylePatch::default(),
            None,
            &ctx,
            &sel,
            None,
        ),
        resolve_with_layers(
            recipe,
            effective_variant,
            None,
            &StylePatch::default(),
            None,
            &ctx,
            &sel,
            Some("title"),
        ),
        resolve_with_layers(
            recipe,
            effective_variant,
            None,
            &StylePatch::default(),
            None,
            &ctx,
            &sel,
            Some("subtitle"),
        ),
    ) else {
        return Ok(fallback);
    };
    let radius = resolved_px(&root.radius, 12.0).get();
    let shadows = match &root.shadows {
        Resolved::Value(s) => Rc::clone(s),
        Resolved::Clear | Resolved::Unset => Rc::from([]),
    };
    let (outline_style, outline_width, outline_offset, outline_color) =
        focus_ring_from(focus_visible && interactive, false, &root);
    let state_opacity = match root.state_layer_opacity {
        Resolved::Value(o) => o,
        Resolved::Clear | Resolved::Unset => 0.0,
    };
    let feedback = FeedbackSpec {
        color: resolved_color(&root.state_layer_color, Rgba::new(0, 0, 0, 0)),
        state_opacity: if interactive { state_opacity } else { 0.0 },
        ripple: if interactive { root.ripple } else { None },
        radius: px(radius).into(),
        animations_enabled: !state.reduced_motion && interactive,
    };
    Ok(CardVisual {
        padding: resolved_px(&root.padding_top, 16.0).get(),
        gap: resolved_px(&root.gap, 10.0).get(),
        radius,
        bg: resolved_color(&root.background, rgb(0xffffff)),
        fg: resolved_color(&root.foreground, rgb(0x202126)),
        border_width: resolved_px(&root.border_width, 1.0).get(),
        border_color: resolved_color(&root.border_color, rgb(0xdadce0)),
        shadows,
        title_fg: resolved_color(&title.foreground, rgb(0x202126)),
        title_size: resolved_px(&title.font_size, 15.0).get(),
        title_weight: title.font_weight.unwrap_or(600),
        subtitle_fg: resolved_color(&subtitle.foreground, rgb(0x5f6368)),
        subtitle_size: resolved_px(&subtitle.font_size, 13.0).get(),
        subtitle_weight: subtitle.font_weight.unwrap_or(400),
        outline_style,
        outline_width,
        outline_offset,
        outline_color,
        feedback,
        animations_enabled: !state.reduced_motion,
    })
}

/// Surface container card adapting to the active design pack (`"card"` recipe).
pub struct Card {
    title: Option<Property<SharedString>>,
    subtitle: Option<Property<SharedString>>,
    variant: Option<String>,
    disabled: Property<bool>,
    children: Vec<AnyElement>,
    on_press: Option<PressCallback>,
    theme: Option<ThemeRuntime>,
}

impl Default for Card {
    fn default() -> Self {
        Self::new()
    }
}

impl Card {
    /// Creates an empty card with default (`"outlined"`) styling.
    pub fn new() -> Self {
        Self {
            title: None,
            subtitle: None,
            variant: None,
            disabled: Property::from(false),
            children: Vec::new(),
            on_press: None,
            theme: None,
        }
    }

    /// Sets an optional card title rendered at the top of the card.
    pub fn title(mut self, title: impl Into<Property<SharedString>>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Sets an optional card subtitle rendered beneath the title.
    pub fn subtitle(mut self, subtitle: impl Into<Property<SharedString>>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    /// Selects a card variant (`"outlined"`, `"elevated"`, or `"filled"`).
    pub fn variant(mut self, variant: impl Into<String>) -> Self {
        self.variant = Some(variant.into());
        self
    }

    /// Disables pointer and keyboard activation when [`Self::on_press`] is set.
    pub fn disabled(mut self, disabled: impl Into<Property<bool>>) -> Self {
        self.disabled = disabled.into();
        self
    }

    /// Appends a child element to the card body.
    pub fn child(mut self, child: impl IntoElement) -> Self {
        self.children.push(child.into_element());
        self
    }

    /// Makes the card interactive and registers a press callback.
    pub fn on_press(mut self, f: impl Fn(&mut Context<'_>) -> Result<()> + 'static) -> Self {
        self.on_press = Some(Rc::new(f));
        self
    }

    /// Binds this card to an explicit [`ThemeRuntime`].
    pub fn theme(mut self, theme: ThemeRuntime) -> Self {
        self.theme = Some(theme);
        self
    }
}

impl Render for Card {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_runtime(cx, self.theme);
        let ancestor_scopes = resolve_scope_stack(cx).unwrap_or_else(|| Rc::from([]));
        let interactive = self.on_press.is_some();
        let hovered = cx.signal(false);
        let pressed = cx.signal(false);
        let focus_visible = cx.signal(false);
        let variant = self.variant;

        let disabled_prop = self.disabled;
        let is_disabled = cx
            .derived({
                let disabled_prop = disabled_prop.clone();
                move |r| Ok(r.read_prop(&disabled_prop)?)
            })
            .expect("card disabled");

        let visual = cx
            .derived(move |r| {
                let dis = *r.read(is_disabled)?;
                compute_card_visual(
                    r,
                    runtime,
                    &ancestor_scopes,
                    variant.as_deref(),
                    interactive && !dis,
                    !dis && *r.read(hovered)?,
                    !dis && *r.read(pressed)?,
                    !dis && *r.read(focus_visible)?,
                )
            })
            .expect("card visual");
        let initial = cx.read(visual).expect("card visual").clone();
        let timing = if initial.animations_enabled {
            Transition::new(Duration::from_millis(160)).ease_out()
        } else {
            Transition::new(Duration::ZERO)
        };

        let mut card = div()
            .relative()
            .overflow_hidden()
            .flex()
            .flex_col()
            .items_stretch()
            .p(Property::from_signal(visual, |v| {
                AbsoluteLength::from(px(v.padding))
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
            .border(Property::from_signal(visual, |v| {
                AbsoluteLength::from(px(v.border_width))
            }))
            .border_style(BorderStyle::Solid)
            .border_color(Property::from_signal(visual, |v| v.border_color))
            .shadow(Property::from_signal(visual, |v| Rc::clone(&v.shadows)))
            .outline_style(Property::from_signal(visual, |v| v.outline_style))
            .outline_width(Property::from_signal(visual, |v| v.outline_width))
            .outline_offset(Property::from_signal(visual, |v| v.outline_offset))
            .outline_color(Property::from_signal(visual, |v| v.outline_color))
            .transition(
                [
                    TransitionProperty::BackgroundColor,
                    TransitionProperty::BorderColor,
                    TransitionProperty::BoxShadow,
                ],
                timing,
            );

        if let Some(on_press) = self.on_press {
            let fb_spec = cx.derived(move |r| Ok(r.read(visual)?.feedback)).ok();
            let feedback = fb_spec.and_then(|s| FeedbackLayer::mount(cx, s, pressed).ok());
            let press = Pressable::new(move |cx| {
                if *cx.read(is_disabled)? {
                    return Ok(());
                }
                on_press(cx)
            })
            .pressed_signal(pressed);
            card = card
                .cursor(disabled_prop.clone().map(|d| {
                    if d {
                        Cursor::NotAllowed
                    } else {
                        Cursor::Pointer
                    }
                }))
                .role(Role::Button)
                .disabled(disabled_prop.clone())
                .tab_stop(disabled_prop.map(|d| !d))
                .on_hover(move |entered, cx| cx.set(hovered, entered))
                .on_focus_visible(move |visible, cx| cx.set(focus_visible, visible))
                .pressable(press);
            if let Some(title) = self.title.as_ref() {
                card = card.label(title.clone());
            }
            if let Some(layer) = feedback {
                card = layer.attach_pointer(card);
                card = layer.attach_layers(card, initial.animations_enabled);
            }
        }

        if self.title.is_some() || self.subtitle.is_some() {
            let mut header = div().flex().flex_col().gap(px(2.0));
            if let Some(title) = self.title {
                header = header.child(
                    text(title)
                        .text_color(Property::from_signal(visual, |v| v.title_fg))
                        .text_size(Property::from_signal(visual, |v| {
                            AbsoluteLength::from(px(v.title_size))
                        }))
                        .font_weight(Property::from_signal(visual, |v| v.title_weight)),
                );
            }
            if let Some(subtitle) = self.subtitle {
                header = header.child(
                    text(subtitle)
                        .text_color(Property::from_signal(visual, |v| v.subtitle_fg))
                        .text_size(Property::from_signal(visual, |v| {
                            AbsoluteLength::from(px(v.subtitle_size))
                        }))
                        .font_weight(Property::from_signal(visual, |v| v.subtitle_weight)),
                );
            }
            card = card.child(header);
        }

        for child in self.children {
            card = card.child(child);
        }

        card
    }
}
