//! Cell coordinates shared by application-owned viewports and terminal layout.
use solor::{Styled, Ui, component, div, style::WhiteSpace, text};
use solor_tui::{CellMetrics, CellViewport, GraphicsProtocol, Tui};

#[test]
fn wide_ambiguous_cells_align_indexed_text_and_ellipsis() -> anyhow::Result<()> {
    let metrics = CellMetrics::default()
        .wide_ambiguous(true)
        .width_override(|cluster| (cluster == "·").then_some(1));
    let line = metrics.index("·★defgh");
    assert_eq!(line.column_at("·★".len()), Some(3));
    assert_eq!(line.byte_at(2), "·".len());
    assert_eq!(line.clip(2..5), " de");

    let mut view = Tui::default().cell_metrics(metrics).mount(
        Ui::new(),
        component(|_| {
            text("·★defgh")
                .w(solor_tui::cols(5))
                .whitespace_nowrap()
                .text_ellipsis()
        }),
    )?;
    let frame = view.draw_cells(5, 1)?;
    let row = frame.rows().next().unwrap();
    assert_eq!(row.iter().map(|c| c.text()).collect::<String>(), "·★…");
    assert!(row[2].is_continuation() && row[4].is_continuation());
    Ok(())
}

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
fn horizontal_scroll_keeps_the_cursor_and_selection_aligned() {
    let metrics = CellMetrics::default();
    let prefix = "a".repeat(1024);
    let emoji = "\u{1f469}\u{200d}\u{1f4bb}";
    let line = metrics.index(format!("{prefix}A\t中e\u{301}{emoji}!"));
    let cursor = line.text().find(emoji).unwrap();
    let column = line.column_at(cursor).unwrap();
    let mut viewport = CellViewport::new(7, 3);
    viewport.reveal_span(column..column + 2, 9);
    assert_eq!(viewport.to_screen(column, 9), Some((5, 2)));
    let clipped = line.clip_mapped(viewport.visible_columns());
    assert_eq!(clipped.text(), format!("  中e\u{301}{emoji}"));
    assert_eq!(clipped.map_range(0..prefix.len() + 1), None);
    assert_eq!(
        clipped.map_range(prefix.len()..prefix.len() + 2),
        Some(0..2)
    );
    let selected = clipped.map_range(prefix.len() + 2..cursor).unwrap();
    assert_eq!(&clipped.text()[selected], "中e\u{301}");
    let selected = clipped.map_range(cursor..line.text().len()).unwrap();
    assert_eq!(&clipped.text()[selected], emoji);
}

#[test]
fn clipped_wide_glyphs_own_their_visible_padding() {
    let clipped = CellMetrics::default().clip_mapped("中a文", 1..4);
    assert_eq!(clipped.text(), " a ");
    assert_eq!(clipped.map_range(0..3), Some(0..1));
    assert_eq!(clipped.map_range(3..4), Some(1..2));
    assert_eq!(clipped.map_range(4..7), Some(2..3));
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

#[test]
fn tui_word_break_all_fills_full_row_before_wrapping() -> anyhow::Result<()> {
    let url = "app/abcdef1234";
    let mut view = Tui::default().mount(
        Ui::new(),
        component(move |_| {
            div()
                .flex()
                .flex_col()
                .w(solor_tui::cols(10))
                .child(text(url))
                .child(text(url).break_all())
        }),
    )?;
    let frame = view.draw_cells(10, 4)?;
    let rows: Vec<String> = frame
        .rows()
        .map(|row| {
            row.iter()
                .map(|c| c.text())
                .collect::<String>()
                .trim_end()
                .to_owned()
        })
        .collect();
    // Default WordBreak::Normal breaks after "app/".
    assert_eq!(rows[0], "app/");
    assert_eq!(rows[1], "abcdef1234");
    // WordBreak::BreakAll fills all 10 columns before wrapping.
    assert_eq!(rows[2], "app/abcdef");
    assert_eq!(rows[3], "1234");
    Ok(())
}
