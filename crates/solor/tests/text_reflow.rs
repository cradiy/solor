//! Width-dependent line layout over retained text shaping.
use solor::{
    layout::Query,
    px,
    text::{Engine, Text, TextStyle},
};

#[test]
fn width_probes_match_fresh_paragraphs_after_source_and_metrics_change() -> anyhow::Result<()> {
    let font = include_bytes!("../../../fixtures/fonts/NotoSansCJKsc-fixture.otf");
    let engine = Engine::from_font(font.to_vec())?;
    let reference = Engine::from_font(font.to_vec())?;
    let mut text = Text::new(engine.clone(), "", TextStyle::default(), true)?;
    for (generation, (content, size)) in [
        ("Audio settings and output device.\n".repeat(6), 12.0),
        ("Output device and audio settings.\n".repeat(8), 12.0),
        ("Output device and audio settings.\n".repeat(8), 16.0),
    ]
    .into_iter()
    .enumerate()
    {
        let style = TextStyle {
            size: px(size),
            line_height: px(24.0),
        };
        text.set_content(content.clone())?;
        text.set_style(style)?;
        let fresh = Text::new(reference.clone(), content, style, false)?;
        for query in [
            Query::AtMost(px(93.0)),
            Query::AtMost(px(137.0)),
            Query::Exact(px(126.7)),
            Query::Natural,
        ] {
            let actual = text.resolve(query)?;
            let expected = fresh.resolve(query)?;
            assert_eq!(actual.metrics(query), expected.metrics(query));
            assert_eq!(actual.lines, expected.lines);
        }
        assert_eq!(engine.borrow().counts.shapes, generation + 1);
    }
    Ok(())
}

#[test]
fn short_text_in_a_wide_container_keeps_its_intrinsic_line_metrics() -> anyhow::Result<()> {
    let font = include_bytes!("../../../fixtures/fonts/NotoSansCJKsc-fixture.otf");
    let text = Text::new(
        Engine::from_font(font.to_vec())?,
        "Title",
        TextStyle::default(),
        false,
    )?;
    let natural = text.resolve(Query::Natural)?;
    let width = px(2_000_000.0);
    for query in [Query::Exact(width), Query::AtMost(width)] {
        let paragraph = text.resolve(query)?;
        assert_eq!(paragraph.lines, natural.lines);
        assert_eq!(paragraph.metrics(query), natural.metrics(query));
    }
    Ok(())
}

#[test]
fn font_runs_wrap_with_shared_caret_and_highlight_geometry() -> anyhow::Result<()> {
    use solor::{Ui, layout::Origin, text::FontRun};
    let mut ui = Ui::with_font(
        include_bytes!("../../../fixtures/fonts/NotoSansCJKsc-fixture.otf").to_vec(),
    )?;
    let content = "A\r\n中文 B";
    let large = FontRun {
        range: 3..9,
        metrics: Some(TextStyle {
            size: px(32.),
            line_height: px(48.),
        }),
        family: Some("Noto Sans CJK SC".into()),
        letter_spacing: Some(px(3.)),
        ..Default::default()
    };
    let layout = ui.context().shape_text_runs(
        content,
        &Default::default(),
        &[large],
        Query::Exact(px(45.)),
    )?;
    let mut bounds = Vec::new();
    layout.visit_range_bounds(3..9, layout.content, |at, size| bounds.push((at, size)));
    assert_eq!(bounds.len(), 2);
    for ((at, size), byte) in bounds.into_iter().zip([3, 6]) {
        assert_eq!(
            layout.closest_caret(Origin {
                x: at.x + px(1.),
                y: at.y
            }),
            Some(byte)
        );
        assert_eq!(size.width, px(35.));
        assert!(size.height >= px(48.));
        assert_eq!(
            layout.closest_caret(Origin {
                x: at.x + px(1.),
                y: at.y + size.height * 0.5
            }),
            Some(byte)
        );
    }
    for line in &layout.lines {
        for glyph in line.glyphs.iter() {
            let large = (3..9).contains(&(line.source_start + glyph.start));
            assert_eq!(glyph.font_size, px(if large { 32. } else { 16. }));
        }
    }
    Ok(())
}

#[test]
fn local_caret_bounds_follow_wrapped_and_empty_lines() -> anyhow::Result<()> {
    let mut ui = solor::Ui::with_font(
        include_bytes!("../../../fixtures/fonts/NotoSansCJKsc-fixture.otf").to_vec(),
    )?;
    let paragraph =
        ui.context()
            .shape_text("中中\n\nA", &Default::default(), Query::Exact(px(17.)))?;
    for (index, offset) in [0, 3, 7, 8].into_iter().enumerate() {
        let caret = paragraph.caret_bounds(offset, px(1.5)).unwrap();
        let line = &paragraph.lines[index];
        assert_eq!(caret.origin.y, px(line.top));
        assert_eq!(caret.size.height, px(line.height));
        assert_eq!(caret.size.width, px(1.5));
        assert_eq!(paragraph.closest_caret(caret.origin), Some(offset));
    }
    let end = paragraph.caret_bounds(9, px(1.)).unwrap();
    assert_eq!(paragraph.closest_caret(end.origin), Some(9));
    assert!(paragraph.caret_bounds(1, px(1.)).is_none());
    Ok(())
}

#[test]
fn small_run_aligns_its_glyphs_selection_and_caret_on_each_row() -> anyhow::Result<()> {
    use solor::text::{FontRun, VerticalAlign};
    let mut ui = solor::Ui::with_font(
        include_bytes!("../../../fixtures/fonts/NotoSansCJKsc-fixture.otf").to_vec(),
    )?;
    let large = FontRun {
        range: 0..3,
        metrics: Some(TextStyle {
            size: px(32.),
            line_height: px(48.),
        }),
        ..Default::default()
    };
    let mut positions = Vec::new();
    for vertical_align in [
        VerticalAlign::Top,
        VerticalAlign::Center,
        VerticalAlign::Bottom,
    ] {
        let small = FontRun {
            range: 3..7,
            vertical_align,
            ..Default::default()
        };
        let paragraph = ui.context().shape_text_runs(
            "中A中",
            &Default::default(),
            &[large.clone(), small],
            Query::Exact(px(48.)),
        )?;
        assert_eq!(paragraph.lines.len(), 2);
        let line = &paragraph.lines[0];
        let glyph = line.glyphs.iter().find(|g| g.start == 3).unwrap();
        assert_eq!(glyph.vertical_align, vertical_align);
        let caret = paragraph.caret_bounds(3, px(1.)).unwrap();
        let mut spans = Vec::new();
        paragraph.visit_range_bounds(3..4, paragraph.content, |at, size| spans.push((at, size)));
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].0, caret.origin);
        assert!((spans[0].1.height.get() - caret.size.height.get()).abs() < 0.001);
        assert_eq!(paragraph.closest_caret(caret.origin), Some(3));
        positions.push((
            glyph.y,
            caret.origin.y.get(),
            paragraph.lines[1].glyphs[0].y,
        ));
    }
    for pair in positions.windows(2) {
        let delta = pair[1].0 - pair[0].0;
        assert!(delta > 0.);
        assert!((pair[1].1 - pair[0].1 - delta).abs() < 0.001);
        assert_eq!(pair[0].2, pair[1].2);
    }
    Ok(())
}
