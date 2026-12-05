use anyhow::{Result, ensure};
use std::{
    num::NonZeroU64,
    ops::Range,
    sync::atomic::{AtomicU64, Ordering},
};
use unicode_segmentation::{GraphemeCursor, UnicodeSegmentation};

/// Destination for moving a logical insertion point in committed text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaretMove {
    /// One extended grapheme towards the beginning.
    Previous,
    /// One extended grapheme towards the end.
    Next,
    /// Start of the nearest Unicode word to the left of the caret.
    PreviousWord,
    /// End of the nearest Unicode word to the right of the caret.
    NextWord,
    /// Beginning of the buffer.
    Start,
    /// End of the buffer.
    End,
}

/// A directed selection in UTF-8 byte offsets. Equal endpoints form a caret.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TextSelection {
    /// The endpoint that stays in place when extending the selection.
    pub anchor: usize,
    /// The moving endpoint.
    pub head: usize,
}

impl TextSelection {
    /// Places both endpoints at the same byte offset.
    pub fn caret(offset: usize) -> Self {
        Self {
            anchor: offset,
            head: offset,
        }
    }

    /// Returns the selected byte range in document order.
    pub fn range(self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }

    pub(crate) fn validate(self, text: &str) -> Result<()> {
        ensure!(
            text.is_char_boundary(self.anchor) && text.is_char_boundary(self.head),
            "selection endpoints must be UTF-8 boundaries within the text"
        );
        Ok(())
    }
}

/// Provisional input displayed in place of the committed selection.
#[derive(Debug)]
pub struct Preedit {
    /// Text supplied by the input method.
    pub text: String,
    /// Byte offsets within the provisional text. `None` hides the preedit caret.
    pub selection: Option<TextSelection>,
}

/// Editable UTF-8 text with a directed selection and optional IME composition.
#[derive(Debug)]
pub struct TextInputState {
    text: String,
    text_revision: NonZeroU64,
    selection: TextSelection,
    preedit: Option<Preedit>,
    display_selection: Option<TextSelection>,
    reveal_anchor: bool,
}

impl Default for TextInputState {
    fn default() -> Self {
        Self::new(String::new())
    }
}

fn next_text_revision() -> NonZeroU64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NonZeroU64::new(NEXT.fetch_add(1, Ordering::Relaxed)).expect("text revisions start at one")
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct InputLabelPosition {
    pub(crate) start: usize,
    pub(crate) reveal: usize,
}

impl TextInputState {
    /// Finds the Unicode word segment next to a committed caret boundary.
    pub fn word_selection_at(&self, offset: usize) -> Option<TextSelection> {
        if self.preedit.is_some() || !self.text.is_char_boundary(offset) {
            return None;
        }
        let probe = offset.min(self.text.len().saturating_sub(1));
        let mut previous = None;
        for (anchor, word) in self.text.split_word_bound_indices() {
            let head = anchor + word.len();
            let whitespace = word.trim().is_empty();
            if probe < head {
                return if probe == anchor && whitespace && previous.is_some() {
                    previous
                } else {
                    Some(TextSelection { anchor, head })
                };
            }
            previous = (!whitespace).then_some(TextSelection { anchor, head });
        }
        Some(TextSelection::caret(offset))
    }

    /// Moves the caret. A directional move collapses an existing selection to that edge.
    pub fn move_caret(&mut self, movement: CaretMove) {
        if self.preedit.is_some() {
            return;
        }
        let range = self.selection.range();
        let offset = match movement {
            CaretMove::Previous | CaretMove::PreviousWord if !range.is_empty() => range.start,
            CaretMove::Next | CaretMove::NextWord if !range.is_empty() => range.end,
            _ => self.destination(movement),
        };
        self.selection = TextSelection::caret(offset);
        self.reveal_anchor = false;
    }

    /// Moves the head of the selection while keeping its anchor fixed.
    pub fn extend_selection(&mut self, movement: CaretMove) {
        if self.preedit.is_none() {
            self.selection.head = self.destination(movement);
            self.reveal_anchor = false;
        }
    }

    fn destination(&self, movement: CaretMove) -> usize {
        let head = self.selection.head;
        // Keep the whole word around the caret for Unicode boundary decisions.
        const SEPARATORS: [char; 4] = [' ', '\t', '\r', '\n'];
        match movement {
            CaretMove::Start => 0,
            CaretMove::End => self.text.len(),
            CaretMove::Previous => self.previous_boundary(head),
            CaretMove::Next => self.next_boundary(head),
            CaretMove::PreviousWord => {
                let end = self.text[head..]
                    .find(SEPARATORS)
                    .map_or(self.text.len(), |i| head + i);
                self.text[..end]
                    .unicode_word_indices()
                    .rfind(|(start, _)| *start < head)
                    .map_or(0, |(start, _)| start)
            }
            CaretMove::NextWord => {
                let start = self.text[..head].rfind(SEPARATORS).unwrap_or(0);
                self.text[start..]
                    .unicode_word_indices()
                    .map(|(i, word)| start + i + word.len())
                    .find(|end| *end > head)
                    .unwrap_or(self.text.len())
            }
        }
    }

    fn previous_boundary(&self, byte: usize) -> usize {
        GraphemeCursor::new(byte, self.text.len(), true)
            .prev_boundary(&self.text, 0)
            .expect("complete text")
            .unwrap_or(0)
    }

    fn next_boundary(&self, byte: usize) -> usize {
        GraphemeCursor::new(byte, self.text.len(), true)
            .next_boundary(&self.text, 0)
            .expect("complete text")
            .unwrap_or(self.text.len())
    }

    /// Deletes the selection or the grapheme immediately after the caret.
    pub fn delete_forward(&mut self) {
        if self.preedit.is_some() {
            return;
        }
        if self.selection.range().is_empty() {
            self.selection.head = self.next_boundary(self.selection.head);
        }
        self.commit("");
    }

    /// Deletes the selection or the grapheme immediately before the caret.
    /// While composing, the input method owns backspace.
    pub fn backspace(&mut self) {
        if self.preedit.is_some() {
            return;
        }
        if self.selection.anchor == self.selection.head {
            self.selection.anchor = self.previous_boundary(self.selection.head);
        }
        self.commit("");
    }

    fn label_window(&self, segments: [&str; 3]) -> (InputLabelPosition, usize) {
        let reveal = self
            .display_selection()
            .map_or(segments[0].len() + segments[1].len(), |s| {
                if self.reveal_anchor { s.anchor } else { s.head }
            });
        let total = segments.iter().map(|s| s.len()).sum::<usize>();
        let mut start = reveal
            .saturating_sub(super::MAX_TEXT_BYTES / 2)
            .min(total.saturating_sub(super::MAX_TEXT_BYTES));
        let end = start.saturating_add(super::MAX_TEXT_BYTES);
        let mut skipped = 0;
        for segment in segments {
            skipped += segment.ceil_char_boundary(start.min(segment.len()));
            start = start.saturating_sub(segment.len());
        }
        (
            InputLabelPosition {
                start: skipped,
                reveal,
            },
            end,
        )
    }

    pub(crate) fn label_position(&self) -> InputLabelPosition {
        self.label_window(self.display_segments()).0
    }

    pub(crate) fn label_content(&self) -> crate::SharedString {
        let segments = self.display_segments();
        let (position, end) = self.label_window(segments);
        let start = position.start;
        let mut pos = 0;
        let slices = segments.map(|s| {
            let from = s.ceil_char_boundary(start.saturating_sub(pos).min(s.len()));
            let to = s.floor_char_boundary(end.saturating_sub(pos).min(s.len()));
            pos += s.len();
            &s[from..to]
        });
        if slices[1].is_empty() && slices[2].is_empty() {
            slices[0].into()
        } else {
            slices.concat().into()
        }
    }
    /// Creates a buffer with the caret at the end of the initial text.
    pub fn new(text: impl Into<String>) -> Self {
        let text = text.into();
        Self {
            selection: TextSelection::caret(text.len()),
            text,
            text_revision: next_text_revision(),
            preedit: None,
            display_selection: None,
            reveal_anchor: false,
        }
    }

    /// Returns the committed value throughout composition.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Identifies the committed text for host input sessions. Selection and
    /// provisional edits keep the same revision until the committed text changes.
    pub fn text_revision(&self) -> NonZeroU64 {
        self.text_revision
    }

    /// Returns the selection in the committed value.
    pub fn selection(&self) -> TextSelection {
        self.selection
    }

    /// Borrows the selected committed text in document order.
    pub fn selected_text(&self) -> &str {
        &self.text[self.selection.range()]
    }

    /// Selects the entire buffer unless the input method is composing.
    pub fn select_all(&mut self) {
        if self.preedit.is_none() {
            self.selection = TextSelection {
                anchor: 0,
                head: self.text.len(),
            };
            self.reveal_anchor = false;
        }
    }

    /// Selects a range in the committed value and ends any active composition.
    pub fn select(&mut self, selection: TextSelection) -> Result<()> {
        selection.validate(&self.text)?;
        self.selection = selection;
        self.cancel_preedit();
        Ok(())
    }

    /// Selects a range and keeps its anchor in view when moving that endpoint.
    pub fn select_revealing_anchor(&mut self, selection: TextSelection) -> Result<()> {
        self.select(selection)?;
        self.reveal_anchor = true;
        Ok(())
    }

    /// Returns the current provisional text and its local selection.
    pub fn preedit(&self) -> Option<&Preedit> {
        self.preedit.as_ref()
    }

    /// Returns the visible selection, using byte offsets in the displayed text.
    pub fn display_selection(&self) -> Option<TextSelection> {
        match &self.preedit {
            Some(preedit) => self.display_selection.or_else(|| {
                let start = self.selection.range().start;
                preedit.selection.map(|selection| TextSelection {
                    anchor: start + selection.anchor,
                    head: start + selection.head,
                })
            }),
            None => Some(self.selection),
        }
    }

    /// Sets the visible selection without changing the replacement range of a composition.
    pub fn set_display_selection(&mut self, selection: TextSelection) -> Result<()> {
        if self.preedit.is_none() {
            return self.select(selection);
        }
        let segments = self.display_segments();
        let valid = |mut offset: usize| {
            for segment in segments {
                if offset <= segment.len() {
                    return segment.is_char_boundary(offset);
                }
                offset -= segment.len();
            }
            false
        };
        ensure!(
            valid(selection.anchor) && valid(selection.head),
            "invalid display selection"
        );
        self.display_selection = Some(selection);
        Ok(())
    }

    /// Replaces the provisional text over the current selection. Empty text clears it.
    pub fn set_preedit(
        &mut self,
        text: impl Into<String>,
        selection: Option<TextSelection>,
    ) -> Result<()> {
        let text = text.into();
        if let Some(selection) = selection {
            selection.validate(&text)?;
        }
        self.replace_preedit(Preedit { text, selection });
        Ok(())
    }

    pub(super) fn replace_preedit(&mut self, preedit: Preedit) {
        self.preedit = (!preedit.text.is_empty()).then_some(preedit);
        self.display_selection = None;
        self.reveal_anchor = false;
    }

    /// Discards provisional input and reveals the original text and selection.
    pub fn cancel_preedit(&mut self) {
        self.preedit = None;
        self.display_selection = None;
        self.reveal_anchor = false;
    }

    /// Commits the provisional text and preserves its visible selection.
    pub fn finish_preedit(&mut self) -> Result<()> {
        let selection = self.display_selection();
        if let Some(preedit) = self.preedit.take() {
            self.commit(&preedit.text);
            if let Some(selection) = selection {
                self.select(selection)?;
            }
        }
        Ok(())
    }

    /// Replaces the committed selection, ends composition and places the caret after the insertion.
    pub fn commit(&mut self, text: &str) {
        let range = self.selection.range();
        let start = range.start;
        if self.text[range.clone()] != *text {
            self.text.replace_range(range, text);
            self.text_revision = next_text_revision();
        }
        self.selection = TextSelection::caret(start + text.len());
        self.cancel_preedit();
    }

    /// Deletes UTF-8 bytes on either side of the committed selection, preserving
    /// its direction and ending composition. Invalid byte ranges leave it intact.
    pub fn delete_surrounding(&mut self, before: usize, after: usize) -> Result<()> {
        let selected = self.selection.range();
        let start = selected.start.checked_sub(before);
        let end = selected.end.checked_add(after);
        let (Some(start), Some(end)) = (start, end) else {
            anyhow::bail!("surrounding deletion outside the text");
        };
        ensure!(
            self.text.is_char_boundary(start) && self.text.is_char_boundary(end),
            "surrounding deletion must end at UTF-8 boundaries within the text"
        );
        if before != 0 || after != 0 {
            self.text.replace_range(selected.end..end, "");
            self.text.replace_range(start..selected.start, "");
            self.text_revision = next_text_revision();
        }
        self.selection.anchor -= before;
        self.selection.head -= before;
        self.cancel_preedit();
        Ok(())
    }

    /// Borrows the visible prefix, preedit and suffix. Outside composition the first
    /// slice contains the whole committed value.
    pub fn display_segments(&self) -> [&str; 3] {
        match &self.preedit {
            Some(preedit) => {
                let range = self.selection.range();
                [
                    &self.text[..range.start],
                    &preedit.text,
                    &self.text[range.end..],
                ]
            }
            None => [&self.text, "", ""],
        }
    }
}
