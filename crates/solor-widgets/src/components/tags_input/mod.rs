//! Wrapping multi-tag chip editor ([`TagsInput`]) with validation, delimiter splitting,
//! keyboard chip navigation, and optional autocomplete suggestions.
pub mod state;

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

use crate::{Interactive, Pressable};
use anyhow::Result;
use solor::{
    AbsoluteLength, AnchorHandle, AnchorOptions, AnyElement, Context, Div, FocusHandle,
    IntoElement, Length, ListScrollHandle, Overlay, OverlayPlacement, ParentElement, Pixels,
    ReadContext, Render, ScrollAlignment, SemanticHandle, SharedString, Signal, StyleRefinement,
    Styled, Transition, TransitionProperty, component, div,
    keyboard::{Key, KeyDownContext, KeyEvent, NamedKey},
    percent, px,
    semantics::{Role, SemanticActionKind},
    style::{Background, BorderStyle, Cursor, Display, PointerEvents, Property, WhiteSpace},
    text,
    text::{CaretMove, TextInputAction, TextInputPurpose, TextInputState, TextSelection},
    variable_list,
};

use state::TagEntry;
pub use state::{TagsInputError, TagsInputOptions, TagsInputState};

use super::{
    ThemedScrollbar,
    picker::{
        FilteredPicker, PickerCandidate, PickerRow, PickerRowKey, filter_and_group,
        step_picker_enabled,
    },
    shared::{EntranceMotion, key_context, placement_entrance_transform},
};
use crate::{
    appearance::{
        TagChipState, TagChipStyle, TagSuggestionState, TagSuggestionStyle, TagsInputFrameState,
        TagsInputSpec, TagsInputStyle, UnstyledTheme, WidgetTheme, WidgetThemeRuntime,
        resolve_widget_theme,
    },
    icon::{BuiltinIcon, IconContext, IconSource, WidgetIcons, resolve_icons},
    style::ControlSize,
};

type TagsChangeCallback = Rc<dyn Fn(&[SharedString], &mut Context<'_>) -> Result<()>>;
type TagEventCallback = Rc<dyn Fn(&SharedString, &mut Context<'_>) -> Result<()>>;
type TagErrorCallback = Rc<dyn Fn(&TagsInputError, &mut Context<'_>) -> Result<()>>;
type DraftChangeCallback = Rc<dyn Fn(&str, &mut Context<'_>) -> Result<()>>;
type VoidCallback = Rc<dyn Fn(&mut Context<'_>) -> Result<()>>;
type TagsInputStyleHook =
    Rc<dyn Fn(&mut TagsInputStyle, TagsInputFrameState, &ReadContext<'_>) -> Result<()>>;
type TagChipStyleHook = Rc<dyn Fn(&mut TagChipStyle, TagChipState, &ReadContext<'_>) -> Result<()>>;
type TagSuggestionStyleHook =
    Rc<dyn Fn(&mut TagSuggestionStyle, TagSuggestionState, &ReadContext<'_>) -> Result<()>>;
type TagsInputDecorator = Box<dyn FnOnce(Div, &mut Context<'_>) -> Result<AnyElement>>;

const DEFAULT_ROW_ESTIMATE_PX: f32 = 34.0;
const DESCRIPTION_EXTRA_HEIGHT_PX: f32 = 16.0;
const POPUP_VERTICAL_PADDING_PX: f32 = 10.0;

/// One autocomplete suggestion shown inside an optional [`TagsInput`] popup.
#[derive(Clone, Debug)]
pub struct TagSuggestion {
    /// Canonical tag value committed when this suggestion is chosen.
    pub value: SharedString,
    /// Primary display label shown in the popup row.
    pub label: Property<SharedString>,
    /// Optional secondary description line shown below [`Self::label`].
    pub description: Option<Property<SharedString>>,
    /// Extra whitespace-separated terms matched during local filtering.
    pub keywords: SharedString,
    /// Optional section heading grouping related suggestions together.
    pub group: Option<SharedString>,
    /// Optional leading icon rendered inside the suggestion row.
    pub icon: Option<IconSource>,
    /// Disables selection and keyboard highlighting for this suggestion.
    pub disabled: bool,
}

impl TagSuggestion {
    /// Creates an enabled suggestion committing `value` with display `label`.
    pub fn new(value: impl Into<SharedString>, label: impl Into<Property<SharedString>>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            description: None,
            keywords: SharedString::from_static(""),
            group: None,
            icon: None,
            disabled: false,
        }
    }

    /// Creates a suggestion whose committed value and display label are both `label`.
    pub fn label_only(label: impl Into<SharedString>) -> Self {
        let label = label.into();
        Self::new(label.clone(), label)
    }

    /// Sets an optional secondary description displayed below [`Self::label`].
    pub fn description(mut self, description: impl Into<Property<SharedString>>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Sets extra search keywords matched during local filtering.
    pub fn keywords(mut self, keywords: impl Into<SharedString>) -> Self {
        self.keywords = keywords.into();
        self
    }

    /// Assigns this suggestion to a named visual group section.
    pub fn group(mut self, group: impl Into<SharedString>) -> Self {
        self.group = Some(group.into());
        self
    }

    /// Sets a leading icon displayed next to [`Self::label`].
    pub fn icon(mut self, icon: impl Into<IconSource>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Marks this individual suggestion as disabled.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl From<&str> for TagSuggestion {
    fn from(value: &str) -> Self {
        Self::label_only(value.to_owned())
    }
}

impl From<String> for TagSuggestion {
    fn from(value: String) -> Self {
        Self::label_only(value)
    }
}

impl From<SharedString> for TagSuggestion {
    fn from(value: SharedString) -> Self {
        Self::label_only(value)
    }
}

#[derive(Clone)]
enum TagSuggestionsSource {
    Fixed(Rc<[TagSuggestion]>),
    Signal(Signal<Vec<TagSuggestion>>),
    Property(Property<Vec<TagSuggestion>>),
}

impl TagSuggestionsSource {
    fn read_rc(&self, r: &ReadContext<'_>) -> Result<Rc<[TagSuggestion]>> {
        match self {
            Self::Fixed(items) => Ok(Rc::clone(items)),
            Self::Signal(sig) => Ok(Rc::from(r.read(*sig)?.as_slice())),
            Self::Property(prop) => Ok(Rc::from(r.read_prop(prop)?.as_slice())),
        }
    }
}

/// Opaque suggestions source produced by [`IntoTagSuggestions`].
#[doc(hidden)]
#[derive(Clone)]
pub struct TagSuggestions(TagSuggestionsSource);

/// Converts collections, signals, or properties of [`TagSuggestion`] or strings into a
/// [`TagsInput`] suggestions source.
pub trait IntoTagSuggestions {
    #[doc(hidden)]
    fn into_tag_suggestions(self) -> TagSuggestions;
}

impl IntoTagSuggestions for Vec<TagSuggestion> {
    fn into_tag_suggestions(self) -> TagSuggestions {
        TagSuggestions(TagSuggestionsSource::Fixed(Rc::from(self)))
    }
}

impl IntoTagSuggestions for Rc<[TagSuggestion]> {
    fn into_tag_suggestions(self) -> TagSuggestions {
        TagSuggestions(TagSuggestionsSource::Fixed(self))
    }
}

impl IntoTagSuggestions for Signal<Vec<TagSuggestion>> {
    fn into_tag_suggestions(self) -> TagSuggestions {
        TagSuggestions(TagSuggestionsSource::Signal(self))
    }
}

impl IntoTagSuggestions for Property<Vec<TagSuggestion>> {
    fn into_tag_suggestions(self) -> TagSuggestions {
        TagSuggestions(TagSuggestionsSource::Property(self))
    }
}

impl IntoTagSuggestions for Vec<SharedString> {
    fn into_tag_suggestions(self) -> TagSuggestions {
        let items: Vec<TagSuggestion> = self.into_iter().map(TagSuggestion::from).collect();
        TagSuggestions(TagSuggestionsSource::Fixed(Rc::from(items)))
    }
}

impl IntoTagSuggestions for Vec<&'static str> {
    fn into_tag_suggestions(self) -> TagSuggestions {
        let items: Vec<TagSuggestion> = self
            .into_iter()
            .map(|s| TagSuggestion::label_only(SharedString::from_static(s)))
            .collect();
        TagSuggestions(TagSuggestionsSource::Fixed(Rc::from(items)))
    }
}

impl IntoTagSuggestions for Vec<String> {
    fn into_tag_suggestions(self) -> TagSuggestions {
        let items: Vec<TagSuggestion> = self.into_iter().map(TagSuggestion::from).collect();
        TagSuggestions(TagSuggestionsSource::Fixed(Rc::from(items)))
    }
}

#[derive(Clone)]
struct TagsInputStyleResolver {
    runtime: Option<WidgetThemeRuntime>,
    explicit_theme: Option<WidgetThemeRuntime>,
    variant: Option<String>,
    size: ControlSize,
    full_width: bool,
    pill_tags: bool,
    transition_duration: Duration,
    style_hook: Option<TagsInputStyleHook>,
    chip_style_hook: Option<TagChipStyleHook>,
    suggestion_style_hook: Option<TagSuggestionStyleHook>,
}

struct PopupOverlaySpec {
    model: SuggestionsModel,
    popup: PopupController,
    has_rows: Signal<bool>,
    active_idx: Signal<Option<usize>>,
    row_keys: Signal<Vec<PickerRowKey>>,
    list_height: Signal<Length>,
    anchor: AnchorHandle,
    group_sem: SemanticHandle,
    listbox_sem: SemanticHandle,
}

#[derive(Clone, Debug, PartialEq)]
struct TagsInputVisual {
    style: TagsInputStyle,
    animations_enabled: bool,
}

impl TagsInputStyleResolver {
    fn spec(&self) -> TagsInputSpec<'_> {
        TagsInputSpec {
            variant: self.variant.as_deref(),
            size: self.size,
            full_width: self.full_width,
            pill_tags: self.pill_tags,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn resolve_frame(
        &self,
        r: &ReadContext<'_>,
        disabled_prop: &Property<bool>,
        invalid_sig: Signal<bool>,
        hovered: Signal<bool>,
        focused: Signal<bool>,
        focus_visible: Signal<bool>,
        clear_hovered: Signal<bool>,
        clear_pressed: Signal<bool>,
    ) -> Result<TagsInputVisual> {
        let disabled = r.read_prop(disabled_prop)?;
        let state = TagsInputFrameState {
            hovered: !disabled && *r.read(hovered)?,
            focused: !disabled && *r.read(focused)?,
            focus_visible: !disabled && *r.read(focus_visible)?,
            disabled,
            invalid: *r.read(invalid_sig)?,
            clear_hovered: !disabled && *r.read(clear_hovered)?,
            clear_pressed: !disabled && *r.read(clear_pressed)?,
        };
        let spec = self.spec();
        let (mut style, animations_enabled) = match self.runtime {
            Some(rt) => {
                let theme_state = r.read(rt.state_signal())?;
                (
                    theme_state.theme.tags_input_style(spec, state),
                    !theme_state.reduced_motion && !self.transition_duration.is_zero(),
                )
            }
            None => (
                UnstyledTheme.tags_input_style(spec, state),
                !self.transition_duration.is_zero(),
            ),
        };
        if let Some(hook) = &self.style_hook {
            hook(&mut style, state, r)?;
        }
        Ok(TagsInputVisual {
            style,
            animations_enabled,
        })
    }

    fn resolve_chip(
        &self,
        r: &ReadContext<'_>,
        disabled_sig: Signal<bool>,
        hovered: Signal<bool>,
        selected: Signal<bool>,
        remove_hovered: Signal<bool>,
        remove_pressed: Signal<bool>,
    ) -> Result<TagChipStyle> {
        let disabled = *r.read(disabled_sig)?;
        let state = TagChipState {
            hovered: !disabled && *r.read(hovered)?,
            selected: *r.read(selected)?,
            disabled,
            remove_hovered: !disabled && *r.read(remove_hovered)?,
            remove_pressed: !disabled && *r.read(remove_pressed)?,
        };
        let spec = self.spec();
        let mut style = match self.runtime {
            Some(rt) => r.read(rt.state_signal())?.theme.tag_chip_style(spec, state),
            None => UnstyledTheme.tag_chip_style(spec, state),
        };
        if let Some(hook) = &self.chip_style_hook {
            hook(&mut style, state, r)?;
        }
        Ok(style)
    }

    fn resolve_suggestion(
        &self,
        r: &ReadContext<'_>,
        disabled: bool,
        highlighted: Signal<bool>,
    ) -> Result<TagSuggestionStyle> {
        let state = TagSuggestionState {
            highlighted: !disabled && *r.read(highlighted)?,
            disabled,
        };
        let spec = self.spec();
        let mut style = match self.runtime {
            Some(rt) => r
                .read(rt.state_signal())?
                .theme
                .tag_suggestion_style(spec, state),
            None => UnstyledTheme.tag_suggestion_style(spec, state),
        };
        if let Some(hook) = &self.suggestion_style_hook {
            hook(&mut style, state, r)?;
        }
        Ok(style)
    }
}

fn sanitize_single_line(raw: &str) -> String {
    raw.chars().filter(|c| *c != '\r' && *c != '\n').collect()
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

fn splice_draft_text(current: &str, selection: TextSelection, inserted: &str) -> String {
    let range = selection.range();
    let mut combined = String::with_capacity(current.len() - range.len() + inserted.len());
    combined.push_str(&current[..range.start]);
    combined.push_str(inserted);
    combined.push_str(&current[range.end..]);
    combined
}

#[derive(Clone)]
struct VersionedSuggestions {
    generation: u64,
    items: Rc<[TagSuggestion]>,
}

impl PartialEq for VersionedSuggestions {
    fn eq(&self, other: &Self) -> bool {
        self.generation == other.generation
    }
}

#[derive(Clone)]
struct SuggestionsModel {
    source: TagSuggestionsSource,
    allow_custom: bool,
    filtering: bool,
    hide_selected: bool,
    open_on_focus: bool,
    loading: Property<bool>,
    loading_label: Property<SharedString>,
    empty_label: Property<SharedString>,
    max_popup_height: Pixels,
    placement: OverlayPlacement,
    match_trigger_width: bool,
}

#[derive(Clone)]
struct TagsCallbacks {
    on_change: Option<TagsChangeCallback>,
    on_add: Option<TagEventCallback>,
    on_remove: Option<TagEventCallback>,
    on_error: Option<TagErrorCallback>,
    on_draft_change: Option<DraftChangeCallback>,
}

impl TagsCallbacks {
    fn emit_change(&self, state: &TagsInputState, cx: &mut Context<'_>) -> Result<()> {
        if let Some(cb) = &self.on_change {
            let tags = state.tags(cx)?;
            cb(&tags, cx)?;
        }
        Ok(())
    }

    fn emit_add(&self, tag: &SharedString, cx: &mut Context<'_>) -> Result<()> {
        if let Some(cb) = &self.on_add {
            cb(tag, cx)?;
        }
        Ok(())
    }

    fn emit_remove(&self, tag: &SharedString, cx: &mut Context<'_>) -> Result<()> {
        if let Some(cb) = &self.on_remove {
            cb(tag, cx)?;
        }
        Ok(())
    }

    fn emit_error(&self, err: &TagsInputError, cx: &mut Context<'_>) -> Result<()> {
        if let Some(cb) = &self.on_error {
            cb(err, cx)?;
        }
        Ok(())
    }

    fn emit_draft_change(&self, draft: &str, cx: &mut Context<'_>) -> Result<()> {
        if let Some(cb) = &self.on_draft_change {
            cb(draft, cx)?;
        }
        Ok(())
    }
}

#[derive(Clone)]
struct PopupController {
    open_sig: Signal<bool>,
    active_value: Signal<Option<SharedString>>,
    scroll: ListScrollHandle,
    suggestions_sig: Signal<VersionedSuggestions>,
    filtered_sig: Signal<FilteredPicker>,
    allow_custom: bool,
    loading: Property<bool>,
}

impl PopupController {
    fn is_open(&self, cx: &Context<'_>) -> Result<bool> {
        Ok(*cx.read(self.open_sig)?)
    }

    fn set_open(&self, next: bool, cx: &mut Context<'_>) -> Result<()> {
        cx.set(self.open_sig, next)?;
        if !next {
            cx.set(self.active_value, None)?;
        }
        Ok(())
    }

    fn active_item_index(&self, cx: &Context<'_>) -> Result<Option<usize>> {
        let Some(ref target) = *cx.read(self.active_value)? else {
            return Ok(None);
        };
        let suggestions = cx.read(self.suggestions_sig)?;
        let filtered = cx.read(self.filtered_sig)?;
        Ok(filtered
            .enabled
            .iter()
            .find(|&&(idx, _)| {
                suggestions
                    .items
                    .get(idx)
                    .is_some_and(|item| &item.value == target)
            })
            .map(|&(idx, _)| idx))
    }

    fn step_highlight(&self, delta: isize, cx: &mut Context<'_>) -> Result<()> {
        let cur = self.active_item_index(cx)?;
        let filtered = cx.read(self.filtered_sig)?;
        let suggestions = cx.read(self.suggestions_sig)?;
        let Some((opt_idx, row_idx)) = step_picker_enabled(&filtered.enabled, cur, delta) else {
            return Ok(());
        };
        if let Some(item) = suggestions.items.get(opt_idx) {
            cx.set(self.active_value, Some(item.value.clone()))?;
            self.scroll.scroll_to(row_idx, ScrollAlignment::Nearest);
        }
        Ok(())
    }
}

#[derive(Clone)]
struct KeyHandlerConfig {
    state: TagsInputState,
    disabled_prop: Property<bool>,
    read_only_prop: Property<bool>,
    max_draft_length: Option<usize>,
    callbacks: TagsCallbacks,
    popup: Option<PopupController>,
}

fn submit_draft_with_callbacks(
    cx: &mut Context<'_>,
    state: &TagsInputState,
    callbacks: &TagsCallbacks,
    popup: Option<&PopupController>,
) -> Result<bool> {
    match state.submit_draft(cx)? {
        Ok(added) => {
            callbacks.emit_draft_change("", cx)?;
            callbacks.emit_add(&added, cx)?;
            callbacks.emit_change(state, cx)?;
            if let Some(popup) = popup {
                cx.set(popup.active_value, None)?;
                if state.is_limit_reached(cx)? {
                    popup.set_open(false, cx)?;
                }
            }
            Ok(true)
        }
        Err(err) => {
            callbacks.emit_error(&err, cx)?;
            Ok(false)
        }
    }
}

fn commit_suggestion_item(
    cx: &mut Context<'_>,
    state: &TagsInputState,
    callbacks: &TagsCallbacks,
    popup: &PopupController,
    value: &SharedString,
    refocus: Option<FocusHandle>,
) -> Result<()> {
    let had_draft = !state.draft(cx)?.is_empty();
    match state.add(cx, value.as_str())? {
        Ok(added) => {
            state.clear_draft(cx)?;
            if had_draft {
                callbacks.emit_draft_change("", cx)?;
            }
            callbacks.emit_add(&added, cx)?;
            callbacks.emit_change(state, cx)?;
            cx.set(popup.active_value, None)?;
            if state.is_limit_reached(cx)? {
                popup.set_open(false, cx)?;
            }
        }
        Err(err) => {
            state.set_error(cx, Some(err.clone()))?;
            callbacks.emit_error(&err, cx)?;
        }
    }
    if let Some(handle) = refocus {
        cx.focus(handle)?;
    }
    Ok(())
}

fn commit_combined_segments(
    cx: &mut Context<'_>,
    cfg: &KeyHandlerConfig,
    combined: &str,
) -> Result<()> {
    let (added, err, failed_segments) =
        cfg.state.commit_segments_collecting_failed(cx, combined)?;
    if !added.is_empty() || err.is_some() {
        let next_draft = failed_segments.join(", ");
        let draft = cfg.state.draft_signal();
        if next_draft != cx.read(draft)?.text() {
            cx.update_in_place(draft, |s| {
                s.edit_transaction(|s| {
                    s.cancel_preedit();
                    s.select_all();
                    s.commit(&next_draft);
                })
            })?;
            cfg.callbacks.emit_draft_change(&next_draft, cx)?;
        }
        for tag in &added {
            cfg.callbacks.emit_add(tag, cx)?;
        }
        if !added.is_empty() {
            cfg.callbacks.emit_change(&cfg.state, cx)?;
        }
        if let Some(err) = &err {
            cfg.callbacks.emit_error(err, cx)?;
        }
        if let Some(popup) = &cfg.popup {
            cx.set(popup.active_value, None)?;
            if cfg.state.is_limit_reached(cx)? {
                popup.set_open(false, cx)?;
            }
        }
    }
    Ok(())
}

fn apply_committed_draft_edit(
    cx: &mut Context<'_>,
    cfg: &KeyHandlerConfig,
    coalesce: bool,
    edit: impl FnOnce(&mut TextInputState),
) -> Result<()> {
    let draft_sig = cfg.state.draft_signal();
    if cx.update_in_place(draft_sig, |s| {
        let before = s.text_revision();
        if coalesce {
            edit(s)
        } else {
            s.edit_transaction(edit)
        }
        before != s.text_revision()
    })? {
        let after = cx.read(draft_sig)?.text().to_owned();
        cfg.state.cancel_selection(cx)?;
        cfg.callbacks.emit_draft_change(&after, cx)?;
        if let Some(popup) = &cfg.popup
            && !popup.is_open(cx)?
        {
            popup.set_open(true, cx)?;
        }
    }
    Ok(())
}

fn insert_draft_text(
    cx: &mut Context<'_>,
    cfg: &KeyHandlerConfig,
    raw: &str,
    coalesce: bool,
) -> Result<()> {
    let text = sanitize_single_line(raw);
    if text.is_empty() {
        return Ok(());
    }
    let draft_sig = cfg.state.draft_signal();
    let draft = cx.read(draft_sig)?;
    let bounded = clamp_insertion(draft.text(), draft.selection(), &text, cfg.max_draft_length);
    if bounded.is_empty() && draft.selection().range().is_empty() {
        return Ok(());
    }
    apply_committed_draft_edit(cx, cfg, coalesce, |s| s.commit(&bounded))
}

fn handle_paste(cx: &mut KeyDownContext<'_>, cfg: &KeyHandlerConfig) -> Result<()> {
    let cfg = cfg.clone();
    cx.paste_text(move |text, cx| {
        let draft = cx.read(cfg.state.draft_signal())?;
        if cfg.disabled_prop.read_in(cx)?
            || cfg.read_only_prop.read_in(cx)?
            || draft.preedit().is_some()
        {
            return Ok(());
        }
        let delimiters = cfg.state.options(cx)?.delimiters;
        if text
            .chars()
            .any(|c| matches!(c, '\n' | '\r') || delimiters.contains(&c))
        {
            let combined = splice_draft_text(draft.text(), draft.selection(), &text);
            commit_combined_segments(cx, &cfg, &combined)
        } else {
            insert_draft_text(cx, &cfg, &text, false)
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
    let draft_sig = cfg.state.draft_signal();
    if cx.read(draft_sig)?.preedit().is_some() {
        return Ok(());
    }

    let read_only = cfg.read_only_prop.read_in(cx)?;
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
                cx.update_in_place(draft_sig, TextInputState::select_all)?;
            }
            Key::Character(ch @ ('c' | 'x')) if !mods.shift => {
                let selected = cx.read(draft_sig)?.selected_text().to_owned();
                if !selected.is_empty() {
                    let write = cx.clipboard().write_text_async(selected);
                    cx.spawn(move |_| write);
                    if ch == 'x' && !read_only {
                        apply_committed_draft_edit(cx, cfg, false, |s| s.commit(""))?;
                    }
                }
            }
            Key::Character('v') if !mods.shift => {
                if !read_only {
                    handle_paste(cx, cfg)?;
                }
            }
            Key::Character('z') | Key::Character('y')
                if normalized_key == Key::Character('z') || !mods.shift =>
            {
                if !read_only {
                    let changed = cx.update_in_place(draft_sig, |s| {
                        let revision = s.text_revision();
                        if mods.shift || normalized_key == Key::Character('y') {
                            s.redo();
                        } else {
                            s.undo();
                        }
                        revision != s.text_revision()
                    })?;
                    if changed {
                        let text = cx.read(draft_sig)?.text().to_owned();
                        cfg.state.cancel_selection(cx)?;
                        cfg.callbacks.emit_draft_change(&text, cx)?;
                    }
                }
            }
            Key::Named(NamedKey::Home) => {
                cx.update_in_place(draft_sig, |s| {
                    if mods.shift {
                        s.extend_selection(CaretMove::Start);
                    } else {
                        s.move_caret(CaretMove::Start);
                    }
                })?;
            }
            Key::Named(NamedKey::End) => {
                cx.update_in_place(draft_sig, |s| {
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
            if !read_only {
                let delimiters = cfg.state.options(cx)?.delimiters;
                if delimiters.contains(ch) {
                    let draft_text = cx.read(draft_sig)?.text().to_owned();
                    if !draft_text.trim().is_empty() {
                        submit_draft_with_callbacks(
                            cx,
                            &cfg.state,
                            &cfg.callbacks,
                            cfg.popup.as_ref(),
                        )?;
                    } else if !draft_text.is_empty() {
                        cfg.state.clear_draft(cx)?;
                        cfg.callbacks.emit_draft_change("", cx)?;
                    }
                } else {
                    let mut buf = [0; 4];
                    insert_draft_text(cx, cfg, ch.encode_utf8(&mut buf), true)?;
                }
            }
        }
        Key::Text(value)
            if !mods.control && !mods.meta && !mods.alt && !value.chars().any(char::is_control) =>
        {
            if !read_only {
                let delimiters = cfg.state.options(cx)?.delimiters;
                if value.chars().any(|c| delimiters.contains(&c)) {
                    let draft = cx.read(draft_sig)?;
                    let combined = splice_draft_text(draft.text(), draft.selection(), value);
                    commit_combined_segments(cx, cfg, &combined)?;
                } else {
                    insert_draft_text(cx, cfg, value, true)?;
                }
            }
        }
        Key::Named(NamedKey::Enter) if !mods.control && !mods.meta && !mods.alt => {
            if read_only {
                return Ok(());
            }
            if let Some(popup) = &cfg.popup {
                let is_open = popup.is_open(cx)?;
                let loading_now = popup.loading.read_in(cx)?;
                if is_open && !loading_now {
                    if let Some(idx) = popup.active_item_index(cx)? {
                        let val = cx
                            .read(popup.suggestions_sig)?
                            .items
                            .get(idx)
                            .map(|item| item.value.clone());
                        if let Some(val) = val {
                            commit_suggestion_item(
                                cx,
                                &cfg.state,
                                &cfg.callbacks,
                                popup,
                                &val,
                                None,
                            )?;
                            cx.prevent_default();
                            return Ok(());
                        }
                    } else if !popup.allow_custom {
                        let draft_trimmed = cx.read(draft_sig)?.text().trim().to_owned();
                        if !draft_trimmed.is_empty() {
                            let matched_val = {
                                let suggestions = cx.read(popup.suggestions_sig)?.items.clone();
                                let enabled = cx.read(popup.filtered_sig)?.enabled.clone();
                                let mut found = None;
                                for (idx, _) in enabled {
                                    if let Some(item) = suggestions.get(idx) {
                                        let label = item.label.read_in(cx)?;
                                        if label.eq_ignore_ascii_case(&draft_trimmed)
                                            || item.value.eq_ignore_ascii_case(&draft_trimmed)
                                        {
                                            found = Some(item.value.clone());
                                            break;
                                        }
                                    }
                                }
                                found
                            };
                            if let Some(val) = matched_val {
                                commit_suggestion_item(
                                    cx,
                                    &cfg.state,
                                    &cfg.callbacks,
                                    popup,
                                    &val,
                                    None,
                                )?;
                            } else {
                                let err = TagsInputError::Invalid(SharedString::from_static(
                                    "Select a suggested tag",
                                ));
                                cfg.state.set_error(cx, Some(err.clone()))?;
                                cfg.callbacks.emit_error(&err, cx)?;
                            }
                            cx.prevent_default();
                            return Ok(());
                        }
                    }
                } else if !popup.allow_custom {
                    if !is_open {
                        popup.set_open(true, cx)?;
                    }
                    cx.prevent_default();
                    return Ok(());
                }
            }
            submit_draft_with_callbacks(cx, &cfg.state, &cfg.callbacks, cfg.popup.as_ref())?;
        }
        Key::Named(NamedKey::Escape) => {
            if let Some(popup) = &cfg.popup
                && popup.is_open(cx)?
            {
                popup.set_open(false, cx)?;
                cx.prevent_default();
                return Ok(());
            }
            if cfg.state.selected_index(cx)?.is_some() || cfg.state.error(cx)?.is_some() {
                cfg.state.cancel_selection(cx)?;
            } else {
                return Ok(());
            }
        }
        Key::Named(NamedKey::Tab) if !mods.control && !mods.alt && !mods.meta => {
            if let Some(popup) = &cfg.popup
                && popup.is_open(cx)?
            {
                popup.set_open(false, cx)?;
            }
            return Ok(());
        }
        Key::Named(NamedKey::ArrowDown) if !mods.control && !mods.meta && !mods.alt => {
            let Some(popup) = &cfg.popup else {
                return Ok(());
            };
            if !popup.is_open(cx)? {
                popup.set_open(true, cx)?;
            } else {
                popup.step_highlight(1, cx)?;
            }
        }
        Key::Named(NamedKey::ArrowUp) if !mods.control && !mods.meta && !mods.alt => {
            let Some(popup) = &cfg.popup else {
                return Ok(());
            };
            if !popup.is_open(cx)? {
                popup.set_open(true, cx)?;
            } else {
                popup.step_highlight(-1, cx)?;
            }
        }
        &Key::ArrowLeft | &Key::ArrowRight
            if line_jump || word_jump || (!mods.control && !mods.meta && !mods.alt) =>
        {
            let draft_empty = cx.read(draft_sig)?.text().is_empty();
            if draft_empty && !mods.shift && !mods.control && !mods.meta && !mods.alt {
                cfg.state
                    .navigate_selection(cx, event.key == Key::ArrowRight)?;
            } else {
                let movement = match event.key {
                    Key::ArrowLeft if line_jump => CaretMove::Start,
                    Key::ArrowRight if line_jump => CaretMove::End,
                    Key::ArrowLeft if word_jump => CaretMove::PreviousWord,
                    Key::ArrowRight if word_jump => CaretMove::NextWord,
                    Key::ArrowLeft => CaretMove::Previous,
                    _ => CaretMove::Next,
                };
                cx.update_in_place(draft_sig, |s| {
                    if mods.shift {
                        s.extend_selection(movement);
                    } else {
                        s.move_caret(movement);
                    }
                })?;
            }
        }
        &Key::Home | &Key::End if !mods.control && !mods.meta && !mods.alt => {
            let movement = match event.key {
                Key::Home => CaretMove::Start,
                _ => CaretMove::End,
            };
            cx.update_in_place(draft_sig, |s| {
                if mods.shift {
                    s.extend_selection(movement);
                } else {
                    s.move_caret(movement);
                }
            })?;
        }
        &Key::Backspace if line_jump || word_jump || (!mods.control && !mods.meta && !mods.alt) => {
            if !read_only {
                let draft_empty = cx.read(draft_sig)?.text().is_empty();
                if draft_empty && !line_jump && !word_jump && !mods.shift {
                    if let Some(removed) = cfg.state.backspace_empty(cx)? {
                        cfg.callbacks.emit_remove(&removed, cx)?;
                        cfg.callbacks.emit_change(&cfg.state, cx)?;
                    }
                } else {
                    apply_committed_draft_edit(cx, cfg, !word_jump && !line_jump, |s| {
                        if s.selection().range().is_empty() {
                            if line_jump {
                                s.extend_selection(CaretMove::Start);
                            } else if word_jump {
                                s.extend_selection(CaretMove::PreviousWord);
                            }
                        }
                        s.backspace();
                    })?;
                }
            }
        }
        &Key::Delete if line_jump || word_jump || (!mods.control && !mods.meta && !mods.alt) => {
            if !read_only {
                let draft_empty = cx.read(draft_sig)?.text().is_empty();
                if draft_empty && cfg.state.selected_index(cx)?.is_some() {
                    if let Some(removed) = cfg.state.delete_selected(cx)? {
                        cfg.callbacks.emit_remove(&removed, cx)?;
                        cfg.callbacks.emit_change(&cfg.state, cx)?;
                    }
                } else {
                    apply_committed_draft_edit(cx, cfg, !word_jump && !line_jump, |s| {
                        if s.selection().range().is_empty() {
                            if line_jump {
                                s.extend_selection(CaretMove::End);
                            } else if word_jump {
                                s.extend_selection(CaretMove::NextWord);
                            }
                        }
                        s.delete_forward();
                    })?;
                }
            }
        }
        _ => return Ok(()),
    }

    cx.prevent_default();
    Ok(())
}

/// Wrapping multi-tag chip input widget bound to a [`TagsInputState`].
pub struct TagsInput {
    state: TagsInputState,
    placeholder: Property<SharedString>,
    accessible_label: Property<SharedString>,
    disabled: Property<bool>,
    read_only: Property<bool>,
    invalid: Property<bool>,
    max_draft_length: Option<usize>,
    clearable: bool,
    pill_tags: bool,
    auto_focus: bool,
    focus_handle: Option<FocusHandle>,
    prefix_icon: Option<IconSource>,
    suggestions: Option<SuggestionsModel>,
    on_change: Option<TagsChangeCallback>,
    on_add: Option<TagEventCallback>,
    on_remove: Option<TagEventCallback>,
    on_error: Option<TagErrorCallback>,
    on_draft_change: Option<DraftChangeCallback>,
    on_focus: Option<VoidCallback>,
    on_blur: Option<VoidCallback>,
    full_width: bool,
    variant: Option<String>,
    size: ControlSize,
    icons: WidgetIcons,
    theme: Option<WidgetThemeRuntime>,
    user_style: StyleRefinement,
    style_hook: Option<TagsInputStyleHook>,
    chip_style_hook: Option<TagChipStyleHook>,
    suggestion_style_hook: Option<TagSuggestionStyleHook>,
    decorator: Option<TagsInputDecorator>,
    transition_duration: Duration,
}

impl TagsInput {
    /// Creates a [`TagsInput`] bound to retained reactive `state`.
    pub fn new(state: TagsInputState) -> Self {
        Self {
            state,
            placeholder: Property::from(SharedString::from_static("Add a tag...")),
            accessible_label: Property::from(SharedString::from_static("Tags")),
            disabled: Property::from(false),
            read_only: Property::from(false),
            invalid: Property::from(false),
            max_draft_length: None,
            clearable: false,
            pill_tags: false,
            auto_focus: false,
            focus_handle: None,
            prefix_icon: None,
            suggestions: None,
            on_change: None,
            on_add: None,
            on_remove: None,
            on_error: None,
            on_draft_change: None,
            on_focus: None,
            on_blur: None,
            full_width: false,
            variant: None,
            size: ControlSize::Md,
            icons: WidgetIcons::default(),
            theme: None,
            user_style: StyleRefinement::default(),
            style_hook: None,
            chip_style_hook: None,
            suggestion_style_hook: None,
            decorator: None,
            transition_duration: Duration::from_millis(140),
        }
    }

    /// Sets placeholder text displayed when the draft buffer is empty.
    pub fn placeholder(mut self, text: impl Into<Property<SharedString>>) -> Self {
        self.placeholder = text.into();
        self
    }

    /// Sets the semantic accessible label announced for the group and draft editor.
    pub fn accessible_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.accessible_label = label.into();
        self
    }

    /// Controls whether interaction, editing, focus, and chip removal are disabled.
    pub fn disabled(mut self, disabled: impl Into<Property<bool>>) -> Self {
        self.disabled = disabled.into();
        self
    }

    /// Prevents adding or removing tags while keeping focus and copying available.
    pub fn read_only(mut self, read_only: impl Into<Property<bool>>) -> Self {
        self.read_only = read_only.into();
        self
    }

    /// Forces the `"invalid"` visual variant in addition to [`TagsInputState::error_signal`].
    pub fn invalid(mut self, invalid: impl Into<Property<bool>>) -> Self {
        self.invalid = invalid.into();
        self
    }

    /// Limits accepted draft input length in Unicode scalar characters.
    pub fn max_draft_length(mut self, limit: usize) -> Self {
        self.max_draft_length = Some(limit);
        self
    }

    /// Shows a trailing clear-all button when tags or draft text are non-empty and editable.
    pub fn clearable(mut self, clearable: bool) -> Self {
        self.clearable = clearable;
        self
    }

    /// Uses fully rounded pill corners on tag chips when `true`.
    pub fn pill_tags(mut self, pill: bool) -> Self {
        self.pill_tags = pill;
        self
    }

    /// Requests initial focus when mounted.
    pub fn auto_focus(mut self, auto_focus: bool) -> Self {
        self.auto_focus = auto_focus;
        self
    }

    /// Reuses an application-managed [`FocusHandle`] for the inline draft editor.
    pub fn focus_handle(mut self, handle: FocusHandle) -> Self {
        self.focus_handle = Some(handle);
        self
    }

    /// Displays an optional leading icon inside the left edge of the frame.
    pub fn prefix_icon(mut self, icon: impl Into<IconSource>) -> Self {
        self.prefix_icon = Some(icon.into());
        self
    }

    /// Enables an anchored autocomplete suggestions popup populated from `suggestions`.
    pub fn suggestions(mut self, suggestions: impl IntoTagSuggestions) -> Self {
        let model = self.suggestions.get_or_insert_with(|| SuggestionsModel {
            source: TagSuggestionsSource::Fixed(Rc::from([])),
            allow_custom: true,
            filtering: true,
            hide_selected: true,
            open_on_focus: true,
            loading: Property::from(false),
            loading_label: Property::from(SharedString::from_static("Loading...")),
            empty_label: Property::from(SharedString::from_static("No matching tags")),
            max_popup_height: px(240.0),
            placement: OverlayPlacement::Below,
            match_trigger_width: true,
        });
        model.source = suggestions.into_tag_suggestions().0;
        self
    }

    fn suggestions_mut(&mut self) -> &mut SuggestionsModel {
        self.suggestions.get_or_insert_with(|| SuggestionsModel {
            source: TagSuggestionsSource::Fixed(Rc::from([])),
            allow_custom: true,
            filtering: true,
            hide_selected: true,
            open_on_focus: true,
            loading: Property::from(false),
            loading_label: Property::from(SharedString::from_static("Loading...")),
            empty_label: Property::from(SharedString::from_static("No matching tags")),
            max_popup_height: px(240.0),
            placement: OverlayPlacement::Below,
            match_trigger_width: true,
        })
    }

    /// Controls whether pressing `Enter` can create custom tags outside configured [`Self::suggestions`] (default `true`).
    pub fn allow_custom(mut self, allow: bool) -> Self {
        self.suggestions_mut().allow_custom = allow;
        self
    }

    /// Enables or disables built-in local filtering of [`Self::suggestions`] by draft text (default `true`).
    pub fn filtering(mut self, filtering: bool) -> Self {
        self.suggestions_mut().filtering = filtering;
        self
    }

    /// Hides suggestions that already exist in committed tags unless duplicates are allowed (default `true`).
    pub fn hide_selected_suggestions(mut self, hide: bool) -> Self {
        self.suggestions_mut().hide_selected = hide;
        self
    }

    /// Controls whether focusing the input opens the suggestions popup automatically (default `true`).
    pub fn open_on_focus(mut self, open: bool) -> Self {
        self.suggestions_mut().open_on_focus = open;
        self
    }

    /// Displays the loading message and suspends suggestion selection while `loading` is `true`.
    pub fn loading(mut self, loading: impl Into<Property<bool>>) -> Self {
        self.suggestions_mut().loading = loading.into();
        self
    }

    /// Sets the status message displayed inside the suggestions popup while [`Self::loading`] is `true`.
    pub fn loading_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.suggestions_mut().loading_label = label.into();
        self
    }

    /// Sets the message displayed inside the suggestions popup when no suggestions match.
    pub fn empty_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.suggestions_mut().empty_label = label.into();
        self
    }

    /// Sets the maximum height of the suggestions popup container.
    pub fn max_popup_height(mut self, height: Pixels) -> Self {
        self.suggestions_mut().max_popup_height = height.max(px(80.0));
        self
    }

    /// Preferred placement side for the suggestions popup.
    pub fn placement(mut self, placement: OverlayPlacement) -> Self {
        self.suggestions_mut().placement = placement;
        self
    }

    /// Matches the suggestions popup width to the `TagsInput` trigger width (default `true`).
    pub fn match_trigger_width(mut self, match_width: bool) -> Self {
        self.suggestions_mut().match_trigger_width = match_width;
        self
    }

    /// Registers a callback invoked after any user mutation adds, removes, or clears tags.
    pub fn on_change(
        mut self,
        handler: impl Fn(&[SharedString], &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }

    /// Registers a callback invoked for each tag added by user interaction.
    pub fn on_add(
        mut self,
        handler: impl Fn(&SharedString, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_add = Some(Rc::new(handler));
        self
    }

    /// Registers a callback invoked whenever a tag is removed by user interaction.
    pub fn on_remove(
        mut self,
        handler: impl Fn(&SharedString, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_remove = Some(Rc::new(handler));
        self
    }

    /// Registers a callback invoked when user submission fails validation.
    pub fn on_error(
        mut self,
        handler: impl Fn(&TagsInputError, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_error = Some(Rc::new(handler));
        self
    }

    /// Registers a callback invoked when keyboard or clear edits mutate the draft text.
    pub fn on_draft_change(
        mut self,
        handler: impl Fn(&str, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_draft_change = Some(Rc::new(handler));
        self
    }

    /// Registers a callback invoked when focus enters the widget.
    pub fn on_focus(mut self, handler: impl Fn(&mut Context<'_>) -> Result<()> + 'static) -> Self {
        self.on_focus = Some(Rc::new(handler));
        self
    }

    /// Registers a callback invoked when focus leaves the entire widget.
    pub fn on_blur(mut self, handler: impl Fn(&mut Context<'_>) -> Result<()> + 'static) -> Self {
        self.on_blur = Some(Rc::new(handler));
        self
    }

    /// Expands the container width to `100%` of its parent.
    pub fn full_width(mut self, full_width: bool) -> Self {
        self.full_width = full_width;
        self
    }

    /// Selects a named variant (`"outline"`, `"filled"`, `"subtle"`, or `"invalid"`).
    pub fn variant(mut self, variant: impl Into<String>) -> Self {
        self.variant = Some(variant.into());
        self
    }

    /// Applies a [`ControlSize`] density layer (`Sm`, `Md`, or `Lg`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    /// Merges widget-level [`WidgetIcons`] overrides.
    pub fn icons(mut self, icons: WidgetIcons) -> Self {
        self.icons = self.icons.merge(&icons);
        self
    }

    /// Overrides the icon used for chip remove and clear-all buttons.
    pub fn clear_icon(mut self, icon: impl Into<IconSource>) -> Self {
        self.icons.set(BuiltinIcon::Clear, icon);
        self
    }

    /// Sets transition duration for border/background/outline changes (`Duration::ZERO` disables motion).
    pub fn transition_duration(mut self, duration: Duration) -> Self {
        self.transition_duration = duration;
        self
    }

    /// Overrides the [`WidgetThemeRuntime`] instead of inheriting from [`crate::provide_widget_theme`].
    pub fn theme(mut self, runtime: WidgetThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Customizes the resolved [`TagsInputStyle`] frame and popup chrome.
    pub fn style_with(
        mut self,
        f: impl Fn(&mut TagsInputStyle, TagsInputFrameState) + 'static,
    ) -> Self {
        self.style_hook = Some(Rc::new(move |style, state, _| {
            f(style, state);
            Ok(())
        }));
        self
    }

    /// Customizes the resolved [`TagsInputStyle`] with reactive [`ReadContext`] access.
    pub fn style_with_cx(
        mut self,
        f: impl Fn(&mut TagsInputStyle, TagsInputFrameState, &ReadContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.style_hook = Some(Rc::new(f));
        self
    }

    /// Customizes each resolved [`TagChipStyle`] tag chip.
    pub fn chip_style_with(
        mut self,
        f: impl Fn(&mut TagChipStyle, TagChipState) + 'static,
    ) -> Self {
        self.chip_style_hook = Some(Rc::new(move |style, state, _| {
            f(style, state);
            Ok(())
        }));
        self
    }

    /// Customizes each resolved [`TagChipStyle`] with reactive [`ReadContext`] access.
    pub fn chip_style_with_cx(
        mut self,
        f: impl Fn(&mut TagChipStyle, TagChipState, &ReadContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.chip_style_hook = Some(Rc::new(f));
        self
    }

    /// Customizes each resolved [`TagSuggestionStyle`] autocomplete row.
    pub fn suggestion_style_with(
        mut self,
        f: impl Fn(&mut TagSuggestionStyle, TagSuggestionState) + 'static,
    ) -> Self {
        self.suggestion_style_hook = Some(Rc::new(move |style, state, _| {
            f(style, state);
            Ok(())
        }));
        self
    }

    /// Customizes each resolved [`TagSuggestionStyle`] with reactive [`ReadContext`] access.
    pub fn suggestion_style_with_cx(
        mut self,
        f: impl Fn(&mut TagSuggestionStyle, TagSuggestionState, &ReadContext<'_>) -> Result<()>
        + 'static,
    ) -> Self {
        self.suggestion_style_hook = Some(Rc::new(f));
        self
    }

    /// Wraps or replaces the built root [`Div`] before returning it.
    pub fn decorate(
        mut self,
        f: impl FnOnce(Div, &mut Context<'_>) -> Result<AnyElement> + 'static,
    ) -> Self {
        self.decorator = Some(Box::new(f));
        self
    }
}

impl Styled for TagsInput {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.user_style
    }
}

impl Render for TagsInput {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let explicit_theme = self.theme;
        let runtime = resolve_widget_theme(cx, explicit_theme);
        let resolved_icons = resolve_icons(cx, &self.icons);

        let hovered = cx.signal(false);
        let focused = cx.signal(false);
        let focus_visible = cx.signal(false);
        let clear_hovered = cx.signal(false);
        let clear_pressed = cx.signal(false);
        let focus_handle = self.focus_handle.unwrap_or_default();

        let state = self.state;
        let draft_sig = state.draft_signal();
        let entries_sig = state.entries_signal();
        let selected_id_sig = state.selected_id_signal();
        let error_sig = state.error_signal();
        let options_sig = state.options_signal();

        let _ = cx.update_in_place(draft_sig, |s| {
            s.set_history_enabled(true);
            s.set_masked(false);
        });

        let disabled_prop = self.disabled.clone();
        let disabled_sig = cx
            .derived({
                let disabled_prop = disabled_prop.clone();
                move |r| Ok(r.read_prop(&disabled_prop)?)
            })
            .expect("tags_input disabled signal");
        let read_only_prop = self.read_only.clone();
        let read_only_sig = cx
            .derived({
                let read_only_prop = read_only_prop.clone();
                move |r| Ok(r.read_prop(&read_only_prop)?)
            })
            .expect("tags_input read_only signal");

        let invalid_prop = self.invalid.clone();
        let effective_invalid = cx
            .derived({
                let invalid_prop = invalid_prop.clone();
                move |r| Ok(r.read_prop(&invalid_prop)? || r.read(error_sig)?.is_some())
            })
            .expect("tags_input invalid signal");

        let resolver = Rc::new(TagsInputStyleResolver {
            runtime,
            explicit_theme,
            variant: self.variant,
            size: self.size,
            full_width: self.full_width,
            pill_tags: self.pill_tags,
            transition_duration: self.transition_duration,
            style_hook: self.style_hook,
            chip_style_hook: self.chip_style_hook,
            suggestion_style_hook: self.suggestion_style_hook,
        });

        let visual = cx
            .derived({
                let resolver = Rc::clone(&resolver);
                let disabled_prop = disabled_prop.clone();
                move |r| {
                    resolver.resolve_frame(
                        r,
                        &disabled_prop,
                        effective_invalid,
                        hovered,
                        focused,
                        focus_visible,
                        clear_hovered,
                        clear_pressed,
                    )
                }
            })
            .expect("tags_input visual signal");

        let initial_visual = cx.read(visual).expect("tags_input visual").clone();
        let timing = if initial_visual.animations_enabled {
            Transition::new(self.transition_duration).ease_out()
        } else {
            Transition::new(Duration::ZERO)
        };

        let edit_blocked = cx
            .derived({
                let disabled_prop = disabled_prop.clone();
                let read_only_prop = read_only_prop.clone();
                move |r| Ok(r.read_prop(&disabled_prop)? || r.read_prop(&read_only_prop)?)
            })
            .expect("tags_input edit_blocked");
        let ime_enabled = cx
            .derived(move |r| Ok(!*r.read(edit_blocked)?))
            .expect("tags_input ime_enabled");

        let show_placeholder = cx
            .derived(move |r| {
                let draft = r.read(draft_sig)?;
                if !draft.text().is_empty() || draft.preedit().is_some() {
                    return Ok(false);
                }
                let limit = r.read(options_sig)?.max_tags;
                let count = r.read(entries_sig)?.len();
                Ok(!limit.is_some_and(|max| count >= max))
            })
            .expect("tags_input placeholder visibility");

        let show_clear = cx
            .derived(move |r| {
                if !self.clearable || *r.read(disabled_sig)? || *r.read(read_only_sig)? {
                    return Ok(false);
                }
                Ok(!r.read(entries_sig)?.is_empty() || !r.read(draft_sig)?.text().is_empty())
            })
            .expect("tags_input clear visibility");

        let callbacks = TagsCallbacks {
            on_change: self.on_change,
            on_add: self.on_add,
            on_remove: self.on_remove,
            on_error: self.on_error,
            on_draft_change: self.on_draft_change,
        };

        let mut popup_overlay_spec: Option<PopupOverlaySpec> = None;
        let popup_ctrl = if let Some(suggestions_model) = self.suggestions {
            let anchor = AnchorHandle::new();
            let group_sem = SemanticHandle::new();
            let listbox_sem = SemanticHandle::new();
            let open_sig = cx.signal(false);
            let active_value = cx.signal(None::<SharedString>);
            let scroll = ListScrollHandle::new();
            let gen_counter = Rc::new(Cell::new(0u64));
            let last_key = Rc::new(RefCell::new((String::new(), 0usize, 0usize, false)));

            let source = suggestions_model.source.clone();
            let hide_selected = suggestions_model.hide_selected;
            let suggestions_sig = cx
                .derived(move |r| {
                    let all = source.read_rc(r)?;
                    let options = r.read(options_sig)?;
                    let entries = r.read(entries_sig)?;
                    let items: Rc<[TagSuggestion]> = if hide_selected && !options.allow_duplicates {
                        let mut filtered = Vec::with_capacity(all.len());
                        for s in all.iter() {
                            let label = r.read_prop(&s.label)?;
                            let already_selected = entries.iter().any(|e| {
                                if options.case_sensitive {
                                    e.text == s.value || e.text == label
                                } else {
                                    e.text.eq_ignore_ascii_case(&s.value)
                                        || e.text.eq_ignore_ascii_case(&label)
                                }
                            });
                            if !already_selected {
                                filtered.push(s.clone());
                            }
                        }
                        Rc::from(filtered)
                    } else {
                        all
                    };
                    let generation = gen_counter.get().wrapping_add(1);
                    gen_counter.set(generation);
                    Ok(VersionedSuggestions { generation, items })
                })
                .expect("tags_input eligible suggestions");

            let filtering = suggestions_model.filtering;
            let loading_prop = suggestions_model.loading.clone();
            let filtered_sig = cx
                .derived(move |r| {
                    let snap = r.read(suggestions_sig)?;
                    let query = r.read(draft_sig)?.text();
                    let loading = r.read_prop(&loading_prop)?;
                    let mut resolved = Vec::with_capacity(snap.items.len());
                    for opt in snap.items.iter() {
                        let label = r.read_prop(&opt.label)?;
                        let description = match &opt.description {
                            Some(desc) => Some(r.read_prop(desc)?),
                            None => None,
                        };
                        resolved.push((label, description));
                    }
                    Ok(filter_and_group(
                        snap.items
                            .iter()
                            .zip(&resolved)
                            .map(|(opt, (label, description))| PickerCandidate {
                                label: label.as_ref(),
                                description: description.as_deref(),
                                keywords: opt.keywords.as_ref(),
                                group: opt.group.as_ref(),
                                disabled: opt.disabled,
                            }),
                        query,
                        filtering,
                        loading,
                    ))
                })
                .expect("tags_input filtered suggestions");

            let list_gen = Rc::new(Cell::new(1u64));
            let row_keys = cx
                .derived({
                    let list_gen = Rc::clone(&list_gen);
                    let last_key = Rc::clone(&last_key);
                    move |r| {
                        let snap = r.read(suggestions_sig)?;
                        let filtered = r.read(filtered_sig)?;
                        let query = r.read(draft_sig)?.text().to_owned();
                        let cur_key = (
                            query,
                            filtered.rows.len(),
                            snap.items.len(),
                            snap.generation != 0,
                        );
                        let mut prev = last_key.borrow_mut();
                        if *prev != cur_key {
                            list_gen.set(list_gen.get().wrapping_add(1));
                            *prev = cur_key;
                        }
                        let generation = list_gen.get();
                        Ok(filtered
                            .rows
                            .iter()
                            .map(|row| match row {
                                PickerRow::Group(name) => PickerRowKey::Group {
                                    generation,
                                    name: name.clone(),
                                },
                                PickerRow::Item(index) => PickerRowKey::Item {
                                    generation,
                                    index: *index,
                                },
                            })
                            .collect::<Vec<_>>())
                    }
                })
                .expect("tags_input popup row keys");

            let has_rows = cx
                .derived(move |r| Ok(!r.read(row_keys)?.is_empty()))
                .expect("tags_input has_rows");
            let active_idx = cx
                .derived(move |r| {
                    let Some(ref target) = *r.read(active_value)? else {
                        return Ok(None);
                    };
                    let snap = r.read(suggestions_sig)?;
                    let filtered = r.read(filtered_sig)?;
                    Ok(filtered
                        .enabled
                        .iter()
                        .find(|&&(idx, _)| {
                            snap.items
                                .get(idx)
                                .is_some_and(|item| &item.value == target)
                        })
                        .map(|&(idx, _)| idx))
                })
                .expect("tags_input active_idx");
            let max_popup_height = suggestions_model.max_popup_height;
            let list_height = cx
                .derived(move |r| {
                    let snap = r.read(suggestions_sig)?;
                    let filtered = r.read(filtered_sig)?;
                    let tv = &r.read(visual)?.style;
                    let row_h = tv.option_min_height.get().max(0.0);
                    let group_h = tv.group_min_height.get().max(0.0);
                    let total: f32 = filtered
                        .rows
                        .iter()
                        .map(|row| match row {
                            PickerRow::Group(_) => group_h,
                            PickerRow::Item(idx) => {
                                if snap
                                    .items
                                    .get(*idx)
                                    .is_some_and(|item| item.description.is_some())
                                {
                                    row_h + DESCRIPTION_EXTRA_HEIGHT_PX
                                } else {
                                    row_h
                                }
                            }
                        })
                        .sum();
                    let max_list_h =
                        (max_popup_height.get() - POPUP_VERTICAL_PADDING_PX).max(row_h);
                    Ok(Length::from(px(total.clamp(1.0, max_list_h))))
                })
                .expect("tags_input popup list height");

            let ctrl = PopupController {
                open_sig,
                active_value,
                scroll,
                suggestions_sig,
                filtered_sig,
                allow_custom: suggestions_model.allow_custom,
                loading: suggestions_model.loading.clone(),
            };
            popup_overlay_spec = Some(PopupOverlaySpec {
                model: suggestions_model,
                popup: ctrl.clone(),
                has_rows,
                active_idx,
                row_keys,
                list_height,
                anchor,
                group_sem,
                listbox_sem,
            });
            Some(ctrl)
        } else {
            None
        };

        let key_cfg = KeyHandlerConfig {
            state: state.clone(),
            disabled_prop: disabled_prop.clone(),
            read_only_prop: read_only_prop.clone(),
            max_draft_length: self.max_draft_length,
            callbacks: callbacks.clone(),
            popup: popup_ctrl.clone(),
        };

        let remove_icon_source = resolved_icons.resolve(BuiltinIcon::Clear);
        let clear_icon_source = remove_icon_source.clone();

        let prefix_el: Option<AnyElement> = self.prefix_icon.map(|source| {
            let fg = cx
                .derived(move |r| Ok(r.read(visual)?.style.clear_fg))
                .expect("tags_input prefix icon color");
            div()
                .flex_shrink(0.0)
                .flex()
                .items_center()
                .justify_center()
                .child(source.render(
                    &IconContext {
                        size: Property::from(Length::from(px(15.0))),
                        color: fg,
                    },
                    cx,
                ))
                .into_element()
        });

        let accessible_label = self.accessible_label;
        let placeholder = self.placeholder;

        let mut editable = div()
            .relative()
            .flex()
            .flex_row()
            .w_full()
            .h_full()
            .items_center()
            .overflow_hidden()
            .cursor(
                disabled_prop
                    .clone()
                    .map(|d| if d { Cursor::NotAllowed } else { Cursor::Text }),
            )
            .role(Role::TextInput)
            .label(accessible_label.clone())
            .read_only(read_only_prop.clone())
            .disabled(disabled_prop.clone())
            .tab_stop(disabled_prop.clone().map(|d| !d))
            .track_focus(focus_handle)
            .text_input_with_purpose(draft_sig, TextInputPurpose::Text)
            .text_input_ime(ime_enabled)
            .on_focus_visible(move |visible, cx| cx.set(focus_visible, visible))
            .on_blur(move |cx| cx.set(focus_visible, false))
            .on_pointer_down({
                let state = state.clone();
                let disabled_prop = disabled_prop.clone();
                let popup_ctrl = popup_ctrl.clone();
                let open_on_focus = popup_overlay_spec
                    .as_ref()
                    .is_some_and(|spec| spec.model.open_on_focus);
                move |_, cx| {
                    if !disabled_prop.read_in(cx)? {
                        state.select_id(cx, None)?;
                        if open_on_focus && let Some(popup) = &popup_ctrl {
                            popup.set_open(true, cx)?;
                        }
                    }
                    Ok(())
                }
            })
            .on_text_input_action(TextInputAction::Done, {
                let state = state.clone();
                let callbacks = callbacks.clone();
                let popup_ctrl = popup_ctrl.clone();
                let disabled_prop = disabled_prop.clone();
                let read_only_prop = read_only_prop.clone();
                move |cx| {
                    if !disabled_prop.read_in(cx)? && !read_only_prop.read_in(cx)? {
                        submit_draft_with_callbacks(cx, &state, &callbacks, popup_ctrl.as_ref())?;
                    }
                    Ok(())
                }
            })
            .on_key_down(move |event, cx| handle_key_down(event, cx, &key_cfg))
            .child(
                text(draft_sig)
                    .w_full()
                    .white_space(WhiteSpace::Pre)
                    .text_color(Property::from_signal(visual, |v| v.style.input_fg))
                    .text_size(Property::from_signal(visual, |v| {
                        AbsoluteLength::from(v.style.input_font_size)
                    }))
                    .font_weight(Property::from_signal(visual, |v| v.style.input_font_weight))
                    .selection_color(Property::from_signal(visual, |v| v.style.selection_bg))
                    .caret_color(Property::from_signal(visual, |v| v.style.caret_fg))
                    .caret_width(Property::from_signal(visual, |v| {
                        AbsoluteLength::from(v.style.caret_width)
                    })),
            )
            .child_when(show_placeholder, move || {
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
                            .text_color(Property::from_signal(visual, |v| v.style.placeholder_fg))
                            .text_size(Property::from_signal(visual, |v| {
                                AbsoluteLength::from(v.style.input_font_size)
                            }))
                            .font_weight(Property::from_signal(visual, |v| {
                                v.style.input_font_weight
                            })),
                    )
            });

        if self.auto_focus {
            editable = editable.auto_focus();
        }

        let editor_box = div()
            .flex()
            .flex_row()
            .items_center()
            .flex_1()
            .min_w(Property::from_signal(visual, |v| {
                Length::from(v.style.input_min_width)
            }))
            .max_w(percent(100.0))
            .h(Property::from_signal(visual, |v| {
                Length::from(v.style.chip_height)
            }))
            .child(editable);

        let wrap_area = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .flex_1()
            .min_w(px(0.0))
            .gap(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.style.gap)
            }))
            .keyed_children(entries_sig, {
                let resolver = Rc::clone(&resolver);
                let state = state.clone();
                let callbacks = callbacks.clone();
                let remove_icon_source = remove_icon_source.clone();
                let disabled_prop = disabled_prop.clone();
                move |entry: TagEntry| {
                    let resolver = Rc::clone(&resolver);
                    let state = state.clone();
                    let callbacks = callbacks.clone();
                    let remove_icon_source = remove_icon_source.clone();
                    let disabled_prop = disabled_prop.clone();
                    component(move |cx| {
                        let chip_hovered = cx.signal(false);
                        let remove_hovered = cx.signal(false);
                        let remove_pressed = cx.signal(false);
                        let is_selected = cx
                            .derived(move |r| Ok(*r.read(selected_id_sig)? == Some(entry.id)))
                            .expect("chip selected");
                        let chip_visual = cx
                            .derived({
                                let resolver = Rc::clone(&resolver);
                                move |r| {
                                    resolver.resolve_chip(
                                        r,
                                        disabled_sig,
                                        chip_hovered,
                                        is_selected,
                                        remove_hovered,
                                        remove_pressed,
                                    )
                                }
                            })
                            .expect("chip visual");

                        let remove_fg = cx
                            .derived(move |r| Ok(r.read(chip_visual)?.remove_fg))
                            .expect("chip remove fg");
                        let remove_icon_size = cx
                            .derived(move |r| {
                                let s = (r.read(chip_visual)?.remove_size.get() * 0.65).max(0.0);
                                Ok(Length::from(px(s)))
                            })
                            .expect("chip remove icon size");
                        let remove_glyph = remove_icon_source.render(
                            &IconContext {
                                size: Property::from_signal(remove_icon_size, |l| *l),
                                color: remove_fg,
                            },
                            cx,
                        );

                        let body_press = Pressable::new({
                            let state = state.clone();
                            move |cx| {
                                if *cx.read(disabled_sig)? {
                                    return Ok(());
                                }
                                state.select_id(cx, Some(entry.id))?;
                                cx.focus(focus_handle)?;
                                Ok(())
                            }
                        })
                        .activate_on_enter(false)
                        .activate_on_space(false);

                        let body = div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .min_w(px(0.0))
                            .flex_shrink(1.0)
                            .h_full()
                            .pl(Property::from_signal(chip_visual, |v| {
                                AbsoluteLength::from(v.padding_left)
                            }))
                            .cursor(disabled_prop.clone().map(|d| {
                                if d {
                                    Cursor::NotAllowed
                                } else {
                                    Cursor::Pointer
                                }
                            }))
                            .pressable(body_press)
                            .child(
                                text(entry.text.clone())
                                    .truncate()
                                    .text_color(Property::from_signal(chip_visual, |v| v.label_fg))
                                    .text_size(Property::from_signal(chip_visual, |v| {
                                        AbsoluteLength::from(v.label_size)
                                    }))
                                    .font_weight(Property::from_signal(chip_visual, |v| {
                                        v.label_weight
                                    })),
                            );

                        let can_remove_sig = cx
                            .derived(move |r| Ok(!*r.read(read_only_sig)?))
                            .expect("chip can remove");
                        let remove_press = Pressable::new({
                            let state = state.clone();
                            let callbacks = callbacks.clone();
                            move |cx| {
                                if *cx.read(disabled_sig)? || *cx.read(read_only_sig)? {
                                    return Ok(());
                                }
                                if let Some(removed) = state.remove_by_id(cx, entry.id)? {
                                    callbacks.emit_remove(&removed, cx)?;
                                    callbacks.emit_change(&state, cx)?;
                                }
                                cx.focus(focus_handle)?;
                                Ok(())
                            }
                        })
                        .activate_on_enter(false)
                        .activate_on_space(false)
                        .pressed_signal(remove_pressed);

                        let remove_btn = div()
                            .display(Property::from_signal(can_remove_sig, |&show| {
                                if show { Display::Flex } else { Display::None }
                            }))
                            .flex_shrink(0.0)
                            .items_center()
                            .justify_center()
                            .w(Property::from_signal(chip_visual, |v| {
                                Length::from(v.remove_size)
                            }))
                            .h(Property::from_signal(chip_visual, |v| {
                                Length::from(v.remove_size)
                            }))
                            .rounded(Property::from_signal(chip_visual, |v| {
                                AbsoluteLength::from(v.remove_radius)
                            }))
                            .bg(Property::from_signal(chip_visual, |v| {
                                Background::Fixed(v.remove_bg.clone())
                            }))
                            .cursor(disabled_prop.clone().map(|d| {
                                if d {
                                    Cursor::NotAllowed
                                } else {
                                    Cursor::Pointer
                                }
                            }))
                            .role(Role::Button)
                            .label(SharedString::from(format!("Remove {}", entry.text)))
                            .disabled(disabled_prop.clone())
                            .tab_stop(false)
                            .on_hover(move |entered, cx| cx.set(remove_hovered, entered))
                            .pressable(remove_press)
                            .child(remove_glyph);

                        div()
                            .max_w(percent(100.0))
                            .min_w(px(0.0))
                            .flex()
                            .flex_row()
                            .items_center()
                            .flex_shrink(0.0)
                            .h(Property::from_signal(chip_visual, |v| {
                                Length::from(v.height)
                            }))
                            .pr(Property::from_signal(chip_visual, |v| {
                                AbsoluteLength::from(v.padding_right)
                            }))
                            .gap(Property::from_signal(chip_visual, |v| {
                                AbsoluteLength::from(v.gap)
                            }))
                            .rounded(Property::from_signal(chip_visual, |v| {
                                AbsoluteLength::from(v.radius)
                            }))
                            .bg(Property::from_signal(chip_visual, |v| {
                                Background::Fixed(v.bg.clone())
                            }))
                            .border(Property::from_signal(chip_visual, |v| {
                                AbsoluteLength::from(v.border_width)
                            }))
                            .border_style(Property::from_signal(chip_visual, |v| {
                                if v.border_width.get() > 0.0 {
                                    v.border_style
                                } else {
                                    BorderStyle::None
                                }
                            }))
                            .border_color(Property::from_signal(chip_visual, |v| v.border_color))
                            .opacity(Property::from_signal(chip_visual, |v| v.opacity))
                            .role(Role::Group)
                            .label(entry.text.clone())
                            .selected(is_selected)
                            .on_hover(move |entered, cx| cx.set(chip_hovered, entered))
                            .child(body)
                            .child(remove_btn)
                    })
                }
            })
            .child(editor_box);

        let clear_btn_section = if self.clearable {
            let clear_fg = cx
                .derived(move |r| Ok(r.read(visual)?.style.clear_fg))
                .expect("tags_input clear fg");
            let clear_icon_size = cx
                .derived(move |r| {
                    let s = (r.read(visual)?.style.clear_size.get() * 0.65).max(0.0);
                    Ok(Length::from(px(s)))
                })
                .expect("tags_input clear icon size");
            let clear_glyph = clear_icon_source.render(
                &IconContext {
                    size: Property::from_signal(clear_icon_size, |l| *l),
                    color: clear_fg,
                },
                cx,
            );
            let clear_press = Pressable::new({
                let state = state.clone();
                let callbacks = callbacks.clone();
                let popup_ctrl = popup_ctrl.clone();
                move |cx| {
                    if *cx.read(disabled_sig)? || *cx.read(read_only_sig)? {
                        return Ok(());
                    }
                    let had_draft = !state.draft(cx)?.is_empty();
                    let had_tags = state.clear_tags(cx)?;
                    state.clear_draft(cx)?;
                    if had_draft {
                        callbacks.emit_draft_change("", cx)?;
                    }
                    if had_tags {
                        callbacks.emit_change(&state, cx)?;
                    }
                    if let Some(popup) = &popup_ctrl {
                        cx.set(popup.active_value, None)?;
                    }
                    cx.focus(focus_handle)?;
                    Ok(())
                }
            })
            .activate_on_enter(false)
            .activate_on_space(false)
            .pressed_signal(clear_pressed);

            Some(
                div()
                    .display(Property::from_signal(show_clear, |&show| {
                        if show { Display::Flex } else { Display::None }
                    }))
                    .flex_shrink(0.0)
                    .items_center()
                    .justify_center()
                    .w(Property::from_signal(visual, |v| {
                        Length::from(v.style.clear_size)
                    }))
                    .h(Property::from_signal(visual, |v| {
                        Length::from(v.style.clear_size)
                    }))
                    .rounded(Property::from_signal(visual, |v| {
                        AbsoluteLength::from(v.style.clear_radius)
                    }))
                    .bg(Property::from_signal(visual, |v| {
                        Background::Fixed(v.style.clear_bg.clone())
                    }))
                    .cursor(disabled_prop.clone().map(|d| {
                        if d {
                            Cursor::NotAllowed
                        } else {
                            Cursor::Pointer
                        }
                    }))
                    .role(Role::Button)
                    .label(SharedString::from_static("Clear tags"))
                    .disabled(disabled_prop.clone())
                    .tab_stop(false)
                    .on_hover(move |entered, cx| cx.set(clear_hovered, entered))
                    .pressable(clear_press)
                    .child(clear_glyph),
            )
        } else {
            None
        };

        let on_focus_cb = self.on_focus;
        let on_blur_cb = self.on_blur;
        let mut frame = div()
            .flex()
            .flex_row()
            .items_center()
            .when(!self.full_width, |d| d.flex_shrink(0.0))
            .bind_base_style(visual, true, |v, s| {
                let st = &v.style;
                s.w(st.width)
                    .min_w(st.min_width)
                    .min_h(st.min_height)
                    .pt(st.padding.top)
                    .pr(st.padding.right)
                    .pb(st.padding.bottom)
                    .pl(st.padding.left)
                    .gap(st.gap)
                    .rounded(st.radius)
                    .bg(Background::Fixed(st.bg.clone()))
                    .border(st.border_width)
                    .border_style(if st.border_width.get() > 0.0 {
                        st.border_style
                    } else {
                        BorderStyle::None
                    })
                    .border_color(st.border_color)
                    .opacity(st.opacity)
                    .outline_style(st.focus_ring.style)
                    .outline_width(st.focus_ring.width)
                    .outline_offset(st.focus_ring.offset)
                    .outline_color(st.focus_ring.color)
            })
            .transition(
                [
                    TransitionProperty::BackgroundColor,
                    TransitionProperty::BorderColor,
                    TransitionProperty::Opacity,
                    TransitionProperty::OutlineColor,
                ],
                timing,
            )
            .role(Role::Group)
            .label(accessible_label)
            .disabled(disabled_prop.clone())
            .key_context(key_context::TAGS_INPUT)
            .focusable()
            .tab_stop(false)
            .on_hover(move |entered, cx| cx.set(hovered, entered))
            .on_pointer_down({
                let state = state.clone();
                let disabled_prop = disabled_prop.clone();
                let popup_ctrl = popup_ctrl.clone();
                let open_on_focus = popup_overlay_spec
                    .as_ref()
                    .is_some_and(|spec| spec.model.open_on_focus);
                move |_, cx| {
                    if !disabled_prop.read_in(cx)? {
                        state.select_id(cx, None)?;
                        cx.focus(focus_handle)?;
                        if open_on_focus && let Some(popup) = &popup_ctrl {
                            popup.set_open(true, cx)?;
                        }
                    }
                    Ok(())
                }
            })
            .on_focus_within({
                let state = state.clone();
                let callbacks = callbacks.clone();
                let popup_ctrl = popup_ctrl.clone();
                let open_on_focus = popup_overlay_spec
                    .as_ref()
                    .is_some_and(|spec| spec.model.open_on_focus);
                let disabled_prop = disabled_prop.clone();
                let read_only_prop = read_only_prop.clone();
                move |within, cx| {
                    cx.set(focused, within)?;
                    let disabled = disabled_prop.read_in(cx)?;
                    let read_only = read_only_prop.read_in(cx)?;
                    if within {
                        if !disabled
                            && !read_only
                            && open_on_focus
                            && let Some(popup) = &popup_ctrl
                        {
                            popup.set_open(true, cx)?;
                        }
                        if let Some(cb) = &on_focus_cb {
                            cb(cx)?;
                        }
                    } else {
                        state.select_id(cx, None)?;
                        if let Some(popup) = &popup_ctrl {
                            popup.set_open(false, cx)?;
                        }
                        if !disabled && !read_only && state.options(cx)?.add_on_blur {
                            let preedit = cx.read(draft_sig)?.preedit().is_some();
                            let draft_non_empty = !cx.read(draft_sig)?.text().trim().is_empty();
                            if !preedit && draft_non_empty {
                                submit_draft_with_callbacks(
                                    cx,
                                    &state,
                                    &callbacks,
                                    popup_ctrl.as_ref(),
                                )?;
                            }
                        }
                        if let Some(cb) = &on_blur_cb {
                            cb(cx)?;
                        }
                    }
                    Ok(())
                }
            })
            .when_some(prefix_el, |d, el| d.child(el))
            .child(wrap_area)
            .when_some(clear_btn_section, |d, btn| d.child(btn));

        if let Some(PopupOverlaySpec {
            model: suggestions_model,
            popup,
            has_rows,
            active_idx,
            row_keys,
            list_height,
            anchor,
            group_sem,
            listbox_sem,
        }) = popup_overlay_spec
        {
            let popup_overlay =
                Overlay::new(Property::from_signal(popup.open_sig, |&open| open), {
                    let resolver = Rc::clone(&resolver);
                    let state = state.clone();
                    let callbacks = callbacks.clone();
                    let popup_ctrl = popup.clone();
                    let loading_prop = suggestions_model.loading;
                    let loading_label = suggestions_model.loading_label;
                    let empty_label = suggestions_model.empty_label;
                    let max_popup_height = suggestions_model.max_popup_height;
                    let overlay_placement = suggestions_model.placement;
                    move || {
                        let resolver = Rc::clone(&resolver);
                        let state = state.clone();
                        let callbacks = callbacks.clone();
                        let popup_ctrl = popup_ctrl.clone();
                        let loading_prop = loading_prop.clone();
                        let loading_label = loading_label.clone();
                        let empty_label = empty_label.clone();
                        component(move |cx| {
                            let tv = cx.read(visual).expect("tags_input visual").clone();
                            let entrance = EntranceMotion::new(
                                cx,
                                tv.animations_enabled,
                                resolver.transition_duration,
                            );
                            let list_view = variable_list(row_keys, px(DEFAULT_ROW_ESTIMATE_PX), {
                                let resolver = Rc::clone(&resolver);
                                let state = state.clone();
                                let callbacks = callbacks.clone();
                                let popup_ctrl = popup_ctrl.clone();
                                move |key| {
                                    let resolver = Rc::clone(&resolver);
                                    let state = state.clone();
                                    let callbacks = callbacks.clone();
                                    let popup_ctrl = popup_ctrl.clone();
                                    component(move |cx| match &key {
                                        PickerRowKey::Group { name, .. } => div()
                                            .w_full()
                                            .min_h(Property::from_signal(visual, |v| {
                                                Length::from(v.style.group_min_height)
                                            }))
                                            .pt(Property::from_signal(visual, |v| {
                                                AbsoluteLength::from(v.style.group_padding.top)
                                            }))
                                            .pb(Property::from_signal(visual, |v| {
                                                AbsoluteLength::from(v.style.group_padding.bottom)
                                            }))
                                            .pl(Property::from_signal(visual, |v| {
                                                AbsoluteLength::from(v.style.group_padding.left)
                                            }))
                                            .pr(Property::from_signal(visual, |v| {
                                                AbsoluteLength::from(v.style.group_padding.right)
                                            }))
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .role(Role::Heading)
                                            .label(name.clone())
                                            .child(
                                                text(name.clone())
                                                    .text_size(Property::from_signal(visual, |v| {
                                                        AbsoluteLength::from(
                                                            v.style.group_font_size,
                                                        )
                                                    }))
                                                    .font_weight(Property::from_signal(
                                                        visual,
                                                        |v| v.style.group_font_weight,
                                                    ))
                                                    .text_color(Property::from_signal(
                                                        visual,
                                                        |v| v.style.group_fg,
                                                    ))
                                                    .truncate(),
                                            ),
                                        PickerRowKey::Item { index, .. } => {
                                            let index = *index;
                                            let opt_opt = cx
                                                .read(popup_ctrl.suggestions_sig)
                                                .ok()
                                                .and_then(|snap| snap.items.get(index).cloned());
                                            let Some(opt) = opt_opt else {
                                                return div().h(px(1.0));
                                            };

                                            let opt_value = opt.value.clone();
                                            let opt_disabled = opt.disabled;
                                            let is_highlighted = cx
                                                .derived(move |r| {
                                                    Ok(*r.read(active_idx)? == Some(index))
                                                })
                                                .expect("suggestion highlighted");
                                            let opt_visual = cx
                                                .derived({
                                                    let resolver = Rc::clone(&resolver);
                                                    move |r| {
                                                        resolver.resolve_suggestion(
                                                            r,
                                                            opt_disabled,
                                                            is_highlighted,
                                                        )
                                                    }
                                                })
                                                .expect("suggestion option visual");
                                            let icon_fg = cx
                                                .derived(move |r| Ok(r.read(opt_visual)?.icon_fg))
                                                .expect("suggestion icon fg");

                                            let mut label_col = div()
                                                .flex_1()
                                                .min_w(px(0.0))
                                                .flex()
                                                .flex_col()
                                                .items_stretch()
                                                .gap(px(2.0))
                                                .child(
                                                    text(opt.label.clone())
                                                        .text_size(Property::from_signal(
                                                            opt_visual,
                                                            |v| AbsoluteLength::from(v.font_size),
                                                        ))
                                                        .font_weight(Property::from_signal(
                                                            opt_visual,
                                                            |v| v.font_weight,
                                                        ))
                                                        .text_color(Property::from_signal(
                                                            opt_visual,
                                                            |v| v.fg,
                                                        ))
                                                        .truncate(),
                                                );
                                            if let Some(desc) = &opt.description {
                                                label_col = label_col.child(
                                                    text(desc.clone())
                                                        .text_size(Property::from_signal(
                                                            opt_visual,
                                                            |v| {
                                                                AbsoluteLength::from(
                                                                    v.description_font_size,
                                                                )
                                                            },
                                                        ))
                                                        .text_color(Property::from_signal(
                                                            opt_visual,
                                                            |v| v.description_fg,
                                                        ))
                                                        .truncate(),
                                                );
                                            }

                                            let mut row = div()
                                                .w_full()
                                                .min_h(Property::from_signal(opt_visual, |v| {
                                                    Length::from(v.min_height)
                                                }))
                                                .px(Property::from_signal(opt_visual, |v| {
                                                    AbsoluteLength::from(v.padding_x)
                                                }))
                                                .py(Property::from_signal(opt_visual, |v| {
                                                    AbsoluteLength::from(v.padding_y)
                                                }))
                                                .gap(Property::from_signal(opt_visual, |v| {
                                                    AbsoluteLength::from(v.gap)
                                                }))
                                                .rounded(Property::from_signal(opt_visual, |v| {
                                                    AbsoluteLength::from(v.radius)
                                                }))
                                                .bg(Property::from_signal(opt_visual, |v| {
                                                    Background::Fixed(v.bg.clone())
                                                }))
                                                .opacity(Property::from_signal(opt_visual, |v| {
                                                    v.opacity
                                                }))
                                                .cursor(Property::from_signal(opt_visual, |v| {
                                                    v.cursor
                                                }))
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .role(Role::ListBoxOption)
                                                .label(opt.label.clone())
                                                .disabled(opt_disabled);

                                            if let Some(icon) = &opt.icon {
                                                row = row.child(icon.render(
                                                    &IconContext {
                                                        size: Property::from_signal(
                                                            opt_visual,
                                                            |v| Length::from(v.icon_size),
                                                        ),
                                                        color: icon_fg,
                                                    },
                                                    cx,
                                                ));
                                            }

                                            row = row.child(label_col);

                                            if !opt_disabled {
                                                let hover_val = opt_value.clone();
                                                let active_value = popup_ctrl.active_value;
                                                let commit_val = opt_value.clone();
                                                let sem_val = opt_value;
                                                row = row
                                                    .on_hover(move |entered, cx| {
                                                        if entered {
                                                            cx.set(
                                                                active_value,
                                                                Some(hover_val.clone()),
                                                            )?;
                                                        }
                                                        Ok(())
                                                    })
                                                    .on_click({
                                                        let state = state.clone();
                                                        let callbacks = callbacks.clone();
                                                        let popup_ctrl = popup_ctrl.clone();
                                                        move |cx| {
                                                            commit_suggestion_item(
                                                                cx,
                                                                &state,
                                                                &callbacks,
                                                                &popup_ctrl,
                                                                &commit_val,
                                                                Some(focus_handle),
                                                            )
                                                        }
                                                    })
                                                    .on_semantic_action({
                                                        let state = state.clone();
                                                        let callbacks = callbacks.clone();
                                                        let popup_ctrl = popup_ctrl.clone();
                                                        move |action, cx| {
                                                            if action.kind()
                                                                == SemanticActionKind::Click
                                                            {
                                                                commit_suggestion_item(
                                                                    cx,
                                                                    &state,
                                                                    &callbacks,
                                                                    &popup_ctrl,
                                                                    &sem_val,
                                                                    Some(focus_handle),
                                                                )?;
                                                                return Ok(true);
                                                            }
                                                            Ok(false)
                                                        }
                                                    });
                                            }

                                            row
                                        }
                                    })
                                }
                            })
                            .scroll_handle(&popup_ctrl.scroll)
                            .w_full()
                            .h(Property::from_signal(list_height, |&h| h))
                            .role(Role::ListBox)
                            .semantic_handle(listbox_sem)
                            .labelled_by(group_sem);

                            let status_text = {
                                let loading_prop = loading_prop.clone();
                                let loading_label = loading_label.clone();
                                let empty_label = empty_label.clone();
                                cx.derived(move |r| {
                                    Ok(if r.read_prop(&loading_prop)? {
                                        r.read_prop(&loading_label)?
                                    } else {
                                        r.read_prop(&empty_label)?
                                    })
                                })
                                .expect("tags_input popup status text")
                            };

                            let mut scrollbar = ThemedScrollbar::for_list(&popup_ctrl.scroll)
                                .variant("thin")
                                .overlay_vertical(px(2.0), px(2.0), px(2.0));
                            if let Some(rt) = resolver.explicit_theme {
                                scrollbar = scrollbar.theme(rt);
                            }

                            let list_section = div()
                                .relative()
                                .w_full()
                                .display(Property::from_signal(has_rows, |&show| {
                                    if show { Display::Flex } else { Display::None }
                                }))
                                .flex_col()
                                .items_stretch()
                                .child(list_view)
                                .child(scrollbar);

                            let empty_section = div()
                                .w_full()
                                .px(Property::from_signal(visual, |v| {
                                    AbsoluteLength::from(v.style.empty_padding_x)
                                }))
                                .py(Property::from_signal(visual, |v| {
                                    AbsoluteLength::from(v.style.empty_padding_y)
                                }))
                                .display(Property::from_signal(has_rows, |&show| {
                                    if show { Display::None } else { Display::Flex }
                                }))
                                .flex_row()
                                .items_center()
                                .justify_center()
                                .child(
                                    text(Property::from_signal(status_text, |s| s.clone()))
                                        .text_size(Property::from_signal(visual, |v| {
                                            AbsoluteLength::from(v.style.empty_font_size)
                                        }))
                                        .text_color(Property::from_signal(visual, |v| {
                                            v.style.empty_fg
                                        })),
                                );

                            div()
                                .w_full()
                                .min_w(px(140.0))
                                .max_h(max_popup_height)
                                .px(Property::from_signal(visual, |v| {
                                    AbsoluteLength::from(v.style.popup_padding_x)
                                }))
                                .py(Property::from_signal(visual, |v| {
                                    AbsoluteLength::from(v.style.popup_padding_y)
                                }))
                                .rounded(Property::from_signal(visual, |v| {
                                    AbsoluteLength::from(v.style.popup_radius)
                                }))
                                .bg(Property::from_signal(visual, |v| {
                                    Background::Fixed(v.style.popup_bg.clone())
                                }))
                                .border(Property::from_signal(visual, |v| {
                                    AbsoluteLength::from(v.style.popup_border_width)
                                }))
                                .border_style(Property::from_signal(visual, |v| {
                                    if v.style.popup_border_width.get() > 0.0 {
                                        v.style.popup_border_style
                                    } else {
                                        BorderStyle::None
                                    }
                                }))
                                .border_color(Property::from_signal(visual, |v| {
                                    v.style.popup_border_color
                                }))
                                .shadow(Property::from_signal(visual, |v| {
                                    v.style.popup_shadows.clone()
                                }))
                                .opacity(Property::from_signal(entrance.progress(), |&p| p))
                                .transform(Property::from_signal(entrance.progress(), move |&p| {
                                    placement_entrance_transform(overlay_placement, p, 6.0)
                                }))
                                .on_frame_when(entrance.active(), {
                                    let entrance = entrance.clone();
                                    move |now, cx| entrance.step(now, cx)
                                })
                                .overflow_hidden()
                                .flex()
                                .flex_col()
                                .items_stretch()
                                .child(list_section)
                                .child(empty_section)
                        })
                    }
                })
                .anchored(
                    anchor,
                    AnchorOptions::new()
                        .placement(suggestions_model.placement)
                        .gap(px(4.0))
                        .flip(true)
                        .clamp(true)
                        .match_anchor_width(suggestions_model.match_trigger_width),
                )
                .dismiss_on_escape(true)
                .dismiss_on_outside_pointer(true)
                .consume_outside_pointer(false)
                .ignore_declarer_on_outside_pointer(true)
                .on_dismiss({
                    let popup = popup.clone();
                    move |cx| popup.set_open(false, cx)
                });

            frame = frame
                .track_anchor(anchor)
                .track_semantics(group_sem)
                .expanded(Property::from_signal(popup.open_sig, |&open| open))
                .controls(listbox_sem)
                .overlay(popup_overlay);
        }

        frame.style().refine(&self.user_style);
        if let Some(decorator) = self.decorator {
            return decorator(frame, cx).unwrap_or_else(|_| div().into_element());
        }
        frame.into_element()
    }
}
