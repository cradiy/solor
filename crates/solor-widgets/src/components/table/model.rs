//! Data structures, sorting, selection, column sizing, and key bindings for [`super::Table`].
use std::{
    cmp::Ordering,
    collections::{BTreeSet, HashSet},
    rc::Rc,
};

use anyhow::Result;
use solor::{
    Checked, Context, Pixels, ReadContext, SharedString, Signal,
    keyboard::{Key, Modifier, NamedKey, Shortcut},
    layout::Origin,
    px,
};

use crate::style::Part;

pub(super) const TABLE_PARTS: &[&str] = &[
    "header",
    "header_cell",
    "resize_handle",
    "row",
    "cell",
    "checkbox",
    "empty",
];

/// Sub-part selectors exposed by [`super::Table`] through [`crate::style::WidgetStyled::part`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TablePart {
    /// Sticky column header bar container.
    Header,
    /// Individual column header button/label container (`Role::ColumnHeader`).
    HeaderCell,
    /// Vertical drag-resize grip on the trailing edge of resizable column headers.
    ResizeHandle,
    /// Virtualized data row container (`Role::Row`).
    Row,
    /// Individual cell container inside a row (`Role::Cell`).
    Cell,
    /// Leading row or select-all header checkbox indicator.
    Checkbox,
    /// Centered placeholder rendered when no rows exist.
    Empty,
}

impl Part for TablePart {
    fn name(&self) -> &str {
        match self {
            Self::Header => "header",
            Self::HeaderCell => "header_cell",
            Self::ResizeHandle => "resize_handle",
            Self::Row => "row",
            Self::Cell => "cell",
            Self::Checkbox => "checkbox",
            Self::Empty => "empty",
        }
    }
}

/// Horizontal cell alignment inside a [`TableColumn`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TableAlign {
    /// Align cell content to the start/left edge (default).
    #[default]
    Left,
    /// Center cell content horizontally.
    Center,
    /// Align cell content to the end/right edge (recommended for numbers).
    Right,
}

/// Active sort order direction on a [`TableColumn`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TableSortDirection {
    /// Smallest/earliest values first.
    Ascending,
    /// Largest/latest values first.
    Descending,
}

/// Currently active column sort descriptor.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TableSort {
    /// Column identifier matching [`TableColumn::id`].
    pub column_id: SharedString,
    /// Sort direction applied to that column.
    pub direction: TableSortDirection,
}

impl TableSort {
    /// Creates an ascending sort descriptor for `column_id`.
    pub fn asc(column_id: impl Into<SharedString>) -> Self {
        Self {
            column_id: column_id.into(),
            direction: TableSortDirection::Ascending,
        }
    }

    /// Creates a descending sort descriptor for `column_id`.
    pub fn desc(column_id: impl Into<SharedString>) -> Self {
        Self {
            column_id: column_id.into(),
            direction: TableSortDirection::Descending,
        }
    }
}

/// Row selection policy for [`super::Table`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TableSelectionMode {
    /// Disables row selection (focus/navigation/checking may still operate).
    None,
    /// Allows at most one selected row (default).
    #[default]
    Single,
    /// Allows multiple selected rows via `Ctrl/Cmd+Click`, `Shift+Click`, and `Ctrl/Cmd+A`.
    Multiple,
}

/// Logical keyboard actions handled by [`super::Table`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TableAction {
    /// Move focus (and single selection when applicable) to the next enabled row.
    NextRow,
    /// Move focus (and single selection when applicable) to the previous enabled row.
    PreviousRow,
    /// Move focus to the first enabled row.
    FirstRow,
    /// Move focus to the last enabled row.
    LastRow,
    /// Select or toggle the currently focused row.
    Select,
    /// Activate the currently focused row (`on_activate`).
    Activate,
    /// Select all enabled rows when `selection_mode == TableSelectionMode::Multiple`.
    SelectAll,
    /// Toggle check state on the currently focused row in checkable mode.
    ToggleCheck,
}

pub(super) fn default_table_bindings() -> Vec<(Shortcut, TableAction)> {
    vec![
        (Key::ArrowDown.into(), TableAction::NextRow),
        (Key::ArrowUp.into(), TableAction::PreviousRow),
        (Key::Named(NamedKey::Home).into(), TableAction::FirstRow),
        (Key::Named(NamedKey::End).into(), TableAction::LastRow),
        (Key::Space.into(), TableAction::Select),
        (Key::Enter.into(), TableAction::Activate),
        (Key::A.with(Modifier::Secondary), TableAction::SelectAll),
    ]
}

/// Column configuration passed to [`super::Table::new`].
#[derive(Clone, Debug, PartialEq)]
pub struct TableColumn {
    /// Unique identifier matching [`TableSort::column_id`] and resize events.
    pub id: SharedString,
    /// Header label text.
    pub label: SharedString,
    /// Base width in logical pixels (defaults to `160px`, or minimum width when `flex` is set).
    pub width: Pixels,
    /// Minimum column width enforced during resize dragging (`64px` by default).
    pub min_width: Pixels,
    /// Optional maximum column width enforced during resize dragging.
    pub max_width: Option<Pixels>,
    /// Optional flex grow factor allowing the column to fill remaining table width until manually resized.
    pub flex: Option<f32>,
    /// Horizontal alignment for both header and body cells.
    pub align: TableAlign,
    /// Whether clicking the header cycles sorting (`false` by default).
    pub sortable: bool,
    /// Per-column override for [`super::Table::resizable_columns`].
    pub resizable: Option<bool>,
}

impl TableColumn {
    /// Creates a left-aligned column with `160px` default width and `64px` minimum width.
    pub fn new(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            width: px(160.0),
            min_width: px(64.0),
            max_width: None,
            flex: None,
            align: TableAlign::Left,
            sortable: false,
            resizable: None,
        }
    }

    /// Sets the fixed/initial column width (clamped to `>= 32px`).
    pub fn width(mut self, width: Pixels) -> Self {
        self.width = width.max(px(32.0));
        self
    }

    /// Sets the minimum allowed column width (`>= 32px`).
    pub fn min_width(mut self, min_width: Pixels) -> Self {
        self.min_width = min_width.max(px(32.0));
        self
    }

    /// Sets the maximum allowed column width.
    pub fn max_width(mut self, max_width: Pixels) -> Self {
        self.max_width = Some(max_width.max(px(32.0)));
        self
    }

    /// Enables flexible growth with weight `weight` to distribute remaining horizontal table width.
    pub fn flex(mut self, weight: f32) -> Self {
        self.flex = Some(weight.max(0.1));
        self
    }

    /// Sets horizontal cell alignment (`Left`, `Center`, or `Right`).
    pub fn align(mut self, align: TableAlign) -> Self {
        self.align = align;
        self
    }

    /// Enables or disables click-to-sort on this column header.
    pub fn sortable(mut self, sortable: bool) -> Self {
        self.sortable = sortable;
        self
    }

    /// Explicitly enables or disables trailing-edge drag resizing for this column.
    pub fn resizable(mut self, resizable: bool) -> Self {
        self.resizable = Some(resizable);
        self
    }
}

/// Single row entry rendered by [`super::Table`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableRow {
    /// Stable unique row identifier used for selection, checking, and virtualization keys.
    pub id: SharedString,
    /// Cell text strings indexed in column order.
    pub cells: Vec<SharedString>,
    /// Disables selection, activation, checking, and keyboard targeting on this row.
    pub disabled: bool,
}

impl TableRow {
    /// Creates a row with `id` and cell strings matching column order.
    pub fn new<S: Into<SharedString>>(
        id: impl Into<SharedString>,
        cells: impl IntoIterator<Item = S>,
    ) -> Self {
        Self {
            id: id.into(),
            cells: cells.into_iter().map(Into::into).collect(),
            disabled: false,
        }
    }

    /// Creates a row with `id` and empty cell strings (useful with custom `render_cell`).
    pub fn with_id(id: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            cells: Vec::new(),
            disabled: false,
        }
    }

    /// Marks this row as disabled or enabled.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

#[derive(Clone)]
enum ColumnsSource {
    Static(Rc<[TableColumn]>),
    Reactive(Signal<Vec<TableColumn>>),
}

/// Static or reactive column collection accepted by [`super::Table::new`].
#[derive(Clone)]
pub struct TableColumns(ColumnsSource);

impl TableColumns {
    pub(super) fn read(&self, r: &ReadContext<'_>) -> Result<Rc<[TableColumn]>> {
        Ok(match &self.0 {
            ColumnsSource::Static(cols) => Rc::clone(cols),
            ColumnsSource::Reactive(sig) => Rc::from(r.read(*sig)?.as_slice()),
        })
    }

    pub(super) fn read_in(&self, cx: &Context<'_>) -> Result<Rc<[TableColumn]>> {
        Ok(match &self.0 {
            ColumnsSource::Static(cols) => Rc::clone(cols),
            ColumnsSource::Reactive(sig) => Rc::from(cx.read(*sig)?.as_slice()),
        })
    }
}

/// Conversions into [`TableColumns`].
pub trait IntoTableColumns {
    /// Converts `self` into a static or reactive column list.
    fn into_table_columns(self) -> TableColumns;
}

impl IntoTableColumns for TableColumns {
    fn into_table_columns(self) -> TableColumns {
        self
    }
}

impl IntoTableColumns for Vec<TableColumn> {
    fn into_table_columns(self) -> TableColumns {
        TableColumns(ColumnsSource::Static(Rc::from(self)))
    }
}

impl IntoTableColumns for &[TableColumn] {
    fn into_table_columns(self) -> TableColumns {
        TableColumns(ColumnsSource::Static(Rc::from(self)))
    }
}

impl<const N: usize> IntoTableColumns for [TableColumn; N] {
    fn into_table_columns(self) -> TableColumns {
        TableColumns(ColumnsSource::Static(Rc::from(self)))
    }
}

impl IntoTableColumns for Rc<[TableColumn]> {
    fn into_table_columns(self) -> TableColumns {
        TableColumns(ColumnsSource::Static(self))
    }
}

impl IntoTableColumns for Signal<Vec<TableColumn>> {
    fn into_table_columns(self) -> TableColumns {
        TableColumns(ColumnsSource::Reactive(self))
    }
}

#[derive(Clone)]
enum RowsSource {
    Static(Rc<[TableRow]>),
    Reactive(Signal<Vec<TableRow>>),
}

/// Static or reactive row collection accepted by [`super::Table::new`].
#[derive(Clone)]
pub struct TableRows(RowsSource);

impl TableRows {
    pub(super) fn read(&self, r: &ReadContext<'_>) -> Result<Rc<[TableRow]>> {
        Ok(match &self.0 {
            RowsSource::Static(rows) => Rc::clone(rows),
            RowsSource::Reactive(sig) => Rc::from(r.read(*sig)?.as_slice()),
        })
    }

    pub(super) fn read_in(&self, cx: &Context<'_>) -> Result<Rc<[TableRow]>> {
        Ok(match &self.0 {
            RowsSource::Static(rows) => Rc::clone(rows),
            RowsSource::Reactive(sig) => Rc::from(cx.read(*sig)?.as_slice()),
        })
    }
}

/// Conversions into [`TableRows`].
pub trait IntoTableRows {
    /// Converts `self` into a static or reactive row list.
    fn into_table_rows(self) -> TableRows;
}

impl IntoTableRows for TableRows {
    fn into_table_rows(self) -> TableRows {
        self
    }
}

impl IntoTableRows for Vec<TableRow> {
    fn into_table_rows(self) -> TableRows {
        TableRows(RowsSource::Static(Rc::from(self)))
    }
}

impl IntoTableRows for &[TableRow] {
    fn into_table_rows(self) -> TableRows {
        TableRows(RowsSource::Static(Rc::from(self)))
    }
}

impl<const N: usize> IntoTableRows for [TableRow; N] {
    fn into_table_rows(self) -> TableRows {
        TableRows(RowsSource::Static(Rc::from(self)))
    }
}

impl IntoTableRows for Rc<[TableRow]> {
    fn into_table_rows(self) -> TableRows {
        TableRows(RowsSource::Static(self))
    }
}

impl IntoTableRows for Signal<Vec<TableRow>> {
    fn into_table_rows(self) -> TableRows {
        TableRows(RowsSource::Reactive(self))
    }
}

/// Live visual/interaction flags passed to custom [`super::Table::render_cell`] builders.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TableCellRenderState {
    /// Visible row index after sorting.
    pub row_index: usize,
    /// Column index in display order.
    pub col_index: usize,
    /// Whether this row is currently selected.
    pub selected: bool,
    /// Whether this row currently holds keyboard focus highlight.
    pub focused: bool,
    /// Whether this row is currently hovered.
    pub hovered: bool,
    /// Whether this row or the table itself is disabled.
    pub disabled: bool,
    /// Whether zebra striping applies to this row (`striped && row_index % 2 == 1`).
    pub striped: bool,
}

/// Context passed to custom [`super::Table::render_cell`] closures.
#[derive(Clone, Debug)]
pub struct TableCellContext {
    /// Identifier of the rendered row.
    pub row_id: SharedString,
    /// Identifier of the rendered column.
    pub column_id: SharedString,
    /// Resolved string value from [`TableRow::cells`] (empty if out of bounds).
    pub text: SharedString,
    /// Alignment configured on this column.
    pub align: TableAlign,
    /// Live state flags for this cell's row.
    pub state: TableCellRenderState,
}

/// Context passed to custom [`super::Table::render_header`] closures.
#[derive(Clone, Debug)]
pub struct TableHeaderContext {
    /// Column identifier.
    pub column_id: SharedString,
    /// Header label text.
    pub label: SharedString,
    /// Column index in display order.
    pub col_index: usize,
    /// Column alignment.
    pub align: TableAlign,
    /// Whether this column participates in sorting.
    pub sortable: bool,
    /// Current sort direction applied to this column, if any.
    pub sort: Option<TableSortDirection>,
}

/// Event payload emitted by [`super::Table::on_context_menu`].
#[derive(Clone, Debug, PartialEq)]
pub struct TableContextMenuEvent {
    /// Identifier of the secondary-clicked row.
    pub row_id: SharedString,
    /// Visible row index after sorting.
    pub row_index: usize,
    /// Pointer position relative to the view origin.
    pub position: Origin,
}

/// Cycles column sort state: `None -> Ascending -> Descending -> None` (new column starts `Ascending`).
pub(super) fn cycle_sort(
    current: Option<&TableSort>,
    column_id: &SharedString,
) -> Option<TableSort> {
    match current {
        Some(active) if active.column_id == *column_id => match active.direction {
            TableSortDirection::Ascending => Some(TableSort {
                column_id: column_id.clone(),
                direction: TableSortDirection::Descending,
            }),
            TableSortDirection::Descending => None,
        },
        _ => Some(TableSort {
            column_id: column_id.clone(),
            direction: TableSortDirection::Ascending,
        }),
    }
}

fn parse_sort_number(raw: &str) -> Option<f64> {
    let mut s = raw.trim();
    if let Some(rest) = s.strip_prefix('$').or_else(|| s.strip_prefix('+')) {
        s = rest.trim_start();
    }
    for suffix in ["%", "px", "ms"] {
        if let Some(rest) = s.strip_suffix(suffix) {
            s = rest.trim_end();
            break;
        }
    }
    if s.is_empty() {
        return None;
    }
    let val = s.parse::<f64>().ok()?;
    val.is_finite().then_some(val)
}

/// Compares two cell strings using natural numeric ordering when both parse cleanly as finite numbers,
/// otherwise falling back to ASCII case-insensitive lexical ordering with exact tiebreaker.
pub(super) fn compare_cell_text(a: &str, b: &str) -> Ordering {
    if let (Some(na), Some(nb)) = (parse_sort_number(a), parse_sort_number(b))
        && let Some(ord) = na.partial_cmp(&nb)
        && ord != Ordering::Equal
    {
        return ord;
    }
    let ci = a
        .bytes()
        .map(|byte| byte.to_ascii_lowercase())
        .cmp(b.bytes().map(|byte| byte.to_ascii_lowercase()));
    if ci != Ordering::Equal { ci } else { a.cmp(b) }
}

pub(super) fn sort_row_indices(
    rows: &[TableRow],
    columns: &[TableColumn],
    sort: Option<&TableSort>,
    manual: bool,
) -> Vec<usize> {
    let mut indices: Vec<usize> = (0..rows.len()).collect();
    if manual {
        return indices;
    }
    let Some(sort) = sort else {
        return indices;
    };
    let Some(col_idx) = columns.iter().position(|c| c.id == sort.column_id) else {
        return indices;
    };
    indices.sort_by(|&ia, &ib| {
        let ta = rows[ia].cells.get(col_idx).map_or("", SharedString::as_str);
        let tb = rows[ib].cells.get(col_idx).map_or("", SharedString::as_str);
        let ord = compare_cell_text(ta, tb);
        match sort.direction {
            TableSortDirection::Ascending => ord,
            TableSortDirection::Descending => ord.reverse(),
        }
    });
    indices
}

pub(super) fn clamp_column_width(col: &TableColumn, width: Pixels) -> Pixels {
    let lo = col.min_width.max(px(32.0));
    let mut w = width.max(lo);
    if let Some(hi) = col.max_width {
        w = w.min(hi.max(lo));
    }
    w
}

pub(super) fn step_enabled_row(
    ordered_indices: &[usize],
    rows: &[TableRow],
    current_row_id: Option<&SharedString>,
    delta: isize,
) -> Option<usize> {
    if ordered_indices.is_empty() {
        return None;
    }
    let is_enabled = |display_idx: usize| !rows[ordered_indices[display_idx]].disabled;
    if delta == isize::MIN {
        return (0..ordered_indices.len()).find(|&i| is_enabled(i));
    }
    if delta == isize::MAX {
        return (0..ordered_indices.len()).rfind(|&i| is_enabled(i));
    }

    let cur_pos =
        current_row_id.and_then(|id| ordered_indices.iter().position(|&r| rows[r].id == *id));

    match cur_pos {
        None => {
            if delta >= 0 {
                (0..ordered_indices.len()).find(|&i| is_enabled(i))
            } else {
                (0..ordered_indices.len()).rfind(|&i| is_enabled(i))
            }
        }
        Some(pos) if delta > 0 => (pos + 1..ordered_indices.len()).find(|&i| is_enabled(i)),
        Some(pos) if delta < 0 => (0..pos).rfind(|&i| is_enabled(i)),
        Some(pos) => is_enabled(pos).then_some(pos),
    }
}

pub(super) fn select_row_range(
    ordered_indices: &[usize],
    rows: &[TableRow],
    anchor_id: &SharedString,
    target_id: &SharedString,
) -> Vec<SharedString> {
    let Some(a) = ordered_indices
        .iter()
        .position(|&r| rows[r].id == *anchor_id)
    else {
        return vec![target_id.clone()];
    };
    let Some(b) = ordered_indices
        .iter()
        .position(|&r| rows[r].id == *target_id)
    else {
        return vec![target_id.clone()];
    };
    let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
    (lo..=hi)
        .filter_map(|i| {
            let row = &rows[ordered_indices[i]];
            (!row.disabled).then(|| row.id.clone())
        })
        .collect()
}

pub(super) fn header_check_state(rows: &[TableRow], checked: &BTreeSet<SharedString>) -> Checked {
    let mut enabled_total = 0usize;
    let mut enabled_checked = 0usize;
    for row in rows {
        if row.disabled {
            continue;
        }
        enabled_total += 1;
        if checked.contains(&row.id) {
            enabled_checked += 1;
        }
    }
    if enabled_total == 0 || enabled_checked == 0 {
        Checked::Unchecked
    } else if enabled_checked == enabled_total {
        Checked::Checked
    } else {
        Checked::Mixed
    }
}

pub(super) fn collect_enabled_row_ids(rows: &[TableRow]) -> BTreeSet<SharedString> {
    let mut set = BTreeSet::new();
    let mut seen = HashSet::new();
    for row in rows {
        if !row.disabled && seen.insert(row.id.clone()) {
            set.insert(row.id.clone());
        }
    }
    set
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cycle_sort_transitions_asc_desc_none_and_resets_on_new_column() {
        let name = SharedString::from("name");
        let age = SharedString::from("age");

        let s1 = cycle_sort(None, &name);
        assert_eq!(s1, Some(TableSort::asc("name")));

        let s2 = cycle_sort(s1.as_ref(), &name);
        assert_eq!(s2, Some(TableSort::desc("name")));

        let s3 = cycle_sort(s2.as_ref(), &name);
        assert_eq!(s3, None);

        let s4 = cycle_sort(s1.as_ref(), &age);
        assert_eq!(s4, Some(TableSort::asc("age")));
    }

    #[test]
    fn sort_row_indices_prefers_numeric_ordering_and_honors_manual_mode() {
        let cols = [
            TableColumn::new("name", "Name").sortable(true),
            TableColumn::new("count", "Count").sortable(true),
        ];
        let rows = [
            TableRow::new("r1", ["beta", "10"]),
            TableRow::new("r2", ["Alpha", "2"]),
            TableRow::new("r3", ["gamma", "$15"]),
        ];

        // Natural numeric sort puts "2" before "10" and "$15".
        let asc = sort_row_indices(&rows, &cols, Some(&TableSort::asc("count")), false);
        assert_eq!(asc, vec![1, 0, 2]);

        let desc = sort_row_indices(&rows, &cols, Some(&TableSort::desc("count")), false);
        assert_eq!(desc, vec![2, 0, 1]);

        // Case-insensitive lexical sort puts "Alpha" before "beta" and "gamma".
        let by_name = sort_row_indices(&rows, &cols, Some(&TableSort::asc("name")), false);
        assert_eq!(by_name, vec![1, 0, 2]);

        // Manual mode preserves source order regardless of sort descriptor.
        let manual = sort_row_indices(&rows, &cols, Some(&TableSort::desc("name")), true);
        assert_eq!(manual, vec![0, 1, 2]);
    }

    #[test]
    fn clamp_column_width_enforces_min_and_optional_max() {
        let col = TableColumn::new("c", "C")
            .min_width(px(72.0))
            .max_width(px(240.0));
        assert_eq!(clamp_column_width(&col, px(20.0)), px(72.0));
        assert_eq!(clamp_column_width(&col, px(150.0)), px(150.0));
        assert_eq!(clamp_column_width(&col, px(360.0)), px(240.0));
    }

    #[test]
    fn step_enabled_row_and_range_skip_disabled_rows() {
        let rows = [
            TableRow::new("r0", ["Zero"]).disabled(true),
            TableRow::new("r1", ["One"]),
            TableRow::new("r2", ["Two"]).disabled(true),
            TableRow::new("r3", ["Three"]),
        ];
        let ordered = vec![0, 1, 2, 3];

        assert_eq!(step_enabled_row(&ordered, &rows, None, isize::MIN), Some(1));
        assert_eq!(step_enabled_row(&ordered, &rows, None, isize::MAX), Some(3));
        assert_eq!(
            step_enabled_row(&ordered, &rows, Some(&SharedString::from("r1")), 1),
            Some(3)
        );
        assert_eq!(
            step_enabled_row(&ordered, &rows, Some(&SharedString::from("r3")), -1),
            Some(1)
        );

        assert_eq!(
            select_row_range(
                &ordered,
                &rows,
                &SharedString::from("r1"),
                &SharedString::from("r3"),
            ),
            vec![SharedString::from("r1"), SharedString::from("r3")]
        );
    }

    #[test]
    fn header_check_state_computes_tristate_ignoring_disabled_rows() {
        let rows = [
            TableRow::new("a", ["A"]),
            TableRow::new("b", ["B"]).disabled(true),
            TableRow::new("c", ["C"]),
        ];
        let mut checked = BTreeSet::new();
        assert_eq!(header_check_state(&rows, &checked), Checked::Unchecked);

        checked.insert(SharedString::from("a"));
        assert_eq!(header_check_state(&rows, &checked), Checked::Mixed);

        checked.insert(SharedString::from("c"));
        assert_eq!(header_check_state(&rows, &checked), Checked::Checked);
    }
}
