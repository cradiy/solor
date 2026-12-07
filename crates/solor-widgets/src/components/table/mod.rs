//! Virtualized data [`Table`] widget with sticky sortable & resizable headers,
//! single/multiple row selection, tri-state row checking, custom cell/header renderers,
//! independent vertical/horizontal scrollbar gutters, and customizable key bindings.
pub mod model;

use std::{
    cell::{Cell, RefCell},
    collections::{BTreeSet, HashMap},
    rc::Rc,
    time::{Duration, Instant},
};

use anyhow::Result;
use solor::{
    AbsoluteLength, AnyElement, Checked, Context, Fill, FocusHandle, IntoElement, Length,
    ListScrollHandle, Pixels, Pressable, ReadContext, Render, Rgba, ScrollAlignment, ScrollHandle,
    SharedString, Signal, Styled, Transition, TransitionProperty, component, div,
    keyboard::Shortcut,
    percent,
    pointer::PointerId,
    px, rgb,
    semantics::{Role, SemanticAction},
    style::{Align, Background, BorderStyle, Cursor, Display, Position, Property, TextAlign},
    text, uniform_list,
};

use super::{
    ThemedScrollbar,
    shared::{
        IntoSelectionValue, PatchValidationCache, SelectionValue, build_resolve_context,
        build_state_selector, focus_ring, key_context, read_dynamic_style, resolve_material_mode,
        resolve_with_layers, resolved_background, resolved_border_fill, resolved_color,
        resolved_opacity, resolved_px, validate_component_style,
    },
};
use crate::{
    icon::{BuiltinIcon, IconContext, WidgetIcons, resolve_icons},
    style::{MaterialMode, PartName, StylePatch, WidgetStyled},
    theme::{
        ControlSize, MaterialPreference, ResolveContext, StyleError, ThemeRuntime, ThemeScope,
        resolve_runtime, resolve_scope_stack,
    },
};

pub use model::{
    IntoTableColumns, IntoTableRows, TableAction, TableAlign, TableCellContext,
    TableCellRenderState, TableColumn, TableColumns, TableContextMenuEvent, TableHeaderContext,
    TablePart, TableRow, TableRows, TableSelectionMode, TableSort, TableSortDirection,
};
use model::{
    TABLE_PARTS, clamp_column_width, collect_enabled_row_ids, cycle_sort, default_table_bindings,
    header_check_state, select_row_range, sort_row_indices, step_enabled_row,
};

type SelectCallback = Rc<dyn Fn(SharedString, &mut Context<'_>) -> Result<()>>;
type SelectionChangeCallback = Rc<dyn Fn(Vec<SharedString>, &mut Context<'_>) -> Result<()>>;
type ActivateCallback = Rc<dyn Fn(SharedString, &mut Context<'_>) -> Result<()>>;
type SortChangeCallback = Rc<dyn Fn(Option<TableSort>, &mut Context<'_>) -> Result<()>>;
type ColumnResizeCallback = Rc<dyn Fn(SharedString, Pixels, &mut Context<'_>) -> Result<()>>;
type CheckChangeCallback = Rc<dyn Fn(BTreeSet<SharedString>, &mut Context<'_>) -> Result<()>>;
type ContextMenuCallback = Rc<dyn Fn(TableContextMenuEvent, &mut Context<'_>) -> Result<()>>;
type CellRenderer = Rc<dyn Fn(&TableCellContext, &mut Context<'_>) -> AnyElement>;
type HeaderRenderer = Rc<dyn Fn(&TableHeaderContext, &mut Context<'_>) -> AnyElement>;
type EmptyRenderer = Rc<dyn Fn(&mut Context<'_>) -> AnyElement>;
type ReadWidthsFn = Rc<dyn Fn(&Context<'_>) -> Result<HashMap<SharedString, Pixels>>>;
type ReadSortFn = Rc<dyn Fn(&Context<'_>) -> Result<Option<TableSort>>>;
type ReadSelectedFn = Rc<dyn Fn(&Context<'_>) -> Result<Vec<SharedString>>>;
type ReadCheckedFn = Rc<dyn Fn(&Context<'_>) -> Result<BTreeSet<SharedString>>>;
type ReadOrderedFn =
    Rc<dyn Fn(&Context<'_>) -> Result<(Rc<[TableColumn]>, Rc<[TableRow]>, Vec<usize>)>>;
type CommitSelectionFn =
    Rc<dyn Fn(Vec<SharedString>, Option<SharedString>, &mut Context<'_>) -> Result<()>>;

const CHECKBOX_COL_WIDTH_PX: f32 = 36.0;
const DOUBLE_CLICK_MAX_INTERVAL: Duration = Duration::from_millis(500);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct HeaderColKey {
    id: SharedString,
    label: SharedString,
    col_index: usize,
    align: TableAlign,
    sortable: bool,
    resizable: bool,
    has_flex: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct ColLayoutSpec {
    width: Length,
    min_width: Length,
    flex_grow: f32,
    flex_shrink: f32,
}

#[derive(Clone, Debug)]
struct ColumnResizeDrag {
    col_id: SharedString,
    col_spec: TableColumn,
    pointer_id: PointerId,
    start_x: f32,
    start_width: Pixels,
}

#[derive(Clone, Debug, PartialEq)]
struct TableChromeVisual {
    width: Length,
    height: Length,
    min_width: Length,
    min_height: Length,
    radius: AbsoluteLength,
    bg: Fill,
    border_width: Pixels,
    border_style: BorderStyle,
    border_fill: Fill,
    opacity: f32,
    outline_style: BorderStyle,
    outline_width: AbsoluteLength,
    outline_offset: AbsoluteLength,
    outline_color: Rgba,
    header_height: Pixels,
    header_bg: Fill,
    header_border_color: Rgba,
    resize_handle_w: Pixels,
    resize_handle_fg: Rgba,
    resize_border_fg: Rgba,
    row_height: Pixels,
    row_border_color: Rgba,
    row_focus_ring_color: Rgba,
    cell_px: Pixels,
    cell_font_size: Pixels,
    cell_font_weight: u16,
    cell_fg: Rgba,
    cell_disabled_fg: Rgba,
    empty_px: Pixels,
    empty_py: Pixels,
    empty_font_size: Pixels,
    empty_fg: Rgba,
    striped_bg: Rgba,
    animations_enabled: bool,
}

impl TableChromeVisual {
    fn error_fallback() -> Self {
        let err = rgb(0xb91c1c);
        Self {
            width: Length::from(px(640.0)),
            height: Length::from(px(320.0)),
            min_width: Length::from(px(200.0)),
            min_height: Length::from(px(120.0)),
            radius: px(8.0).into(),
            bg: Fill::Solid(rgb(0xffffff)),
            border_width: px(1.0),
            border_style: BorderStyle::Solid,
            border_fill: Fill::Solid(err),
            opacity: 1.0,
            outline_style: BorderStyle::None,
            outline_width: px(0.0).into(),
            outline_offset: px(0.0).into(),
            outline_color: Rgba::new(0, 0, 0, 0),
            header_height: px(36.0),
            header_bg: Fill::Solid(rgb(0xf0f0f0)),
            header_border_color: rgb(0xe7e9ee),
            resize_handle_w: px(6.0),
            resize_handle_fg: err,
            resize_border_fg: rgb(0xd9d9d9),
            row_height: px(34.0),
            row_border_color: rgb(0xe7e9ee),
            row_focus_ring_color: err,
            cell_px: px(12.0),
            cell_font_size: px(14.0),
            cell_font_weight: 400,
            cell_fg: rgb(0x202126),
            cell_disabled_fg: rgb(0x929292),
            empty_px: px(16.0),
            empty_py: px(28.0),
            empty_font_size: px(13.0),
            empty_fg: rgb(0x626c7b),
            striped_bg: Rgba::new(0, 0, 0, 6),
            animations_enabled: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct HeaderCellVisual {
    px: Pixels,
    gap: Pixels,
    bg: Fill,
    fg: Rgba,
    font_size: Pixels,
    font_weight: u16,
}

impl HeaderCellVisual {
    fn error_fallback() -> Self {
        Self {
            px: px(12.0),
            gap: px(6.0),
            bg: Fill::Solid(Rgba::new(0, 0, 0, 0)),
            fg: rgb(0x505866),
            font_size: px(12.5),
            font_weight: 600,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct RowVisual {
    bg: Fill,
    fg: Rgba,
    opacity: f32,
    outline_style: BorderStyle,
    outline_width: AbsoluteLength,
    outline_offset: AbsoluteLength,
    outline_color: Rgba,
}

impl RowVisual {
    fn error_fallback() -> Self {
        let transparent = Rgba::new(0, 0, 0, 0);
        Self {
            bg: Fill::Solid(transparent),
            fg: rgb(0x202126),
            opacity: 1.0,
            outline_style: BorderStyle::None,
            outline_width: px(0.0).into(),
            outline_offset: px(0.0).into(),
            outline_color: transparent,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct CheckboxVisual {
    size: Pixels,
    radius: AbsoluteLength,
    border_width: Pixels,
    border_fill: Fill,
    bg: Fill,
    fg: Rgba,
    opacity: f32,
}

impl CheckboxVisual {
    fn error_fallback() -> Self {
        Self {
            size: px(15.0),
            radius: px(4.0).into(),
            border_width: px(1.0),
            border_fill: Fill::Solid(rgb(0x8893a3)),
            bg: Fill::Solid(rgb(0xffffff)),
            fg: rgb(0xffffff),
            opacity: 1.0,
        }
    }
}

#[derive(Clone)]
struct TableStyleConfig {
    runtime: ThemeRuntime,
    ancestor_scopes: Rc<[ThemeScope]>,
    instance_scopes: Vec<ThemeScope>,
    variant: Option<String>,
    size_layer: Option<StylePatch>,
    instance_patch: StylePatch,
    validation_cache: PatchValidationCache,
    dynamic_patch: Option<Signal<StylePatch>>,
    material_pref: MaterialPreference,
}

impl TableStyleConfig {
    fn compute_chrome(
        &self,
        r: &ReadContext<'_>,
        disabled: bool,
        focus_visible: bool,
        header_h_override: Option<Pixels>,
        row_h_override: Option<Pixels>,
    ) -> Result<TableChromeVisual> {
        let state = r.read(self.runtime.state_signal())?;
        let material_mode = resolve_material_mode(r, self.runtime, self.material_pref)?;
        let dynamic_style = read_dynamic_style(r, self.dynamic_patch)?;

        let build = || -> std::result::Result<TableChromeVisual, StyleError> {
            let recipe = state.styles.recipe("table")?;
            if recipe
                .parts
                .iter()
                .any(|part| !TABLE_PARTS.contains(&part.as_str()))
            {
                return Err(StyleError::new("table.parts", "unsupported table part"));
            }
            let context =
                build_resolve_context(state, &self.ancestor_scopes, &self.instance_scopes)?;
            self.validation_cache.validate(
                state.revision,
                &self.instance_patch,
                &context,
                TABLE_PARTS,
            )?;
            if let Some(dynamic) = dynamic_style {
                dynamic.validate(&context, TABLE_PARTS)?;
            }

            let states = build_state_selector(disabled, false, false, focus_visible, false, false);
            let resolve = |part: Option<&str>, sel| {
                resolve_with_layers(
                    recipe,
                    self.variant.as_deref(),
                    material_mode,
                    self.size_layer.as_ref(),
                    &self.instance_patch,
                    dynamic_style,
                    &context,
                    sel,
                    part,
                )
            };

            let root = resolve(None, &states)?;
            let header = resolve(Some("header"), &states)?;
            let resize_handle = resolve(Some("resize_handle"), &states)?;
            let row = resolve(Some("row"), &states)?;
            let cell = resolve(Some("cell"), &states)?;
            let dis_states = build_state_selector(true, false, false, false, false, false);
            let cell_dis = resolve(Some("cell"), &dis_states)?;
            let empty = resolve(Some("empty"), &states)?;

            let (outline_style, outline_width, outline_offset, outline_color) =
                focus_ring(focus_visible, disabled, &root.focus_ring_color);

            let fg = resolved_color(&root.foreground, rgb(0x202126));
            let is_dark = state.store.mode() == "dark";
            let striped_bg = if is_dark {
                Rgba::new(255, 255, 255, 8)
            } else {
                Rgba::new(16, 24, 40, 8)
            };

            Ok(TableChromeVisual {
                width: match root.width {
                    crate::style::Resolved::Value(w) => Length::from(w),
                    _ => Length::from(px(640.0)),
                },
                height: match root.height {
                    crate::style::Resolved::Value(h) => Length::from(h),
                    _ => Length::from(px(320.0)),
                },
                min_width: match root.min_width {
                    crate::style::Resolved::Value(w) => Length::from(w),
                    _ => Length::from(px(200.0)),
                },
                min_height: match root.min_height {
                    crate::style::Resolved::Value(h) => Length::from(h),
                    _ => Length::from(px(120.0)),
                },
                radius: resolved_px(&root.radius, 8.0).into(),
                bg: resolved_background(&root, rgb(0xffffff)),
                border_width: resolved_px(&root.border_width, 1.0),
                border_style: root.border_style.unwrap_or(BorderStyle::Solid),
                border_fill: resolved_border_fill(&root, rgb(0xd9d9d9)),
                opacity: resolved_opacity(&root.opacity, 1.0),
                outline_style,
                outline_width,
                outline_offset,
                outline_color,
                header_height: header_h_override
                    .unwrap_or_else(|| resolved_px(&header.height, 36.0))
                    .max(px(20.0)),
                header_bg: resolved_background(&header, rgb(0xf0f0f0)),
                header_border_color: resolved_color(&header.border_color, rgb(0xe7e9ee)),
                resize_handle_w: resolved_px(&resize_handle.width, 6.0).max(px(4.0)),
                resize_handle_fg: resolved_color(&resize_handle.background, rgb(0x1677ff)),
                resize_border_fg: resolved_color(&resize_handle.border_color, rgb(0xd9d9d9)),
                row_height: row_h_override
                    .unwrap_or_else(|| resolved_px(&row.height, 34.0))
                    .max(px(20.0)),
                row_border_color: resolved_color(&row.border_color, rgb(0xe7e9ee)),
                row_focus_ring_color: resolved_color(&row.focus_ring_color, rgb(0x2866c7)),
                cell_px: resolved_px(&cell.padding_left, 12.0),
                cell_font_size: resolved_px(&cell.font_size, 14.0),
                cell_font_weight: cell.font_weight.unwrap_or(400),
                cell_fg: resolved_color(&cell.foreground, fg),
                cell_disabled_fg: resolved_color(&cell_dis.foreground, rgb(0x929292)),
                empty_px: resolved_px(&empty.padding_left, 16.0),
                empty_py: resolved_px(&empty.padding_top, 28.0),
                empty_font_size: resolved_px(&empty.font_size, 13.0),
                empty_fg: resolved_color(&empty.foreground, rgb(0x626c7b)),
                striped_bg,
                animations_enabled: !state.reduced_motion,
            })
        };

        Ok(build().unwrap_or_else(|_| TableChromeVisual::error_fallback()))
    }

    fn compute_header_cell(
        &self,
        r: &ReadContext<'_>,
        disabled: bool,
        hovered: bool,
        pressed: bool,
    ) -> Result<HeaderCellVisual> {
        let state = r.read(self.runtime.state_signal())?;
        let material_mode = resolve_material_mode(r, self.runtime, self.material_pref)?;
        let dynamic_style = read_dynamic_style(r, self.dynamic_patch)?;

        let build = || -> std::result::Result<HeaderCellVisual, StyleError> {
            let recipe = state.styles.recipe("table")?;
            let context =
                build_resolve_context(state, &self.ancestor_scopes, &self.instance_scopes)?;
            let states = build_state_selector(
                disabled,
                !disabled && hovered,
                !disabled && pressed,
                false,
                false,
                false,
            );
            let hc = resolve_with_layers(
                recipe,
                self.variant.as_deref(),
                material_mode,
                self.size_layer.as_ref(),
                &self.instance_patch,
                dynamic_style,
                &context,
                &states,
                Some("header_cell"),
            )?;

            Ok(HeaderCellVisual {
                px: resolved_px(&hc.padding_left, 12.0),
                gap: resolved_px(&hc.gap, 6.0),
                bg: resolved_background(&hc, Rgba::new(0, 0, 0, 0)),
                fg: resolved_color(&hc.foreground, rgb(0x505866)),
                font_size: resolved_px(&hc.font_size, 12.5),
                font_weight: hc.font_weight.unwrap_or(600),
            })
        };

        Ok(build().unwrap_or_else(|_| HeaderCellVisual::error_fallback()))
    }

    #[allow(clippy::too_many_arguments)]
    fn compute_row(
        &self,
        r: &ReadContext<'_>,
        disabled: bool,
        hovered: bool,
        selected: bool,
        focused_row: bool,
        striped_tint: Option<Rgba>,
    ) -> Result<RowVisual> {
        let state = r.read(self.runtime.state_signal())?;
        let material_mode = resolve_material_mode(r, self.runtime, self.material_pref)?;
        let dynamic_style = read_dynamic_style(r, self.dynamic_patch)?;

        let build = || -> std::result::Result<RowVisual, StyleError> {
            let recipe = state.styles.recipe("table")?;
            let context =
                build_resolve_context(state, &self.ancestor_scopes, &self.instance_scopes)?;
            let states = build_state_selector(
                disabled,
                !disabled && hovered,
                false,
                !disabled && focused_row,
                selected,
                false,
            );
            let row = resolve_with_layers(
                recipe,
                self.variant.as_deref(),
                material_mode,
                self.size_layer.as_ref(),
                &self.instance_patch,
                dynamic_style,
                &context,
                &states,
                Some("row"),
            )?;
            let cell = resolve_with_layers(
                recipe,
                self.variant.as_deref(),
                material_mode,
                self.size_layer.as_ref(),
                &self.instance_patch,
                dynamic_style,
                &context,
                &states,
                Some("cell"),
            )?;

            let transparent = Rgba::new(0, 0, 0, 0);
            let bg = if !selected
                && !hovered
                && let Some(tint) = striped_tint
            {
                Fill::Solid(tint)
            } else {
                resolved_background(&row, transparent)
            };
            let (outline_style, outline_width, outline_offset, outline_color) =
                if focused_row && !disabled {
                    (
                        BorderStyle::Solid,
                        px(1.5).into(),
                        px(-2.0).into(),
                        resolved_color(&row.focus_ring_color, rgb(0x2866c7)),
                    )
                } else {
                    (
                        BorderStyle::None,
                        px(0.0).into(),
                        px(0.0).into(),
                        transparent,
                    )
                };

            Ok(RowVisual {
                bg,
                fg: resolved_color(&cell.foreground, rgb(0x202126)),
                opacity: resolved_opacity(&row.opacity, 1.0),
                outline_style,
                outline_width,
                outline_offset,
                outline_color,
            })
        };

        Ok(build().unwrap_or_else(|_| RowVisual::error_fallback()))
    }

    fn compute_checkbox(
        &self,
        r: &ReadContext<'_>,
        disabled: bool,
        hovered: bool,
        checked: Checked,
    ) -> Result<CheckboxVisual> {
        let state = r.read(self.runtime.state_signal())?;
        let material_mode = resolve_material_mode(r, self.runtime, self.material_pref)?;
        let dynamic_style = read_dynamic_style(r, self.dynamic_patch)?;

        let build = || -> std::result::Result<CheckboxVisual, StyleError> {
            let recipe = state.styles.recipe("table")?;
            let context =
                build_resolve_context(state, &self.ancestor_scopes, &self.instance_scopes)?;
            let states = build_state_selector(
                disabled,
                !disabled && hovered,
                false,
                false,
                checked == Checked::Checked,
                checked == Checked::Mixed,
            );
            let cb = resolve_with_layers(
                recipe,
                self.variant.as_deref(),
                material_mode,
                self.size_layer.as_ref(),
                &self.instance_patch,
                dynamic_style,
                &context,
                &states,
                Some("checkbox"),
            )?;

            Ok(CheckboxVisual {
                size: resolved_px(&cb.width, 15.0),
                radius: resolved_px(&cb.radius, 4.0).into(),
                border_width: resolved_px(&cb.border_width, 1.0),
                border_fill: resolved_border_fill(&cb, rgb(0x8893a3)),
                bg: resolved_background(&cb, rgb(0xffffff)),
                fg: resolved_color(&cb.foreground, rgb(0xffffff)),
                opacity: resolved_opacity(&cb.opacity, 1.0),
            })
        };

        Ok(build().unwrap_or_else(|_| CheckboxVisual::error_fallback()))
    }
}

fn table_size_patch(size: ControlSize) -> Option<StylePatch> {
    match size {
        ControlSize::Sm => Some(
            StylePatch::default()
                .part(PartName("header".into()), |s| s.h(px(30.0)))
                .part(PartName("header_cell".into()), |s| {
                    s.px(px(8.0)).text_size(px(11.5))
                })
                .part(PartName("row".into()), |s| s.h(px(26.0)))
                .part(PartName("cell".into()), |s| {
                    s.px(px(8.0)).text_size(px(12.5))
                }),
        ),
        ControlSize::Md => None,
        ControlSize::Lg => Some(
            StylePatch::default()
                .part(PartName("header".into()), |s| s.h(px(42.0)))
                .part(PartName("row".into()), |s| s.h(px(42.0)))
                .part(PartName("cell".into()), |s| {
                    s.px(px(14.0)).text_size(px(14.0))
                }),
        ),
    }
}

fn align_flex(align: TableAlign) -> (Align, TextAlign) {
    match align {
        TableAlign::Left => (Align::Start, TextAlign::Left),
        TableAlign::Center => (Align::Center, TextAlign::Center),
        TableAlign::Right => (Align::End, TextAlign::Right),
    }
}

fn justify_for_align(align: TableAlign) -> solor::style::Distribution {
    match align {
        TableAlign::Left => solor::style::Distribution::Start,
        TableAlign::Center => solor::style::Distribution::Center,
        TableAlign::Right => solor::style::Distribution::End,
    }
}

fn compute_col_layout(col: &TableColumn, widths: &HashMap<SharedString, Pixels>) -> ColLayoutSpec {
    if let Some(&custom) = widths.get(&col.id) {
        let clamped = clamp_column_width(col, custom);
        ColLayoutSpec {
            width: Length::from(clamped),
            min_width: Length::from(clamped),
            flex_grow: 0.0,
            flex_shrink: 0.0,
        }
    } else if let Some(flex) = col.flex {
        let min_w = col.min_width.max(px(32.0));
        ColLayoutSpec {
            width: Length::Auto,
            min_width: Length::from(min_w),
            flex_grow: flex.max(0.1),
            flex_shrink: 1.0,
        }
    } else {
        let w = clamp_column_width(col, col.width);
        ColLayoutSpec {
            width: Length::from(w),
            min_width: Length::from(w),
            flex_grow: 0.0,
            flex_shrink: 0.0,
        }
    }
}

/// Virtualized multi-column data table supporting sorting, resizable columns, selection,
/// tri-state row checking, custom cell/header renderers, and keyboard navigation.
#[derive(Clone)]
pub struct Table {
    columns: TableColumns,
    rows: TableRows,
    row_height: Option<Pixels>,
    header_height: Option<Pixels>,
    show_header: bool,
    striped: Property<bool>,
    column_borders: bool,
    resizable_columns: bool,
    column_widths: Option<Signal<HashMap<SharedString, Pixels>>>,
    on_column_resize: Option<ColumnResizeCallback>,
    sort: Option<Signal<Option<TableSort>>>,
    default_sort: Option<TableSort>,
    manual_sorting: bool,
    on_sort_change: Option<SortChangeCallback>,
    selection_mode: TableSelectionMode,
    selected_id: Option<SelectionValue>,
    selected_ids: Option<Signal<Vec<SharedString>>>,
    default_selected: Vec<SharedString>,
    on_select: Option<SelectCallback>,
    on_selection_change: Option<SelectionChangeCallback>,
    on_activate: Option<ActivateCallback>,
    on_context_menu: Option<ContextMenuCallback>,
    checkable: bool,
    checked_ids: Option<Signal<BTreeSet<SharedString>>>,
    default_checked: BTreeSet<SharedString>,
    on_check_change: Option<CheckChangeCallback>,
    render_cell: Option<CellRenderer>,
    render_header: Option<HeaderRenderer>,
    empty_text: Property<SharedString>,
    render_empty: Option<EmptyRenderer>,
    accessible_label: Property<SharedString>,
    disabled: Property<bool>,
    scroll_handle: Option<ListScrollHandle>,
    horizontal_scroll_handle: Option<ScrollHandle>,
    show_scrollbar: bool,
    focus_handle: Option<FocusHandle>,
    key_bindings: Vec<(Shortcut, TableAction)>,
    icons: WidgetIcons,
    size: Option<ControlSize>,
    variant: Option<String>,
    style: StylePatch,
    dynamic_style: Option<Signal<StylePatch>>,
    scopes: Vec<ThemeScope>,
    theme: Option<ThemeRuntime>,
    material: MaterialPreference,
}

impl Table {
    /// Creates a virtualized data table from static or reactive `columns` and `rows`.
    pub fn new(columns: impl IntoTableColumns, rows: impl IntoTableRows) -> Self {
        Self {
            columns: columns.into_table_columns(),
            rows: rows.into_table_rows(),
            row_height: None,
            header_height: None,
            show_header: true,
            striped: Property::from(false),
            column_borders: false,
            resizable_columns: false,
            column_widths: None,
            on_column_resize: None,
            sort: None,
            default_sort: None,
            manual_sorting: false,
            on_sort_change: None,
            selection_mode: TableSelectionMode::Single,
            selected_id: None,
            selected_ids: None,
            default_selected: Vec::new(),
            on_select: None,
            on_selection_change: None,
            on_activate: None,
            on_context_menu: None,
            checkable: false,
            checked_ids: None,
            default_checked: BTreeSet::new(),
            on_check_change: None,
            render_cell: None,
            render_header: None,
            empty_text: Property::from(SharedString::from_static("No data")),
            render_empty: None,
            accessible_label: Property::from(SharedString::from_static("Table")),
            disabled: Property::from(false),
            scroll_handle: None,
            horizontal_scroll_handle: None,
            show_scrollbar: true,
            focus_handle: None,
            key_bindings: default_table_bindings(),
            icons: WidgetIcons::default(),
            size: None,
            variant: None,
            style: StylePatch::default(),
            dynamic_style: None,
            scopes: Vec::new(),
            theme: None,
            material: MaterialPreference::Follow,
        }
    }

    /// Overrides the fixed virtual row height in logical pixels (defaults to `"row"` height in recipe).
    pub fn row_height(mut self, height: Pixels) -> Self {
        self.row_height = Some(height.max(px(20.0)));
        self
    }

    /// Overrides the sticky header row height in logical pixels (defaults to `"header"` height in recipe).
    pub fn header_height(mut self, height: Pixels) -> Self {
        self.header_height = Some(height.max(px(20.0)));
        self
    }

    /// Shows or hides the sticky column header row (`true` by default).
    pub fn show_header(mut self, show: bool) -> Self {
        self.show_header = show;
        self
    }

    /// Enables alternating subtle zebra row shading (`false` by default).
    pub fn striped(mut self, striped: impl Into<Property<bool>>) -> Self {
        self.striped = striped.into();
        self
    }

    /// Draws subtle vertical hairline dividers between columns (`false` by default).
    pub fn column_borders(mut self, enabled: bool) -> Self {
        self.column_borders = enabled;
        self
    }

    /// Enables trailing-edge drag resizing on all columns unless overridden by [`TableColumn::resizable`].
    pub fn resizable_columns(mut self, enabled: bool) -> Self {
        self.resizable_columns = enabled;
        self
    }

    /// Binds a controlled map of user-resized column widths keyed by [`TableColumn::id`].
    pub fn column_widths(mut self, widths: Signal<HashMap<SharedString, Pixels>>) -> Self {
        self.column_widths = Some(widths);
        self
    }

    /// Registers a callback fired as a column is resized via header edge dragging.
    pub fn on_column_resize(
        mut self,
        callback: impl Fn(SharedString, Pixels, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_column_resize = Some(Rc::new(callback));
        self
    }

    /// Binds a controlled active sort descriptor.
    pub fn sort(mut self, sort: Signal<Option<TableSort>>) -> Self {
        self.sort = Some(sort);
        self
    }

    /// Sets the initial sort descriptor when uncontrolled.
    pub fn default_sort(mut self, sort: Option<TableSort>) -> Self {
        self.default_sort = sort;
        self
    }

    /// Disables built-in row reordering when sorting changes so the caller can supply pre-sorted rows.
    pub fn manual_sorting(mut self, manual: bool) -> Self {
        self.manual_sorting = manual;
        self
    }

    /// Registers a callback invoked when clicking a sortable column header cycles sort order.
    pub fn on_sort_change(
        mut self,
        callback: impl Fn(Option<TableSort>, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_sort_change = Some(Rc::new(callback));
        self
    }

    /// Configures row selection mode (`None`, `Single`, or `Multiple`).
    pub fn selection_mode(mut self, mode: TableSelectionMode) -> Self {
        self.selection_mode = mode;
        self
    }

    /// Binds a single selected row identifier (`SelectionValue` / `Signal<Option<SharedString>>`).
    pub fn selected_id(mut self, selected: impl IntoSelectionValue) -> Self {
        self.selected_id = Some(selected.into_selection_value());
        self
    }

    /// Binds a controlled list of selected row identifiers.
    pub fn selected_ids(mut self, selected: Signal<Vec<SharedString>>) -> Self {
        self.selected_ids = Some(selected);
        self
    }

    /// Sets initially selected row identifiers when uncontrolled.
    pub fn default_selected<S: Into<SharedString>>(
        mut self,
        ids: impl IntoIterator<Item = S>,
    ) -> Self {
        self.default_selected = ids.into_iter().map(Into::into).collect();
        self
    }

    /// Registers a callback invoked with the primary clicked/selected row ID.
    pub fn on_select(
        mut self,
        callback: impl Fn(SharedString, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_select = Some(Rc::new(callback));
        self
    }

    /// Registers a callback invoked with the full updated list of selected row IDs.
    pub fn on_selection_change(
        mut self,
        callback: impl Fn(Vec<SharedString>, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_selection_change = Some(Rc::new(callback));
        self
    }

    /// Registers a callback invoked on row double-click or `Enter` activation.
    pub fn on_activate(
        mut self,
        callback: impl Fn(SharedString, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_activate = Some(Rc::new(callback));
        self
    }

    /// Registers a callback invoked when secondary-clicking (`ContextMenu`) a row.
    pub fn on_context_menu(
        mut self,
        callback: impl Fn(TableContextMenuEvent, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_context_menu = Some(Rc::new(callback));
        self
    }

    /// Enables or disables the leading checkbox column (including tri-state header select-all).
    pub fn checkable(mut self, checkable: bool) -> Self {
        self.checkable = checkable;
        self
    }

    /// Binds a controlled set of checked row IDs (implies [`Self::checkable`]).
    pub fn checked_ids(mut self, checked: Signal<BTreeSet<SharedString>>) -> Self {
        self.checkable = true;
        self.checked_ids = Some(checked);
        self
    }

    /// Sets initially checked row IDs when uncontrolled.
    pub fn default_checked<S: Into<SharedString>>(
        mut self,
        ids: impl IntoIterator<Item = S>,
    ) -> Self {
        self.default_checked = ids.into_iter().map(Into::into).collect();
        self
    }

    /// Registers a callback fired with the updated checked row set (implies [`Self::checkable`]).
    pub fn on_check_change(
        mut self,
        callback: impl Fn(BTreeSet<SharedString>, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.checkable = true;
        self.on_check_change = Some(Rc::new(callback));
        self
    }

    /// Installs a custom body cell element builder receiving [`TableCellContext`].
    pub fn render_cell<E: IntoElement>(
        mut self,
        renderer: impl Fn(&TableCellContext, &mut Context<'_>) -> E + 'static,
    ) -> Self {
        self.render_cell = Some(Rc::new(move |info, cx| renderer(info, cx).into_element()));
        self
    }

    /// Installs a custom header label builder receiving [`TableHeaderContext`].
    pub fn render_header<E: IntoElement>(
        mut self,
        renderer: impl Fn(&TableHeaderContext, &mut Context<'_>) -> E + 'static,
    ) -> Self {
        self.render_header = Some(Rc::new(move |info, cx| renderer(info, cx).into_element()));
        self
    }

    /// Sets the placeholder text displayed when `rows` is empty (`"No data"` by default).
    pub fn empty_text(mut self, text: impl Into<Property<SharedString>>) -> Self {
        self.empty_text = text.into();
        self
    }

    /// Installs a custom placeholder element rendered when `rows` is empty.
    pub fn render_empty<E: IntoElement>(
        mut self,
        renderer: impl Fn(&mut Context<'_>) -> E + 'static,
    ) -> Self {
        self.render_empty = Some(Rc::new(move |cx| renderer(cx).into_element()));
        self
    }

    /// Sets the accessible label on the `Role::Table` container (defaults to `"Table"`).
    pub fn accessible_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.accessible_label = label.into();
        self
    }

    /// Disables all table pointer, keyboard, sorting, resizing, and check interactions.
    pub fn disabled(mut self, disabled: impl Into<Property<bool>>) -> Self {
        self.disabled = disabled.into();
        self
    }

    /// Binds an external [`ListScrollHandle`] for programmatic vertical row scrolling.
    pub fn scroll_handle(mut self, handle: ListScrollHandle) -> Self {
        self.scroll_handle = Some(handle);
        self
    }

    /// Binds an external [`ScrollHandle`] for programmatic horizontal column scrolling.
    pub fn horizontal_scroll_handle(mut self, handle: ScrollHandle) -> Self {
        self.horizontal_scroll_handle = Some(handle);
        self
    }

    /// Controls whether vertical and horizontal scrollbar gutters are displayed on overflow (`true` by default).
    pub fn show_scrollbar(mut self, show: bool) -> Self {
        self.show_scrollbar = show;
        self
    }

    /// Reuses an application-managed [`FocusHandle`].
    pub fn focus_handle(mut self, handle: FocusHandle) -> Self {
        self.focus_handle = Some(handle);
        self
    }

    /// Appends or overrides a keyboard shortcut binding (later bindings take precedence).
    pub fn key_binding(mut self, shortcut: impl Into<Shortcut>, action: TableAction) -> Self {
        self.key_bindings.push((shortcut.into(), action));
        self
    }

    /// Removes all default and previously registered keyboard bindings.
    pub fn clear_key_bindings(mut self) -> Self {
        self.key_bindings.clear();
        self
    }

    /// Overrides the [`WidgetIcons`] set for sort and checkbox glyphs.
    pub fn icons(mut self, icons: WidgetIcons) -> Self {
        self.icons = icons;
        self
    }

    /// Selects a preset control size (`Sm`, `Md`, or `Lg`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = Some(size);
        self
    }

    /// Selects a named recipe variant (`"default"`, `"plain"`, `"compact"`, or `"comfortable"`).
    pub fn variant(mut self, variant: impl Into<String>) -> Self {
        self.variant = Some(variant.into());
        self
    }

    /// Pins this table to a fixed [`MaterialMode`].
    pub fn material_mode(mut self, mode: MaterialMode) -> Self {
        self.material = MaterialPreference::Fixed(mode);
        self
    }

    /// Binds a reactive `Option<MaterialMode>` signal (`None` follows global material).
    pub fn material_mode_signal(mut self, signal: Signal<Option<MaterialMode>>) -> Self {
        self.material = MaterialPreference::Dynamic(signal);
        self
    }

    /// Pushes an instance-level [`ThemeScope`] override.
    pub fn scope(mut self, scope: ThemeScope) -> Self {
        self.scopes.push(scope);
        self
    }

    /// Overrides the [`ThemeRuntime`] instead of reading the nearest ancestor [`crate::provide_theme`].
    pub fn theme(mut self, runtime: ThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Attaches a live reactive [`StylePatch`] signal layered above static overrides.
    pub fn dynamic_style(mut self, patch: Signal<StylePatch>) -> Self {
        self.dynamic_style = Some(patch);
        self
    }

    /// Validates this table's scopes, instance style patch, and optional variant.
    pub fn validate(
        &self,
        context: &ResolveContext<'_>,
        styles: &crate::style::ComponentStyles,
    ) -> std::result::Result<(), StyleError> {
        validate_component_style(
            context,
            styles,
            "table",
            TABLE_PARTS,
            &self.scopes,
            &self.style,
            self.variant.as_deref(),
        )
    }
}

impl WidgetStyled for Table {
    type Part = TablePart;

    fn style_mut(&mut self) -> &mut StylePatch {
        &mut self.style
    }
}

fn render_checkbox_indicator(
    cfg: &TableStyleConfig,
    resolved_icons: &WidgetIcons,
    checked: Signal<Checked>,
    disabled_sig: Signal<bool>,
    hovered: Signal<bool>,
    timing: Transition,
    cx: &mut Context<'_>,
) -> solor::Div {
    let cb_visual = cx
        .derived({
            let cfg = cfg.clone();
            move |r| {
                cfg.compute_checkbox(
                    r,
                    *r.read(disabled_sig)?,
                    *r.read(hovered)?,
                    *r.read(checked)?,
                )
            }
        })
        .expect("table checkbox visual");

    let fg_sig = cx
        .derived(move |r| Ok(r.read(cb_visual)?.fg))
        .expect("table checkbox fg");
    let size_prop = Property::from_signal(cb_visual, |v| {
        Length::from(px((v.size.get() * 0.72).max(8.0)))
    });
    let check_glyph = resolved_icons.resolve(BuiltinIcon::Check).render(
        &IconContext {
            size: size_prop.clone(),
            color: fg_sig,
        },
        cx,
    );
    let minus_glyph = resolved_icons.resolve(BuiltinIcon::Minus).render(
        &IconContext {
            size: size_prop,
            color: fg_sig,
        },
        cx,
    );

    div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink(0.0)
        .w(Property::from_signal(cb_visual, |v| Length::from(v.size)))
        .h(Property::from_signal(cb_visual, |v| Length::from(v.size)))
        .rounded(Property::from_signal(cb_visual, |v| v.radius))
        .border(Property::from_signal(cb_visual, |v| {
            AbsoluteLength::from(v.border_width)
        }))
        .border_style(BorderStyle::Solid)
        .border_fill(Property::from_signal(cb_visual, |v| v.border_fill.clone()))
        .bg(Property::from_signal(cb_visual, |v| {
            Background::Fixed(v.bg.clone())
        }))
        .opacity(Property::from_signal(cb_visual, |v| v.opacity))
        .transition(
            [
                TransitionProperty::BackgroundColor,
                TransitionProperty::BorderColor,
                TransitionProperty::Opacity,
            ],
            timing,
        )
        .child(
            div()
                .display(Property::from_signal(checked, |&c| {
                    if c == Checked::Checked {
                        Display::Flex
                    } else {
                        Display::None
                    }
                }))
                .child(check_glyph),
        )
        .child(
            div()
                .display(Property::from_signal(checked, |&c| {
                    if c == Checked::Mixed {
                        Display::Flex
                    } else {
                        Display::None
                    }
                }))
                .child(minus_glyph),
        )
}

impl Render for Table {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_runtime(cx, self.theme);
        let ancestor_scopes = resolve_scope_stack(cx).unwrap_or_else(|| Rc::from([]));
        let resolved_icons = Rc::new(resolve_icons(cx, &self.icons));
        let focus_handle = self.focus_handle.unwrap_or_default();

        let focus_visible = cx.signal(false);
        let focused_row_id = cx.signal(None::<SharedString>);
        let root_focus_visible = cx
            .derived(move |r| Ok(*r.read(focus_visible)? && r.read(focused_row_id)?.is_none()))
            .expect("table root focus visible");
        let disabled_prop = self.disabled;
        let is_disabled = cx
            .derived({
                let disabled_prop = disabled_prop.clone();
                move |r| Ok(r.read_prop(&disabled_prop)?)
            })
            .expect("table disabled");

        let cfg = TableStyleConfig {
            runtime,
            ancestor_scopes,
            instance_scopes: self.scopes,
            variant: self.variant,
            size_layer: self.size.and_then(table_size_patch),
            instance_patch: self.style,
            validation_cache: PatchValidationCache::default(),
            dynamic_patch: self.dynamic_style,
            material_pref: self.material,
        };

        let row_h_override = self.row_height;
        let header_h_override = self.header_height;
        let chrome = cx
            .derived({
                let cfg = cfg.clone();
                move |r| {
                    cfg.compute_chrome(
                        r,
                        *r.read(is_disabled)?,
                        *r.read(root_focus_visible)?,
                        header_h_override,
                        row_h_override,
                    )
                }
            })
            .expect("table chrome visual");

        let anim_duration = cx
            .read(chrome)
            .map(|c| {
                if c.animations_enabled {
                    Duration::from_millis(120)
                } else {
                    Duration::ZERO
                }
            })
            .unwrap_or(Duration::ZERO);
        let timing = Transition::new(anim_duration).ease_out();

        let (v_scroll, has_v_overflow) = match self.scroll_handle {
            Some(handle) => (handle, None),
            None => {
                let (handle, pos) = ListScrollHandle::with_position_signal(cx);
                let overflow = cx
                    .derived(move |r| Ok(r.read(pos)?.is_some_and(|p| p.max_offset_px > 0.5)))
                    .expect("table v overflow");
                (handle, Some(overflow))
            }
        };

        let (h_scroll, has_h_overflow) = match self.horizontal_scroll_handle {
            Some(handle) => (handle, None),
            None => {
                let (handle, metrics) = ScrollHandle::with_metrics_signal(cx);
                let overflow = cx
                    .derived(move |r| {
                        Ok(r.read(metrics)?
                            .is_some_and(|m| m.max_offset.width.get() > 0.5))
                    })
                    .expect("table h overflow");
                (handle, Some(overflow))
            }
        };

        let columns_source = self.columns;
        let rows_source = self.rows;

        let internal_widths = cx.signal(HashMap::<SharedString, Pixels>::new());
        let controlled_widths = self.column_widths;
        let read_widths_now: ReadWidthsFn = {
            let widths_sig = controlled_widths.unwrap_or(internal_widths);
            Rc::new(move |cx| Ok(cx.read(widths_sig)?.clone()))
        };
        let active_widths_sig = controlled_widths.unwrap_or(internal_widths);
        let active_resize_col = cx.signal(None::<SharedString>);
        let hover_resize_col = cx.signal(None::<SharedString>);

        let internal_sort = cx.signal(self.default_sort);
        let controlled_sort = self.sort;
        let is_sort_controlled = controlled_sort.is_some();
        let read_sort_now: ReadSortFn = {
            Rc::new(move |cx| match controlled_sort {
                Some(sig) => Ok(cx.read(sig)?.clone()),
                None => Ok(cx.read(internal_sort)?.clone()),
            })
        };
        let effective_sort = cx
            .derived(move |r| match controlled_sort {
                Some(sig) => Ok(r.read(sig)?.clone()),
                None => Ok(r.read(internal_sort)?.clone()),
            })
            .expect("table effective sort");

        let manual_sorting = self.manual_sorting;
        let ordered_indices = cx
            .derived({
                let rows_source = rows_source.clone();
                let columns_source = columns_source.clone();
                move |r| {
                    let cols = columns_source.read(r)?;
                    let rows = rows_source.read(r)?;
                    let sort = r.read(effective_sort)?;
                    Ok(sort_row_indices(
                        &rows,
                        &cols,
                        sort.as_ref(),
                        manual_sorting,
                    ))
                }
            })
            .expect("table ordered indices");

        let ordered_ids = cx
            .derived({
                let rows_source = rows_source.clone();
                move |r| {
                    let rows = rows_source.read(r)?;
                    let indices = r.read(ordered_indices)?;
                    Ok(indices
                        .iter()
                        .map(|&idx| rows[idx].id.clone())
                        .collect::<Vec<_>>())
                }
            })
            .expect("table ordered row ids");

        let index_by_id = cx
            .derived(move |r| {
                let ids = r.read(ordered_ids)?;
                let mut map = HashMap::with_capacity(ids.len());
                for (display_idx, id) in ids.iter().enumerate() {
                    map.insert(id.clone(), display_idx);
                }
                Ok(Rc::new(map))
            })
            .expect("table index by id");

        let has_rows = cx
            .derived({
                let rows_source = rows_source.clone();
                move |r| Ok(!rows_source.read(r)?.is_empty())
            })
            .expect("table has rows");

        let selection_mode = self.selection_mode;
        let internal_selected = cx.signal(self.default_selected);
        let controlled_single = self.selected_id;
        let controlled_multi = self.selected_ids;
        let selection_is_controlled = controlled_single.is_some() || controlled_multi.is_some();

        let read_selected_now: ReadSelectedFn = {
            let controlled_single = controlled_single.clone();
            Rc::new(move |cx| {
                if selection_mode == TableSelectionMode::None {
                    return Ok(Vec::new());
                }
                if let Some(multi) = controlled_multi {
                    let mut list = cx.read(multi)?.clone();
                    if selection_mode == TableSelectionMode::Single && list.len() > 1 {
                        list.truncate(1);
                    }
                    return Ok(list);
                }
                if let Some(single) = &controlled_single {
                    return Ok(single.read_in(cx)?.into_iter().collect());
                }
                let mut list = cx.read(internal_selected)?.clone();
                if selection_mode == TableSelectionMode::Single && list.len() > 1 {
                    list.truncate(1);
                }
                Ok(list)
            })
        };

        let selected_set = cx
            .derived({
                let controlled_single = controlled_single.clone();
                move |r| {
                    if selection_mode == TableSelectionMode::None {
                        return Ok(Rc::new(BTreeSet::new()));
                    }
                    let list = if let Some(multi) = controlled_multi {
                        r.read(multi)?.clone()
                    } else if let Some(single) = &controlled_single {
                        single.read(r)?.into_iter().collect()
                    } else {
                        r.read(internal_selected)?.clone()
                    };
                    let set = if selection_mode == TableSelectionMode::Single {
                        list.into_iter().take(1).collect()
                    } else {
                        list.into_iter().collect()
                    };
                    Ok(Rc::new(set))
                }
            })
            .expect("table selected set");

        let internal_checked = cx.signal(self.default_checked);
        let controlled_checked = self.checked_ids;
        let check_is_controlled = controlled_checked.is_some();
        let read_checked_now: ReadCheckedFn = {
            Rc::new(move |cx| match controlled_checked {
                Some(sig) => Ok(cx.read(sig)?.clone()),
                None => Ok(cx.read(internal_checked)?.clone()),
            })
        };
        let effective_checked = cx
            .derived(move |r| {
                let set = match controlled_checked {
                    Some(sig) => r.read(sig)?.clone(),
                    None => r.read(internal_checked)?.clone(),
                };
                Ok(Rc::new(set))
            })
            .expect("table effective checked");

        let header_checked_state = cx
            .derived({
                let rows_source = rows_source.clone();
                move |r| {
                    let rows = rows_source.read(r)?;
                    let checked = r.read(effective_checked)?;
                    Ok(header_check_state(&rows, checked))
                }
            })
            .expect("table header checked");

        let anchor_row_id = cx.signal(None::<SharedString>);
        let last_click_info: Rc<RefCell<Option<(SharedString, Instant)>>> =
            Rc::new(RefCell::new(None));

        let read_ordered_now: ReadOrderedFn = {
            let columns_source = columns_source.clone();
            let rows_source = rows_source.clone();
            let read_sort_now = Rc::clone(&read_sort_now);
            Rc::new(move |cx| {
                let cols = columns_source.read_in(cx)?;
                let rows = rows_source.read_in(cx)?;
                let sort = read_sort_now(cx)?;
                let indices = sort_row_indices(&rows, &cols, sort.as_ref(), manual_sorting);
                Ok((cols, rows, indices))
            })
        };

        let on_select = self.on_select;
        let on_selection_change = self.on_selection_change;
        let commit_selection: CommitSelectionFn = {
            let on_select = on_select.clone();
            let on_selection_change = on_selection_change.clone();
            Rc::new(move |next_ids, primary, cx| {
                if selection_mode == TableSelectionMode::None {
                    return Ok(());
                }
                if !selection_is_controlled {
                    cx.set(internal_selected, next_ids.clone())?;
                }
                if let Some(primary_id) = primary
                    && let Some(cb) = &on_select
                {
                    cb(primary_id, cx)?;
                }
                if let Some(cb) = &on_selection_change {
                    cb(next_ids, cx)?;
                }
                Ok(())
            })
        };

        let select_row_at = {
            let read_selected_now = Rc::clone(&read_selected_now);
            let commit_selection = Rc::clone(&commit_selection);
            Rc::new(
                move |display_idx: usize,
                      ordered: &[usize],
                      rows: &[TableRow],
                      toggle: bool,
                      range: bool,
                      cx: &mut Context<'_>|
                      -> Result<()> {
                    let Some(&raw_idx) = ordered.get(display_idx) else {
                        return Ok(());
                    };
                    let row = &rows[raw_idx];
                    if row.disabled {
                        return Ok(());
                    }
                    let id = row.id.clone();
                    cx.set(focused_row_id, Some(id.clone()))?;

                    match selection_mode {
                        TableSelectionMode::None => Ok(()),
                        TableSelectionMode::Single => {
                            cx.set(anchor_row_id, Some(id.clone()))?;
                            commit_selection(vec![id.clone()], Some(id), cx)
                        }
                        TableSelectionMode::Multiple => {
                            if range {
                                let anchor = cx
                                    .read(anchor_row_id)?
                                    .clone()
                                    .unwrap_or_else(|| id.clone());
                                let next = select_row_range(ordered, rows, &anchor, &id);
                                commit_selection(next, Some(id), cx)
                            } else if toggle {
                                let mut next = read_selected_now(cx)?;
                                if let Some(pos) = next.iter().position(|x| *x == id) {
                                    next.remove(pos);
                                } else {
                                    next.push(id.clone());
                                }
                                cx.set(anchor_row_id, Some(id.clone()))?;
                                commit_selection(next, Some(id), cx)
                            } else {
                                cx.set(anchor_row_id, Some(id.clone()))?;
                                commit_selection(vec![id.clone()], Some(id), cx)
                            }
                        }
                    }
                },
            )
        };

        let on_check_change = self.on_check_change;
        let toggle_row_check = {
            let read_checked_now = Rc::clone(&read_checked_now);
            let on_check_change = on_check_change.clone();
            Rc::new(
                move |row_id: SharedString, cx: &mut Context<'_>| -> Result<()> {
                    if !self.checkable || *cx.read(is_disabled)? {
                        return Ok(());
                    }
                    let mut next = read_checked_now(cx)?;
                    if !next.remove(&row_id) {
                        next.insert(row_id);
                    }
                    if !check_is_controlled {
                        cx.set(internal_checked, next.clone())?;
                    }
                    if let Some(cb) = &on_check_change {
                        cb(next, cx)?;
                    }
                    Ok(())
                },
            )
        };

        let on_sort_change = self.on_sort_change;
        let toggle_column_sort = {
            let read_sort_now = Rc::clone(&read_sort_now);
            let on_sort_change = on_sort_change.clone();
            Rc::new(
                move |col_id: SharedString, cx: &mut Context<'_>| -> Result<()> {
                    if *cx.read(is_disabled)? {
                        return Ok(());
                    }
                    let current = read_sort_now(cx)?;
                    let next = cycle_sort(current.as_ref(), &col_id);
                    if !is_sort_controlled {
                        cx.set(internal_sort, next.clone())?;
                    }
                    if let Some(cb) = &on_sort_change {
                        cb(next, cx)?;
                    }
                    Ok(())
                },
            )
        };

        let checkable = self.checkable;
        let column_borders = self.column_borders;
        let resizable_default = self.resizable_columns;
        let on_column_resize = self.on_column_resize;
        let render_header_custom = self.render_header;

        let header_keys = cx
            .derived({
                let columns_source = columns_source.clone();
                move |r| {
                    let cols = columns_source.read(r)?;
                    Ok(cols
                        .iter()
                        .enumerate()
                        .map(|(col_index, col)| HeaderColKey {
                            id: col.id.clone(),
                            label: col.label.clone(),
                            col_index,
                            align: col.align,
                            sortable: col.sortable,
                            resizable: col.resizable.unwrap_or(resizable_default),
                            has_flex: col.flex.is_some(),
                        })
                        .collect::<Vec<_>>())
                }
            })
            .expect("table header keys");

        let header_row = if self.show_header {
            let mut row = div()
                .w_full()
                .flex_shrink(0.0)
                .flex()
                .flex_row()
                .items_stretch()
                .h(Property::from_signal(chrome, |c| {
                    Length::from(c.header_height)
                }))
                .bg(Property::from_signal(chrome, |c| {
                    Background::Fixed(c.header_bg.clone())
                }))
                .border_b(px(1.0))
                .border_style(BorderStyle::Solid)
                .border_bottom_color(Property::from_signal(chrome, |c| c.header_border_color))
                .role(Role::Row);

            if checkable {
                let all_hover = cx.signal(false);
                let toggle_all = {
                    let rows_source = rows_source.clone();
                    let read_checked_now = Rc::clone(&read_checked_now);
                    let on_check_change = on_check_change.clone();
                    move |cx: &mut Context<'_>| -> Result<()> {
                        if *cx.read(is_disabled)? {
                            return Ok(());
                        }
                        let rows = rows_source.read_in(cx)?;
                        let current = read_checked_now(cx)?;
                        let state = header_check_state(&rows, &current);
                        let next = match state {
                            Checked::Checked => BTreeSet::new(),
                            Checked::Unchecked | Checked::Mixed => collect_enabled_row_ids(&rows),
                        };
                        if !check_is_controlled {
                            cx.set(internal_checked, next.clone())?;
                        }
                        if let Some(cb) = &on_check_change {
                            cb(next, cx)?;
                        }
                        Ok(())
                    }
                };
                let all_press = Pressable::new(toggle_all)
                    .focusable(false)
                    .activate_on_enter(false)
                    .activate_on_space(false);
                let glyph = render_checkbox_indicator(
                    &cfg,
                    &resolved_icons,
                    header_checked_state,
                    is_disabled,
                    all_hover,
                    timing,
                    cx,
                );

                row = row.child(
                    div()
                        .w(px(CHECKBOX_COL_WIDTH_PX))
                        .h_full()
                        .flex_shrink(0.0)
                        .flex()
                        .items_center()
                        .justify_center()
                        .when(column_borders, |d| {
                            d.border_r(px(1.0))
                                .border_style(BorderStyle::Solid)
                                .border_right_color(Property::from_signal(chrome, |c| {
                                    c.header_border_color
                                }))
                        })
                        .cursor(Property::from_signal(is_disabled, |&d| {
                            if d {
                                Cursor::NotAllowed
                            } else {
                                Cursor::Pointer
                            }
                        }))
                        .role(Role::CheckBox)
                        .label("Select all rows")
                        .checked(header_checked_state)
                        .disabled(is_disabled)
                        .on_hover(move |entered, cx| cx.set(all_hover, entered))
                        .pressable(all_press)
                        .child(glyph),
                );
            }

            row = row.keyed_children(header_keys, {
                let cfg = cfg.clone();
                let columns_source = columns_source.clone();
                let resolved_icons = Rc::clone(&resolved_icons);
                let toggle_column_sort = Rc::clone(&toggle_column_sort);
                let read_widths_now = Rc::clone(&read_widths_now);
                let on_column_resize = on_column_resize.clone();
                let render_header_custom = render_header_custom.clone();
                move |col_key| {
                    let cfg = cfg.clone();
                    let columns_source = columns_source.clone();
                    let resolved_icons = Rc::clone(&resolved_icons);
                    let toggle_column_sort = Rc::clone(&toggle_column_sort);
                    let read_widths_now = Rc::clone(&read_widths_now);
                    let on_column_resize = on_column_resize.clone();
                    let render_header_custom = render_header_custom.clone();
                    let col_key = col_key.clone();

                    component(move |cx| {
                        let hovered = cx.signal(false);
                        let pressed = cx.signal(false);
                        let col_id = col_key.id.clone();

                        let col_layout = cx
                            .derived({
                                let columns_source = columns_source.clone();
                                let col_id = col_id.clone();
                                let col_idx = col_key.col_index;
                                move |r| {
                                    let cols = columns_source.read(r)?;
                                    let widths = r.read(active_widths_sig)?;
                                    let fallback = TableColumn::new(col_id.clone(), "");
                                    let col = cols
                                        .iter()
                                        .find(|c| c.id == col_id)
                                        .or_else(|| cols.get(col_idx))
                                        .unwrap_or(&fallback);
                                    Ok(compute_col_layout(col, widths))
                                }
                            })
                            .expect("header col layout");

                        let hc_visual = cx
                            .derived({
                                let cfg = cfg.clone();
                                move |r| {
                                    cfg.compute_header_cell(
                                        r,
                                        *r.read(is_disabled)?,
                                        *r.read(hovered)?,
                                        *r.read(pressed)?,
                                    )
                                }
                            })
                            .expect("header cell visual");

                        let sort_dir = cx
                            .derived({
                                let col_id = col_id.clone();
                                move |r| {
                                    Ok(r.read(effective_sort)?
                                        .as_ref()
                                        .filter(|s| s.column_id == col_id)
                                        .map(|s| s.direction))
                                }
                            })
                            .expect("header sort dir");

                        let last_hover_width = Rc::new(Cell::new(None::<f32>));
                        let (cross_align, text_align) = align_flex(col_key.align);
                        let main_justify = justify_for_align(col_key.align);
                        let _ = cross_align;

                        let fg_sig = cx
                            .derived(move |r| Ok(r.read(hc_visual)?.fg))
                            .expect("header fg");
                        let sort_asc_icon = resolved_icons.resolve(BuiltinIcon::ChevronUp).render(
                            &IconContext {
                                size: Property::from(Length::from(px(11.0))),
                                color: fg_sig,
                            },
                            cx,
                        );
                        let sort_desc_icon =
                            resolved_icons.resolve(BuiltinIcon::ChevronDown).render(
                                &IconContext {
                                    size: Property::from(Length::from(px(11.0))),
                                    color: fg_sig,
                                },
                                cx,
                            );

                        let label_content: AnyElement = if let Some(renderer) =
                            &render_header_custom
                        {
                            let cur_sort = cx.read(sort_dir).ok().copied().flatten();
                            renderer(
                                &TableHeaderContext {
                                    column_id: col_id.clone(),
                                    label: col_key.label.clone(),
                                    col_index: col_key.col_index,
                                    align: col_key.align,
                                    sortable: col_key.sortable,
                                    sort: cur_sort,
                                },
                                cx,
                            )
                        } else {
                            text(col_key.label.clone())
                                .truncate()
                                .min_w(px(0.0))
                                .text_align(text_align)
                                .text_color(Property::from_signal(hc_visual, |v| v.fg))
                                .text_size(Property::from_signal(hc_visual, |v| {
                                    AbsoluteLength::from(v.font_size)
                                }))
                                .font_weight(Property::from_signal(hc_visual, |v| v.font_weight))
                                .into_element()
                        };

                        let mut trigger = div()
                            .flex_1()
                            .min_w(px(0.0))
                            .h_full()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_content(main_justify)
                            .pl(Property::from_signal(hc_visual, |v| {
                                AbsoluteLength::from(v.px)
                            }))
                            .pr(Property::from_signal(hc_visual, |v| {
                                AbsoluteLength::from(v.px)
                            }))
                            .gap(Property::from_signal(hc_visual, |v| {
                                AbsoluteLength::from(v.gap)
                            }))
                            .bg(Property::from_signal(hc_visual, |v| {
                                Background::Fixed(v.bg.clone())
                            }))
                            .child(label_content)
                            .when(col_key.sortable, |d| {
                                d.child(
                                    div()
                                        .flex_shrink(0.0)
                                        .display(Property::from_signal(sort_dir, |dir| {
                                            if *dir == Some(TableSortDirection::Ascending) {
                                                Display::Flex
                                            } else {
                                                Display::None
                                            }
                                        }))
                                        .child(sort_asc_icon),
                                )
                                .child(
                                    div()
                                        .flex_shrink(0.0)
                                        .display(Property::from_signal(sort_dir, |dir| {
                                            if *dir == Some(TableSortDirection::Descending) {
                                                Display::Flex
                                            } else {
                                                Display::None
                                            }
                                        }))
                                        .child(sort_desc_icon),
                                )
                            });

                        if col_key.sortable {
                            let sort_col_id = col_id.clone();
                            let toggle_sort = Rc::clone(&toggle_column_sort);
                            let press =
                                Pressable::new(move |cx| toggle_sort(sort_col_id.clone(), cx))
                                    .focusable(false)
                                    .activate_on_enter(false)
                                    .activate_on_space(false)
                                    .pressed_signal(pressed);
                            trigger = trigger
                                .cursor(Property::from_signal(is_disabled, |&d| {
                                    if d {
                                        Cursor::NotAllowed
                                    } else {
                                        Cursor::Pointer
                                    }
                                }))
                                .on_hover(move |entered, cx| cx.set(hovered, entered))
                                .pressable(press);
                        }

                        let mut header_cell = div()
                            .relative()
                            .h_full()
                            .flex()
                            .flex_row()
                            .items_center()
                            .overflow_hidden()
                            .w(Property::from_signal(col_layout, |l| l.width))
                            .min_w(Property::from_signal(col_layout, |l| l.min_width))
                            .flex_grow(Property::from_signal(col_layout, |l| l.flex_grow))
                            .flex_shrink(Property::from_signal(col_layout, |l| l.flex_shrink))
                            .when(column_borders, |d| {
                                d.border_r(px(1.0))
                                    .border_style(BorderStyle::Solid)
                                    .border_right_color(Property::from_signal(chrome, |c| {
                                        c.header_border_color
                                    }))
                            })
                            .role(Role::ColumnHeader)
                            .label(col_key.label.clone())
                            .on_hover_position({
                                let last_hover_width = Rc::clone(&last_hover_width);
                                move |pos, _| {
                                    if let Some(hover) = pos {
                                        last_hover_width.set(Some(hover.size.width.get()));
                                    }
                                    Ok(())
                                }
                            })
                            .child(trigger);

                        if col_key.resizable {
                            let resize_drag: Rc<RefCell<Option<ColumnResizeDrag>>> =
                                Rc::new(RefCell::new(None));
                            let grip_id = col_id.clone();
                            let grip_highlight = cx
                                .derived({
                                    let grip_id = grip_id.clone();
                                    move |r| {
                                        let active = r
                                            .read(active_resize_col)?
                                            .as_ref()
                                            .is_some_and(|id| *id == grip_id);
                                        let hovered = r
                                            .read(hover_resize_col)?
                                            .as_ref()
                                            .is_some_and(|id| *id == grip_id);
                                        Ok((active, hovered))
                                    }
                                })
                                .expect("resize grip highlight");

                            let handle = div()
                                .position(Position::Absolute)
                                .top(px(0.0))
                                .bottom(px(0.0))
                                .right(px(0.0))
                                .w(Property::from_signal(chrome, |c| {
                                    Length::from(c.resize_handle_w)
                                }))
                                .flex()
                                .flex_row()
                                .justify_end()
                                .cursor(Property::from_signal(is_disabled, |&d| {
                                    if d {
                                        Cursor::NotAllowed
                                    } else {
                                        Cursor::ColResize
                                    }
                                }))
                                .on_hover({
                                    let col_id = col_id.clone();
                                    move |entered, cx| {
                                        if entered {
                                            cx.set(hover_resize_col, Some(col_id.clone()))
                                        } else {
                                            let cur = cx.read(hover_resize_col)?.clone();
                                            if cur.as_ref() == Some(&col_id) {
                                                cx.set(hover_resize_col, None)?;
                                            }
                                            Ok(())
                                        }
                                    }
                                })
                                .on_pointer_down({
                                    let resize_drag = Rc::clone(&resize_drag);
                                    let col_id = col_id.clone();
                                    let col_idx = col_key.col_index;
                                    let columns_source = columns_source.clone();
                                    let read_widths_now = Rc::clone(&read_widths_now);
                                    let last_hover_width = Rc::clone(&last_hover_width);
                                    move |event, cx| {
                                        if !event.is_primary_action() || *cx.read(is_disabled)? {
                                            return Ok(());
                                        }
                                        let cols = columns_source.read_in(cx)?;
                                        let Some(col_spec) = cols
                                            .iter()
                                            .find(|c| c.id == col_id)
                                            .or_else(|| cols.get(col_idx))
                                            .cloned()
                                        else {
                                            return Ok(());
                                        };
                                        let widths = read_widths_now(cx)?;
                                        let start_width = widths
                                            .get(&col_id)
                                            .copied()
                                            .or_else(|| last_hover_width.get().map(px))
                                            .unwrap_or(col_spec.width);
                                        let start_width =
                                            clamp_column_width(&col_spec, start_width);

                                        cx.capture_pointer();
                                        cx.set(active_resize_col, Some(col_id.clone()))?;
                                        *resize_drag.borrow_mut() = Some(ColumnResizeDrag {
                                            col_id: col_id.clone(),
                                            col_spec,
                                            pointer_id: event.pointer_id(),
                                            start_x: event.sample.position.x.get(),
                                            start_width,
                                        });
                                        Ok(())
                                    }
                                })
                                .on_pointer_move({
                                    let resize_drag = Rc::clone(&resize_drag);
                                    let on_column_resize = on_column_resize.clone();
                                    move |event, cx| {
                                        let Some(drag) = resize_drag.borrow().clone() else {
                                            return Ok(());
                                        };
                                        if drag.pointer_id != event.pointer_id()
                                            || *cx.read(is_disabled)?
                                        {
                                            return Ok(());
                                        }
                                        let dx = event.sample.position.x.get() - drag.start_x;
                                        let next_w = clamp_column_width(
                                            &drag.col_spec,
                                            drag.start_width + px(dx),
                                        );
                                        cx.update_in_place(active_widths_sig, |map| {
                                            map.insert(drag.col_id.clone(), next_w);
                                        })?;
                                        if let Some(cb) = &on_column_resize {
                                            cb(drag.col_id, next_w, cx)?;
                                        }
                                        Ok(())
                                    }
                                })
                                .on_pointer_up({
                                    let resize_drag = Rc::clone(&resize_drag);
                                    move |event, cx| {
                                        if !event.is_primary_action() {
                                            return Ok(());
                                        }
                                        let matched = {
                                            let mut guard = resize_drag.borrow_mut();
                                            if guard
                                                .as_ref()
                                                .is_some_and(|d| d.pointer_id == event.pointer_id())
                                            {
                                                *guard = None;
                                                true
                                            } else {
                                                false
                                            }
                                        };
                                        if matched {
                                            cx.set(active_resize_col, None)?;
                                        }
                                        Ok(())
                                    }
                                })
                                .on_pointer_cancel({
                                    let resize_drag = Rc::clone(&resize_drag);
                                    move |pointer_id, cx| {
                                        let matched = {
                                            let mut guard = resize_drag.borrow_mut();
                                            if guard
                                                .as_ref()
                                                .is_some_and(|d| d.pointer_id == pointer_id)
                                            {
                                                *guard = None;
                                                true
                                            } else {
                                                false
                                            }
                                        };
                                        if matched {
                                            cx.set(active_resize_col, None)?;
                                        }
                                        Ok(())
                                    }
                                })
                                .child(
                                    div()
                                        .relative()
                                        .w(px(2.0))
                                        .h_full()
                                        .when(!column_borders, |d| {
                                            d.child(div().w(px(1.0)).h_full().bg(
                                                Property::from_signal(chrome, |c| {
                                                    Background::Fixed(Fill::Solid(
                                                        c.resize_border_fg,
                                                    ))
                                                }),
                                            ))
                                        })
                                        .child(
                                            div()
                                                .position(Position::Absolute)
                                                .inset(px(0.0))
                                                .display(Property::from_signal(
                                                    grip_highlight,
                                                    |&(active, hovered)| {
                                                        if active || hovered {
                                                            Display::Flex
                                                        } else {
                                                            Display::None
                                                        }
                                                    },
                                                ))
                                                .bg(Property::from_signal(chrome, |c| {
                                                    Background::Fixed(Fill::Solid(
                                                        c.resize_handle_fg,
                                                    ))
                                                })),
                                        ),
                                );
                            header_cell = header_cell.child(handle);
                        }

                        header_cell
                    })
                }
            });
            Some(row)
        } else {
            None
        };

        let on_activate = self.on_activate;
        let on_context_menu = self.on_context_menu;
        let render_cell_custom = self.render_cell;
        let striped_prop = self.striped;
        let is_striped = cx
            .derived(move |r| Ok(r.read_prop(&striped_prop)?))
            .expect("table striped");

        let initial_row_h = cx.read(chrome).map(|c| c.row_height).unwrap_or(px(34.0));
        let list = uniform_list(ordered_ids, initial_row_h, {
            let cfg = cfg.clone();
            let columns_source = columns_source.clone();
            let rows_source = rows_source.clone();
            let resolved_icons = Rc::clone(&resolved_icons);
            let read_ordered_now = Rc::clone(&read_ordered_now);
            let select_row_at = Rc::clone(&select_row_at);
            let toggle_row_check = Rc::clone(&toggle_row_check);
            let last_click_info = Rc::clone(&last_click_info);
            let on_activate = on_activate.clone();
            let on_context_menu = on_context_menu.clone();
            let render_cell_custom = render_cell_custom.clone();
            move |row_id| {
                let cfg = cfg.clone();
                let columns_source = columns_source.clone();
                let rows_source = rows_source.clone();
                let resolved_icons = Rc::clone(&resolved_icons);
                let read_ordered_now = Rc::clone(&read_ordered_now);
                let select_row_at = Rc::clone(&select_row_at);
                let toggle_row_check = Rc::clone(&toggle_row_check);
                let last_click_info = Rc::clone(&last_click_info);
                let on_activate = on_activate.clone();
                let on_context_menu = on_context_menu.clone();
                let render_cell_custom = render_cell_custom.clone();
                let row_id = row_id.clone();

                component(move |cx| {
                    let row_hovered = cx.signal(false);
                    let cb_hovered = cx.signal(false);

                    let row_meta = cx
                        .derived({
                            let rows_source = rows_source.clone();
                            let row_id = row_id.clone();
                            move |r| {
                                let idx_map = r.read(index_by_id)?;
                                let display_idx = idx_map.get(&row_id).copied().unwrap_or(0);
                                let rows = rows_source.read(r)?;
                                let row_disabled = rows
                                    .iter()
                                    .find(|row| row.id == row_id)
                                    .is_some_and(|row| row.disabled);
                                Ok((display_idx, row_disabled))
                            }
                        })
                        .expect("table row meta");

                    let row_selected = cx
                        .derived({
                            let row_id = row_id.clone();
                            move |r| Ok(r.read(selected_set)?.contains(&row_id))
                        })
                        .expect("table row selected");
                    let row_focused = cx
                        .derived({
                            let row_id = row_id.clone();
                            move |r| {
                                Ok(r.read(focused_row_id)?
                                    .as_ref()
                                    .is_some_and(|id| *id == row_id))
                            }
                        })
                        .expect("table row focused");
                    let row_disabled_sig = cx
                        .derived(move |r| Ok(*r.read(is_disabled)? || r.read(row_meta)?.1))
                        .expect("table row disabled");
                    let row_checked = cx
                        .derived({
                            let row_id = row_id.clone();
                            move |r| Ok(Checked::from(r.read(effective_checked)?.contains(&row_id)))
                        })
                        .expect("table row checked");

                    let row_visual = cx
                        .derived({
                            let cfg = cfg.clone();
                            move |r| {
                                let (display_idx, _) = *r.read(row_meta)?;
                                let disabled = *r.read(row_disabled_sig)?;
                                let hovered = *r.read(row_hovered)?;
                                let selected = *r.read(row_selected)?;
                                let focused = *r.read(row_focused)? && *r.read(focus_visible)?;
                                let striped_active = *r.read(is_striped)?;
                                let striped_tint = if striped_active && display_idx % 2 == 1 {
                                    Some(r.read(chrome)?.striped_bg)
                                } else {
                                    None
                                };
                                cfg.compute_row(
                                    r,
                                    disabled,
                                    hovered,
                                    selected,
                                    focused,
                                    striped_tint,
                                )
                            }
                        })
                        .expect("table row visual");

                    let row_idx_prop = Property::from_signal(row_meta, |m| m.0);

                    let cols_snapshot = columns_source.read_in(cx).unwrap_or_else(|_| Rc::from([]));
                    let rows_snapshot = rows_source.read_in(cx).unwrap_or_else(|_| Rc::from([]));
                    let row_snapshot = rows_snapshot.iter().find(|r| r.id == row_id);
                    let (cur_display_idx, cur_disabled) =
                        cx.read(row_meta).copied().unwrap_or((0, false));
                    let cur_selected = cx.read(row_selected).copied().unwrap_or(false);
                    let cur_focused = cx.read(row_focused).copied().unwrap_or(false);
                    let cur_hovered = cx.read(row_hovered).copied().unwrap_or(false);

                    let cur_striped =
                        cx.read(is_striped).copied().unwrap_or(false) && cur_display_idx % 2 == 1;

                    let mut row_div = div()
                        .w_full()
                        .h(Property::from_signal(chrome, |c| {
                            Length::from(c.row_height)
                        }))
                        .flex()
                        .flex_row()
                        .items_stretch()
                        .bg(Property::from_signal(row_visual, |v| {
                            Background::Fixed(v.bg.clone())
                        }))
                        .opacity(Property::from_signal(row_visual, |v| v.opacity))
                        .border_b(px(1.0))
                        .border_style(BorderStyle::Solid)
                        .border_bottom_color(Property::from_signal(chrome, |c| c.row_border_color))
                        .outline_style(Property::from_signal(row_visual, |v| v.outline_style))
                        .outline_width(Property::from_signal(row_visual, |v| v.outline_width))
                        .outline_offset(Property::from_signal(row_visual, |v| v.outline_offset))
                        .outline_color(Property::from_signal(row_visual, |v| v.outline_color))
                        .cursor(Property::from_signal(row_disabled_sig, |&d| {
                            if d {
                                Cursor::NotAllowed
                            } else {
                                Cursor::Pointer
                            }
                        }))
                        .role(Role::Row)
                        .row_index(row_idx_prop)
                        .selected(row_selected)
                        .disabled(row_disabled_sig)
                        .on_hover(move |entered, cx| cx.set(row_hovered, entered))
                        .on_pointer_down({
                            let row_id = row_id.clone();
                            let read_ordered_now = Rc::clone(&read_ordered_now);
                            let select_row_at = Rc::clone(&select_row_at);
                            let last_click_info = Rc::clone(&last_click_info);
                            let on_activate = on_activate.clone();
                            move |event, cx| {
                                if !event.is_primary_action() || *cx.read(is_disabled)? {
                                    return Ok(());
                                }
                                let (_cols, rows, ordered) = read_ordered_now(cx)?;
                                let Some(display_idx) =
                                    ordered.iter().position(|&idx| rows[idx].id == row_id)
                                else {
                                    return Ok(());
                                };
                                if rows[ordered[display_idx]].disabled {
                                    return Ok(());
                                }
                                cx.focus(focus_handle)?;
                                let mods = event.sample.modifiers;
                                let toggle = mods.is_secondary_shortcut();
                                let range = mods.shift;
                                select_row_at(display_idx, &ordered, &rows, toggle, range, cx)?;

                                let now = Instant::now();
                                let is_double = {
                                    let mut guard = last_click_info.borrow_mut();
                                    let matched =
                                        guard.as_ref().is_some_and(|(prev_id, prev_t)| {
                                            *prev_id == row_id
                                                && now.duration_since(*prev_t)
                                                    <= DOUBLE_CLICK_MAX_INTERVAL
                                        });
                                    if matched {
                                        *guard = None;
                                        true
                                    } else {
                                        *guard = Some((row_id.clone(), now));
                                        false
                                    }
                                };
                                if is_double && let Some(cb) = &on_activate {
                                    cb(row_id.clone(), cx)?;
                                }
                                Ok(())
                            }
                        })
                        .on_semantic_action({
                            let row_id = row_id.clone();
                            let read_ordered_now = Rc::clone(&read_ordered_now);
                            let select_row_at = Rc::clone(&select_row_at);
                            move |action, cx| {
                                if *cx.read(is_disabled)? {
                                    return Ok(false);
                                }
                                match action {
                                    SemanticAction::Click => {
                                        let (_cols, rows, ordered) = read_ordered_now(cx)?;
                                        let Some(display_idx) =
                                            ordered.iter().position(|&idx| rows[idx].id == row_id)
                                        else {
                                            return Ok(false);
                                        };
                                        if rows[ordered[display_idx]].disabled {
                                            return Ok(false);
                                        }
                                        cx.focus(focus_handle)?;
                                        select_row_at(
                                            display_idx,
                                            &ordered,
                                            &rows,
                                            false,
                                            false,
                                            cx,
                                        )?;
                                        Ok(true)
                                    }
                                    _ => Ok(false),
                                }
                            }
                        });

                    if let Some(on_menu) = &on_context_menu {
                        let on_menu = Rc::clone(on_menu);
                        let row_id_menu = row_id.clone();
                        let read_ordered_now = Rc::clone(&read_ordered_now);
                        row_div = row_div.on_context_menu(move |event, cx| {
                            if *cx.read(is_disabled)? {
                                return Ok(());
                            }
                            let (_cols, rows, ordered) = read_ordered_now(cx)?;
                            let Some(display_idx) =
                                ordered.iter().position(|&idx| rows[idx].id == row_id_menu)
                            else {
                                return Ok(());
                            };
                            if rows[ordered[display_idx]].disabled {
                                return Ok(());
                            }
                            on_menu(
                                TableContextMenuEvent {
                                    row_id: row_id_menu.clone(),
                                    row_index: display_idx,
                                    position: event.sample.position,
                                },
                                cx,
                            )
                        });
                    }

                    if checkable {
                        let toggle_check = Rc::clone(&toggle_row_check);
                        let row_id_cb = row_id.clone();
                        let cb_press = Pressable::new(move |cx| {
                            if *cx.read(row_disabled_sig)? {
                                return Ok(());
                            }
                            cx.focus(focus_handle)?;
                            toggle_check(row_id_cb.clone(), cx)
                        })
                        .focusable(false)
                        .activate_on_enter(false)
                        .activate_on_space(false);

                        let glyph = render_checkbox_indicator(
                            &cfg,
                            &resolved_icons,
                            row_checked,
                            row_disabled_sig,
                            cb_hovered,
                            timing,
                            cx,
                        );
                        row_div = row_div.child(
                            div()
                                .w(px(CHECKBOX_COL_WIDTH_PX))
                                .h_full()
                                .flex_shrink(0.0)
                                .flex()
                                .items_center()
                                .justify_center()
                                .when(column_borders, |d| {
                                    d.border_r(px(1.0))
                                        .border_style(BorderStyle::Solid)
                                        .border_right_color(Property::from_signal(chrome, |c| {
                                            c.row_border_color
                                        }))
                                })
                                .cursor(Property::from_signal(row_disabled_sig, |&d| {
                                    if d {
                                        Cursor::NotAllowed
                                    } else {
                                        Cursor::Pointer
                                    }
                                }))
                                .role(Role::CheckBox)
                                .label(format!("Select row {}", row_id))
                                .checked(row_checked)
                                .disabled(row_disabled_sig)
                                .on_hover(move |entered, cx| cx.set(cb_hovered, entered))
                                .pressable(cb_press)
                                .child(glyph),
                        );
                    }

                    for (col_index, col) in cols_snapshot.iter().enumerate() {
                        let col_id = col.id.clone();
                        let col_layout = cx
                            .derived({
                                let columns_source = columns_source.clone();
                                let col_id = col_id.clone();
                                move |r| {
                                    let cols = columns_source.read(r)?;
                                    let widths = r.read(active_widths_sig)?;
                                    let fallback = TableColumn::new(col_id.clone(), "");
                                    let cur_col = cols
                                        .iter()
                                        .find(|c| c.id == col_id)
                                        .or_else(|| cols.get(col_index))
                                        .unwrap_or(&fallback);
                                    Ok(compute_col_layout(cur_col, widths))
                                }
                            })
                            .expect("cell col layout");

                        let cell_text = row_snapshot
                            .and_then(|r| r.cells.get(col_index))
                            .cloned()
                            .unwrap_or_default();
                        let (_, text_align) = align_flex(col.align);
                        let main_justify = justify_for_align(col.align);

                        let cell_content: AnyElement = if let Some(renderer) = &render_cell_custom {
                            renderer(
                                &TableCellContext {
                                    row_id: row_id.clone(),
                                    column_id: col.id.clone(),
                                    text: cell_text.clone(),
                                    align: col.align,
                                    state: TableCellRenderState {
                                        row_index: cur_display_idx,
                                        col_index,
                                        selected: cur_selected,
                                        focused: cur_focused,
                                        hovered: cur_hovered,
                                        disabled: cur_disabled,
                                        striped: cur_striped,
                                    },
                                },
                                cx,
                            )
                        } else {
                            text(cell_text.clone())
                                .truncate()
                                .min_w(px(0.0))
                                .text_align(text_align)
                                .text_color(Property::from_signal(row_visual, move |v| v.fg))
                                .text_size(Property::from_signal(chrome, |c| {
                                    AbsoluteLength::from(c.cell_font_size)
                                }))
                                .font_weight(Property::from_signal(chrome, |c| c.cell_font_weight))
                                .into_element()
                        };

                        row_div = row_div.child(
                            div()
                                .h_full()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_content(main_justify)
                                .overflow_hidden()
                                .w(Property::from_signal(col_layout, |l| l.width))
                                .min_w(Property::from_signal(col_layout, |l| l.min_width))
                                .flex_grow(Property::from_signal(col_layout, |l| l.flex_grow))
                                .flex_shrink(Property::from_signal(col_layout, |l| l.flex_shrink))
                                .pl(Property::from_signal(chrome, |c| {
                                    AbsoluteLength::from(c.cell_px)
                                }))
                                .pr(Property::from_signal(chrome, |c| {
                                    AbsoluteLength::from(c.cell_px)
                                }))
                                .when(column_borders, |d| {
                                    d.border_r(px(1.0))
                                        .border_style(BorderStyle::Solid)
                                        .border_right_color(Property::from_signal(chrome, |c| {
                                            c.row_border_color
                                        }))
                                })
                                .role(Role::Cell)
                                .label(cell_text)
                                .child(cell_content),
                        );
                    }

                    row_div
                })
            }
        })
        .anchor_to_item()
        .scroll_handle(&v_scroll)
        .w_full()
        .h_full()
        .display(Property::from_signal(has_rows, |&show| {
            if show { Display::Flex } else { Display::None }
        }));

        let empty_section = div()
            .w_full()
            .h_full()
            .flex()
            .items_center()
            .justify_center()
            .display(Property::from_signal(has_rows, |&show| {
                if show { Display::None } else { Display::Flex }
            }))
            .child(if let Some(renderer) = self.render_empty {
                renderer(cx)
            } else {
                div()
                    .px(Property::from_signal(chrome, |c| {
                        AbsoluteLength::from(c.empty_px)
                    }))
                    .py(Property::from_signal(chrome, |c| {
                        AbsoluteLength::from(c.empty_py)
                    }))
                    .child(
                        text(self.empty_text)
                            .text_size(Property::from_signal(chrome, |c| {
                                AbsoluteLength::from(c.empty_font_size)
                            }))
                            .text_color(Property::from_signal(chrome, |c| c.empty_fg)),
                    )
                    .into_element()
            });

        let body_area = div()
            .w_full()
            .flex_1()
            .min_h(px(0.0))
            .flex()
            .flex_col()
            .child(list)
            .child(empty_section);

        let track = div()
            .min_w(percent(100.0))
            .h_full()
            .flex_shrink(0.0)
            .flex()
            .flex_col()
            .items_stretch()
            .when_some(header_row, |d, hdr| d.child(hdr))
            .child(body_area);

        let h_viewport = div()
            .flex_1()
            .min_w(px(0.0))
            .h_full()
            .overflow_x_scroll()
            .track_scroll(&h_scroll)
            .child(track);

        let show_scrollbar = self.show_scrollbar;
        let show_header = self.show_header;

        let mut v_gutter = div()
            .h_full()
            .flex_shrink(0.0)
            .flex()
            .flex_col()
            .items_stretch()
            .when(show_header, |d| {
                d.child(
                    div()
                        .w_full()
                        .flex_shrink(0.0)
                        .h(Property::from_signal(chrome, |c| {
                            Length::from(c.header_height)
                        }))
                        .bg(Property::from_signal(chrome, |c| {
                            Background::Fixed(c.header_bg.clone())
                        }))
                        .border_b(px(1.0))
                        .border_style(BorderStyle::Solid)
                        .border_bottom_color(Property::from_signal(chrome, |c| {
                            c.header_border_color
                        })),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .py(px(2.0))
                    .flex()
                    .flex_row()
                    .items_stretch()
                    .child(
                        ThemedScrollbar::for_list(&v_scroll)
                            .variant("thin")
                            .theme(cfg.runtime),
                    ),
            );
        if !show_scrollbar {
            v_gutter = v_gutter.display(Display::None);
        } else if let Some(overflow_sig) = has_v_overflow {
            v_gutter = v_gutter.display(Property::from_signal(overflow_sig, |&show| {
                if show { Display::Flex } else { Display::None }
            }));
        }

        let mut h_gutter = div()
            .w_full()
            .px(px(2.0))
            .flex_shrink(0.0)
            .flex()
            .flex_row()
            .items_stretch()
            .child(
                ThemedScrollbar::horizontal(&h_scroll)
                    .variant("thin")
                    .theme(cfg.runtime),
            );
        if !show_scrollbar {
            h_gutter = h_gutter.display(Display::None);
        } else if let Some(overflow_sig) = has_h_overflow {
            h_gutter = h_gutter.display(Property::from_signal(overflow_sig, |&show| {
                if show { Display::Flex } else { Display::None }
            }));
        }

        let inner = div()
            .w_full()
            .h_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(
                div()
                    .w_full()
                    .flex_1()
                    .min_h(px(0.0))
                    .min_w(px(0.0))
                    .flex()
                    .flex_row()
                    .items_stretch()
                    .child(h_viewport)
                    .child(v_gutter),
            )
            .child(h_gutter);

        let key_bindings: Rc<[(Shortcut, TableAction)]> = Rc::from(self.key_bindings);

        div()
            .flex()
            .flex_col()
            .w(Property::from_signal(chrome, |c| c.width))
            .h(Property::from_signal(chrome, |c| c.height))
            .min_w(Property::from_signal(chrome, |c| c.min_width))
            .min_h(Property::from_signal(chrome, |c| c.min_height))
            .rounded(Property::from_signal(chrome, |c| c.radius))
            .bg(Property::from_signal(chrome, |c| {
                Background::Fixed(c.bg.clone())
            }))
            .border(Property::from_signal(chrome, |c| {
                AbsoluteLength::from(c.border_width)
            }))
            .border_style(Property::from_signal(chrome, |c| c.border_style))
            .border_fill(Property::from_signal(chrome, |c| c.border_fill.clone()))
            .opacity(Property::from_signal(chrome, |c| c.opacity))
            .outline_style(Property::from_signal(chrome, |c| c.outline_style))
            .outline_width(Property::from_signal(chrome, |c| c.outline_width))
            .outline_offset(Property::from_signal(chrome, |c| c.outline_offset))
            .outline_color(Property::from_signal(chrome, |c| c.outline_color))
            .role(Role::Table)
            .label(self.accessible_label)
            .disabled(disabled_prop.clone())
            .tab_stop(disabled_prop.map(|d| !d))
            .track_focus(focus_handle)
            .key_context(key_context::TABLE)
            .on_focus_visible(move |visible, cx| cx.set(focus_visible, visible))
            .on_key_down(move |event, cx| {
                if *cx.read(is_disabled)? {
                    return Ok(());
                }
                let Some((_, action)) = key_bindings.iter().rev().find(|(s, _)| s.matches(event))
                else {
                    return Ok(());
                };
                let (_cols, rows, ordered) = read_ordered_now(cx)?;
                if ordered.is_empty() {
                    return Ok(());
                }
                let cur_focus = cx.read(focused_row_id)?.clone();

                let move_to = |target: Option<usize>, cx: &mut Context<'_>| -> Result<()> {
                    let Some(display_idx) = target else {
                        return Ok(());
                    };
                    let row = &rows[ordered[display_idx]];
                    cx.set(focused_row_id, Some(row.id.clone()))?;
                    v_scroll.scroll_to(display_idx, ScrollAlignment::Nearest);
                    if selection_mode == TableSelectionMode::Single {
                        select_row_at(display_idx, &ordered, &rows, false, false, cx)?;
                    }
                    Ok(())
                };

                match action {
                    TableAction::NextRow => {
                        move_to(step_enabled_row(&ordered, &rows, cur_focus.as_ref(), 1), cx)?;
                        cx.prevent_default();
                    }
                    TableAction::PreviousRow => {
                        move_to(
                            step_enabled_row(&ordered, &rows, cur_focus.as_ref(), -1),
                            cx,
                        )?;
                        cx.prevent_default();
                    }
                    TableAction::FirstRow => {
                        move_to(
                            step_enabled_row(&ordered, &rows, cur_focus.as_ref(), isize::MIN),
                            cx,
                        )?;
                        cx.prevent_default();
                    }
                    TableAction::LastRow => {
                        move_to(
                            step_enabled_row(&ordered, &rows, cur_focus.as_ref(), isize::MAX),
                            cx,
                        )?;
                        cx.prevent_default();
                    }
                    TableAction::Select => {
                        let target_id = cur_focus.or_else(|| {
                            step_enabled_row(&ordered, &rows, None, isize::MIN)
                                .map(|idx| rows[ordered[idx]].id.clone())
                        });
                        if let Some(id) = target_id
                            && let Some(idx) = ordered.iter().position(|&r| rows[r].id == id)
                        {
                            let toggle = selection_mode == TableSelectionMode::Multiple;
                            select_row_at(idx, &ordered, &rows, toggle, false, cx)?;
                            v_scroll.scroll_to(idx, ScrollAlignment::Nearest);
                        }
                        cx.prevent_default();
                    }
                    TableAction::Activate => {
                        let target_id = cur_focus.or_else(|| {
                            read_selected_now(cx)
                                .ok()
                                .and_then(|s| s.into_iter().next())
                        });
                        if let Some(id) = target_id
                            && let Some(row) = rows.iter().find(|r| r.id == id)
                            && !row.disabled
                            && let Some(cb) = &on_activate
                        {
                            cb(id, cx)?;
                        }
                        cx.prevent_default();
                    }
                    TableAction::SelectAll => {
                        if selection_mode == TableSelectionMode::Multiple {
                            let all_enabled: Vec<SharedString> = ordered
                                .iter()
                                .filter_map(|&idx| {
                                    let row = &rows[idx];
                                    (!row.disabled).then(|| row.id.clone())
                                })
                                .collect();
                            let primary = all_enabled.first().cloned();
                            commit_selection(all_enabled, primary, cx)?;
                            cx.prevent_default();
                        }
                    }
                    TableAction::ToggleCheck => {
                        if checkable
                            && let Some(id) = cur_focus
                            && let Some(row) = rows.iter().find(|r| r.id == id)
                            && !row.disabled
                        {
                            toggle_row_check(id, cx)?;
                            cx.prevent_default();
                        }
                    }
                }
                Ok(())
            })
            .child(inner)
    }
}
