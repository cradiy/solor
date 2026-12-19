//! Host font fallback and registered faces in the same view.
use anyhow::Result;
use solor::{
    Draw, FontFamily, Fonts, GenericFontFamily, Styled, Ui, component, div,
    layout::{Origin, Size},
    px,
    raster::{Clip, RasterScale},
    text::{
        Line, PlatformText, PlatformTextLayout, PlatformTextRaster, PlatformTextRequest,
        TextMaskSink, TextMaskSource,
    },
};
use std::{cell::RefCell, io, rc::Rc};

const FONT: &[u8] = include_bytes!("../../../fixtures/fonts/NotoSansCJKsc-fixture.otf");

#[derive(Clone, Default)]
struct HostText(Rc<RefCell<Vec<HostRequest>>>);

#[derive(PartialEq, Debug)]
struct HostRequest {
    text: String,
    family: Option<FontFamily>,
    fallbacks: Vec<FontFamily>,
}

impl PlatformText for HostText {
    fn layout(
        &self,
        request: PlatformTextRequest<'_>,
    ) -> solor::layout::Result<PlatformTextLayout> {
        self.0.borrow_mut().push(HostRequest {
            text: request.text.into(),
            family: request.family.cloned(),
            fallbacks: request.fallbacks.to_vec(),
        });
        Ok(PlatformTextLayout {
            lines: vec![Line {
                source_line: 0,
                source_start: 0,
                top: 0.0,
                baseline: 12.0,
                height: 16.0,
                width: 45.0,
                glyphs: Default::default(),
            }],
            raster: PlatformTextRaster::new(HostMask),
        })
    }
}

struct HostMask;

impl TextMaskSource for HostMask {
    fn rasterize(
        &self,
        _: Origin,
        _: RasterScale,
        _: Clip,
        _: &mut TextMaskSink<'_>,
    ) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn default_text_uses_the_host_alongside_registered_and_mapped_families() -> Result<()> {
    let mut fonts = Fonts::system();
    let registered = fonts.add_font(FONT.to_vec())?;
    fonts.set_generic_font_family(GenericFontFamily::Monospace, Some(registered.clone()));
    fonts.set_generic_font_family(GenericFontFamily::Serif, Some("Host Serif".into()));
    let host_text = HostText::default();
    let mut ui = Ui::with_fonts(fonts);
    ui.set_default_platform_text(Rc::new(host_text.clone()));
    let view = ui.mount(component(move |_| {
        div()
            .child(solor::text("Host default"))
            .child(
                solor::text("Host selected")
                    .font_family(GenericFontFamily::Serif)
                    .font_fallbacks([GenericFontFamily::SansSerif.into()]),
            )
            .child(solor::text("Registered").font_family(registered.clone()))
            .child(solor::text("Mapped").font_family(GenericFontFamily::Monospace))
    }))?;
    ui.layout(view, test_size())?;
    let frame = ui.record_frame(view)?;
    let mut bundled = Vec::new();
    for draw in frame.draws() {
        if let Draw::Text { paragraph, .. } = draw
            && paragraph.platform_raster.is_none()
        {
            assert!(!paragraph.faces.is_empty());
            bundled.push(paragraph.text.as_str());
        }
    }
    assert_eq!(bundled, ["Registered", "Mapped"]);
    let requests = host_text.0.borrow();
    assert!(requests.contains(&HostRequest {
        text: "Host default".into(),
        family: None,
        fallbacks: Vec::new(),
    }));
    assert!(requests.contains(&HostRequest {
        text: "Host selected".into(),
        family: Some("Host Serif".into()),
        fallbacks: vec![GenericFontFamily::SansSerif.into()],
    }));
    assert!(
        requests
            .iter()
            .all(|request| request.text.starts_with("Host "))
    );
    Ok(())
}

#[test]
fn an_isolated_collection_keeps_all_text_in_the_byte_backed_shaper() -> Result<()> {
    let mut ui = Ui::with_font(FONT.to_vec())?;
    let host_text = HostText::default();
    ui.set_default_platform_text(Rc::new(host_text.clone()));
    let view = ui.mount(component(|_| solor::text("Isolated")))?;
    ui.layout(view, test_size())?;
    let frame = ui.record_frame(view)?;
    let [Draw::Text { paragraph, .. }] = frame.draws() else {
        panic!("expected one text draw");
    };
    assert!(paragraph.platform_raster.is_none());
    assert!(!paragraph.faces.is_empty());
    assert!(host_text.0.borrow().is_empty());
    Ok(())
}

fn test_size() -> Size {
    Size {
        width: px(180.0),
        height: px(100.0),
    }
}
