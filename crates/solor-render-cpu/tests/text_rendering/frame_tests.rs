use solor::{px, text::TextStyle};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

use crate::frame::{Fault, Mode, Presentation, STYLE};
use crate::layout::{LayoutError, Size};

const SIZE: Size = Size {
    width: px(160.0),
    height: px(200.0),
};

#[test]
fn same_size_text_change_publishes_new_glyphs_while_parent_is_skipped() {
    let mut view = Presentation::new(2, "中文", true);
    let old = view.update(SIZE, crate::frame::INCREMENTAL).unwrap().frame;
    view.set_content(0, "文字").unwrap();
    let update = view.update(SIZE, crate::frame::INCREMENTAL).unwrap();
    assert!(update.published);
    assert_eq!(update.skipped_parent, cfg!(feature = "layout-audit"));
    assert_eq!(update.resolved, 1);
    assert!(Rc::ptr_eq(&old.geometry, &update.frame.geometry));
    assert_eq!(old.draws[0].node, update.frame.draws[0].node);
    assert_eq!(old.draws[0].paragraph.text, "中文");
    assert_eq!(update.frame.draws[0].paragraph.text, "文字");
    assert_ne!(
        old.draws[0].paragraph.lines[0].glyphs[0].id,
        update.frame.draws[0].paragraph.lines[0].glyphs[0].id
    );
    assert!(Rc::ptr_eq(
        &old.draws[1].paragraph,
        &update.frame.draws[1].paragraph
    ));
    let clean = view.update(SIZE, crate::frame::INCREMENTAL).unwrap();
    assert!(!clean.published);
    assert!(Rc::ptr_eq(&clean.frame, &update.frame));
}

#[test]
fn color_only_update_does_not_execute_layout_or_text_resolution() {
    let mut view = Presentation::new(2, "中文", true);
    let old = view.update(SIZE, Mode::Normal).unwrap().frame;
    let counts = view.layout_counts();
    let shapes = view.shape_count();
    view.set_color(1, [80, 40, 20, 128]).unwrap();
    let update = view.update(SIZE, Mode::Normal).unwrap();
    assert!(update.published);
    assert_eq!(update.resolved, 0);
    assert_eq!(view.layout_counts(), counts);
    assert_eq!(view.shape_count(), shapes);
    assert!(Rc::ptr_eq(&update.frame.geometry, &old.geometry));
    assert_eq!(old.draws[1].color, [20, 30, 40, 255].into());
    assert_eq!(update.frame.draws[1].color, [80, 40, 20, 128].into());
    assert!(Rc::ptr_eq(
        &old.draws[1].paragraph,
        &update.frame.draws[1].paragraph
    ));
    view.set_color(1, [80, 40, 20, 128]).unwrap();
    assert!(!view.update(SIZE, Mode::Normal).unwrap().published);
}

#[test]
fn subtree_motion_updates_absolute_origin_and_retains_immutable_paragraph() {
    let mut view = Presentation::new(2, "中文", true);
    let old = view.update(SIZE, crate::frame::INCREMENTAL).unwrap().frame;
    let shapes = view.shape_count();
    assert_eq!(old.draws[1].origin.x, px(2.0));
    assert_eq!(old.draws[1].origin.y, px(29.0));
    view.set_shift(1, 9).unwrap();
    let update = view.update(SIZE, crate::frame::INCREMENTAL).unwrap();
    assert_eq!(update.skipped_parent, cfg!(feature = "layout-audit"));
    assert_eq!(update.resolved, 0);
    assert_eq!(view.shape_count(), shapes);
    assert_eq!(update.frame.draws[1].origin.x, px(11.0));
    assert_eq!(update.frame.draws[1].origin.y, px(29.0));
    assert_eq!(old.draws[1].origin.x, px(2.0));
    assert!(Rc::ptr_eq(
        &old.draws[1].paragraph,
        &update.frame.draws[1].paragraph
    ));
    assert!(
        update
            .frame
            .same_content(&view.update(SIZE, Mode::Forced).unwrap().frame)
    );
}

#[test]
fn preparation_failure_preserves_entire_frame_and_retries_after_layout_succeeded() {
    for fault in [
        Fault::Error(0),
        Fault::Panic(0),
        Fault::Error(1),
        Fault::Panic(1),
    ] {
        let mut view = Presentation::new(2, "中文", true);
        let old = view.update(SIZE, crate::frame::INCREMENTAL).unwrap().frame;
        view.set_content(0, "文字").unwrap();
        view.set_shift(1, 7).unwrap();
        view.set_color(1, [255, 0, 0, 255]).unwrap();
        view.fault = Some(fault);
        let result = catch_unwind(AssertUnwindSafe(|| {
            view.update(SIZE, crate::frame::INCREMENTAL)
        }));
        match fault {
            Fault::Error(_) => assert!(matches!(
                result.unwrap(),
                Err(LayoutError::Node("injected"))
            )),
            Fault::Panic(_) => assert!(result.is_err()),
        }
        assert!(Rc::ptr_eq(&old, &view.current().unwrap()));
        assert_eq!(old.draws[0].paragraph.text, "中文");
        assert_eq!(old.draws[1].origin.x, px(2.0));
        assert_eq!(old.draws[1].color, [20, 30, 40, 255].into());
        let counts = view.layout_counts();
        view.fault = None;
        let retry = view.update(SIZE, crate::frame::INCREMENTAL).unwrap();
        assert_eq!(view.layout_counts(), counts);
        assert_eq!(retry.frame.revision, old.revision + 1);
        assert_eq!(retry.frame.draws[0].paragraph.text, "文字");
        assert_eq!(retry.frame.draws[1].origin.x, px(9.0));
        assert_eq!(retry.frame.draws[1].color, [255, 0, 0, 255].into());
        assert_eq!(old.draws[0].paragraph.text, "中文");
        assert!(
            retry
                .frame
                .same_content(&view.update(SIZE, Mode::Forced).unwrap().frame)
        );
    }
}

#[test]
fn missing_glyph_keeps_the_old_frame_even_after_another_input_changed() {
    let mut view = Presentation::new(2, "中文", true);
    let old = view.update(SIZE, Mode::Normal).unwrap().frame;
    view.set_color(0, [255, 0, 0, 255]).unwrap();
    view.set_content(1, "🦀").unwrap();
    assert!(matches!(
        view.update(SIZE, Mode::Normal),
        Err(LayoutError::Node("glyph unavailable"))
    ));
    assert!(Rc::ptr_eq(&old, &view.current().unwrap()));
    view.set_content(1, "文字").unwrap();
    let new = view.update(SIZE, Mode::Normal).unwrap().frame;
    assert_eq!(new.draws[0].color, [255, 0, 0, 255].into());
    assert_eq!(new.draws[1].paragraph.text, "文字");
}

#[test]
fn resize_failure_keeps_old_allocation_and_owned_frames_outlive_caches_and_scene() {
    let mut view = Presentation::new(1, "Hello 世界！中文排版文字换行与基线", true);
    let old = view.update(SIZE, Mode::Normal).unwrap().frame;
    let old_weak = Rc::downgrade(&old.draws[0].paragraph);
    let narrow = Size {
        width: px(50.0),
        height: px(200.0),
    };
    view.fault = Some(Fault::Error(0));
    assert!(matches!(
        view.update(narrow, Mode::Normal),
        Err(LayoutError::Node("injected"))
    ));
    assert!(Rc::ptr_eq(&old, &view.current().unwrap()));
    view.fault = None;
    let new = view.update(narrow, Mode::Normal).unwrap().frame;
    assert_ne!(new.draws[0].allocated.width, old.draws[0].allocated.width);
    assert!(new.draws[0].paragraph.lines.len() > old.draws[0].paragraph.lines.len());
    view.release_caches();
    assert!(old_weak.upgrade().is_some());
    let weak = Rc::downgrade(&new.draws[0].paragraph);
    drop(view);
    assert!(!new.draws[0].paragraph.faces.is_empty());
    assert!(weak.upgrade().is_some());
    drop(old);
    assert!(old_weak.upgrade().is_none());
    drop(new);
    assert!(weak.upgrade().is_none());
}

#[test]
fn mixed_updates_match_fresh_paragraphs_and_complete_frame_rebuilding() {
    verify_mode(Mode::Normal);
    #[cfg(feature = "layout-audit")]
    verify_mode(Mode::Pruned);
}

#[test]
fn first_preparation_failure_has_no_frame_and_can_publish_on_retry() {
    let mut view = Presentation::new(1, "中文", true);
    view.fault = Some(Fault::Error(0));
    assert!(matches!(
        view.update(SIZE, Mode::Normal),
        Err(LayoutError::Node("injected"))
    ));
    assert!(view.current().is_none());
    let counts = view.layout_counts();
    view.fault = None;
    let retry = view.update(SIZE, Mode::Normal).unwrap();
    assert_eq!(view.layout_counts(), counts);
    assert_eq!(retry.frame.revision, 1);
    assert_eq!(retry.frame.draws[0].paragraph.text, "中文");
}

const SAMPLE: &str = "Solor 中文排版，文字换行与基线。Hello 世界！Rust GUI 123";

fn change(view: &mut Presentation, rows: usize, kind: usize, step: usize) -> Size {
    let index = step % rows;
    match kind {
        0 => view
            .set_color(index, [(step % 251) as u8, 40, 80, 255])
            .unwrap(),
        1 => view
            .set_content(index, &format!("{SAMPLE} {}", step % 10))
            .unwrap(),
        2 => view.set_shift(index, (step % 17) as u32).unwrap(),
        3 => view
            .set_style(
                index,
                if (step / rows).is_multiple_of(2) {
                    TextStyle {
                        size: solor::px(18.0),
                        line_height: solor::px(28.0),
                    }
                } else {
                    STYLE
                },
            )
            .unwrap(),
        _ => {}
    }
    Size {
        width: if kind == 4 && step.is_multiple_of(2) {
            px(160.0)
        } else {
            px(240.0)
        },
        height: px(50_000.0),
    }
}

fn verify_mode(mode: Mode) {
    let mut incremental = Presentation::new(8, SAMPLE, true);
    let mut reference = Presentation::new(8, SAMPLE, false);
    for step in 0..96 {
        let kind = (step / 3) % 5;
        let size = change(&mut incremental, 8, kind, step);
        change(&mut reference, 8, kind, step);
        let actual = incremental.update(size, mode).unwrap();
        let expected = reference.update(size, Mode::Forced).unwrap();
        assert!(
            actual.frame.same_content(&expected.frame),
            "frame at step {step}"
        );
        if step % 13 == 0 {
            incremental.release_caches();
        }
    }
}
