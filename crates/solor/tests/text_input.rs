//! Selection and composition in an application-owned text buffer.
use anyhow::Result;
use solor::{
    Ui, component, div,
    keyboard::{Key, KeyEvent, KeyState},
    text::{CaretMove, Preedit, TextInputEvent, TextInputPurpose, TextInputState, TextSelection},
};

#[test]
fn multiline_enter_replaces_the_selection_after_key_handlers() -> Result<()> {
    let mut ui = Ui::new();
    let memo = ui.context().signal(TextInputState::new("a😀b"));
    let single_line = ui.context().signal(TextInputState::new("Title"));
    let view = ui.mount(component(move |_| {
        div()
            .child(
                div()
                    .multiline_text_input(memo)
                    .auto_focus()
                    .on_key_down(|event, cx| {
                        if event.key == Key::Enter && event.modifiers.shift {
                            cx.prevent_default();
                        }
                        Ok(())
                    }),
            )
            .child(div().text_input(single_line))
    }))?;
    let mut enter = KeyEvent {
        key: Key::Enter,
        state: KeyState::Down,
        repeat: false,
        modifiers: Default::default(),
    };

    assert!(ui.text_input_multiline(view)?);
    ui.context().update_in_place(memo, |editor| {
        editor.select(TextSelection { anchor: 5, head: 1 })
    })??;
    enter.modifiers.shift = true;
    ui.dispatch_key(view, &enter)?;
    assert_eq!(ui.context().read(memo)?.text(), "a😀b");
    enter.modifiers.shift = false;
    assert!(ui.dispatch_key(view, &enter)?);
    assert_eq!(ui.context().read(memo)?.text(), "a\nb");

    ui.dispatch_text_input(
        view,
        TextInputEvent::Preedit(Preedit {
            text: "拼".into(),
            selection: None,
        }),
    )?;
    ui.dispatch_key(view, &enter)?;
    assert_eq!(ui.context().read(memo)?.text(), "a\nb");
    assert!(ui.context().read(memo)?.preedit().is_some());

    ui.focus_next(view)?;
    assert!(!ui.text_input_multiline(view)?);
    assert!(!ui.dispatch_key(view, &enter)?);
    assert_eq!(ui.context().read(single_line)?.text(), "Title");
    Ok(())
}

#[test]
fn word_navigation_preserves_unicode_boundaries_and_selection_direction() -> Result<()> {
    let mut input = TextInputState::new("cafe\u{301},  isn't 中");
    input.select(TextSelection::caret("cafe".len()))?;
    input.move_caret(CaretMove::NextWord);
    let first_end = "cafe\u{301}".len();
    assert_eq!(input.selection(), TextSelection::caret(first_end));
    input.extend_selection(CaretMove::NextWord);
    let second_end = "cafe\u{301},  isn't".len();
    assert_eq!(
        input.selection(),
        TextSelection {
            anchor: first_end,
            head: second_end
        }
    );
    input.move_caret(CaretMove::NextWord);
    input.extend_selection(CaretMove::PreviousWord);
    assert_eq!(
        input.selection(),
        TextSelection {
            anchor: second_end,
            head: "cafe\u{301},  ".len()
        }
    );
    Ok(())
}

#[test]
fn surrounding_deletion_preserves_the_selected_text_across_composition() -> Result<()> {
    let mut input = TextInputState::new("前\u{1f600}选中\u{1f30d}后");
    input.select(TextSelection {
        anchor: "前\u{1f600}选中".len(),
        head: "前\u{1f600}".len(),
    })?;
    let excerpt = input.surrounding_text(14).unwrap();
    assert_eq!(excerpt.text(), "\u{1f600}选中\u{1f30d}");
    assert_eq!(
        excerpt.selection(),
        TextSelection {
            anchor: 10,
            head: 4
        }
    );
    assert!(input.surrounding_text(5).is_none());
    input.set_preedit("pin", None)?;
    let excerpt = input.surrounding_text(8).unwrap();
    assert_eq!(excerpt.text(), "\u{1f600}\u{1f30d}");
    assert_eq!(excerpt.selection(), TextSelection::caret(4));
    assert!(!excerpt.permits_deletion(1, 4));
    assert!(input.delete_surrounding(4, 3).is_err());
    assert_eq!(
        input.display_segments(),
        ["前\u{1f600}", "pin", "\u{1f30d}后"]
    );
    input.delete_surrounding(4, 4)?;
    assert_eq!(input.text(), "前选中后");
    assert_eq!(input.selection(), TextSelection { anchor: 9, head: 3 });
    input.commit("拼");
    assert_eq!(input.text(), "前拼后");
    Ok(())
}

#[test]
fn composition_replaces_a_reversed_selection_only_on_commit() -> Result<()> {
    let mut input = TextInputState::new("A中b\u{1f600}Z");
    let selected = TextSelection {
        anchor: "A中b\u{1f600}".len(),
        head: 1,
    };
    input.select(selected)?;
    input.set_preedit("ni", None)?;
    assert_eq!(input.display_segments(), ["A", "ni", "Z"]);
    assert_eq!(input.preedit().unwrap().selection, None);

    let local = TextSelection {
        anchor: "你\u{1f600}".len(),
        head: "你".len(),
    };
    input.set_preedit("你\u{1f600}", Some(local))?;
    assert_eq!(input.preedit().unwrap().selection, Some(local));
    assert_eq!(input.display_segments(), ["A", "你\u{1f600}", "Z"]);
    assert_eq!(input.text(), "A中b\u{1f600}Z");

    input.cancel_preedit();
    assert_eq!(input.selection(), selected);
    assert_eq!(input.display_segments().concat(), "A中b\u{1f600}Z");
    input.set_preedit("ni", Some(TextSelection::caret(2)))?;
    input.commit("你");
    assert_eq!(input.text(), "A你Z");
    assert_eq!(input.selection(), TextSelection::caret("A你".len()));
    input.commit("好");
    assert_eq!(input.display_segments().concat(), "A你好Z");
    Ok(())
}

#[test]
fn invalid_offsets_leave_an_active_composition_intact() -> Result<()> {
    let mut input = TextInputState::new("中");
    input.set_preedit("拼", None)?;
    assert!(input.select(TextSelection::caret(1)).is_err());
    assert!(
        input
            .set_preedit("\u{1f600}", Some(TextSelection::caret(2)))
            .is_err()
    );
    assert_eq!(input.display_segments(), ["中", "拼", ""]);
    assert_eq!(input.selection(), TextSelection::caret("中".len()));
    Ok(())
}

#[test]
fn host_edits_follow_focus_and_cancel_composition_on_detach() -> Result<()> {
    let mut ui = Ui::new();
    let first = ui.context().signal(TextInputState::new("中"));
    let second = ui.context().signal(TextInputState::default());
    let show = ui.context().signal(true);
    let number = TextInputPurpose::Number {
        decimal: true,
        signed: true,
    };
    let view = ui.mount(component(move |_| {
        div()
            .child(div().text_input(first))
            .child_when(show, move || div().text_input_with_purpose(second, number))
    }))?;
    ui.flush()?;
    let children: Vec<_> = ui.children(view, ui.root(view)?)?.collect();
    let composing = || {
        TextInputEvent::Preedit(Preedit {
            text: "ni".into(),
            selection: None,
        })
    };
    assert_eq!(ui.text_input_purpose(view)?, None);
    assert!(!ui.dispatch_text_input(view, composing())?);
    ui.focus(view, children[0])?;
    assert_eq!(ui.text_input_purpose(view)?, Some(TextInputPurpose::Text));
    let first_session = ui.text_input_session(view)?;
    assert!(ui.dispatch_text_input(view, composing())?);
    assert_eq!(
        ui.focused_text_input(view)?.unwrap().display_segments(),
        ["中", "ni", ""]
    );
    assert_eq!(ui.focus_next(view)?, Some(children[1]));
    assert_ne!(ui.text_input_session(view)?, first_session);
    assert_eq!(ui.text_input_purpose(view)?, Some(number));
    assert!(ui.context().read(first)?.preedit().is_none());
    assert!(ui.dispatch_text_input(view, TextInputEvent::Commit("你".into()))?);
    assert_eq!(
        ui.focused_text_input(view)?.unwrap().selection(),
        TextSelection::caret(3)
    );
    assert_eq!(ui.context().read(first)?.text(), "中");
    ui.dispatch_text_input(view, composing())?;
    ui.context().set(show, false)?;
    ui.flush()?;
    assert_eq!(ui.text_input_purpose(view)?, None);
    assert!(ui.focused_text_input(view)?.is_none());
    assert!(ui.context().read(second)?.preedit().is_none());
    assert_eq!(ui.context().read(second)?.text(), "你");
    ui.focus(view, children[0])?;
    assert_eq!(ui.text_input_purpose(view)?, Some(TextInputPurpose::Text));
    ui.dispatch_text_input(view, composing())?;
    ui.unmount(view)?;
    assert!(ui.context().read(first)?.preedit().is_none());
    Ok(())
}

#[test]
fn keyboard_editor_action_commits_composition_and_checks_the_focus_session() -> Result<()> {
    use solor::{
        FocusHandle,
        keyboard::{KeyEvent, KeyState, NamedKey},
        text::TextInputAction,
    };

    let mut ui = Ui::new();
    let query = ui.context().signal(TextInputState::new("歌曲"));
    let next = ui.context().signal(TextInputState::default());
    let submitted = ui.context().signal(None::<String>);
    let completed = ui.context().signal(false);
    let next_focus = FocusHandle::new();
    let view = ui.mount(component(move |_| {
        div()
            .child(div().text_input(query).auto_focus().on_text_input_action(
                TextInputAction::Search,
                move |cx| {
                    let value = cx.read(query)?;
                    assert!(value.preedit().is_none());
                    let text = value.text().to_owned();
                    cx.set(submitted, Some(text))?;
                    cx.focus(next_focus)
                },
            ))
            .child(
                div()
                    .text_input(next)
                    .track_focus(next_focus)
                    .on_text_input_action(TextInputAction::Done, move |cx| cx.set(completed, true)),
            )
    }))?;
    let search = ui.text_input_session(view)?.unwrap();
    assert_eq!(
        ui.text_input_action(view, search)?,
        Some(TextInputAction::Search)
    );
    ui.dispatch_text_input(
        view,
        TextInputEvent::Preedit(Preedit {
            text: "名".into(),
            selection: None,
        }),
    )?;
    assert!(!ui.dispatch_text_input_action(view, search, TextInputAction::Done)?);
    assert!(ui.context().read(query)?.preedit().is_some());
    ui.dispatch_key(
        view,
        &KeyEvent {
            key: NamedKey::Enter.into(),
            state: KeyState::Down,
            repeat: false,
            modifiers: Default::default(),
        },
    )?;
    assert!(ui.context().read(submitted)?.is_none());

    assert!(ui.dispatch_text_input_action(view, search, TextInputAction::Search)?);
    assert_eq!(ui.context().read(submitted)?.as_deref(), Some("歌曲名"));
    let done = ui.text_input_session(view)?.unwrap();
    assert_ne!(search, done);
    assert_eq!(ui.text_input_action(view, search)?, None);
    assert!(!ui.dispatch_text_input_action(view, search, TextInputAction::Done)?);
    assert!(!*ui.context().read(completed)?);
    assert!(ui.dispatch_text_input_action(view, done, TextInputAction::Done)?);
    assert!(*ui.context().read(completed)?);
    Ok(())
}

#[test]
fn committed_edits_keep_font_and_paint_ranges_aligned() -> Result<()> {
    use solor::text::{FontRun, InkRun, TextRuns};
    let mut editor = TextInputState::new("A中文Z");
    let ink = |range| InkRun {
        range,
        ink: solor::rgb(0x445566).into(),
    };
    editor.set_runs(
        ..,
        TextRuns {
            fonts: vec![FontRun {
                range: 1..7,
                family: Some("Serif".into()),
                ..Default::default()
            }],
            foregrounds: vec![ink(0..1), ink(1..4), ink(4..7)],
            backgrounds: vec![ink(4..8)],
            ..Default::default()
        },
    )?;
    editor.select(TextSelection::caret(4))?;
    editor.commit("字");
    let runs = editor.runs().unwrap();
    assert_eq!(runs.fonts[0].range, 1..10);
    assert_eq!(runs.foregrounds[1].range, 1..7);
    assert_eq!(runs.foregrounds[2].range, 7..10);
    assert_eq!(runs.backgrounds[0].range, 7..11);

    editor.select(TextSelection {
        anchor: 10,
        head: 1,
    })?;
    editor.set_preedit("xy", None)?;
    assert_eq!(editor.runs().unwrap().fonts[0].range, 1..10);
    editor.finish_preedit()?;
    assert_eq!(editor.text(), "AxyZ");
    let runs = editor.runs().unwrap();
    assert_eq!(runs.fonts[0].range, 1..3);
    assert_eq!(runs.foregrounds.len(), 2);
    assert_eq!(runs.foregrounds[1].range, 1..3);
    assert_eq!(runs.backgrounds[0].range, 3..4);

    editor.select(TextSelection { anchor: 3, head: 1 })?;
    editor.delete_surrounding(1, 1)?;
    assert_eq!(editor.text(), "xy");
    assert_eq!(editor.runs().unwrap().fonts[0].range, 0..2);
    assert!(editor.runs().unwrap().backgrounds.is_empty());
    editor.backspace();
    assert_eq!(editor.text(), "");
    assert!(editor.runs().is_none());
    Ok(())
}

#[test]
fn masked_composition_keeps_selection_when_graphemes_join() -> Result<()> {
    let mut editor = TextInputState::new("aX文");
    editor.set_masked(true);
    editor.select(TextSelection { anchor: 1, head: 2 })?;
    let accent = "\u{301}";
    editor.set_preedit(accent, None)?;
    let [prefix, preview, suffix] = editor.display_segments();
    editor.set_display_selection(TextSelection {
        anchor: prefix.len() + preview.len() + suffix.len(),
        head: prefix.len(),
    })?;
    editor.finish_preedit()?;
    assert_eq!(editor.text(), "a\u{301}文");
    assert_eq!(
        editor.selection(),
        TextSelection {
            anchor: editor.text().len(),
            head: 1
        }
    );
    Ok(())
}

#[test]
fn composition_selection_tracks_password_visibility_and_mask_width() -> Result<()> {
    let mut editor = TextInputState::new("aX文b");
    editor.select(TextSelection { anchor: 1, head: 2 })?;
    editor.set_preedit("输入", None)?;
    let selection = |prefix: &str, suffix: &str| TextSelection {
        anchor: prefix.len() + "输入".len() + suffix.len(),
        head: prefix.len() + "输".len(),
    };
    let plain = selection("a", "文b");
    editor.set_display_selection(plain)?;
    editor.set_masked(true);
    assert_eq!(editor.display_selection(), Some(selection("•", "••")));
    editor.set_mask_char(Some('*'));
    assert_eq!(editor.display_selection(), Some(selection("*", "**")));
    editor.set_masked(false);
    assert_eq!(editor.display_selection(), Some(plain));
    editor.finish_preedit()?;
    assert_eq!(editor.selection(), plain);
    Ok(())
}

#[test]
fn styled_selection_clips_runs_in_committed_document_order() -> Result<()> {
    use solor::text::{FontRun, InkRun, TextRuns};
    let mut input = TextInputState::new("A中文Z");
    let ink = |range| InkRun {
        range,
        ink: solor::rgb(0x223344).into(),
    };
    input.set_runs(
        ..,
        TextRuns {
            fonts: vec![FontRun {
                range: 0..4,
                weight: Some(700),
                ..Default::default()
            }],
            foregrounds: vec![ink(0..1), ink(1..7), ink(7..8)],
            backgrounds: vec![ink(4..8)],
            ..Default::default()
        },
    )?;
    input.select(TextSelection { anchor: 7, head: 1 })?;
    input.set_preedit("preview", None)?;
    let fragment = input.selected_styled_text();
    assert_eq!(fragment.text(), "中文");
    let runs = fragment.runs().unwrap();
    assert_eq!(runs.fonts[0].range, 0..3);
    assert_eq!(runs.fonts[0].weight, Some(700));
    assert_eq!(runs.foregrounds, [ink(0..6)]);
    assert_eq!(runs.backgrounds, [ink(3..6)]);
    input.cancel_preedit();
    input.select(TextSelection::caret(4))?;
    let empty = input.selected_styled_text();
    assert_eq!(empty.text(), "");
    assert!(empty.runs().is_none());
    Ok(())
}

#[test]
fn styled_display_snapshot_tracks_composition_and_masking() -> Result<()> {
    use solor::text::{InkRun, TextRuns};
    let mut editor = TextInputState::new("A中文Z");
    let color = solor::rgb(0x335577);
    editor.set_runs(
        ..,
        TextRuns {
            foregrounds: vec![InkRun {
                range: 1..7,
                ink: color.into(),
            }],
            ..Default::default()
        },
    )?;
    let original = editor.styled_text(..)?;
    editor.select(TextSelection { anchor: 7, head: 1 })?;
    editor.set_preedit("字", Some(TextSelection::caret(3)))?;
    let preview = editor.display_styled_text();
    assert_eq!(preview.text(), "A字Z");
    assert_eq!(preview.runs().unwrap().foregrounds[0].range, 1..4);
    assert_eq!(editor.display_selection(), Some(TextSelection::caret(4)));
    editor.cancel_preedit();
    assert_eq!(editor.display_styled_text(), original);
    editor.set_preedit("字", Some(TextSelection::caret(3)))?;
    editor.set_mask_char(Some('*'));
    editor.set_masked(true);
    let masked = editor.display_styled_text();
    assert_eq!(masked.text(), "*字*");
    assert!(masked.runs().is_none());
    editor.set_masked(false);
    editor.finish_preedit()?;
    assert_eq!(editor.styled_text(..)?, preview);
    Ok(())
}

#[test]
fn styled_insert_preserves_fragment_gaps_and_both_sides_of_a_crossing_run() -> Result<()> {
    use solor::text::{InkRun, StyledText, TextRuns};
    let ink = |range, color| InkRun {
        range,
        ink: solor::rgb(color).into(),
    };
    let mut editor = TextInputState::new("ABZ");
    editor.set_runs(
        ..,
        TextRuns {
            backgrounds: vec![ink(0..3, 0xff0000)],
            foregrounds: vec![ink(2..3, 0x222222)],
            ..Default::default()
        },
    )?;
    let fragment = StyledText::new(
        "中文",
        TextRuns {
            underlines: vec![ink(0..3, 0x123456)],
            strikethroughs: vec![ink(3..6, 0x123456)],
            backgrounds: vec![ink(3..6, 0x0000ff)],
            ..Default::default()
        },
    )?;
    editor.select(TextSelection { anchor: 2, head: 1 })?;
    editor.set_preedit("composing", None)?;
    editor.commit_styled(&fragment);
    assert_eq!(editor.text(), "A中文Z");
    assert_eq!(editor.selection(), TextSelection::caret(7));
    assert!(editor.preedit().is_none());
    let runs = editor.runs().unwrap();
    assert_eq!(
        runs.backgrounds,
        [
            ink(0..1, 0xff0000),
            ink(4..7, 0x0000ff),
            ink(7..8, 0xff0000)
        ]
    );
    assert_eq!(runs.foregrounds, [ink(7..8, 0x222222)]);
    editor.select(TextSelection { anchor: 1, head: 7 })?;
    assert_eq!(editor.selected_styled_text(), fragment);
    let revision = editor.text_revision();
    editor.commit_styled(&StyledText::new("中文", TextRuns::default())?);
    assert_eq!(editor.text_revision(), revision);
    assert_eq!(
        editor.runs().unwrap().backgrounds,
        [ink(0..1, 0xff0000), ink(7..8, 0xff0000)]
    );
    Ok(())
}

#[test]
fn formatting_a_selection_preserves_the_active_composition() -> Result<()> {
    use solor::text::{InkRun, TextRuns};
    let ink = |range, color| InkRun {
        range,
        ink: solor::rgb(color).into(),
    };
    let mut editor = TextInputState::new("A中文Z");
    editor.set_runs(
        ..,
        TextRuns {
            backgrounds: vec![ink(0..8, 0x445566)],
            ..Default::default()
        },
    )?;
    let selection = TextSelection { anchor: 7, head: 1 };
    editor.select(selection)?;
    editor.set_preedit("字", Some(TextSelection::caret(3)))?;
    let revision = editor.text_revision();
    let preview_selection = editor.display_selection();

    editor.set_runs(
        selection.range(),
        TextRuns {
            foregrounds: vec![ink(3..6, 0xff0000)],
            ..Default::default()
        },
    )?;
    assert_eq!(editor.selection(), selection);
    assert_eq!(editor.preedit().unwrap().text, "字");
    assert_eq!(editor.display_selection(), preview_selection);
    assert_eq!(editor.text_revision(), revision);
    let formatted = editor.runs().unwrap().clone();
    assert_eq!(formatted.foregrounds, [ink(4..7, 0xff0000)]);
    assert_eq!(
        formatted.backgrounds,
        [ink(0..1, 0x445566), ink(7..8, 0x445566)]
    );
    assert!(
        editor
            .set_runs(
                selection.range(),
                TextRuns {
                    foregrounds: vec![ink(1..3, 0x445566)],
                    ..Default::default()
                }
            )
            .is_err()
    );
    assert_eq!(editor.runs(), Some(&formatted));
    editor.set_runs(selection.range(), TextRuns::default())?;
    assert!(editor.runs().unwrap().foregrounds.is_empty());
    assert_eq!(editor.runs().unwrap().backgrounds, formatted.backgrounds);
    Ok(())
}

#[test]
fn painting_adjacent_selections_joins_highlights_and_clearing_splits_them() -> Result<()> {
    use solor::text::{InkRun, TextRuns};
    let ink = |range| InkRun {
        range,
        ink: solor::rgb(0x224466).into(),
    };
    let mut editor = TextInputState::new("A中文Z");
    editor.set_runs(
        ..,
        TextRuns {
            foregrounds: vec![ink(0..8)],
            backgrounds: vec![ink(0..1), ink(7..8)],
            ..Default::default()
        },
    )?;
    editor.select(TextSelection { anchor: 7, head: 1 })?;
    editor.format(1..7, |s| {
        s.background(solor::Ink::from(solor::rgb(0x224466)))
    })?;
    assert_eq!(editor.runs().unwrap().backgrounds, [ink(0..8)]);
    editor.format(1..7, |s| s.background(None))?;
    let runs = editor.runs().unwrap();
    assert_eq!(runs.backgrounds, [ink(0..1), ink(7..8)]);
    assert_eq!(runs.foregrounds, [ink(0..8)]);
    Ok(())
}

#[test]
fn selection_font_edits_preserve_other_overrides_and_inherited_gaps() -> Result<()> {
    use solor::px;
    use solor::text::{FontRun, InkRun, TextRuns, TextStyle};
    let mut editor = TextInputState::new("A中B文Z");
    let first = FontRun {
        range: 0..4,
        family: Some("Serif".into()),
        ..Default::default()
    };
    let last = FontRun {
        range: 5..9,
        metrics: Some(TextStyle {
            size: px(20.),
            line_height: px(30.),
        }),
        ..Default::default()
    };
    let original = TextRuns {
        fonts: vec![first.clone(), last.clone()],
        backgrounds: vec![InkRun {
            range: 0..9,
            ink: solor::rgb(0xffaa77).into(),
        }],
        ..Default::default()
    };
    editor.set_runs(.., original.clone())?;
    let selection = TextSelection { anchor: 8, head: 1 };
    editor.select(selection)?;
    let revision = editor.text_revision();
    editor.format(selection.range(), |s| s.font_weight(700))?;
    let weighted = |range, font: &FontRun| FontRun {
        range,
        weight: Some(700),
        ..font.clone()
    };
    let runs = editor.runs().unwrap();
    assert_eq!(
        runs.fonts,
        [
            FontRun {
                range: 0..1,
                ..first.clone()
            },
            weighted(1..4, &first),
            weighted(4..5, &FontRun::default()),
            weighted(5..8, &last),
            FontRun {
                range: 8..9,
                ..last.clone()
            }
        ]
    );
    assert_eq!(runs.backgrounds, original.backgrounds);
    let bold_runs = runs.clone();
    editor.format(..5, |s| s.italic())?;
    let fonts = &editor.runs().unwrap().fonts;
    assert_eq!(fonts.len(), bold_runs.fonts.len());
    for (run, original) in fonts.iter().zip(&bold_runs.fonts) {
        let mut expected = original.clone();
        if expected.range.end <= 5 {
            expected.style = Some(solor::style::FontStyle::Italic);
        }
        assert_eq!(run, &expected);
    }
    let italic_runs = editor.runs().unwrap().clone();
    let family = solor::FontFamily::from(solor::GenericFontFamily::Monospace);
    editor.format(4..8, |s| s.font_family(family.clone()))?;
    let mut expected = italic_runs.clone();
    for run in &mut expected.fonts {
        if (4..8).contains(&run.range.start) {
            run.family = Some(family.clone());
        }
    }
    assert_eq!(editor.runs(), Some(&expected));
    editor.format(4..8, |s| s.font_family(None))?;
    assert_eq!(editor.runs(), Some(&italic_runs));
    editor.format(..5, |s| s.font_style(None))?;
    assert_eq!(editor.runs(), Some(&bold_runs));
    editor.format(selection.range(), |s| s.font_weight(None))?;
    assert_eq!(editor.runs(), Some(&original));
    assert_eq!(editor.selection(), selection);
    assert_eq!(editor.text_revision(), revision);
    Ok(())
}

#[test]
fn document_format_is_atomic_and_preserves_shared_fragments() -> Result<()> {
    use solor::text::{StyledText, TextRuns};
    let mut document = StyledText::new("A中文", TextRuns::default())?;
    document.format(.., |s| s.font_weight(500))?;
    let snapshot = document.clone();
    let color = solor::Ink::from(solor::rgb(0x448866));
    document.format(1.., |s| {
        s.italic()
            .letter_spacing(solor::px(0.5))
            .foreground(color.clone())
    })?;
    let runs = document.runs().unwrap();
    assert_eq!(runs.fonts.len(), 2);
    assert_eq!(runs.fonts[1].range, 1..7);
    assert_eq!(runs.fonts[1].weight, Some(500));
    assert_eq!(runs.fonts[1].style, Some(solor::style::FontStyle::Italic));
    assert_eq!(runs.fonts[1].letter_spacing, Some(solor::px(0.5)));
    assert_eq!(runs.foregrounds[0].range, 1..7);
    assert_eq!(runs.foregrounds[0].ink, color);
    assert_eq!(snapshot.runs().unwrap().fonts.len(), 1);
    assert!(snapshot.runs().unwrap().foregrounds.is_empty());
    let valid = document.clone();
    assert!(document.format(2.., |s| s.font_weight(700)).is_err());
    assert!(
        document
            .format(.., |s| s.foreground(None).font_weight(1001))
            .is_err()
    );
    assert_eq!(document, valid);
    Ok(())
}

#[test]
fn styled_document_round_trips_during_composition() -> Result<()> {
    use solor::text::{StyledText, TextRuns};
    let mut document = StyledText::new("A中文Z", TextRuns::default())?;
    document.format(1..7, |s| s.font_weight(700))?;
    let mut editor = TextInputState::from(document.clone());
    assert_eq!(editor.selection(), TextSelection::caret(8));
    let selection = TextSelection { anchor: 4, head: 1 };
    editor.select(selection)?;
    editor.set_preedit("输入", None)?;

    let saved = editor.styled_text(..)?;
    assert_eq!(saved, document);
    let excerpt = editor.styled_text(4..)?;
    assert_eq!(excerpt.text(), "文Z");
    assert_eq!(excerpt.runs().unwrap().fonts[0].range, 0..3);
    assert_eq!(editor.selection(), selection);
    assert_eq!(editor.preedit().unwrap().text, "输入");

    editor.commit("B");
    assert_eq!(editor.text(), "AB文Z");
    assert_eq!(saved, document);
    assert_eq!(saved.runs().unwrap().fonts[0].range, 1..7);
    Ok(())
}

#[test]
fn typing_format_applies_to_preedit_and_restores_with_undo() -> Result<()> {
    let mut editor = TextInputState::new("");
    editor.set_history_enabled(true);
    editor.format(0..0, |s| s.font_weight(700))?;
    editor.set_preedit("拼", Some(TextSelection::caret(3)))?;
    assert_eq!(
        editor.display_styled_text().runs().unwrap().fonts[0].weight,
        Some(700)
    );
    assert_eq!(editor.text(), "");
    editor.cancel_preedit();
    editor.commit("中文");
    let bold = editor.styled_text(..)?;
    let selected = TextSelection { anchor: 6, head: 0 };
    editor.select(selected)?;
    editor.format(.., |s| s.italic())?;
    let italic = editor.styled_text(..)?;
    editor.backspace();
    assert!(editor.undo());
    assert_eq!(editor.styled_text(..)?, italic);
    assert_eq!(editor.selection(), selected);
    let revision = editor.text_revision();
    assert!(editor.undo());
    assert_eq!(editor.text_revision(), revision);
    assert_eq!(editor.styled_text(..)?, bold);
    assert!(editor.redo());
    assert_eq!(editor.styled_text(..)?, italic);
    assert!(editor.redo());
    assert_eq!(editor.text(), "");
    Ok(())
}
