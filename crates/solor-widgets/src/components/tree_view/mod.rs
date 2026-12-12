//! Virtualized hierarchical tree list (`TreeView`) supporting single/multiple selection,
//! expand/collapse state, indent guides, custom row/trailing renderers, context menus,
//! tri-state checking, inline renaming, drag-and-drop, and customizable key bindings.
pub mod model;

use std::{
    cell::{Cell, RefCell},
    collections::{BTreeSet, HashMap},
    rc::Rc,
    time::Duration,
};

use anyhow::Result;
use solor::{
    AbsoluteLength, AnyElement, Checked, Context, Div, Fill, FocusHandle, Instant, IntoElement,
    Length, ListScrollHandle, Pixels, ReadContext, Render, Rgba, ScrollAlignment, SharedString,
    Signal, StyleRefinement, Styled, component, div,
    keyboard::{Key, Modifier, NamedKey, Shortcut},
    layout::Origin,
    px,
    semantics::{Role, SemanticActionKind},
    style::{Background, Display, Position, Property, Transform},
    text,
    text::TextInputState,
    uniform_list,
};

use super::{
    TextInput, ThemedScrollbar,
    shared::{IntoSelectionValue, SelectionValue, key_context},
};
use crate::{
    appearance::{
        TreeCheckboxState, TreeCheckboxStyle, TreeRowState, TreeRowStyle, TreeViewSpec,
        TreeViewStyle, UnstyledTheme, WidgetTheme, WidgetThemeRuntime, resolve_widget_theme,
    },
    icon::{BuiltinIcon, IconContext, WidgetIcons, resolve_icons},
    style::ControlSize,
};

use model::{
    FlattenedTree, TreeNodesSource, TreeRowKey, collect_all_branch_ids, compute_checked_map,
    default_tree_bindings, find_first_enabled_child, find_nearest_enabled_ancestor, flatten_tree,
    resolve_drop_target, step_visible_enabled, toggle_checked_node,
};
pub use model::{
    IntoTreeNodes, TreeCheckMode, TreeContextMenuEvent, TreeDropEvent, TreeDropPosition, TreeNode,
    TreeNodes, TreeRowContext, TreeRowRenderState, TreeSelectionMode, TreeViewAction,
    apply_tree_drop,
};

type SelectCallback = Rc<dyn Fn(SharedString, &mut Context<'_>) -> Result<()>>;
type SelectionChangeCallback = Rc<dyn Fn(Vec<SharedString>, &mut Context<'_>) -> Result<()>>;
type ToggleCallback = Rc<dyn Fn(SharedString, bool, &mut Context<'_>) -> Result<()>>;
type ActivateCallback = Rc<dyn Fn(SharedString, &mut Context<'_>) -> Result<()>>;
type ContextMenuCallback = Rc<dyn Fn(TreeContextMenuEvent, &mut Context<'_>) -> Result<()>>;
type CheckChangeCallback = Rc<dyn Fn(BTreeSet<SharedString>, &mut Context<'_>) -> Result<()>>;
type RenameCallback = Rc<dyn Fn(SharedString, SharedString, &mut Context<'_>) -> Result<()>>;
type RenameCancelCallback = Rc<dyn Fn(SharedString, &mut Context<'_>) -> Result<()>>;
type DropCallback = Rc<dyn Fn(TreeDropEvent, &mut Context<'_>) -> Result<()>>;
type RowRenderer = Rc<dyn Fn(&TreeRowContext, &mut Context<'_>) -> AnyElement>;
type TreeViewStyleModifier = Rc<dyn Fn(&mut TreeViewStyle, &ReadContext<'_>) -> Result<()>>;
type TreeRowStyleModifier =
    Rc<dyn Fn(&mut TreeRowStyle, TreeRowState, &ReadContext<'_>) -> Result<()>>;
type TreeCheckboxStyleModifier =
    Rc<dyn Fn(&mut TreeCheckboxStyle, TreeCheckboxState, &ReadContext<'_>) -> Result<()>>;
type TreeViewDecorator = Box<dyn FnOnce(Div, &mut Context<'_>) -> Result<AnyElement>>;

const DEFAULT_ROW_HEIGHT_PX: f32 = 28.0;
const MIN_ROW_HEIGHT_PX: f32 = 16.0;
const DEFAULT_INDENT_WIDTH_PX: f32 = 16.0;
const MIN_CHEVRON_SLOT_WIDTH_PX: f32 = 16.0;
const DOUBLE_CLICK_MAX_INTERVAL: Duration = Duration::from_millis(500);
const DRAG_START_THRESHOLD_PX: f32 = 6.0;

#[derive(Clone)]
struct TreeStyleConfig {
    runtime: Option<WidgetThemeRuntime>,
    variant: Option<String>,
    size: ControlSize,
    style_modifier: Option<TreeViewStyleModifier>,
    row_style_modifier: Option<TreeRowStyleModifier>,
    checkbox_style_modifier: Option<TreeCheckboxStyleModifier>,
}

impl TreeStyleConfig {
    fn spec(&self) -> TreeViewSpec<'_> {
        TreeViewSpec {
            variant: self.variant.as_deref(),
            size: self.size,
        }
    }

    fn compute_root(
        &self,
        r: &ReadContext<'_>,
        disabled_prop: &Property<bool>,
        focus_visible_sig: Signal<bool>,
    ) -> Result<TreeViewStyle> {
        let disabled = r.read_prop(disabled_prop)?;
        let focus_visible = !disabled && *r.read(focus_visible_sig)?;
        let spec = self.spec();
        let mut style = match &self.runtime {
            Some(rt) => {
                r.read(rt.state_signal())?
                    .theme
                    .tree_view_style(spec, focus_visible, disabled)
            }
            None => UnstyledTheme.tree_view_style(spec, focus_visible, disabled),
        };
        if let Some(modifier) = &self.style_modifier {
            modifier(&mut style, r)?;
        }
        style.default_row_height = style.default_row_height.max(px(MIN_ROW_HEIGHT_PX));
        Ok(style)
    }

    #[allow(clippy::too_many_arguments)]
    fn compute_row(
        &self,
        r: &ReadContext<'_>,
        row_disabled: bool,
        tree_disabled: &Property<bool>,
        selected: Signal<bool>,
        highlighted: Signal<bool>,
        focus_visible: Signal<bool>,
    ) -> Result<TreeRowStyle> {
        let disabled = row_disabled || r.read_prop(tree_disabled)?;
        let state = TreeRowState {
            highlighted: !disabled && *r.read(highlighted)?,
            selected: *r.read(selected)?,
            focused: !disabled && *r.read(focus_visible)?,
            disabled,
        };
        let spec = self.spec();
        let mut style = match &self.runtime {
            Some(rt) => r.read(rt.state_signal())?.theme.tree_row_style(spec, state),
            None => UnstyledTheme.tree_row_style(spec, state),
        };
        if let Some(modifier) = &self.row_style_modifier {
            modifier(&mut style, state, r)?;
        }
        Ok(style)
    }

    fn compute_checkbox(
        &self,
        r: &ReadContext<'_>,
        row_disabled: bool,
        tree_disabled: &Property<bool>,
        hovered: Signal<bool>,
        checked: Signal<Checked>,
    ) -> Result<TreeCheckboxStyle> {
        let disabled = row_disabled || r.read_prop(tree_disabled)?;
        let state = TreeCheckboxState {
            checked: *r.read(checked)?,
            hovered: !disabled && *r.read(hovered)?,
            disabled,
        };
        let spec = self.spec();
        let mut style = match &self.runtime {
            Some(rt) => r
                .read(rt.state_signal())?
                .theme
                .tree_checkbox_style(spec, state),
            None => UnstyledTheme.tree_checkbox_style(spec, state),
        };
        if let Some(modifier) = &self.checkbox_style_modifier {
            modifier(&mut style, state, r)?;
        }
        Ok(style)
    }
}

/// Virtualized hierarchical tree widget supporting single/multiple selection,
/// branch expand/collapse, indent guides, custom row/trailing renderers, context menus,
/// checkable propagation, inline rename, drag-and-drop, and customizable keyboard bindings.
pub struct TreeView {
    nodes: TreeNodesSource,
    selection_mode: Option<TreeSelectionMode>,
    selected: Option<SelectionValue>,
    selected_ids: Option<Signal<BTreeSet<SharedString>>>,
    expanded: Option<Signal<BTreeSet<SharedString>>>,
    default_expanded: BTreeSet<SharedString>,
    default_expand_all: bool,
    toggle_on_click: bool,
    indent_width: Pixels,
    indent_guides: bool,
    row_height: Option<Pixels>,
    empty_label: Property<SharedString>,
    accessible_label: Property<SharedString>,
    disabled: Property<bool>,
    focus_handle: Option<FocusHandle>,
    scroll_handle: Option<ListScrollHandle>,
    check_mode: Option<TreeCheckMode>,
    checked_ids: Option<Signal<BTreeSet<SharedString>>>,
    default_checked: BTreeSet<SharedString>,
    renamable: bool,
    editing_id: Option<Signal<Option<SharedString>>>,
    draggable: bool,
    on_select: Option<SelectCallback>,
    on_selection_change: Option<SelectionChangeCallback>,
    on_toggle: Option<ToggleCallback>,
    on_activate: Option<ActivateCallback>,
    on_context_menu: Option<ContextMenuCallback>,
    on_check_change: Option<CheckChangeCallback>,
    on_rename: Option<RenameCallback>,
    on_rename_cancel: Option<RenameCancelCallback>,
    on_drop: Option<DropCallback>,
    render_row: Option<RowRenderer>,
    render_trailing: Option<RowRenderer>,
    key_bindings: Vec<(Shortcut, TreeViewAction)>,
    icons: WidgetIcons,
    size: ControlSize,
    variant: Option<String>,
    theme: Option<WidgetThemeRuntime>,
    user_style: StyleRefinement,
    style_modifier: Option<TreeViewStyleModifier>,
    row_style_modifier: Option<TreeRowStyleModifier>,
    checkbox_style_modifier: Option<TreeCheckboxStyleModifier>,
    decorator: Option<TreeViewDecorator>,
}

impl TreeView {
    /// Creates a new tree view populated from `nodes`.
    pub fn new(nodes: impl IntoTreeNodes) -> Self {
        Self {
            nodes: nodes.into_tree_nodes().0,
            selection_mode: None,
            selected: None,
            selected_ids: None,
            expanded: None,
            default_expanded: BTreeSet::new(),
            default_expand_all: false,
            toggle_on_click: false,
            indent_width: px(DEFAULT_INDENT_WIDTH_PX),
            indent_guides: true,
            row_height: None,
            empty_label: SharedString::from("No items").into(),
            accessible_label: SharedString::from("Tree View").into(),
            disabled: false.into(),
            focus_handle: None,
            scroll_handle: None,
            check_mode: None,
            checked_ids: None,
            default_checked: BTreeSet::new(),
            renamable: false,
            editing_id: None,
            draggable: false,
            on_select: None,
            on_selection_change: None,
            on_toggle: None,
            on_activate: None,
            on_context_menu: None,
            on_check_change: None,
            on_rename: None,
            on_rename_cancel: None,
            on_drop: None,
            render_row: None,
            render_trailing: None,
            key_bindings: default_tree_bindings(),
            icons: WidgetIcons::default(),
            size: ControlSize::Md,
            variant: None,
            theme: None,
            user_style: StyleRefinement::default(),
            style_modifier: None,
            row_style_modifier: None,
            checkbox_style_modifier: None,
            decorator: None,
        }
    }

    /// Sets single- or multi-node selection mode (`Single` by default, or `Multiple` if [`Self::selected_ids`] is bound).
    pub fn selection_mode(mut self, mode: TreeSelectionMode) -> Self {
        self.selection_mode = Some(mode);
        self
    }

    /// Binds a reactive single-selection value (`Signal<Option<SharedString>>`, `Signal<SharedString>`, or property).
    pub fn selected(mut self, value: impl IntoSelectionValue) -> Self {
        self.selected = Some(value.into_selection_value());
        self
    }

    /// Binds a controlled set of selected node IDs for multi-selection (and defaults mode to [`TreeSelectionMode::Multiple`]).
    pub fn selected_ids(mut self, ids: Signal<BTreeSet<SharedString>>) -> Self {
        self.selected_ids = Some(ids);
        self
    }

    /// Binds a controlled set of expanded branch node IDs.
    pub fn expanded(mut self, expanded: Signal<BTreeSet<SharedString>>) -> Self {
        self.expanded = Some(expanded);
        self
    }

    /// Pre-expands specific branch IDs when using uncontrolled expansion state.
    pub fn default_expanded(
        mut self,
        ids: impl IntoIterator<Item = impl Into<SharedString>>,
    ) -> Self {
        self.default_expanded
            .extend(ids.into_iter().map(Into::into));
        self
    }

    /// Expands every initial branch when using uncontrolled expansion state.
    pub fn default_expand_all(mut self, expand_all: bool) -> Self {
        self.default_expand_all = expand_all;
        self
    }

    /// Controls whether single-clicking a branch row also toggles expansion (`false` by default; chevron always toggles).
    pub fn toggle_on_click(mut self, toggle: bool) -> Self {
        self.toggle_on_click = toggle;
        self
    }

    /// Sets horizontal indentation per nesting level (`16px` by default).
    pub fn indent_width(mut self, width: Pixels) -> Self {
        self.indent_width = width.max(px(0.0));
        self
    }

    /// Controls rendering of vertical ancestor indent guide lines (`true` by default).
    pub fn indent_guides(mut self, show: bool) -> Self {
        self.indent_guides = show;
        self
    }

    /// Sets a fixed row height used by the virtualized list (overrides recipe/variant row height; minimum `16px`).
    pub fn row_height(mut self, height: Pixels) -> Self {
        self.row_height = Some(height.max(px(MIN_ROW_HEIGHT_PX)));
        self
    }

    /// Sets the message displayed when there are zero visible rows.
    pub fn empty_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.empty_label = label.into();
        self
    }

    /// Sets the accessible label on the [`Role::Tree`] container.
    pub fn accessible_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.accessible_label = label.into();
        self
    }

    /// Disables all pointer and keyboard interaction when `true`.
    pub fn disabled(mut self, disabled: impl Into<Property<bool>>) -> Self {
        self.disabled = disabled.into();
        self
    }

    /// Reuses an application-owned [`FocusHandle`] on the tree container.
    pub fn focus_handle(mut self, handle: FocusHandle) -> Self {
        self.focus_handle = Some(handle);
        self
    }

    /// Reuses an application-owned [`ListScrollHandle`] for programmatic scroll control.
    pub fn scroll_handle(mut self, handle: ListScrollHandle) -> Self {
        self.scroll_handle = Some(handle);
        self
    }

    /// Enables node checkboxes using [`TreeCheckMode::Cascade`] or [`TreeCheckMode::Independent`].
    pub fn checkable(mut self, mode: TreeCheckMode) -> Self {
        self.check_mode = Some(mode);
        self
    }

    /// Binds a controlled set of checked leaf/node IDs (enables [`TreeCheckMode::Cascade`] unless [`Self::checkable`] is set).
    pub fn checked_ids(mut self, ids: Signal<BTreeSet<SharedString>>) -> Self {
        self.checked_ids = Some(ids);
        self
    }

    /// Pre-checks node IDs when using uncontrolled check state.
    pub fn default_checked(
        mut self,
        ids: impl IntoIterator<Item = impl Into<SharedString>>,
    ) -> Self {
        self.default_checked.extend(ids.into_iter().map(Into::into));
        self
    }

    /// Enables inline node renaming via `F2` / [`TreeViewAction::Rename`] or programmatic [`Self::editing_id`].
    pub fn renamable(mut self, enabled: bool) -> Self {
        self.renamable = enabled;
        self
    }

    /// Binds a controlled signal identifying the node currently being inline-renamed.
    pub fn editing_id(mut self, id: Signal<Option<SharedString>>) -> Self {
        self.editing_id = Some(id);
        self
    }

    /// Enables pointer drag-and-drop reordering and reparenting across tree rows.
    pub fn draggable(mut self, enabled: bool) -> Self {
        self.draggable = enabled;
        self
    }

    /// Registers a callback invoked with the newly selected (or primary clicked) node ID.
    pub fn on_select(
        mut self,
        handler: impl Fn(SharedString, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }

    /// Registers a callback invoked whenever the full selection set changes.
    pub fn on_selection_change(
        mut self,
        handler: impl Fn(Vec<SharedString>, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_selection_change = Some(Rc::new(handler));
        self
    }

    /// Registers a callback invoked when a branch node expands (`true`) or collapses (`false`).
    pub fn on_toggle(
        mut self,
        handler: impl Fn(SharedString, bool, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_toggle = Some(Rc::new(handler));
        self
    }

    /// Registers a callback invoked on `Enter` ([`TreeViewAction::Activate`]) or leaf double-click.
    pub fn on_activate(
        mut self,
        handler: impl Fn(SharedString, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_activate = Some(Rc::new(handler));
        self
    }

    /// Registers a callback invoked when a row receives a secondary click or keyboard context-menu request.
    pub fn on_context_menu(
        mut self,
        handler: impl Fn(TreeContextMenuEvent, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_context_menu = Some(Rc::new(handler));
        self
    }

    /// Registers a callback invoked with the updated checked ID set whenever a node is toggled.
    pub fn on_check_change(
        mut self,
        handler: impl Fn(BTreeSet<SharedString>, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_check_change = Some(Rc::new(handler));
        self
    }

    /// Registers a callback invoked with `(node_id, new_label)` when inline renaming commits.
    pub fn on_rename(
        mut self,
        handler: impl Fn(SharedString, SharedString, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_rename = Some(Rc::new(handler));
        self
    }

    /// Registers a callback invoked with `node_id` when inline renaming is cancelled or left blank.
    pub fn on_rename_cancel(
        mut self,
        handler: impl Fn(SharedString, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_rename_cancel = Some(Rc::new(handler));
        self
    }

    /// Registers a callback invoked when dragged row(s) are dropped onto a valid target.
    pub fn on_drop(
        mut self,
        handler: impl Fn(TreeDropEvent, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_drop = Some(Rc::new(handler));
        self
    }

    /// Replaces the default row body (icon + label + badge) with a custom renderer while keeping indentation, chevron, checkbox, and drag-drop intact.
    pub fn render_row(
        mut self,
        renderer: impl Fn(&TreeRowContext, &mut Context<'_>) -> AnyElement + 'static,
    ) -> Self {
        self.render_row = Some(Rc::new(renderer));
        self
    }

    /// Appends a custom trailing slot on the right edge of each non-editing row (e.g., hover actions or counters).
    pub fn render_trailing(
        mut self,
        renderer: impl Fn(&TreeRowContext, &mut Context<'_>) -> AnyElement + 'static,
    ) -> Self {
        self.render_trailing = Some(Rc::new(renderer));
        self
    }

    /// Binds a custom keyboard `shortcut` to a [`TreeViewAction`] (last matching binding wins).
    pub fn key_binding(mut self, shortcut: impl Into<Shortcut>, action: TreeViewAction) -> Self {
        self.key_bindings.push((shortcut.into(), action));
        self
    }

    /// Overrides icons used by this tree view (merges onto ancestor [`crate::provide_icons`]).
    pub fn icons(mut self, icons: WidgetIcons) -> Self {
        self.icons = icons;
        self
    }

    /// Applies a preset [`ControlSize`] density tier (`Sm`, `Md`, `Lg`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    /// Selects a named variant (`"default"`, `"plain"`, `"compact"`, `"comfortable"`).
    pub fn variant(mut self, name: impl Into<String>) -> Self {
        self.variant = Some(name.into());
        self
    }

    /// Pins this tree view to a specific [`WidgetThemeRuntime`] instead of resolving from context.
    pub fn theme(mut self, theme: WidgetThemeRuntime) -> Self {
        self.theme = Some(theme);
        self
    }

    /// Customizes the resolved [`TreeViewStyle`] after theme resolution.
    pub fn style_with(mut self, f: impl Fn(&mut TreeViewStyle) + 'static) -> Self {
        self.style_modifier = Some(Rc::new(move |style, _| {
            f(style);
            Ok(())
        }));
        self
    }

    /// Customizes the resolved [`TreeViewStyle`] with reactive [`ReadContext`] access.
    pub fn style_with_cx(
        mut self,
        f: impl Fn(&mut TreeViewStyle, &ReadContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.style_modifier = Some(Rc::new(f));
        self
    }

    /// Customizes the resolved [`TreeRowStyle`] per row state.
    pub fn row_style_with(mut self, f: impl Fn(&mut TreeRowStyle, TreeRowState) + 'static) -> Self {
        self.row_style_modifier = Some(Rc::new(move |style, state, _| {
            f(style, state);
            Ok(())
        }));
        self
    }

    /// Customizes the resolved [`TreeRowStyle`] with reactive [`ReadContext`] access.
    pub fn row_style_with_cx(
        mut self,
        f: impl Fn(&mut TreeRowStyle, TreeRowState, &ReadContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.row_style_modifier = Some(Rc::new(f));
        self
    }

    /// Customizes the resolved [`TreeCheckboxStyle`] per checkbox state.
    pub fn checkbox_style_with(
        mut self,
        f: impl Fn(&mut TreeCheckboxStyle, TreeCheckboxState) + 'static,
    ) -> Self {
        self.checkbox_style_modifier = Some(Rc::new(move |style, state, _| {
            f(style, state);
            Ok(())
        }));
        self
    }

    /// Customizes the resolved [`TreeCheckboxStyle`] with reactive [`ReadContext`] access.
    pub fn checkbox_style_with_cx(
        mut self,
        f: impl Fn(&mut TreeCheckboxStyle, TreeCheckboxState, &ReadContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.checkbox_style_modifier = Some(Rc::new(f));
        self
    }

    /// Wraps or transforms the built tree container before it is returned from [`Render`].
    pub fn decorate<E: IntoElement + 'static>(
        mut self,
        f: impl FnOnce(Div, &mut Context<'_>) -> Result<E> + 'static,
    ) -> Self {
        self.decorator = Some(Box::new(move |div, cx| Ok(f(div, cx)?.into_element())));
        self
    }
}

impl Styled for TreeView {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.user_style
    }
}

#[derive(Clone, Debug)]
struct DragSession {
    primary_id: SharedString,
    source_ids: Vec<SharedString>,
    start_view: Origin,
    viewport_top_y: f32,
    active: bool,
}

#[derive(Clone)]
struct TreeController {
    selection_mode: TreeSelectionMode,
    toggle_on_click: bool,
    check_mode: Option<TreeCheckMode>,
    renamable: bool,
    draggable: bool,
    row_height_px: f32,
    nodes_source: TreeNodesSource,
    expanded_sig: Signal<BTreeSet<SharedString>>,
    selected_prop: Option<SelectionValue>,
    internal_selected: Signal<Option<SharedString>>,
    selected_ids_sig: Signal<BTreeSet<SharedString>>,
    checked_ids_sig: Signal<BTreeSet<SharedString>>,
    editing_id_sig: Signal<Option<SharedString>>,
    active_id: Signal<Option<SharedString>>,
    selection_anchor: Signal<Option<SharedString>>,
    active_drop: Signal<Option<(SharedString, TreeDropPosition)>>,
    scroll_handle: ListScrollHandle,
    disabled_prop: Property<bool>,
    tree_focus: FocusHandle,
    on_select: Option<SelectCallback>,
    on_selection_change: Option<SelectionChangeCallback>,
    on_toggle: Option<ToggleCallback>,
    on_activate: Option<ActivateCallback>,
    on_context_menu: Option<ContextMenuCallback>,
    on_check_change: Option<CheckChangeCallback>,
    on_rename: Option<RenameCallback>,
    on_rename_cancel: Option<RenameCancelCallback>,
    on_drop: Option<DropCallback>,
    last_click: Rc<RefCell<Option<(Instant, SharedString)>>>,
    drag_session: Rc<RefCell<Option<DragSession>>>,
}

impl TreeController {
    fn flatten_now(&self, cx: &Context<'_>) -> Result<FlattenedTree> {
        let roots = self.nodes_source.read_in(cx)?;
        let expanded = cx.read(self.expanded_sig)?;
        Ok(flatten_tree(&roots, expanded))
    }

    fn current_single_selected(&self, cx: &Context<'_>) -> Result<Option<SharedString>> {
        match &self.selected_prop {
            Some(sel) => sel.read_in(cx),
            None => Ok(cx.read(self.internal_selected)?.clone()),
        }
    }

    fn is_id_selected(&self, id: &SharedString, cx: &Context<'_>) -> Result<bool> {
        Ok(match self.selection_mode {
            TreeSelectionMode::Single => self.current_single_selected(cx)?.as_ref() == Some(id),
            TreeSelectionMode::Multiple => cx.read(self.selected_ids_sig)?.contains(id),
        })
    }

    fn resolve_active_index(
        &self,
        flat: &FlattenedTree,
        cx: &Context<'_>,
    ) -> Result<Option<usize>> {
        if let Some(id) = cx.read(self.active_id)?.as_ref()
            && let Some(&idx) = flat.index_by_id.get(id)
            && !flat.rows[idx].disabled
        {
            return Ok(Some(idx));
        }
        if self.selection_mode == TreeSelectionMode::Single
            && let Some(sel) = self.current_single_selected(cx)?
            && let Some(&idx) = flat.index_by_id.get(&sel)
            && !flat.rows[idx].disabled
        {
            return Ok(Some(idx));
        }
        if self.selection_mode == TreeSelectionMode::Multiple {
            let ids = cx.read(self.selected_ids_sig)?;
            if let Some(idx) = flat
                .enabled_indices
                .iter()
                .copied()
                .find(|&idx| ids.contains(&flat.rows[idx].id))
            {
                return Ok(Some(idx));
            }
        }
        Ok(flat.enabled_indices.first().copied())
    }

    fn move_cursor_to(
        &self,
        row_idx: usize,
        flat: &FlattenedTree,
        cx: &mut Context<'_>,
    ) -> Result<()> {
        let Some(row) = flat.rows.get(row_idx) else {
            return Ok(());
        };
        if row.disabled {
            return Ok(());
        }
        cx.set(self.active_id, Some(row.id.clone()))?;
        self.scroll_handle
            .scroll_to(row_idx, ScrollAlignment::Nearest);
        Ok(())
    }

    fn commit_single_selection(&self, id: SharedString, cx: &mut Context<'_>) -> Result<()> {
        if self.selected_prop.is_none() {
            cx.set(self.internal_selected, Some(id.clone()))?;
        }
        cx.set(self.selection_anchor, Some(id.clone()))?;
        if let Some(cb) = &self.on_select {
            cb(id.clone(), cx)?;
        }
        if let Some(cb) = &self.on_selection_change {
            cb(vec![id], cx)?;
        }
        Ok(())
    }

    fn commit_multi_set(
        &self,
        next_set: BTreeSet<SharedString>,
        primary_id: Option<SharedString>,
        flat: &FlattenedTree,
        cx: &mut Context<'_>,
    ) -> Result<()> {
        cx.set(self.selected_ids_sig, next_set.clone())?;
        if let Some(id) = primary_id
            && let Some(cb) = &self.on_select
        {
            cb(id, cx)?;
        }
        if let Some(cb) = &self.on_selection_change {
            let mut ordered: Vec<SharedString> = flat
                .rows
                .iter()
                .filter(|r| !r.disabled && next_set.contains(&r.id))
                .map(|r| r.id.clone())
                .collect();
            for id in &next_set {
                if !flat.index_by_id.contains_key(id) {
                    ordered.push(id.clone());
                }
            }
            cb(ordered, cx)?;
        }
        Ok(())
    }

    fn apply_range_selection(
        &self,
        target_idx: usize,
        flat: &FlattenedTree,
        additive: bool,
        cx: &mut Context<'_>,
    ) -> Result<()> {
        let anchor_idx = cx
            .read(self.selection_anchor)?
            .as_ref()
            .and_then(|id| flat.index_by_id.get(id).copied())
            .filter(|&idx| !flat.rows[idx].disabled)
            .unwrap_or(target_idx);
        let (lo, hi) = if anchor_idx <= target_idx {
            (anchor_idx, target_idx)
        } else {
            (target_idx, anchor_idx)
        };
        let mut next = if additive {
            cx.read(self.selected_ids_sig)?.clone()
        } else {
            BTreeSet::new()
        };
        for row in &flat.rows[lo..=hi] {
            if !row.disabled {
                next.insert(row.id.clone());
            }
        }
        let target_id = flat.rows[target_idx].id.clone();
        self.commit_multi_set(next, Some(target_id), flat, cx)
    }

    fn select_row_at(
        &self,
        row_idx: usize,
        flat: &FlattenedTree,
        toggle_multi: bool,
        range_multi: bool,
        cx: &mut Context<'_>,
    ) -> Result<()> {
        let Some(row) = flat.rows.get(row_idx) else {
            return Ok(());
        };
        if row.disabled {
            return Ok(());
        }
        let id = row.id.clone();
        self.move_cursor_to(row_idx, flat, cx)?;
        match self.selection_mode {
            TreeSelectionMode::Single => self.commit_single_selection(id, cx),
            TreeSelectionMode::Multiple => {
                if range_multi {
                    self.apply_range_selection(row_idx, flat, toggle_multi, cx)
                } else if toggle_multi {
                    let mut next = cx.read(self.selected_ids_sig)?.clone();
                    let inserted = if next.contains(&id) {
                        next.remove(&id);
                        false
                    } else {
                        next.insert(id.clone());
                        true
                    };
                    cx.set(self.selection_anchor, Some(id.clone()))?;
                    self.commit_multi_set(next, inserted.then_some(id), flat, cx)
                } else {
                    let mut next = BTreeSet::new();
                    next.insert(id.clone());
                    cx.set(self.selection_anchor, Some(id.clone()))?;
                    self.commit_multi_set(next, Some(id), flat, cx)
                }
            }
        }
    }

    fn set_branch_expanded(
        &self,
        id: SharedString,
        expand: bool,
        cx: &mut Context<'_>,
    ) -> Result<()> {
        let changed = cx.update_in_place(self.expanded_sig, |set| {
            if expand {
                set.insert(id.clone())
            } else {
                set.remove(&id)
            }
        })?;
        if changed && let Some(cb) = &self.on_toggle {
            cb(id.clone(), expand, cx)?;
        }
        if !expand {
            let flat_after = self.flatten_now(cx)?;
            let active_missing = cx
                .read(self.active_id)?
                .as_ref()
                .is_some_and(|aid| !flat_after.index_by_id.contains_key(aid));
            if active_missing {
                let target = flat_after
                    .index_by_id
                    .get(&id)
                    .copied()
                    .and_then(|idx| {
                        if !flat_after.rows[idx].disabled {
                            Some(idx)
                        } else {
                            find_nearest_enabled_ancestor(&flat_after, idx)
                        }
                    })
                    .or_else(|| flat_after.enabled_indices.first().copied());
                if let Some(idx) = target {
                    self.move_cursor_to(idx, &flat_after, cx)?;
                } else {
                    cx.set(self.active_id, None)?;
                }
            }
        }
        Ok(())
    }

    fn toggle_branch_by_id(&self, id: SharedString, cx: &mut Context<'_>) -> Result<()> {
        let is_expanded = cx.read(self.expanded_sig)?.contains(&id);
        self.set_branch_expanded(id, !is_expanded, cx)
    }

    fn activate_row(
        &self,
        row_idx: usize,
        flat: &FlattenedTree,
        cx: &mut Context<'_>,
    ) -> Result<()> {
        let Some(row) = flat.rows.get(row_idx) else {
            return Ok(());
        };
        if row.disabled {
            return Ok(());
        }
        let id = row.id.clone();
        self.move_cursor_to(row_idx, flat, cx)?;
        if self.selection_mode == TreeSelectionMode::Single {
            self.commit_single_selection(id.clone(), cx)?;
        } else {
            let mut next = cx.read(self.selected_ids_sig)?.clone();
            if next.is_empty() {
                next.insert(id.clone());
                cx.set(self.selection_anchor, Some(id.clone()))?;
                self.commit_multi_set(next, Some(id.clone()), flat, cx)?;
            }
        }
        if let Some(cb) = &self.on_activate {
            cb(id, cx)?;
        } else if row.is_branch {
            self.toggle_branch_by_id(id, cx)?;
        }
        Ok(())
    }

    fn toggle_check_id(&self, id: &SharedString, cx: &mut Context<'_>) -> Result<()> {
        let Some(mode) = self.check_mode else {
            return Ok(());
        };
        let roots = self.nodes_source.read_in(cx)?;
        let current = cx.read(self.checked_ids_sig)?;
        let next = toggle_checked_node(&roots, current, id, mode);
        if &next != current {
            cx.set(self.checked_ids_sig, next.clone())?;
            if let Some(cb) = &self.on_check_change {
                cb(next, cx)?;
            }
        }
        Ok(())
    }

    fn start_rename_id(&self, id: SharedString, cx: &mut Context<'_>) -> Result<()> {
        if !self.renamable {
            return Ok(());
        }
        cx.set(self.editing_id_sig, Some(id))
    }

    fn finish_rename(
        &self,
        id: SharedString,
        raw_text: &str,
        restore_focus: bool,
        cx: &mut Context<'_>,
    ) -> Result<()> {
        let trimmed = raw_text.trim();
        cx.set(self.editing_id_sig, None)?;
        if restore_focus {
            cx.focus(self.tree_focus)?;
        }
        if trimmed.is_empty() {
            if let Some(cb) = &self.on_rename_cancel {
                cb(id, cx)?;
            }
        } else if let Some(cb) = &self.on_rename {
            cb(id, SharedString::from(trimmed.to_owned()), cx)?;
        }
        Ok(())
    }

    fn cancel_rename(
        &self,
        id: SharedString,
        restore_focus: bool,
        cx: &mut Context<'_>,
    ) -> Result<()> {
        cx.set(self.editing_id_sig, None)?;
        if restore_focus {
            cx.focus(self.tree_focus)?;
        }
        if let Some(cb) = &self.on_rename_cancel {
            cb(id, cx)?;
        }
        Ok(())
    }

    fn open_context_menu(
        &self,
        id: SharedString,
        position: Origin,
        cx: &mut Context<'_>,
    ) -> Result<()> {
        let Some(cb) = &self.on_context_menu else {
            return Ok(());
        };
        cx.focus(self.tree_focus)?;
        let flat = self.flatten_now(cx)?;
        if let Some(&idx) = flat.index_by_id.get(&id) {
            if flat.rows[idx].disabled {
                return Ok(());
            }
            if !self.is_id_selected(&id, cx)? {
                self.select_row_at(idx, &flat, false, false, cx)?;
            } else {
                self.move_cursor_to(idx, &flat, cx)?;
            }
        }
        cb(TreeContextMenuEvent { id, position }, cx)
    }

    fn clear_drag(&self, cx: &mut Context<'_>) -> Result<()> {
        *self.drag_session.borrow_mut() = None;
        if cx.read(self.active_drop)?.is_some() {
            cx.set(self.active_drop, None)?;
        }
        Ok(())
    }

    fn collect_drag_sources(
        &self,
        primary_id: &SharedString,
        flat: &FlattenedTree,
        cx: &Context<'_>,
    ) -> Result<Vec<SharedString>> {
        if self.selection_mode == TreeSelectionMode::Multiple {
            let selected = cx.read(self.selected_ids_sig)?;
            if selected.contains(primary_id) {
                let ordered: Vec<SharedString> = flat
                    .rows
                    .iter()
                    .filter(|r| !r.disabled && selected.contains(&r.id))
                    .map(|r| r.id.clone())
                    .collect();
                if !ordered.is_empty() {
                    return Ok(ordered);
                }
            }
        }
        Ok(vec![primary_id.clone()])
    }
}

fn append_indent_slots(
    mut container: solor::Div,
    depth: usize,
    slot_width: Pixels,
    indent_guides: bool,
    root_visual: Signal<TreeViewStyle>,
) -> solor::Div {
    for _ in 0..depth {
        let mut slot = div()
            .w(slot_width)
            .h_full()
            .flex_shrink(0.0)
            .flex()
            .flex_row()
            .justify_center();
        if indent_guides {
            slot = slot.child(
                div()
                    .w(Property::from_signal(root_visual, |v| {
                        Length::from(v.guide_width)
                    }))
                    .h_full()
                    .bg(Property::from_signal(root_visual, |v| {
                        Background::Fixed(Fill::Solid(v.guide_bg))
                    })),
            );
        }
        container = container.child(slot);
    }
    container
}

impl Render for TreeView {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let explicit_theme = self.theme;
        let runtime = resolve_widget_theme(cx, explicit_theme);
        let resolved_icons = Rc::new(resolve_icons(cx, &self.icons));
        let cfg = Rc::new(TreeStyleConfig {
            runtime,
            variant: self.variant,
            size: self.size,
            style_modifier: self.style_modifier,
            row_style_modifier: self.row_style_modifier,
            checkbox_style_modifier: self.checkbox_style_modifier,
        });

        let nodes_source = self.nodes;
        let selection_mode = self
            .selection_mode
            .unwrap_or(if self.selected_ids.is_some() {
                TreeSelectionMode::Multiple
            } else {
                TreeSelectionMode::Single
            });
        let check_mode = self.check_mode.or(if self.checked_ids.is_some() {
            Some(TreeCheckMode::Cascade)
        } else {
            None
        });
        let initial_nodes = nodes_source.read_in(cx).unwrap_or_else(|_| Rc::from([]));
        let mut initial_expanded = self.default_expanded;
        if self.default_expand_all {
            collect_all_branch_ids(&initial_nodes, &mut initial_expanded);
        }

        let expanded_sig = self.expanded.unwrap_or_else(|| cx.signal(initial_expanded));
        let selected_prop = self.selected;
        let internal_selected = cx.signal(None::<SharedString>);
        let selected_ids_sig = self
            .selected_ids
            .unwrap_or_else(|| cx.signal(BTreeSet::new()));
        let checked_ids_sig = self
            .checked_ids
            .unwrap_or_else(|| cx.signal(self.default_checked));
        let editing_id_sig = self.editing_id.unwrap_or_else(|| cx.signal(None));
        let active_drop = cx.signal(None::<(SharedString, TreeDropPosition)>);

        let flat_tree = cx
            .derived({
                let nodes_source = nodes_source.clone();
                move |r| {
                    let roots = nodes_source.read_rc(r)?;
                    let expanded = r.read(expanded_sig)?;
                    Ok(flatten_tree(&roots, expanded))
                }
            })
            .expect("tree flattened rows signal");

        let checked_map = cx
            .derived({
                let nodes_source = nodes_source.clone();
                move |r| {
                    let Some(mode) = check_mode else {
                        return Ok(HashMap::new());
                    };
                    let roots = nodes_source.read_rc(r)?;
                    let checked = r.read(checked_ids_sig)?;
                    Ok(compute_checked_map(&roots, checked, mode))
                }
            })
            .expect("tree checked map signal");

        let row_keys = cx
            .derived(move |r| {
                let flat = r.read(flat_tree)?;
                let editing = r.read(editing_id_sig)?.clone();
                Ok(flat
                    .rows
                    .iter()
                    .map(|row| TreeRowKey {
                        id: row.id.clone(),
                        is_branch: row.is_branch,
                        depth: row.depth,
                        is_editing: editing.as_ref() == Some(&row.id),
                    })
                    .collect::<Vec<_>>())
            })
            .expect("tree row keys signal");

        let initial_flat = cx.read(flat_tree).expect("initial flat tree").clone();
        let initial_active = if selection_mode == TreeSelectionMode::Single {
            let sel = match &selected_prop {
                Some(v) => v.read_in(cx).ok().flatten(),
                None => None,
            };
            sel.and_then(|id| initial_flat.index_by_id.get(&id).copied())
                .filter(|&idx| !initial_flat.rows[idx].disabled)
                .or_else(|| initial_flat.enabled_indices.first().copied())
                .map(|idx| initial_flat.rows[idx].id.clone())
        } else {
            initial_flat
                .enabled_indices
                .first()
                .map(|&idx| initial_flat.rows[idx].id.clone())
        };

        let active_id = cx.signal(initial_active.clone());
        let selection_anchor = cx.signal(initial_active);
        let tree_focus = self.focus_handle.unwrap_or_default();
        let (scroll_handle, list_pos_sig) = match self.scroll_handle {
            Some(handle) => (handle, None),
            None => {
                let (handle, pos) = ListScrollHandle::with_position_signal(cx);
                (handle, Some(pos))
            }
        };
        let has_overflow = list_pos_sig.map(|pos_sig| {
            cx.derived(move |r| Ok(r.read(pos_sig)?.is_some_and(|p| p.max_offset_px > 0.5)))
                .expect("tree scrollbar overflow signal")
        });
        let tree_focus_visible = cx.signal(false);
        let disabled_prop = self.disabled;

        let root_visual = cx
            .derived({
                let cfg = Rc::clone(&cfg);
                let disabled_prop = disabled_prop.clone();
                move |r| cfg.compute_root(r, &disabled_prop, tree_focus_visible)
            })
            .expect("tree root visual signal");

        let row_height = self.row_height.unwrap_or_else(|| {
            cx.read(root_visual)
                .map(|v| v.default_row_height)
                .unwrap_or(px(DEFAULT_ROW_HEIGHT_PX))
        });

        let has_rows = cx
            .derived(move |r| Ok(!r.read(flat_tree)?.rows.is_empty()))
            .expect("tree has_rows signal");

        let controller = Rc::new(TreeController {
            selection_mode,
            toggle_on_click: self.toggle_on_click,
            check_mode,
            renamable: self.renamable,
            draggable: self.draggable,
            row_height_px: row_height.get(),
            nodes_source,
            expanded_sig,
            selected_prop: selected_prop.clone(),
            internal_selected,
            selected_ids_sig,
            checked_ids_sig,
            editing_id_sig,
            active_id,
            selection_anchor,
            active_drop,
            scroll_handle: scroll_handle.clone(),
            disabled_prop: disabled_prop.clone(),
            tree_focus,
            on_select: self.on_select,
            on_selection_change: self.on_selection_change,
            on_toggle: self.on_toggle,
            on_activate: self.on_activate,
            on_context_menu: self.on_context_menu,
            on_check_change: self.on_check_change,
            on_rename: self.on_rename,
            on_rename_cancel: self.on_rename_cancel,
            on_drop: self.on_drop,
            last_click: Rc::new(RefCell::new(None)),
            drag_session: Rc::new(RefCell::new(None)),
        });

        let chevron_glyph = resolved_icons.resolve(BuiltinIcon::ChevronRight);
        let check_glyph = resolved_icons.resolve(BuiltinIcon::Check);
        let minus_glyph = resolved_icons.resolve(BuiltinIcon::Minus);
        let indent_width = self.indent_width;
        let indent_guides = self.indent_guides;
        let render_row_custom = self.render_row;
        let render_trailing_custom = self.render_trailing;

        let list = uniform_list(row_keys, row_height, {
            let cfg = Rc::clone(&cfg);
            let controller = Rc::clone(&controller);
            let chevron_glyph = chevron_glyph.clone();
            let check_glyph = check_glyph.clone();
            let minus_glyph = minus_glyph.clone();
            move |key: TreeRowKey| {
                let row_id = key.id.clone();
                let is_branch = key.is_branch;
                let is_editing_row = key.is_editing;
                let controller = Rc::clone(&controller);
                let cfg = Rc::clone(&cfg);
                let chevron_glyph = chevron_glyph.clone();
                let check_glyph = check_glyph.clone();
                let minus_glyph = minus_glyph.clone();
                let render_row_custom = render_row_custom.clone();
                let render_trailing_custom = render_trailing_custom.clone();

                component(move |cx| {
                    let row_snapshot = {
                        let flat = cx.read(flat_tree).expect("flat tree");
                        flat.index_by_id
                            .get(&row_id)
                            .and_then(|&idx| flat.rows.get(idx))
                            .cloned()
                    };
                    let Some(initial_row) = row_snapshot else {
                        return div().h(px(1.0));
                    };

                    let row_hovered = cx.signal(false);
                    let checkbox_hovered = cx.signal(false);
                    let row_disabled = initial_row.disabled;

                    let row_meta = cx
                        .derived({
                            let row_id = row_id.clone();
                            move |r| {
                                let flat = r.read(flat_tree)?;
                                Ok(flat
                                    .index_by_id
                                    .get(&row_id)
                                    .and_then(|&idx| flat.rows.get(idx))
                                    .map(|row| {
                                        (
                                            row.label.clone(),
                                            row.badge.clone(),
                                            row.depth,
                                            row.is_expanded,
                                        )
                                    })
                                    .unwrap_or_else(|| {
                                        (SharedString::from_static(""), None, 0, false)
                                    }))
                            }
                        })
                        .expect("tree row metadata signal");

                    let is_selected = cx
                        .derived({
                            let row_id = row_id.clone();
                            let selected_prop = controller.selected_prop.clone();
                            let internal_selected = controller.internal_selected;
                            let selected_ids_sig = controller.selected_ids_sig;
                            let mode = controller.selection_mode;
                            move |r| {
                                if row_disabled {
                                    return Ok(false);
                                }
                                Ok(match mode {
                                    TreeSelectionMode::Single => {
                                        let cur = match &selected_prop {
                                            Some(sel) => sel.read(r)?,
                                            None => r.read(internal_selected)?.clone(),
                                        };
                                        cur.as_ref() == Some(&row_id)
                                    }
                                    TreeSelectionMode::Multiple => {
                                        r.read(selected_ids_sig)?.contains(&row_id)
                                    }
                                })
                            }
                        })
                        .expect("tree row selected signal");

                    let row_checked = cx
                        .derived({
                            let row_id = row_id.clone();
                            let has_check_mode = controller.check_mode.is_some();
                            move |r| {
                                if !has_check_mode {
                                    return Ok(None);
                                }
                                let map = r.read(checked_map)?;
                                Ok(Some(
                                    map.get(&row_id).copied().unwrap_or(Checked::Unchecked),
                                ))
                            }
                        })
                        .expect("tree row checked signal");

                    let checkbox_checked_sig = cx
                        .derived(move |r| Ok(r.read(row_checked)?.unwrap_or(Checked::Unchecked)))
                        .expect("tree row checkbox state signal");

                    let is_active = cx
                        .derived({
                            let row_id = row_id.clone();
                            move |r| {
                                Ok(!row_disabled && r.read(active_id)?.as_ref() == Some(&row_id))
                            }
                        })
                        .expect("tree row active signal");

                    let is_highlighted = cx
                        .derived(move |r| {
                            Ok(!row_disabled && (*r.read(row_hovered)? || *r.read(is_active)?))
                        })
                        .expect("tree row highlighted signal");

                    let row_focus_visible = cx
                        .derived(move |r| {
                            Ok(!row_disabled
                                && *r.read(is_active)?
                                && *r.read(tree_focus_visible)?)
                        })
                        .expect("tree row focus visible signal");

                    let row_visual = cx
                        .derived({
                            let cfg = Rc::clone(&cfg);
                            let disabled_prop = controller.disabled_prop.clone();
                            move |r| {
                                cfg.compute_row(
                                    r,
                                    row_disabled,
                                    &disabled_prop,
                                    is_selected,
                                    is_highlighted,
                                    row_focus_visible,
                                )
                            }
                        })
                        .expect("tree row visual signal");

                    let is_expanded_sig = cx
                        .derived(move |r| Ok(r.read(row_meta)?.3))
                        .expect("tree row expanded signal");

                    let row_drop = cx
                        .derived({
                            let row_id = row_id.clone();
                            move |r| {
                                Ok(r.read(active_drop)?
                                    .as_ref()
                                    .filter(|(id, _)| id == &row_id)
                                    .map(|(_, pos)| *pos))
                            }
                        })
                        .expect("tree row drop state");

                    let row_render_state = cx
                        .derived({
                            let row_id = row_id.clone();
                            let disabled_prop = controller.disabled_prop.clone();
                            move |r| {
                                let (label, badge, depth, is_expanded) = r.read(row_meta)?.clone();
                                let disabled = row_disabled || r.read_prop(&disabled_prop)?;
                                Ok(TreeRowRenderState {
                                    id: row_id.clone(),
                                    label,
                                    badge,
                                    depth,
                                    is_branch,
                                    is_expanded,
                                    is_selected: *r.read(is_selected)?,
                                    is_active: *r.read(is_active)?,
                                    is_hovered: !disabled && *r.read(row_hovered)?,
                                    disabled,
                                    checked: *r.read(row_checked)?,
                                })
                            }
                        })
                        .expect("tree row render state");

                    let row_ctx = TreeRowContext {
                        id: row_id.clone(),
                        state: row_render_state,
                    };

                    let chevron_fg = cx
                        .derived(move |r| Ok(r.read(row_visual)?.chevron_fg))
                        .expect("tree chevron fg");
                    let icon_fg = cx
                        .derived(move |r| Ok(r.read(row_visual)?.icon_fg))
                        .expect("tree icon fg");

                    let slot_width = indent_width.max(px(MIN_CHEVRON_SLOT_WIDTH_PX));
                    let mut chevron_slot = div()
                        .w(slot_width)
                        .h_full()
                        .flex_shrink(0.0)
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_center();

                    if is_branch {
                        let chevron_el = div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_center()
                            .transform(Property::from_signal(is_expanded_sig, |&exp| {
                                if exp {
                                    Rc::from([Transform::RotateDegrees(90.0)])
                                } else {
                                    Rc::from([])
                                }
                            }))
                            .child(chevron_glyph.render(
                                &IconContext {
                                    size: Property::from_signal(row_visual, |v| {
                                        Length::from(v.chevron_size)
                                    }),
                                    color: chevron_fg,
                                },
                                cx,
                            ));
                        chevron_slot = chevron_slot.child(chevron_el);
                        if !row_disabled {
                            let controller = Rc::clone(&controller);
                            let row_id = row_id.clone();
                            chevron_slot = chevron_slot.on_pointer_down(move |event, cx| {
                                if !event.is_primary_action()
                                    || controller.disabled_prop.read_in(cx)?
                                {
                                    return Ok(());
                                }
                                cx.focus(controller.tree_focus)?;
                                controller.toggle_branch_by_id(row_id.clone(), cx)
                            });
                        }
                    }

                    let row_border_color = cx
                        .derived(move |r| {
                            if *r.read(row_drop)? == Some(TreeDropPosition::Inside) {
                                Ok(r.read(root_visual)?.drop_border_color)
                            } else if *r.read(row_focus_visible)? {
                                Ok(r.read(row_visual)?.focus_ring_color)
                            } else {
                                Ok(Rgba::new(0, 0, 0, 0))
                            }
                        })
                        .expect("tree row border color");

                    let mut row = div()
                        .relative()
                        .w_full()
                        .h(row_height)
                        .min_h(Property::from_signal(row_visual, |v| {
                            Length::from(v.min_height)
                        }))
                        .pl(Property::from_signal(row_visual, |v| {
                            AbsoluteLength::from(v.padding_left)
                        }))
                        .pr(Property::from_signal(row_visual, |v| {
                            AbsoluteLength::from(v.padding_right)
                        }))
                        .gap(Property::from_signal(row_visual, |v| {
                            AbsoluteLength::from(v.gap)
                        }))
                        .rounded(Property::from_signal(row_visual, |v| {
                            AbsoluteLength::from(v.radius)
                        }))
                        .bg(Property::from_signal(row_visual, |v| {
                            Background::Fixed(v.bg.clone())
                        }))
                        .border(px(1.5))
                        .border_solid()
                        .border_color(Property::from_signal(row_border_color, |&c| c))
                        .opacity(Property::from_signal(row_visual, |v| v.opacity))
                        .cursor(Property::from_signal(row_visual, |v| v.cursor))
                        .flex()
                        .flex_row()
                        .items_center()
                        .role(Role::TreeItem)
                        .label(Property::from_signal(row_meta, |m| m.0.clone()))
                        .level(initial_row.depth + 1)
                        .selected(Property::from_signal(is_selected, |&s| s))
                        .disabled(row_disabled)
                        .child(
                            append_indent_slots(
                                div()
                                    .h_full()
                                    .flex_shrink(0.0)
                                    .flex()
                                    .flex_row()
                                    .items_center(),
                                initial_row.depth,
                                slot_width,
                                indent_guides,
                                root_visual,
                            )
                            .child(chevron_slot),
                        );

                    if is_branch {
                        row = row.expanded(Property::from_signal(is_expanded_sig, |&e| e));
                    }
                    if controller.check_mode.is_some() {
                        row = row.checked(Property::from_signal(checkbox_checked_sig, |&c| c));
                        let cb_visual = cx
                            .derived({
                                let cfg = Rc::clone(&cfg);
                                let disabled_prop = controller.disabled_prop.clone();
                                move |r| {
                                    cfg.compute_checkbox(
                                        r,
                                        row_disabled,
                                        &disabled_prop,
                                        checkbox_hovered,
                                        checkbox_checked_sig,
                                    )
                                }
                            })
                            .expect("tree checkbox visual signal");
                        let cb_fg = cx
                            .derived(move |r| Ok(r.read(cb_visual)?.fg))
                            .expect("tree checkbox fg");
                        let check_icon_el = check_glyph.render(
                            &IconContext {
                                size: Property::from_signal(cb_visual, |_| Length::from(px(11.0))),
                                color: cb_fg,
                            },
                            cx,
                        );
                        let minus_icon_el = minus_glyph.render(
                            &IconContext {
                                size: Property::from_signal(cb_visual, |_| Length::from(px(11.0))),
                                color: cb_fg,
                            },
                            cx,
                        );
                        let mut cb_box = div()
                            .w(Property::from_signal(cb_visual, |v| Length::from(v.size)))
                            .h(Property::from_signal(cb_visual, |v| Length::from(v.size)))
                            .rounded(Property::from_signal(cb_visual, |v| {
                                AbsoluteLength::from(v.radius)
                            }))
                            .border(Property::from_signal(cb_visual, |v| {
                                AbsoluteLength::from(v.border_width)
                            }))
                            .border_style(Property::from_signal(cb_visual, |v| v.border_style))
                            .border_color(Property::from_signal(cb_visual, |v| v.border_color))
                            .bg(Property::from_signal(cb_visual, |v| {
                                Background::Fixed(v.bg.clone())
                            }))
                            .opacity(Property::from_signal(cb_visual, |v| v.opacity))
                            .flex_shrink(0.0)
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_center()
                            .child(
                                div()
                                    .display(Property::from_signal(checkbox_checked_sig, |&c| {
                                        if c == Checked::Checked {
                                            Display::Flex
                                        } else {
                                            Display::None
                                        }
                                    }))
                                    .items_center()
                                    .justify_center()
                                    .child(check_icon_el),
                            )
                            .child(
                                div()
                                    .display(Property::from_signal(checkbox_checked_sig, |&c| {
                                        if c == Checked::Mixed {
                                            Display::Flex
                                        } else {
                                            Display::None
                                        }
                                    }))
                                    .items_center()
                                    .justify_center()
                                    .child(minus_icon_el),
                            );
                        if !row_disabled {
                            let controller = Rc::clone(&controller);
                            let row_id = row_id.clone();
                            cb_box = cb_box
                                .on_hover(move |entered, cx| cx.set(checkbox_hovered, entered))
                                .on_pointer_down(move |event, cx| {
                                    if !event.is_primary_action()
                                        || controller.disabled_prop.read_in(cx)?
                                    {
                                        return Ok(());
                                    }
                                    cx.focus(controller.tree_focus)?;
                                    cx.set(controller.active_id, Some(row_id.clone()))?;
                                    controller.toggle_check_id(&row_id, cx)
                                });
                        }
                        row = row.child(cb_box);
                    }

                    if is_editing_row && !row_disabled {
                        let edit_state = cx.signal({
                            let mut s = TextInputState::new(initial_row.label.as_str());
                            s.select_all();
                            s
                        });
                        let settled = Rc::new(Cell::new(false));
                        let mut editor = TextInput::new(edit_state)
                            .size(ControlSize::Sm)
                            .full_width(true)
                            .auto_focus(true)
                            .on_submit({
                                let controller = Rc::clone(&controller);
                                let row_id = row_id.clone();
                                let settled = Rc::clone(&settled);
                                move |text_val, cx| {
                                    if settled.replace(true) {
                                        return Ok(());
                                    }
                                    controller.finish_rename(row_id.clone(), text_val, true, cx)
                                }
                            })
                            .on_blur({
                                let controller = Rc::clone(&controller);
                                let row_id = row_id.clone();
                                let settled = Rc::clone(&settled);
                                move |cx| {
                                    if settled.replace(true) {
                                        return Ok(());
                                    }
                                    let text_val = cx.read(edit_state)?.text().to_owned();
                                    controller.finish_rename(row_id.clone(), &text_val, false, cx)
                                }
                            });
                        if let Some(rt) = explicit_theme {
                            editor = editor.theme(rt);
                        }
                        let editor_wrap = div()
                            .flex_1()
                            .min_w(px(0.0))
                            .on_pointer_down(|_, _| Ok(()))
                            .on_key_down({
                                let controller = Rc::clone(&controller);
                                let row_id = row_id.clone();
                                let settled = Rc::clone(&settled);
                                move |event, cx| {
                                    if event.key == Key::Named(NamedKey::Escape) {
                                        if !settled.replace(true) {
                                            controller.cancel_rename(row_id.clone(), true, cx)?;
                                        }
                                        cx.prevent_default();
                                    }
                                    Ok(())
                                }
                            })
                            .child(editor);
                        row = row.child(editor_wrap);
                    } else if let Some(custom_row) = &render_row_custom {
                        row = row.child(
                            div()
                                .flex_1()
                                .min_w(px(0.0))
                                .flex()
                                .flex_row()
                                .items_center()
                                .child(custom_row(&row_ctx, cx)),
                        );
                    } else {
                        if let Some(icon) = &initial_row.icon {
                            let collapsed_el = icon.render(
                                &IconContext {
                                    size: Property::from_signal(row_visual, |v| {
                                        Length::from(v.icon_size)
                                    }),
                                    color: icon_fg,
                                },
                                cx,
                            );
                            if let Some(exp_icon) = &initial_row.expanded_icon {
                                let expanded_el = exp_icon.render(
                                    &IconContext {
                                        size: Property::from_signal(row_visual, |v| {
                                            Length::from(v.icon_size)
                                        }),
                                        color: icon_fg,
                                    },
                                    cx,
                                );
                                row = row
                                    .child(
                                        div()
                                            .flex_shrink(0.0)
                                            .display(Property::from_signal(is_expanded_sig, |&e| {
                                                if e { Display::None } else { Display::Flex }
                                            }))
                                            .items_center()
                                            .child(collapsed_el),
                                    )
                                    .child(
                                        div()
                                            .flex_shrink(0.0)
                                            .display(Property::from_signal(is_expanded_sig, |&e| {
                                                if e { Display::Flex } else { Display::None }
                                            }))
                                            .items_center()
                                            .child(expanded_el),
                                    );
                            } else {
                                row = row.child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .flex_shrink(0.0)
                                        .child(collapsed_el),
                                );
                            }
                        }

                        row = row.child(
                            div().flex_1().min_w(px(0.0)).child(
                                text(Property::from_signal(row_meta, |m| m.0.clone()))
                                    .text_size(Property::from_signal(row_visual, |v| {
                                        AbsoluteLength::from(v.label_font_size)
                                    }))
                                    .font_weight(Property::from_signal(row_visual, |v| {
                                        v.label_font_weight
                                    }))
                                    .text_color(Property::from_signal(row_visual, |v| v.label_fg))
                                    .truncate(),
                            ),
                        );

                        if initial_row.badge.is_some() {
                            row = row.child(
                                text(Property::from_signal(row_meta, |m| {
                                    m.1.clone().unwrap_or_else(|| SharedString::from_static(""))
                                }))
                                .text_size(Property::from_signal(row_visual, |v| {
                                    AbsoluteLength::from(v.badge_font_size)
                                }))
                                .font_weight(Property::from_signal(row_visual, |v| {
                                    v.badge_font_weight
                                }))
                                .text_color(Property::from_signal(row_visual, |v| v.badge_fg))
                                .flex_shrink(0.0),
                            );
                        }
                    }

                    if !is_editing_row && let Some(custom_trailing) = &render_trailing_custom {
                        row = row.child(
                            div()
                                .flex_shrink(0.0)
                                .flex()
                                .flex_row()
                                .items_center()
                                .child(custom_trailing(&row_ctx, cx)),
                        );
                    }

                    // Drop insertion line overlays (`Before` top bar / `After` bottom bar).
                    row = row
                        .child(
                            div()
                                .position(Position::Absolute)
                                .left(px(0.0))
                                .right(px(0.0))
                                .top(px(0.0))
                                .h(Property::from_signal(root_visual, |v| {
                                    Length::from(v.drop_height)
                                }))
                                .bg(Property::from_signal(root_visual, |v| {
                                    Background::Fixed(Fill::Solid(v.drop_bg))
                                }))
                                .display(Property::from_signal(row_drop, |&drop| {
                                    if drop == Some(TreeDropPosition::Before) {
                                        Display::Flex
                                    } else {
                                        Display::None
                                    }
                                })),
                        )
                        .child(
                            div()
                                .position(Position::Absolute)
                                .left(px(0.0))
                                .right(px(0.0))
                                .bottom(px(0.0))
                                .h(Property::from_signal(root_visual, |v| {
                                    Length::from(v.drop_height)
                                }))
                                .bg(Property::from_signal(root_visual, |v| {
                                    Background::Fixed(Fill::Solid(v.drop_bg))
                                }))
                                .display(Property::from_signal(row_drop, |&drop| {
                                    if drop == Some(TreeDropPosition::After) {
                                        Display::Flex
                                    } else {
                                        Display::None
                                    }
                                })),
                        );

                    if !row_disabled {
                        row = row.on_hover(move |entered, cx| cx.set(row_hovered, entered));

                        if controller.on_context_menu.is_some() {
                            let controller_cm = Rc::clone(&controller);
                            let row_id_cm = row_id.clone();
                            row = row.on_context_menu(move |event, cx| {
                                if controller_cm.disabled_prop.read_in(cx)? {
                                    return Ok(());
                                }
                                controller_cm.open_context_menu(
                                    row_id_cm.clone(),
                                    event.sample.position,
                                    cx,
                                )
                            });
                        }

                        if !is_editing_row {
                            let controller_ptr = Rc::clone(&controller);
                            let row_id_ptr = row_id.clone();
                            row = row.on_pointer_down(move |event, cx| {
                                if !event.is_primary_action()
                                    || controller_ptr.disabled_prop.read_in(cx)?
                                {
                                    return Ok(());
                                }
                                cx.focus(controller_ptr.tree_focus)?;
                                let flat = controller_ptr.flatten_now(cx)?;
                                let Some(&row_idx) = flat.index_by_id.get(&row_id_ptr) else {
                                    return Ok(());
                                };
                                let mods = event.sample.modifiers;
                                let toggle_multi = mods.is_secondary_shortcut();
                                let range_multi = mods.shift;
                                controller_ptr.select_row_at(
                                    row_idx,
                                    &flat,
                                    toggle_multi,
                                    range_multi,
                                    cx,
                                )?;

                                if controller_ptr.draggable && !toggle_multi && !range_multi {
                                    let scroll_offset = controller_ptr
                                        .scroll_handle
                                        .position()
                                        .map_or(0.0, |p| p.offset_px as f32);
                                    let viewport_top_y = event.bounds().origin.y.get()
                                        + scroll_offset
                                        - (row_idx as f32 * controller_ptr.row_height_px);
                                    let source_ids = controller_ptr.collect_drag_sources(
                                        &row_id_ptr,
                                        &flat,
                                        cx,
                                    )?;
                                    cx.capture_pointer();
                                    *controller_ptr.drag_session.borrow_mut() = Some(DragSession {
                                        primary_id: row_id_ptr.clone(),
                                        source_ids,
                                        start_view: event.sample.position,
                                        viewport_top_y,
                                        active: false,
                                    });
                                }

                                let now = Instant::now();
                                let is_double = !toggle_multi
                                    && !range_multi
                                    && controller_ptr.last_click.borrow().as_ref().is_some_and(
                                        |(prev_at, prev_id)| {
                                            *prev_id == row_id_ptr
                                                && now.saturating_duration_since(*prev_at)
                                                    <= DOUBLE_CLICK_MAX_INTERVAL
                                        },
                                    );
                                if is_double {
                                    *controller_ptr.last_click.borrow_mut() = None;
                                    if is_branch {
                                        if !controller_ptr.toggle_on_click {
                                            controller_ptr
                                                .toggle_branch_by_id(row_id_ptr.clone(), cx)?;
                                        }
                                    } else if let Some(cb) = &controller_ptr.on_activate {
                                        cb(row_id_ptr.clone(), cx)?;
                                    }
                                } else {
                                    *controller_ptr.last_click.borrow_mut() =
                                        Some((now, row_id_ptr.clone()));
                                    if is_branch && controller_ptr.toggle_on_click {
                                        controller_ptr
                                            .toggle_branch_by_id(row_id_ptr.clone(), cx)?;
                                    }
                                }
                                Ok(())
                            });

                            if controller.draggable {
                                let controller_mv = Rc::clone(&controller);
                                let row_id_mv = row_id.clone();
                                row = row.on_pointer_move(move |event, cx| {
                                    let mut session =
                                        match controller_mv.drag_session.borrow().clone() {
                                            Some(s) if s.primary_id == row_id_mv => s,
                                            _ => return Ok(()),
                                        };
                                    if controller_mv.disabled_prop.read_in(cx)? {
                                        return controller_mv.clear_drag(cx);
                                    }
                                    let dx = (event.sample.position.x - session.start_view.x).get();
                                    let dy = (event.sample.position.y - session.start_view.y).get();
                                    if !session.active && dx.hypot(dy) < DRAG_START_THRESHOLD_PX {
                                        return Ok(());
                                    }
                                    if !session.active {
                                        session.active = true;
                                        if let Some(slot) =
                                            controller_mv.drag_session.borrow_mut().as_mut()
                                        {
                                            slot.active = true;
                                        }
                                    }
                                    let roots = controller_mv.nodes_source.read_in(cx)?;
                                    let flat = controller_mv.flatten_now(cx)?;
                                    let scroll_offset = controller_mv
                                        .scroll_handle
                                        .position()
                                        .map_or(0.0, |p| p.offset_px as f32);
                                    let content_y = (event.sample.position.y.get()
                                        - session.viewport_top_y)
                                        + scroll_offset;
                                    let target = resolve_drop_target(
                                        &roots,
                                        &flat,
                                        &session.source_ids,
                                        content_y,
                                        controller_mv.row_height_px,
                                    );
                                    cx.set(controller_mv.active_drop, target)?;
                                    Ok(())
                                });

                                let controller_up = Rc::clone(&controller);
                                let row_id_up = row_id.clone();
                                row = row.on_pointer_up(move |_, cx| {
                                    let session = match controller_up.drag_session.borrow().clone()
                                    {
                                        Some(s) if s.primary_id == row_id_up => s,
                                        _ => return Ok(()),
                                    };
                                    let drop_target = cx.read(controller_up.active_drop)?.clone();
                                    controller_up.clear_drag(cx)?;
                                    if session.active
                                        && let Some((target_id, position)) = drop_target
                                        && let Some(cb) = &controller_up.on_drop
                                    {
                                        cb(
                                            TreeDropEvent {
                                                source_ids: session.source_ids,
                                                target_id,
                                                position,
                                            },
                                            cx,
                                        )?;
                                    }
                                    Ok(())
                                });

                                let controller_cancel = Rc::clone(&controller);
                                row = row.on_pointer_cancel(move |_, cx| {
                                    controller_cancel.clear_drag(cx)
                                });
                            }
                        }

                        let mut actions = vec![SemanticActionKind::Click];
                        if is_branch {
                            actions.push(SemanticActionKind::Expand);
                            actions.push(SemanticActionKind::Collapse);
                        }
                        let controller_sem = Rc::clone(&controller);
                        let row_id_sem = row_id.clone();
                        row =
                            row.semantic_actions(actions)
                                .on_semantic_action(move |action, cx| {
                                    if controller_sem.disabled_prop.read_in(cx)? {
                                        return Ok(false);
                                    }
                                    match action.kind() {
                                        SemanticActionKind::Click => {
                                            cx.focus(controller_sem.tree_focus)?;
                                            let flat = controller_sem.flatten_now(cx)?;
                                            if let Some(&idx) = flat.index_by_id.get(&row_id_sem) {
                                                controller_sem
                                                    .select_row_at(idx, &flat, false, false, cx)?;
                                            }
                                            Ok(true)
                                        }
                                        SemanticActionKind::Expand if is_branch => {
                                            controller_sem.set_branch_expanded(
                                                row_id_sem.clone(),
                                                true,
                                                cx,
                                            )?;
                                            Ok(true)
                                        }
                                        SemanticActionKind::Collapse if is_branch => {
                                            controller_sem.set_branch_expanded(
                                                row_id_sem.clone(),
                                                false,
                                                cx,
                                            )?;
                                            Ok(true)
                                        }
                                        _ => Ok(false),
                                    }
                                });
                    }

                    row
                })
            }
        })
        .anchor_to_item()
        .scroll_handle(&scroll_handle)
        .flex_1()
        .min_w(px(0.0))
        .h_full()
        .role(Role::Tree)
        .label(self.accessible_label);

        let mut scrollbar = ThemedScrollbar::for_list(&scroll_handle).variant("thin");
        if let Some(rt) = explicit_theme {
            scrollbar = scrollbar.theme(rt);
        }

        let mut scrollbar_slot = div()
            .h_full()
            .py(px(2.0))
            .flex_shrink(0.0)
            .flex()
            .flex_row()
            .items_stretch()
            .child(scrollbar);
        if let Some(overflow_sig) = has_overflow {
            scrollbar_slot = scrollbar_slot.display(Property::from_signal(overflow_sig, |&show| {
                if show { Display::Flex } else { Display::None }
            }));
        }

        let list_section = div()
            .w_full()
            .flex_1()
            .min_h(px(0.0))
            .gap(px(4.0))
            .display(Property::from_signal(has_rows, |&show| {
                if show { Display::Flex } else { Display::None }
            }))
            .flex_row()
            .items_stretch()
            .child(list)
            .child(scrollbar_slot);

        let empty_section = div()
            .w_full()
            .flex_1()
            .min_h(px(0.0))
            .px(Property::from_signal(root_visual, |v| {
                AbsoluteLength::from(v.empty_padding_x)
            }))
            .py(Property::from_signal(root_visual, |v| {
                AbsoluteLength::from(v.empty_padding_y)
            }))
            .display(Property::from_signal(has_rows, |&show| {
                if show { Display::None } else { Display::Flex }
            }))
            .flex_row()
            .items_center()
            .justify_center()
            .child(
                text(self.empty_label)
                    .text_size(Property::from_signal(root_visual, |v| {
                        AbsoluteLength::from(v.empty_font_size)
                    }))
                    .text_color(Property::from_signal(root_visual, |v| v.empty_fg)),
            );

        let key_bindings: Rc<[(Shortcut, TreeViewAction)]> = Rc::from(self.key_bindings);
        let shift_f10 = Key::F10.with(Modifier::Shift);
        let menu_key = Shortcut::from(Key::Named(NamedKey::ContextMenu));

        let mut root = div()
            .bind_base_style(root_visual, true, |v, s| {
                s.w(v.width)
                    .min_w(v.min_width)
                    .h(v.height)
                    .pt(v.padding.top)
                    .pr(v.padding.right)
                    .pb(v.padding.bottom)
                    .pl(v.padding.left)
                    .rounded(v.radius)
                    .border(v.border_width)
                    .border_style(v.border_style)
                    .border_color(v.border_color)
                    .bg(Background::Fixed(v.bg.clone()))
                    .opacity(v.opacity)
                    .outline_style(v.focus_ring.style)
                    .outline_width(v.focus_ring.width)
                    .outline_offset(v.focus_ring.offset)
                    .outline_color(v.focus_ring.color)
            })
            .overflow_hidden()
            .flex()
            .flex_col()
            .items_stretch()
            .focusable()
            .tab_stop(controller.disabled_prop.clone().map(|d| !d))
            .track_focus(tree_focus)
            .key_context(key_context::TREE_VIEW)
            .on_focus_visible(move |visible, cx| cx.set(tree_focus_visible, visible))
            .on_blur(move |cx| cx.set(tree_focus_visible, false))
            .on_key_down(move |event, cx| {
                if controller.disabled_prop.read_in(cx)?
                    || cx.read(controller.editing_id_sig)?.is_some()
                {
                    return Ok(());
                }
                if event.key == Key::Named(NamedKey::Escape)
                    && controller.drag_session.borrow().is_some()
                {
                    controller.clear_drag(cx)?;
                    cx.prevent_default();
                    return Ok(());
                }
                let matched = key_bindings
                    .iter()
                    .rev()
                    .find(|(s, _)| s.matches(event))
                    .map(|(_, action)| *action);
                let action = match matched {
                    Some(action) => action,
                    None if controller.on_context_menu.is_some()
                        && (shift_f10.matches(event) || menu_key.matches(event)) =>
                    {
                        let flat = controller.flatten_now(cx)?;
                        if let Some(idx) = controller.resolve_active_index(&flat, cx)? {
                            controller.open_context_menu(
                                flat.rows[idx].id.clone(),
                                Origin::default(),
                                cx,
                            )?;
                            cx.prevent_default();
                        }
                        return Ok(());
                    }
                    None if controller.selection_mode == TreeSelectionMode::Multiple
                        && event.modifiers.shift
                        && !event.modifiers.control
                        && !event.modifiers.alt
                        && !event.modifiers.meta =>
                    {
                        match event.key {
                            Key::ArrowUp => TreeViewAction::Previous,
                            Key::ArrowDown => TreeViewAction::Next,
                            Key::Named(NamedKey::Home) => TreeViewAction::First,
                            Key::Named(NamedKey::End) => TreeViewAction::Last,
                            _ => return Ok(()),
                        }
                    }
                    None => return Ok(()),
                };

                let flat = controller.flatten_now(cx)?;
                let cur = controller.resolve_active_index(&flat, cx)?;
                let extend_range = controller.selection_mode == TreeSelectionMode::Multiple
                    && event.modifiers.shift
                    && matches!(
                        action,
                        TreeViewAction::Previous
                            | TreeViewAction::Next
                            | TreeViewAction::First
                            | TreeViewAction::Last
                    );

                let move_target = |target: Option<usize>, cx: &mut Context<'_>| -> Result<()> {
                    let Some(idx) = target else {
                        return Ok(());
                    };
                    controller.move_cursor_to(idx, &flat, cx)?;
                    if extend_range {
                        controller.apply_range_selection(
                            idx,
                            &flat,
                            event.modifiers.is_secondary_shortcut(),
                            cx,
                        )?;
                    }
                    Ok(())
                };

                match action {
                    TreeViewAction::Previous => {
                        let target = step_visible_enabled(&flat, cur, -1);
                        move_target(target, cx)?;
                        cx.prevent_default();
                    }
                    TreeViewAction::Next => {
                        let target = step_visible_enabled(&flat, cur, 1);
                        move_target(target, cx)?;
                        cx.prevent_default();
                    }
                    TreeViewAction::First => {
                        let target = flat.enabled_indices.first().copied();
                        move_target(target, cx)?;
                        cx.prevent_default();
                    }
                    TreeViewAction::Last => {
                        let target = flat.enabled_indices.last().copied();
                        move_target(target, cx)?;
                        cx.prevent_default();
                    }
                    TreeViewAction::ExpandOrNext => {
                        if let Some(idx) = cur {
                            let row = &flat.rows[idx];
                            if row.is_branch {
                                if !row.is_expanded {
                                    controller.set_branch_expanded(row.id.clone(), true, cx)?;
                                } else if let Some(child_idx) = find_first_enabled_child(&flat, idx)
                                {
                                    controller.move_cursor_to(child_idx, &flat, cx)?;
                                }
                            }
                        }
                        cx.prevent_default();
                    }
                    TreeViewAction::CollapseOrParent => {
                        if let Some(idx) = cur {
                            let row = &flat.rows[idx];
                            if row.is_branch && row.is_expanded {
                                controller.set_branch_expanded(row.id.clone(), false, cx)?;
                            } else if let Some(parent_idx) =
                                find_nearest_enabled_ancestor(&flat, idx)
                            {
                                controller.move_cursor_to(parent_idx, &flat, cx)?;
                            }
                        }
                        cx.prevent_default();
                    }
                    TreeViewAction::ToggleExpand => {
                        if let Some(idx) = cur {
                            let row = &flat.rows[idx];
                            if row.is_branch {
                                controller.toggle_branch_by_id(row.id.clone(), cx)?;
                            }
                        }
                        cx.prevent_default();
                    }
                    TreeViewAction::Select => {
                        if let Some(idx) = cur {
                            let toggle = controller.selection_mode == TreeSelectionMode::Multiple;
                            controller.select_row_at(idx, &flat, toggle, false, cx)?;
                        }
                        cx.prevent_default();
                    }
                    TreeViewAction::Activate => {
                        if let Some(idx) = cur {
                            controller.activate_row(idx, &flat, cx)?;
                        }
                        cx.prevent_default();
                    }
                    TreeViewAction::SelectAll => {
                        if controller.selection_mode == TreeSelectionMode::Multiple {
                            let all: BTreeSet<SharedString> = flat
                                .enabled_indices
                                .iter()
                                .map(|&idx| flat.rows[idx].id.clone())
                                .collect();
                            let primary = cur.map(|idx| flat.rows[idx].id.clone());
                            controller.commit_multi_set(all, primary, &flat, cx)?;
                            cx.prevent_default();
                        }
                    }
                    TreeViewAction::ToggleCheck => {
                        if controller.check_mode.is_some() {
                            if let Some(idx) = cur {
                                controller.toggle_check_id(&flat.rows[idx].id, cx)?;
                            }
                            cx.prevent_default();
                        }
                    }
                    TreeViewAction::Rename => {
                        if controller.renamable {
                            if let Some(idx) = cur {
                                controller.start_rename_id(flat.rows[idx].id.clone(), cx)?;
                            }
                            cx.prevent_default();
                        }
                    }
                }
                Ok(())
            })
            .child(list_section)
            .child(empty_section);
        root.style().refine(&self.user_style);
        if let Some(decorator) = self.decorator {
            decorator(root, cx).unwrap_or_else(|_| div().into_element())
        } else {
            root.into_element()
        }
    }
}
