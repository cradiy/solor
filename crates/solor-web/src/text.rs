mod lines;
mod raster;

use super::BrowserResult;
use js_sys::Reflect;
use lines::{LineLayout, PositionedLine};
use solor::{
    layout::{LayoutError, Result},
    style::FontStyle,
    text::{
        FontFamily, FontRun, GenericFontFamily, PlatformText, PlatformTextLayout,
        PlatformTextRaster, PlatformTextRequest,
    },
};
use std::{cell::Cell, fmt::Write, rc::Rc};
use wasm_bindgen::{JsError, JsValue};
use web_sys::{CanvasRenderingContext2d, Document, HtmlCanvasElement, TextMetrics};

pub(super) struct BrowserText {
    canvas: Rc<raster::TextCanvas>,
    document: Document,
    language: Option<String>,
    default_family: String,
    next_layout: Cell<u64>,
    letter_spacing: bool,
    word_spacing: bool,
}

impl BrowserText {
    pub(super) fn new(canvas: &HtmlCanvasElement) -> BrowserResult<Self> {
        let document = canvas
            .owner_document()
            .ok_or_else(|| JsError::new("canvas has no document"))?;
        let language = canvas
            .closest("[lang]")?
            .and_then(|element| element.get_attribute("lang"));
        let default_family = document
            .default_view()
            .and_then(|window| window.get_computed_style(canvas).ok().flatten())
            .and_then(|style| style.get_property_value("font-family").ok())
            .filter(|family| !family.is_empty())
            .unwrap_or_else(|| "sans-serif".into());
        let canvas = Rc::new(raster::TextCanvas::new(&document)?);
        Ok(Self {
            letter_spacing: has_property(&canvas.context, "letterSpacing"),
            word_spacing: has_property(&canvas.context, "wordSpacing"),
            canvas,
            document,
            language,
            default_family,
            next_layout: Cell::new(0),
        })
    }
}

impl PlatformText for BrowserText {
    fn layout(&self, request: PlatformTextRequest<'_>) -> Result<PlatformTextLayout> {
        let mut fonts = Vec::with_capacity(1 + request.runs.len());
        fonts.push(BrowserFont::new(
            &request,
            &self.default_family,
            self.letter_spacing,
            self.language.clone(),
        ));
        for run in request.runs {
            fonts.push(BrowserFont::for_run(
                &request,
                run,
                &self.default_family,
                self.letter_spacing,
                self.language.clone(),
            ));
        }
        fonts[0].apply(&self.canvas.context, false, 0.0);
        let layout = LineLayout::new(
            &self.document,
            &self.canvas.context,
            &fonts,
            request,
            self.word_spacing,
        );
        let (lines, positioned) = layout.measure()?;
        let id = self.next_layout.get();
        self.next_layout.set(
            id.checked_add(1)
                .ok_or(LayoutError::Node("browser text identities exhausted"))?,
        );
        Ok(PlatformTextLayout {
            lines,
            raster: PlatformTextRaster::new(raster::ParagraphRaster {
                canvas: self.canvas.clone(),
                fonts,
                lines: positioned,
                id,
            }),
        })
    }
}

#[derive(Clone)]
struct BrowserFont {
    css: String,
    letter_spacing: f32,
    kerning: &'static str,
    language: Option<String>,
}

impl BrowserFont {
    fn new(
        request: &PlatformTextRequest<'_>,
        default_family: &str,
        letter_spacing: bool,
        language: Option<String>,
    ) -> Self {
        Self::build(
            request.slant,
            request.weight,
            request.style.size.get(),
            request.family,
            request.fallbacks,
            request.features,
            request.letter_spacing.get(),
            default_family,
            letter_spacing,
            language,
        )
    }

    fn for_run(
        request: &PlatformTextRequest<'_>,
        run: &FontRun,
        default_family: &str,
        letter_spacing: bool,
        language: Option<String>,
    ) -> Self {
        Self::build(
            run.style.unwrap_or(request.slant),
            run.weight.unwrap_or(request.weight),
            run.metrics.unwrap_or(request.style).size.get(),
            run.family.as_ref().or(request.family),
            request.fallbacks,
            request.features,
            run.letter_spacing.unwrap_or(request.letter_spacing).get(),
            default_family,
            letter_spacing,
            language,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn build(
        slant: FontStyle,
        weight: u16,
        size: f32,
        family: Option<&FontFamily>,
        fallbacks: &[FontFamily],
        features: &[solor::style::FontFeature],
        letter_spacing_px: f32,
        default_family: &str,
        letter_spacing: bool,
        language: Option<String>,
    ) -> Self {
        let slant = match slant {
            FontStyle::Normal => "normal",
            FontStyle::Italic => "italic",
            FontStyle::Oblique => "oblique",
        };
        let weight = weight.clamp(1, 1000);
        let mut css = format!("{slant} {weight} {size}px ");
        if let Some(family) = family {
            write_family(&mut css, family);
        } else {
            css.push_str(default_family);
        }
        for family in fallbacks {
            css.push_str(", ");
            write_family(&mut css, family);
        }
        let kerning = features
            .iter()
            .find(|feature| feature.tag == *b"kern")
            .map_or(
                "auto",
                |feature| if feature.value == 0 { "none" } else { "normal" },
            );
        Self {
            css,
            letter_spacing: if letter_spacing {
                letter_spacing_px
            } else {
                0.0
            },
            kerning,
            language,
        }
    }

    fn apply(&self, context: &CanvasRenderingContext2d, rtl: bool, word_spacing: f32) {
        context.set_font(&self.css);
        context.set_text_align("left");
        context.set_text_baseline("alphabetic");
        set_property(context, "direction", if rtl { "rtl" } else { "ltr" });
        set_property(context, "fontKerning", self.kerning);
        set_property(
            context,
            "letterSpacing",
            &format!("{}px", self.letter_spacing),
        );
        set_property(context, "wordSpacing", &format!("{word_spacing}px"));
        if let Some(language) = &self.language {
            set_property(context, "lang", language);
        }
    }
}

fn write_family(css: &mut String, family: &FontFamily) {
    match family {
        FontFamily::Generic(family) => css.push_str(match family {
            GenericFontFamily::SystemUi => "system-ui",
            GenericFontFamily::Serif => "serif",
            GenericFontFamily::SansSerif => "sans-serif",
            GenericFontFamily::Monospace => "monospace",
            GenericFontFamily::Cursive => "cursive",
            GenericFontFamily::Fantasy => "fantasy",
        }),
        FontFamily::Named(name) => write_named_family(css, name),
    }
}

pub(super) fn write_named_family(css: &mut String, name: &str) {
    css.push('"');
    for ch in name.chars() {
        if ch.is_control() || matches!(ch, '"' | '\\') {
            let _ = write!(css, "\\{:x} ", u32::from(ch));
        } else {
            css.push(ch);
        }
    }
    css.push('"');
}

fn has_property(context: &CanvasRenderingContext2d, key: &str) -> bool {
    Reflect::has(context.as_ref(), &JsValue::from_str(key)).unwrap_or(false)
}

fn set_property(context: &CanvasRenderingContext2d, key: &str, value: &str) {
    let _ = Reflect::set(
        context.as_ref(),
        &JsValue::from_str(key),
        &JsValue::from_str(value),
    );
}

fn measure(context: &CanvasRenderingContext2d, text: &str) -> Result<TextMetrics> {
    context
        .measure_text(text)
        .map_err(|_| LayoutError::Node("browser text measurement failed"))
}
