use std::{borrow::Cow, ops::Range};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

/// One grapheme in a logical line, with zero-based UTF-8 and display ranges.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CellSpan {
    /// Byte range within the line.
    pub bytes: Range<usize>,
    /// Columns occupied by this grapheme, including any tab expansion.
    pub columns: Range<usize>,
}

/// Visible text with a byte mapping for selections and syntax highlights.
#[derive(Debug)]
pub struct ClippedLine<'a> {
    text: Cow<'a, str>,
    map: ByteMap,
}

#[derive(Debug, Default)]
struct ByteMap {
    source: Range<usize>,
    // Only replacements that change the byte count affect subsequent offsets.
    replacements: Vec<(Range<usize>, usize)>,
}

impl ClippedLine<'_> {
    /// The visible slice with tabs and partial glyphs expanded to spaces.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Maps a source byte range at grapheme boundaries to bytes in [`Self::text`].
    /// Returns `None` when no part of the range is visible.
    pub fn map_range(&self, bytes: Range<usize>) -> Option<Range<usize>> {
        let start = bytes.start.max(self.map.source.start);
        let end = bytes.end.min(self.map.source.end);
        if start >= end {
            return None;
        }
        Some(self.offset(start)?..self.offset(end)?)
    }

    fn offset(&self, byte: usize) -> Option<usize> {
        let changes = &self.map.replacements;
        let i = changes.partition_point(|(span, _)| span.end <= byte);
        if changes.get(i).is_some_and(|(span, _)| byte > span.start) {
            return None;
        }
        let offset = match changes[..i].last() {
            Some((span, end)) => end + (byte - span.end),
            None => byte - self.map.source.start,
        };
        self.text.is_char_boundary(offset).then_some(offset)
    }
}

/// Fixed-grid measurement for a single logical line without its line ending.
#[derive(Clone, Copy, Debug)]
pub struct CellMetrics {
    tab_width: u16,
    wide_ambiguous: bool,
    override_width: Option<fn(&str) -> Option<usize>>,
}

impl PartialEq for CellMetrics {
    fn eq(&self, other: &Self) -> bool {
        self.tab_width == other.tab_width
            && self.wide_ambiguous == other.wide_ambiguous
            && match (self.override_width, other.override_width) {
                (Some(a), Some(b)) => std::ptr::fn_addr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
    }
}

impl Eq for CellMetrics {}

impl Default for CellMetrics {
    fn default() -> Self {
        Self::new(4)
    }
}

// Include the next byte so a combining mark cannot straddle the cut.
fn simple_prefix(line: &str, end: usize) -> bool {
    let bytes = &line.as_bytes()[..end.saturating_add(1).min(line.len())];
    bytes.is_ascii() && !bytes.contains(&b'\t')
}

impl CellMetrics {
    /// Places tab stops every `tab_width` columns, with a minimum interval of one.
    pub fn new(tab_width: u16) -> Self {
        Self {
            tab_width: tab_width.max(1),
            wide_ambiguous: false,
            override_width: None,
        }
    }

    /// Matches terminals that display East Asian ambiguous characters in two columns.
    pub fn wide_ambiguous(mut self, wide: bool) -> Self {
        self.wide_ambiguous = wide;
        self
    }

    /// Overrides non-ASCII grapheme widths. Return one or two columns, or
    /// `None` for Unicode measurement. Keep results stable for the view's lifetime.
    pub fn width_override(mut self, measure: fn(&str) -> Option<usize>) -> Self {
        self.override_width = Some(measure);
        self
    }

    pub(crate) fn advance(self, cluster: &str, column: usize) -> usize {
        if cluster == "\t" {
            let tab = usize::from(self.tab_width);
            tab - column % tab
        } else if cluster.len() == 1 {
            1
        } else if let Some(width @ 1..=2) = self.override_width.and_then(|f| f(cluster)) {
            width
        } else if self.wide_ambiguous {
            cluster.width_cjk().clamp(1, 2)
        } else {
            cluster.width().clamp(1, 2)
        }
    }

    /// Measures the complete line in terminal columns.
    pub fn width(self, line: &str) -> usize {
        if simple_prefix(line, line.len()) {
            return line.len();
        }
        self.spans(line).last().map_or(0, |s| s.columns.end)
    }

    /// Visits graphemes lazily, starting at column zero.
    pub fn spans(self, line: &str) -> impl Iterator<Item = CellSpan> + '_ {
        self.spans_from(line, (0, 0))
    }

    pub(super) fn spans_from(
        self,
        line: &str,
        (mut byte, mut column): (usize, usize),
    ) -> impl Iterator<Item = CellSpan> + '_ {
        std::iter::from_fn(move || {
            let rest = &line[byte..];
            // An ASCII pair has a boundary here. A non-ASCII mark can extend
            // the preceding character, so inspect the entire grapheme then.
            let bytes = rest.as_bytes();
            let cluster = if bytes.first()?.is_ascii() && bytes.get(1).is_none_or(u8::is_ascii) {
                &rest[..1]
            } else {
                rest.graphemes(true).next()?
            };
            let end = byte + cluster.len();
            let next = column + self.advance(cluster, column);
            let span = CellSpan {
                bytes: byte..end,
                columns: column..next,
            };
            (byte, column) = (end, next);
            Some(span)
        })
    }

    /// Maps a grapheme boundary to a column. Interior bytes and invalid offsets return `None`.
    pub fn column_at(self, line: &str, byte: usize) -> Option<usize> {
        if !line.is_char_boundary(byte) {
            return None;
        }
        if simple_prefix(line, byte) {
            return Some(byte);
        }
        self.column_from(line, byte, (0, 0))
    }

    fn column_from(self, line: &str, byte: usize, start: (usize, usize)) -> Option<usize> {
        if byte == start.0 {
            return Some(start.1);
        }
        let span = self.spans_from(line, start).find(|s| s.bytes.end >= byte)?;
        (byte == span.bytes.end).then_some(span.columns.end)
    }

    /// Maps every cell of a tab or wide grapheme to its first byte. Columns past the line map to its end.
    pub fn byte_at(self, line: &str, column: usize) -> usize {
        if simple_prefix(line, column) {
            return column.min(line.len());
        }
        self.byte_from(line, column, (0, 0))
    }

    fn byte_from(self, line: &str, column: usize, start: (usize, usize)) -> usize {
        self.spans_from(line, start)
            .find(|s| s.columns.end > column)
            .map_or(line.len(), |s| s.bytes.start)
    }

    /// Extracts the visible columns. Tabs and clipped halves of wide glyphs
    /// become spaces, preserving alignment when the slice is drawn at column zero.
    pub fn clip(self, line: &str, columns: Range<usize>) -> Cow<'_, str> {
        self.clipped(line, columns, None)
    }

    /// Clips once and retains the mapping for any number of source ranges.
    pub fn clip_mapped(self, line: &str, columns: Range<usize>) -> ClippedLine<'_> {
        let mut map = ByteMap::default();
        let text = self.clipped(line, columns, Some(&mut map));
        ClippedLine { text, map }
    }

    fn clipped<'a>(
        self,
        line: &'a str,
        columns: Range<usize>,
        map: Option<&mut ByteMap>,
    ) -> Cow<'a, str> {
        if columns.is_empty() {
            return Cow::Borrowed("");
        }
        let start = (!simple_prefix(line, columns.end)).then_some((0, 0));
        self.clip_from(line, columns, start, map)
    }

    fn clip_from<'a>(
        self,
        line: &'a str,
        columns: Range<usize>,
        checkpoint: Option<(usize, usize)>,
        mut map: Option<&mut ByteMap>,
    ) -> Cow<'a, str> {
        let Some(checkpoint) = checkpoint else {
            let source = columns.start.min(line.len())..columns.end.min(line.len());
            if let Some(map) = map {
                map.source = source.clone();
            }
            return Cow::Borrowed(&line[source]);
        };
        let mut start = 0;
        let mut end = 0;
        let mut out = String::new();
        for span in self.spans_from(line, checkpoint) {
            if span.columns.end <= columns.start {
                continue;
            }
            if end == 0 {
                start = span.bytes.start;
                if let Some(map) = &mut map {
                    map.source.start = start;
                }
            }
            end = span.bytes.end;
            let left = span.columns.start.max(columns.start);
            let right = span.columns.end.min(columns.end);
            if left != span.columns.start
                || right != span.columns.end
                || &line[span.bytes.clone()] == "\t"
            {
                out.push_str(&line[start..span.bytes.start]);
                out.extend(std::iter::repeat_n(' ', right - left));
                if span.bytes.len() != right - left
                    && let Some(map) = &mut map
                {
                    map.replacements.push((span.bytes, out.len()));
                }
                start = end;
            }
            if right == columns.end {
                break;
            }
        }
        if let Some(map) = map {
            map.source.end = end;
        }
        if out.is_empty() {
            Cow::Borrowed(&line[start..end])
        } else {
            out.push_str(&line[start..end]);
            Cow::Owned(out)
        }
    }

    /// Scans a line once for repeated scrolling and hit testing. Keep the result
    /// while the line is unchanged. Passing a String transfers its storage.
    pub fn index<'a>(self, line: impl Into<Cow<'a, str>>) -> IndexedLine<'a> {
        let text = line.into();
        let mut width = text.len();
        let checkpoints = (!simple_prefix(&text, text.len())).then(|| {
            // Only restart at grapheme boundaries, with the original column for tabs.
            const STRIDE: usize = 512;
            let mut points = Vec::with_capacity(text.len() / STRIDE);
            let mut next = STRIDE;
            for span in self.spans(&text) {
                if span.bytes.start >= next {
                    points.push((span.bytes.start, span.columns.start));
                    next = span.bytes.start + STRIDE;
                }
                width = span.columns.end;
            }
            points
        });
        IndexedLine {
            text,
            metrics: self,
            width,
            checkpoints,
        }
    }
}

/// An immutable logical line with a sparse index for repeated display queries.
pub struct IndexedLine<'a> {
    text: Cow<'a, str>,
    metrics: CellMetrics,
    width: usize,
    // None for ASCII without tabs. The origin is implicit for every line.
    checkpoints: Option<Vec<(usize, usize)>>,
}

impl IndexedLine<'_> {
    /// The original UTF-8 line, including tabs.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Total display columns, measured at construction.
    pub fn width(&self) -> usize {
        self.width
    }

    fn checkpoint(&self, before: impl FnMut(&(usize, usize)) -> bool) -> Option<(usize, usize)> {
        let points = self.checkpoints.as_ref()?;
        let i = points.partition_point(before);
        Some(points[..i].last().copied().unwrap_or((0, 0)))
    }

    /// Returns the display column at a grapheme boundary.
    pub fn column_at(&self, byte: usize) -> Option<usize> {
        if !self.text.is_char_boundary(byte) {
            return None;
        }
        if byte == self.text.len() {
            return Some(self.width);
        }
        match self.checkpoint(|&(b, _)| b <= byte) {
            Some(start) => self.metrics.column_from(&self.text, byte, start),
            None => Some(byte),
        }
    }

    /// Returns the first byte of the grapheme occupying this column, or the line end.
    pub fn byte_at(&self, column: usize) -> usize {
        if column >= self.width {
            return self.text.len();
        }
        match self.checkpoint(|&(_, c)| c <= column) {
            Some(start) => self.metrics.byte_from(&self.text, column, start),
            None => column,
        }
    }

    /// Extracts visible columns with the same edge handling as [`CellMetrics::clip`].
    pub fn clip(&self, columns: Range<usize>) -> Cow<'_, str> {
        self.clipped(columns, None)
    }

    /// Clips with source byte mapping, starting at the nearest indexed boundary.
    pub fn clip_mapped(&self, columns: Range<usize>) -> ClippedLine<'_> {
        let mut map = ByteMap::default();
        let text = self.clipped(columns, Some(&mut map));
        ClippedLine { text, map }
    }

    fn clipped(&self, columns: Range<usize>, map: Option<&mut ByteMap>) -> Cow<'_, str> {
        if columns.is_empty() || columns.start >= self.width {
            return Cow::Borrowed("");
        }
        let start = self.checkpoint(|&(_, c)| c <= columns.start);
        self.metrics.clip_from(&self.text, columns, start, map)
    }
}

/// A scrollable rectangle of display cells. Rows are supplied by the application,
/// which can number logical lines or already wrapped visual rows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CellViewport {
    /// First visible display column.
    pub left: usize,
    /// First visible document row.
    pub top: usize,
    /// Width in terminal cells.
    pub columns: u16,
    /// Height in terminal cells.
    pub rows: u16,
}

impl CellViewport {
    /// Starts at the document origin.
    pub fn new(columns: u16, rows: u16) -> Self {
        Self {
            columns,
            rows,
            ..Self::default()
        }
    }

    /// Range to pass to [`CellMetrics::clip`].
    pub fn visible_columns(self) -> Range<usize> {
        self.left..self.left.saturating_add(self.columns.into())
    }

    /// Limits the visible range to the document, including after a deletion.
    pub fn visible_rows(self, row_count: usize) -> Range<usize> {
        self.top.min(row_count)..self.top.saturating_add(self.rows.into()).min(row_count)
    }

    /// Scrolls only as far as necessary to reveal a cell on each nonempty axis.
    pub fn reveal(&mut self, column: usize, row: usize) {
        self.reveal_span(column..column, row);
    }

    /// Keeps a whole grapheme visible. An oversized span shows its leading
    /// cells, and an empty span reveals the caret at its start.
    pub fn reveal_span(&mut self, columns: Range<usize>, row: usize) {
        fn adjust(start: &mut usize, size: u16, target: usize, width: usize) {
            if size > 0 {
                let margin = usize::from(size).saturating_sub(width);
                *start = (*start).clamp(target.saturating_sub(margin), target);
            }
        }
        adjust(
            &mut self.left,
            self.columns,
            columns.start,
            columns.len().max(1),
        );
        adjust(&mut self.top, self.rows, row, 1);
    }

    /// Converts a document cell to a viewport-local cursor position.
    pub fn to_screen(self, column: usize, row: usize) -> Option<(u16, u16)> {
        let x = column.checked_sub(self.left)?;
        let y = row.checked_sub(self.top)?;
        (x < usize::from(self.columns) && y < usize::from(self.rows))
            .then_some((x as u16, y as u16))
    }

    /// Converts a viewport-local mouse position to a document cell.
    pub fn to_document(self, x: u16, y: u16) -> Option<(usize, usize)> {
        if x >= self.columns || y >= self.rows {
            return None;
        }
        Some((
            self.left.checked_add(x.into())?,
            self.top.checked_add(y.into())?,
        ))
    }
}
