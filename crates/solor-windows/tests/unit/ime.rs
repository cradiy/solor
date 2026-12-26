use super::*;

#[test]
fn partial_commit_marks_the_next_range_and_cancellation_preserves_the_result() {
    let ime = Ime::default();
    ime.session.set(Some(7));
    let mut edits = Vec::new();
    let mut send = |session, event| {
        assert_eq!(session, 7);
        edits.push(event);
    };
    ime.apply(
        7,
        Some("中文".into()),
        Some(("a\u{20000}字".into(), 3)),
        &mut send,
    );
    ime.end(&mut send);
    ime.end(send);

    let [
        TextInputEvent::Commit(result),
        TextInputEvent::Preedit(marked),
        TextInputEvent::Preedit(cancel),
    ] = edits.as_slice()
    else {
        panic!("unexpected IME edits: {edits:?}");
    };
    assert_eq!(result, "中文");
    assert_eq!(
        marked.selection,
        Some(TextSelection::caret("a\u{20000}".len()))
    );
    assert!(cancel.text.is_empty());
}
