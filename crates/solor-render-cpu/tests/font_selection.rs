//! Registration, family inheritance and retained glyphs across font faces.
use std::{io, path::Path, rc::Rc};

use anyhow::Result;
use solor::{
    Draw, Fonts, GenericFontFamily, Styled, Ui, component, div,
    layout::{Origin, Size},
    px,
    raster::{Clip, DeviceSize, RasterScale},
    rgb,
    style::WhiteSpace,
    text,
    text::{
        Glyph, Line, PlatformText, PlatformTextLayout, PlatformTextRaster, PlatformTextRequest,
        TextMaskSink, TextMaskSource,
    },
};
use solor_render_cpu::pixels::Surface;

fn fixture() -> &'static Path {
    Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../fixtures/fonts/NotoSansCJKsc-fixture.otf"
    ))
}

const SIZE: DeviceSize = DeviceSize {
    width: 160,
    height: 80,
};

#[test]
fn registered_file_provides_glyphs_after_ui_is_dropped() -> Result<()> {
    let mut fonts = Fonts::empty();
    assert!(fonts.add_font(vec![0; 32]).is_err());
    assert!(fonts.families().is_empty());
    assert!(fonts.set_default_family("unknown").is_err());
    let name = fonts.load_font(fixture())?;
    fonts.set_default_family(&name)?;
    let mut ui = Ui::with_fonts(fonts);
    ui.set_default_platform_text(Rc::new(TestPlatformText));
    let view = ui.mount(component(|_| text("A中")))?;
    ui.layout(view, SIZE.at_unit_scale())?;
    let frame = ui.record_frame(view)?;
    drop(ui);
    let [Draw::Text { paragraph, .. }] = frame.draws() else {
        panic!("expected one paragraph");
    };
    assert_eq!(paragraph.faces.len(), 1);
    assert_eq!(paragraph.faces[0].data(), std::fs::read(fixture())?);
    assert_eq!(paragraph.lines[0].glyphs.len(), 2);
    let image = Surface::draw_view(&frame, SIZE, RasterScale::ONE)?;
    assert!(image.rgba.as_chunks::<4>().0.iter().any(|p| p[0] < 200));
    Ok(())
}

#[test]
fn missing_glyph_placeholders_keep_supported_text_in_the_frame() -> Result<()> {
    let mut ui = Ui::with_font(std::fs::read(fixture())?)?;
    ui.use_missing_glyph_placeholders();
    let view = ui.mount(component(|_| text("A🦀B")))?;
    ui.layout(view, SIZE.at_unit_scale())?;
    let frame = ui.record_frame(view)?;
    let [Draw::Text { paragraph, .. }] = frame.draws() else {
        panic!("expected one paragraph");
    };
    let glyphs = &paragraph.lines[0].glyphs;
    assert_eq!(paragraph.text, "A🦀B");
    assert_eq!(glyphs.len(), 3);
    assert_ne!(glyphs[0].id, 0);
    assert_eq!(glyphs[1].id, 0);
    assert_ne!(glyphs[2].id, 0);
    Surface::draw_view(&frame, SIZE, RasterScale::ONE)?;
    Ok(())
}

struct TestPlatformText;

impl PlatformText for TestPlatformText {
    fn layout(
        &self,
        request: PlatformTextRequest<'_>,
    ) -> solor::layout::Result<PlatformTextLayout> {
        assert_eq!(request.text, "A B");
        Ok(PlatformTextLayout {
            lines: vec![Line {
                source_line: 0,
                source_start: 0,
                top: 0.0,
                baseline: 10.0,
                height: 18.0,
                width: 12.0,
                glyphs: vec![Glyph {
                    start: 2,
                    end: 3,
                    face: 0,
                    font_size: request.style.size,
                    id: 0,
                    rtl: false,
                    x: 6.0,
                    y: 0.0,
                    width: 6.0,
                    x_offset: 0.0,
                    y_offset: 0.0,
                }],
            }],
            raster: PlatformTextRaster::new(Self),
        })
    }
}

impl TextMaskSource for TestPlatformText {
    fn rasterize(
        &self,
        origin: Origin,
        scale: RasterScale,
        clip: Clip,
        sink: &mut TextMaskSink<'_>,
    ) -> io::Result<()> {
        let ink = scale.bounds(
            origin,
            Size {
                width: px(12.),
                height: px(8.),
            },
        );
        let ink = ink.intersect(clip);
        if !ink.empty() {
            let pixels = (ink.right - ink.left) * (ink.bottom - ink.top);
            sink(ink, &vec![255; pixels as usize])?;
        }
        Ok(())
    }
}

#[test]
fn platform_text_keeps_source_offsets_and_respects_cpu_clip_at_device_scale() -> Result<()> {
    let mut ui = Ui::new();
    ui.set_default_platform_text(Rc::new(TestPlatformText));
    let view = ui.mount(component(|_| {
        div().size(px(20.)).bg(rgb(0xffffff)).child(
            text("  A   B ")
                .w(px(8.))
                .white_space(WhiteSpace::Normal)
                .text_color(rgb(0x000000)),
        )
    }))?;
    ui.layout(
        view,
        Size {
            width: px(20.),
            height: px(20.),
        },
    )?;
    let frame = ui.record_frame(view)?;
    let paragraph = frame
        .draws()
        .iter()
        .find_map(|draw| match draw {
            Draw::Text { paragraph, .. } => Some(paragraph),
            _ => None,
        })
        .expect("platform paragraph");
    assert!(paragraph.faces.is_empty());
    let line = &paragraph.lines[0];
    let glyph = &line.glyphs[0];
    assert_eq!(
        &paragraph.text[line.source_start + glyph.start..line.source_start + glyph.end],
        "B"
    );
    let image = Surface::draw_view(
        &frame,
        DeviceSize {
            width: 40,
            height: 40,
        },
        RasterScale(2.),
    )?;
    let pixels = image.rgba.as_chunks::<4>().0;
    assert_eq!(pixels[40 + 15], [0, 0, 0, 255]);
    assert_eq!(pixels[40 + 16], [255, 255, 255, 255]);
    Ok(())
}

#[test]
#[ignore = "requires SOLOR_TEST_LATIN_FONT pointing to a Latin font without CJK glyphs"]
fn inherited_family_falls_back_and_a_child_can_override_it() -> Result<()> {
    let latin_bytes = std::fs::read(std::env::var("SOLOR_TEST_LATIN_FONT")?)?;
    let mut fonts = Fonts::empty();
    let latin = fonts.add_font(latin_bytes.clone())?;
    let cjk = fonts.load_font(fixture())?;
    fonts.set_default_family(&cjk)?;
    fonts.set_generic_font_family(GenericFontFamily::Serif, Some(cjk.clone()));
    let mut ui = Ui::with_fonts(fonts);
    let paragraph = ui.context().shape_text_runs(
        "AA",
        &Default::default(),
        &[text::FontRun {
            range: 1..2,
            family: Some(latin.clone().into()),
            ..Default::default()
        }],
        solor::layout::Query::Natural,
    )?;
    let pair = &paragraph.lines[0].glyphs;
    assert_eq!(
        paragraph.faces[pair[0].face].data(),
        std::fs::read(fixture())?
    );
    assert_eq!(paragraph.faces[pair[1].face].data(), latin_bytes);
    let root = ui.mount(component(move |_| {
        div()
            .font_family(latin)
            .font_fallbacks([GenericFontFamily::Serif.into()])
            .child(text("A中A"))
            .child(text("A").font_family(cjk))
    }))?;
    ui.layout(root, SIZE.at_unit_scale())?;
    let frame = ui.record_frame(root)?;
    let [
        Draw::Text {
            paragraph: mixed, ..
        },
        Draw::Text {
            paragraph: child, ..
        },
    ] = frame.draws()
    else {
        panic!("expected two paragraphs")
    };
    let glyphs = &mixed.lines[0].glyphs;
    assert_eq!(glyphs.len(), 3);
    assert_eq!(mixed.faces.len(), 2);
    assert_eq!(mixed.faces[glyphs[0].face].data(), latin_bytes);
    assert_eq!(glyphs[0].face, glyphs[2].face);
    assert_ne!(glyphs[0].face, glyphs[1].face);
    let fallback = &mixed.faces[glyphs[1].face];
    assert_eq!(fallback.data(), std::fs::read(fixture())?);
    assert_eq!(fallback.cache_key(), child.faces[0].cache_key());
    drop(ui);
    let image = Surface::draw_view(&frame, SIZE, RasterScale::ONE)?;
    for glyph in glyphs {
        let start = glyph.x.ceil() as usize;
        let end = (glyph.x + glyph.width).floor() as usize;
        assert!(
            image
                .rgba
                .as_chunks::<{ 4 * SIZE.width as usize }>()
                .0
                .iter()
                .take(24)
                .any(|row| row[4 * start..4 * end]
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|pixel| pixel[0] < 200))
        );
    }
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires Fontconfig sans-serif set to SOLOR_TEST_LATIN_FONT and the fixture family selected by the desktop"]
fn system_ui_restores_the_host_face_inside_an_application_font() -> Result<()> {
    let host = std::fs::read(std::env::var("SOLOR_TEST_LATIN_FONT")?)?;
    let mut ui = Ui::new();
    let view = ui.mount(component(|_| text("A")))?;
    ui.layout(view, SIZE.at_unit_scale())?;
    let frame = ui.record_frame(view)?;
    let [Draw::Text { paragraph, .. }] = frame.draws() else {
        panic!("expected the default system face");
    };
    assert_eq!(paragraph.faces[0].data(), host);

    let mut fonts = Fonts::system();
    let desktop = fonts.load_font(fixture())?;
    assert_eq!(
        solor_linux::system_ui_font().as_deref(),
        Some(desktop.as_str())
    );
    let app: solor::SharedString = fonts
        .families()
        .into_iter()
        .find(|name| *name != desktop.as_str())
        .expect("Latin family")
        .into();
    fonts.set_default_family(&app)?;
    fonts.set_generic_font_family(GenericFontFamily::SystemUi, Some(app.clone()));
    fonts.set_generic_font_family(GenericFontFamily::SystemUi, None);
    let mut ui = Ui::with_fonts(fonts);
    ui.set_system_font_provider(solor_linux::system_ui_font);
    let view = ui.mount(component(move |_| {
        div().child(text("A")).child(
            div()
                .font_family(GenericFontFamily::SansSerif)
                .child(text("A"))
                .child(
                    div()
                        .font_family(GenericFontFamily::SystemUi)
                        .child(text("A")),
                ),
        )
    }))?;
    ui.layout(view, SIZE.at_unit_scale())?;
    let frame = ui.record_frame(view)?;
    let [
        Draw::Text {
            paragraph: default, ..
        },
        Draw::Text {
            paragraph: inherited,
            ..
        },
        Draw::Text {
            paragraph: restored,
            ..
        },
    ] = frame.draws()
    else {
        panic!("expected all three labels");
    };
    assert_eq!(default.faces[0].data(), host);
    assert_eq!(default.faces[0].cache_key(), inherited.faces[0].cache_key());
    assert_eq!(restored.faces[0].data(), std::fs::read(fixture())?);
    Ok(())
}

#[test]
fn ui_uses_missing_glyph_placeholders_by_default_and_supports_strict_opt_in() -> Result<()> {
    let mut ui = Ui::with_font(std::fs::read(fixture())?)?;
    let view = ui.mount(component(|_| text("A🦀B")))?;
    ui.layout(view, SIZE.at_unit_scale())?;
    let frame = ui.record_frame(view)?;
    let [Draw::Text { paragraph, .. }] = frame.draws() else {
        panic!("expected one paragraph");
    };
    let glyphs = &paragraph.lines[0].glyphs;
    assert_eq!(glyphs.len(), 3);
    assert_ne!(glyphs[0].id, 0);
    assert_eq!(glyphs[1].id, 0);
    assert_ne!(glyphs[2].id, 0);
    Surface::draw_view(&frame, SIZE, RasterScale::ONE)?;

    let mut strict = Ui::with_font(std::fs::read(fixture())?)?;
    strict.reject_missing_glyphs();
    let strict_view = strict.mount(component(|_| text("A🦀B")))?;
    assert!(strict.layout(strict_view, SIZE.at_unit_scale()).is_err());
    Ok(())
}

#[test]
fn rasterizer_skips_glyphs_without_outline_or_bitmap_instead_of_failing_frame() -> Result<()> {
    use solor::raster::{Clip, RasterScale, glyphs::GlyphRasterizer};

    let mut ui = Ui::with_font(std::fs::read(fixture())?)?;
    let view = ui.mount(component(|_| text("A")))?;
    ui.layout(view, SIZE.at_unit_scale())?;
    let frame = ui.record_frame(view)?;
    let [Draw::Text { paragraph, .. }] = frame.draws() else {
        panic!("expected one paragraph");
    };
    let mut missing = paragraph.as_ref().clone();
    missing.lines[0].glyphs[0].id = u16::MAX;

    let mut rasterizer = GlyphRasterizer::default();
    let clip = Clip {
        left: 0,
        top: 0,
        right: 100,
        bottom: 100,
    };
    let mut visited = 0usize;
    rasterizer.visit(
        &missing,
        None,
        solor::layout::Origin {
            x: px(0.0),
            y: px(0.0),
        },
        RasterScale::ONE,
        clip,
        |_key, _pos, rasterize| {
            let mut mask = solor::raster::glyphs::GlyphMask::default();
            rasterize(&mut mask)?;
            assert_eq!(mask.placement.width, 0);
            assert_eq!(mask.placement.height, 0);
            visited += 1;
            Ok(())
        },
    )?;
    assert_eq!(visited, 1);
    Ok(())
}

#[test]
fn run_metrics_rasterize_at_the_shaped_size() -> Result<()> {
    use solor::{
        layout::Query,
        style::Typography,
        text::{FontRun, TextStyle},
    };
    let mut ui = Ui::with_font(std::fs::read(fixture())?)?;
    let large = Typography {
        size: px(32.),
        line_height: px(48.),
        ..Typography::default()
    };
    let reference = ui.context().shape_text("Ag", &large, Query::Natural)?;
    let run = FontRun {
        range: 0..2,
        metrics: Some(TextStyle {
            size: large.size,
            line_height: large.line_height,
        }),
        ..Default::default()
    };
    let mixed =
        ui.context()
            .shape_text_runs("Ag", &Typography::default(), &[run], Query::Natural)?;
    let mut images = Vec::new();
    for paragraph in [reference, mixed] {
        let view = ui.mount(component(move |_| {
            div().w_full().h_full().paint(move |cx| {
                cx.draw_paragraph(paragraph.clone(), SIZE.at_unit_scale(), rgb(0x143a91));
                Ok(())
            })
        }))?;
        ui.layout(view, SIZE.at_unit_scale())?;
        images.push(Surface::draw_view(&ui.record_frame(view)?, SIZE, RasterScale::ONE)?.rgba);
    }
    assert!(
        images[0]
            .as_chunks::<4>()
            .0
            .windows(2)
            .any(|p| p[0] != p[1])
    );
    assert_eq!(images[0], images[1]);
    Ok(())
}
