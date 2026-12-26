use super::{Line, Paragraph, TextInputState};
use crate::{
    Draw, NodeId, Pixels,
    layout::{Origin, Size},
    px,
};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

/// Insertion rectangle in logical pixels, relative to the paragraph or window that returned it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CaretBounds {
    /// Top-left corner of the caret.
    pub origin: Origin,
    /// Extent of the caret.
    pub size: Size,
}

/// Visible endpoints of the focused selection in logical window coordinates.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TextSelectionBounds {
    /// Bounds at the fixed endpoint, if it is visible.
    pub anchor: Option<CaretBounds>,
    /// Bounds at the moving endpoint or insertion point, if it is visible.
    pub head: Option<CaretBounds>,
}

#[derive(Clone, Copy)]
pub(crate) enum RangeBand {
    Line,
    Underline,
    Strikethrough,
}

struct Cluster<'a> {
    glyph: &'a super::Glyph,
    bytes: std::ops::Range<usize>,
    leading: f32,
    trailing: f32,
}

impl Cluster<'_> {
    fn x_at(&self, text: &str, byte: usize) -> f32 {
        if byte <= self.bytes.start {
            return self.leading;
        }
        if byte >= self.bytes.end {
            return self.trailing;
        }
        let text = &text[self.bytes.clone()];
        let offset = byte - self.bytes.start;
        let mut boundaries = text.grapheme_indices(true).peekable();
        let mut before = 0;
        while boundaries.next_if(|(i, _)| *i < offset).is_some() {
            before += 1;
        }
        let fraction = before as f32 / (before + boundaries.count()) as f32;
        self.leading + (self.trailing - self.leading) * fraction
    }
}

impl Line {
    pub(crate) fn closest_caret(&self, text: &str, x: f32) -> usize {
        let mut nearest = (f32::INFINITY, self.source_start);
        for Cluster {
            bytes,
            leading,
            trailing,
            ..
        } in self.caret_clusters()
        {
            if x > leading.min(trailing)
                && x < leading.max(trailing)
                && let Some(slice) = text.get(bytes.clone())
            {
                let fraction = (x - leading) / (trailing - leading);
                let index = (fraction * slice.graphemes(true).count() as f32).round() as usize;
                return slice
                    .grapheme_indices(true)
                    .nth(index)
                    .map_or(bytes.end, |(i, _)| bytes.start + i);
            }
            for (position, byte) in [(leading, bytes.start), (trailing, bytes.end)] {
                let distance = (x - position).abs();
                if distance < nearest.0 {
                    nearest = (distance, byte);
                }
            }
        }
        nearest.1
    }

    fn caret_clusters(&self) -> impl Iterator<Item = Cluster<'_>> {
        self.glyphs
            .chunk_by(|a, b| a.start == b.start && a.end == b.end)
            .filter_map(|glyphs| {
                let first = &glyphs[0];
                if first.start == first.end {
                    return None;
                }
                let (left, right) = glyphs
                    .iter()
                    .skip(1)
                    .fold((first.x, first.x + first.width), |(l, r), g| {
                        (l.min(g.x), r.max(g.x + g.width))
                    });
                let (leading, trailing) = if first.rtl {
                    (right, left)
                } else {
                    (left, right)
                };
                Some(Cluster {
                    glyph: first,
                    bytes: self.source_start + first.start..self.source_start + first.end,
                    leading,
                    trailing,
                })
            })
    }
}

impl Paragraph {
    /// Visits the visible rectangles of a UTF-8 source range in paragraph-local coordinates.
    /// A wrapped or bidirectional range can occupy multiple rectangles.
    pub fn visit_range_bounds(
        &self,
        range: Range<usize>,
        size: Size,
        mut visit: impl FnMut(Origin, Size),
    ) {
        if range.is_empty() || self.text.get(range.clone()).is_none() {
            return;
        }
        self.visit_ranges(
            std::slice::from_ref(&range),
            size,
            RangeBand::Line,
            |r| r,
            |_, at, size| visit(at, size),
        );
    }

    pub(crate) fn visit_ranges<T>(
        &self,
        runs: &[T],
        size: Size,
        band: RangeBand,
        range_of: impl Fn(&T) -> &Range<usize>,
        mut visit: impl FnMut(&T, Origin, Size),
    ) {
        for line in &self.lines {
            let top = px(line.top).max(px(0.));
            let bottom = px(line.top + line.height).min(size.height);
            if bottom <= top {
                continue;
            }
            let mut pending: Option<(usize, Range<f32>, Pixels, Pixels)> = None;
            let mut emit = |(index, span, top, bottom): (usize, Range<f32>, Pixels, Pixels)| {
                visit(
                    &runs[index],
                    Origin {
                        x: px(span.start),
                        y: top,
                    },
                    Size {
                        width: px(span.end - span.start),
                        height: bottom - top,
                    },
                );
            };
            for cluster in line.caret_clusters() {
                let (top, bottom) = match band {
                    RangeBand::Line => {
                        let (y, height) = cluster.glyph.band(line, &self.faces);
                        (px(y).max(px(0.)), px(y + height).min(size.height))
                    }
                    RangeBand::Underline | RangeBand::Strikethrough => {
                        let face = self.faces.get(cluster.glyph.face);
                        let (position, thickness) = match band {
                            RangeBand::Underline => face.map_or((-0.1, 1. / 16.), |f| f.underline),
                            _ => face.map_or((0.3, 1. / 16.), |f| f.strike),
                        };
                        let center = px(line.baseline + cluster.glyph.y)
                            - cluster.glyph.font_size * position;
                        let half = cluster.glyph.font_size * (thickness * 0.5);
                        (
                            (center - half).max(px(0.)),
                            (center + half).min(size.height),
                        )
                    }
                };
                if bottom <= top {
                    continue;
                }
                let first = runs.partition_point(|run| range_of(run).end <= cluster.bytes.start);
                for (i, run) in runs[first..].iter().enumerate() {
                    let range = range_of(run);
                    if range.start >= cluster.bytes.end {
                        break;
                    }
                    let a = cluster.x_at(&self.text, range.start);
                    let b = cluster.x_at(&self.text, range.end);
                    let start = a.min(b).max(0.);
                    let end = a.max(b).min(size.width.get());
                    if start >= end {
                        continue;
                    }
                    let index = first + i;
                    if let Some((last_index, last, y0, y1)) = &mut pending
                        && *last_index == index
                        && *y0 == top
                        && *y1 == bottom
                        && start <= last.end
                        && end >= last.start
                    {
                        last.start = last.start.min(start);
                        last.end = last.end.max(end);
                    } else if let Some(previous) = pending.replace((index, start..end, top, bottom))
                    {
                        emit(previous);
                    }
                }
            }
            if let Some(last) = pending {
                emit(last);
            }
        }
    }

    /// Returns the nearest insertion byte offset for a paragraph-local point.
    pub fn closest_caret(&self, point: Origin) -> Option<usize> {
        let y = point.y.get();
        let next = self.lines.partition_point(|line| line.top <= y);
        let (above, below) = self.lines.split_at(next);
        let line = match (above.last(), below.first()) {
            (Some(prev), Some(next)) if next.top - y < y - (prev.top + prev.height) => next,
            (Some(prev), _) => prev,
            (None, next) => next?,
        };
        Some(line.closest_caret(&self.text, point.x.get()))
    }

    /// Returns the UTF-8 byte offset of the character directly beneath a paragraph-local point,
    /// or `None` when the point lies outside all line/glyph boxes.
    pub fn character_at(&self, point: Origin) -> Option<usize> {
        self.character_range_at(point).map(|range| range.start)
    }

    pub(crate) fn character_range_at(&self, point: Origin) -> Option<std::ops::Range<usize>> {
        let x = point.x.get();
        let y = point.y.get();
        let line = self
            .lines
            .iter()
            .find(|line| y >= line.top && y < line.top + line.height)?;
        for Cluster {
            bytes,
            leading,
            trailing,
            ..
        } in line.caret_clusters()
        {
            let left = leading.min(trailing);
            let right = leading.max(trailing);
            if x >= left
                && x < right
                && let Some(slice) = self.text.get(bytes.clone())
            {
                let count = slice.graphemes(true).count().max(1);
                let fraction = ((x - leading) / (trailing - leading)).clamp(0.0, 0.9999);
                let index = ((fraction * count as f32).floor() as usize).min(count - 1);
                return slice
                    .grapheme_indices(true)
                    .nth(index)
                    .map(|(i, grapheme)| bytes.start + i..bytes.start + i + grapheme.len());
            }
        }
        None
    }

    /// Returns the paragraph-local caret rectangle at a UTF-8 byte boundary.
    /// A shared soft-wrap boundary belongs to the following line. The width must
    /// be positive and finite. Offsets outside the shaped text have no rectangle.
    pub fn caret_bounds(&self, offset: usize, width: Pixels) -> Option<CaretBounds> {
        if !self.text.is_char_boundary(offset) || !width.get().is_finite() || width <= px(0.) {
            return None;
        }
        let (_, x, line, glyph) = self.caret_line_and_x(offset)?;
        let (y, height) = glyph.map_or((line.top, line.height), |g| g.band(line, &self.faces));
        Some(CaretBounds {
            origin: Origin { x: px(x), y: px(y) },
            size: Size {
                width,
                height: px(height),
            },
        })
    }

    pub(crate) fn text_run_for_line(
        &self,
        line: &Line,
    ) -> (crate::SharedString, crate::semantics::TextRun) {
        let clusters: Vec<Cluster> = line.caret_clusters().collect();
        if clusters.is_empty() {
            return (
                crate::SharedString::from_static(""),
                crate::semantics::TextRun::default(),
            );
        }
        let min_start = clusters.iter().map(|c| c.bytes.start).min().unwrap_or(0);
        let max_end = clusters
            .iter()
            .map(|c| c.bytes.end)
            .max()
            .unwrap_or(min_start);
        let slice = self.text.get(min_start..max_end).unwrap_or("");
        let mut character_lengths = Vec::new();
        let mut character_positions = Vec::new();
        let mut character_widths = Vec::new();
        for (rel_start, grapheme) in slice.grapheme_indices(true) {
            let abs_start = min_start + rel_start;
            let abs_end = abs_start + grapheme.len();
            let cluster = clusters
                .iter()
                .find(|c| c.bytes.start <= abs_start && abs_start < c.bytes.end)
                .or_else(|| {
                    clusters
                        .iter()
                        .min_by_key(|c| abs_start.abs_diff(c.bytes.start))
                })
                .expect("non-empty clusters");
            let x0 = cluster.x_at(&self.text, abs_start);
            let x1 = cluster.x_at(&self.text, abs_end);
            character_lengths.push(grapheme.len() as u32);
            character_positions.push(x0.min(x1));
            character_widths.push((x1 - x0).abs());
        }
        let word_lengths = slice
            .split_word_bounds()
            .map(|word| word.graphemes(true).count() as u32)
            .collect();
        (
            crate::SharedString::from(slice.to_owned()),
            crate::semantics::TextRun {
                character_lengths,
                character_positions,
                character_widths,
                word_lengths,
            },
        )
    }

    pub(crate) fn caret_position(&self, offset: usize) -> Option<(f32, &Line)> {
        self.caret_line_and_x(offset)
            .map(|(_, x, line, _)| (x, line))
    }

    pub(crate) fn vertical_caret(
        &self,
        offset: usize,
        delta_lines: isize,
        preferred_x: Option<f32>,
    ) -> Option<(usize, f32)> {
        let (line_index, current_x, _, _) = self.caret_line_and_x(offset)?;
        let target_x = preferred_x.unwrap_or(current_x);
        let target_line = line_index.checked_add_signed(delta_lines)?;
        let line = self.lines.get(target_line)?;
        Some((line.closest_caret(&self.text, target_x), target_x))
    }

    fn caret_line_and_x(
        &self,
        offset: usize,
    ) -> Option<(usize, f32, &Line, Option<&super::Glyph>)> {
        // Wrapped rows can share a source offset. Search the whole logical
        // line in visual order so a wrap boundary keeps its caret affinity.
        let through = self
            .lines
            .partition_point(|line| line.source_start <= offset);
        let rows = &self.lines[..through];
        let source_line = rows.last()?.source_line;
        let first = rows.partition_point(|line| line.source_line < source_line);
        let mut end = None;
        for (index, line) in rows.iter().enumerate().skip(first) {
            if line.glyphs.is_empty() && offset == line.source_start {
                return Some((index, 0., line, None));
            }
            for cluster in line.caret_clusters() {
                if cluster.bytes.contains(&offset) {
                    return Some((
                        index,
                        cluster.x_at(&self.text, offset),
                        line,
                        Some(cluster.glyph),
                    ));
                }
                if offset == cluster.bytes.end {
                    end = Some((index, cluster.trailing, line, Some(cluster.glyph)));
                }
            }
        }
        end
    }
}

pub(crate) struct FrameCaret {
    label: NodeId,
    head: usize,
    anchor: usize,
    visible: bool,
    selected: Range<usize>,
    selection_color: crate::Rgba,
    caret_color: Option<crate::Rgba>,
    caret_width: Pixels,
    pub(crate) bounds: TextSelectionBounds,
}

impl FrameCaret {
    pub(crate) fn new(label: NodeId, input: &TextInputState, style: &super::InputLabel) -> Self {
        let selection = input.display_selection();
        let head = selection.map_or_else(|| input.reveal_offset(), |s| s.head);
        let anchor = selection.map_or(head, |s| s.anchor);
        Self {
            selected: head.min(anchor)..head.max(anchor),
            selection_color: style.selection_color.unwrap_or(crate::rgba(0x3684eb60)),
            caret_color: style.caret_color,
            caret_width: style.caret_width,
            label,
            head,
            anchor,
            visible: selection.is_some() && !style.host_draws_caret,
            bounds: TextSelectionBounds::default(),
        }
    }

    pub(crate) fn read_only(
        label: NodeId,
        anchor: usize,
        head: usize,
        selection_color: crate::Rgba,
    ) -> Self {
        Self {
            selected: head.min(anchor)..head.max(anchor),
            selection_color,
            caret_color: None,
            caret_width: px(1.),
            label,
            head,
            anchor,
            visible: false,
            bounds: TextSelectionBounds::default(),
        }
    }

    fn highlights(
        &self,
        paragraph: &Paragraph,
        origin: Origin,
        size: Size,
        clip: &Option<std::sync::Arc<crate::ContentClip>>,
    ) -> smallvec::SmallVec<[Draw; 1]> {
        let mut fills = smallvec::SmallVec::new();
        paragraph.visit_range_bounds(self.selected.clone(), size, |local, size| {
            let origin = Origin {
                x: origin.x + local.x,
                y: origin.y + local.y,
            };
            if clip.as_ref().is_none_or(|c| c.intersects(origin, size)) {
                fills.push(Draw::Fill {
                    origin,
                    size,
                    clip: clip.clone(),
                    fill: self.selection_color.into(),
                    corner_curve: Default::default(),
                    corner_radii: Default::default(),
                });
            }
        });
        fills
    }

    pub(crate) fn record(&mut self, id: NodeId, commands: &mut Vec<Draw>, start: usize) {
        if id != self.label {
            return;
        }
        let Some(offset) = commands[start..]
            .iter()
            .position(|c| matches!(c, Draw::Text { .. }))
        else {
            return;
        };
        let index = start + offset;
        let Draw::Text {
            paragraph,
            origin,
            size,
            clip,
            color,
            ..
        } = &commands[index]
        else {
            return;
        };
        let width = self.caret_width;
        let bounds_at = |byte| {
            paragraph
                .caret_bounds(byte, width)
                .and_then(|bounds| bounds.clipped(*origin, *size, clip.as_deref()))
        };
        let caret = bounds_at(self.head);
        self.bounds = TextSelectionBounds {
            anchor: if self.anchor == self.head {
                caret
            } else {
                bounds_at(self.anchor)
            },
            head: caret,
        };
        let caret_fill = self
            .caret_color
            .map(Into::into)
            .unwrap_or_else(|| color.clone().into());
        let marker = caret.filter(|_| self.visible).map(|bounds| Draw::Fill {
            clip: clip.clone(),
            origin: bounds.origin,
            size: bounds.size,
            fill: caret_fill,
            corner_curve: Default::default(),
            corner_radii: Default::default(),
        });
        if !self.selected.is_empty() && self.selection_color.alpha != 0 {
            let highlights = self.highlights(paragraph, *origin, *size, clip);
            commands.splice(index..index, highlights);
        }
        commands.extend(marker);
    }
}

pub(crate) enum FrameSelection {
    Single(FrameCaret),
    Scoped {
        carets: std::collections::HashMap<NodeId, FrameCaret>,
        anchor_label: NodeId,
        head_label: NodeId,
    },
}

impl FrameSelection {
    pub(crate) fn record(&mut self, id: NodeId, commands: &mut Vec<Draw>, start: usize) {
        match self {
            Self::Single(caret) => caret.record(id, commands, start),
            Self::Scoped { carets, .. } => {
                if let Some(caret) = carets.get_mut(&id) {
                    caret.record(id, commands, start);
                }
            }
        }
    }

    pub(crate) fn into_bounds(self) -> TextSelectionBounds {
        match self {
            Self::Single(caret) => caret.bounds,
            Self::Scoped {
                carets,
                anchor_label,
                head_label,
            } => TextSelectionBounds {
                anchor: carets.get(&anchor_label).and_then(|c| c.bounds.anchor),
                head: carets.get(&head_label).and_then(|c| c.bounds.head),
            },
        }
    }
}

impl CaretBounds {
    pub(crate) fn clipped(
        self,
        origin: Origin,
        size: Size,
        clip: Option<&crate::ContentClip>,
    ) -> Option<Self> {
        if self.origin.x > size.width {
            return None;
        }
        let width = self.size.width.min(size.width);
        let mut left = origin.x
            + self
                .origin
                .x
                .max(px(0.))
                .min(size.width.saturating_sub(width));
        let mut top = origin.y + self.origin.y;
        let mut right = left + width;
        let mut bottom = (top + self.size.height).min(origin.y + size.height);
        top = top.max(origin.y);
        if let Some(clip) = clip {
            if let Some(x) = &clip.x {
                left = left.max(x.start);
                right = right.min(x.end);
            }
            if let Some(y) = &clip.y {
                top = top.max(y.start);
                bottom = bottom.min(y.end);
            }
        }
        if right <= left || bottom <= top {
            return None;
        }
        Some(Self {
            origin: Origin { x: left, y: top },
            size: Size {
                width: right - left,
                height: bottom - top,
            },
        })
    }
}
