use super::{BrowserFont, measure, set_property};
use solor::{
    layout::{LayoutError, Result},
    style::{TextAlign, TextOverflow, WhiteSpace},
    text::{Glyph, Line, PlatformTextRequest},
};
use std::borrow::Cow;
use unicode_bidi::{BidiInfo, Direction, Level, get_base_direction};
use unicode_linebreak::linebreaks;
use unicode_segmentation::UnicodeSegmentation;
use wasm_bindgen::JsCast;
use web_sys::{CanvasRenderingContext2d, Document, HtmlElement};

pub(super) struct PositionedLine {
    pub text: String,
    pub x: f32,
    pub baseline: f32,
    pub rtl: bool,
    pub word_spacing: f32,
    pub ink: [f64; 4],
}

pub(super) struct LineLayout<'a> {
    document: &'a Document,
    context: &'a CanvasRenderingContext2d,
    font: &'a BrowserFont,
    request: PlatformTextRequest<'a>,
    justify: bool,
}

impl<'a> LineLayout<'a> {
    pub fn new(
        document: &'a Document,
        context: &'a CanvasRenderingContext2d,
        font: &'a BrowserFont,
        request: PlatformTextRequest<'a>,
        word_spacing: bool,
    ) -> Self {
        Self {
            document,
            context,
            font,
            justify: word_spacing && request.alignment == TextAlign::Justify,
            request,
        }
    }

    pub fn measure(self) -> Result<(Vec<Line>, Vec<PositionedLine>)> {
        let style = self.request.style;
        let line_height = style.line_height.get();
        let font_metrics = measure(self.context, "Mg")?;
        let ascent = font_metrics.font_bounding_box_ascent() as f32;
        let descent = font_metrics.font_bounding_box_descent() as f32;
        let baseline = ascent + (line_height - ascent - descent) / 2.0;
        let width = self.request.width.map(|width| f64::from(width.get()));
        let wrap = matches!(
            self.request.white_space,
            WhiteSpace::Normal | WhiteSpace::PreWrap
        );
        let limit = self
            .request
            .line_clamp
            .map_or(usize::MAX, |limit| limit.get());
        let mut lines = Vec::new();
        let mut paint = Vec::new();
        let mut source_start = 0;
        let mut logical_lines = self.request.text.split_inclusive(['\n', '\r']).peekable();
        let mut source_line = 0;
        let mut trailing_line = self.request.text.is_empty();
        let probe = if self.request.editable {
            Some(Probe::new(self.document, self.font)?)
        } else {
            None
        };

        while lines.len() < limit {
            let segment = match logical_lines.next() {
                Some(segment) => segment,
                None if trailing_line => "",
                None => break,
            };
            let logical = segment.strip_suffix(['\n', '\r']).unwrap_or(segment);
            let ending = &segment[logical.len()..];
            let paired_ending = if ending == "\r" && logical_lines.peek() == Some(&"\n") {
                logical_lines.next();
                1
            } else {
                0
            };
            trailing_line = !ending.is_empty() && logical_lines.peek().is_none();
            let rtl = get_base_direction(logical) == Direction::Rtl;
            set_property(self.context, "direction", if rtl { "rtl" } else { "ltr" });
            let wrap_width = width.filter(|_| wrap);
            let (boundaries, legal) = if wrap_width.is_some() {
                (
                    boundaries(logical),
                    linebreaks(logical).map(|(offset, _)| offset).collect(),
                )
            } else {
                (vec![0, logical.len()], Vec::new())
            };
            let mut start = 0;
            loop {
                let rest = boundaries.len() - 1 - start;
                let start_byte = boundaries[start];
                let mut end = boundaries.len() - 1;
                if let Some(width) = wrap_width
                    && rest > 0
                {
                    let count = fitting(rest, |count| {
                        self.width(&logical[start_byte..boundaries[start + count]])
                            .map(|advance| advance <= width)
                    })?
                    .max(1);
                    end = start + count;
                    if end < boundaries.len() - 1 {
                        let limit = legal.partition_point(|&offset| offset <= boundaries[end]);
                        if let Some(&offset) = legal[..limit].last()
                            && offset > start_byte
                            && let Ok(index) = boundaries.binary_search(&offset)
                        {
                            end = index;
                        }
                    }
                }
                let more = end < boundaries.len() - 1;
                let mut shown = &logical[start_byte..boundaries[end]];
                if more && self.request.white_space == WhiteSpace::Normal {
                    shown = shown.trim_end_matches(' ');
                }
                let clamped = lines.len() + 1 == limit
                    && (more || trailing_line || logical_lines.peek().is_some());
                let display = self.display(shown, width, wrap, clamped)?;
                let mut metrics = measure(self.context, &display.text)?;
                let natural = metrics.width().max(0.0);
                let word_spacing = match (self.justify && more && !clamped, width) {
                    (true, Some(width)) if width > natural => {
                        let spaces = display.text.bytes().filter(|&byte| byte == b' ').count();
                        if spaces == 0 {
                            0.0
                        } else {
                            ((width - natural) / spaces as f64) as f32
                        }
                    }
                    _ => 0.0,
                };
                if word_spacing != 0.0 {
                    set_property(self.context, "wordSpacing", &format!("{word_spacing}px"));
                    metrics = measure(self.context, &display.text)?;
                }
                let advance = metrics.width().max(0.0) as f32;
                let extra = width.map_or(0.0, |width| (width as f32 - advance).max(0.0));
                let x = match self.request.alignment {
                    TextAlign::Center => extra / 2.0,
                    TextAlign::Right => extra,
                    TextAlign::Start | TextAlign::Justify if rtl => extra,
                    TextAlign::End if !rtl => extra,
                    _ => 0.0,
                };
                let top = lines.len() as f32 * line_height;
                let glyphs = if let Some(probe) = &probe {
                    probe.geometry(&display, x, rtl, word_spacing, self.request.style.size)?
                } else if display.text.is_empty() {
                    Vec::new()
                } else {
                    vec![cluster(
                        0,
                        shown.len(),
                        x,
                        advance,
                        rtl,
                        self.request.style.size,
                    )]
                };
                lines.push(Line {
                    source_line,
                    source_start: source_start + start_byte,
                    top,
                    baseline: top + baseline,
                    height: line_height,
                    width: advance,
                    glyphs,
                });
                paint.push(PositionedLine {
                    text: display.text.into_owned(),
                    x,
                    baseline: top + baseline,
                    rtl,
                    word_spacing,
                    ink: [
                        -metrics.actual_bounding_box_left(),
                        -metrics.actual_bounding_box_ascent(),
                        metrics.actual_bounding_box_right(),
                        metrics.actual_bounding_box_descent(),
                    ],
                });
                if word_spacing != 0.0 {
                    set_property(self.context, "wordSpacing", "0px");
                }
                if !more || lines.len() == limit {
                    break;
                }
                start = end;
                if self.request.white_space == WhiteSpace::Normal {
                    while start + 1 < boundaries.len()
                        && &logical[boundaries[start]..boundaries[start + 1]] == " "
                    {
                        start += 1;
                    }
                }
            }
            source_start += segment.len() + paired_ending;
            source_line += 1;
        }
        Ok((lines, paint))
    }

    fn width(&self, text: &str) -> Result<f64> {
        Ok(measure(self.context, text)?.width().max(0.0))
    }

    fn display<'s>(
        &self,
        source: &'s str,
        width: Option<f64>,
        wrap: bool,
        clamped: bool,
    ) -> Result<Display<'s>> {
        let overflow = self.request.overflow;
        let force_ellipsis = clamped && overflow == TextOverflow::Ellipsis;
        let fits = |candidate: &str| {
            width
                .map(|width| self.width(candidate).map(|advance| advance <= width))
                .unwrap_or(Ok(true))
        };
        if !force_ellipsis && (wrap || overflow == TextOverflow::Clip || fits(source)?) {
            return Ok(Display {
                text: Cow::Borrowed(source),
                elision: None,
            });
        }
        let boundaries = boundaries(source);
        let total = boundaries.len() - 1;
        let ends = |count: usize| match overflow {
            TextOverflow::EllipsisStart => (0, boundaries[total - count]),
            TextOverflow::EllipsisMiddle => {
                (boundaries[count.div_ceil(2)], boundaries[total - count / 2])
            }
            _ => (boundaries[count], source.len()),
        };
        let candidate = |count| {
            let (prefix, suffix) = ends(count);
            [&source[..prefix], "…", &source[suffix..]].concat()
        };
        let count = fitting(total, |count| fits(&candidate(count)))?;
        Ok(Display {
            text: Cow::Owned(candidate(count)),
            elision: Some(ends(count)),
        })
    }
}

struct Display<'a> {
    text: Cow<'a, str>,
    elision: Option<(usize, usize)>,
}

impl Display<'_> {
    fn source(&self, start: usize, end: usize) -> (usize, usize) {
        let Some((prefix, suffix)) = self.elision else {
            return (start, end);
        };
        if start == prefix {
            return (prefix, prefix);
        }
        if start > prefix {
            let marker_end = prefix + '…'.len_utf8();
            return (suffix + start - marker_end, suffix + end - marker_end);
        }
        (start, end)
    }
}

fn boundaries(text: &str) -> Vec<usize> {
    text.grapheme_indices(true)
        .map(|(start, _)| start)
        .chain(std::iter::once(text.len()))
        .collect()
}

// Probe progressively to avoid repeatedly shaping an entire long remaining line.
fn fitting(maximum: usize, mut fits: impl FnMut(usize) -> Result<bool>) -> Result<usize> {
    if maximum == 0 {
        return Ok(0);
    }
    let mut low = 0;
    let mut high = 1;
    while fits(high)? {
        if high == maximum {
            return Ok(high);
        }
        low = high;
        high = (high * 2).min(maximum);
    }
    while high - low > 1 {
        let middle = low + (high - low) / 2;
        if fits(middle)? {
            low = middle;
        } else {
            high = middle;
        }
    }
    Ok(low)
}

fn cluster(
    start: usize,
    end: usize,
    x: f32,
    width: f32,
    rtl: bool,
    font_size: solor::Pixels,
) -> Glyph {
    Glyph {
        start,
        end,
        vertical_align: Default::default(),
        face: 0,
        font_size,
        id: 0,
        x,
        y: 0.0,
        width,
        rtl,
        x_offset: 0.0,
        y_offset: 0.0,
    }
}

struct Probe(HtmlElement);

impl Probe {
    fn new(document: &Document, font: &BrowserFont) -> Result<Self> {
        let dom_error = |_| LayoutError::Node("browser caret layout failed");
        let node: HtmlElement = document
            .create_element("span")
            .map_err(dom_error)?
            .dyn_into()
            .map_err(|_| LayoutError::Node("browser caret element unavailable"))?;
        node.set_attribute("style", "all: initial; position: fixed; left: 0; top: 0; display: inline-block; width: max-content; white-space: pre; visibility: hidden; pointer-events: none;")
            .map_err(dom_error)?;
        node.set_attribute("aria-hidden", "true")
            .map_err(dom_error)?;
        let style = node.style();
        style.set_property("font", &font.css).map_err(dom_error)?;
        style
            .set_property("letter-spacing", &format!("{}px", font.letter_spacing))
            .map_err(dom_error)?;
        style
            .set_property("font-kerning", font.kerning)
            .map_err(dom_error)?;
        if let Some(language) = &font.language {
            node.set_lang(language);
        }
        document
            .body()
            .ok_or(LayoutError::Node("browser document has no body"))?
            .append_child(&node)
            .map_err(dom_error)?;
        Ok(Self(node))
    }

    fn geometry(
        &self,
        display: &Display<'_>,
        x: f32,
        rtl: bool,
        word_spacing: f32,
        font_size: solor::Pixels,
    ) -> Result<Vec<Glyph>> {
        let dom_error = |_| LayoutError::Node("browser caret layout failed");
        if display.text.is_empty() {
            return Ok(Vec::new());
        }
        self.0.set_dir(if rtl { "rtl" } else { "ltr" });
        self.0
            .style()
            .set_property("word-spacing", &format!("{word_spacing}px"))
            .map_err(dom_error)?;
        let displayed = if display.text.contains(['\t', '\x0c']) {
            Cow::Owned(display.text.replace(['\t', '\x0c'], " "))
        } else {
            Cow::Borrowed(display.text.as_ref())
        };
        self.0.set_text_content(Some(&displayed));
        let node = self
            .0
            .first_child()
            .ok_or(LayoutError::Node("browser caret text unavailable"))?;
        let range = self
            .0
            .owner_document()
            .ok_or(LayoutError::Node("browser caret document unavailable"))?
            .create_range()
            .map_err(dom_error)?;
        let origin = self.0.get_bounding_client_rect().left();
        let direction = if rtl { Level::rtl() } else { Level::ltr() };
        let bidi = BidiInfo::new(display.text.as_ref(), Some(direction));
        let mut glyphs = Vec::new();
        let mut utf16 = 0;
        for (byte, grapheme) in display.text.grapheme_indices(true) {
            let next = utf16 + grapheme.encode_utf16().count() as u32;
            range.set_start(&node, utf16).map_err(dom_error)?;
            range.set_end(&node, next).map_err(dom_error)?;
            let rect = range.get_bounding_client_rect();
            let (start, end) = display.source(byte, byte + grapheme.len());
            glyphs.push(cluster(
                start,
                end,
                x + (rect.left() - origin) as f32,
                rect.width() as f32,
                bidi.levels[byte].is_rtl(),
                font_size,
            ));
            utf16 = next;
        }
        Ok(glyphs)
    }
}

impl Drop for Probe {
    fn drop(&mut self) {
        self.0.remove();
    }
}
