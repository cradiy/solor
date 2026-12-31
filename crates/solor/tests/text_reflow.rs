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

#[test]
fn text_shaper_shares_fonts_and_bounded_cache_across_ui_context_and_paint() -> anyhow::Result<()> {
    use solor::{
        Draw, Styled, TextShaper, Ui, component, div,
        layout::Size,
        rgb,
        style::Typography,
        text::{FontRun, Paragraph},
    };
    use std::{cell::RefCell, rc::Rc};

    let mut ui = Ui::with_font(
        include_bytes!("../../../fixtures/fonts/NotoSansCJKsc-fixture.otf").to_vec(),
    )?;
    let ui_shaper = ui.text_shaper();

    // Auto-layout step warms the shared cache with Query::AtMost.
    let typo_a = Typography {
        color: rgb(0x112233).into(),
        ..Default::default()
    };
    let measured = ui_shaper.measure_text("Auto layout label", &typo_a, Query::AtMost(px(120.)))?;
    assert!(measured.size.width > px(0.));
    assert!(measured.size.height > px(0.));
    assert_eq!(ui_shaper.cache_usage().0, 1);

    // Changing only non-shaping color and querying Exact at the same width hits the exact Rc.
    let typo_b = Typography {
        color: rgb(0xff0000).into(),
        ..Default::default()
    };
    let from_ui = ui_shaper.shape_text("Auto layout label", &typo_b, Query::Exact(px(120.)))?;
    assert_eq!(ui_shaper.cache_usage().0, 1);

    let cx_shaper_slot: Rc<RefCell<Option<TextShaper>>> = Rc::default();
    let paint_shaper_slot: Rc<RefCell<Option<TextShaper>>> = Rc::default();
    let paint_para_slot: Rc<RefCell<Option<Rc<Paragraph>>>> = Rc::default();
    let paint_rich_slot: Rc<RefCell<Option<Rc<Paragraph>>>> = Rc::default();

    let cx_slot = Rc::clone(&cx_shaper_slot);
    let p_shaper_slot = Rc::clone(&paint_shaper_slot);
    let p_para_slot = Rc::clone(&paint_para_slot);
    let p_rich_slot = Rc::clone(&paint_rich_slot);
    let run = FontRun {
        range: 0..4,
        metrics: Some(TextStyle {
            size: px(24.),
            line_height: px(32.),
        }),
        ..Default::default()
    };
    let run_for_paint = run.clone();

    let view = ui.mount(component(move |cx| {
        *cx_slot.borrow_mut() = Some(cx.text_shaper());
        div().w(px(120.)).h(px(60.)).paint(move |paint_cx| {
            *p_shaper_slot.borrow_mut() = Some(paint_cx.text_shaper());
            let paragraph = paint_cx.shape_text(
                "Auto layout label",
                &Typography::default(),
                Query::Exact(paint_cx.size.width),
            )?;
            *p_para_slot.borrow_mut() = Some(Rc::clone(&paragraph));
            paint_cx.draw_paragraph(paragraph, paint_cx.size, rgb(0x222222));

            let rich = paint_cx.shape_text_runs(
                "Auto layout label",
                &Typography::default(),
                std::slice::from_ref(&run_for_paint),
                Query::Natural,
            )?;
            *p_rich_slot.borrow_mut() = Some(rich);
            Ok(())
        })
    }))?;

    ui.layout(
        view,
        Size {
            width: px(120.),
            height: px(60.),
        },
    )?;
    let frame = ui.record_frame(view)?;
    assert!(frame.draws().iter().any(|d| matches!(d, Draw::Text { .. })));

    let cx_shaper = cx_shaper_slot.borrow().clone().expect("context shaper");
    let paint_shaper = paint_shaper_slot.borrow().clone().expect("paint shaper");
    let paint_para = paint_para_slot.borrow().clone().expect("painted paragraph");
    let paint_rich = paint_rich_slot.borrow().clone().expect("rich paragraph");

    assert!(ui_shaper.shares_fonts_with(&cx_shaper));
    assert!(ui_shaper.shares_fonts_with(&paint_shaper));
    // Canvas paint reused the exact cached Rc<Paragraph> warmed during auto-layout.
    assert!(Rc::ptr_eq(&from_ui, &paint_para));
    // Rich text with FontRun gets a distinct cached entry and hits on subsequent Context lookup.
    assert!(!Rc::ptr_eq(&from_ui, &paint_rich));
    let rich_from_cx = ui.context().shape_text_runs(
        "Auto layout label",
        &Typography::default(),
        &[run],
        Query::Natural,
    )?;
    assert!(Rc::ptr_eq(&paint_rich, &rich_from_cx));
    assert_eq!(ui_shaper.cache_usage().0, 2);

    // Policy changes invalidate cached paragraphs immediately.
    ui.reject_missing_glyphs();
    assert_eq!(ui_shaper.cache_usage().0, 0);

    // Bounded LRU keeps cache size capped even across many distinct strings.
    let default_typo = Typography::default();
    for i in 0..600usize {
        ui_shaper.shape_text(format!("label-{i}"), &default_typo, Query::Natural)?;
    }
    let (entries, bytes) = ui_shaper.cache_usage();
    assert!(entries <= 512, "expected <= 512 entries, got {entries}");
    assert!(bytes <= 4 * 1024 * 1024);

    ui_shaper.clear_cache();
    assert_eq!(ui_shaper.cache_usage(), (0, 0));
    Ok(())
}

#[test]
fn styled_text_layout_with_and_from_geometry_reuse_cache_and_draw_decorations() -> anyhow::Result<()>
{
    use solor::{
        Draw, Fill, Ink, Styled, Ui, component, div,
        layout::Size,
        rgb,
        style::Typography,
        text::{StyledParagraph, StyledText, TextRuns},
    };
    use std::rc::Rc;

    let mut ui = Ui::with_font(
        include_bytes!("../../../fixtures/fonts/NotoSansCJKsc-fixture.otf").to_vec(),
    )?;
    let shaper = ui.text_shaper();

    let mut styled = StyledText::new("Canvas Underline", TextRuns::default())?;
    let underline_color = rgb(0x11aa44);
    let strike_color = rgb(0xcc3322);
    styled.format(0..6, |s| s.underline(Ink::from(underline_color)))?;
    styled.format(7..16, |s| s.strikethrough(Ink::from(strike_color)))?;

    let typo = Typography::default();
    // 1) TextShaper::shape_styled_text and StyledText::layout_with share the exact cached Paragraph.
    let via_layout_with = styled.layout_with(&shaper, &typo, Query::Natural)?;
    let via_shaper = shaper.shape_styled_text(&styled, &typo, Query::Natural)?;
    assert!(std::ptr::eq(
        via_layout_with.paragraph(),
        via_shaper.paragraph()
    ));

    // 2) StyledParagraph::from_geometry pairs an existing Paragraph and rejects mismatched text.
    let raw_para = shaper.shape_text("Canvas Underline", &typo, Query::Natural)?;
    let from_geom =
        StyledParagraph::from_geometry(Rc::clone(&raw_para), &styled).expect("matching geometry");
    assert!(std::ptr::eq(from_geom.paragraph(), raw_para.as_ref()));

    let mismatched = StyledText::new("Other", TextRuns::default())?;
    assert!(StyledParagraph::from_geometry(raw_para, &mismatched).is_none());

    // 3) PaintContext::shape_styled_text + StyledParagraph::paint emits underline & strikethrough fills.
    let styled_for_paint = styled.clone();
    let view = ui.mount(component(move |_| {
        div().w(px(200.)).h(px(40.)).paint(move |paint_cx| {
            let shaped = paint_cx.shape_styled_text(
                &styled_for_paint,
                &Typography::default(),
                Query::Exact(paint_cx.size.width),
            )?;
            shaped.paint(paint_cx, paint_cx.size, rgb(0x222222))
        })
    }))?;
    ui.layout(
        view,
        Size {
            width: px(200.),
            height: px(40.),
        },
    )?;
    let frame = ui.record_frame(view)?;
    assert!(frame.draws().iter().any(|d| matches!(
        d,
        Draw::Fill { fill, .. } if *fill == Fill::Solid(underline_color)
    )));
    assert!(frame.draws().iter().any(|d| matches!(
        d,
        Draw::Fill { fill, .. } if *fill == Fill::Solid(strike_color)
    )));
    assert!(frame.draws().iter().any(|d| matches!(d, Draw::Text { .. })));
    Ok(())
}

#[test]
fn text_shaper_font_families_returns_sorted_loaded_families() -> anyhow::Result<()> {
    use solor::{SharedString, Ui};

    let ui = Ui::with_font(
        include_bytes!("../../../fixtures/fonts/NotoSansCJKsc-fixture.otf").to_vec(),
    )?;
    let families = ui.text_shaper().font_families();
    assert_eq!(families, vec![SharedString::from("Noto Sans CJK SC")]);
    Ok(())
}

#[test]
fn default_uis_share_system_engine_while_keeping_custom_and_strict_uis_isolated()
-> anyhow::Result<()> {
    use solor::{Ui, layout::Query, style::Typography};

    let mut first = Ui::new();
    let mut second = Ui::new();
    let custom = Ui::with_font(
        include_bytes!("../../../fixtures/fonts/NotoSansCJKsc-fixture.otf").to_vec(),
    )?;

    assert!(
        first
            .text_shaper()
            .shares_engine_with(&second.text_shaper())
    );
    assert!(!first.text_shaper().shares_fonts_with(&second.text_shaper()));
    assert!(
        !first
            .text_shaper()
            .shares_engine_with(&custom.text_shaper())
    );

    let typo = Typography::default();
    first
        .text_shaper()
        .shape_text("Window A", &typo, Query::Natural)?;
    second
        .text_shaper()
        .shape_text("Window B", &typo, Query::Natural)?;
    assert_eq!(first.text_shaper().cache_usage().0, 1);
    assert_eq!(second.text_shaper().cache_usage().0, 1);

    first.trim_hidden_caches();
    assert_eq!(first.text_shaper().cache_usage(), (0, 0));
    assert_eq!(second.text_shaper().cache_usage().0, 1);

    // Changing missing-glyph policy on one default UI decouples it without mutating peers.
    second.reject_missing_glyphs();
    assert!(
        !first
            .text_shaper()
            .shares_engine_with(&second.text_shaper())
    );
    assert_eq!(second.text_shaper().cache_usage(), (0, 0));
    Ok(())
}

#[cfg(feature = "glyph-raster")]
#[test]
fn glyph_rasterizer_clear_cache_resets_outlines_and_rebuilds_identically() -> anyhow::Result<()> {
    use solor::{
        Ui,
        layout::{Origin, Query},
        raster::{
            Clip, RasterScale,
            glyphs::{GlyphMask, GlyphRasterizer},
        },
        style::Typography,
    };

    let ui = Ui::with_font(
        include_bytes!("../../../fixtures/fonts/NotoSansCJKsc-fixture.otf").to_vec(),
    )?;
    let paragraph = ui
        .text_shaper()
        .shape_text("中", &Typography::default(), Query::Natural)?;
    let bounds = Clip {
        left: 0,
        top: 0,
        right: 128,
        bottom: 128,
    };
    let mut rasterizer = GlyphRasterizer::with_outline_cache(64 * 1024);
    let mut first_pixels = Vec::new();
    let mut mask = GlyphMask::default();
    rasterizer.visit(
        &paragraph,
        None,
        Origin::default(),
        RasterScale::ONE,
        bounds,
        |_, _, render| {
            render(&mut mask)?;
            first_pixels.extend_from_slice(&mask.data);
            Ok(())
        },
    )?;
    assert!(!first_pixels.is_empty());
    assert!(rasterizer.outline_cache_usage().0 > 0);

    rasterizer.clear_cache();
    assert_eq!(rasterizer.outline_cache_usage(), (0, 0));

    let mut second_pixels = Vec::new();
    rasterizer.visit(
        &paragraph,
        None,
        Origin::default(),
        RasterScale::ONE,
        bounds,
        |_, _, render| {
            render(&mut mask)?;
            second_pixels.extend_from_slice(&mask.data);
            Ok(())
        },
    )?;
    assert_eq!(first_pixels, second_pixels);
    assert!(rasterizer.outline_cache_usage().0 > 0);
    Ok(())
}

#[test]
fn word_break_break_all_fills_first_line_before_wrapping_url() -> anyhow::Result<()> {
    use solor::{Draw, Styled, Ui, component, div, layout::Size, style::WordBreak};

    let mut ui = Ui::with_font(
        include_bytes!("../../../fixtures/fonts/NotoSansCJKsc-fixture.otf").to_vec(),
    )?;
    let url = "https://api.example.com/v1/app/0123456789abcdef0123456789abcdef";
    let mode = ui.context().signal(WordBreak::Normal);
    let view = ui.mount(component(move |_| {
        div().w(px(360.0)).child(
            solor::text(url)
                .w_full()
                .text_size(px(14.0))
                .word_break(mode),
        )
    }))?;
    let viewport = Size {
        width: px(360.0),
        height: px(120.0),
    };

    let lines_for = |ui: &mut Ui| -> anyhow::Result<Vec<(f32, usize, usize)>> {
        ui.flush()?;
        ui.layout(view, viewport)?;
        let frame = ui.record_frame(view)?;
        let paragraph = frame
            .draws()
            .iter()
            .find_map(|d| match d {
                Draw::Text { paragraph, .. } => Some(paragraph),
                _ => None,
            })
            .expect("paragraph draw");
        Ok(paragraph
            .lines
            .iter()
            .map(|line| {
                let start = line
                    .glyphs
                    .first()
                    .map_or(0, |g| line.source_start + g.start);
                let end = line
                    .glyphs
                    .last()
                    .map_or(start, |g| line.source_start + g.end);
                (line.width, start, end)
            })
            .collect())
    };

    let normal_lines = lines_for(&mut ui)?;
    assert_eq!(normal_lines.len(), 2);
    // WordOrGlyph wraps at a '/' boundary before the long hex token.
    let normal_first = &url[normal_lines[0].1..normal_lines[0].2];
    assert!(
        normal_first.ends_with('/'),
        "expected WordBreak::Normal to wrap at a '/' boundary, got {normal_first:?}"
    );

    ui.context().set(mode, WordBreak::BreakAll)?;
    let break_all_lines = lines_for(&mut ui)?;
    assert_eq!(break_all_lines.len(), 2);
    // BreakAll continues filling the first line into the hex token before wrapping.
    let break_all_first = &url[break_all_lines[0].1..break_all_lines[0].2];
    assert!(
        break_all_lines[0].2 > normal_lines[0].2 && !break_all_first.ends_with('/'),
        "expected BreakAll first line to include token prefix: {break_all_first:?} vs {normal_first:?}"
    );
    assert!(break_all_lines[0].0 > normal_lines[0].0 + 40.0);
    assert_eq!(break_all_lines[1].2, url.len());
    Ok(())
}
