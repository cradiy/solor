//! Android IME edits with UTF-16 offsets and a UTF-8 editor.

#[path = "../src/ime_edit.rs"]
mod ime_edit;

use anyhow::Result;
use ime_edit::{Editor, TouchSelection, delete, finish, mark_region, replace, select};
use solor::text::{TextInputState, TextSelection};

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
    finish(&mut state)?;
    assert_eq!(state.text(), "a你b");
    assert_eq!(Editor::new(&state).composition(), None);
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
    finish(&mut state)?;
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
