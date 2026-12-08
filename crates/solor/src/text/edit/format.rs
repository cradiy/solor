use super::{FontRun, InkRun, TextRuns, splice_layer};
use crate::{FontFamily, Ink, Pixels, style::FontStyle, text::TextStyle};
use anyhow::{Context, Result, ensure};
use std::{
    ops::{Bound, Range, RangeBounds},
    sync::Arc,
};

/// A partial change to the font and paint of a text range.
/// Omitted properties retain their values. Pass `None` to inherit a property from the paragraph.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextFormat {
    weight: Option<Option<u16>>,
    family: Option<Option<FontFamily>>,
    style: Option<Option<FontStyle>>,
    metrics: Option<Option<TextStyle>>,
    spacing: Option<Option<Pixels>>,
    vertical_align: Option<crate::text::VerticalAlign>,
    foreground: Option<Option<Ink>>,
    background: Option<Option<Ink>>,
    underline: Option<Option<Ink>>,
    strikethrough: Option<Option<Ink>>,
}

macro_rules! property {
    ($method:ident, $field:ident, $ty:ty, $doc:literal) => {
        #[doc = $doc]
        pub fn $method(mut self, value: impl Into<Option<$ty>>) -> Self {
            self.$field = Some(value.into());
            self
        }
    };
}

impl TextFormat {
    property!(
        font_weight,
        weight,
        u16,
        "Sets the OpenType weight (1–1000)."
    );
    property!(
        font_family,
        family,
        FontFamily,
        "Sets the primary font family."
    );
    property!(
        font_style,
        style,
        FontStyle,
        "Sets the upright, italic or oblique face."
    );
    property!(
        metrics,
        metrics,
        TextStyle,
        "Sets em size and line height together."
    );
    property!(
        letter_spacing,
        spacing,
        Pixels,
        "Sets additional advance in logical pixels."
    );
    property!(foreground, foreground, Ink, "Sets the glyph ink.");
    property!(
        background,
        background,
        Ink,
        "Sets the highlight behind the glyphs."
    );

    property!(
        underline,
        underline,
        Ink,
        "Sets the underline ink, or clears the range underline."
    );
    property!(
        strikethrough,
        strikethrough,
        Ink,
        "Sets the strikethrough ink, or clears the range strikethrough."
    );

    /// Positions the selected clusters within each visual line.
    pub fn vertical_align(mut self, value: crate::text::VerticalAlign) -> Self {
        self.vertical_align = Some(value);
        self
    }

    /// Selects the italic face.
    pub fn italic(self) -> Self {
        self.font_style(FontStyle::Italic)
    }

    fn apply_font(&self, run: &mut FontRun) {
        if let Some(weight) = self.weight {
            run.weight = weight;
        }
        if let Some(family) = &self.family {
            run.family.clone_from(family);
        }
        if let Some(style) = self.style {
            run.style = style;
        }
        if let Some(metrics) = self.metrics {
            run.metrics = metrics;
        }
        if let Some(align) = self.vertical_align {
            run.vertical_align = align;
        }
        if let Some(spacing) = self.spacing {
            run.letter_spacing = spacing;
        }
    }

    fn update_font(&self, storage: &mut Option<Arc<TextRuns>>, range: &Range<usize>) {
        let fonts = storage
            .as_deref()
            .map_or(&[][..], |runs| runs.fonts.as_slice());
        // Include touching runs so a formatting change can rejoin the two boundary spans.
        let first = fonts.partition_point(|run| run.range.end < range.start);
        let last = fonts.partition_point(|run| run.range.start <= range.end);
        let mut replacement: Vec<FontRun> = Vec::new();
        let base = FontRun::default();
        let mut append = |span: Range<usize>, source: &FontRun| {
            if span.is_empty() {
                return;
            }
            let mut run = source.clone();
            if range.start <= span.start && span.end <= range.end {
                self.apply_font(&mut run);
            }
            if run.same_style(&base) {
                return;
            }
            if let Some(previous) = replacement.last_mut()
                && previous.range.end == span.start
                && previous.same_style(&run)
            {
                previous.range.end = span.end;
            } else {
                run.range = span;
                replacement.push(run);
            }
        };
        let mut cursor = range.start;
        for run in &fonts[first..last] {
            let start = run.range.start.max(range.start);
            let end = run.range.end.min(range.end);
            append(run.range.start..start, run);
            append(cursor..start, &base);
            append(start..end, run);
            append(end..run.range.end, run);
            cursor = end;
        }
        append(cursor..range.end, &base);
        if replacement != fonts[first..last] {
            let runs = Arc::make_mut(storage.get_or_insert_with(Arc::default));
            runs.fonts.splice(first..last, replacement);
            if runs.is_empty() {
                *storage = None;
            }
        }
    }
}

fn update_ink(
    storage: &mut Option<Arc<TextRuns>>,
    mut range: Range<usize>,
    ink: Option<Ink>,
    layer: fn(&mut TextRuns) -> &mut Vec<InkRun>,
) {
    if storage.is_none() && ink.is_none() {
        return;
    }
    let runs = Arc::make_mut(storage.get_or_insert_with(Arc::default));
    let layer = layer(runs);
    if let Some(ink) = &ink {
        // Include matching neighbors so adjacent edits produce a single paint span.
        let first = layer.partition_point(|run| run.range.end < range.start);
        if let Some(run) = layer.get(first)
            && run.range.start <= range.start
            && run.ink == *ink
        {
            range.start = run.range.start;
        }
        let last = layer.partition_point(|run| run.range.start <= range.end);
        if let Some(run) = layer[..last].last()
            && run.range.end >= range.end
            && run.ink == *ink
        {
            range.end = run.range.end;
        }
    }
    let replacement = ink.map(|ink| InkRun {
        range: 0..range.len(),
        ink,
    });
    splice_layer(
        layer,
        replacement.as_slice(),
        &range,
        range.len(),
        |r| &r.range,
        |r| &mut r.range,
    );
    if runs.is_empty() {
        *storage = None;
    }
}

pub(super) fn byte_range(text: &str, bounds: impl RangeBounds<usize>) -> Result<Range<usize>> {
    let next = |i: &usize| i.checked_add(1).context("text range overflow");
    let start = match bounds.start_bound() {
        Bound::Included(&i) => i,
        Bound::Excluded(i) => next(i)?,
        Bound::Unbounded => 0,
    };
    let end = match bounds.end_bound() {
        Bound::Included(i) => next(i)?,
        Bound::Excluded(&i) => i,
        Bound::Unbounded => text.len(),
    };
    ensure!(text.get(start..end).is_some(), "invalid UTF-8 text range");
    Ok(start..end)
}

pub(super) fn apply(
    text: &str,
    runs: &mut Option<Arc<TextRuns>>,
    bounds: impl RangeBounds<usize>,
    build: impl FnOnce(TextFormat) -> TextFormat,
) -> Result<()> {
    let range = byte_range(text, bounds)?;
    let format = build(TextFormat::default());
    format.validate()?;
    apply_format(runs, range, format);
    Ok(())
}

impl TextFormat {
    pub(super) fn validate(&self) -> Result<()> {
        let mut font = FontRun::default();
        self.apply_font(&mut font);
        Ok(font.validate_style()?)
    }
}

pub(super) fn apply_format(
    runs: &mut Option<Arc<TextRuns>>,
    range: Range<usize>,
    format: TextFormat,
) {
    let font_changes = format.weight.is_some()
        || format.family.is_some()
        || format.style.is_some()
        || format.metrics.is_some()
        || format.spacing.is_some()
        || format.vertical_align.is_some();
    if !range.is_empty() {
        if font_changes {
            format.update_font(runs, &range);
        }
        if let Some(ink) = format.foreground {
            update_ink(runs, range.clone(), ink, |r| &mut r.foregrounds);
        }
        if let Some(ink) = format.background {
            update_ink(runs, range.clone(), ink, |r| &mut r.backgrounds);
        }
        if let Some(ink) = format.underline {
            update_ink(runs, range.clone(), ink, |r| &mut r.underlines);
        }
        if let Some(ink) = format.strikethrough {
            update_ink(runs, range, ink, |r| &mut r.strikethroughs);
        }
    }
}
