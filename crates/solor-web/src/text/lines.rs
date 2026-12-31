use super::{BrowserFont, measure, set_property};
use solor::{
    layout::{LayoutError, Result},
    style::{TextAlign, TextOverflow, WhiteSpace, WordBreak},
    text::{FontRun, Glyph, Line, PlatformTextRequest, VerticalAlign},
};
use std::{borrow::Cow, cell::Cell};
use unicode_bidi::{BidiInfo, Direction, Level, get_base_direction};
use unicode_linebreak::linebreaks;
use unicode_segmentation::UnicodeSegmentation;
use wasm_bindgen::JsCast;
use web_sys::{CanvasRenderingContext2d, Document, HtmlElement};

pub(super) struct PositionedRun {
    pub text: String,
    pub font_index: usize,
    pub x_offset: f32,
    pub y_offset: f32,
}

pub(super) struct PositionedLine {
    pub text: String,
    pub runs: Vec<PositionedRun>,
    pub x: f32,
    pub baseline: f32,
    pub rtl: bool,
    pub word_spacing: f32,
    pub ink: [f64; 4],
}

pub(super) struct LineLayout<'a> {
    document: &'a Document,
    context: &'a CanvasRenderingContext2d,
    fonts: &'a [BrowserFont],
    current_font: Cell<usize>,
    request: PlatformTextRequest<'a>,
    justify: bool,
}

impl<'a> LineLayout<'a> {
    pub fn new(
        document: &'a Document,
        context: &'a CanvasRenderingContext2d,
        fonts: &'a [BrowserFont],
        request: PlatformTextRequest<'a>,
        word_spacing: bool,
    ) -> Self {
        Self {
            document,
            context,
            fonts,
            current_font: Cell::new(0),
            justify: word_spacing && request.alignment == TextAlign::Justify,
            request,
        }
    }

    fn use_font(&self, index: usize, rtl: bool, word_spacing: f32) {
        if self.current_font.get() != index || word_spacing != 0.0 {
            self.fonts[index].apply(self.context, rtl, word_spacing);
            self.current_font.set(index);
        }
    }

    fn font_metrics(&self, index: usize, rtl: bool) -> Result<(f32, f32)> {
        self.use_font(index, rtl, 0.0);
        let metrics = measure(self.context, "Mg")?;
        Ok((
            metrics.font_bounding_box_ascent() as f32,
            metrics.font_bounding_box_descent() as f32,
        ))
    }

    pub fn measure(self) -> Result<(Vec<Line>, Vec<PositionedLine>)> {
        let style = self.request.style;
        let base_line_height = style.line_height.get();
        let (base_ascent, base_descent) = self.font_metrics(0, false)?;
        let base_baseline = base_ascent + (base_line_height - base_ascent - base_descent) / 2.0;
        let width = self.request.width.map(|width| f64::from(width.get()));
        let wrap = matches!(
            self.request.white_space,
            WhiteSpace::Normal | WhiteSpace::PreWrap
        );
        let limit = self
            .request
            .line_clamp
            .map_or(usize::MAX, |limit| limit.get());
        let has_runs = !self.request.runs.is_empty();
        let mut lines = Vec::new();
        let mut paint = Vec::new();
        let mut source_start = 0;
        let mut logical_lines = self.request.text.split_inclusive(['\n', '\r']).peekable();
        let mut source_line = 0;
        let mut trailing_line = self.request.text.is_empty();
        let mut y_cursor = 0.0f32;
        let probe = if self.request.editable {
            Some(Probe::new(self.document, &self.fonts[0])?)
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
            let break_all = self.request.word_break == WordBreak::BreakAll;
            let (boundaries, legal) = if wrap_width.is_some() {
                (
                    boundaries(logical),
                    if break_all {
                        Vec::new()
                    } else {
                        linebreaks(logical).map(|(offset, _)| offset).collect()
                    },
                )
            } else {
                (vec![0, logical.len()], Vec::new())
            };
            let mut start = 0;
            loop {
                let rest = boundaries.len() - 1 - start;
                let start_byte = boundaries[start];
                let line_abs_start = source_start + start_byte;
                let mut end = boundaries.len() - 1;
                if let Some(width) = wrap_width
                    && rest > 0
                {
                    let count = fitting(rest, |count| {
                        self.width_at(
                            line_abs_start,
                            &logical[start_byte..boundaries[start + count]],
                            None,
                            rtl,
                        )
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
                let display = self.display(line_abs_start, shown, width, wrap, clamped, rtl)?;
                let top = y_cursor;

                if !has_runs {
                    self.use_font(0, rtl, 0.0);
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
                    let x = align_x(self.request.alignment, extra, rtl);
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
                        source_start: line_abs_start,
                        top,
                        baseline: top + base_baseline,
                        height: base_line_height,
                        width: advance,
                        glyphs: glyphs.into(),
                    });
                    paint.push(PositionedLine {
                        text: display.text.into_owned(),
                        runs: Vec::new(),
                        x,
                        baseline: top + base_baseline,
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
                    y_cursor += base_line_height;
                } else {
                    let segments = self.split_runs(line_abs_start, &display.text, display.elision);
                    let mut line_height = base_line_height;
                    let mut line_ascent = base_ascent;
                    let mut line_descent = base_descent;
                    let mut seg_metrics_box = Vec::with_capacity(segments.len());
                    for &(_, font_idx) in &segments {
                        if font_idx == 0 {
                            seg_metrics_box.push((base_ascent, base_descent));
                        } else {
                            let run = &self.request.runs[font_idx - 1];
                            if let Some(m) = run.metrics {
                                line_height = line_height.max(m.line_height.get());
                            }
                            let (a, d) = self.font_metrics(font_idx, rtl)?;
                            line_ascent = line_ascent.max(a);
                            line_descent = line_descent.max(d);
                            seg_metrics_box.push((a, d));
                        }
                    }
                    let line_baseline =
                        line_ascent + (line_height - line_ascent - line_descent) / 2.0;

                    let mut natural = 0.0f64;
                    for &(seg_text, font_idx) in &segments {
                        self.use_font(font_idx, rtl, 0.0);
                        natural += measure(self.context, seg_text)?.width().max(0.0);
                    }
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

                    let mut positioned_runs = Vec::with_capacity(segments.len());
                    let mut cursor_x = 0.0f64;
                    let mut ink = [
                        f64::INFINITY,
                        f64::INFINITY,
                        f64::NEG_INFINITY,
                        f64::NEG_INFINITY,
                    ];
                    let order: Box<dyn Iterator<Item = usize>> = if rtl {
                        Box::new((0..segments.len()).rev())
                    } else {
                        Box::new(0..segments.len())
                    };
                    for idx in order {
                        let (seg_text, font_idx) = segments[idx];
                        let (seg_ascent, seg_descent) = seg_metrics_box[idx];
                        let valign = if font_idx == 0 {
                            VerticalAlign::Baseline
                        } else {
                            self.request.runs[font_idx - 1].vertical_align
                        };
                        let y_offset = match valign {
                            VerticalAlign::Baseline => 0.0,
                            VerticalAlign::Top => seg_ascent - line_ascent,
                            VerticalAlign::Bottom => line_descent - seg_descent,
                            VerticalAlign::Center => {
                                ((seg_ascent - seg_descent) - (line_ascent - line_descent)) * 0.5
                            }
                        };
                        self.fonts[font_idx].apply(self.context, rtl, word_spacing);
                        self.current_font.set(font_idx);
                        let metrics = measure(self.context, seg_text)?;
                        let seg_w = metrics.width().max(0.0);
                        let seg_y = f64::from(y_offset);
                        ink[0] = ink[0].min(cursor_x - metrics.actual_bounding_box_left());
                        ink[1] = ink[1].min(seg_y - metrics.actual_bounding_box_ascent());
                        ink[2] = ink[2].max(cursor_x + metrics.actual_bounding_box_right());
                        ink[3] = ink[3].max(seg_y + metrics.actual_bounding_box_descent());
                        positioned_runs.push(PositionedRun {
                            text: seg_text.to_owned(),
                            font_index: font_idx,
                            x_offset: cursor_x as f32,
                            y_offset,
                        });
                        cursor_x += seg_w;
                    }
                    if word_spacing != 0.0 {
                        set_property(self.context, "wordSpacing", "0px");
                    }
                    if !ink[0].is_finite() {
                        ink = [0.0, 0.0, 0.0, 0.0];
                    }
                    let advance = cursor_x as f32;
                    let extra = width.map_or(0.0, |width| (width as f32 - advance).max(0.0));
                    let x = align_x(self.request.alignment, extra, rtl);
                    let glyphs = if let Some(probe) = &probe {
                        probe.geometry_runs(
                            self.document,
                            &display,
                            &segments,
                            self.fonts,
                            self.request.runs,
                            x,
                            rtl,
                            word_spacing,
                            self.request.style.size,
                        )?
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
                        source_start: line_abs_start,
                        top,
                        baseline: top + line_baseline,
                        height: line_height,
                        width: advance,
                        glyphs: glyphs.into(),
                    });
                    paint.push(PositionedLine {
                        text: String::new(),
                        runs: positioned_runs,
                        x,
                        baseline: top + line_baseline,
                        rtl,
                        word_spacing,
                        ink,
                    });
                    y_cursor += line_height;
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

    fn split_runs<'s>(
        &self,
        abs_start: usize,
        text: &'s str,
        elision: Option<(usize, usize)>,
    ) -> Vec<(&'s str, usize)> {
        if self.request.runs.is_empty() {
            return if text.is_empty() {
                Vec::new()
            } else {
                vec![(text, 0)]
            };
        }
        let mut out = Vec::new();
        match elision {
            None => push_source_range(
                abs_start..abs_start + text.len(),
                text,
                self.request.runs,
                &mut out,
            ),
            Some((prefix, suffix)) => {
                if prefix > 0 {
                    push_source_range(
                        abs_start..abs_start + prefix,
                        &text[..prefix],
                        self.request.runs,
                        &mut out,
                    );
                }
                let marker_end = prefix + '…'.len_utf8();
                out.push((&text[prefix..marker_end], 0));
                if marker_end < text.len() {
                    let tail = &text[marker_end..];
                    push_source_range(
                        abs_start + suffix..abs_start + suffix + tail.len(),
                        tail,
                        self.request.runs,
                        &mut out,
                    );
                }
            }
        }
        out
    }

    fn width_at(
        &self,
        abs_start: usize,
        text: &str,
        elision: Option<(usize, usize)>,
        rtl: bool,
    ) -> Result<f64> {
        if self.request.runs.is_empty() {
            self.use_font(0, rtl, 0.0);
            return Ok(measure(self.context, text)?.width().max(0.0));
        }
        let mut total = 0.0f64;
        for (seg_text, font_idx) in self.split_runs(abs_start, text, elision) {
            self.use_font(font_idx, rtl, 0.0);
            total += measure(self.context, seg_text)?.width().max(0.0);
        }
        Ok(total)
    }

    fn display<'s>(
        &self,
        abs_start: usize,
        source: &'s str,
        width: Option<f64>,
        wrap: bool,
        clamped: bool,
        rtl: bool,
    ) -> Result<Display<'s>> {
        let overflow = self.request.overflow;
        let force_ellipsis = clamped && overflow == TextOverflow::Ellipsis;
        let fits = |candidate: &str, elision: Option<(usize, usize)>| {
            width
                .map(|width| {
                    self.width_at(abs_start, candidate, elision, rtl)
                        .map(|advance| advance <= width)
                })
                .unwrap_or(Ok(true))
        };
        if !force_ellipsis && (wrap || overflow == TextOverflow::Clip || fits(source, None)?) {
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
        let count = fitting(total, |count| fits(&candidate(count), Some(ends(count))))?;
        Ok(Display {
            text: Cow::Owned(candidate(count)),
            elision: Some(ends(count)),
        })
    }
}

fn align_x(alignment: TextAlign, extra: f32, rtl: bool) -> f32 {
    match alignment {
        TextAlign::Center => extra / 2.0,
        TextAlign::Right => extra,
        TextAlign::Start | TextAlign::Justify if rtl => extra,
        TextAlign::End if !rtl => extra,
        _ => 0.0,
    }
}

fn push_source_range<'s>(
    abs_range: std::ops::Range<usize>,
    slice: &'s str,
    runs: &[FontRun],
    out: &mut Vec<(&'s str, usize)>,
) {
    let mut cur = abs_range.start;
    let mut run_idx = runs.partition_point(|r| r.range.end <= cur);
    while cur < abs_range.end {
        let local_cur = cur - abs_range.start;
        if let Some(run) = runs.get(run_idx) {
            if run.range.start >= abs_range.end {
                out.push((&slice[local_cur..], 0));
                break;
            }
            if cur < run.range.start {
                let gap_end = run.range.start.min(abs_range.end);
                out.push((&slice[local_cur..gap_end - abs_range.start], 0));
                cur = gap_end;
            } else {
                let seg_end = run.range.end.min(abs_range.end);
                out.push((&slice[local_cur..seg_end - abs_range.start], run_idx + 1));
                cur = seg_end;
                if cur >= run.range.end {
                    run_idx += 1;
                }
            }
        } else {
            out.push((&slice[local_cur..], 0));
            break;
        }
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

    #[allow(clippy::too_many_arguments)]
    fn geometry_runs(
        &self,
        document: &Document,
        display: &Display<'_>,
        segments: &[(&str, usize)],
        fonts: &[BrowserFont],
        runs: &[FontRun],
        x: f32,
        rtl: bool,
        word_spacing: f32,
        base_size: solor::Pixels,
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
        self.0.set_text_content(Some(""));

        let mut text_nodes = Vec::with_capacity(segments.len());
        for &(seg_text, font_idx) in segments {
            let span: HtmlElement = document
                .create_element("span")
                .map_err(dom_error)?
                .dyn_into()
                .map_err(|_| LayoutError::Node("browser caret span unavailable"))?;
            let font = &fonts[font_idx];
            let style = span.style();
            style.set_property("font", &font.css).map_err(dom_error)?;
            style
                .set_property("letter-spacing", &format!("{}px", font.letter_spacing))
                .map_err(dom_error)?;
            style
                .set_property("font-kerning", font.kerning)
                .map_err(dom_error)?;
            let displayed = if seg_text.contains(['\t', '\x0c']) {
                Cow::Owned(seg_text.replace(['\t', '\x0c'], " "))
            } else {
                Cow::Borrowed(seg_text)
            };
            span.set_text_content(Some(&displayed));
            self.0.append_child(&span).map_err(dom_error)?;
            let text_node = span
                .first_child()
                .ok_or(LayoutError::Node("browser caret text unavailable"))?;
            let font_size = if font_idx == 0 {
                base_size
            } else {
                runs[font_idx - 1].metrics.map_or(base_size, |m| m.size)
            };
            text_nodes.push((seg_text, text_node, font_size));
        }

        let range = document.create_range().map_err(dom_error)?;
        let origin = self.0.get_bounding_client_rect().left();
        let direction = if rtl { Level::rtl() } else { Level::ltr() };
        let bidi = BidiInfo::new(display.text.as_ref(), Some(direction));
        let mut glyphs = Vec::new();
        let mut base_byte = 0usize;
        for (seg_text, node, font_size) in text_nodes {
            let mut utf16 = 0u32;
            for (local_byte, grapheme) in seg_text.grapheme_indices(true) {
                let next = utf16 + grapheme.encode_utf16().count() as u32;
                range.set_start(&node, utf16).map_err(dom_error)?;
                range.set_end(&node, next).map_err(dom_error)?;
                let rect = range.get_bounding_client_rect();
                let byte = base_byte + local_byte;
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
            base_byte += seg_text.len();
        }
        Ok(glyphs)
    }
}

impl Drop for Probe {
    fn drop(&mut self) {
        self.0.remove();
    }
}
