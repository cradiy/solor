//! Structured surface container [`Card`] widget built on Solor primitives and [`crate::WidgetTheme`].
use std::{rc::Rc, time::Duration};

use anyhow::Result;
use solor::{
    AnyElement, Context, Div, IntoElement, ReadContext, Render, SharedString, Signal,
    StyleRefinement, Styled, Transition, TransitionProperty, div, px, semantics::Role,
    style::Property, text,
};

use super::interaction::LazyFeedback;
use crate::{
    Interactive, Pressable,
    appearance::{CardSpec, CardState, CardStyle, WidgetThemeRuntime, resolve_widget_theme},
};

type PressCallback = Rc<dyn Fn(&mut Context<'_>) -> Result<()>>;
type StyleCustomizer = Rc<dyn Fn(&mut CardStyle, CardState, &ReadContext<'_>) -> Result<()>>;
type CardDecorator = Box<dyn FnOnce(Div, Signal<CardState>, &mut Context<'_>) -> Div>;

/// Surface container card supporting zero-theme rendering, direct [`solor::Styled`] overrides,
/// per-state [`.style_with`](Self::style_with) customization, [`.decorate`](Self::decorate) hooks,
/// and pluggable [`crate::WidgetTheme`] packs.
pub struct Card {
    title: Option<Property<SharedString>>,
    subtitle: Option<Property<SharedString>>,
    variant: Option<SharedString>,
    disabled: Property<bool>,
    children: Vec<AnyElement>,
    on_press: Option<PressCallback>,
    theme: Option<WidgetThemeRuntime>,
    user_style: Option<Box<StyleRefinement>>,
    style_customizer: Option<StyleCustomizer>,
    decorator: Option<CardDecorator>,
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
            user_style: None,
            style_customizer: None,
            decorator: None,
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

    /// Selects a card variant (`"outlined"`, `"elevated"`, `"filled"`, or custom).
    pub fn variant(mut self, variant: impl Into<SharedString>) -> Self {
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

    /// Binds this card to an explicit [`WidgetThemeRuntime`].
    pub fn theme(mut self, theme: WidgetThemeRuntime) -> Self {
        self.theme = Some(theme);
        self
    }

    /// Customizes the resolved [`CardStyle`] per interaction state in pure Rust.
    pub fn style_with(mut self, customize: impl Fn(&mut CardStyle, CardState) + 'static) -> Self {
        self.style_customizer = Some(Rc::new(move |style, state, _| {
            customize(style, state);
            Ok(())
        }));
        self
    }

    /// Reactive variant of [`Self::style_with`] with access to [`ReadContext`].
    pub fn style_with_cx(
        mut self,
        customize: impl Fn(&mut CardStyle, CardState, &ReadContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.style_customizer = Some(Rc::new(customize));
        self
    }

    /// Attaches a structural or custom-paint decorator to the card's root `Div`.
    pub fn decorate(
        mut self,
        decorate: impl FnOnce(Div, Signal<CardState>, &mut Context<'_>) -> Div + 'static,
    ) -> Self {
        self.decorator = Some(Box::new(decorate));
        self
    }
}

impl Styled for Card {
    fn style(&mut self) -> &mut StyleRefinement {
        self.user_style.get_or_insert_with(Default::default)
    }
}

impl Render for Card {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let theme_runtime = resolve_widget_theme(cx, self.theme);
        let interactive = self.on_press.is_some();
        let initial_disabled = self.disabled.read_in(cx).unwrap_or(false);
        let interaction = cx.signal(CardState {
            interactive,
            disabled: initial_disabled,
            ..CardState::default()
        });

        let variant = self.variant;
        let disabled_prop = self.disabled;
        let style_customizer = self.style_customizer;

        let visual = cx
            .derived({
                let variant = variant.clone();
                let disabled_prop = disabled_prop.clone();
                let style_customizer = style_customizer.clone();
                move |r| {
                    let disabled = r.read_prop(&disabled_prop)?;
                    let raw = *r.read(interaction)?;
                    let state = CardState {
                        interactive,
                        hovered: interactive && !disabled && raw.hovered,
                        pressed: interactive && !disabled && raw.pressed,
                        focused: interactive && !disabled && raw.focused,
                        disabled,
                    };
                    let spec = CardSpec {
                        variant: variant.as_deref(),
                        interactive,
                    };
                    let mut style = if let Some(rt) = theme_runtime {
                        let ts = r.read(rt.state_signal())?;
                        let mut s = ts.theme.card_style(spec, state);
                        if ts.reduced_motion || disabled || !interactive {
                            s.feedback.animations_enabled = false;
                        }
                        s
                    } else {
                        CardStyle::unstyled(spec, state)
                    };
                    if let Some(custom) = &style_customizer {
                        custom(&mut style, state, r)?;
                    }
                    Ok(style)
                }
            })
            .expect("card visual");

        let (reduced_motion, initial_theme) = match theme_runtime {
            Some(rt) => cx
                .read(rt.state_signal())
                .map(|s| (s.reduced_motion, Some(Rc::clone(&s.theme))))
                .unwrap_or((false, None)),
            None => (false, None),
        };
        let initial_style = cx.read(visual).expect("card initial style").clone();

        let mut card = div().bind_base_style(visual, true, |v, s| v.apply_root(s));
        if let Some(user_style) = self.user_style {
            card.style().refine(&user_style);
        }
        card =
            crate::appearance::attach_surface_backdrop(card, visual, |v| v.backdrop.as_ref(), cx);
        if !reduced_motion {
            let timing = Transition::new(Duration::from_millis(160)).ease_out();
            card = card.transition(
                [
                    TransitionProperty::BackgroundColor,
                    TransitionProperty::BorderColor,
                    TransitionProperty::BoxShadow,
                ],
                timing,
            );
        }

        if let Some(on_press) = self.on_press {
            let dis_press = disabled_prop.clone();
            let press = Pressable::new(move |cx| {
                if dis_press.read_in(cx)? {
                    return Ok(());
                }
                on_press(cx)
            })
            .on_pressed_change(move |is_pressed, cx| {
                let mut next = *cx.read(interaction)?;
                next.pressed = is_pressed;
                cx.set(interaction, next)
            });

            card = card
                .role(Role::Button)
                .disabled(disabled_prop.clone())
                .tab_stop(disabled_prop.map(|d| !d))
                .on_hover(move |entered, cx| {
                    let mut next = *cx.read(interaction)?;
                    next.hovered = entered;
                    cx.set(interaction, next)
                })
                .on_focus_visible(move |visible, cx| {
                    let mut next = *cx.read(interaction)?;
                    next.focused = visible;
                    cx.set(interaction, next)
                })
                .on_blur(move |cx| {
                    let mut next = *cx.read(interaction)?;
                    next.focused = false;
                    cx.set(interaction, next)
                })
                .pressable(press);

            if let Some(title) = self.title.as_ref() {
                card = card.label(title.clone());
            }

            let needs_feedback = theme_runtime.is_some()
                || style_customizer.is_some()
                || initial_style.feedback.ripple.is_some()
                || initial_style.feedback.has_state_layer();
            if needs_feedback {
                let fb = LazyFeedback::new(cx);
                let fb_down = fb.clone();
                card = card.on_pointer_down(move |event, cx| {
                    if event.is_primary_action() {
                        let spec = cx.read(visual)?.feedback;
                        fb_down.begin(spec, Some(event.local_position()), cx)?;
                    }
                    Ok(())
                });
                card = fb.attach(
                    card,
                    visual,
                    |s| s.feedback,
                    move |cx| Ok(cx.read(interaction)?.pressed),
                    cx,
                );
            }
        }

        if self.title.is_some() || self.subtitle.is_some() {
            let mut header = div().flex().flex_col().gap(px(2.0));
            if let Some(title) = self.title {
                header = header
                    .child(text(title).bind_base_style(visual, true, |v, s| v.apply_title(s)));
            }
            if let Some(subtitle) = self.subtitle {
                header = header.child(
                    text(subtitle).bind_base_style(visual, true, |v, s| v.apply_subtitle(s)),
                );
            }
            card = card.child(header);
        }

        for child in self.children {
            card = card.child(child);
        }

        if let Some(theme) = initial_theme {
            let spec = CardSpec {
                variant: variant.as_deref(),
                interactive,
            };
            card = theme.decorate_card(card, spec, interaction, visual, cx);
        }
        if let Some(decorate) = self.decorator {
            card = decorate(card, interaction, cx);
        }

        card
    }
}
