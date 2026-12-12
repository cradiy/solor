mod format;
mod history;
pub use format::TextFormat;
use history::{History, Kind};

use super::{FontRun, InkRun};
use anyhow::{Result, ensure};
use std::{
    borrow::Cow,
    num::NonZeroU64,
    ops::{Range, RangeBounds},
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
#[cfg_attr(
    feature = "rich-clipboard",
    derive(serde::Serialize, serde::Deserialize)
)]
pub struct TextRuns {
    /// Font overrides used when shaping the paragraph.
    pub fonts: Vec<FontRun>,
    /// Foregrounds used to paint the shaped glyphs.
    pub foregrounds: Vec<InkRun>,
    /// Backgrounds painted behind the text.
    pub backgrounds: Vec<InkRun>,
    /// Straight underlines beneath the specified ranges.
    pub underlines: Vec<InkRun>,
    /// Strikethroughs across the specified ranges.
    pub strikethroughs: Vec<InkRun>,
}

/// Text with font and paint ranges in UTF-8 byte offsets.
#[derive(Clone, Debug, PartialEq)]
pub struct StyledText {
    pub(crate) text: crate::SharedString,
    pub(crate) runs: Option<Arc<TextRuns>>,
}

impl StyledText {
    /// Combines text with sorted, disjoint ranges within each style layer.
    pub fn new(text: impl Into<crate::SharedString>, runs: TextRuns) -> Result<Self> {
        let text = text.into();
        let runs = runs.into_shared(&text)?;
        Ok(Self { text, runs })
    }

    /// Updates the specified properties in a UTF-8 byte range of this text.
    pub fn format(
        &mut self,
        range: impl RangeBounds<usize>,
        style: impl FnOnce(TextFormat) -> TextFormat,
    ) -> Result<()> {
        format::apply(&self.text, &mut self.runs, range, style)
    }

    /// Borrows the UTF-8 text.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Borrows the style ranges when the text has overrides.
    pub fn runs(&self) -> Option<&TextRuns> {
        self.runs.as_deref()
    }
}

fn splice_layer<T: Clone>(
    layer: &mut Vec<T>,
    inserted: &[T],
    removed: &Range<usize>,
    inserted_len: usize,
    range: impl Fn(&T) -> &Range<usize>,
    range_mut: impl Fn(&mut T) -> &mut Range<usize>,
) {
    let first = layer.partition_point(|r| range(r).end <= removed.start);
    let last = first + layer[first..].partition_point(|r| range(r).start < removed.end);
    let overlap = &layer[first..last];
    let left = overlap
        .first()
        .filter(|r| range(r).start < removed.start)
        .cloned()
        .map(|mut run| {
            range_mut(&mut run).end = removed.start;
            run
        });
    let end = removed.start + inserted_len;
    let shift = |offset: usize| end + (offset - removed.end);
    let right = overlap
        .last()
        .filter(|r| range(r).end > removed.end)
        .cloned()
        .map(|mut run| {
            let bytes = range_mut(&mut run);
            *bytes = end..shift(bytes.end);
            run
        });
    if inserted_len != removed.len() {
        for run in &mut layer[last..] {
            let bytes = range_mut(run);
            *bytes = shift(bytes.start)..shift(bytes.end);
        }
    }
    let middle = inserted.iter().cloned().map(|mut run| {
        let bytes = range_mut(&mut run);
        *bytes = removed.start + bytes.start..removed.start + bytes.end;
        run
    });
    layer.splice(first..last, left.into_iter().chain(middle).chain(right));
}

impl TextRuns {
    pub(crate) fn same_fonts(a: &Option<Arc<Self>>, b: &Option<Arc<Self>>) -> bool {
        matches!((a, b), (Some(a), Some(b)) if Arc::ptr_eq(a, b))
            || a.as_ref().map_or(&[][..], |r| &r.fonts) == b.as_ref().map_or(&[][..], |r| &r.fonts)
    }

    fn validate(&self, text: &str) -> Result<()> {
        FontRun::validate(&self.fonts, text)?;
        InkRun::validate(&self.foregrounds, text)?;
        InkRun::validate(&self.backgrounds, text)?;
        InkRun::validate(&self.underlines, text)?;
        InkRun::validate(&self.strikethroughs, text)
    }

    fn into_shared(self, text: &str) -> Result<Option<Arc<Self>>> {
        self.validate(text)?;
        Ok((!self.is_empty()).then(|| Arc::new(self)))
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.fonts.is_empty()
            && self.foregrounds.is_empty()
            && self.backgrounds.is_empty()
            && self.underlines.is_empty()
            && self.strikethroughs.is_empty()
    }

    fn for_range(&self, range_to_copy: Range<usize>) -> Option<Arc<Self>> {
        fn clip<T: Clone>(
            runs: &[T],
            range_to_copy: &Range<usize>,
            range: impl Fn(&T) -> &Range<usize>,
            set_range: impl Fn(&mut T, Range<usize>),
        ) -> Vec<T> {
            let start = runs.partition_point(|run| range(run).end <= range_to_copy.start);
            runs[start..]
                .iter()
                .take_while(|run| range(run).start < range_to_copy.end)
                .map(|run| {
                    let source = range(run);
                    let clipped = source.start.saturating_sub(range_to_copy.start)
                        ..source.end.min(range_to_copy.end) - range_to_copy.start;
                    let mut copy = run.clone();
                    set_range(&mut copy, clipped);
                    copy
                })
                .collect()
        }
        let inks = |runs: &[InkRun]| {
            clip(
                runs,
                &range_to_copy,
                |r| &r.range,
                |r, range| r.range = range,
            )
        };
        let runs = Self {
            fonts: clip(
                &self.fonts,
                &range_to_copy,
                |r| &r.range,
                |r, range| r.range = range,
            ),
            foregrounds: inks(&self.foregrounds),
            backgrounds: inks(&self.backgrounds),
            underlines: inks(&self.underlines),
            strikethroughs: inks(&self.strikethroughs),
        };
        (!runs.is_empty()).then(|| Arc::new(runs))
    }

    fn splice(&mut self, removed: Range<usize>, len: usize, runs: &Self) {
        splice_layer(
            &mut self.fonts,
            &runs.fonts,
            &removed,
            len,
            |r| &r.range,
            |r| &mut r.range,
        );
        for (dest, src) in [
            (&mut self.foregrounds, &runs.foregrounds),
            (&mut self.backgrounds, &runs.backgrounds),
            (&mut self.underlines, &runs.underlines),
            (&mut self.strikethroughs, &runs.strikethroughs),
        ] {
            splice_layer(dest, src, &removed, len, |r| &r.range, |r| &mut r.range);
        }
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
        self.underlines.retain_mut(|run| update(&mut run.range));
        self.strikethroughs.retain_mut(|run| update(&mut run.range));
    }
}

/// Editable UTF-8 text with a directed selection and optional IME composition.
#[derive(Debug)]
pub struct TextInputState {
    text: Arc<String>,
    runs: Option<Arc<TextRuns>>,
    text_revision: NonZeroU64,
    history: Option<Box<History>>,
    typing: Option<Box<TextFormat>>,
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

impl From<StyledText> for TextInputState {
    /// Opens a styled document with the caret at the end of its text.
    fn from(document: StyledText) -> Self {
        Self {
            runs: document.runs,
            ..Self::new(document.text.as_str())
        }
    }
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
        if self.selection != TextSelection::caret(offset) {
            self.end_typing();
        }
        self.selection = TextSelection::caret(offset);
        self.reveal_anchor = false;
    }

    /// Moves the head of the selection while keeping its anchor fixed.
    pub fn extend_selection(&mut self, movement: CaretMove) {
        if self.preedit.is_none() {
            let head = self.destination(movement);
            if head != self.selection.head {
                self.end_typing();
            }
            self.selection.head = head;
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
        self.track(Kind::Delete, |s| {
            if s.preedit.is_some() {
                return;
            }
            if s.selection.range().is_empty() {
                s.selection.head = s.next_boundary(s.selection.head);
            }
            s.commit("");
        })
    }

    /// Deletes the selection or the grapheme immediately before the caret.
    /// While composing, the input method owns backspace.
    pub fn backspace(&mut self) {
        self.track(Kind::Delete, |s| {
            if s.preedit.is_some() {
                return;
            }
            if s.selection.anchor == s.selection.head {
                s.selection.anchor = s.previous_boundary(s.selection.head);
            }
            s.commit("");
        })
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
        let mut runs = self.runs.clone();
        if let Some(preedit) = &self.preedit {
            let range = self.selection.range();
            if let Some(r) = &mut runs {
                Arc::make_mut(r).replace(&range, preedit.text.len());
            }
            if let Some(patch) = self.typing.as_deref() {
                format::apply_format(
                    &mut runs,
                    range.start..range.start + preedit.text.len(),
                    patch.clone(),
                );
            }
        }
        runs.filter(|r| !r.is_empty())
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
            text: Arc::new(text),
            runs: None,
            text_revision: next_text_revision(),
            history: None,
            typing: None,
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

    /// Replaces all formatting in a UTF-8 byte range with runs relative to its start.
    /// Pass `..` to replace the entire document's runs.
    pub fn set_runs(&mut self, range: impl RangeBounds<usize>, runs: TextRuns) -> Result<()> {
        self.track(Kind::Separate, |s| {
            let range = format::byte_range(&s.text, range)?;
            if range.len() == s.text.len() {
                s.runs = runs.into_shared(&s.text)?;
            } else {
                runs.validate(&s.text[range.clone()])?;
                if !range.is_empty() {
                    let len = range.len();
                    s.splice_runs(range, len, &runs);
                }
            }
            Ok(())
        })
    }

    /// Updates the specified properties in a committed UTF-8 byte range.
    /// An empty range at the caret sets the style of subsequent typing and IME preedit.
    pub fn format(
        &mut self,
        range: impl RangeBounds<usize>,
        style: impl FnOnce(TextFormat) -> TextFormat,
    ) -> Result<()> {
        let range = format::byte_range(&self.text, range)?;
        self.edit_transaction(|s| {
            if range.is_empty() && s.selection == TextSelection::caret(range.start) {
                let patch = style(s.typing.as_deref().cloned().unwrap_or_default());
                patch.validate()?;
                s.typing = (patch != TextFormat::default()).then(|| Box::new(patch));
                Ok(())
            } else {
                format::apply(&s.text, &mut s.runs, range, style)
            }
        })
    }

    fn splice_runs(&mut self, range: Range<usize>, len: usize, replacement: &TextRuns) {
        if self.runs.is_none() && replacement.is_empty() {
            return;
        }
        let runs = Arc::make_mut(self.runs.get_or_insert_with(Arc::default));
        runs.splice(range, len, replacement);
        if runs.is_empty() {
            self.runs = None;
        }
    }

    fn inherit_runs(&mut self, range: &Range<usize>, inserted: usize) {
        if let Some(runs) = &mut self.runs {
            Arc::make_mut(runs).replace(range, inserted);
            if runs.is_empty() {
                self.runs = None;
            }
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

    /// Snapshots the visible text and its formatting for custom painting, including IME
    /// preedit and password masking. Use `display_selection()` for offsets in this text.
    pub fn display_styled_text(&self) -> StyledText {
        StyledText {
            text: self.label_content().as_ref().into(),
            runs: self.display_runs(),
        }
    }

    /// Copies committed text and its formatting, rebasing style offsets to the range start.
    /// Pass `..` for the entire document, including while the input method is composing.
    pub fn styled_text(&self, range: impl RangeBounds<usize>) -> Result<StyledText> {
        Ok(self.copy_styled_range(format::byte_range(&self.text, range)?))
    }

    /// Copies the committed selection with style offsets relative to the returned text.
    pub fn selected_styled_text(&self) -> StyledText {
        self.copy_styled_range(self.selection.range())
    }

    fn copy_styled_range(&self, range: Range<usize>) -> StyledText {
        let text = self.text[range.clone()].into();
        let runs = if range.is_empty() {
            None
        } else if range.len() == self.text.len() {
            self.runs.clone()
        } else {
            self.runs.as_ref().and_then(|runs| runs.for_range(range))
        };
        StyledText { text, runs }
    }

    /// Selects the entire buffer unless the input method is composing.
    pub fn select_all(&mut self) {
        if self.preedit.is_none() {
            if !self.text.is_empty() {
                self.end_typing();
            }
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
        if self.selection != selection {
            self.end_typing();
        }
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
        let Some(preedit) = self.preedit.take() else {
            return Ok(());
        };
        let selection = self.preview_selection(&preedit);
        self.edit_transaction(|state| {
            state.commit(&preedit.text);
            if let Some(selection) = selection {
                state.select(selection)?;
            }
            Ok(())
        })
    }

    /// Replaces the committed selection, ends composition and places the caret after the insertion.
    pub fn commit(&mut self, text: &str) {
        let kind = if self.selection.range().is_empty() && self.preedit.is_none() {
            Kind::Insert
        } else {
            Kind::Separate
        };
        self.track(kind, |s| {
            let range = s.selection.range();
            if !range.is_empty() || !text.is_empty() {
                s.inherit_runs(&range, text.len());
            }
            if !text.is_empty()
                && let Some(patch) = s.typing.take()
            {
                format::apply_format(&mut s.runs, range.start..range.start + text.len(), *patch);
            }
            s.finish_commit(range, text);
        })
    }

    /// Replaces the selection with the fragment's exact style ranges and ends composition.
    /// Gaps in the fragment use the paragraph's base style.
    pub fn commit_styled(&mut self, fragment: &StyledText) {
        self.track(Kind::Separate, |s| {
            s.typing = None;
            if fragment.text.is_empty() {
                s.commit("");
                return;
            }
            let range = s.selection.range();
            if range.len() == s.text.len() {
                s.runs = fragment.runs.clone();
            } else {
                s.splice_runs(
                    range.clone(),
                    fragment.text.len(),
                    fragment.runs().unwrap_or(&TextRuns::default()),
                );
            }
            s.finish_commit(range, &fragment.text);
        })
    }

    fn finish_commit(&mut self, range: Range<usize>, text: &str) {
        let start = range.start;
        if self.text[range.clone()] != *text {
            Arc::make_mut(&mut self.text).replace_range(range, text);
            self.text_revision = next_text_revision();
            self.rebuild_masked_text();
        }
        self.selection = TextSelection::caret(start + text.len());
        self.cancel_preedit();
    }

    /// Deletes UTF-8 bytes on either side of the committed selection, preserving
    /// its direction and ending composition. Invalid byte ranges leave it intact.
    pub fn delete_surrounding(&mut self, before: usize, after: usize) -> Result<()> {
        self.track(Kind::Delete, |s| {
            let selected = s.selection.range();
            let start = selected.start.checked_sub(before);
            let end = selected.end.checked_add(after);
            let (Some(start), Some(end)) = (start, end) else {
                anyhow::bail!("surrounding deletion outside the text");
            };
            ensure!(
                s.text.is_char_boundary(start) && s.text.is_char_boundary(end),
                "surrounding deletion must end at UTF-8 boundaries within the text"
            );
            if before != 0 || after != 0 {
                for range in [selected.end..end, start..selected.start] {
                    if !range.is_empty() {
                        s.inherit_runs(&range, 0);
                        Arc::make_mut(&mut s.text).replace_range(range, "");
                    }
                }
                s.text_revision = next_text_revision();
                s.rebuild_masked_text();
            }
            s.selection.anchor -= before;
            s.selection.head -= before;
            s.cancel_preedit();
            Ok(())
        })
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
