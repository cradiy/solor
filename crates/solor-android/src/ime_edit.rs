use anyhow::Result;
use solor::{
    clipboard::Clipboard,
    text::{TextInputState, TextSelection},
};
use std::{
    num::NonZeroU64,
    ops::Range,
    pin::pin,
    task::{Context, Poll, Waker},
};

pub(super) fn edit_at_revision(
    state: &mut TextInputState,
    expected: Option<NonZeroU64>,
    edit: impl FnOnce(&mut TextInputState) -> Result<bool>,
) -> Result<Option<NonZeroU64>> {
    if expected.is_some_and(|expected| expected != state.text_revision()) {
        return Ok(None);
    }
    Ok(edit(state)?.then(|| state.text_revision()))
}

pub(super) enum TextAction {
    SelectAll,
    Copy,
    Cut,
    Paste,
}

pub(super) enum TextActionEdit {
    SelectAll,
    ClipboardOnly,
    Replace(String),
}

impl TextAction {
    pub(super) fn prepare(
        self,
        state: &TextInputState,
        clipboard: &Clipboard,
    ) -> Result<Option<TextActionEdit>> {
        match self {
            Self::SelectAll => Ok(state
                .display_segments()
                .iter()
                .any(|segment| !segment.is_empty())
                .then_some(TextActionEdit::SelectAll)),
            Self::Copy | Self::Cut => {
                let editor = Editor::new(state);
                let selection = editor.selection.range();
                if selection.is_empty() {
                    return Ok(None);
                }
                clipboard.write_text(editor.parts(selection).concat())?;
                Ok(Some(if matches!(self, Self::Cut) {
                    TextActionEdit::Replace(String::new())
                } else {
                    TextActionEdit::ClipboardOnly
                }))
            }
            Self::Paste => {
                let transfer = pin!(clipboard.read_text());
                let Poll::Ready(text) = transfer.poll(&mut Context::from_waker(Waker::noop()))
                else {
                    anyhow::bail!("Android clipboard read did not complete synchronously");
                };
                Ok(text?
                    .filter(|text| !text.is_empty())
                    .map(TextActionEdit::Replace))
            }
        }
    }
}

impl TextActionEdit {
    pub(super) fn apply(self, state: &mut TextInputState) -> Result<bool> {
        match self {
            Self::SelectAll => {
                state.finish_preedit()?;
                state.select_all();
            }
            Self::Replace(text) => {
                state.finish_preedit()?;
                state.commit(&text);
            }
            Self::ClipboardOnly => return Ok(false),
        }
        Ok(true)
    }
}

pub(super) enum TouchSelection {
    Word,
    Insertion,
    Anchor,
    Head,
}

impl TouchSelection {
    pub(super) fn at(self, state: &TextInputState, offset: usize) -> Option<TextSelection> {
        if state.preedit().is_some() || !state.text().is_char_boundary(offset) {
            return None;
        }
        let mut selection = state.selection();
        match self {
            Self::Word => return state.word_selection_at(offset),
            Self::Insertion if selection.anchor == selection.head => {
                selection = TextSelection::caret(offset);
            }
            Self::Anchor if selection.anchor != selection.head && offset != selection.head => {
                selection.anchor = offset;
            }
            Self::Head if selection.anchor != selection.head && offset != selection.anchor => {
                selection.head = offset;
            }
            _ => return None,
        }
        Some(selection)
    }
}

pub(super) struct Editor<'a> {
    segments: [&'a str; 3],
    selection: TextSelection,
    composing: Option<Range<usize>>,
}

impl<'a> Editor<'a> {
    pub(super) fn new(state: &'a TextInputState) -> Self {
        let composing = state.preedit().map(|preedit| {
            let start = state.selection().range().start;
            start..start + preedit.text.len()
        });
        Self {
            segments: state.display_segments(),
            selection: state.display_selection().unwrap_or_else(|| {
                TextSelection::caret(
                    composing
                        .as_ref()
                        .map_or(state.selection().head, |range| range.end),
                )
            }),
            composing,
        }
    }

    pub(super) fn selection(&self) -> [usize; 2] {
        let anchor = self.utf16_in(0..self.selection.anchor);
        let head = if self.selection.anchor == self.selection.head {
            anchor
        } else {
            self.utf16_in(0..self.selection.head)
        };
        [anchor, head]
    }

    pub(super) fn composition(&self) -> Option<[usize; 2]> {
        self.composing.as_ref().map(|range| {
            let start = self.utf16_in(0..range.start);
            [start, start + self.utf16_in(range.clone())]
        })
    }

    pub(super) fn surrounding(&self, before: usize, after: usize) -> (String, [usize; 2], usize) {
        let range = self.surrounding_range(before, after);
        let offsets = [self.selection.anchor, self.selection.head]
            .map(|byte| self.utf16_in(range.start..byte));
        let offset = self.utf16_in(0..range.start);
        (self.parts(range).concat(), offsets, offset)
    }

    pub(super) fn initial_context(
        &self,
        include_text: bool,
    ) -> ([usize; 2], Option<(String, usize)>) {
        // EditorInfo retains at most 2048 UTF-16 units in its initial snapshot.
        // Give Android enough text on either side for its own trimming policy.
        const EDITOR_INFO_TEXT_LENGTH: usize = 2048;
        let selection = self.selection();
        let [anchor, head] = selection;
        let text = (include_text && anchor.abs_diff(head) <= EDITOR_INFO_TEXT_LENGTH).then(|| {
            let range = self.surrounding_range(EDITOR_INFO_TEXT_LENGTH, EDITOR_INFO_TEXT_LENGTH);
            let before = self.utf16_in(range.start..self.selection.range().start);
            (self.parts(range).concat(), anchor.min(head) - before)
        });
        (selection, text)
    }

    fn surrounding_range(&self, before: usize, after: usize) -> Range<usize> {
        let selection = self.selection.range();
        let start = selection.start - self.surrounding_span(selection.start, before, true, false);
        let end = selection.end + self.surrounding_span(selection.end, after, false, false);
        start..end
    }

    fn parts(&self, range: Range<usize>) -> [&'a str; 3] {
        let mut offset = 0usize;
        self.segments.map(|part| {
            let start = range.start.saturating_sub(offset).min(part.len());
            let end = range.end.saturating_sub(offset).min(part.len());
            offset += part.len();
            &part[start..end]
        })
    }

    fn utf16_in(&self, range: Range<usize>) -> usize {
        self.parts(range).into_iter().map(utf16_len).sum()
    }

    fn surrounding_span(
        &self,
        edge: usize,
        mut units: usize,
        reverse: bool,
        include_partial: bool,
    ) -> usize {
        let length = self.segments.iter().map(|part| part.len()).sum();
        let mut parts = if reverse {
            self.parts(0..edge)
        } else {
            self.parts(edge..length)
        };
        if reverse {
            parts.reverse();
        }
        let mut bytes = 0;
        for part in parts {
            let used = span(part, units, reverse, false, include_partial);
            bytes += used;
            if used < part.len() {
                break;
            }
            units = units.saturating_sub(utf16_len(part));
            if units == 0 {
                break;
            }
        }
        bytes
    }

    fn byte_at(&self, mut offset: usize) -> Option<usize> {
        let mut byte = 0;
        for ch in self.segments.into_iter().flat_map(str::chars) {
            if offset == 0 {
                return Some(byte);
            }
            offset = offset.checked_sub(ch.len_utf16())?;
            byte += ch.len_utf8();
        }
        (offset == 0).then_some(byte)
    }
}

pub(super) fn replace(
    state: &mut TextInputState,
    text: String,
    cursor: i32,
    compose: bool,
) -> Result<()> {
    let start = state.selection().range().start;
    let end = start + text.len();
    if compose && !text.is_empty() {
        state.set_preedit(text, None)?;
    } else {
        state.commit(&text);
    }
    if matches!(cursor, 0 | 1) {
        return state.set_display_selection(TextSelection::caret(if cursor == 0 {
            start
        } else {
            end
        }));
    }
    let editor = Editor::new(state);
    let caret = if cursor > 0 {
        end + editor.surrounding_span(end, (cursor - 1) as usize, false, true)
    } else {
        start - editor.surrounding_span(start, cursor.unsigned_abs() as usize, true, true)
    };
    state.set_display_selection(TextSelection::caret(caret))
}

pub(super) fn replace_range(
    state: &mut TextInputState,
    start: usize,
    end: usize,
    text: String,
    cursor: i32,
) -> Result<bool> {
    // Android's indices refer to the visible buffer, including composing text.
    let editor = Editor::new(state);
    let (Some(anchor), Some(head)) = (editor.byte_at(start), editor.byte_at(end)) else {
        return Ok(false);
    };
    state.finish_preedit()?;
    state.select(TextSelection { anchor, head })?;
    replace(state, text, cursor, false)?;
    Ok(true)
}

pub(super) fn select(state: &mut TextInputState, anchor: usize, head: usize) -> Result<bool> {
    let editor = Editor::new(state);
    let (Some(anchor), Some(head)) = (editor.byte_at(anchor), editor.byte_at(head)) else {
        return Ok(false);
    };
    state.set_display_selection(TextSelection { anchor, head })?;
    Ok(true)
}

pub(super) fn mark_region(state: &mut TextInputState, a: usize, b: usize) -> Result<bool> {
    let editor = Editor::new(state);
    let (Some(start), Some(end)) = (editor.byte_at(a.min(b)), editor.byte_at(a.max(b))) else {
        return Ok(false);
    };
    if editor.composing.as_ref() == Some(&(start..end)) {
        return Ok(true);
    }
    let selection = editor.selection;
    state.finish_preedit()?;
    if start != end {
        let text = state.text()[start..end].to_owned();
        state.select(TextSelection {
            anchor: start,
            head: end,
        })?;
        state.set_preedit(text, None)?;
        state.set_display_selection(selection)?;
    }
    Ok(true)
}

pub(super) fn delete(
    state: &mut TextInputState,
    before: usize,
    after: usize,
    codepoints: bool,
) -> Result<()> {
    let selection = Editor::new(state).selection;
    let selected = selection.range();
    let replacement = state.selection().range();
    let Some(preedit) = state.preedit() else {
        return state.delete_surrounding(
            span(
                &state.text()[..selected.start],
                before,
                true,
                codepoints,
                true,
            ),
            span(
                &state.text()[selected.end..],
                after,
                false,
                codepoints,
                true,
            ),
        );
    };

    // Android deletes around both the selection and composing range. Map its
    // trailing boundary back to the committed buffer before touching the text.
    let composing_end = replacement.start + preedit.text.len();
    let left = selected.start.min(replacement.start);
    let right = replacement.end + selected.end.saturating_sub(composing_end);
    let before = span(&state.text()[..left], before, true, codepoints, true);
    let after = span(&state.text()[right..], after, false, codepoints, true);
    if before == 0 && after == 0 {
        return Ok(());
    }
    let provisional = preedit.text.clone();
    if left == replacement.start && right == replacement.end {
        state.delete_surrounding(before, after)?;
    } else {
        let mut text = state.text().to_owned();
        text.replace_range(right..right + after, "");
        text.replace_range(left - before..left, "");
        let mut updated = TextInputState::new(text);
        updated.select(TextSelection {
            anchor: replacement.start - before,
            head: replacement.end - before,
        })?;
        *state = updated;
    }
    state.set_preedit(provisional, None)?;
    state.set_display_selection(TextSelection {
        anchor: selection.anchor - before,
        head: selection.head - before,
    })
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

fn span(
    text: &str,
    mut units: usize,
    reverse: bool,
    codepoints: bool,
    include_partial: bool,
) -> usize {
    let mut bytes = 0;
    let mut chars = text.chars();
    while units != 0 {
        let Some(ch) = (if reverse {
            chars.next_back()
        } else {
            chars.next()
        }) else {
            break;
        };
        let width = if codepoints { 1 } else { ch.len_utf16() };
        if width > units && !include_partial {
            break;
        }
        bytes += ch.len_utf8();
        units = units.saturating_sub(width);
    }
    bytes
}
