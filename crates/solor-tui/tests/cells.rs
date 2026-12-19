//! Cell coordinates shared by application-owned viewports and terminal layout.
use solor::{Styled, Ui, component, div, style::WhiteSpace, text};
use solor_tui::{CellMetrics, CellViewport, GraphicsProtocol, Tui};

#[test]
fn editor_hit_testing_and_clipping_preserve_whole_graphemes() {
    let metrics = CellMetrics::new(8);
    let line = "e\u{301}\t文X界";
    assert_eq!(metrics.width(line), 13);
    assert_eq!(metrics.column_at(line, 1), None);
    assert_eq!(metrics.column_at(line, 5), None);
    assert_eq!(metrics.column_at(line, line.len()), Some(13));
    let mut viewport = CellViewport::new(6, 4);
    viewport.reveal(11, 100_000);
    assert_eq!(viewport.visible_rows(100_001), 99_997..100_001);
    assert_eq!(metrics.clip(line, viewport.visible_columns()), "  文X ");
    let (col, row) = viewport.to_document(3, 2).unwrap();
    let byte = metrics.byte_at(line, col);
    assert_eq!(&line[byte..], "文X界");
    assert_eq!(
        viewport.to_screen(metrics.column_at(line, byte).unwrap(), row),
        Some((2, 2))
    );
    assert_eq!(metrics.byte_at(line, 7), "e\u{301}".len());
    assert_eq!(metrics.clip(line, 9..13), " X界");
    assert_eq!(viewport.to_screen(5, row), None);
}

#[test]
fn configured_tabs_align_deferred_and_selectable_rows() -> anyhow::Result<()> {
    let metrics = CellMetrics::new(8);
    let mut view = Tui::default()
        .cell_metrics(metrics)
        .graphics(GraphicsProtocol::None)
        .mount(
            Ui::new(),
            component(|_| {
                div()
                    .flex_col()
                    .child(text("a\tb\nc\td").white_space(WhiteSpace::Pre))
                    .child(text("x\ty").selectable(true).white_space(WhiteSpace::Pre))
            }),
        )?;
    let mut bytes = Vec::new();
    view.draw(&mut bytes, 12, 4)?;
    let output = String::from_utf8(bytes)?;
    for line in ["a\tb", "c\td", "x\ty"] {
        assert!(
            output.contains(metrics.clip(line, 0..12).as_ref()),
            "{output:?}"
        );
    }
    Ok(())
}

#[test]
fn indexed_scrolling_matches_unindexed_graphemes_and_tab_stops() {
    let metrics = CellMetrics::new(7);
    let mixed = "a中\te\u{301}\u{1f469}\u{200d}\u{1f4bb}x".repeat(100);
    for text in [&mixed, &"ascii ".repeat(300)] {
        let line = metrics.index(text.as_str());
        assert_eq!(line.width(), metrics.width(text));
        for byte in (0..text.len()).step_by(11).chain([text.len(), usize::MAX]) {
            assert_eq!(line.column_at(byte), metrics.column_at(text, byte));
        }
        for left in (0..line.width() + 2).step_by(13) {
            assert_eq!(line.byte_at(left), metrics.byte_at(text, left));
            assert_eq!(
                line.clip(left..left + 43),
                metrics.clip(text, left..left + 43)
            );
        }
    }
}
