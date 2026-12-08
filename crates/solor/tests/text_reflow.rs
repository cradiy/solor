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
        for glyph in &line.glyphs {
            let large = (3..9).contains(&(line.source_start + glyph.start));
            assert_eq!(glyph.font_size, px(if large { 32. } else { 16. }));
        }
    }
    Ok(())
}
