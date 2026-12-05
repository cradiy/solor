//! Android IME edits with UTF-16 offsets and a UTF-8 editor.

#[path = "../src/ime_edit.rs"]
mod ime_edit;

use anyhow::Result;
use ime_edit::{
    Editor, TextAction, TextActionEdit, TouchSelection, delete, edit_at_revision, mark_region,
    replace, replace_range, select,
};
use solor::{
    Ui,
    clipboard::{ClipboardRead, PlatformClipboard},
    text::{TextInputState, TextSelection},
};
use std::{cell::RefCell, future::ready, rc::Rc};

#[test]
fn stale_input_method_commands_cannot_edit_an_externally_replaced_value() -> Result<()> {
    let mut state = TextInputState::new("a😀");
    let initial = state.text_revision();
    let typed = edit_at_revision(&mut state, Some(initial), |state| {
        replace(state, "b".into(), 1, false)?;
        Ok(true)
    })?
    .unwrap();
    assert_ne!(typed, initial);

    // The replacement occupies the same number of UTF-16 units and keeps the
    // caret at the same offset, so selection updates alone cannot detect it.
    state = TextInputState::new("x😀y");
    let refreshed = state.text_revision();
    assert_ne!(refreshed, typed);
    assert_eq!(
        edit_at_revision(&mut state, Some(typed), |state| {
            replace_range(state, 3, 4, "z".into(), 1)
        })?,
        None
    );
    assert_eq!(state.text(), "x😀y");
    assert_eq!(Editor::new(&state).selection(), [4, 4]);

    let updated = edit_at_revision(&mut state, Some(refreshed), |state| {
        replace_range(state, 3, 4, "z".into(), 1)
    })?
    .unwrap();
    assert_ne!(updated, refreshed);
    assert_eq!(state.text(), "x😀z");
    Ok(())
}

#[test]
fn committed_text_revision_ignores_selection_and_provisional_edits() -> Result<()> {
    let mut state = TextInputState::new("ab");
    let revision = state.text_revision();
    assert!(select(&mut state, 1, 2)?);
    replace(&mut state, "拼".into(), 1, true)?;
    assert_eq!(state.text_revision(), revision);
    state.finish_preedit()?;
    let committed = state.text_revision();
    assert_ne!(committed, revision);
    assert_eq!(state.text(), "a拼");

    assert!(select(&mut state, 1, 2)?);
    state.commit("拼");
    assert_eq!(state.text_revision(), committed);
    state.delete_surrounding("拼".len(), 0)?;
    assert_ne!(state.text_revision(), committed);
    assert_eq!(state.text(), "a");
    Ok(())
}

#[test]
fn utf16_context_and_deletion_keep_surrogate_pairs_intact() -> Result<()> {
    let mut state = TextInputState::new("a😀b");
    assert!(select(&mut state, 3, 3)?);
    assert!(!select(&mut state, 2, 2)?);
    assert_eq!(
        Editor::new(&state).surrounding(1, 1),
        ("b".into(), [0, 0], 3)
    );
    assert_eq!(
        Editor::new(&state).surrounding(2, 1),
        ("😀b".into(), [2, 2], 1)
    );
    delete(&mut state, 1, 0, false)?;
    assert_eq!(state.text(), "ab");
    assert_eq!(Editor::new(&state).selection(), [1, 1]);
    Ok(())
}

#[test]
fn initial_context_keeps_a_reversed_preedit_selection_and_utf16_document_offset() -> Result<()> {
    let before = "x".repeat(2047);
    let after = "y".repeat(2047);
    let prefix = format!("start😀{before}");
    let mut state = TextInputState::new(format!("{prefix}old{after}😀end"));
    state.select(TextSelection {
        anchor: prefix.len(),
        head: prefix.len() + 3,
    })?;
    state.set_preedit(
        "拼😀",
        Some(TextSelection {
            anchor: "拼😀".len(),
            head: 0,
        }),
    )?;

    let editor = Editor::new(&state);
    assert_eq!(
        editor.initial_context(true),
        ([2057, 2054], Some((format!("{before}拼😀{after}"), 7)))
    );
    assert_eq!(editor.initial_context(false), ([2057, 2054], None));
    Ok(())
}

#[test]
fn selections_larger_than_the_android_initial_snapshot_are_still_queryable() -> Result<()> {
    let selected = "😀".repeat(1025);
    let mut state = TextInputState::new(format!("a{selected}b"));
    state.select(TextSelection {
        anchor: 1 + selected.len(),
        head: 1,
    })?;
    let editor = Editor::new(&state);
    assert_eq!(editor.initial_context(true), ([2051, 1], None));
    assert_eq!(editor.surrounding(0, 0), (selected, [2050, 0], 1));
    Ok(())
}

#[test]
fn composition_keeps_its_replacement_when_selection_is_outside() -> Result<()> {
    let mut state = TextInputState::new("a😀b");
    assert!(select(&mut state, 3, 1)?);
    replace(&mut state, "ni".into(), 2, true)?;
    assert_eq!(state.text(), "a😀b");
    assert_eq!(Editor::new(&state).composition(), Some([1, 3]));
    assert_eq!(Editor::new(&state).selection(), [4, 4]);
    assert!(mark_region(&mut state, 1, 3)?);
    assert_eq!(state.text(), "a😀b");
    assert!(select(&mut state, 0, 0)?);
    replace(&mut state, "你".into(), 1, true)?;
    assert_eq!(state.text(), "a😀b");
    assert_eq!(
        Editor::new(&state).surrounding(5, 5),
        ("a你b".into(), [2, 2], 0)
    );
    state.finish_preedit()?;
    assert_eq!(state.text(), "a你b");
    assert_eq!(Editor::new(&state).composition(), None);
    Ok(())
}

#[test]
fn suggested_replacement_validates_the_visible_range_before_finishing_composition() -> Result<()> {
    let mut state = TextInputState::new("a😀old z");
    assert!(select(&mut state, 3, 6)?);
    replace(&mut state, "拼音".into(), 1, true)?;
    let composing = Editor::new(&state).composition();

    assert!(!replace_range(&mut state, 2, 4, "新".into(), 1)?);
    assert!(!replace_range(&mut state, 3, 8, "新".into(), 1)?);
    assert_eq!(state.text(), "a😀old z");
    assert_eq!(Editor::new(&state).composition(), composing);
    assert_eq!(Editor::new(&state).selection(), [5, 5]);

    assert!(replace_range(&mut state, 4, 3, "新".into(), 2)?);
    assert_eq!(state.text(), "a😀新音 z");
    assert!(state.preedit().is_none());
    assert_eq!(Editor::new(&state).selection(), [5, 5]);
    Ok(())
}

#[test]
fn marked_region_survives_surrounding_deletion_and_retains_the_cursor() -> Result<()> {
    let mut state = TextInputState::new("ab😀cdef");
    assert!(select(&mut state, 6, 6)?);
    assert!(mark_region(&mut state, 2, 4)?);
    assert_eq!(Editor::new(&state).selection(), [6, 6]);
    delete(&mut state, 1, 1, true)?;
    assert_eq!(state.text(), "a😀cdf");
    assert_eq!(Editor::new(&state).composition(), Some([1, 3]));
    assert_eq!(Editor::new(&state).selection(), [5, 5]);
    state.finish_preedit()?;
    assert_eq!(state.text(), "a😀cdf");
    assert_eq!(Editor::new(&state).selection(), [5, 5]);
    Ok(())
}

#[test]
fn touch_selection_uses_unicode_segments_and_keeps_the_opposite_endpoint() -> Result<()> {
    let mut state = TextInputState::new("cafe\u{301} 🧑‍💻 next");
    let word_end = "cafe\u{301}".len();
    let emoji_start = word_end + 1;
    let emoji_end = emoji_start + "🧑‍💻".len();
    assert_eq!(
        TouchSelection::Insertion.at(&state, 0),
        Some(TextSelection::caret(0))
    );
    let word = TouchSelection::Word.at(&state, word_end).unwrap();
    assert_eq!(&state.text()[word.range()], "cafe\u{301}");
    let emoji = TouchSelection::Word.at(&state, emoji_start).unwrap();
    assert_eq!(&state.text()[emoji.range()], "🧑‍💻");
    state.select(word)?;
    assert_eq!(TouchSelection::Anchor.at(&state, word_end), None);
    assert_eq!(
        TouchSelection::Head.at(&state, emoji_end),
        Some(TextSelection {
            anchor: 0,
            head: emoji_end
        })
    );
    let reversed = TouchSelection::Anchor.at(&state, emoji_end).unwrap();
    assert_eq!(
        reversed,
        TextSelection {
            anchor: emoji_end,
            head: word_end
        }
    );
    state.select(reversed)?;
    assert_eq!(TouchSelection::Insertion.at(&state, 0), None);
    state.set_preedit("拼", None)?;
    assert_eq!(TouchSelection::Head.at(&state, 0), None);
    Ok(())
}

#[derive(Default)]
struct MemoryClipboard(RefCell<Option<String>>);

impl PlatformClipboard for MemoryClipboard {
    fn write_text(&self, text: String) -> Result<()> {
        *self.0.borrow_mut() = Some(text);
        Ok(())
    }

    fn read_text(&self, _max_bytes: Option<usize>) -> Result<ClipboardRead> {
        Ok(Box::pin(ready(Ok(self.0.borrow().clone()))))
    }
}

#[test]
fn cut_preserves_the_selection_when_the_clipboard_rejects_the_write() -> Result<()> {
    let mut ui = Ui::new();
    let system = Rc::new(MemoryClipboard::default());
    ui.set_clipboard(system.clone());
    let clipboard = ui.clipboard();
    let mut state = TextInputState::new("a😀b");
    let selected = TextSelection { anchor: 5, head: 1 };
    state.select(selected)?;

    clipboard.set_text_limit(Some(3));
    assert!(TextAction::Cut.prepare(&state, &clipboard).is_err());
    assert!(system.0.borrow().is_none());
    assert_eq!(state.selection(), selected);
    assert_eq!(state.text(), "a😀b");

    clipboard.set_text_limit(None);
    assert!(matches!(
        TextAction::Copy.prepare(&state, &clipboard)?,
        Some(TextActionEdit::ClipboardOnly)
    ));
    assert_eq!(state.selection(), selected);
    TextAction::Cut
        .prepare(&state, &clipboard)?
        .unwrap()
        .apply(&mut state)?;
    assert_eq!(system.0.borrow().as_deref(), Some("😀"));
    assert_eq!(state.text(), "ab");
    TextAction::Paste
        .prepare(&state, &clipboard)?
        .unwrap()
        .apply(&mut state)?;
    assert_eq!(state.text(), "a😀b");
    assert_eq!(state.selection(), TextSelection::caret(5));
    Ok(())
}

#[test]
fn text_actions_use_the_visible_selection_during_composition() -> Result<()> {
    let mut ui = Ui::new();
    let system = Rc::new(MemoryClipboard::default());
    ui.set_clipboard(system.clone());
    let clipboard = ui.clipboard();
    let mut state = TextInputState::new("a😀b");
    state.select(TextSelection { anchor: 1, head: 5 })?;
    state.set_preedit("拼音", Some(TextSelection { anchor: 0, head: 3 }))?;

    TextAction::Cut
        .prepare(&state, &clipboard)?
        .unwrap()
        .apply(&mut state)?;
    assert_eq!(system.0.borrow().as_deref(), Some("拼"));
    assert!(state.preedit().is_none());
    assert_eq!(state.text(), "a音b");
    assert_eq!(state.selection(), TextSelection::caret(1));

    state.set_preedit("你", None)?;
    TextAction::SelectAll
        .prepare(&state, &clipboard)?
        .unwrap()
        .apply(&mut state)?;
    assert_eq!(state.selected_text(), "a你音b");
    assert!(state.preedit().is_none());
    Ok(())
}
