//! Structured list row [`ListItem`] widget built on Solor primitives and [`crate::WidgetTheme`].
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
    appearance::{
        ListItemSpec, ListItemState, ListItemStyle, WidgetThemeRuntime, resolve_widget_theme,
    },
};

type PressCallback = Rc<dyn Fn(&mut Context<'_>) -> Result<()>>;
type StyleCustomizer =
    Rc<dyn Fn(&mut ListItemStyle, ListItemState, &ReadContext<'_>) -> Result<()>>;
type ListItemDecorator = Box<dyn FnOnce(Div, Signal<ListItemState>, &mut Context<'_>) -> Div>;

/// Structured list row supporting zero-theme rendering, direct [`solor::Styled`] overrides,
/// per-state [`.style_with`](Self::style_with) customization, [`.decorate`](Self::decorate) hooks,
/// and pluggable [`crate::WidgetTheme`] packs.
pub struct ListItem {
    headline: Property<SharedString>,
    overline: Option<Property<SharedString>>,
    supporting: Option<Property<SharedString>>,
    leading: Option<AnyElement>,
    trailing: Option<AnyElement>,
    variant: Option<SharedString>,
    selected: Property<bool>,
    disabled: Property<bool>,
    on_press: Option<PressCallback>,
    theme: Option<WidgetThemeRuntime>,
    user_style: Option<Box<StyleRefinement>>,
    style_customizer: Option<StyleCustomizer>,
    decorator: Option<ListItemDecorator>,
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
            variant: None,
            selected: Property::from(false),
            disabled: Property::from(false),
            on_press: None,
            theme: None,
            user_style: None,
            style_customizer: None,
            decorator: None,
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

    /// Selects an optional custom variant name interpreted by the active [`crate::WidgetTheme`].
    pub fn variant(mut self, variant: impl Into<SharedString>) -> Self {
        self.variant = Some(variant.into());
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

    /// Binds this list item to an explicit [`WidgetThemeRuntime`].
    pub fn theme(mut self, theme: WidgetThemeRuntime) -> Self {
        self.theme = Some(theme);
        self
    }

    /// Customizes the resolved [`ListItemStyle`] per interaction state in pure Rust.
    pub fn style_with(
        mut self,
        customize: impl Fn(&mut ListItemStyle, ListItemState) + 'static,
    ) -> Self {
        self.style_customizer = Some(Rc::new(move |style, state, _| {
            customize(style, state);
            Ok(())
        }));
        self
    }

    /// Reactive variant of [`Self::style_with`] with access to [`ReadContext`].
    pub fn style_with_cx(
        mut self,
        customize: impl Fn(&mut ListItemStyle, ListItemState, &ReadContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.style_customizer = Some(Rc::new(customize));
        self
    }

    /// Attaches a structural or custom-paint decorator to the row's root `Div`.
    pub fn decorate(
        mut self,
        decorate: impl FnOnce(Div, Signal<ListItemState>, &mut Context<'_>) -> Div + 'static,
    ) -> Self {
        self.decorator = Some(Box::new(decorate));
        self
    }
}

impl Styled for ListItem {
    fn style(&mut self) -> &mut StyleRefinement {
        self.user_style.get_or_insert_with(Default::default)
    }
}

impl Render for ListItem {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let theme_runtime = resolve_widget_theme(cx, self.theme);
        let interactive = self.on_press.is_some();
        let initial_selected = self.selected.read_in(cx).unwrap_or(false);
        let initial_disabled = self.disabled.read_in(cx).unwrap_or(false);
        let interaction = cx.signal(ListItemState {
            interactive,
            selected: initial_selected,
            disabled: initial_disabled,
            ..ListItemState::default()
        });

        let variant = self.variant;
        let selected_prop = self.selected;
        let disabled_prop = self.disabled;
        let style_customizer = self.style_customizer;

        let visual = cx
            .derived({
                let variant = variant.clone();
                let selected_prop = selected_prop.clone();
                let disabled_prop = disabled_prop.clone();
                let style_customizer = style_customizer.clone();
                move |r| {
                    let selected = r.read_prop(&selected_prop)?;
                    let disabled = r.read_prop(&disabled_prop)?;
                    let raw = *r.read(interaction)?;
                    let state = ListItemState {
                        interactive,
                        selected,
                        hovered: interactive && !disabled && raw.hovered,
                        pressed: interactive && !disabled && raw.pressed,
                        focused: interactive && !disabled && raw.focused,
                        disabled,
                    };
                    let spec = ListItemSpec {
                        variant: variant.as_deref(),
                        interactive,
                    };
                    let mut style = if let Some(rt) = theme_runtime {
                        let ts = r.read(rt.state_signal())?;
                        let mut s = ts.theme.list_item_style(spec, state);
                        if ts.reduced_motion || disabled || !interactive {
                            s.feedback.animations_enabled = false;
                        }
                        s
                    } else {
                        ListItemStyle::unstyled(spec, state)
                    };
                    if let Some(custom) = &style_customizer {
                        custom(&mut style, state, r)?;
                    }
                    Ok(style)
                }
            })
            .expect("list item visual");

        let (reduced_motion, initial_theme) = match theme_runtime {
            Some(rt) => cx
                .read(rt.state_signal())
                .map(|s| (s.reduced_motion, Some(Rc::clone(&s.theme))))
                .unwrap_or((false, None)),
            None => (false, None),
        };
        let initial_style = cx.read(visual).expect("list item initial style").clone();

        let mut text_col = div().flex().flex_col().flex_1().min_w(px(0.0)).gap(px(2.0));
        if let Some(overline) = self.overline {
            text_col = text_col
                .child(text(overline).bind_base_style(visual, true, |v, s| v.apply_overline(s)));
        }
        text_col = text_col.child(text(self.headline.clone()).bind_base_style(
            visual,
            true,
            |v, s| v.apply_headline(s),
        ));
        if let Some(supporting) = self.supporting {
            text_col = text_col.child(
                text(supporting).bind_base_style(visual, true, |v, s| v.apply_supporting(s)),
            );
        }

        let mut row = div()
            .overflow_hidden()
            .bind_base_style(visual, true, |v, s| v.apply_root(s));
        if let Some(user_style) = self.user_style {
            row.style().refine(&user_style);
        }
        if !reduced_motion {
            row = row.transition(
                [TransitionProperty::BackgroundColor],
                Transition::new(Duration::from_millis(140)).ease_out(),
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

            row = row
                .role(Role::Button)
                .label(self.headline)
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

            let needs_feedback = theme_runtime.is_some()
                || style_customizer.is_some()
                || initial_style.feedback.ripple.is_some()
                || initial_style.feedback.has_state_layer();
            if needs_feedback {
                let fb = LazyFeedback::new(cx);
                let fb_down = fb.clone();
                row = row.on_pointer_down(move |event, cx| {
                    if event.is_primary_action() {
                        let spec = cx.read(visual)?.feedback;
                        fb_down.begin(spec, Some(event.local_position()), cx)?;
                    }
                    Ok(())
                });
                row = fb.attach(
                    row,
                    visual,
                    |s| s.feedback,
                    move |cx| Ok(cx.read(interaction)?.pressed),
                    cx,
                );
            }
        }

        if let Some(leading) = self.leading {
            row = row.child(leading);
        }
        row = row.child(text_col);
        if let Some(trailing) = self.trailing {
            row = row.child(trailing);
        }

        if let Some(theme) = initial_theme {
            let spec = ListItemSpec {
                variant: variant.as_deref(),
                interactive,
            };
            row = theme.decorate_list_item(row, spec, interaction, visual, cx);
        }
        if let Some(decorate) = self.decorator {
            row = decorate(row, interaction, cx);
        }

        row
    }
}
