use super::{FontRun, InkRun};
use anyhow::{Result, ensure};
use std::{
    borrow::Cow,
    num::NonZeroU64,
    ops::Range,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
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
    /// Start of the current line (after the preceding line feed, or start of buffer).
    LineStart,
    /// End of the current line (before the next line feed, or end of buffer).
    LineEnd,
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

/// Independent style ranges in committed UTF-8 text.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextRuns {
    /// Font overrides used when shaping the paragraph.
    pub fonts: Vec<FontRun>,
    /// Foregrounds used to paint the shaped glyphs.
    pub foregrounds: Vec<InkRun>,
    /// Backgrounds painted behind the text.
    pub backgrounds: Vec<InkRun>,
}

impl TextRuns {
    fn is_empty(&self) -> bool {
        self.fonts.is_empty() && self.foregrounds.is_empty() && self.backgrounds.is_empty()
    }

    fn replace(&mut self, removed: &Range<usize>, inserted: usize) {
        let update = |range: &mut Range<usize>| {
            // Typing continues the preceding style, except at the start of the document.
            // Replacing a selection inherits the style of its first byte.
            let inherits = if removed.is_empty() && removed.start > 0 {
                range.contains(&(removed.start - 1))
            } else {
                range.contains(&removed.start)
            };
            let after = removed.start + inserted;
            if range.end <= removed.start && !inherits {
                return true;
            }
            range.start = if inherits || range.start < removed.start {
                range.start.min(removed.start)
            } else {
                after + range.start.saturating_sub(removed.end)
            };
            range.end = after + range.end.saturating_sub(removed.end);
            range.start < range.end
        };
        self.fonts.retain_mut(|run| update(&mut run.range));
        self.foregrounds.retain_mut(|run| update(&mut run.range));
        self.backgrounds.retain_mut(|run| update(&mut run.range));
    }
}

/// Editable UTF-8 text with a directed selection and optional IME composition.
#[derive(Debug)]
pub struct TextInputState {
    text: String,
    runs: Option<Arc<TextRuns>>,
    text_revision: NonZeroU64,
    selection: TextSelection,
    preedit: Option<Preedit>,
    // Byte offsets in the unmasked text with the provisional replacement applied.
    preview_selection: Option<TextSelection>,
    reveal_anchor: bool,
    masked: bool,
    mask_char: char,
    masked_text: String,
}

const DEFAULT_MASK_CHAR: char = '•';

impl Default for TextInputState {
    fn default() -> Self {
        Self::new(String::new())
    }
}

fn next_text_revision() -> NonZeroU64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NonZeroU64::new(NEXT.fetch_add(1, Ordering::Relaxed)).expect("text revisions start at one")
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

    /// Finds the logical line segment containing a committed caret boundary, excluding `\r`/`\n`.
    pub fn line_selection_at(&self, offset: usize) -> Option<TextSelection> {
        if self.preedit.is_some() || !self.text.is_char_boundary(offset) {
            return None;
        }
        let start = self.text[..offset].rfind('\n').map_or(0, |i| i + 1);
        let raw_end = self.text[offset..]
            .find('\n')
            .map_or(self.text.len(), |i| offset + i);
        let end = self.text[start..raw_end]
            .strip_suffix('\r')
            .map_or(raw_end, |s| start + s.len());
        Some(TextSelection {
            anchor: start,
            head: end,
        })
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
            CaretMove::LineStart => self.text[..head].rfind('\n').map_or(0, |i| i + 1),
            CaretMove::LineEnd => {
                let end = self.text[head..]
                    .find('\n')
                    .map_or(self.text.len(), |i| head + i);
                self.text[..end].strip_suffix('\r').map_or(end, |s| s.len())
            }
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

    pub(crate) fn reveal_offset(&self) -> usize {
        self.display_selection().map_or_else(
            || {
                let [prefix, preedit, _] = self.display_segments();
                prefix.len() + preedit.len()
            },
            |s| if self.reveal_anchor { s.anchor } else { s.head },
        )
    }

    pub(crate) fn display_runs(&self) -> Option<Arc<TextRuns>> {
        if self.masked {
            return None;
        }
        let runs = self.runs.as_ref()?;
        if let Some(preedit) = &self.preedit {
            let mut preview = (**runs).clone();
            preview.replace(&self.selection.range(), preedit.text.len());
            return (!preview.is_empty()).then(|| Arc::new(preview));
        }
        Some(runs.clone())
    }

    pub(crate) fn label_content(&self) -> Cow<'_, str> {
        let segments = self.display_segments();
        if segments[1].is_empty() && segments[2].is_empty() {
            Cow::Borrowed(segments[0])
        } else {
            Cow::Owned(segments.concat())
        }
    }

    /// Creates a buffer with the caret at the end of the initial text.
    pub fn new(text: impl Into<String>) -> Self {
        let text = text.into();
        Self {
            selection: TextSelection::caret(text.len()),
            text,
            runs: None,
            text_revision: next_text_revision(),
            preedit: None,
            preview_selection: None,
            reveal_anchor: false,
            masked: false,
            mask_char: DEFAULT_MASK_CHAR,
            masked_text: String::new(),
        }
    }

    /// Enables or disables display-layer masking (e.g., for password fields).
    /// Underlying committed text and selection offsets remain intact.
    /// Returns `true` if the masking state changed.
    pub fn set_masked(&mut self, masked: bool) -> bool {
        if self.masked == masked {
            return false;
        }
        self.masked = masked;
        self.rebuild_masked_text();
        true
    }

    /// Reports whether display-layer password masking is enabled.
    pub fn is_masked(&self) -> bool {
        self.masked
    }

    /// Sets the replacement character shown per grapheme cluster when masked.
    /// Passing `None` restores the default bullet `'•'`. Returns `true` if changed.
    pub fn set_mask_char(&mut self, ch: Option<char>) -> bool {
        let next = ch.unwrap_or(DEFAULT_MASK_CHAR);
        if self.mask_char == next {
            return false;
        }
        self.mask_char = next;
        self.rebuild_masked_text();
        true
    }

    /// Returns the character used to mask graphemes when `is_masked()` is `true`.
    pub fn mask_char(&self) -> char {
        self.mask_char
    }

    fn rebuild_masked_text(&mut self) {
        self.masked_text.clear();
        if !self.masked || self.text.is_empty() {
            return;
        }
        self.masked_text.reserve(self.text.len());
        for grapheme in self.text.graphemes(true) {
            if grapheme == "\n" || grapheme == "\r\n" {
                self.masked_text.push_str(grapheme);
            } else {
                self.masked_text.push(self.mask_char);
            }
        }
    }

    pub(crate) fn text_offset_to_display_offset(&self, offset: usize) -> usize {
        if !self.masked {
            return offset;
        }
        let mask_len = self.mask_char.len_utf8();
        let mut text_pos = 0;
        let mut display_pos = 0;
        for grapheme in self.text.graphemes(true) {
            if text_pos >= offset {
                break;
            }
            text_pos += grapheme.len();
            if grapheme == "\n" || grapheme == "\r\n" {
                display_pos += grapheme.len();
            } else {
                display_pos += mask_len;
            }
        }
        display_pos
    }

    pub(crate) fn display_offset_to_text_offset(&self, display_offset: usize) -> Option<usize> {
        if self.preedit.is_some() {
            return None;
        }
        self.committed_offset(display_offset)
    }

    fn committed_offset(&self, display_offset: usize) -> Option<usize> {
        if !self.masked {
            return self
                .text
                .is_char_boundary(display_offset)
                .then_some(display_offset);
        }
        if !self.masked_text.is_char_boundary(display_offset) {
            return None;
        }
        let mask_len = self.mask_char.len_utf8();
        let mut text_pos = 0;
        let mut display_pos = 0;
        for grapheme in self.text.graphemes(true) {
            if display_pos == display_offset {
                return Some(text_pos);
            }
            let step = if grapheme == "\n" || grapheme == "\r\n" {
                grapheme.len()
            } else {
                mask_len
            };
            if display_offset < display_pos + step {
                return Some(if display_offset - display_pos <= step / 2 {
                    text_pos
                } else {
                    text_pos + grapheme.len()
                });
            }
            text_pos += grapheme.len();
            display_pos += step;
        }
        (display_pos == display_offset).then_some(text_pos)
    }

    /// Returns the committed value throughout composition.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Borrows style ranges in the committed value, including during composition.
    pub fn runs(&self) -> Option<&TextRuns> {
        self.runs.as_deref()
    }

    /// Sets the committed text's style ranges. Each layer must be sorted and disjoint.
    /// Typing inherits the preceding byte's style (the following byte at offset zero).
    /// Replacement text inherits the first selected byte's style.
    pub fn set_runs(&mut self, runs: TextRuns) -> Result<()> {
        FontRun::validate(&runs.fonts, &self.text)?;
        InkRun::validate(&runs.foregrounds, &self.text)?;
        InkRun::validate(&runs.backgrounds, &self.text)?;
        self.runs = (!runs.is_empty()).then(|| Arc::new(runs));
        Ok(())
    }

    fn replace_range(&mut self, range: Range<usize>, text: &str) -> bool {
        if range.is_empty() && text.is_empty() {
            return false;
        }
        if let Some(runs) = &mut self.runs {
            Arc::make_mut(runs).replace(&range, text.len());
            if runs.is_empty() {
                self.runs = None;
            }
        }
        if self.text[range.clone()] != *text {
            self.text.replace_range(range, text);
            true
        } else {
            false
        }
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
            Some(preedit) => {
                let selection = self.preview_selection(preedit)?;
                if !self.masked {
                    return Some(selection);
                }
                let range = self.selection.range();
                let start = self.text_offset_to_display_offset(range.start);
                let end = range.start + preedit.text.len();
                let map = |offset: usize| {
                    if offset < range.start {
                        self.text_offset_to_display_offset(offset)
                    } else if offset <= end {
                        start + (offset - range.start)
                    } else {
                        let tail = self.text_offset_to_display_offset(range.end);
                        let pos = self.text_offset_to_display_offset(range.end + (offset - end));
                        start + preedit.text.len() + (pos - tail)
                    }
                };
                Some(TextSelection {
                    anchor: map(selection.anchor),
                    head: map(selection.head),
                })
            }
            None => Some(TextSelection {
                anchor: self.text_offset_to_display_offset(self.selection.anchor),
                head: self.text_offset_to_display_offset(self.selection.head),
            }),
        }
    }

    /// Sets the visible selection without changing the replacement range of a composition.
    pub fn set_display_selection(&mut self, selection: TextSelection) -> Result<()> {
        if self.preedit.is_none() {
            if !self.masked {
                return self.select(selection);
            }
            let anchor = self
                .display_offset_to_text_offset(selection.anchor)
                .ok_or_else(|| anyhow::anyhow!("invalid display selection"))?;
            let head = self
                .display_offset_to_text_offset(selection.head)
                .ok_or_else(|| anyhow::anyhow!("invalid display selection"))?;
            return self.select(TextSelection { anchor, head });
        }
        let [prefix, preview, suffix] = self.display_segments();
        let range = self.selection.range();
        let map = |offset: usize| -> Option<usize> {
            if offset < prefix.len() {
                return self.committed_offset(offset);
            }
            let local = offset - prefix.len();
            if local <= preview.len() {
                return preview
                    .is_char_boundary(local)
                    .then_some(range.start + local);
            }
            let local = local - preview.len();
            if !suffix.is_char_boundary(local) {
                return None;
            }
            let tail = self.text_offset_to_display_offset(range.end);
            let pos = self.committed_offset(tail + local)?;
            Some(range.start + preview.len() + (pos - range.end))
        };
        let invalid = || anyhow::anyhow!("invalid display selection");
        self.preview_selection = Some(TextSelection {
            anchor: map(selection.anchor).ok_or_else(invalid)?,
            head: map(selection.head).ok_or_else(invalid)?,
        });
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
        self.preview_selection = None;
        self.reveal_anchor = false;
    }

    /// Discards provisional input and reveals the original text and selection.
    pub fn cancel_preedit(&mut self) {
        self.preedit = None;
        self.preview_selection = None;
        self.reveal_anchor = false;
    }

    fn preview_selection(&self, preedit: &Preedit) -> Option<TextSelection> {
        self.preview_selection.or_else(|| {
            let start = self.selection.range().start;
            preedit.selection.map(|local| TextSelection {
                anchor: start + local.anchor,
                head: start + local.head,
            })
        })
    }

    /// Commits the provisional text and preserves its visible selection.
    pub fn finish_preedit(&mut self) -> Result<()> {
        if let Some(preedit) = self.preedit.take() {
            let selection = self.preview_selection(&preedit);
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
        if self.replace_range(range, text) {
            self.text_revision = next_text_revision();
            self.rebuild_masked_text();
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
            self.replace_range(selected.end..end, "");
            self.replace_range(start..selected.start, "");
            self.text_revision = next_text_revision();
            self.rebuild_masked_text();
        }
        self.selection.anchor -= before;
        self.selection.head -= before;
        self.cancel_preedit();
        Ok(())
    }

    /// Borrows the visible prefix, preedit and suffix. Outside composition the first
    /// slice contains the whole committed value.
    pub fn display_segments(&self) -> [&str; 3] {
        let visible = if self.masked {
            &self.masked_text
        } else {
            &self.text
        };
        match &self.preedit {
            Some(preedit) => {
                let range = self.selection.range();
                let start = self.text_offset_to_display_offset(range.start);
                let end = self.text_offset_to_display_offset(range.end);
                [&visible[..start], &preedit.text, &visible[end..]]
            }
            None => [visible, "", ""],
        }
    }
}
