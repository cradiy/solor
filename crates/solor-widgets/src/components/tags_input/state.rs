//! Reactive tag collection, draft buffer, validation, and selection state for [`super::TagsInput`].
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use anyhow::Result;
use solor::{Context, SharedString, Signal, text::TextInputState};

type TagValidator = Rc<dyn Fn(&str) -> std::result::Result<(), SharedString>>;

/// Validation or constraint error produced when adding or replacing tags in [`TagsInputState`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TagsInputError {
    /// Draft or candidate tag trimmed to an empty string.
    Empty,
    /// Candidate tag already exists while duplicates are disallowed.
    Duplicate,
    /// Tag count has already reached [`TagsInputOptions::max_tags`].
    LimitReached,
    /// Candidate contained control characters or failed a custom validator.
    Invalid(SharedString),
}

impl std::fmt::Display for TagsInputError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Empty => f.write_str("Enter a tag"),
            Self::Duplicate => f.write_str("This tag already exists"),
            Self::LimitReached => f.write_str("The tag limit has been reached"),
            Self::Invalid(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for TagsInputError {}

/// Behavioral options controlling validation, delimiters, and blur submission on [`TagsInputState`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TagsInputOptions {
    /// Optional maximum number of accepted tags.
    pub max_tags: Option<usize>,
    /// Whether duplicate detection compares tag text case-sensitively (default `false`).
    pub case_sensitive: bool,
    /// Allows adding identical tag values multiple times when `true` (default `false`).
    pub allow_duplicates: bool,
    /// Automatically submits a non-empty draft when focus leaves the widget (default `false`).
    pub add_on_blur: bool,
    /// Extra delimiter characters (for example `','` or `';'`) that commit typed/pasted segments.
    pub delimiters: Vec<char>,
}

impl TagsInputOptions {
    /// Limits the maximum number of stored tags.
    pub fn max_tags(mut self, max: usize) -> Self {
        self.max_tags = Some(max);
        self
    }

    /// Sets whether duplicate comparison is case-sensitive.
    pub fn case_sensitive(mut self, case_sensitive: bool) -> Self {
        self.case_sensitive = case_sensitive;
        self
    }

    /// Allows or disallows duplicate tag labels.
    pub fn allow_duplicates(mut self, allow: bool) -> Self {
        self.allow_duplicates = allow;
        self
    }

    /// Commits a pending non-empty draft when focus leaves [`super::TagsInput`].
    pub fn add_on_blur(mut self, add: bool) -> Self {
        self.add_on_blur = add;
        self
    }

    /// Configures delimiter characters that split and commit tags on input or paste.
    pub fn delimiters(mut self, delimiters: impl IntoIterator<Item = char>) -> Self {
        self.delimiters = delimiters.into_iter().collect();
        self
    }
}

/// Stable internal entry key so `keyed_children` never sees duplicate keys even when duplicates are allowed.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct TagEntry {
    pub id: u64,
    pub text: SharedString,
}

/// Retained reactive state shared between an application and [`super::TagsInput`].
#[derive(Clone)]
pub struct TagsInputState {
    entries: Signal<Vec<TagEntry>>,
    tags: Signal<Vec<SharedString>>,
    draft: Signal<TextInputState>,
    selected_id: Signal<Option<u64>>,
    error: Signal<Option<TagsInputError>>,
    options: Signal<TagsInputOptions>,
    validator: Rc<RefCell<Option<TagValidator>>>,
    next_id: Rc<Cell<u64>>,
}

impl TagsInputState {
    /// Creates an empty [`TagsInputState`] with default [`TagsInputOptions`].
    pub fn new(cx: &mut Context<'_>) -> Self {
        Self::with_options(cx, TagsInputOptions::default())
    }

    /// Creates a [`TagsInputState`] configured with `options`.
    pub fn with_options(cx: &mut Context<'_>, options: TagsInputOptions) -> Self {
        let entries = cx.signal(Vec::<TagEntry>::new());
        let tags = cx
            .derived(move |r| {
                Ok(r.read(entries)?
                    .iter()
                    .map(|entry| entry.text.clone())
                    .collect::<Vec<_>>())
            })
            .expect("tags derived signal");
        Self {
            entries,
            tags,
            draft: cx.signal(TextInputState::new("")),
            selected_id: cx.signal(None),
            error: cx.signal(None),
            options: cx.signal(options),
            validator: Rc::new(RefCell::new(None)),
            next_id: Rc::new(Cell::new(1)),
        }
    }

    /// Updates behavioral [`TagsInputOptions`]. Existing tags are preserved.
    pub fn set_options(&self, cx: &mut Context<'_>, options: TagsInputOptions) -> Result<()> {
        cx.set(self.options, options)
    }

    /// Installs a custom tag validator applied to future additions and [`Self::set_tags`].
    pub fn set_validator(
        &self,
        validate: impl Fn(&str) -> std::result::Result<(), SharedString> + 'static,
    ) {
        *self.validator.borrow_mut() = Some(Rc::new(validate));
    }

    /// Removes any previously installed custom validator.
    pub fn clear_validator(&self) {
        *self.validator.borrow_mut() = None;
    }

    /// Returns the reactive list of committed tag labels.
    pub fn tags_signal(&self) -> Signal<Vec<SharedString>> {
        self.tags
    }

    /// Returns the reactive [`TextInputState`] backing the inline draft buffer.
    pub fn draft_signal(&self) -> Signal<TextInputState> {
        self.draft
    }

    /// Returns the reactive validation error signal (`None` when valid).
    pub fn error_signal(&self) -> Signal<Option<TagsInputError>> {
        self.error
    }

    /// Returns the reactive [`TagsInputOptions`] signal.
    pub fn options_signal(&self) -> Signal<TagsInputOptions> {
        self.options
    }

    pub(crate) fn entries_signal(&self) -> Signal<Vec<TagEntry>> {
        self.entries
    }

    pub(crate) fn selected_id_signal(&self) -> Signal<Option<u64>> {
        self.selected_id
    }

    /// Reads the current committed tags.
    pub fn tags(&self, cx: &Context<'_>) -> Result<Vec<SharedString>> {
        Ok(cx
            .read(self.entries)?
            .iter()
            .map(|entry| entry.text.clone())
            .collect())
    }

    /// Reads the current uncommitted draft text.
    pub fn draft(&self, cx: &Context<'_>) -> Result<SharedString> {
        Ok(SharedString::from(cx.read(self.draft)?.text().to_owned()))
    }

    /// Reads the label of the currently keyboard/pointer-selected chip, if any.
    pub fn selected(&self, cx: &Context<'_>) -> Result<Option<SharedString>> {
        let Some(id) = *cx.read(self.selected_id)? else {
            return Ok(None);
        };
        Ok(cx
            .read(self.entries)?
            .iter()
            .find(|entry| entry.id == id)
            .map(|entry| entry.text.clone()))
    }

    /// Returns the index of the currently selected chip, if any.
    pub fn selected_index(&self, cx: &Context<'_>) -> Result<Option<usize>> {
        let Some(id) = *cx.read(self.selected_id)? else {
            return Ok(None);
        };
        Ok(cx
            .read(self.entries)?
            .iter()
            .position(|entry| entry.id == id))
    }

    /// Reads the current validation error, if any.
    pub fn error(&self, cx: &Context<'_>) -> Result<Option<TagsInputError>> {
        Ok(cx.read(self.error)?.clone())
    }

    /// Reads the active [`TagsInputOptions`].
    pub fn options(&self, cx: &Context<'_>) -> Result<TagsInputOptions> {
        Ok(cx.read(self.options)?.clone())
    }

    /// Returns `true` when [`TagsInputOptions::max_tags`] is set and the limit is reached.
    pub fn is_limit_reached(&self, cx: &Context<'_>) -> Result<bool> {
        let limit = cx.read(self.options)?.max_tags;
        let len = cx.read(self.entries)?.len();
        Ok(limit.is_some_and(|max| len >= max))
    }

    fn alloc_id(&self) -> u64 {
        let id = self.next_id.get();
        self.next_id.set(id.wrapping_add(1));
        id
    }

    fn validate_candidate(
        &self,
        raw: &str,
        existing: &[TagEntry],
        options: &TagsInputOptions,
    ) -> std::result::Result<SharedString, TagsInputError> {
        let value = raw.trim();
        if value.is_empty() {
            return Err(TagsInputError::Empty);
        }
        if value.chars().any(char::is_control) {
            return Err(TagsInputError::Invalid(SharedString::from_static(
                "Tags cannot contain control characters",
            )));
        }
        if !options.allow_duplicates
            && existing.iter().any(|entry| {
                if options.case_sensitive {
                    entry.text.as_ref() == value
                } else {
                    entry.text.to_lowercase() == value.to_lowercase()
                }
            })
        {
            return Err(TagsInputError::Duplicate);
        }
        if options
            .max_tags
            .is_some_and(|limit| existing.len() >= limit)
        {
            return Err(TagsInputError::LimitReached);
        }
        if let Some(validate) = self.validator.borrow().as_ref() {
            validate(value).map_err(TagsInputError::Invalid)?;
        }
        Ok(SharedString::from(value.to_owned()))
    }

    /// Atomically replaces all stored tags.
    ///
    /// If any item fails validation, existing tags, draft text, chip selection, and error
    /// state are left untouched and the failing [`TagsInputError`] is returned.
    pub fn set_tags(
        &self,
        cx: &mut Context<'_>,
        tags: impl IntoIterator<Item = impl Into<SharedString>>,
    ) -> Result<std::result::Result<(), TagsInputError>> {
        let options = cx.read(self.options)?.clone();
        let raw_tags: Vec<SharedString> = tags.into_iter().map(Into::into).collect();
        let mut next = Vec::with_capacity(raw_tags.len());
        for raw in raw_tags {
            let validated = match self.validate_candidate(&raw, &next, &options) {
                Ok(tag) => tag,
                Err(err) => return Ok(Err(err)),
            };
            next.push(TagEntry {
                id: self.alloc_id(),
                text: validated,
            });
        }
        cx.set(self.entries, next)?;
        cx.set(self.selected_id, None)?;
        cx.set(self.error, None)?;
        self.clear_draft(cx)?;
        Ok(Ok(()))
    }

    /// Validates and appends a single trimmed tag without modifying the draft buffer.
    pub fn add(
        &self,
        cx: &mut Context<'_>,
        raw: &str,
    ) -> Result<std::result::Result<SharedString, TagsInputError>> {
        let options = cx.read(self.options)?.clone();
        let existing = cx.read(self.entries)?.clone();
        let validated = match self.validate_candidate(raw, &existing, &options) {
            Ok(tag) => tag,
            Err(err) => return Ok(Err(err)),
        };
        let entry = TagEntry {
            id: self.alloc_id(),
            text: validated.clone(),
        };
        cx.update_in_place(self.entries, |entries| entries.push(entry))?;
        cx.set(self.selected_id, None)?;
        cx.set(self.error, None)?;
        Ok(Ok(validated))
    }

    /// Attempts to commit the current draft text as a new tag.
    ///
    /// On success the draft buffer is cleared; on failure the draft text is preserved
    /// and [`Self::error`] is updated to the validation error.
    pub fn submit_draft(
        &self,
        cx: &mut Context<'_>,
    ) -> Result<std::result::Result<SharedString, TagsInputError>> {
        let draft = {
            let state = cx.read(self.draft)?;
            if state.preedit().is_some() {
                return Ok(Err(TagsInputError::Empty));
            }
            state.text().to_owned()
        };
        match self.add(cx, &draft)? {
            Ok(tag) => {
                self.clear_draft(cx)?;
                Ok(Ok(tag))
            }
            Err(err) => {
                cx.set(self.error, Some(err.clone()))?;
                Ok(Err(err))
            }
        }
    }

    /// Splits `raw` on line breaks and [`TagsInputOptions::delimiters`], commits each non-empty
    /// segment in order, and returns the added tags plus the first validation error (if any).
    pub fn commit_segments(
        &self,
        cx: &mut Context<'_>,
        raw: &str,
    ) -> Result<(Vec<SharedString>, Option<TagsInputError>)> {
        let (added, err, _) = self.commit_segments_collecting_failed(cx, raw)?;
        Ok((added, err))
    }

    pub(crate) fn commit_segments_collecting_failed(
        &self,
        cx: &mut Context<'_>,
        raw: &str,
    ) -> Result<(Vec<SharedString>, Option<TagsInputError>, Vec<String>)> {
        let delimiters = cx.read(self.options)?.delimiters.clone();
        let mut added = Vec::new();
        let mut first_err = None;
        let mut failed_segments = Vec::new();

        for part in raw.split(|c: char| c == '\n' || c == '\r' || delimiters.contains(&c)) {
            let trimmed = part.trim();
            if trimmed.is_empty() {
                continue;
            }
            match self.add(cx, trimmed)? {
                Ok(tag) => added.push(tag),
                Err(err) => {
                    if first_err.is_none() {
                        first_err = Some(err);
                    }
                    failed_segments.push(part.trim().to_owned());
                }
            }
        }

        if let Some(err) = &first_err {
            cx.set(self.error, Some(err.clone()))?;
        } else if !added.is_empty() {
            cx.set(self.error, None)?;
        }

        Ok((added, first_err, failed_segments))
    }

    /// Removes the first tag whose text matches `tag`.
    pub fn remove(&self, cx: &mut Context<'_>, tag: &str) -> Result<bool> {
        let id = cx
            .read(self.entries)?
            .iter()
            .find(|entry| entry.text.as_ref() == tag)
            .map(|entry| entry.id);
        let Some(id) = id else {
            return Ok(false);
        };
        Ok(self.remove_by_id(cx, id)?.is_some())
    }

    /// Removes the tag at `index`, returning its label if `index` was in bounds.
    pub fn remove_at(&self, cx: &mut Context<'_>, index: usize) -> Result<Option<SharedString>> {
        let id = cx.read(self.entries)?.get(index).map(|entry| entry.id);
        let Some(id) = id else {
            return Ok(None);
        };
        self.remove_by_id(cx, id)
    }

    pub(crate) fn remove_by_id(
        &self,
        cx: &mut Context<'_>,
        id: u64,
    ) -> Result<Option<SharedString>> {
        let selected_before = *cx.read(self.selected_id)?;
        let mut removed_label = None;
        let mut removed_index = None;
        cx.update_in_place(self.entries, |entries| {
            if let Some(pos) = entries.iter().position(|entry| entry.id == id) {
                removed_label = Some(entries.remove(pos).text);
                removed_index = Some(pos);
            }
        })?;

        let Some(label) = removed_label else {
            return Ok(None);
        };

        if selected_before == Some(id) {
            let next_selected = removed_index.and_then(|pos| {
                cx.read(self.entries).ok().and_then(|entries| {
                    entries
                        .get(pos.min(entries.len().saturating_sub(1)))
                        .map(|e| e.id)
                })
            });
            cx.set(self.selected_id, next_selected)?;
        }
        cx.set(self.error, None)?;
        Ok(Some(label))
    }

    /// Clears all stored tags, selection, and error state without modifying the draft buffer.
    pub fn clear_tags(&self, cx: &mut Context<'_>) -> Result<bool> {
        let had_tags = !cx.read(self.entries)?.is_empty();
        if had_tags {
            cx.set(self.entries, Vec::new())?;
        }
        cx.set(self.selected_id, None)?;
        cx.set(self.error, None)?;
        Ok(had_tags)
    }

    /// Clears the uncommitted draft buffer.
    pub fn clear_draft(&self, cx: &mut Context<'_>) -> Result<()> {
        cx.update_in_place(self.draft, |s| {
            s.cancel_preedit();
            if !s.text().is_empty() {
                s.select_all();
                s.commit("");
            }
        })?;
        Ok(())
    }

    /// Clears any active validation error.
    pub fn clear_error(&self, cx: &mut Context<'_>) -> Result<()> {
        cx.set(self.error, None)
    }

    /// Sets or clears the validation error explicitly.
    pub fn set_error(&self, cx: &mut Context<'_>, err: Option<TagsInputError>) -> Result<()> {
        cx.set(self.error, err)
    }

    /// Selects the first tag matching `tag`, or clears chip selection when `None`.
    pub fn select_tag(&self, cx: &mut Context<'_>, tag: Option<&str>) -> Result<()> {
        let id = match tag {
            Some(target) => cx
                .read(self.entries)?
                .iter()
                .find(|entry| entry.text.as_ref() == target)
                .map(|entry| entry.id),
            None => None,
        };
        self.select_id(cx, id)
    }

    pub(crate) fn select_id(&self, cx: &mut Context<'_>, id: Option<u64>) -> Result<()> {
        cx.set(self.selected_id, id)
    }

    /// Clears any chip selection and validation error.
    pub fn cancel_selection(&self, cx: &mut Context<'_>) -> Result<()> {
        cx.set(self.selected_id, None)?;
        cx.set(self.error, None)?;
        Ok(())
    }

    /// Moves chip selection backward (`forward == false`) or forward (`forward == true`).
    pub fn navigate_selection(&self, cx: &mut Context<'_>, forward: bool) -> Result<()> {
        let entries = cx.read(self.entries)?;
        let current = *cx.read(self.selected_id)?;
        let index = current.and_then(|id| entries.iter().position(|entry| entry.id == id));
        let next = match (index, forward) {
            (Some(idx), true) => entries.get(idx + 1).map(|entry| entry.id),
            (Some(idx), false) => entries.get(idx.saturating_sub(1)).map(|entry| entry.id),
            (None, false) => entries.last().map(|entry| entry.id),
            (None, true) => None,
        };
        cx.set(self.selected_id, next)
    }

    /// Two-step backspace on an empty draft: selects the last tag first, then removes it.
    pub fn backspace_empty(&self, cx: &mut Context<'_>) -> Result<Option<SharedString>> {
        if let Some(id) = *cx.read(self.selected_id)? {
            return self.remove_by_id(cx, id);
        }
        self.navigate_selection(cx, false)?;
        Ok(None)
    }

    /// Removes the currently selected tag chip, if any.
    pub fn delete_selected(&self, cx: &mut Context<'_>) -> Result<Option<SharedString>> {
        if let Some(id) = *cx.read(self.selected_id)? {
            return self.remove_by_id(cx, id);
        }
        Ok(None)
    }
}
