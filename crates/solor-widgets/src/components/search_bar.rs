//! Pill-adaptive [`SearchBar`] widget styled through the `"search_bar"` recipe.
//!
//! Renders a leading search icon, single-line editable text input bound to [`TextInputState`],
//! automatic clear button when non-empty, and an optional trailing slot (such as an avatar or
//! filter action). Adapts cleanly between Neutral (`40px`, 8px corners) and Material 3 (`56dp`,
//! full-pill `surface_container_high`).
use std::{rc::Rc, time::Duration};

use anyhow::Result;
use solor::{
    AbsoluteLength, AnyElement, Context, Fill, FocusHandle, IntoElement, Length, Pressable,
    ReadContext, Render, Rgba, SharedString, Signal, Styled, Transition, TransitionProperty, div,
    px, rgb,
    semantics::Role,
    style::{Background, BorderStyle, Cursor, PointerEvents, Property, WhiteSpace},
    text,
    text::{TextInputPurpose, TextInputState},
};

use super::shared::{
    build_resolve_context, focus_ring_from, resolve_with_layers, resolved_color, resolved_px,
};
use crate::{
    icon::{BuiltinIcon, IconContext, WidgetIcons, resolve_icons},
    style::{MaterialMode, Resolved, State, StateSelector, StylePatch},
    theme::{ThemeRuntime, ThemeScope, resolve_runtime, resolve_scope_stack},
};

type ChangeCallback = Rc<dyn Fn(&str, &mut Context<'_>) -> Result<()>>;

#[derive(Clone, Copy, Debug, PartialEq)]
struct SearchBarVisual {
    height: f32,
    pad_x: f32,
    gap: f32,
    radius: f32,
    bg: Rgba,
    fg: Rgba,
    font_size: f32,
    border_width: f32,
    border_color: Rgba,
    icon_fg: Rgba,
    placeholder_fg: Rgba,
    opacity: f32,
    outline_style: BorderStyle,
    outline_width: AbsoluteLength,
    outline_offset: AbsoluteLength,
    outline_color: Rgba,
    animations_enabled: bool,
}

#[allow(clippy::too_many_arguments)]
fn compute_search_bar_visual(
    r: &ReadContext<'_>,
    runtime: ThemeRuntime,
    scopes: &[ThemeScope],
    hovered: bool,
    focus_visible: bool,
    disabled: bool,
) -> Result<SearchBarVisual> {
    let state = r.read(runtime.state_signal())?;
    let fallback = SearchBarVisual {
        height: 40.0,
        pad_x: 12.0,
        gap: 8.0,
        radius: 8.0,
        bg: rgb(0xffffff),
        fg: rgb(0x1d1b20),
        font_size: 14.0,
        border_width: 1.0,
        border_color: rgb(0xdadce0),
        icon_fg: rgb(0x5f6368),
        placeholder_fg: rgb(0x6b7280),
        opacity: if disabled { 0.55 } else { 1.0 },
        outline_style: BorderStyle::None,
        outline_width: px(0.0).into(),
        outline_offset: px(0.0).into(),
        outline_color: Rgba::new(0, 0, 0, 0),
        animations_enabled: !state.reduced_motion && !disabled,
    };
    let (Ok(recipe), Ok(ctx)) = (
        state.styles.recipe("search_bar"),
        build_resolve_context(state, scopes, &[]),
    ) else {
        return Ok(fallback);
    };
    let mut sel = StateSelector::default();
    if disabled {
        sel.0.insert(State::Disabled);
    } else {
        if hovered {
            sel.0.insert(State::Hovered);
        }
        if focus_visible {
            sel.0.insert(State::FocusVisible);
        }
    }
    let (Ok(root), Ok(icon), Ok(placeholder)) = (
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
            Some("icon"),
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
            Some("placeholder"),
        ),
    ) else {
        return Ok(fallback);
    };
    let (outline_style, outline_width, outline_offset, outline_color) =
        focus_ring_from(focus_visible, disabled, &root);
    let opacity = match root.opacity {
        Resolved::Value(o) => o,
        Resolved::Clear | Resolved::Unset => {
            if disabled {
                0.55
            } else {
                1.0
            }
        }
    };
    Ok(SearchBarVisual {
        height: resolved_px(&root.height, 40.0).get(),
        pad_x: resolved_px(&root.padding_left, 12.0).get(),
        gap: resolved_px(&root.gap, 8.0).get(),
        radius: resolved_px(&root.radius, 8.0).get(),
        bg: resolved_color(&root.background, rgb(0xffffff)),
        fg: resolved_color(&root.foreground, rgb(0x1d1b20)),
        font_size: resolved_px(&root.font_size, 14.0).get(),
        border_width: resolved_px(&root.border_width, 0.0).get(),
        border_color: resolved_color(&root.border_color, Rgba::new(0, 0, 0, 0)),
        icon_fg: resolved_color(&icon.foreground, rgb(0x5f6368)),
        placeholder_fg: resolved_color(&placeholder.foreground, rgb(0x6b7280)),
        opacity,
        outline_style,
        outline_width,
        outline_offset,
        outline_color,
        animations_enabled: !state.reduced_motion && !disabled,
    })
}

/// Search bar widget adapting to the active design pack (`"search_bar"` recipe).
pub struct SearchBar {
    state: Signal<TextInputState>,
    placeholder: Property<SharedString>,
    disabled: Property<bool>,
    trailing: Option<AnyElement>,
    on_change: Option<ChangeCallback>,
    on_submit: Option<ChangeCallback>,
    icons: WidgetIcons,
    theme: Option<ThemeRuntime>,
}

impl SearchBar {
    /// Creates a search bar bound to `state`.
    pub fn new(state: Signal<TextInputState>) -> Self {
        Self {
            state,
            placeholder: Property::from(SharedString::from_static("Search")),
            disabled: Property::from(false),
            trailing: None,
            on_change: None,
            on_submit: None,
            icons: WidgetIcons::default(),
            theme: None,
        }
    }

    /// Sets the placeholder text displayed while the search query is empty.
    pub fn placeholder(mut self, text: impl Into<Property<SharedString>>) -> Self {
        self.placeholder = text.into();
        self
    }

    /// Disables editing and pointer interaction reactively.
    pub fn disabled(mut self, disabled: impl Into<Property<bool>>) -> Self {
        self.disabled = disabled.into();
        self
    }

    /// Sets an optional trailing slot (for example an avatar or filter button).
    pub fn trailing(mut self, element: impl IntoElement) -> Self {
        self.trailing = Some(element.into_element());
        self
    }

    /// Registers a callback invoked whenever the search query changes.
    pub fn on_change(mut self, f: impl Fn(&str, &mut Context<'_>) -> Result<()> + 'static) -> Self {
        self.on_change = Some(Rc::new(f));
        self
    }

    /// Registers a callback invoked when the user presses Enter to submit the query.
    pub fn on_submit(mut self, f: impl Fn(&str, &mut Context<'_>) -> Result<()> + 'static) -> Self {
        self.on_submit = Some(Rc::new(f));
        self
    }

    /// Binds this search bar to an explicit [`ThemeRuntime`].
    pub fn theme(mut self, theme: ThemeRuntime) -> Self {
        self.theme = Some(theme);
        self
    }
}

impl Render for SearchBar {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_runtime(cx, self.theme);
        let ancestor_scopes = resolve_scope_stack(cx).unwrap_or_else(|| Rc::from([]));
        let resolved_icons = resolve_icons(cx, &self.icons);
        let hovered = cx.signal(false);
        let focused = cx.signal(false);
        let focus_visible = cx.signal(false);
        let focus_handle = FocusHandle::new();
        let state_sig = self.state;
        let disabled_prop = self.disabled;

        let visual = cx
            .derived({
                let disabled_prop = disabled_prop.clone();
                move |r| {
                    let dis = r.read_prop(&disabled_prop)?;
                    let foc = !dis && (*r.read(focus_visible)? || *r.read(focused)?);
                    compute_search_bar_visual(
                        r,
                        runtime,
                        &ancestor_scopes,
                        !dis && *r.read(hovered)?,
                        foc,
                        dis,
                    )
                }
            })
            .expect("search bar visual");
        let initial = *cx.read(visual).expect("search bar visual");
        let timing = if initial.animations_enabled {
            Transition::new(Duration::from_millis(140)).ease_out()
        } else {
            Transition::new(Duration::ZERO)
        };

        let show_placeholder = cx
            .derived(move |r| {
                let s = r.read(state_sig)?;
                Ok(s.text().is_empty() && s.preedit().is_none())
            })
            .expect("search placeholder visibility");
        let show_clear = cx
            .derived({
                let dis = disabled_prop.clone();
                move |r| Ok(!r.read_prop(&dis)? && !r.read(state_sig)?.text().is_empty())
            })
            .expect("search clear visibility");

        let icon_fg = cx
            .derived(move |r| Ok(r.read(visual)?.icon_fg))
            .expect("search icon fg");
        let search_icon = resolved_icons.resolve(BuiltinIcon::Search);
        let clear_icon = resolved_icons.resolve(BuiltinIcon::Clear);
        let search_icon_ctx = IconContext {
            size: Property::from(Length::from(px(18.0))),
            color: icon_fg,
        };

        let on_change_key = self.on_change.clone();
        let on_submit_key = self.on_submit.clone();
        let dis_key = disabled_prop.clone();
        let editable = div()
            .relative()
            .flex()
            .flex_row()
            .flex_1()
            .min_w(px(0.0))
            .h_full()
            .items_center()
            .overflow_hidden()
            .cursor(disabled_prop.clone().map(
                |d| {
                    if d { Cursor::NotAllowed } else { Cursor::Text }
                },
            ))
            .role(Role::TextInput)
            .label(self.placeholder.clone())
            .disabled(disabled_prop.clone())
            .tab_stop(disabled_prop.clone().map(|d| !d))
            .track_focus(focus_handle)
            .text_input_with_purpose(state_sig, TextInputPurpose::Text)
            .on_focus(move |cx| cx.set(focused, true))
            .on_focus_visible(move |visible, cx| cx.set(focus_visible, visible))
            .on_blur(move |cx| {
                let _ = cx.set(focused, false);
                cx.set(focus_visible, false)
            })
            .on_key_down(move |event, cx| {
                if dis_key.read_in(cx)? {
                    return Ok(());
                }
                match event.key {
                    solor::keyboard::Key::Enter => {
                        if let Some(cb) = &on_submit_key {
                            let current = cx.read(state_sig)?.text().to_owned();
                            cb(&current, cx)?;
                        }
                    }
                    solor::keyboard::Key::Backspace => {
                        let before = cx.read(state_sig)?.text().len();
                        cx.update_in_place(state_sig, |s| s.backspace())?;
                        let after = cx.read(state_sig)?.text().to_owned();
                        if after.len() != before
                            && let Some(cb) = &on_change_key
                        {
                            cb(&after, cx)?;
                        }
                    }
                    solor::keyboard::Key::Character(ch)
                        if !event.modifiers.control && !event.modifiers.meta =>
                    {
                        let mut buf = [0u8; 4];
                        let s_ch = ch.encode_utf8(&mut buf);
                        cx.update_in_place(state_sig, |s| {
                            s.commit(s_ch);
                        })?;
                        if let Some(cb) = &on_change_key {
                            let current = cx.read(state_sig)?.text().to_owned();
                            cb(&current, cx)?;
                        }
                    }
                    _ => {}
                }
                Ok(())
            })
            .child(
                text(state_sig)
                    .w_full()
                    .white_space(WhiteSpace::Pre)
                    .text_color(Property::from_signal(visual, |v| v.fg))
                    .text_size(Property::from_signal(visual, |v| {
                        AbsoluteLength::from(px(v.font_size))
                    }))
                    .caret_color(Property::from_signal(visual, |v| v.fg)),
            )
            .child_when(show_placeholder, {
                let placeholder = self.placeholder;
                move || {
                    div()
                        .absolute()
                        .inset(px(0.0))
                        .flex()
                        .flex_row()
                        .items_center()
                        .overflow_hidden()
                        .pointer_events(PointerEvents::None)
                        .child(
                            text(placeholder.clone())
                                .whitespace_nowrap()
                                .text_color(Property::from_signal(visual, |v| v.placeholder_fg))
                                .text_size(Property::from_signal(visual, |v| {
                                    AbsoluteLength::from(px(v.font_size))
                                })),
                        )
                }
            });

        let on_change_clear = self.on_change;
        let mut bar = div()
            .flex()
            .flex_row()
            .w_full()
            .items_center()
            .h(Property::from_signal(visual, |v| {
                Length::from(px(v.height))
            }))
            .px(Property::from_signal(visual, |v| {
                AbsoluteLength::from(px(v.pad_x))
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
            .border(Property::from_signal(visual, |v| {
                AbsoluteLength::from(px(v.border_width))
            }))
            .border_style(BorderStyle::Solid)
            .border_color(Property::from_signal(visual, |v| v.border_color))
            .opacity(Property::from_signal(visual, |v| v.opacity))
            .outline_style(Property::from_signal(visual, |v| v.outline_style))
            .outline_width(Property::from_signal(visual, |v| v.outline_width))
            .outline_offset(Property::from_signal(visual, |v| v.outline_offset))
            .outline_color(Property::from_signal(visual, |v| v.outline_color))
            .transition(
                [
                    TransitionProperty::BackgroundColor,
                    TransitionProperty::BorderColor,
                ],
                timing,
            )
            .on_hover(move |entered, cx| cx.set(hovered, entered))
            .on_pointer_down({
                let dis = disabled_prop.clone();
                move |_, cx| {
                    if !dis.read_in(cx)? {
                        cx.focus(focus_handle)?;
                    }
                    Ok(())
                }
            })
            .child(search_icon.render(&search_icon_ctx, cx))
            .child(editable)
            .child_when(show_clear, move || {
                let clear_icon = clear_icon.clone();
                let on_change_clear = on_change_clear.clone();
                let clear_press = Pressable::new(move |cx| {
                    cx.update_in_place(state_sig, |s| {
                        s.edit_transaction(|s| {
                            s.select_all();
                            s.commit("");
                        });
                    })?;
                    if let Some(cb) = &on_change_clear {
                        cb("", cx)?;
                    }
                    cx.focus(focus_handle)
                });
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(28.0))
                    .h(px(28.0))
                    .rounded(px(999.0))
                    .cursor(Cursor::Pointer)
                    .role(Role::Button)
                    .label(SharedString::from_static("Clear search"))
                    .pressable(clear_press)
                    .child(solor::component(move |cx| {
                        let ctx = IconContext {
                            size: Property::from(Length::from(px(14.0))),
                            color: icon_fg,
                        };
                        clear_icon.render(&ctx, cx)
                    }))
            });

        if let Some(trailing) = self.trailing {
            bar = bar.child(trailing);
        }

        bar
    }
}
