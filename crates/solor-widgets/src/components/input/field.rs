//! Core editing logic and customizable components for [`TextInput`] and [`TextArea`].
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

use anyhow::Result;
use solor::{
    AbsoluteLength, AnyElement, Context, Div, Fill, FocusHandle, IntoElement, Length, Pixels,
    ReadContext, Render, Rgba, ScrollHandle, SharedString, Signal, StyleRefinement, Styled,
    Transition, TransitionProperty, div,
    keyboard::{Key, KeyDownContext, KeyEvent, NamedKey},
    layout::{Origin, Size},
    percent, px,
    semantics::Role,
    style::{Background, Cursor, PointerEvents, Property, WhiteSpace},
    text,
    text::{
        CaretMove, TextInputAction, TextInputEvent, TextInputPurpose, TextInputState, TextSelection,
    },
};

use super::super::shared::key_context;
use super::{
    adornment::InputAdornment,
    resize::{ResizeLimits, ResizeTracker, ResizedSize, TextAreaResize},
};
use crate::{
    Interactive, Pressable,
    appearance::{
        DEFAULT_TRANSITION_DURATION, InputSpec, InputState, InputStyle, WidgetThemeRuntime,
        attach_surface_backdrop, resolve_widget_theme,
    },
    icon::{BuiltinIcon, IconContext, IconSource, WidgetIcons, resolve_icons},
    scrollbar,
    style::{ControlSize, FieldChrome, LabelPlacement},
};

type ChangeCallback = Rc<dyn Fn(&str, &mut Context<'_>) -> Result<()>>;
type SubmitCallback = Rc<dyn Fn(&str, &mut Context<'_>) -> Result<()>>;
type PressCallback = Rc<dyn Fn(&mut Context<'_>) -> Result<()>>;
type StyleCustomizer = Rc<dyn Fn(&mut InputStyle, InputState, &ReadContext<'_>) -> Result<()>>;
type InputDecorator = Box<dyn FnOnce(Div, Signal<InputState>, &mut Context<'_>) -> Div>;

/// Operating mode for [`TextInput`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextInputMode {
    /// Single-line plain text input.
    #[default]
    Text,
    /// Single-line masked password input.
    Password,
}

/// Optional validation helper passed cleanly when composing forms.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InputValidation {
    /// Whether the field is currently in an invalid state.
    pub invalid: bool,
    /// Optional descriptive error message paired with the invalid state.
    pub message: Option<SharedString>,
}

impl InputValidation {
    /// Marks the input as valid with no error message.
    pub fn valid() -> Self {
        Self::default()
    }

    /// Marks the input as invalid with a descriptive message.
    pub fn invalid(message: impl Into<SharedString>) -> Self {
        Self {
            invalid: true,
            message: Some(message.into()),
        }
    }
}

#[derive(Clone)]
struct KeyHandlerConfig {
    state: Signal<TextInputState>,
    multiline: bool,
    allow_newlines: bool,
    disabled_prop: Property<bool>,
    read_only_prop: Property<bool>,
    edit_blocked: Signal<bool>,
    max_length: Option<usize>,
    preferred_x: Rc<Cell<Option<f32>>>,
    on_change: Option<ChangeCallback>,
    on_submit: Option<SubmitCallback>,
}

fn sanitize_for_mode(raw: &str, multiline: bool) -> String {
    if multiline {
        raw.replace("\r\n", "\n").replace('\r', "\n")
    } else {
        raw.chars().filter(|c| *c != '\r' && *c != '\n').collect()
    }
}

fn clamp_insertion(
    current: &str,
    selection: TextSelection,
    inserted: &str,
    max_length: Option<usize>,
) -> String {
    let Some(limit) = max_length else {
        return inserted.to_owned();
    };
    let range = selection.range();
    let current_chars = current.chars().count();
    let replaced_chars = current[range].chars().count();
    let remaining = limit.saturating_sub(current_chars.saturating_sub(replaced_chars));
    inserted.chars().take(remaining).collect()
}

fn apply_committed_edit(
    cx: &mut Context<'_>,
    cfg: &KeyHandlerConfig,
    coalesce: bool,
    edit: impl FnOnce(&mut TextInputState),
) -> Result<()> {
    let changed = cx.update_in_place(cfg.state, |s| {
        let before = s.text_revision();
        if coalesce {
            edit(s)
        } else {
            s.edit_transaction(edit)
        }
        before != s.text_revision()
    })?;
    if changed && let Some(cb) = &cfg.on_change {
        let after = cx.read(cfg.state)?.text().to_owned();
        cb(&after, cx)?;
    }
    Ok(())
}

fn insert_text(
    cx: &mut Context<'_>,
    cfg: &KeyHandlerConfig,
    raw: &str,
    coalesce: bool,
) -> Result<()> {
    let text = sanitize_for_mode(raw, cfg.allow_newlines);
    if text.is_empty() {
        return Ok(());
    }
    let state = cx.read(cfg.state)?;
    let bounded = clamp_insertion(state.text(), state.selection(), &text, cfg.max_length);
    if bounded.is_empty() && state.selection().range().is_empty() {
        return Ok(());
    }
    apply_committed_edit(cx, cfg, coalesce, |s| s.commit(&bounded))
}

fn handle_text_input_event(
    event: &TextInputEvent,
    cx: &mut Context<'_>,
    cfg: &KeyHandlerConfig,
    is_password: bool,
    ime_enabled: Signal<bool>,
) -> Result<bool> {
    match event {
        TextInputEvent::Commit(raw) => {
            let blocked_password_ime =
                is_password && cx.read(cfg.state)?.is_masked() && !*cx.read(ime_enabled)?;
            if !*cx.read(cfg.edit_blocked)? && !blocked_password_ime {
                cfg.preferred_x.set(None);
                if raw.is_empty() {
                    apply_committed_edit(cx, cfg, false, |s| s.commit(""))?;
                } else {
                    insert_text(cx, cfg, raw, false)?;
                }
            }
            if cx.read(cfg.state)?.preedit().is_some() {
                cx.update_in_place(cfg.state, TextInputState::cancel_preedit)?;
            }
            Ok(true)
        }
        TextInputEvent::DeleteSurrounding { before, after } => {
            if is_password || !*cx.read(ime_enabled)? || *cx.read(cfg.edit_blocked)? {
                return Ok(false);
            }
            cfg.preferred_x.set(None);
            let changed = cx.update_in_place(cfg.state, |s| -> Result<bool> {
                let rev = s.text_revision();
                s.delete_surrounding(*before, *after)?;
                Ok(rev != s.text_revision())
            })??;
            if changed && let Some(cb) = &cfg.on_change {
                let after_text = cx.read(cfg.state)?.text().to_owned();
                cb(&after_text, cx)?;
            }
            Ok(true)
        }
        TextInputEvent::Preedit(_) => Ok(false),
    }
}

fn handle_paste(cx: &mut KeyDownContext<'_>, cfg: &KeyHandlerConfig) -> Result<()> {
    let cfg = cfg.clone();
    cx.paste_styled(move |content, cx| {
        if *cx.read(cfg.edit_blocked)? || cx.read(cfg.state)?.preedit().is_some() {
            return Ok(());
        }
        cfg.preferred_x.set(None);
        match content {
            solor::clipboard::ClipboardText::Plain(text) => insert_text(cx, &cfg, &text, false),
            solor::clipboard::ClipboardText::Styled(fragment) => {
                let state = cx.read(cfg.state)?;
                let normalized = sanitize_for_mode(fragment.text(), cfg.allow_newlines);
                if normalized.is_empty() {
                    return Ok(());
                }
                let text =
                    clamp_insertion(state.text(), state.selection(), &normalized, cfg.max_length);
                let fragment = super::paste::fit(fragment, text, cfg.allow_newlines)?;
                apply_committed_edit(cx, &cfg, false, |s| s.commit_styled(&fragment))
            }
        }
    })
}

fn handle_key_down(
    event: &KeyEvent,
    cx: &mut KeyDownContext<'_>,
    cfg: &KeyHandlerConfig,
) -> Result<()> {
    if cfg.disabled_prop.read_in(cx)? {
        return Ok(());
    }
    if cx.read(cfg.state)?.preedit().is_some() {
        return Ok(());
    }
    let read_only = cfg.read_only_prop.read_in(cx)?;
    let is_masked = cx.read(cfg.state)?.is_masked();
    let mods = event.modifiers;

    let secondary_shortcut = mods.is_secondary_shortcut();
    let word_jump = mods.is_word_modifier();
    let line_jump = mods.is_line_modifier();

    if secondary_shortcut
        && !matches!(
            event.key,
            Key::ArrowLeft
                | Key::ArrowRight
                | Key::ArrowUp
                | Key::ArrowDown
                | Key::Backspace
                | Key::Delete
        )
    {
        let normalized_key = match &event.key {
            Key::Character(ch) => Key::Character(ch.to_ascii_lowercase()),
            other => other.clone(),
        };
        match normalized_key {
            Key::Character('a') if !mods.shift => {
                cfg.preferred_x.set(None);
                cx.update_in_place(cfg.state, TextInputState::select_all)?;
            }
            Key::Character(ch @ ('c' | 'x')) if !mods.shift => {
                if !is_masked {
                    let selected = cx.read(cfg.state)?.selected_styled_text();
                    if !selected.text().is_empty() {
                        let write = if selected.runs().is_some() {
                            cx.clipboard().write_styled(selected.clone())
                        } else {
                            cx.clipboard().write_text_async(selected.text())
                        };
                        if ch == 'x' && !read_only {
                            let cfg = cfg.clone();
                            let state = cx.read(cfg.state)?;
                            let selection = state.selection();
                            let revision = state.text_revision();
                            cx.after_clipboard_write(write, move |cx| {
                                let state = cx.read(cfg.state)?;
                                if state.text_revision() == revision
                                    && state.selection() == selection
                                    && state.preedit().is_none()
                                    && !state.is_masked()
                                    && state.selected_styled_text() == selected
                                    && !*cx.read(cfg.edit_blocked)?
                                {
                                    cfg.preferred_x.set(None);
                                    apply_committed_edit(cx, &cfg, false, |s| s.commit(""))?;
                                }
                                Ok(())
                            })?;
                        } else {
                            cx.spawn(move |_| write);
                        }
                    }
                }
            }
            Key::Character('v') if !mods.shift => {
                if !read_only {
                    cfg.preferred_x.set(None);
                    handle_paste(cx, cfg)?;
                }
            }
            Key::Character(ch @ ('z' | 'y')) if !mods.shift || ch == 'z' => {
                if !read_only {
                    cfg.preferred_x.set(None);
                    let changed = cx.update_in_place(cfg.state, |s| {
                        let before = s.text_revision();
                        if mods.shift || ch == 'y' {
                            s.redo();
                        } else {
                            s.undo();
                        }
                        before != s.text_revision()
                    })?;
                    if changed && let Some(cb) = &cfg.on_change {
                        let value = cx.read(cfg.state)?.text().to_owned();
                        cb(&value, cx)?;
                    }
                }
            }
            Key::Named(NamedKey::Enter) if cfg.multiline => {
                if let Some(cb) = &cfg.on_submit {
                    let current = cx.read(cfg.state)?.text().to_owned();
                    cb(&current, cx)?;
                }
            }
            Key::Named(NamedKey::Home) => {
                cfg.preferred_x.set(None);
                cx.update_in_place(cfg.state, |s| {
                    if mods.shift {
                        s.extend_selection(CaretMove::Start);
                    } else {
                        s.move_caret(CaretMove::Start);
                    }
                })?;
            }
            Key::Named(NamedKey::End) => {
                cfg.preferred_x.set(None);
                cx.update_in_place(cfg.state, |s| {
                    if mods.shift {
                        s.extend_selection(CaretMove::End);
                    } else {
                        s.move_caret(CaretMove::End);
                    }
                })?;
            }
            _ => return Ok(()),
        }
        cx.prevent_default();
        return Ok(());
    }

    match &event.key {
        Key::Character(ch) if !mods.control && !mods.meta && !mods.alt && !ch.is_control() => {
            if !read_only && !(is_masked && event.repeat) {
                cfg.preferred_x.set(None);
                let mut buf = [0; 4];
                insert_text(cx, cfg, ch.encode_utf8(&mut buf), true)?;
            }
        }
        Key::Text(value)
            if !mods.control && !mods.meta && !mods.alt && !value.chars().any(char::is_control) =>
        {
            if !read_only && !(is_masked && event.repeat) {
                cfg.preferred_x.set(None);
                insert_text(cx, cfg, value, true)?;
            }
        }
        Key::Named(NamedKey::Enter) if !mods.control && !mods.meta && !mods.alt => {
            if cfg.allow_newlines {
                if !read_only {
                    cfg.preferred_x.set(None);
                    insert_text(cx, cfg, "\n", false)?;
                }
            } else if let Some(cb) = &cfg.on_submit {
                let current = cx.read(cfg.state)?.text().to_owned();
                cb(&current, cx)?;
            } else {
                return Ok(());
            }
        }
        Key::Named(NamedKey::ArrowUp) if line_jump => {
            cfg.preferred_x.set(None);
            cx.update_in_place(cfg.state, |s| {
                if mods.shift {
                    s.extend_selection(CaretMove::Start);
                } else {
                    s.move_caret(CaretMove::Start);
                }
            })?;
        }
        Key::Named(NamedKey::ArrowDown) if line_jump => {
            cfg.preferred_x.set(None);
            cx.update_in_place(cfg.state, |s| {
                if mods.shift {
                    s.extend_selection(CaretMove::End);
                } else {
                    s.move_caret(CaretMove::End);
                }
            })?;
        }
        Key::Named(NamedKey::ArrowUp)
            if cfg.multiline && !mods.control && !mods.meta && !mods.alt =>
        {
            let prev = cfg.preferred_x.get();
            if let Some(next_x) = cx.move_caret_vertical(cfg.state, -1, mods.shift, prev)? {
                cfg.preferred_x.set(Some(next_x));
            } else {
                cx.update_in_place(cfg.state, |s| {
                    if mods.shift {
                        s.extend_selection(CaretMove::Start);
                    } else {
                        s.move_caret(CaretMove::Start);
                    }
                })?;
            }
        }
        Key::Named(NamedKey::ArrowDown)
            if cfg.multiline && !mods.control && !mods.meta && !mods.alt =>
        {
            let prev = cfg.preferred_x.get();
            if let Some(next_x) = cx.move_caret_vertical(cfg.state, 1, mods.shift, prev)? {
                cfg.preferred_x.set(Some(next_x));
            } else {
                cx.update_in_place(cfg.state, |s| {
                    if mods.shift {
                        s.extend_selection(CaretMove::End);
                    } else {
                        s.move_caret(CaretMove::End);
                    }
                })?;
            }
        }
        &Key::ArrowLeft | &Key::ArrowRight
            if line_jump || word_jump || (!mods.control && !mods.meta && !mods.alt) =>
        {
            cfg.preferred_x.set(None);
            let movement = match event.key {
                Key::ArrowLeft if line_jump => {
                    if cfg.multiline {
                        CaretMove::LineStart
                    } else {
                        CaretMove::Start
                    }
                }
                Key::ArrowRight if line_jump => {
                    if cfg.multiline {
                        CaretMove::LineEnd
                    } else {
                        CaretMove::End
                    }
                }
                Key::ArrowLeft if word_jump => CaretMove::PreviousWord,
                Key::ArrowRight if word_jump => CaretMove::NextWord,
                Key::ArrowLeft => CaretMove::Previous,
                _ => CaretMove::Next,
            };
            cx.update_in_place(cfg.state, |s| {
                if mods.shift {
                    s.extend_selection(movement);
                } else {
                    s.move_caret(movement);
                }
            })?;
        }
        &Key::Home | &Key::End if !mods.control && !mods.meta && !mods.alt => {
            cfg.preferred_x.set(None);
            let movement = match event.key {
                Key::Home => {
                    if cfg.multiline {
                        CaretMove::LineStart
                    } else {
                        CaretMove::Start
                    }
                }
                _ => {
                    if cfg.multiline {
                        CaretMove::LineEnd
                    } else {
                        CaretMove::End
                    }
                }
            };
            cx.update_in_place(cfg.state, |s| {
                if mods.shift {
                    s.extend_selection(movement);
                } else {
                    s.move_caret(movement);
                }
            })?;
        }
        &Key::Backspace if line_jump || word_jump || (!mods.control && !mods.meta && !mods.alt) => {
            if !read_only {
                cfg.preferred_x.set(None);
                apply_committed_edit(cx, cfg, !word_jump && !line_jump, |s| {
                    if s.selection().range().is_empty() {
                        if line_jump {
                            s.extend_selection(if cfg.multiline {
                                CaretMove::LineStart
                            } else {
                                CaretMove::Start
                            });
                        } else if word_jump {
                            s.extend_selection(CaretMove::PreviousWord);
                        }
                    }
                    s.backspace();
                })?;
            }
        }
        &Key::Delete if line_jump || word_jump || (!mods.control && !mods.meta && !mods.alt) => {
            if !read_only {
                cfg.preferred_x.set(None);
                apply_committed_edit(cx, cfg, !word_jump && !line_jump, |s| {
                    if s.selection().range().is_empty() {
                        if line_jump {
                            s.extend_selection(if cfg.multiline {
                                CaretMove::LineEnd
                            } else {
                                CaretMove::End
                            });
                        } else if word_jump {
                            s.extend_selection(CaretMove::NextWord);
                        }
                    }
                    s.delete_forward();
                })?;
            }
        }
        _ => return Ok(()),
    }

    cx.prevent_default();
    Ok(())
}

fn clear_input_state(
    cx: &mut Context<'_>,
    state: Signal<TextInputState>,
    preferred_x: &Rc<Cell<Option<f32>>>,
    on_change: &Option<ChangeCallback>,
    focus_handle: FocusHandle,
) -> Result<()> {
    preferred_x.set(None);
    if !cx.read(state)?.text().is_empty() {
        cx.update_in_place(state, |s| {
            s.edit_transaction(|s| {
                s.select_all();
                s.commit("");
            })
        })?;
        if let Some(cb) = on_change {
            cb("", cx)?;
        }
    }
    cx.focus(focus_handle)
}

/// Customizable single-line text or password input widget supporting zero-theme unstyled
/// rendering, direct [`solor::Styled`] overrides, [`.style_with`](Self::style_with) /
/// [`.style_with_cx`](Self::style_with_cx), [`.decorate`](Self::decorate), and pluggable
/// [`crate::WidgetTheme`] packs.
pub struct TextInput {
    state: Signal<TextInputState>,
    mode: TextInputMode,
    floating_label: Option<Property<SharedString>>,
    placeholder: Property<SharedString>,
    accessible_label: Option<Property<SharedString>>,
    disabled: Property<bool>,
    read_only: Property<bool>,
    invalid: Property<bool>,
    max_length: Option<usize>,
    clearable: bool,
    password_toggle: bool,
    password_ime: bool,
    mask_char: Option<char>,
    purpose: TextInputPurpose,
    submit_action: Option<TextInputAction>,
    auto_focus: bool,
    focus_handle: Option<FocusHandle>,
    on_change: Option<ChangeCallback>,
    on_submit: Option<SubmitCallback>,
    on_focus: Option<PressCallback>,
    on_blur: Option<PressCallback>,
    icons: WidgetIcons,
    leading: Vec<InputAdornment>,
    trailing: Vec<InputAdornment>,
    full_width: bool,
    variant: Option<SharedString>,
    size: ControlSize,
    theme: Option<WidgetThemeRuntime>,
    transition_duration: Duration,
    user_style: Option<Box<StyleRefinement>>,
    style_customizer: Option<StyleCustomizer>,
    decorator: Option<InputDecorator>,
}

/// Customizable multiline text editor with optional drag-resize handle supporting zero-theme
/// unstyled rendering, direct [`solor::Styled`] overrides, [`.style_with`](Self::style_with) /
/// [`.style_with_cx`](Self::style_with_cx), [`.decorate`](Self::decorate), and pluggable
/// [`crate::WidgetTheme`] packs.
pub struct TextArea {
    state: Signal<TextInputState>,
    rows: usize,
    resize: TextAreaResize,
    resize_limits: ResizeLimits,
    placeholder: Property<SharedString>,
    accessible_label: Option<Property<SharedString>>,
    disabled: Property<bool>,
    read_only: Property<bool>,
    invalid: Property<bool>,
    max_length: Option<usize>,
    clearable: bool,
    purpose: TextInputPurpose,
    submit_action: Option<TextInputAction>,
    auto_focus: bool,
    focus_handle: Option<FocusHandle>,
    on_change: Option<ChangeCallback>,
    on_submit: Option<SubmitCallback>,
    on_focus: Option<PressCallback>,
    on_blur: Option<PressCallback>,
    icons: WidgetIcons,
    leading: Vec<InputAdornment>,
    trailing: Vec<InputAdornment>,
    allow_newlines: bool,
    scrollbar_auto_hide: bool,
    full_width: bool,
    variant: Option<SharedString>,
    size: ControlSize,
    theme: Option<WidgetThemeRuntime>,
    transition_duration: Duration,
    user_style: Option<Box<StyleRefinement>>,
    style_customizer: Option<StyleCustomizer>,
    decorator: Option<InputDecorator>,
}

macro_rules! impl_common_input_methods {
    ($ty:ty) => {
        impl $ty {
            /// Sets placeholder text displayed when the field is empty and not composing.
            pub fn placeholder(mut self, text: impl Into<Property<SharedString>>) -> Self {
                self.placeholder = text.into();
                self
            }

            /// Sets the semantic accessible label announced by assistive technology.
            pub fn accessible_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
                self.accessible_label = Some(label.into());
                self
            }

            /// Controls whether the input ignores user editing, focus, and pointer actions.
            pub fn disabled(mut self, disabled: impl Into<Property<bool>>) -> Self {
                self.disabled = disabled.into();
                self
            }

            /// Controls whether the input allows focus, selection, and copy while blocking edits.
            pub fn read_only(mut self, read_only: impl Into<Property<bool>>) -> Self {
                self.read_only = read_only.into();
                self
            }

            /// Toggles validation error styling reactively.
            pub fn invalid(mut self, invalid: impl Into<Property<bool>>) -> Self {
                self.invalid = invalid.into();
                self
            }

            /// Limits accepted text length in Unicode scalar characters.
            pub fn max_length(mut self, limit: usize) -> Self {
                self.max_length = Some(limit);
                self
            }

            /// Shows a trailing clear button when the field is non-empty and editable.
            pub fn clearable(mut self, clearable: bool) -> Self {
                self.clearable = clearable;
                self
            }

            /// Sets the software keyboard / platform input purpose hint.
            pub fn purpose(mut self, purpose: TextInputPurpose) -> Self {
                self.purpose = purpose;
                self
            }

            /// Associates a platform software-keyboard action (e.g. `Search`, `Send`, `Done`).
            pub fn submit_action(mut self, action: TextInputAction) -> Self {
                self.submit_action = Some(action);
                self
            }

            /// Requests initial focus when its enclosing view or modal overlay mounts.
            pub fn auto_focus(mut self, enabled: bool) -> Self {
                self.auto_focus = enabled;
                self
            }

            /// Reuses an application-managed [`FocusHandle`].
            pub fn focus_handle(mut self, handle: FocusHandle) -> Self {
                self.focus_handle = Some(handle);
                self
            }

            /// Registers a callback invoked whenever user interaction mutates the buffer text.
            pub fn on_change(
                mut self,
                handler: impl Fn(&str, &mut Context<'_>) -> Result<()> + 'static,
            ) -> Self {
                self.on_change = Some(Rc::new(handler));
                self
            }

            /// Registers a callback on `Enter` ([`TextInput`]) or `Ctrl/Cmd+Enter` ([`TextArea`]).
            pub fn on_submit(
                mut self,
                handler: impl Fn(&str, &mut Context<'_>) -> Result<()> + 'static,
            ) -> Self {
                self.on_submit = Some(Rc::new(handler));
                self
            }

            /// Registers a callback invoked when the editable field receives keyboard focus.
            pub fn on_focus(
                mut self,
                handler: impl Fn(&mut Context<'_>) -> Result<()> + 'static,
            ) -> Self {
                self.on_focus = Some(Rc::new(handler));
                self
            }

            /// Registers a callback invoked when the editable field loses keyboard focus.
            pub fn on_blur(
                mut self,
                handler: impl Fn(&mut Context<'_>) -> Result<()> + 'static,
            ) -> Self {
                self.on_blur = Some(Rc::new(handler));
                self
            }

            /// Merges widget-level [`WidgetIcons`] overrides onto this field.
            pub fn icons(mut self, icons: WidgetIcons) -> Self {
                self.icons = self.icons.merge(&icons);
                self
            }

            /// Overrides the built-in clear button icon for this field.
            pub fn clear_icon(mut self, icon: impl Into<IconSource>) -> Self {
                self.icons.set(BuiltinIcon::Clear, icon);
                self
            }

            /// Inserts a configurable prefix icon before the editable region.
            pub fn prefix_icon(mut self, icon: impl Into<IconSource>) -> Self {
                self.leading.push(InputAdornment::Icon {
                    icon: icon.into(),
                    size: None,
                });
                self
            }

            /// Inserts a configurable suffix icon after the editable region.
            pub fn suffix_icon(mut self, icon: impl Into<IconSource>) -> Self {
                self.trailing.push(InputAdornment::Icon {
                    icon: icon.into(),
                    size: None,
                });
                self
            }

            /// Inserts a clickable prefix icon button before the editable region.
            pub fn prefix_action(
                mut self,
                icon: impl Into<IconSource>,
                label: impl Into<Property<SharedString>>,
                on_click: impl Fn(&mut Context<'_>) -> Result<()> + 'static,
            ) -> Self {
                self.leading.push(InputAdornment::Action {
                    icon: icon.into(),
                    label: label.into(),
                    on_click: Rc::new(on_click),
                });
                self
            }

            /// Inserts a clickable suffix icon button after the editable region.
            pub fn suffix_action(
                mut self,
                icon: impl Into<IconSource>,
                label: impl Into<Property<SharedString>>,
                on_click: impl Fn(&mut Context<'_>) -> Result<()> + 'static,
            ) -> Self {
                self.trailing.push(InputAdornment::Action {
                    icon: icon.into(),
                    label: label.into(),
                    on_click: Rc::new(on_click),
                });
                self
            }

            /// Appends a custom leading element before the editable region.
            pub fn leading(
                mut self,
                slot: impl Fn(&mut Context<'_>) -> AnyElement + 'static,
            ) -> Self {
                self.leading.push(InputAdornment::Slot(Rc::new(slot)));
                self
            }

            /// Appends a custom trailing element after the editable region.
            pub fn trailing(
                mut self,
                slot: impl Fn(&mut Context<'_>) -> AnyElement + 'static,
            ) -> Self {
                self.trailing.push(InputAdornment::Slot(Rc::new(slot)));
                self
            }

            /// Expands the input width to fill its parent container (`100%`).
            pub fn full_width(mut self, full_width: bool) -> Self {
                self.full_width = full_width;
                self
            }

            /// Selects a named variant interpreted by the active [`crate::WidgetTheme`]
            /// (for example `"outlined"`, `"filled"`, `"subtle"`, `"invalid"`, `"search_bar"`).
            pub fn variant(mut self, variant: impl Into<SharedString>) -> Self {
                self.variant = Some(variant.into());
                self
            }

            /// Applies a [`ControlSize`] density preset (`Sm`, `Md`, or `Lg`).
            pub fn size(mut self, size: ControlSize) -> Self {
                self.size = size;
                self
            }

            /// Sets the property transition duration (`Duration::ZERO` disables transitions).
            pub fn transition_duration(mut self, duration: Duration) -> Self {
                self.transition_duration = duration;
                self
            }

            /// Overrides the [`WidgetThemeRuntime`] instead of reading the nearest ancestor
            /// [`crate::provide_widget_theme`].
            pub fn theme(mut self, runtime: WidgetThemeRuntime) -> Self {
                self.theme = Some(runtime);
                self
            }

            /// Customizes the resolved [`InputStyle`] (frame, typography, placeholder, caret,
            /// selection, label, indicator, scrollbar, resize grip) per state in pure Rust.
            pub fn style_with(
                mut self,
                customize: impl Fn(&mut InputStyle, InputState) + 'static,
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
                customize: impl Fn(&mut InputStyle, InputState, &ReadContext<'_>) -> Result<()>
                + 'static,
            ) -> Self {
                self.style_customizer = Some(Rc::new(customize));
                self
            }

            /// Attaches a structural or custom-paint decorator to the rendered input frame.
            pub fn decorate(
                mut self,
                decorate: impl FnOnce(Div, Signal<InputState>, &mut Context<'_>) -> Div + 'static,
            ) -> Self {
                self.decorator = Some(Box::new(decorate));
                self
            }
        }

        impl Styled for $ty {
            fn style(&mut self) -> &mut StyleRefinement {
                self.user_style.get_or_insert_with(Default::default)
            }
        }
    };
}

impl_common_input_methods!(TextInput);
impl_common_input_methods!(TextArea);

impl TextInput {
    /// Creates a single-line plain text input bound to `state`.
    pub fn new(state: Signal<TextInputState>) -> Self {
        Self {
            state,
            mode: TextInputMode::Text,
            floating_label: None,
            placeholder: Property::from(SharedString::from_static("")),
            accessible_label: None,
            disabled: Property::from(false),
            read_only: Property::from(false),
            invalid: Property::from(false),
            max_length: None,
            clearable: false,
            password_toggle: false,
            password_ime: false,
            mask_char: None,
            purpose: TextInputPurpose::Text,
            submit_action: None,
            auto_focus: false,
            focus_handle: None,
            on_change: None,
            on_submit: None,
            on_focus: None,
            on_blur: None,
            icons: WidgetIcons::default(),
            leading: Vec::new(),
            trailing: Vec::new(),
            full_width: false,
            variant: None,
            size: ControlSize::Md,
            theme: None,
            transition_duration: DEFAULT_TRANSITION_DURATION,
            user_style: None,
            style_customizer: None,
            decorator: None,
        }
    }

    /// Sets an optional floating or outside label (placement follows the active theme).
    pub fn label(mut self, text: impl Into<Property<SharedString>>) -> Self {
        self.floating_label = Some(text.into());
        self
    }

    /// Creates a masked single-line password input with reveal toggle enabled by default.
    pub fn password(state: Signal<TextInputState>) -> Self {
        Self::new(state)
            .mode(TextInputMode::Password)
            .password_toggle(true)
    }

    /// Switches between [`TextInputMode::Text`] and [`TextInputMode::Password`].
    pub fn mode(mut self, mode: TextInputMode) -> Self {
        self.mode = mode;
        self
    }

    /// Controls whether [`TextInputMode::Password`] renders the visibility toggle button.
    pub fn password_toggle(mut self, enabled: bool) -> Self {
        self.password_toggle = enabled;
        self
    }

    /// Allows IME composition even while a password field is masked (disabled by default).
    pub fn password_ime(mut self, enabled: bool) -> Self {
        self.password_ime = enabled;
        self
    }

    /// Sets the custom character displayed per grapheme when masked (default `'•'`).
    pub fn mask_char(mut self, ch: char) -> Self {
        self.mask_char = Some(ch);
        self
    }

    /// Overrides the icon shown when password text is masked (click to show).
    pub fn show_password_icon(mut self, icon: impl Into<IconSource>) -> Self {
        self.icons.set(BuiltinIcon::Eye, icon);
        self
    }

    /// Overrides the icon shown when password text is revealed (click to hide).
    pub fn hide_password_icon(mut self, icon: impl Into<IconSource>) -> Self {
        self.icons.set(BuiltinIcon::EyeOff, icon);
        self
    }

    /// Overrides both password reveal/hide icons for this field.
    pub fn password_icons(
        mut self,
        show: impl Into<IconSource>,
        hide: impl Into<IconSource>,
    ) -> Self {
        self.icons.set(BuiltinIcon::Eye, show);
        self.icons.set(BuiltinIcon::EyeOff, hide);
        self
    }

    /// Inserts a prefix icon before the editable region (alias for [`Self::prefix_icon`]).
    pub fn icon(self, icon: impl Into<IconSource>) -> Self {
        self.prefix_icon(icon)
    }

    /// Inserts the configured search icon (`WidgetIcons::search` or built-in default) in the prefix slot.
    pub fn search_icon(mut self) -> Self {
        self.leading.push(InputAdornment::SearchIcon { size: None });
        self
    }

    /// Inserts the configured search icon at an explicit size in the prefix slot.
    pub(crate) fn search_icon_sized(mut self, size: Pixels) -> Self {
        self.leading
            .push(InputAdornment::SearchIcon { size: Some(size) });
        self
    }
}

impl TextArea {
    /// Creates a multiline text editor with `rows = 4` and vertical drag resizing enabled.
    pub fn new(state: Signal<TextInputState>) -> Self {
        Self {
            state,
            rows: 4,
            resize: TextAreaResize::Vertical,
            resize_limits: ResizeLimits::default(),
            placeholder: Property::from(SharedString::from_static("")),
            accessible_label: None,
            disabled: Property::from(false),
            read_only: Property::from(false),
            invalid: Property::from(false),
            max_length: None,
            clearable: false,
            purpose: TextInputPurpose::Text,
            submit_action: None,
            auto_focus: false,
            focus_handle: None,
            on_change: None,
            on_submit: None,
            on_focus: None,
            on_blur: None,
            icons: WidgetIcons::default(),
            leading: Vec::new(),
            trailing: Vec::new(),
            allow_newlines: true,
            scrollbar_auto_hide: false,
            full_width: false,
            variant: None,
            size: ControlSize::Md,
            theme: None,
            transition_duration: DEFAULT_TRANSITION_DURATION,
            user_style: None,
            style_customizer: None,
            decorator: None,
        }
    }

    /// Sets the initial visible row count (clamped to at least 1).
    pub fn rows(mut self, rows: usize) -> Self {
        self.rows = rows.max(1);
        self
    }

    /// Sets the allowed drag-resize axes for the bottom-right handle.
    pub fn resize(mut self, resize: TextAreaResize) -> Self {
        self.resize = resize;
        self
    }

    /// Convenience toggle enabling [`TextAreaResize::Vertical`] (`true`) or [`TextAreaResize::Disabled`] (`false`).
    pub fn resizable(self, resizable: bool) -> Self {
        self.resize(if resizable {
            TextAreaResize::Vertical
        } else {
            TextAreaResize::Disabled
        })
    }

    /// Sets minimum and maximum outer dimensions enforced during drag resizing.
    pub fn resize_limits(mut self, min: Size, max: Size) -> Self {
        self.resize_limits = ResizeLimits::new(min, max);
        self
    }

    /// Overrides the bottom-right drag resize handle icon for this text area.
    pub fn resize_handle_icon(mut self, icon: impl Into<IconSource>) -> Self {
        self.icons.set(BuiltinIcon::ResizeGrip, icon);
        self
    }

    /// Controls whether the vertical scrollbar hides automatically until hovered or dragged.
    ///
    /// When enabled, the scrollbar overlays the trailing edge instead of reserving a fixed column.
    pub fn scrollbar_auto_hide(mut self, auto_hide: bool) -> Self {
        self.scrollbar_auto_hide = auto_hide;
        self
    }

    /// Controls whether pressing Enter inserts a newline (`true` by default) or triggers submit
    /// while stripping `\r`/`\n` from typed, pasted, and IME-committed text (`false`).
    ///
    /// Soft wrapping and vertical caret navigation across wrapped lines remain enabled either way.
    pub fn allow_newlines(mut self, allow: bool) -> Self {
        self.allow_newlines = allow;
        self
    }
}

#[allow(clippy::too_many_arguments)]
fn build_input_signals(
    cx: &mut Context<'_>,
    theme_runtime: Option<WidgetThemeRuntime>,
    variant: Option<SharedString>,
    size: ControlSize,
    multiline: bool,
    full_width: bool,
    disabled_prop: Property<bool>,
    read_only_prop: Property<bool>,
    invalid_prop: Property<bool>,
    style_customizer: Option<StyleCustomizer>,
) -> (Signal<InputState>, Signal<InputState>, Signal<InputStyle>) {
    let interaction = cx.signal(InputState::default());
    let explicit_invalid = variant.as_deref() == Some("invalid");
    let effective_variant = if explicit_invalid { None } else { variant };

    let live_state = cx
        .derived(move |r| {
            let raw = *r.read(interaction)?;
            let disabled = r.read_prop(&disabled_prop)?;
            let read_only = r.read_prop(&read_only_prop)?;
            let invalid = explicit_invalid || r.read_prop(&invalid_prop)?;
            Ok(InputState {
                hovered: !disabled && raw.hovered,
                focused: !disabled && raw.focused,
                focus_visible: !disabled && (raw.focus_visible || raw.focused),
                invalid: !disabled && invalid,
                disabled,
                read_only,
            })
        })
        .expect("input live state");

    let cell = cx.text_cell_size();
    let visual = cx
        .derived(move |r| {
            let state = *r.read(live_state)?;
            let spec = InputSpec {
                variant: effective_variant.as_deref(),
                size,
                multiline,
                full_width,
            };
            let mut style = if let Some(rt) = theme_runtime {
                let theme_state = r.read(rt.state_signal())?;
                theme_state.theme.input_style(spec, state)
            } else {
                InputStyle::unstyled(spec, state)
            };
            if let Some(cell) = cell {
                style.line_height = cell.height;
                if !multiline {
                    super::super::shared::fit_control_to_row(
                        cell,
                        &mut style.height,
                        &mut style.min_height,
                        &mut style.padding,
                    );
                }
            }
            if let Some(custom) = &style_customizer {
                custom(&mut style, state, r)?;
            }
            Ok(style)
        })
        .expect("input visual signal");

    (interaction, live_state, visual)
}

#[allow(clippy::too_many_arguments)]
fn action_button_element(
    visual: Signal<InputStyle>,
    label: Property<SharedString>,
    disabled_prop: Property<bool>,
    on_press: PressCallback,
    cx: &mut Context<'_>,
    render_icon: impl FnOnce(&IconContext, &mut Context<'_>) -> AnyElement,
) -> AnyElement {
    let hovered = cx.signal(false);
    let btn_paint = cx
        .derived(move |r| {
            let v = r.read(visual)?;
            let is_hovered = *r.read(hovered)?;
            Ok((
                v.action_radius,
                if is_hovered {
                    v.action_hover_bg
                } else {
                    Rgba::new(0, 0, 0, 0)
                },
                if is_hovered {
                    v.action_hover_fg
                } else {
                    v.action_fg
                },
            ))
        })
        .expect("action button paint");
    let btn_fg = cx
        .derived(move |r| Ok(r.read(btn_paint)?.2))
        .expect("action button fg");
    let icon_cx = IconContext {
        size: Property::from(Length::from(px(13.0))),
        color: btn_fg,
    };
    let icon_element = render_icon(&icon_cx, cx);

    div()
        .flex()
        .flex_shrink(0.0)
        .items_center()
        .justify_center()
        .w(px(22.0))
        .h(px(22.0))
        .bind_base_style(btn_paint, false, |&(radius, bg, _), s| {
            s.rounded(radius).bg(Background::Fixed(Fill::Solid(bg)))
        })
        .cursor_pointer()
        .role(Role::Button)
        .label(label)
        .disabled(disabled_prop.clone())
        .tab_stop(disabled_prop.map(|d| !d))
        .pressable(Pressable::new(move |cx| on_press(cx)))
        .on_hover(move |entered, cx| cx.set(hovered, entered))
        .child(icon_element)
        .into_element()
}

fn render_input_adornment(
    adornment: InputAdornment,
    visual: Signal<InputStyle>,
    adornment_fg: Signal<Rgba>,
    disabled_prop: &Property<bool>,
    resolved_icons: &WidgetIcons,
    cx: &mut Context<'_>,
) -> AnyElement {
    match adornment {
        InputAdornment::Slot(slot) => slot(cx),
        InputAdornment::Icon { icon, size } => {
            let icon_cx = IconContext {
                size: Property::from(Length::from(size.unwrap_or(px(14.0)))),
                color: adornment_fg,
            };
            icon.render(&icon_cx, cx)
        }
        InputAdornment::SearchIcon { size } => {
            let icon_cx = IconContext {
                size: Property::from(Length::from(size.unwrap_or(px(14.0)))),
                color: adornment_fg,
            };
            resolved_icons
                .resolve(BuiltinIcon::Search)
                .render(&icon_cx, cx)
        }
        InputAdornment::Action {
            icon,
            label,
            on_click,
        } => action_button_element(
            visual,
            label,
            disabled_prop.clone(),
            on_click,
            cx,
            |icon_cx, cx| icon.render(icon_cx, cx),
        ),
    }
}

impl Render for TextInput {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let theme_runtime = resolve_widget_theme(cx, self.theme);
        let (initial_theme, reduced_motion) = if let Some(rt) = theme_runtime {
            let ts = cx.read(rt.state_signal()).expect("widget theme state");
            (Some(Rc::clone(&ts.theme)), ts.reduced_motion)
        } else {
            (None, false)
        };

        let revealed = cx.signal(false);
        let preferred_x = Rc::new(Cell::new(None));
        let focus_handle = self.focus_handle.unwrap_or_default();

        let is_password = self.mode == TextInputMode::Password;
        let mask_char = self.mask_char;
        let _ = cx.update_in_place(self.state, |s| {
            s.set_history_enabled(true);
            if is_password && let Some(ch) = mask_char {
                s.set_mask_char(Some(ch));
            }
            s.set_masked(is_password);
        });

        let variant_for_decorate = self.variant.clone();
        let size = self.size;
        let full_width = self.full_width;
        let (interaction, live_state, visual) = build_input_signals(
            cx,
            theme_runtime,
            self.variant,
            size,
            false,
            full_width,
            self.disabled.clone(),
            self.read_only.clone(),
            self.invalid.clone(),
            self.style_customizer,
        );

        let state_sig = self.state;
        let has_label = self.floating_label.is_some();
        let label_floated = has_label.then(|| {
            cx.derived(move |r| {
                let s = r.read(state_sig)?;
                Ok(r.read(live_state)?.focused || !s.text().is_empty() || s.preedit().is_some())
            })
            .expect("floating label state signal")
        });
        let host_draws_caret = cx.host_draws_caret();
        let show_placeholder = cx
            .derived(move |r| {
                if host_draws_caret && r.read(live_state)?.focused {
                    return Ok(false);
                }
                let s = r.read(state_sig)?;
                let empty = s.text().is_empty() && s.preedit().is_none();
                if let Some(floated) = label_floated
                    && r.read(visual)?.label_placement == LabelPlacement::Floating
                {
                    Ok(empty && *r.read(floated)?)
                } else {
                    Ok(empty)
                }
            })
            .expect("placeholder visibility signal");

        let disabled_for_clear = self.disabled.clone();
        let read_only_for_clear = self.read_only.clone();
        let show_clear = self.clearable.then(|| {
            cx.derived(move |r| {
                let s = r.read(state_sig)?;
                let disabled = r.read_prop(&disabled_for_clear)?;
                let read_only = r.read_prop(&read_only_for_clear)?;
                Ok(!disabled && !read_only && !s.text().is_empty())
            })
            .expect("clear button visibility signal")
        });

        let edit_blocked = cx
            .derived({
                let disabled_prop = self.disabled.clone();
                let read_only_prop = self.read_only.clone();
                move |r| Ok(r.read_prop(&disabled_prop)? || r.read_prop(&read_only_prop)?)
            })
            .expect("edit_blocked");

        let key_cfg = Rc::new(KeyHandlerConfig {
            state: state_sig,
            multiline: false,
            allow_newlines: false,
            disabled_prop: self.disabled.clone(),
            read_only_prop: self.read_only.clone(),
            edit_blocked,
            max_length: self.max_length,
            preferred_x: Rc::clone(&preferred_x),
            on_change: self.on_change.clone(),
            on_submit: self.on_submit.clone(),
        });

        let timing_duration = if reduced_motion {
            Duration::ZERO
        } else {
            self.transition_duration
        };
        let timing = if !timing_duration.is_zero() {
            Transition::new(timing_duration).ease_out()
        } else {
            Transition::new(Duration::ZERO)
        };

        let password_ime = self.password_ime;
        let ime_enabled = cx
            .derived(move |r| {
                Ok(!*r.read(edit_blocked)?
                    && (!is_password || password_ime || *r.read(revealed)?))
            })
            .expect("input ime_enabled");

        let mut editable_base = div()
            .relative()
            .flex()
            .flex_row()
            .flex_1()
            .min_w(px(0.0))
            .h_full()
            .items_center()
            .overflow_hidden()
            .cursor(
                self.disabled
                    .clone()
                    .map(|d| if d { Cursor::NotAllowed } else { Cursor::Text }),
            )
            .role(if is_password {
                Role::PasswordInput
            } else {
                Role::TextInput
            })
            .read_only(self.read_only.clone())
            .disabled(self.disabled.clone())
            .tab_stop(self.disabled.clone().map(|d| !d))
            .track_focus(focus_handle);
        if has_label {
            editable_base = editable_base.bind_base_style(visual, true, |v, s| {
                if v.label_placement == LabelPlacement::Floating && v.chrome == FieldChrome::Filled
                {
                    s.pt(px(14.0)).pb(px(2.0))
                } else {
                    s.pt(px(0.0)).pb(px(0.0))
                }
            });
        }

        let mut editable_bound = if is_password {
            editable_base.password_text_input(state_sig)
        } else {
            editable_base.text_input_with_purpose(state_sig, self.purpose)
        };
        if self.auto_focus {
            editable_bound = editable_bound.auto_focus();
        }

        let user_style = self.user_style;
        let mut editable_text = text(state_sig)
            .w_full()
            .white_space(WhiteSpace::Pre)
            .bind_base_style(visual, true, |v, s| v.apply_editable_text(s, false));
        if let Some(ref user_style) = user_style {
            editable_text.style().refine_text(user_style);
        }

        let on_focus_cb = self.on_focus;
        let on_blur_cb = self.on_blur;
        let mut editable = editable_bound
            .key_context(key_context::TEXT_INPUT)
            .text_input_ime(ime_enabled)
            .on_focus(move |cx| {
                let mut next = *cx.read(interaction)?;
                next.focused = true;
                cx.set(interaction, next)?;
                if let Some(cb) = &on_focus_cb {
                    cb(cx)?;
                }
                Ok(())
            })
            .on_focus_visible(move |visible, cx| {
                let mut next = *cx.read(interaction)?;
                next.focus_visible = visible;
                cx.set(interaction, next)
            })
            .on_blur(move |cx| {
                let mut next = *cx.read(interaction)?;
                next.focused = false;
                next.focus_visible = false;
                cx.set(interaction, next)?;
                if let Some(cb) = &on_blur_cb {
                    cb(cx)?;
                }
                Ok(())
            })
            .on_text_input({
                let key_cfg = Rc::clone(&key_cfg);
                move |event, cx| {
                    handle_text_input_event(event, cx, &key_cfg, is_password, ime_enabled)
                }
            })
            .on_key_down(move |event, cx| handle_key_down(event, cx, &key_cfg))
            .child(editable_text)
            .child_when(show_placeholder, {
                let placeholder = self.placeholder;
                move || {
                    let mut ph = div()
                        .absolute()
                        .inset(px(0.0))
                        .flex()
                        .flex_row()
                        .items_center()
                        .overflow_hidden()
                        .pointer_events(PointerEvents::None);
                    if has_label {
                        ph = ph.bind_base_style(visual, true, |v, s| {
                            if v.label_placement == LabelPlacement::Floating
                                && v.chrome == FieldChrome::Filled
                            {
                                s.pt(px(14.0)).pb(px(2.0))
                            } else {
                                s.pt(px(0.0)).pb(px(0.0))
                            }
                        });
                    }
                    ph.child(
                        text(placeholder.clone())
                            .bind_base_style(visual, true, |v, s| v.apply_placeholder(s, false)),
                    )
                }
            });

        if let Some(a11y) = self.accessible_label {
            editable = editable.label(a11y);
        } else if let Some(ref lbl) = self.floating_label {
            editable = editable.label(lbl.clone());
        }
        if let Some(action) = self.submit_action {
            let on_submit = self.on_submit.clone();
            editable = editable.on_text_input_action(action, move |cx| {
                if let Some(cb) = &on_submit {
                    let current = cx.read(state_sig)?.text().to_owned();
                    cb(&current, cx)?;
                }
                Ok(())
            });
        }

        let user_set_width = user_style.as_ref().is_some_and(|u| u.width.is_some());
        let mut frame = div()
            .bind_base_style(visual, true, move |v, s| {
                let s = v.apply_single_line_frame(s, full_width || has_label);
                if has_label && !user_set_width {
                    s.w_full().min_w(Length::Auto)
                } else {
                    s
                }
            })
            .on_hover(move |entered, cx| {
                let mut next = *cx.read(interaction)?;
                next.hovered = entered;
                cx.set(interaction, next)
            })
            .on_pointer_down({
                let disabled_prop = self.disabled.clone();
                let preferred_x = Rc::clone(&preferred_x);
                move |_, cx| {
                    preferred_x.set(None);
                    if !disabled_prop.read_in(cx)? {
                        cx.focus(focus_handle)?;
                    }
                    Ok(())
                }
            });

        if !timing_duration.is_zero() {
            frame = frame.transition(
                [
                    TransitionProperty::BackgroundColor,
                    TransitionProperty::BorderColor,
                    TransitionProperty::BorderWidth,
                    TransitionProperty::Opacity,
                    TransitionProperty::OutlineColor,
                ],
                timing,
            );
        }

        if let Some(user_style) = user_style {
            frame.style().refine(&user_style);
        }

        frame = attach_surface_backdrop(frame, visual, |v| v.backdrop.as_ref(), cx);

        let resolved_icons = resolve_icons(cx, &self.icons);
        let adornment_fg = (!self.leading.is_empty() || !self.trailing.is_empty()).then(|| {
            cx.derived(move |r| Ok(r.read(visual)?.action_fg))
                .expect("adornment fg")
        });

        if let Some(fg) = adornment_fg {
            for item in self.leading {
                frame = frame.child(render_input_adornment(
                    item,
                    visual,
                    fg,
                    &self.disabled,
                    &resolved_icons,
                    cx,
                ));
            }
        }
        frame = frame.child(editable);

        if let Some(show_clear) = show_clear {
            let clear_icon = resolved_icons.resolve(BuiltinIcon::Clear);
            let clear_btn: Rc<dyn Fn(&mut Context<'_>) -> AnyElement> = {
                let disabled_prop = self.disabled.clone();
                let preferred_x = Rc::clone(&preferred_x);
                let on_change = self.on_change.clone();
                Rc::new(move |cx: &mut Context<'_>| {
                    let preferred_x = Rc::clone(&preferred_x);
                    let on_change = on_change.clone();
                    let clear_icon = clear_icon.clone();
                    action_button_element(
                        visual,
                        Property::from(SharedString::from_static("Clear input")),
                        disabled_prop.clone(),
                        Rc::new(move |cx| {
                            clear_input_state(cx, state_sig, &preferred_x, &on_change, focus_handle)
                        }),
                        cx,
                        move |icon_cx, cx| clear_icon.render(icon_cx, cx),
                    )
                })
            };

            frame = frame.child_when(show_clear, move || {
                let clear_btn = Rc::clone(&clear_btn);
                div()
                    .flex()
                    .items_center()
                    .child(solor::component(move |cx| clear_btn(cx)))
            });
        }

        if is_password && self.password_toggle {
            let label_prop = Property::from_signal(revealed, |rev| {
                if *rev {
                    SharedString::from_static("Hide password")
                } else {
                    SharedString::from_static("Show password")
                }
            });
            let disabled_prop = self.disabled.clone();
            let show_icon = resolved_icons.resolve(BuiltinIcon::Eye);
            let hide_icon = resolved_icons.resolve(BuiltinIcon::EyeOff);
            let hidden_when = cx
                .derived(move |r| Ok(!*r.read(revealed)?))
                .expect("password hidden signal");
            frame = frame.child(action_button_element(
                visual,
                label_prop,
                disabled_prop,
                Rc::new(move |cx| {
                    let next = !*cx.read(revealed)?;
                    cx.set(revealed, next)?;
                    cx.update_in_place(state_sig, |s| {
                        if !next && !password_ime {
                            s.cancel_preedit();
                        }
                        s.set_masked(!next);
                    })?;
                    cx.focus(focus_handle)
                }),
                cx,
                move |icon_cx, _| {
                    let show_cx = icon_cx.clone();
                    let hide_cx = icon_cx.clone();
                    div()
                        .w(px(13.0))
                        .h(px(13.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child_when(hidden_when, move || {
                            let show_icon = show_icon.clone();
                            let show_cx = show_cx.clone();
                            solor::component(move |cx| show_icon.render(&show_cx, cx))
                        })
                        .child_when(revealed, move || {
                            let hide_icon = hide_icon.clone();
                            let hide_cx = hide_cx.clone();
                            solor::component(move |cx| hide_icon.render(&hide_cx, cx))
                        })
                        .into_element()
                },
            ));
        }

        if let Some(fg) = adornment_fg {
            for item in self.trailing {
                frame = frame.child(render_input_adornment(
                    item,
                    visual,
                    fg,
                    &self.disabled,
                    &resolved_icons,
                    cx,
                ));
            }
        }

        if let Ok(has_indicator) =
            cx.derived(move |r| Ok(r.read(visual)?.indicator_height.get() > 0.0))
        {
            frame = frame.child_when(has_indicator, move || {
                let mut bar = div()
                    .absolute()
                    .left(px(0.0))
                    .right(px(0.0))
                    .bottom(px(0.0))
                    .bind_base_style(visual, true, |v, s| {
                        s.h(Length::from(v.indicator_height))
                            .bg(Background::Fixed(Fill::Solid(v.indicator_color)))
                    })
                    .pointer_events(PointerEvents::None);
                if !timing_duration.is_zero() {
                    bar = bar.transition(
                        [
                            TransitionProperty::BackgroundColor,
                            TransitionProperty::Height,
                        ],
                        timing,
                    );
                }
                bar
            });
        }

        if let Some(theme) = initial_theme {
            let spec = InputSpec {
                variant: variant_for_decorate.as_deref(),
                size,
                multiline: false,
                full_width,
            };
            frame = theme.decorate_input(frame, spec, live_state, visual, cx);
        }
        if let Some(decorate) = self.decorator {
            frame = decorate(frame, live_state, cx);
        }

        if let Some(field_label) = self.floating_label {
            let label_floated = label_floated.expect("floating label state signal");
            let show_floating = cx
                .derived(move |r| Ok(r.read(visual)?.label_placement == LabelPlacement::Floating))
                .expect("show floating label");
            let show_outside = cx
                .derived(move |r| Ok(r.read(visual)?.label_placement == LabelPlacement::Outside))
                .expect("show outside label");
            let label_layout = cx
                .derived(move |r| {
                    let v = r.read(visual)?;
                    let floated = *r.read(label_floated)?;
                    let is_outlined = v.chrome == FieldChrome::Outlined;
                    let box_h = match v.height {
                        Length::Absolute(AbsoluteLength::Pixels(h)) => h.get(),
                        _ => 34.0,
                    };
                    let top_margin = if !floated {
                        ((box_h - v.line_height.get()) * 0.5).max(0.0)
                    } else if is_outlined {
                        -8.0
                    } else {
                        6.0
                    };
                    let left_offset = if floated && is_outlined {
                        (v.padding.left.get() - 4.0).max(0.0)
                    } else {
                        v.padding.left.get()
                    };
                    let pad_x = if floated && is_outlined { 4.0 } else { 0.0 };
                    let notch_bg = if floated && is_outlined {
                        v.label_bg
                    } else {
                        Rgba::new(0, 0, 0, 0)
                    };
                    let font_size = if floated { px(12.0) } else { v.font_size };
                    let fg = if floated {
                        v.label_color
                    } else {
                        v.placeholder_color
                    };
                    Ok((
                        px(left_offset),
                        px(top_margin),
                        px(pad_x),
                        notch_bg,
                        font_size,
                        fg,
                    ))
                })
                .expect("floating label layout signal");

            let floating_text = field_label.clone();
            frame = frame.child_when(show_floating, move || {
                let floating_text = floating_text.clone();
                let mut container = div()
                    .absolute()
                    .top(px(0.0))
                    .rounded(px(2.0))
                    .pointer_events(PointerEvents::None)
                    .bind_base_style(label_layout, true, |&(left, mt, px_val, bg, _, _), s| {
                        s.left(Length::from(left))
                            .mt(AbsoluteLength::from(mt))
                            .px(AbsoluteLength::from(px_val))
                            .bg(Background::Fixed(Fill::Solid(bg)))
                    });
                let mut label_el = text(floating_text).whitespace_nowrap().bind_base_style(
                    label_layout,
                    true,
                    |&(_, _, _, _, font_size, fg), s| {
                        s.text_size(AbsoluteLength::from(font_size)).text_color(fg)
                    },
                );
                if !timing_duration.is_zero() {
                    container = container.transition(
                        [
                            TransitionProperty::Margin,
                            TransitionProperty::Padding,
                            TransitionProperty::BackgroundColor,
                        ],
                        timing,
                    );
                    label_el = label_el.transition([TransitionProperty::TextColor], timing);
                }
                container.child(label_el)
            });

            let mut wrapper = div()
                .flex()
                .flex_col()
                .items_stretch()
                .gap(px(5.0))
                .when(!full_width, |d| d.flex_shrink(0.0));
            if !user_set_width {
                wrapper =
                    wrapper.bind_base_style(visual, true, |v, s| s.w(v.width).min_w(v.min_width));
            }
            return wrapper
                .child_when(show_outside, move || {
                    text(field_label.clone())
                        .whitespace_nowrap()
                        .bind_base_style(visual, true, |v, s| {
                            s.text_size(AbsoluteLength::from(v.label_size))
                                .font_weight(v.label_weight)
                                .text_color(v.label_color)
                        })
                })
                .child(frame);
        }

        frame
    }
}

impl Render for TextArea {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let theme_runtime = resolve_widget_theme(cx, self.theme);
        let (initial_theme, reduced_motion) = if let Some(rt) = theme_runtime {
            let ts = cx.read(rt.state_signal()).expect("widget theme state");
            (Some(Rc::clone(&ts.theme)), ts.reduced_motion)
        } else {
            (None, false)
        };

        let resize_hovered = cx.signal(false);
        let resize_dragging = cx.signal(false);
        let preferred_x = Rc::new(Cell::new(None));
        let focus_handle = self.focus_handle.unwrap_or_default();

        let _ = cx.update_in_place(self.state, |s| {
            s.set_history_enabled(true);
            s.set_masked(false);
        });

        let variant_for_decorate = self.variant.clone();
        let size = self.size;
        let full_width = self.full_width;
        let rows = self.rows;
        let (interaction, live_state, visual) = build_input_signals(
            cx,
            theme_runtime,
            self.variant,
            size,
            true,
            full_width,
            self.disabled.clone(),
            self.read_only.clone(),
            self.invalid.clone(),
            self.style_customizer,
        );

        let initial_style = cx.read(visual).expect("textarea style").clone();
        let default_outer_width = match initial_style.width {
            Length::Absolute(AbsoluteLength::Pixels(w)) => w,
            _ => px(320.0),
        };
        let initial_height = match initial_style.height {
            Length::Absolute(AbsoluteLength::Pixels(h)) => h,
            _ => {
                initial_style.line_height * rows.max(1) as f32
                    + initial_style.padding.top
                    + initial_style.padding.bottom
                    + initial_style.border_width * 2.0
            }
        };
        let mut initial_tracker = ResizeTracker::new(self.resize, self.resize_limits);
        initial_tracker.measured = Size {
            width: default_outer_width,
            height: initial_height,
        };
        let tracker = Rc::new(RefCell::new(initial_tracker));
        let resized_dims = cx.signal(ResizedSize::default());

        let state_sig = self.state;
        let host_draws_caret = cx.host_draws_caret();
        let show_placeholder = cx
            .derived(move |r| {
                if host_draws_caret && r.read(live_state)?.focused {
                    return Ok(false);
                }
                let s = r.read(state_sig)?;
                Ok(s.text().is_empty() && s.preedit().is_none())
            })
            .expect("textarea placeholder visibility");

        let disabled_for_clear = self.disabled.clone();
        let read_only_for_clear = self.read_only.clone();
        let show_clear = self.clearable.then(|| {
            cx.derived(move |r| {
                let s = r.read(state_sig)?;
                let disabled = r.read_prop(&disabled_for_clear)?;
                let read_only = r.read_prop(&read_only_for_clear)?;
                Ok(!disabled && !read_only && !s.text().is_empty())
            })
            .expect("textarea clear visibility")
        });

        let resize_axes = self.resize;
        let disabled_for_resize = self.disabled.clone();
        let show_resize_handle = resize_axes.is_enabled().then(|| {
            cx.derived(move |r| Ok(!r.read_prop(&disabled_for_resize)?))
                .expect("resize handle visibility")
        });

        let edit_blocked = cx
            .derived({
                let disabled_prop = self.disabled.clone();
                let read_only_prop = self.read_only.clone();
                move |r| Ok(r.read_prop(&disabled_prop)? || r.read_prop(&read_only_prop)?)
            })
            .expect("edit_blocked");

        let key_cfg = Rc::new(KeyHandlerConfig {
            state: state_sig,
            multiline: true,
            allow_newlines: self.allow_newlines,
            disabled_prop: self.disabled.clone(),
            read_only_prop: self.read_only.clone(),
            edit_blocked,
            max_length: self.max_length,
            preferred_x: Rc::clone(&preferred_x),
            on_change: self.on_change.clone(),
            on_submit: self.on_submit.clone(),
        });

        let timing_duration = if reduced_motion {
            Duration::ZERO
        } else {
            self.transition_duration
        };
        let timing = if !timing_duration.is_zero() {
            Transition::new(timing_duration).ease_out()
        } else {
            Transition::new(Duration::ZERO)
        };

        let mut editable = div()
            .w_full()
            .min_h(percent(100.0))
            .cursor(
                self.disabled
                    .clone()
                    .map(|d| if d { Cursor::NotAllowed } else { Cursor::Text }),
            )
            .role(Role::TextInput)
            .read_only(self.read_only.clone())
            .disabled(self.disabled.clone())
            .tab_stop(self.disabled.clone().map(|d| !d))
            .track_focus(focus_handle);
        if self.auto_focus {
            editable = editable.auto_focus();
        }
        let user_style = self.user_style;
        let mut editable_text = text(state_sig)
            .w_full()
            .bind_base_style(visual, true, |v, s| v.apply_editable_text(s, true));
        if let Some(ref user_style) = user_style {
            editable_text.style().refine_text(user_style);
        }
        let on_focus_cb = self.on_focus;
        let on_blur_cb = self.on_blur;
        let textarea_ime_enabled = cx
            .derived(move |r| Ok(!*r.read(edit_blocked)?))
            .expect("textarea ime_enabled");
        let editable = editable.key_context(key_context::TEXT_AREA);
        let editable = if self.allow_newlines {
            editable.multiline_text_input(state_sig)
        } else {
            editable.text_input_with_purpose(state_sig, self.purpose)
        };
        let mut editable = editable
            .text_input_ime(textarea_ime_enabled)
            .on_focus(move |cx| {
                let mut next = *cx.read(interaction)?;
                next.focused = true;
                cx.set(interaction, next)?;
                if let Some(cb) = &on_focus_cb {
                    cb(cx)?;
                }
                Ok(())
            })
            .on_focus_visible(move |visible, cx| {
                let mut next = *cx.read(interaction)?;
                next.focus_visible = visible;
                cx.set(interaction, next)
            })
            .on_blur(move |cx| {
                let mut next = *cx.read(interaction)?;
                next.focused = false;
                next.focus_visible = false;
                cx.set(interaction, next)?;
                if let Some(cb) = &on_blur_cb {
                    cb(cx)?;
                }
                Ok(())
            })
            .on_text_input({
                let key_cfg = Rc::clone(&key_cfg);
                move |event, cx| {
                    handle_text_input_event(event, cx, &key_cfg, false, textarea_ime_enabled)
                }
            })
            .on_key_down(move |event, cx| handle_key_down(event, cx, &key_cfg))
            .child(editable_text);

        if let Some(a11y) = self.accessible_label {
            editable = editable.label(a11y);
        }
        if let Some(action) = self.submit_action {
            let on_submit = self.on_submit.clone();
            editable = editable.on_text_input_action(action, move |cx| {
                if let Some(cb) = &on_submit {
                    let current = cx.read(state_sig)?.text().to_owned();
                    cb(&current, cx)?;
                }
                Ok(())
            });
        }

        let resolved_icons = resolve_icons(cx, &self.icons);
        let adornment_fg = (!self.leading.is_empty() || !self.trailing.is_empty()).then(|| {
            cx.derived(move |r| Ok(r.read(visual)?.action_fg))
                .expect("adornment fg")
        });
        let scroll_handle = ScrollHandle::new();

        let viewport = div()
            .relative()
            .flex_1()
            .min_w(px(0.0))
            .min_h(px(0.0))
            .overflow_y_scroll()
            .track_scroll(&scroll_handle)
            .child(editable)
            .child_when(show_placeholder, {
                let placeholder = self.placeholder;
                move || {
                    div()
                        .absolute()
                        .top(px(0.0))
                        .left(px(0.0))
                        .right(px(0.0))
                        .pointer_events(PointerEvents::None)
                        .child(
                            text(placeholder.clone())
                                .bind_base_style(visual, true, |v, s| v.apply_placeholder(s, true)),
                        )
                }
            });

        let has_resize = self.resize != TextAreaResize::Disabled;
        let fallback_sb_thumb = initial_style.scrollbar_thumb;
        let fallback_sb_hover = initial_style.scrollbar_thumb_hover;
        let fallback_sb_drag = initial_style.scrollbar_thumb_drag;
        let fallback_sb_track = initial_style.scrollbar_track_hover;
        let scrollbar_el = scrollbar(&scroll_handle)
            .w(px(10.0))
            .auto_hide(self.scrollbar_auto_hide)
            .paint_with(move |paint_cx, state| {
                let (thumb_rest, thumb_hover, thumb_drag, track_hover) = match paint_cx.read(visual)
                {
                    Ok(v) => (
                        v.scrollbar_thumb,
                        v.scrollbar_thumb_hover,
                        v.scrollbar_thumb_drag,
                        v.scrollbar_track_hover,
                    ),
                    Err(_) => (
                        fallback_sb_thumb,
                        fallback_sb_hover,
                        fallback_sb_drag,
                        fallback_sb_track,
                    ),
                };
                let active = state.hovered || state.dragging;
                if active {
                    paint_cx.fill_rounded_rect(
                        Origin::default(),
                        paint_cx.size,
                        px(5.0),
                        track_hover,
                    )?;
                }
                let thickness = if active { px(6.0) } else { px(4.0) }.min(paint_cx.size.width);
                let fill = if state.dragging {
                    thumb_drag
                } else if active {
                    thumb_hover
                } else {
                    thumb_rest
                };
                let x = (paint_cx.size.width - thickness - px(1.0)).max(px(0.0));
                paint_cx.fill_rounded_rect(
                    Origin {
                        x,
                        y: state.thumb_start,
                    },
                    Size {
                        width: thickness,
                        height: state.thumb_length,
                    },
                    thickness * 0.5,
                    fill,
                )
            });

        let mut body_row = div()
            .flex()
            .flex_row()
            .items_stretch()
            .flex_1()
            .min_w(px(0.0))
            .min_h(px(0.0))
            .gap(px(4.0))
            .bind_base_style(visual, true, |v, s| {
                s.pt(v.padding.top)
                    .pr(v.padding.right)
                    .pb(v.padding.bottom)
                    .pl(v.padding.left)
            });
        if let Some(fg) = adornment_fg
            && !self.leading.is_empty()
        {
            let mut row = div()
                .flex()
                .flex_row()
                .flex_shrink(0.0)
                .items_start()
                .gap(px(4.0))
                .pt(px(2.0));
            for item in self.leading {
                row = row.child(render_input_adornment(
                    item,
                    visual,
                    fg,
                    &self.disabled,
                    &resolved_icons,
                    cx,
                ));
            }
            body_row = body_row.child(row);
        }
        body_row = body_row.child(viewport);
        if let Some(fg) = adornment_fg
            && !self.trailing.is_empty()
        {
            let mut row = div()
                .flex()
                .flex_row()
                .flex_shrink(0.0)
                .items_start()
                .gap(px(4.0))
                .pt(px(2.0));
            for item in self.trailing {
                row = row.child(render_input_adornment(
                    item,
                    visual,
                    fg,
                    &self.disabled,
                    &resolved_icons,
                    cx,
                ));
            }
            body_row = body_row.child(row);
        }

        let tracker_for_paint = Rc::clone(&tracker);
        let mut frame = div()
            .bind_base_style(visual, true, move |v, s| {
                v.apply_multiline_frame(s, full_width, rows)
            })
            .paint(move |paint_cx| {
                if let Ok(v) = paint_cx.read(visual) {
                    tracker_for_paint.borrow_mut().measured = Size {
                        width: paint_cx.size.width + v.border_width * 2.0,
                        height: paint_cx.size.height + v.border_width * 2.0,
                    };
                }
                Ok(())
            })
            .on_hover(move |entered, cx| {
                let mut next = *cx.read(interaction)?;
                next.hovered = entered;
                cx.set(interaction, next)
            })
            .on_pointer_down({
                let disabled_prop = self.disabled.clone();
                let preferred_x = Rc::clone(&preferred_x);
                move |_, cx| {
                    preferred_x.set(None);
                    if !disabled_prop.read_in(cx)? {
                        cx.focus(focus_handle)?;
                    }
                    Ok(())
                }
            });
        let scrollbar_child: AnyElement = if self.scrollbar_auto_hide {
            scrollbar_el
                .absolute()
                .top(px(4.0))
                .right(px(1.0))
                .bottom(px(if has_resize { 18.0 } else { 4.0 }))
                .into_element()
        } else {
            div()
                .flex_col()
                .items_stretch()
                .w(px(10.0))
                .flex_shrink(0.0)
                .pt(px(4.0))
                .pb(px(if has_resize { 18.0 } else { 4.0 }))
                .mr(px(1.0))
                .child(scrollbar_el.flex_1())
                .into_element()
        };
        frame = attach_surface_backdrop(frame, visual, |v| v.backdrop.as_ref(), cx)
            .child(body_row)
            .child(scrollbar_child);

        if !timing_duration.is_zero() {
            frame = frame.transition(
                [
                    TransitionProperty::BackgroundColor,
                    TransitionProperty::BorderColor,
                    TransitionProperty::BorderWidth,
                    TransitionProperty::Opacity,
                    TransitionProperty::OutlineColor,
                ],
                timing,
            );
        }

        if let Some(user_style) = user_style {
            frame.style().refine(&user_style);
        }

        if has_resize {
            frame = frame.bind_style(resized_dims, true, |dims, mut s| {
                if let Some(w) = dims.width {
                    s = s.w(Length::from(w));
                }
                if let Some(h) = dims.height {
                    s = s.h(Length::from(h));
                }
                s
            });
        }

        if let Some(show_clear) = show_clear {
            let clear_icon = resolved_icons.resolve(BuiltinIcon::Clear);
            let clear_btn: Rc<dyn Fn(&mut Context<'_>) -> AnyElement> = {
                let disabled_prop = self.disabled.clone();
                let preferred_x = Rc::clone(&preferred_x);
                let on_change = self.on_change.clone();
                Rc::new(move |cx: &mut Context<'_>| {
                    let preferred_x = Rc::clone(&preferred_x);
                    let on_change = on_change.clone();
                    let clear_icon = clear_icon.clone();
                    action_button_element(
                        visual,
                        Property::from(SharedString::from_static("Clear text area")),
                        disabled_prop.clone(),
                        Rc::new(move |cx| {
                            clear_input_state(cx, state_sig, &preferred_x, &on_change, focus_handle)
                        }),
                        cx,
                        move |icon_cx, cx| clear_icon.render(icon_cx, cx),
                    )
                })
            };

            frame = frame.child_when(show_clear, move || {
                let clear_btn = Rc::clone(&clear_btn);
                div()
                    .absolute()
                    .top(px(6.0))
                    .right(px(16.0))
                    .child(solor::component(move |cx| clear_btn(cx)))
            });
        }

        if let Some(show_resize_handle) = show_resize_handle {
            let handle_color = cx
                .derived(move |r| {
                    let v = r.read(visual)?;
                    let active = *r.read(resize_hovered)? || *r.read(resize_dragging)?;
                    Ok(if active {
                        v.resize_active_fg
                    } else {
                        v.resize_fg
                    })
                })
                .expect("resize handle color");
            let grip_icon = resolved_icons.resolve(BuiltinIcon::ResizeGrip);
            let grip_cx = IconContext {
                size: Property::from(Length::from(px(16.0))),
                color: handle_color,
            };
            frame = frame.child_when(show_resize_handle, move || {
                let tracker_down = Rc::clone(&tracker);
                let tracker_move = Rc::clone(&tracker);
                let tracker_up = Rc::clone(&tracker);
                let tracker_cancel = Rc::clone(&tracker);
                let grip_icon = grip_icon.clone();
                let grip_cx = grip_cx.clone();
                div()
                    .absolute()
                    .right(px(2.0))
                    .bottom(px(2.0))
                    .w(px(16.0))
                    .h(px(16.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor(resize_axes.cursor())
                    .on_hover(move |entered, cx| cx.set(resize_hovered, entered))
                    .on_pointer_down(move |event, cx| {
                        if !event.is_primary_action() {
                            return Ok(());
                        }
                        cx.capture_pointer();
                        tracker_down.borrow_mut().begin(event.sample.position);
                        cx.set(resize_dragging, true)
                    })
                    .on_pointer_move(move |event, cx| {
                        let current = *cx.read(resized_dims)?;
                        if let Some(next) =
                            tracker_move.borrow().update(event.sample.position, current)
                        {
                            cx.set(resized_dims, next)?;
                        }
                        Ok(())
                    })
                    .on_pointer_up(move |_, cx| {
                        tracker_up.borrow_mut().end();
                        cx.set(resize_dragging, false)
                    })
                    .on_pointer_cancel(move |_, cx| {
                        tracker_cancel.borrow_mut().end();
                        cx.set(resize_dragging, false)
                    })
                    .child(
                        div()
                            .pointer_events(PointerEvents::None)
                            .child(solor::component(move |cx| grip_icon.render(&grip_cx, cx))),
                    )
            });
        }

        if let Ok(has_indicator) =
            cx.derived(move |r| Ok(r.read(visual)?.indicator_height.get() > 0.0))
        {
            frame = frame.child_when(has_indicator, move || {
                let mut bar = div()
                    .absolute()
                    .left(px(0.0))
                    .right(px(0.0))
                    .bottom(px(0.0))
                    .bind_base_style(visual, true, |v, s| {
                        s.h(Length::from(v.indicator_height))
                            .bg(Background::Fixed(Fill::Solid(v.indicator_color)))
                    })
                    .pointer_events(PointerEvents::None);
                if !timing_duration.is_zero() {
                    bar = bar.transition(
                        [
                            TransitionProperty::BackgroundColor,
                            TransitionProperty::Height,
                        ],
                        timing,
                    );
                }
                bar
            });
        }

        if let Some(theme) = initial_theme {
            let spec = InputSpec {
                variant: variant_for_decorate.as_deref(),
                size,
                multiline: true,
                full_width,
            };
            frame = theme.decorate_input(frame, spec, live_state, visual, cx);
        }
        if let Some(decorate) = self.decorator {
            frame = decorate(frame, live_state, cx);
        }

        frame
    }
}
