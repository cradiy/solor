mod caret;
pub use caret::{CaretBounds, TextSelectionBounds};
pub(crate) use caret::{FrameCaret, FrameSelection, RangeBand};
mod decoration;
mod edit;
mod family;
mod fonts;
mod input;
mod monospace;
mod platform;
mod selection;
mod surrounding;
pub use decoration::CellTextStyle;
use decoration::Decorations;
pub(crate) use decoration::Stroke;
pub use edit::{
    CaretMove, Preedit, StyledText, TextFormat, TextInputState, TextRuns, TextSelection,
};
use family::FamilyPreferences;
pub use family::{FontFamily, GenericFontFamily};
use fonts::sans_query;
pub use fonts::{FontFace, Fonts};
pub use input::{TextInputAction, TextInputEvent, TextInputMode, TextInputPurpose};
pub(crate) use input::{TextInputActionHandler, TextInputBinding, TextInputEventHandler};
pub use platform::{
    PlatformText, PlatformTextLayout, PlatformTextRaster, PlatformTextRequest, TextMaskSink,
    TextMaskSource,
};
pub(crate) use selection::{
    PublishedClip, PublishedTextGeometry, SelectableLabel, TextRangeClick, clipped_viewport,
    line_range_at, word_range_at,
};
pub use selection::{
    ReadOnlySelectionOp, ReadOnlySelectionState, TextRangeFragment, TextSelectionHandle,
    TextSelectionSnapshot,
};
pub use surrounding::SurroundingText;

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::num::NonZeroUsize;
use std::rc::{Rc, Weak};
use std::sync::Arc;

use crate::style::{
    FontFeature, FontStyle, TextAlign, TextAttributes, TextOverflow, WhiteSpace, WordBreak,
};
use crate::{Pixels, SharedString, px};
use cosmic_text::{
    Align, Attrs, Buffer, BufferLine, Ellipsize, EllipsizeHeightLimit, FontSystem, LayoutGlyph,
    LayoutRun, LineEnding, Shaping, Wrap, fontdb,
};

use crate::layout::{
    LayoutContext, LayoutError, LayoutNode, LayoutOutput, MeasureContext, Metrics, Query, Result,
    Size,
};

/// Maximum number of shaped widths retained by one text node.
pub const CACHE_SLOTS: usize = 3;

/// Font metrics used to shape a paragraph.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(
    feature = "rich-clipboard",
    derive(serde::Serialize, serde::Deserialize)
)]
pub struct TextStyle {
    /// Em size in logical pixels.
    pub size: Pixels,
    /// Distance between successive lines in logical pixels.
    pub line_height: Pixels,
}

impl Default for TextStyle {
    fn default() -> Self {
        let size = px(16.0);
        Self {
            size,
            line_height: Self::default_line_height(size),
        }
    }
}

impl TextStyle {
    pub(crate) fn default_line_height(size: Pixels) -> Pixels {
        size * std::f32::consts::GOLDEN_RATIO
    }

    pub(crate) fn validate(self) -> Result<()> {
        if [self.size, self.line_height]
            .iter()
            .any(|value| !value.is_extent() || value.get() == 0.0)
        {
            return Err(LayoutError::InvalidSize);
        }
        Ok(())
    }
}

/// Vertical placement of a shaped cluster within its visual line's font metric band.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(
    feature = "rich-clipboard",
    derive(serde::Serialize, serde::Deserialize)
)]
pub enum VerticalAlign {
    /// Share the line baseline.
    #[default]
    Baseline,
    /// Align the font ascent edge to the top of the band.
    Top,
    /// Center the font ascent and descent within the band.
    Center,
    /// Align the font descent edge to the bottom of the band.
    Bottom,
}

/// Font overrides for a UTF-8 byte range in a shaped paragraph.
#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(
    feature = "rich-clipboard",
    derive(serde::Serialize, serde::Deserialize)
)]
pub struct FontRun {
    /// Nonempty range in the original source. Runs must be ordered and disjoint.
    pub range: std::ops::Range<usize>,
    /// Primary font family for this range.
    pub family: Option<FontFamily>,
    /// OpenType weight from 1 to 1000.
    pub weight: Option<u16>,
    /// Requested upright, italic or oblique face.
    pub style: Option<FontStyle>,
    /// Additional advance per shaped glyph in logical pixels.
    pub letter_spacing: Option<Pixels>,
    /// Font and line metrics for this range.
    pub metrics: Option<TextStyle>,
    /// Vertical placement relative to the other glyphs on the same visual line.
    #[cfg_attr(feature = "rich-clipboard", serde(default))]
    pub vertical_align: VerticalAlign,
}

impl FontRun {
    fn validate_weight(weight: Option<u16>) -> Result<()> {
        if weight.is_some_and(|w| !(1..=1000).contains(&w)) {
            return Err(LayoutError::Node("invalid font weight"));
        }
        Ok(())
    }

    fn same_style(&self, other: &Self) -> bool {
        self.family == other.family
            && self.weight == other.weight
            && self.style == other.style
            && self.letter_spacing == other.letter_spacing
            && self.metrics == other.metrics
            && self.vertical_align == other.vertical_align
    }

    fn validate_style(&self) -> Result<()> {
        Self::validate_weight(self.weight)?;
        if self.letter_spacing.is_some_and(|s| !s.get().is_finite()) {
            return Err(LayoutError::InvalidSize);
        }
        if let Some(metrics) = self.metrics {
            metrics.validate()?;
        }
        Ok(())
    }

    fn validate(runs: &[Self], text: &str) -> Result<()> {
        let mut end = 0;
        for run in runs {
            if run.range.is_empty()
                || run.range.start < end
                || text.get(run.range.clone()).is_none()
            {
                return Err(LayoutError::Node("invalid font run range"));
            }
            run.validate_style()?;
            end = run.range.end;
        }
        Ok(())
    }
}

/// Paint applied to a range of original UTF-8 source bytes.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(
    feature = "rich-clipboard",
    derive(serde::Serialize, serde::Deserialize)
)]
pub struct InkRun {
    /// Nonempty source range, in ascending order without overlap.
    pub range: std::ops::Range<usize>,
    /// Solid or spatial paint for this range.
    pub ink: crate::Ink,
}

impl InkRun {
    pub(crate) fn validate(runs: &[Self], text: &str) -> anyhow::Result<()> {
        let mut end = 0;
        for run in runs {
            anyhow::ensure!(
                !run.range.is_empty()
                    && run.range.start >= end
                    && text.get(run.range.clone()).is_some(),
                "invalid text paint range"
            );
            end = run.range.end;
        }
        Ok(())
    }
}

/// Consecutive glyphs in visual order within one laid-out line.
#[derive(Clone, Debug, PartialEq)]
pub struct GlyphSpan {
    /// Visual line index in the paragraph.
    pub line: usize,
    /// Glyph indices within that line.
    pub glyphs: std::ops::Range<usize>,
    /// Paragraph-local sampling box shared by all spans of a foreground gradient.
    pub gradient_bounds: Option<crate::platform::SurfaceRect>,
}

impl GlyphSpan {
    /// Translates this span's gradient box to the drawing coordinate system.
    pub fn gradient_box(
        &self,
        origin: crate::layout::Origin,
    ) -> Option<crate::platform::SurfaceRect> {
        let mut bounds = self.gradient_bounds?;
        bounds.origin.x += origin.x;
        bounds.origin.y += origin.y;
        Some(bounds)
    }
}

pub(crate) struct RunGradient {
    pub range: std::ops::Range<usize>,
    edges: [f32; 4],
}

impl RunGradient {
    pub(crate) fn collect(paragraph: &Paragraph, inks: &[InkRun]) -> Vec<Self> {
        let mut regions: Vec<Self> = Vec::new();
        for (index, run) in inks.iter().enumerate() {
            if !matches!(run.ink, crate::Ink::Gradient(_)) {
                continue;
            }
            if let Some(last) = regions.last_mut()
                && last.range.end == run.range.start
                && inks[index - 1].ink == run.ink
            {
                last.range.end = run.range.end;
            } else {
                regions.push(Self {
                    range: run.range.clone(),
                    edges: [
                        f32::INFINITY,
                        f32::INFINITY,
                        f32::NEG_INFINITY,
                        f32::NEG_INFINITY,
                    ],
                });
            }
        }
        if regions.is_empty() {
            return regions;
        }
        for line in &paragraph.lines {
            for glyph in line.glyphs.iter() {
                let byte = line.source_start + glyph.start;
                let index = regions.partition_point(|r| r.range.end <= byte);
                if let Some(region) = regions.get_mut(index).filter(|r| r.range.contains(&byte)) {
                    let [left, top, right, bottom] = &mut region.edges;
                    *left = left.min(glyph.x);
                    *right = right.max(glyph.x + glyph.width);
                    let (y, height) = glyph.band(line, &paragraph.faces);
                    *top = top.min(y);
                    *bottom = bottom.max(y + height);
                }
            }
        }
        regions
    }

    pub(crate) fn bounds(&self) -> Option<crate::platform::SurfaceRect> {
        let [left, top, right, bottom] = self.edges;
        (right > left && bottom > top).then(|| {
            crate::platform::SurfaceRect::new(px(left), px(top), px(right - left), px(bottom - top))
        })
    }
}

/// Shaped glyph and the source cluster it represents.
#[derive(Clone, Debug, PartialEq)]
pub struct Glyph {
    /// Start byte from the beginning of the visual line's source paragraph.
    pub start: usize,
    /// Exclusive end byte in the source paragraph. An ellipsis has an empty range at the elision boundary.
    pub end: usize,
    /// Index of the selected face in the paragraph's face table.
    pub face: usize,
    /// Whether the source cluster advances from right to left.
    pub rtl: bool,
    /// Shaped em size in logical pixels.
    pub font_size: Pixels,
    /// Placement used for this cluster in the visual line.
    pub vertical_align: VerticalAlign,
    /// Glyph index in the selected face.
    pub id: u16,
    /// Horizontal position within the line.
    pub x: f32,
    /// Vertical offset from the line baseline.
    pub y: f32,
    /// Horizontal advance in logical pixels.
    pub width: f32,
    /// Shaping adjustment along the x axis in em units.
    pub x_offset: f32,
    /// Shaping adjustment along the y axis in em units.
    pub y_offset: f32,
}

/// One visual line in a shaped paragraph.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// Index of the source paragraph. Folding line breaks makes the entire input one paragraph.
    pub source_line: usize,
    /// Byte offset of the source paragraph in the text.
    pub source_start: usize,
    /// Top edge in paragraph-local coordinates.
    pub top: f32,
    /// Baseline in paragraph-local coordinates.
    pub baseline: f32,
    /// Height of the line box.
    pub height: f32,
    /// Shaped width of the line.
    pub width: f32,
    /// Glyphs in drawing order.
    pub glyphs: Arc<[Glyph]>,
}

impl Glyph {
    fn font_extents(&self, faces: &[FontFace]) -> (f32, f32) {
        let metrics = faces[self.face].font.metrics();
        let scale = self.font_size.get() / f32::from(metrics.units_per_em);
        (metrics.ascent * scale, -metrics.descent * scale)
    }

    fn band(&self, line: &Line, faces: &[FontFace]) -> (f32, f32) {
        if self.vertical_align == VerticalAlign::Baseline || faces.get(self.face).is_none() {
            return (line.top, line.height);
        }
        let (ascent, descent) = self.font_extents(faces);
        let baseline = line.baseline + self.y;
        (baseline - ascent, ascent + descent)
    }
}

impl Line {
    fn align_glyphs(&mut self, faces: &[FontFace]) {
        if self
            .glyphs
            .iter()
            .all(|g| g.vertical_align == VerticalAlign::Baseline)
        {
            return;
        }
        let (above, below) = self
            .glyphs
            .iter()
            .map(|g| g.font_extents(faces))
            .fold((0f32, 0f32), |(a, d), (up, down)| (a.max(up), d.max(down)));
        for glyph in Arc::make_mut(&mut self.glyphs) {
            let (ascent, descent) = glyph.font_extents(faces);
            let top = ascent - above;
            let bottom = below - descent;
            glyph.y += match glyph.vertical_align {
                VerticalAlign::Baseline => 0.,
                VerticalAlign::Top => top,
                VerticalAlign::Center => (top + bottom) * 0.5,
                VerticalAlign::Bottom => bottom,
            };
        }
    }

    pub(crate) fn advance_bounds(&self) -> (f32, f32) {
        self.glyphs
            .iter()
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(left, right), g| {
                (left.min(g.x), right.max(g.x + g.width))
            })
    }
}

/// Owned immutable layout data; no borrowed Buffer or FontSystem state.
#[derive(Clone, Debug, PartialEq)]
pub struct Paragraph {
    /// Faces referenced by the glyphs, retained even after the UI is dropped.
    pub faces: Vec<FontFace>,
    /// Shared source text used for shaping.
    pub text: SharedString,
    /// Font metrics used to shape these lines.
    pub style: TextStyle,
    /// Visible visual lines after wrapping and applying the line limit.
    pub lines: Vec<Line>,
    /// Logical-pixel extent of the shaped content.
    pub content: Size,
    /// First line's baseline for layout, constrained to the paragraph box.
    pub baseline: Option<Pixels>,
    /// Coverage source for text measured by the host.
    pub platform_raster: Option<PlatformTextRaster>,
}

/// A shaped rich-text snapshot for canvas painting and geometry queries.
#[derive(Clone)]
pub struct StyledParagraph {
    paragraph: Rc<Paragraph>,
    runs: Option<std::sync::Arc<TextRuns>>,
}

impl StyledText {
    /// Shapes this snapshot at the requested width using the context's fonts.
    /// Per-range font and foreground overrides require locally shaped glyphs.
    pub fn layout(
        &self,
        cx: &crate::Context<'_>,
        typography: &crate::style::Typography,
        query: Query,
    ) -> anyhow::Result<StyledParagraph> {
        self.layout_with(&cx.text_shaper(), typography, query)
    }

    /// Shapes this snapshot at the requested width using a reusable [`TextShaper`],
    /// sharing its fonts and bounded paragraph cache.
    /// Per-range font and foreground overrides require locally shaped glyphs.
    pub fn layout_with(
        &self,
        shaper: &TextShaper,
        typography: &crate::style::Typography,
        query: Query,
    ) -> anyhow::Result<StyledParagraph> {
        let runs = self.runs();
        let paragraph = shaper.shape_text_runs(
            &self.text,
            typography,
            runs.map_or(&[], |r| r.fonts.as_slice()),
            query,
        )?;
        StyledParagraph::from_geometry(paragraph, self)
            .ok_or_else(|| anyhow::anyhow!("foreground runs require locally shaped glyphs"))
    }
}

impl StyledParagraph {
    /// Pairs an already-shaped [`Paragraph`] with the paint and decoration runs from `source`.
    ///
    /// Callers must ensure `paragraph` was shaped for `source`'s text and font runs.
    /// Returns `None` if `paragraph.text` differs from `source.text()` or if host-rasterized
    /// glyphs cannot apply per-range foreground runs.
    pub fn from_geometry(paragraph: Rc<Paragraph>, source: &StyledText) -> Option<Self> {
        if paragraph.text != source.text {
            return None;
        }
        if paragraph.platform_raster.is_some()
            && source.runs().is_some_and(|r| !r.foregrounds.is_empty())
        {
            return None;
        }
        Some(Self {
            paragraph,
            runs: source.runs.clone(),
        })
    }

    /// Shares this snapshot's geometry and applies the source's paint and decorations.
    /// Returns `None` for different text or font runs, or unsupported host-raster foregrounds.
    /// Call `layout` for a different width, paragraph typography or font environment.
    pub fn with_paint_from(&self, source: &StyledText) -> Option<Self> {
        if self.paragraph.text != source.text || !TextRuns::same_fonts(&self.runs, &source.runs) {
            return None;
        }
        Self::from_geometry(self.paragraph.clone(), source)
    }

    /// Borrows the geometry used to draw the glyphs and range highlights.
    pub fn paragraph(&self) -> &Paragraph {
        &self.paragraph
    }

    /// Paints the styled paragraph at the local origin, using `default_ink` in foreground gaps.
    pub fn paint(
        &self,
        cx: &mut crate::PaintContext<'_>,
        size: Size,
        default_ink: impl Into<crate::Ink>,
    ) -> anyhow::Result<()> {
        if let Some(runs) = &self.runs {
            cx.highlight_text_ranges(&self.paragraph, size, &runs.backgrounds)?;
        }
        cx.draw_styled_glyphs(
            self.paragraph.clone(),
            size,
            default_ink,
            self.runs.as_deref(),
        )
    }
}

impl Paragraph {
    /// Applies a width constraint to this paragraph's metrics.
    pub fn metrics(&self, query: Query) -> Metrics {
        Metrics {
            size: Size {
                width: query.resolve(self.content.width),
                height: self.content.height,
            },
            baseline: self.baseline,
        }
    }

    /// Computes the device-pixel clip covering one foreground [`GlyphSpan`] of a
    /// platform-rasterized paragraph, preserving outer glyph overhang while partitioning
    /// adjacent colored spans cleanly along their shared glyph boundary.
    pub fn platform_span_clip(
        &self,
        span: &GlyphSpan,
        origin: crate::layout::Origin,
        scale: crate::raster::RasterScale,
        clip: crate::raster::Clip,
    ) -> crate::raster::Clip {
        let empty = crate::raster::Clip {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        let Some(line) = self.lines.get(span.line) else {
            return empty;
        };
        let Some(glyphs) = line.glyphs.get(span.glyphs.clone()) else {
            return empty;
        };
        if glyphs.is_empty() {
            return empty;
        }
        let mut min_x = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        for glyph in glyphs {
            min_x = min_x.min(glyph.x);
            max_x = max_x.max(glyph.x + glyph.width);
        }
        let at_left_edge = !line
            .glyphs
            .iter()
            .any(|g| g.x + g.width <= min_x + 0.01 && g.x < min_x - 0.01);
        let at_right_edge = !line
            .glyphs
            .iter()
            .any(|g| g.x >= max_x - 0.01 && g.x + g.width > max_x + 0.01);
        let to_device_x = |x: f32| ((f64::from(origin.x) + f64::from(x)) * scale.0).round() as i64;
        let to_device_y = |y: f32| ((f64::from(origin.y) + f64::from(y)) * scale.0).round() as i64;
        let left = if at_left_edge {
            clip.left
        } else {
            to_device_x(min_x)
        };
        let right = if at_right_edge {
            clip.right
        } else {
            to_device_x(max_x)
        };
        let top = if span.line == 0 {
            clip.top
        } else {
            to_device_y(line.top)
        };
        let bottom = if span.line + 1 == self.lines.len() {
            clip.bottom
        } else {
            to_device_y(line.top + line.height)
        };
        clip.intersect(crate::raster::Clip {
            left,
            top,
            right,
            bottom,
        })
    }

    // The source backing is shared with the node and adds no cache-owned allocation.
    /// Estimates storage retained by this paragraph and its lines and shared glyphs.
    pub fn retained_bytes(&self) -> usize {
        std::mem::size_of::<Self>()
            + self.faces.capacity() * std::mem::size_of::<FontFace>()
            + self.lines.capacity() * std::mem::size_of::<Line>()
            + self
                .lines
                .iter()
                .map(|l| std::mem::size_of_val(&*l.glyphs))
                .sum::<usize>()
    }
}

/// Counters for shaped-paragraph requests.
#[derive(Clone, Copy, Debug, Default)]
pub struct Counts {
    /// Number of paragraph resolution requests.
    pub requests: usize,
    /// Number of requests satisfied by cached paragraphs.
    pub hits: usize,
    /// Number of fresh shaping buffers used to resolve paragraphs.
    pub shapes: usize,
}

#[derive(PartialEq)]
struct ParagraphStyle {
    family: Option<FontFamily>,
    fallbacks: Option<Rc<[FontFamily]>>,
    weight: fontdb::Weight,
    slant: fontdb::Style,
    features: Option<Rc<[FontFeature]>>,
    letter_spacing: Pixels,
    alignment: TextAlign,
    line_clamp: Option<NonZeroUsize>,
    white_space: WhiteSpace,
    word_break: WordBreak,
    overflow: TextOverflow,
}

impl From<FontStyle> for fontdb::Style {
    fn from(style: FontStyle) -> Self {
        match style {
            FontStyle::Normal => Self::Normal,
            FontStyle::Italic => Self::Italic,
            FontStyle::Oblique => Self::Oblique,
        }
    }
}

fn spacing_em(spacing: Pixels, size: f32) -> Result<f32> {
    let em = spacing.get() / size;
    if em.is_finite() {
        Ok(em)
    } else {
        Err(LayoutError::InvalidSize)
    }
}

impl ParagraphStyle {
    fn font_style(&self) -> FontStyle {
        match self.slant {
            fontdb::Style::Normal => FontStyle::Normal,
            fontdb::Style::Italic => FontStyle::Italic,
            fontdb::Style::Oblique => FontStyle::Oblique,
        }
    }

    fn from_attributes(attrs: Option<&TextAttributes>, letter_spacing: Pixels) -> Self {
        Self {
            family: attrs.and_then(|a| a.font_family.clone()),
            fallbacks: attrs.and_then(|a| a.font_fallbacks.clone()),
            weight: fontdb::Weight(attrs.and_then(|a| a.font_weight).unwrap_or(400)),
            slant: attrs
                .and_then(|a| a.font_style)
                .unwrap_or(FontStyle::Normal)
                .into(),
            features: attrs.and_then(|a| a.font_features.clone()),
            letter_spacing,
            alignment: attrs.and_then(|a| a.text_align).unwrap_or(TextAlign::Start),
            line_clamp: attrs.and_then(|a| a.line_clamp.flatten()),
            white_space: attrs
                .and_then(|a| a.white_space)
                .unwrap_or(WhiteSpace::PreWrap),
            word_break: attrs
                .and_then(|a| a.word_break)
                .unwrap_or(WordBreak::Normal),
            overflow: attrs
                .and_then(|a| a.text_overflow)
                .unwrap_or(TextOverflow::Clip),
        }
    }
}

// Each display byte boundary maps back into the unmodified UTF-8 source.
struct CollapsedText {
    display: String,
    offsets: Vec<usize>,
}

impl CollapsedText {
    fn new(source: &str) -> Option<Self> {
        let bytes = source.as_bytes();
        let needs_folding = bytes.iter().enumerate().any(|(i, &b)| {
            b.is_ascii_whitespace()
                && (b != b' ' || i == 0 || i + 1 == bytes.len() || bytes[i - 1] == b' ')
        });
        if !needs_folding {
            return None;
        }
        let mut display = String::with_capacity(bytes.len());
        let mut offsets = Vec::with_capacity(bytes.len() + 1);
        let mut space_start = None;
        for (i, ch) in source.char_indices() {
            if ch.is_ascii_whitespace() {
                space_start.get_or_insert(i);
                continue;
            }
            if let Some(start) = space_start.take()
                && !display.is_empty()
            {
                display.push(' ');
                offsets.push(start);
            }
            display.push(ch);
            offsets.extend(i..i + ch.len_utf8());
        }
        offsets.push(space_start.unwrap_or(bytes.len()));
        Some(Self { display, offsets })
    }
}

/// Font matching and shaping shared between text nodes.
pub struct Engine {
    // Recent width probes share shaped lines without retaining a buffer for every label.
    recent_shapes: VecDeque<(Weak<Paragraph>, PreparedText)>,
    fonts: FontSystem,
    preferences: FamilyPreferences,
    registered_families: HashSet<SharedString>,
    monospace: monospace::Coverage,
    faces: HashMap<(fontdb::ID, u16), FontFace>,
    ellipsis: &'static str,
    allow_missing_glyphs: bool,
    platform: Option<Rc<dyn PlatformText>>,
    /// Cumulative request, cache and shaping counts.
    pub counts: Counts,
}

/// Shared ownership of a shaping engine on its UI thread.
pub type SharedEngine = Rc<RefCell<Engine>>;

const SHAPED_CACHE_MAX_ENTRIES: usize = 512;
const SHAPED_CACHE_MAX_BYTES: usize = 4 * 1024 * 1024;
const SHAPED_CACHE_MAX_SINGLE_ENTRY_BYTES: usize = SHAPED_CACHE_MAX_BYTES / 4;

fn f32_key(value: f32) -> u32 {
    if value == 0.0 { 0 } else { value.to_bits() }
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct FontRunKey {
    start: usize,
    end: usize,
    family: Option<FontFamily>,
    weight: Option<u16>,
    style: Option<FontStyle>,
    letter_spacing_bits: Option<u32>,
    metrics_bits: Option<(u32, u32)>,
    vertical_align: VerticalAlign,
}

impl FontRunKey {
    fn from_run(run: &FontRun) -> Self {
        Self {
            start: run.range.start,
            end: run.range.end,
            family: run.family.clone(),
            weight: run.weight,
            style: run.style,
            letter_spacing_bits: run.letter_spacing.map(|s| f32_key(s.get())),
            metrics_bits: run
                .metrics
                .map(|m| (f32_key(m.size.get()), f32_key(m.line_height.get()))),
            vertical_align: run.vertical_align,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct ShapedKey {
    content: SharedString,
    size_bits: u32,
    line_height_bits: u32,
    letter_spacing_bits: u32,
    width_bits: Option<u32>,
    family: Option<FontFamily>,
    fallbacks: Option<Rc<[FontFamily]>>,
    weight: u16,
    slant: FontStyle,
    features: Option<Rc<[FontFeature]>>,
    alignment: TextAlign,
    line_clamp: Option<NonZeroUsize>,
    white_space: WhiteSpace,
    word_break: WordBreak,
    overflow: TextOverflow,
    runs: Box<[FontRunKey]>,
}

impl ShapedKey {
    fn new(
        content: SharedString,
        typography: &crate::style::Typography,
        runs: &[FontRun],
        query: Query,
    ) -> Self {
        let attrs = typography.attributes.as_deref();
        let width_bits = match query {
            Query::Natural => None,
            Query::AtMost(w) | Query::Exact(w) => Some(f32_key(w.get())),
        };
        let runs: Box<[FontRunKey]> = if runs.is_empty() {
            Box::new([])
        } else {
            runs.iter().map(FontRunKey::from_run).collect()
        };
        Self {
            content,
            size_bits: f32_key(typography.size.get()),
            line_height_bits: f32_key(typography.line_height.get()),
            letter_spacing_bits: f32_key(typography.letter_spacing.get()),
            width_bits,
            family: attrs.and_then(|a| a.font_family.clone()),
            fallbacks: attrs.and_then(|a| a.font_fallbacks.clone()),
            weight: attrs.and_then(|a| a.font_weight).unwrap_or(400),
            slant: attrs
                .and_then(|a| a.font_style)
                .unwrap_or(FontStyle::Normal),
            features: attrs.and_then(|a| a.font_features.clone()),
            alignment: attrs.and_then(|a| a.text_align).unwrap_or(TextAlign::Start),
            line_clamp: attrs.and_then(|a| a.line_clamp.flatten()),
            white_space: attrs
                .and_then(|a| a.white_space)
                .unwrap_or(WhiteSpace::PreWrap),
            word_break: attrs
                .and_then(|a| a.word_break)
                .unwrap_or(WordBreak::Normal),
            overflow: attrs
                .and_then(|a| a.text_overflow)
                .unwrap_or(TextOverflow::Clip),
            runs,
        }
    }

    fn extra_bytes(&self) -> usize {
        self.content.len() + self.runs.len() * std::mem::size_of::<FontRunKey>()
    }
}

slotmap::new_key_type! {
    struct ShapedSlotKey;
}

struct ShapedSlot {
    key: ShapedKey,
    paragraph: Rc<Paragraph>,
    bytes: usize,
    prev: Option<ShapedSlotKey>,
    next: Option<ShapedSlotKey>,
}

#[derive(Default)]
struct ShapedCache {
    index: rustc_hash::FxHashMap<ShapedKey, ShapedSlotKey>,
    slots: slotmap::SlotMap<ShapedSlotKey, ShapedSlot>,
    head: Option<ShapedSlotKey>,
    tail: Option<ShapedSlotKey>,
    bytes: usize,
}

impl ShapedCache {
    fn get(&mut self, key: &ShapedKey) -> Option<Rc<Paragraph>> {
        let slot_key = *self.index.get(key)?;
        self.move_to_front(slot_key);
        Some(Rc::clone(&self.slots[slot_key].paragraph))
    }

    fn insert(&mut self, key: ShapedKey, paragraph: Rc<Paragraph>) {
        let entry_bytes =
            paragraph.retained_bytes() + std::mem::size_of::<ShapedSlot>() + key.extra_bytes();
        if entry_bytes > SHAPED_CACHE_MAX_SINGLE_ENTRY_BYTES {
            return;
        }
        if let Some(&existing) = self.index.get(&key) {
            let old_bytes = self.slots[existing].bytes;
            self.bytes = self.bytes.saturating_sub(old_bytes) + entry_bytes;
            self.slots[existing].paragraph = paragraph;
            self.slots[existing].bytes = entry_bytes;
            self.move_to_front(existing);
        } else {
            let prev_head = self.head;
            let slot_key = self.slots.insert(ShapedSlot {
                key: key.clone(),
                paragraph,
                bytes: entry_bytes,
                prev: None,
                next: prev_head,
            });
            if let Some(old_head) = prev_head {
                self.slots[old_head].prev = Some(slot_key);
            } else {
                self.tail = Some(slot_key);
            }
            self.head = Some(slot_key);
            self.index.insert(key, slot_key);
            self.bytes += entry_bytes;
        }
        while self.slots.len() > SHAPED_CACHE_MAX_ENTRIES || self.bytes > SHAPED_CACHE_MAX_BYTES {
            if !self.evict_tail() {
                break;
            }
        }
    }

    fn move_to_front(&mut self, slot_key: ShapedSlotKey) {
        if self.head == Some(slot_key) {
            return;
        }
        let (prev, next) = {
            let slot = &self.slots[slot_key];
            (slot.prev, slot.next)
        };
        if let Some(prev_key) = prev {
            self.slots[prev_key].next = next;
        }
        if let Some(next_key) = next {
            self.slots[next_key].prev = prev;
        } else {
            self.tail = prev;
        }
        let old_head = self.head;
        {
            let slot = &mut self.slots[slot_key];
            slot.prev = None;
            slot.next = old_head;
        }
        if let Some(old_head_key) = old_head {
            self.slots[old_head_key].prev = Some(slot_key);
        }
        self.head = Some(slot_key);
    }

    fn evict_tail(&mut self) -> bool {
        let Some(tail_key) = self.tail else {
            return false;
        };
        let slot = self.slots.remove(tail_key).expect("live LRU tail");
        self.index.remove(&slot.key);
        self.bytes = self.bytes.saturating_sub(slot.bytes);
        self.tail = slot.prev;
        if let Some(new_tail) = slot.prev {
            self.slots[new_tail].next = None;
        } else {
            self.head = None;
        }
        true
    }

    fn clear(&mut self) {
        *self = Self::default();
    }

    fn usage(&self) -> (usize, usize) {
        (self.slots.len(), self.bytes)
    }
}

type PlatformFamilyProvider = fn() -> Option<String>;
type SharedSystemEngineKey = (Option<String>, bool);

thread_local! {
    #[cfg_attr(
        target_os = "android",
        allow(clippy::missing_const_for_thread_local, reason = "Android TLS expansion creates additional non-const initializers")
    )]
    static SHARED_SYSTEM_ENGINES: RefCell<Vec<(SharedSystemEngineKey, Weak<RefCell<Engine>>)>> =
        const { RefCell::new(Vec::new()) };
}

fn shared_system_engine(
    resolved_family: Option<String>,
    allow_missing_glyphs: bool,
) -> SharedEngine {
    let key = (resolved_family.clone(), allow_missing_glyphs);
    if let Some(engine) = SHARED_SYSTEM_ENGINES.with(|cache| {
        let mut cache = cache.borrow_mut();
        cache.retain(|(_, weak)| weak.strong_count() > 0);
        cache
            .iter()
            .find(|(k, _)| k == &key)
            .and_then(|(_, weak)| weak.upgrade())
    }) {
        return engine;
    }
    let mut fonts = Fonts::system();
    fonts.apply_platform_family_name(resolved_family);
    let engine = Engine::with_fonts(fonts);
    engine.borrow_mut().allow_missing_glyphs = allow_missing_glyphs;
    SHARED_SYSTEM_ENGINES.with(|cache| {
        let mut cache = cache.borrow_mut();
        cache.retain(|(_, weak)| weak.strong_count() > 0);
        if let Some((_, weak)) = cache.iter().find(|(k, _)| k == &key)
            && let Some(existing) = weak.upgrade()
        {
            return existing;
        }
        cache.push((key, Rc::downgrade(&engine)));
        engine
    })
}

struct TextSystemInner {
    host_draws_caret: std::cell::Cell<bool>,
    engine: RefCell<Option<SharedEngine>>,
    shared_engine: std::cell::Cell<bool>,
    collection: std::cell::Cell<Option<Box<Fonts>>>,
    platform_family: std::cell::Cell<Option<PlatformFamilyProvider>>,
    allow_missing_glyphs: std::cell::Cell<bool>,
    isolated_fonts: bool,
    platform: RefCell<Option<Rc<dyn PlatformText>>>,
    shaped_cache: RefCell<ShapedCache>,
}

impl Default for TextSystemInner {
    fn default() -> Self {
        Self {
            host_draws_caret: std::cell::Cell::new(false),
            engine: RefCell::new(None),
            shared_engine: std::cell::Cell::new(false),
            collection: std::cell::Cell::new(None),
            platform_family: std::cell::Cell::new(None),
            allow_missing_glyphs: std::cell::Cell::new(true),
            isolated_fonts: false,
            platform: RefCell::new(None),
            shaped_cache: RefCell::default(),
        }
    }
}

#[derive(Clone, Default)]
pub(crate) struct TextSystem(Rc<TextSystemInner>);

impl TextSystem {
    pub(crate) fn with_fonts(collection: Fonts) -> Self {
        Self(Rc::new(TextSystemInner {
            isolated_fonts: !collection.system_fonts,
            collection: Some(Box::new(collection)).into(),
            ..TextSystemInner::default()
        }))
    }

    pub(crate) fn host_draws_caret(&self) -> bool {
        self.0.host_draws_caret.get()
    }

    pub(crate) fn set_host_draws_caret(&self, external: bool) {
        self.0.host_draws_caret.set(external);
    }

    pub(crate) fn set_platform_family(&self, provider: Option<fn() -> Option<String>>) {
        self.0.platform_family.set(provider);
    }

    pub(crate) fn engine(&self) -> SharedEngine {
        if let Some(engine) = self.0.engine.borrow().as_ref() {
            return Rc::clone(engine);
        }
        let platform = self.0.platform.borrow().clone();
        let allow_missing_glyphs = self.0.allow_missing_glyphs.get();
        let custom = self.0.collection.take();
        let (engine, shared) = if custom.is_none() && platform.is_none() {
            let resolved_family = self.0.platform_family.get().and_then(|read| read());
            (
                shared_system_engine(resolved_family, allow_missing_glyphs),
                true,
            )
        } else {
            let mut fonts = custom.map_or_else(Fonts::empty, |fonts| *fonts);
            fonts.apply_platform_family(self.0.platform_family.get());
            let engine = Engine::with_fonts(fonts);
            {
                let mut engine = engine.borrow_mut();
                engine.allow_missing_glyphs = allow_missing_glyphs;
                engine.platform = platform;
            }
            (engine, false)
        };
        self.0.shared_engine.set(shared);
        *self.0.engine.borrow_mut() = Some(Rc::clone(&engine));
        engine
    }

    pub(crate) fn cell_size(&self) -> Option<Size> {
        self.0.platform.borrow().as_ref()?.cell_size()
    }

    pub(crate) fn set_platform_text(&self, platform: Rc<dyn PlatformText>) {
        if self.0.isolated_fonts && platform.cell_size().is_none() {
            return;
        }
        if self.0.shared_engine.get() {
            self.0.engine.borrow_mut().take();
            self.0.shared_engine.set(false);
        } else if let Some(engine) = self.0.engine.borrow().as_ref() {
            engine.borrow_mut().platform = Some(platform.clone());
        }
        *self.0.platform.borrow_mut() = Some(platform);
        self.0.shaped_cache.borrow_mut().clear();
    }

    pub(crate) fn use_missing_glyph_placeholders(&self) {
        self.0.allow_missing_glyphs.set(true);
        if self.0.shared_engine.get() {
            self.0.engine.borrow_mut().take();
            self.0.shared_engine.set(false);
        } else if let Some(engine) = self.0.engine.borrow().as_ref() {
            engine.borrow_mut().allow_missing_glyphs = true;
        }
        self.0.shaped_cache.borrow_mut().clear();
    }

    pub(crate) fn reject_missing_glyphs(&self) {
        self.0.allow_missing_glyphs.set(false);
        if self.0.shared_engine.get() {
            self.0.engine.borrow_mut().take();
            self.0.shared_engine.set(false);
        } else if let Some(engine) = self.0.engine.borrow().as_ref() {
            engine.borrow_mut().allow_missing_glyphs = false;
        }
        self.0.shaped_cache.borrow_mut().clear();
    }

    pub(crate) fn shape_text_runs(
        &self,
        content: impl Into<SharedString>,
        typography: &crate::style::Typography,
        runs: &[FontRun],
        query: Query,
    ) -> anyhow::Result<Rc<Paragraph>> {
        let content = content.into();
        let key = ShapedKey::new(content.clone(), typography, runs, query);
        if let Some(cached) = self.0.shaped_cache.borrow_mut().get(&key) {
            if let Some(engine) = self.0.engine.borrow().as_ref() {
                let mut engine = engine.borrow_mut();
                engine.counts.requests += 1;
                engine.counts.hits += 1;
            }
            return Ok(cached);
        }
        let mut text = Text::new(
            self.engine(),
            content,
            TextStyle {
                size: typography.size,
                line_height: typography.line_height,
            },
            false,
        )?;
        text.set_paragraph_style(typography.attributes.as_deref(), typography.letter_spacing);
        let paragraph = text.resolve_runs(query, runs, true)?;
        self.0
            .shaped_cache
            .borrow_mut()
            .insert(key, Rc::clone(&paragraph));
        Ok(paragraph)
    }

    pub(crate) fn clear_recent_shapes(&self) {
        if let Some(engine) = self.0.engine.borrow().as_ref() {
            engine.borrow_mut().recent_shapes.clear();
        }
    }

    pub(crate) fn clear_shaped_cache(&self) {
        self.0.shaped_cache.borrow_mut().clear();
    }

    pub(crate) fn shaped_cache_usage(&self) -> (usize, usize) {
        self.0.shaped_cache.borrow().usage()
    }

    pub(crate) fn shares_storage_with(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    pub(crate) fn shares_engine_with(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.engine(), &other.engine())
    }
}

/// Cloneable UI-thread text shaper sharing a [`crate::Ui`]'s fonts and bounded shaping cache.
///
/// Obtain one from [`crate::platform::WindowHandle::text_shaper`], [`crate::Ui::text_shaper`],
/// [`crate::Context::text_shaper`], or [`crate::PaintContext::text_shaper`] to reuse loaded
/// fonts, face tables, and shaped paragraphs across custom canvas painting and auto-layout.
#[derive(Clone)]
pub struct TextShaper {
    system: TextSystem,
}

impl std::fmt::Debug for TextShaper {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TextShaper").finish_non_exhaustive()
    }
}

impl TextShaper {
    pub(crate) fn from_system(system: TextSystem) -> Self {
        Self { system }
    }

    /// Creates a standalone shaper from an explicit font collection.
    pub fn from_fonts(fonts: Fonts) -> Self {
        Self {
            system: TextSystem::with_fonts(fonts),
        }
    }

    /// Shapes text using the shared fonts and bounded paragraph cache.
    pub fn shape_text(
        &self,
        content: impl Into<SharedString>,
        typography: &crate::style::Typography,
        query: Query,
    ) -> anyhow::Result<Rc<Paragraph>> {
        self.system.shape_text_runs(content, typography, &[], query)
    }

    /// Shapes ordered font ranges together using the shared fonts and bounded paragraph cache.
    /// Mixed fonts require a local shaping engine with fonts available.
    pub fn shape_text_runs(
        &self,
        content: impl Into<SharedString>,
        typography: &crate::style::Typography,
        runs: &[FontRun],
        query: Query,
    ) -> anyhow::Result<Rc<Paragraph>> {
        self.system
            .shape_text_runs(content, typography, runs, query)
    }

    /// Shapes a [`StyledText`] snapshot into a [`StyledParagraph`] using the shared fonts
    /// and bounded paragraph cache.
    pub fn shape_styled_text(
        &self,
        content: &StyledText,
        typography: &crate::style::Typography,
        query: Query,
    ) -> anyhow::Result<StyledParagraph> {
        content.layout_with(self, typography, query)
    }

    /// Measures text and returns its layout metrics while warming the shared paragraph cache.
    pub fn measure_text(
        &self,
        content: impl Into<SharedString>,
        typography: &crate::style::Typography,
        query: Query,
    ) -> anyhow::Result<Metrics> {
        self.measure_text_runs(content, typography, &[], query)
    }

    /// Measures rich text with ordered font runs while warming the shared paragraph cache.
    pub fn measure_text_runs(
        &self,
        content: impl Into<SharedString>,
        typography: &crate::style::Typography,
        runs: &[FontRun],
        query: Query,
    ) -> anyhow::Result<Metrics> {
        let paragraph = self.shape_text_runs(content, typography, runs, query)?;
        Ok(Metrics {
            size: paragraph.content,
            baseline: paragraph.baseline,
        })
    }

    /// Logical dimensions of one character cell on a fixed-grid display, if any.
    pub fn text_cell_size(&self) -> Option<Size> {
        self.system.cell_size()
    }

    /// Returns the sorted, deduplicated font family names loaded in this shaper's database.
    ///
    /// Reuses the shared [`Engine`] font database without re-scanning system fonts.
    pub fn font_families(&self) -> Vec<SharedString> {
        let engine = self.system.engine();
        let engine = engine.borrow();
        let mut names: Vec<SharedString> = engine
            .fonts
            .db()
            .faces()
            .flat_map(|face| {
                face.families
                    .iter()
                    .map(|(name, _)| SharedString::from(name.as_str()))
            })
            .collect();
        names.sort_unstable();
        names.dedup();
        names
    }

    /// Returns whether two shapers share the same underlying font system and cache.
    pub fn shares_fonts_with(&self, other: &Self) -> bool {
        self.system.shares_storage_with(&other.system)
    }

    /// Returns whether two shapers share the same underlying font engine and loaded face tables.
    pub fn shares_engine_with(&self, other: &Self) -> bool {
        self.system.shares_engine_with(&other.system)
    }

    /// Returns the number of cached paragraphs and their estimated retained bytes.
    pub fn cache_usage(&self) -> (usize, usize) {
        self.system.shaped_cache_usage()
    }

    /// Clears cached shaped paragraphs while retaining loaded fonts and face caches.
    pub fn clear_cache(&self) {
        self.system.clear_shaped_cache();
    }
}

fn extent(value: f32) -> Result<Pixels> {
    if !value.is_finite() || !(0.0..=(1 << 24) as f32).contains(&value) {
        return Err(LayoutError::InvalidSize);
    }
    Ok(px(value))
}

impl Engine {
    /// Creates a shaping engine using the registered faces and locale preferences.
    pub fn with_fonts(mut collection: Fonts) -> SharedEngine {
        let registered_families = std::mem::take(&mut collection.registered_families);
        let (fonts, preferences) = collection.into_system();
        let db = fonts.db();
        let primary = db.query(&fontdb::Query {
            families: &[preferences.resolve(None)],
            ..Default::default()
        });
        let ellipsis = primary
            .and_then(|id| {
                db.with_face_data(id, |bytes, index| {
                    ttf_parser::Face::parse(bytes, index)
                        .ok()
                        .and_then(|face| face.glyph_index('…'))
                        .is_some()
                })
            })
            .unwrap_or(false);
        Rc::new(RefCell::new(Self {
            fonts,
            preferences,
            registered_families,
            recent_shapes: VecDeque::new(),
            monospace: Default::default(),
            faces: HashMap::new(),
            ellipsis: if ellipsis { "…" } else { "..." },
            allow_missing_glyphs: false,
            platform: None,
            counts: Counts::default(),
        }))
    }

    /// Creates a shaping engine with the supplied font as its default family.
    pub fn from_font(bytes: Vec<u8>) -> Result<SharedEngine> {
        let mut fonts = Fonts::empty();
        let family = fonts.add_font(bytes)?;
        fonts.set_default_family(&family)?;
        Ok(Self::with_fonts(fonts))
    }

    fn host_text(
        &self,
        family: Option<&FontFamily>,
    ) -> Option<(&dyn PlatformText, Option<FontFamily>)> {
        let platform = self.platform.as_deref()?;
        let selected = self
            .preferences
            .host_family(family.unwrap_or(&self.preferences.default));
        if platform.cell_size().is_none()
            && matches!(&selected, FontFamily::Named(name) if self.registered_families.contains(name))
        {
            return None;
        }
        let use_default = family.is_none() && selected == FontFamily::default();
        Some((platform, (!use_default).then_some(selected)))
    }

    fn glyphs<'a>(
        &mut self,
        faces: &mut Vec<FontFace>,
        glyphs: impl Iterator<Item = &'a LayoutGlyph>,
        allow_notdef: bool,
        offset: impl Fn(usize) -> usize,
    ) -> Result<Vec<Glyph>> {
        let mut result = Vec::with_capacity(glyphs.size_hint().1.unwrap_or(0));
        for glyph in glyphs {
            if glyph.glyph_id == 0 && !allow_notdef {
                return Err(LayoutError::Node("glyph unavailable"));
            }
            if !glyph.x.is_finite() || !glyph.w.is_finite() {
                return Err(LayoutError::InvalidSize);
            }
            let weight = glyph.font_weight.0;
            let face = if let Some(index) = faces
                .iter()
                .position(|f| f.font.id() == glyph.font_id && f.weight() == weight)
            {
                index
            } else {
                let entry = self.faces.entry((glyph.font_id, weight));
                let resolved = match entry {
                    std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                    std::collections::hash_map::Entry::Vacant(entry) => {
                        let font = self
                            .fonts
                            .get_font(glyph.font_id, glyph.font_weight)
                            .ok_or(LayoutError::Node("font face unavailable"))?;
                        let index = self
                            .fonts
                            .db()
                            .face(glyph.font_id)
                            .expect("shaped face")
                            .index;
                        entry.insert(FontFace::new(font, index, weight))
                    }
                };
                faces.push(resolved.clone());
                faces.len() - 1
            };
            result.push(Glyph {
                face,
                start: offset(glyph.start),
                end: offset(glyph.end),
                id: glyph.glyph_id,
                font_size: px(glyph.font_size),
                vertical_align: match glyph.metadata {
                    1 => VerticalAlign::Top,
                    2 => VerticalAlign::Center,
                    3 => VerticalAlign::Bottom,
                    _ => VerticalAlign::Baseline,
                },
                rtl: glyph.level.is_rtl(),
                x: glyph.x,
                y: glyph.y,
                width: glyph.w,
                x_offset: glyph.x_offset,
                y_offset: glyph.y_offset,
            });
        }
        Ok(result)
    }

    fn apply_fallbacks(
        system: &mut FontSystem,
        preferences: &FamilyPreferences,
        buffer: &mut Buffer,
        primary: &Attrs<'_>,
        fallbacks: &[FontFamily],
    ) {
        use unicode_segmentation::UnicodeSegmentation;
        let fonts: Vec<_> = std::iter::once(primary.family)
            .chain(fallbacks.iter().map(|f| preferences.resolve(Some(f))))
            .filter_map(|family| {
                let db = system.db();
                let id = db.query(&fontdb::Query {
                    families: &[family],
                    weight: primary.weight,
                    style: primary.style,
                    stretch: primary.stretch,
                })?;
                let index = db.face(id)?.index;
                Some((family, system.get_font(id, primary.weight)?, index))
            })
            .collect();
        let coverage: Vec<_> = fonts
            .iter()
            .filter_map(|(family, font, index)| {
                Some((*family, ttf_parser::Face::parse(font.data(), *index).ok()?))
            })
            .collect();
        for line in &mut buffer.lines {
            let mut spans = line.attrs_list().clone();
            for (start, cluster) in line.text().grapheme_indices(true) {
                if let Some((family, _)) = coverage.iter().find(|(_, face)| {
                    cluster
                        .chars()
                        .filter(|c| !matches!(c, '\u{200d}' | '\u{fe0e}' | '\u{fe0f}'))
                        .all(|c| face.glyph_index(c).is_some())
                }) && *family != primary.family
                {
                    spans.add_span(
                        start..start + cluster.len(),
                        &primary.clone().family(*family),
                    );
                }
            }
            line.set_attrs_list(spans);
        }
    }

    fn marked_run(
        &mut self,
        buffer: &Buffer,
        faces: &mut Vec<FontFace>,
        run: &LayoutRun<'_>,
        allow_notdef: bool,
        source_offset: impl Fn(usize) -> usize,
    ) -> Result<(Vec<Glyph>, f32)> {
        // Glyphs may be in visual order. Shape the corresponding logical slice
        // with the original paragraph direction and the marker in the same line.
        let start = run.glyphs.iter().map(|g| g.start).min().unwrap_or(0);
        let end = run.glyphs.iter().map(|g| g.end).max().unwrap_or(start);
        let direction = if run.rtl { '\u{200f}' } else { '\u{200e}' };
        let mut marked =
            String::with_capacity(direction.len_utf8() + end - start + self.ellipsis.len());
        marked.push(direction);
        marked.push_str(&run.text[start..end]);
        marked.push_str(self.ellipsis);
        let original = &buffer.lines[run.line_i];
        let prefix = direction.len_utf8();
        let defaults = original.attrs_list().defaults();
        let mut attrs = cosmic_text::AttrsList::new(&defaults);
        for (range, span) in original.attrs_list().spans_iter() {
            let left = range.start.max(start);
            let right = range.end.min(end);
            if left < right {
                attrs.add_span(
                    prefix + left - start..prefix + right - start,
                    &span.as_attrs(),
                );
            }
        }
        if defaults.letter_spacing_opt.is_some() {
            // The synthetic direction mark must occupy no horizontal space.
            attrs.add_span(0..prefix, &defaults.letter_spacing(0.0));
        }
        let mut line = BufferLine::new(marked, LineEnding::None, attrs, Shaping::Advanced);
        line.set_align(original.align());
        let [layout] = line.layout(
            &mut self.fonts,
            buffer.metrics().font_size,
            buffer.size().0,
            Wrap::None,
            Ellipsize::End(EllipsizeHeightLimit::Lines(1)),
            None,
            buffer.tab_width(),
            buffer.hinting(),
        ) else {
            return Err(LayoutError::Node("invalid ellipsis layout"));
        };
        let visible = layout
            .glyphs
            .iter()
            .filter(|g| g.start >= prefix || g.start == g.end);
        let glyphs = self.glyphs(faces, visible, allow_notdef, |i| {
            source_offset((start + i.saturating_sub(prefix)).min(end))
        })?;
        Ok((glyphs, layout.w))
    }

    fn prepare(
        &mut self,
        text: &SharedString,
        style: TextStyle,
        paragraph: &ParagraphStyle,
    ) -> Result<PreparedText> {
        if self.fonts.db().is_empty() {
            return Err(LayoutError::Node("no fonts available"));
        }
        let mut buffer = Buffer::new_empty(cosmic_text::Metrics::new(
            style.size.get(),
            style.line_height.get(),
        ));
        let nowrap = matches!(paragraph.white_space, WhiteSpace::NoWrap | WhiteSpace::Pre);
        let collapsed = match paragraph.white_space {
            WhiteSpace::Normal | WhiteSpace::NoWrap => CollapsedText::new(text),
            _ => None,
        };
        let display = collapsed
            .as_ref()
            .map_or(text.as_str(), |c| c.display.as_str());
        buffer.set_wrap(if nowrap {
            Wrap::None
        } else {
            match paragraph.word_break {
                WordBreak::Normal => Wrap::WordOrGlyph,
                WordBreak::BreakAll => Wrap::Glyph,
            }
        });
        let family = self.preferences.resolve(paragraph.family.as_ref());
        let mut attrs = Attrs::new()
            .family(family)
            .weight(paragraph.weight)
            .style(paragraph.slant);
        if paragraph.letter_spacing != px(0.0) {
            attrs = attrs.letter_spacing(spacing_em(paragraph.letter_spacing, style.size.get())?);
        }
        if let Some(features) = &paragraph.features {
            for feature in features.iter() {
                attrs
                    .font_features
                    .set(cosmic_text::FeatureTag::new(&feature.tag), feature.value);
            }
        }
        buffer.set_text(
            display,
            &attrs,
            Shaping::Advanced,
            match paragraph.alignment {
                TextAlign::Start => None,
                TextAlign::End => Some(Align::End),
                TextAlign::Left => Some(Align::Left),
                TextAlign::Right => Some(Align::Right),
                TextAlign::Center => Some(Align::Center),
                TextAlign::Justify => Some(Align::Justified),
            },
        );
        let fallbacks = paragraph.fallbacks.as_deref().unwrap_or_default();
        if !fallbacks.is_empty() {
            Self::apply_fallbacks(
                &mut self.fonts,
                &self.preferences,
                &mut buffer,
                &attrs,
                fallbacks,
            );
        } else if family == cosmic_text::Family::Monospace {
            self.monospace.apply(self.fonts.db(), &mut buffer, &attrs);
        }
        self.counts.shapes += 1;
        Ok(PreparedText {
            buffer,
            collapsed,
            max_line_height: style.line_height,
            has_vertical_alignment: false,
        })
    }

    fn reflow(
        &mut self,
        prepared: &mut PreparedText,
        text: &SharedString,
        style: TextStyle,
        paragraph: &ParagraphStyle,
        width: Option<Pixels>,
        allow_notdef: bool,
    ) -> Result<Cached> {
        let max_line_height = prepared.max_line_height;
        let PreparedText {
            buffer, collapsed, ..
        } = prepared;
        let nowrap = matches!(paragraph.white_space, WhiteSpace::NoWrap | WhiteSpace::Pre);
        if nowrap {
            let limit = EllipsizeHeightLimit::Lines(1);
            buffer.set_ellipsize(match (width, paragraph.overflow) {
                (Some(_), TextOverflow::Ellipsis) => Ellipsize::End(limit),
                (Some(_), TextOverflow::EllipsisStart) => Ellipsize::Start(limit),
                (Some(_), TextOverflow::EllipsisMiddle) => Ellipsize::Middle(limit),
                _ => Ellipsize::None,
            });
        }
        let line_clamp = paragraph.line_clamp;
        let mark_overflow =
            !nowrap && paragraph.overflow == TextOverflow::Ellipsis && line_clamp.is_some();
        // One line of lookahead distinguishes an exact fit from hidden content.
        let height = line_clamp.map(|count| {
            (count.get().saturating_add(usize::from(mark_overflow)) as f32) * max_line_height.get()
        });
        buffer.set_size(width.map(Pixels::get), height);
        buffer.shape_until_scroll(&mut self.fonts, false);

        let mut faces = Vec::new();
        let mut lines = Vec::new();
        let mut content = Size::default();
        let limit = line_clamp.map_or(usize::MAX, NonZeroUsize::get);
        let mut width_independent = nowrap
            && paragraph.overflow == TextOverflow::Clip
            && matches!(paragraph.alignment, TextAlign::Start | TextAlign::Left);
        let mut runs = buffer.layout_runs().peekable();
        let mut source_line = 0;
        let mut source_start = 0;
        while lines.len() < limit {
            let Some(run) = runs.next() else { break };
            width_independent &= !run.rtl;
            let source_offset = |i: usize| collapsed.as_ref().map_or(i, |c| c.offsets[i]);
            let (glyphs, line_width) =
                if mark_overflow && lines.len() + 1 == limit && runs.peek().is_some() {
                    self.marked_run(buffer, &mut faces, &run, allow_notdef, source_offset)?
                } else {
                    (
                        self.glyphs(&mut faces, run.glyphs.iter(), allow_notdef, source_offset)?,
                        run.line_w,
                    )
                };
            content.width = content.width.max(extent(line_width)?);
            content.height = content.height.max(extent(run.line_top + run.line_height)?);
            while source_line < run.line_i {
                let previous = &buffer.lines[source_line];
                source_start += previous.text().len() + previous.ending().as_str().len();
                source_line += 1;
            }
            let mut line = Line {
                source_start,
                source_line: run.line_i,
                top: run.line_top,
                baseline: run.line_y,
                height: run.line_height,
                width: line_width,
                glyphs: glyphs.into(),
            };
            if prepared.has_vertical_alignment {
                line.align_glyphs(&faces);
            }
            lines.push(line);
        }
        let baseline = lines
            .first()
            .map(|l| extent(l.baseline.clamp(0.0, content.height.get())))
            .transpose()?;
        Ok(Cached {
            width,
            width_independent,
            paragraph: Rc::new(Paragraph {
                faces,
                text: text.clone(),
                style,
                lines,
                content,
                baseline,
                platform_raster: None,
            }),
        })
    }
}

struct PreparedText {
    has_vertical_alignment: bool,
    max_line_height: Pixels,
    buffer: Buffer,
    collapsed: Option<CollapsedText>,
}

impl PreparedText {
    fn apply_runs(
        &mut self,
        runs: &[FontRun],
        preferences: &FamilyPreferences,
        spacing: Pixels,
    ) -> Result<()> {
        self.has_vertical_alignment = runs
            .iter()
            .any(|r| r.vertical_align != VerticalAlign::Baseline);
        let base_size = self.buffer.metrics().font_size;
        self.max_line_height = runs
            .iter()
            .filter_map(|r| r.metrics)
            .fold(self.max_line_height, |height, metrics| {
                height.max(metrics.line_height)
            });
        let display_offset = |source| {
            self.collapsed.as_ref().map_or(source, |c| {
                c.offsets
                    .partition_point(|&offset| offset < source)
                    .min(c.display.len())
            })
        };
        let mut start = 0;
        let mut remaining = runs;
        for line in &mut self.buffer.lines {
            let end = start + line.text().len();
            remaining =
                &remaining[remaining.partition_point(|r| display_offset(r.range.end) <= start)..];
            let original = line.attrs_list();
            let mut attrs = original.clone();
            {
                let mut boundaries = original
                    .spans_iter()
                    .flat_map(|(r, _)| [r.start, r.end])
                    .peekable();
                for run in remaining
                    .iter()
                    .take_while(|r| display_offset(r.range.start) < end)
                {
                    let mut left = display_offset(run.range.start).max(start) - start;
                    let right = display_offset(run.range.end).min(end) - start;
                    // Preserve any explicit fallback face selected inside this run.
                    while left < right {
                        while boundaries.next_if(|&x| x <= left).is_some() {}
                        let stop = boundaries.peek().copied().unwrap_or(right).min(right);
                        let mut font = original
                            .get_span(left)
                            .metadata(run.vertical_align as usize);
                        if let Some(family) = &run.family {
                            font = font.family(preferences.resolve(Some(family)));
                        }
                        if let Some(weight) = run.weight {
                            font = font.weight(fontdb::Weight(weight));
                        }
                        if let Some(style) = run.style {
                            font = font.style(style.into());
                        }
                        if let Some(metrics) = run.metrics {
                            font = font.metrics(cosmic_text::Metrics::new(
                                metrics.size.get(),
                                metrics.line_height.get(),
                            ));
                        }
                        if run.letter_spacing.is_some()
                            || (run.metrics.is_some() && spacing != px(0.))
                        {
                            let size = run.metrics.map_or(base_size, |m| m.size.get());
                            font = font.letter_spacing(spacing_em(
                                run.letter_spacing.unwrap_or(spacing),
                                size,
                            )?);
                        }
                        attrs.add_span(left..stop, &font);
                        left = stop;
                    }
                }
            }
            line.set_attrs_list(attrs);
            start = end + line.ending().as_str().len();
        }
        Ok(())
    }
}

struct Cached {
    width: Option<Pixels>,
    width_independent: bool,
    paragraph: Rc<Paragraph>,
}

enum ParagraphCache {
    Current(VecDeque<Cached>),
    // Reuse a displayed layout without extending the lifetime of its text or glyphs.
    Edited {
        paragraph: Weak<Paragraph>,
        width: Option<Pixels>,
        width_independent: bool,
    },
}

impl Default for ParagraphCache {
    fn default() -> Self {
        Self::Current(VecDeque::new())
    }
}

impl ParagraphCache {
    fn last(&self) -> Option<&Cached> {
        match self {
            Self::Current(entries) => entries.back(),
            Self::Edited { .. } => None,
        }
    }

    fn insert(&mut self, shaped: Cached) {
        match self {
            Self::Current(entries) => {
                if entries.len() == CACHE_SLOTS {
                    entries.pop_front();
                }
                entries.push_back(shaped);
            }
            Self::Edited { .. } => *self = Self::Current(VecDeque::from([shaped])),
        }
    }
}

/// Retained text leaf with a bounded paragraph cache.
pub struct Text {
    pub(crate) runs: Option<std::sync::Arc<TextRuns>>,
    pub(crate) input: Option<Box<InputLabel>>,
    pub(crate) selection: Option<Box<SelectableLabel>>,
    engine: SharedEngine,
    content: SharedString,
    style: TextStyle,
    paragraph: ParagraphStyle,
    pub(crate) decorations: Option<Box<Decorations>>,
    cache: RefCell<ParagraphCache>,
    cache_enabled: bool,
}

pub(crate) struct InputLabel {
    pub(crate) source: crate::Signal<TextInputState>,
    pub(crate) selection_color: Option<crate::Rgba>,
    pub(crate) caret_color: Option<crate::Rgba>,
    pub(crate) caret_width: Pixels,
    pub(crate) cell_width: Option<Pixels>,
    pub(crate) host_draws_caret: bool,
    scroll: std::cell::Cell<Pixels>,
    scrolled_position: std::cell::Cell<Option<(usize, Pixels)>>,
}

#[derive(Clone, Copy)]
pub(crate) struct InputHorizontalScroll {
    pub(crate) offset: Pixels,
    pub(crate) limit: Pixels,
    pub(crate) width: Pixels,
}

impl Text {
    pub(crate) fn bind_input(
        &mut self,
        source: crate::Signal<TextInputState>,
        runs: Option<std::sync::Arc<TextRuns>>,
        cell_width: Option<Pixels>,
        host_draws_caret: bool,
    ) {
        self.runs = runs;
        self.input = Some(Box::new(InputLabel {
            source,
            selection_color: None,
            caret_color: None,
            caret_width: px(1.),
            cell_width,
            host_draws_caret,
            scroll: Default::default(),
            scrolled_position: Default::default(),
        }));
    }

    pub(crate) fn scroll_for_caret(
        &self,
        paragraph: &Paragraph,
        width: Pixels,
        position: usize,
    ) -> Option<InputHorizontalScroll> {
        let input = self.input.as_ref()?;
        if self.paragraph.white_space != WhiteSpace::Pre
            || self.paragraph.overflow != TextOverflow::Clip
        {
            return None;
        }
        let visible = width.saturating_sub(input.caret_width);
        let limit = paragraph.content.width.saturating_sub(visible);
        let mut left = input.scroll.get().min(limit);
        if input.scrolled_position.get() != Some((position, width)) {
            input.scrolled_position.set(None);
            if limit > px(0.)
                && let Some((x, _)) = paragraph.caret_position(position)
            {
                left = left.min(px(x)).max(px(x) - visible).max(px(0.)).min(limit);
            }
        }
        input.scroll.set(left);
        (limit > px(0.)).then_some(InputHorizontalScroll {
            offset: left,
            limit,
            width,
        })
    }

    pub(crate) fn scroll_input_horizontally(
        &self,
        presented: InputHorizontalScroll,
        current: usize,
        delta: Pixels,
    ) -> bool {
        let Some(input) = &self.input else {
            return false;
        };
        let next = (presented.offset + delta).max(px(0.)).min(presented.limit);
        if next == presented.offset {
            return false;
        }
        input
            .scrolled_position
            .set(Some((current, presented.width)));
        input.scroll.set(next);
        true
    }

    /// Creates a text leaf with the given font metrics.
    pub fn new(
        engine: SharedEngine,
        content: impl AsRef<str> + Into<SharedString>,
        style: TextStyle,
        cache_enabled: bool,
    ) -> Result<Self> {
        style.validate()?;
        Ok(Self {
            input: None,
            selection: None,
            runs: None,
            engine,
            content: content.into(),
            style,
            paragraph: ParagraphStyle::from_attributes(None, px(0.0)),
            decorations: None,
            cache: RefCell::default(),
            cache_enabled,
        })
    }

    /// Borrows the current UTF-8 source.
    pub fn content(&self) -> &str {
        &self.content
    }

    /// Replaces changed source text and releases its cached paragraphs.
    pub fn set_content(&mut self, content: impl AsRef<str> + Into<SharedString>) -> Result<()> {
        if self.content() != content.as_ref() {
            self.replace_content(content.into());
        }
        Ok(())
    }

    pub(crate) fn replace_content(&mut self, content: SharedString) {
        self.content = content;
        if let Some(sel) = &self.selection {
            sel.sync_text(self.content.clone());
        }
        let cache = self.cache.get_mut();
        if let Some(last) = cache.last()
            && last.paragraph.platform_raster.is_some()
            && last.paragraph.lines.len() > 1
            && self.runs.is_none()
            && self
                .engine
                .borrow()
                .platform
                .as_ref()
                .is_some_and(|p| p.cell_size().is_some())
        {
            *cache = ParagraphCache::Edited {
                paragraph: Rc::downgrade(&last.paragraph),
                width: last.width,
                width_independent: last.width_independent,
            };
        } else if matches!(cache, ParagraphCache::Current(_)) {
            *cache = ParagraphCache::default();
        }
        if let Some(input) = &self.input {
            input.scrolled_position.set(None);
        }
    }

    /// Applies changed font metrics and releases stale paragraphs.
    pub fn set_style(&mut self, style: TextStyle) -> Result<()> {
        style.validate()?;
        if self.style != style {
            self.style = style;
            self.release_cache();
        }
        Ok(())
    }

    /// Returns the current shaping metrics.
    pub fn style(&self) -> TextStyle {
        self.style
    }

    pub(crate) fn set_paragraph_style(
        &mut self,
        attributes: Option<&TextAttributes>,
        letter_spacing: Pixels,
    ) {
        let paragraph = ParagraphStyle::from_attributes(attributes, letter_spacing);
        if self.paragraph != paragraph {
            self.paragraph = paragraph;
            self.release_cache();
        }
    }

    /// Releases the node's paragraph cache.
    pub fn release_cache(&self) {
        *self.cache.borrow_mut() = ParagraphCache::default();
        if let Some(input) = &self.input {
            input.scrolled_position.set(None);
        }
    }

    /// Returns the cached paragraph count and estimated retained bytes.
    pub fn cache_usage(&self) -> (usize, usize) {
        let cache = self.cache.borrow();
        let ParagraphCache::Current(cache) = &*cache else {
            return (0, 0);
        };
        (
            cache.len(),
            cache.capacity() * std::mem::size_of::<Cached>()
                + cache
                    .iter()
                    .map(|c| c.paragraph.retained_bytes())
                    .sum::<usize>(),
        )
    }

    /// Resolves a paragraph for the requested width, reusing recently shaped text across widths.
    pub fn resolve(&self, query: Query) -> Result<Rc<Paragraph>> {
        let runs = self.runs.as_deref();
        self.resolve_runs(query, runs.map_or(&[], |r| r.fonts.as_slice()), false)
    }

    pub(crate) fn resolve_runs(
        &self,
        query: Query,
        runs: &[FontRun],
        require_cell_geometry: bool,
    ) -> Result<Rc<Paragraph>> {
        let width = match query {
            Query::Natural => None,
            Query::AtMost(w) | Query::Exact(w) => Some(w),
        };
        if width.is_some_and(|w| !w.is_extent()) {
            return Err(LayoutError::InvalidSize);
        }
        let mut engine = self.engine.borrow_mut();
        engine.counts.requests += 1;
        if let ParagraphCache::Current(cache) = &*self.cache.borrow()
            && let Some(cached) = cache
                .iter()
                .find(|c| c.width_independent || c.width == width)
        {
            engine.counts.hits += 1;
            return Ok(Rc::clone(&cached.paragraph));
        }
        if !runs.is_empty() {
            FontRun::validate(runs, &self.content)?;
        }
        let host_platform = engine
            .host_text(self.paragraph.family.as_ref())
            .or_else(|| {
                runs.iter()
                    .filter_map(|r| r.family.as_ref())
                    .find_map(|f| engine.host_text(Some(f)))
                    .map(|(platform, _)| {
                        let base = self
                            .paragraph
                            .family
                            .as_ref()
                            .map(|f| engine.preferences.host_family(f));
                        (platform, base)
                    })
            });
        if let Some((platform, family)) = host_platform {
            let shaped = self.resolve_platform(
                platform,
                family.as_ref(),
                &engine.preferences,
                width,
                runs,
                require_cell_geometry,
            )?;
            engine.counts.shapes += 1;
            let paragraph = Rc::clone(&shaped.paragraph);
            if self.cache_enabled {
                self.cache.borrow_mut().insert(shaped);
            }
            return Ok(paragraph);
        }
        let reusable = self.cache.borrow().last().and_then(|last| {
            let index = engine
                .recent_shapes
                .iter()
                .position(|(key, _)| key.as_ptr() == Rc::as_ptr(&last.paragraph))?;
            engine
                .recent_shapes
                .remove(index)
                .map(|(_, prepared)| prepared)
        });
        let mut prepared = match reusable {
            Some(prepared) => prepared,
            None => {
                let mut prepared = engine.prepare(&self.content, self.style, &self.paragraph)?;
                if !runs.is_empty() {
                    prepared.apply_runs(
                        runs,
                        &engine.preferences,
                        self.paragraph.letter_spacing,
                    )?;
                }
                prepared
            }
        };
        let allow_notdef = self.input.is_some() || engine.allow_missing_glyphs;
        let shaped = engine.reflow(
            &mut prepared,
            &self.content,
            self.style,
            &self.paragraph,
            width,
            allow_notdef,
        )?;
        if self.cache_enabled {
            if !shaped.width_independent {
                if engine.recent_shapes.len() == CACHE_SLOTS {
                    engine.recent_shapes.pop_front();
                }
                engine
                    .recent_shapes
                    .push_back((Rc::downgrade(&shaped.paragraph), prepared));
            }
            let paragraph = Rc::clone(&shaped.paragraph);
            self.cache.borrow_mut().insert(shaped);
            Ok(paragraph)
        } else {
            Ok(shaped.paragraph)
        }
    }

    fn resolve_platform(
        &self,
        platform: &dyn PlatformText,
        family: Option<&FontFamily>,
        preferences: &FamilyPreferences,
        width: Option<Pixels>,
        runs: &[FontRun],
        require_cell_geometry: bool,
    ) -> Result<Cached> {
        let style = &self.paragraph;
        let fallbacks = style.fallbacks.as_deref().unwrap_or_default();
        let fallbacks = if preferences.generics.is_empty() {
            Cow::Borrowed(fallbacks)
        } else {
            Cow::Owned(
                fallbacks
                    .iter()
                    .map(|family| preferences.host_family(family))
                    .collect::<Vec<_>>(),
            )
        };
        let collapsed = matches!(style.white_space, WhiteSpace::Normal | WhiteSpace::NoWrap)
            .then(|| CollapsedText::new(&self.content))
            .flatten();
        let text = collapsed
            .as_ref()
            .map_or(self.content.as_ref(), |c| c.display.as_str());
        let mapped_runs: Cow<'_, [FontRun]> = if runs.is_empty() {
            Cow::Borrowed(&[])
        } else if collapsed.is_none() && preferences.generics.is_empty() {
            Cow::Borrowed(runs)
        } else {
            let mut out = Vec::with_capacity(runs.len());
            for run in runs {
                let range = if let Some(c) = &collapsed {
                    let offsets = &c.offsets[..c.display.len()];
                    let start = offsets.partition_point(|&orig| orig < run.range.start);
                    let end = offsets.partition_point(|&orig| orig < run.range.end);
                    start..end
                } else {
                    run.range.clone()
                };
                if range.is_empty() {
                    continue;
                }
                let family = run.family.as_ref().map(|f| preferences.host_family(f));
                out.push(FontRun {
                    range,
                    family,
                    ..run.clone()
                });
            }
            Cow::Owned(out)
        };
        let needs_glyph_geometry = (require_cell_geometry && platform.cell_size().is_some())
            || self.input.is_some()
            || self.selection.is_some()
            || !runs.is_empty()
            || self.runs.as_ref().is_some_and(|r| !r.is_empty());
        let previous = match &*self.cache.borrow() {
            ParagraphCache::Edited {
                paragraph,
                width: old_width,
                width_independent,
            } if (*width_independent || *old_width == width) && self.runs.is_none() => {
                paragraph.upgrade()
            }
            _ => None,
        };
        let PlatformTextLayout { mut lines, raster } = platform.layout(PlatformTextRequest {
            previous: previous.as_deref(),
            text,
            style: self.style,
            width,
            family,
            fallbacks: &fallbacks,
            weight: style.weight.0,
            slant: style.font_style(),
            features: style.features.as_deref().unwrap_or_default(),
            letter_spacing: style.letter_spacing,
            alignment: style.alignment,
            line_clamp: style.line_clamp,
            white_space: style.white_space,
            word_break: style.word_break,
            overflow: style.overflow,
            editable: needs_glyph_geometry,
            runs: &mapped_runs,
        })?;
        let mut content = Size::default();
        for line in &mut lines {
            content.width = content.width.max(extent(line.width)?);
            content.height = content.height.max(extent(line.top + line.height)?);
            if let Some(c) = &collapsed {
                let start = line.source_start;
                let original_offset = |offset: usize| {
                    start
                        .checked_add(offset)
                        .and_then(|index| c.offsets.get(index).copied())
                        .ok_or(LayoutError::Node("invalid platform text source offset"))
                };
                line.source_start = original_offset(0)?;
                for glyph in Arc::make_mut(&mut line.glyphs) {
                    glyph.start = original_offset(glyph.start)? - line.source_start;
                    glyph.end = original_offset(glyph.end)? - line.source_start;
                }
            }
        }
        let baseline = lines
            .first()
            .map(|line| extent(line.baseline.clamp(0.0, content.height.get())))
            .transpose()?;
        Ok(Cached {
            width,
            width_independent: platform.cell_size().is_some()
                && style.white_space == WhiteSpace::Pre
                && style.overflow == TextOverflow::Clip
                && matches!(style.alignment, TextAlign::Start | TextAlign::Left),
            paragraph: Rc::new(Paragraph {
                faces: Vec::new(),
                text: self.content.clone(),
                style: self.style,
                lines,
                content,
                baseline,
                platform_raster: Some(raster),
            }),
        })
    }
}

impl LayoutNode for Text {
    fn measure(&mut self, _cx: &mut MeasureContext<'_, '_>, query: Query) -> Result<Metrics> {
        Ok(self.resolve(query)?.metrics(query))
    }

    fn layout(&mut self, _cx: &mut LayoutContext<'_, '_>, assigned: Size) -> Result<LayoutOutput> {
        let paragraph = self.resolve(Query::Exact(assigned.width))?;
        Ok(LayoutOutput {
            baseline: paragraph.baseline,
            content: paragraph.content,
        })
    }

    fn inspect(&self, _inline_width: Option<Pixels>) -> Option<crate::inspect::LayoutInspectInfo> {
        let editable = self.input.is_some();
        Some(crate::inspect::LayoutInspectInfo {
            kind: if editable {
                crate::inspect::InspectorNodeKind::TextInput
            } else {
                crate::inspect::InspectorNodeKind::Text
            },
            text_preview: crate::inspect::truncate_preview(&self.content),
            text_style: Some(crate::inspect::InspectorTextStyle {
                font_size: self.style.size,
                line_height: self.style.line_height,
                color: None,
                selectable: self.selection.is_some(),
                editable,
            }),
            ..Default::default()
        })
    }
}
