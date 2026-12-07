//! Pure data model, flattening, tri-state check propagation, and drag-and-drop algorithms
//! for [`super::TreeView`].
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    rc::Rc,
};

use anyhow::Result;
use solor::{
    Checked, Context, ReadContext, SharedString, Signal,
    keyboard::{Key, Modifier, NamedKey, Shortcut},
    layout::Origin,
    style::Property,
};

use crate::{icon::IconSource, style::Part};

pub(super) const TREE_VIEW_PARTS: &[&str] = &[
    "row",
    "chevron",
    "icon",
    "label",
    "badge",
    "indent_guide",
    "checkbox",
    "drop_indicator",
    "empty",
];

/// One node in a [`super::TreeView`] hierarchy.
#[derive(Clone, Debug)]
pub struct TreeNode {
    /// Unique identifier for selection, expansion, checking, rename, drag-and-drop, and callbacks.
    pub id: SharedString,
    /// Primary display label rendered on the row.
    pub label: SharedString,
    /// Optional icon shown before [`Self::label`] (or when collapsed if [`Self::expanded_icon`] is set).
    pub icon: Option<IconSource>,
    /// Optional alternate icon shown while this node is expanded.
    pub expanded_icon: Option<IconSource>,
    /// Optional trailing metadata badge (e.g. item count or file status).
    pub badge: Option<SharedString>,
    /// Disables pointer, keyboard, and semantic interaction for this node.
    pub disabled: bool,
    /// Nested child nodes rendered when this branch is expanded.
    pub children: Vec<TreeNode>,
    /// Overrides automatic branch detection (`Some(true)` enables lazy-loaded branches).
    pub has_children: Option<bool>,
}

impl TreeNode {
    /// Creates an enabled leaf node with unique identifier `id` and display `label`.
    pub fn new(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon: None,
            expanded_icon: None,
            badge: None,
            disabled: false,
            children: Vec::new(),
            has_children: None,
        }
    }

    /// Sets a leading icon displayed before [`Self::label`].
    pub fn icon(mut self, icon: impl Into<IconSource>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Sets an alternate leading icon shown when this node is expanded.
    pub fn expanded_icon(mut self, icon: impl Into<IconSource>) -> Self {
        self.expanded_icon = Some(icon.into());
        self
    }

    /// Sets a trailing badge string displayed on the right side of the row.
    pub fn badge(mut self, badge: impl Into<SharedString>) -> Self {
        self.badge = Some(badge.into());
        self
    }

    /// Marks this node as disabled.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Replaces this node's child list from an iterator.
    pub fn children(mut self, children: impl IntoIterator<Item = TreeNode>) -> Self {
        self.children = children.into_iter().collect();
        self
    }

    /// Appends a single child node.
    pub fn child(mut self, child: TreeNode) -> Self {
        self.children.push(child);
        self
    }

    /// Explicitly marks whether this node behaves as an expandable branch (useful for lazy loading).
    pub fn has_children(mut self, has_children: bool) -> Self {
        self.has_children = Some(has_children);
        self
    }

    /// Returns whether this node should render a disclosure chevron and expand/collapse semantics.
    pub fn is_branch(&self) -> bool {
        self.has_children.unwrap_or(!self.children.is_empty())
    }
}

#[derive(Clone)]
pub(super) enum TreeNodesSource {
    Fixed(Rc<[TreeNode]>),
    Signal(Signal<Vec<TreeNode>>),
    Property(Property<Vec<TreeNode>>),
}

impl TreeNodesSource {
    pub(super) fn read_rc(&self, r: &ReadContext<'_>) -> Result<Rc<[TreeNode]>> {
        match self {
            Self::Fixed(nodes) => Ok(Rc::clone(nodes)),
            Self::Signal(sig) => Ok(Rc::from(r.read(*sig)?.as_slice())),
            Self::Property(prop) => Ok(Rc::from(r.read_prop(prop)?.as_slice())),
        }
    }

    pub(super) fn read_in(&self, cx: &Context<'_>) -> Result<Rc<[TreeNode]>> {
        match self {
            Self::Fixed(nodes) => Ok(Rc::clone(nodes)),
            Self::Signal(sig) => Ok(Rc::from(cx.read(*sig)?.as_slice())),
            Self::Property(prop) => Ok(Rc::from(prop.read_in(cx)?.as_slice())),
        }
    }
}

/// Opaque node source produced by [`IntoTreeNodes`].
#[doc(hidden)]
#[derive(Clone)]
pub struct TreeNodes(pub(super) TreeNodesSource);

/// Converts vectors, slices, signals, or properties of [`TreeNode`] into a [`super::TreeView`] data source.
pub trait IntoTreeNodes {
    #[doc(hidden)]
    fn into_tree_nodes(self) -> TreeNodes;
}

impl IntoTreeNodes for Vec<TreeNode> {
    fn into_tree_nodes(self) -> TreeNodes {
        TreeNodes(TreeNodesSource::Fixed(Rc::from(self)))
    }
}

impl IntoTreeNodes for Rc<[TreeNode]> {
    fn into_tree_nodes(self) -> TreeNodes {
        TreeNodes(TreeNodesSource::Fixed(self))
    }
}

impl IntoTreeNodes for Signal<Vec<TreeNode>> {
    fn into_tree_nodes(self) -> TreeNodes {
        TreeNodes(TreeNodesSource::Signal(self))
    }
}

impl IntoTreeNodes for Property<Vec<TreeNode>> {
    fn into_tree_nodes(self) -> TreeNodes {
        TreeNodes(TreeNodesSource::Property(self))
    }
}

/// Row selection cardinality supported by [`super::TreeView`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TreeSelectionMode {
    /// Only one node may be selected at a time.
    #[default]
    Single,
    /// Multiple nodes may be selected via Ctrl/Cmd+Click, Shift+Click, Space, or SelectAll.
    Multiple,
}

/// Check propagation policy when [`super::TreeView::checkable`] or [`super::TreeView::checked_ids`] is enabled.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TreeCheckMode {
    /// Nodes toggle independently without affecting ancestors or descendants.
    Independent,
    /// Checking/unchecking a branch propagates across enabled descendants and shows `Checked::Mixed` on partial parents.
    #[default]
    Cascade,
}

/// Reactive snapshot passed inside [`TreeRowContext`] to custom row/trailing renderers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeRowRenderState {
    /// Unique identifier of this row's node.
    pub id: SharedString,
    /// Current display label.
    pub label: SharedString,
    /// Optional trailing badge string.
    pub badge: Option<SharedString>,
    /// Zero-based nesting depth (`0` for top-level roots).
    pub depth: usize,
    /// Whether the node behaves as an expandable branch.
    pub is_branch: bool,
    /// Whether the branch is currently expanded.
    pub is_expanded: bool,
    /// Whether the row is currently selected.
    pub is_selected: bool,
    /// Whether the row currently holds the keyboard cursor.
    pub is_active: bool,
    /// Whether the pointer is currently hovering over the row.
    pub is_hovered: bool,
    /// Whether the row (or tree) is disabled.
    pub disabled: bool,
    /// Current check state when checkable mode is active (`None` otherwise).
    pub checked: Option<Checked>,
}

/// Per-row context passed to [`super::TreeView::render_row`] and [`super::TreeView::render_trailing`].
#[derive(Clone)]
pub struct TreeRowContext {
    /// Unique identifier of this row's node.
    pub id: SharedString,
    /// Reactive render state signal for this row.
    pub state: Signal<TreeRowRenderState>,
}

/// Payload emitted by [`super::TreeView::on_context_menu`] when a node receives a context-menu request.
#[derive(Clone, Debug, PartialEq)]
pub struct TreeContextMenuEvent {
    /// Identifier of the target node.
    pub id: SharedString,
    /// Pointer position in view coordinates (or `Origin::default()` when triggered via keyboard).
    pub position: Origin,
}

/// Relative drop placement resolved while dragging rows over a target row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TreeDropPosition {
    /// Insert dragged node(s) immediately before the target sibling.
    Before,
    /// Reparent dragged node(s) inside the target branch node.
    Inside,
    /// Insert dragged node(s) immediately after the target sibling.
    After,
}

/// Payload emitted by [`super::TreeView::on_drop`] when a drag-and-drop operation finishes on a valid target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeDropEvent {
    /// Ordered IDs of the dragged node(s).
    pub source_ids: Vec<SharedString>,
    /// Target node ID relative to which the drop occurs.
    pub target_id: SharedString,
    /// Drop placement relative to [`Self::target_id`].
    pub position: TreeDropPosition,
}

/// Keyboard navigation, expansion, checking, renaming, and activation actions supported by [`super::TreeView`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TreeViewAction {
    /// Move the active cursor to the previous visible enabled node.
    Previous,
    /// Move the active cursor to the next visible enabled node.
    Next,
    /// Move the active cursor to the first visible enabled node.
    First,
    /// Move the active cursor to the last visible enabled node.
    Last,
    /// Expand a collapsed branch, or step into its first enabled child when already expanded.
    ExpandOrNext,
    /// Collapse an expanded branch, or move to its nearest enabled ancestor when collapsed or a leaf.
    CollapseOrParent,
    /// Toggle expansion on the active node if it is a branch.
    ToggleExpand,
    /// Select (in `Single` mode) or toggle selection (in `Multiple` mode) on the active node.
    Select,
    /// Select the active node and invoke [`super::TreeView::on_activate`] (or toggle a branch if unset).
    Activate,
    /// Select all currently visible enabled nodes when in [`TreeSelectionMode::Multiple`].
    SelectAll,
    /// Toggle the check state of the active node when checkable mode is enabled.
    ToggleCheck,
    /// Begin inline renaming on the active node when [`super::TreeView::renamable`] is enabled.
    Rename,
}

pub(super) fn default_tree_bindings() -> Vec<(Shortcut, TreeViewAction)> {
    vec![
        (Key::ArrowUp.into(), TreeViewAction::Previous),
        (Key::ArrowDown.into(), TreeViewAction::Next),
        (Key::ArrowRight.into(), TreeViewAction::ExpandOrNext),
        (Key::ArrowLeft.into(), TreeViewAction::CollapseOrParent),
        (Key::Named(NamedKey::Home).into(), TreeViewAction::First),
        (Key::Named(NamedKey::End).into(), TreeViewAction::Last),
        (Key::Space.into(), TreeViewAction::Select),
        (Key::Enter.into(), TreeViewAction::Activate),
        (Key::A.with(Modifier::Secondary), TreeViewAction::SelectAll),
        (Key::F2.into(), TreeViewAction::Rename),
    ]
}

/// Sub-part selectors exposed by [`super::TreeView`] through [`crate::style::WidgetStyled::part`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TreeViewPart {
    /// Interactive visible row container (`Role::TreeItem`).
    Row,
    /// Disclosure chevron glyph on branch rows.
    Chevron,
    /// Optional leading node icon.
    Icon,
    /// Node text label.
    Label,
    /// Optional trailing badge text.
    Badge,
    /// Vertical indentation guide line rendered per ancestor level.
    IndentGuide,
    /// Checkable box displayed when check mode is enabled.
    Checkbox,
    /// Insertion line / target highlight rendered during drag-and-drop.
    DropIndicator,
    /// Empty-state message displayed when no visible rows exist.
    Empty,
}

impl Part for TreeViewPart {
    fn name(&self) -> &str {
        match self {
            Self::Row => "row",
            Self::Chevron => "chevron",
            Self::Icon => "icon",
            Self::Label => "label",
            Self::Badge => "badge",
            Self::IndentGuide => "indent_guide",
            Self::Checkbox => "checkbox",
            Self::DropIndicator => "drop_indicator",
            Self::Empty => "empty",
        }
    }
}

#[derive(Clone)]
pub(super) struct FlatTreeRow {
    pub(super) id: SharedString,
    pub(super) parent_id: Option<SharedString>,
    pub(super) depth: usize,
    pub(super) label: SharedString,
    pub(super) icon: Option<IconSource>,
    pub(super) expanded_icon: Option<IconSource>,
    pub(super) badge: Option<SharedString>,
    pub(super) disabled: bool,
    pub(super) is_branch: bool,
    pub(super) is_expanded: bool,
}

#[derive(Clone)]
pub(super) struct FlattenedTree {
    pub(super) rows: Vec<FlatTreeRow>,
    pub(super) enabled_indices: Vec<usize>,
    pub(super) index_by_id: HashMap<SharedString, usize>,
}

impl PartialEq for FlattenedTree {
    fn eq(&self, other: &Self) -> bool {
        if self.rows.len() != other.rows.len() {
            return false;
        }
        self.rows.iter().zip(&other.rows).all(|(a, b)| {
            a.id == b.id
                && a.depth == b.depth
                && a.label == b.label
                && a.badge == b.badge
                && a.disabled == b.disabled
                && a.is_branch == b.is_branch
                && a.is_expanded == b.is_expanded
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct TreeRowKey {
    pub(super) id: SharedString,
    pub(super) is_branch: bool,
    pub(super) depth: usize,
    pub(super) is_editing: bool,
}

pub(super) fn collect_all_branch_ids(roots: &[TreeNode], out: &mut BTreeSet<SharedString>) {
    for node in roots {
        if node.is_branch() {
            out.insert(node.id.clone());
        }
        collect_all_branch_ids(&node.children, out);
    }
}

pub(super) fn flatten_tree(roots: &[TreeNode], expanded: &BTreeSet<SharedString>) -> FlattenedTree {
    struct Accumulator<'a> {
        expanded: &'a BTreeSet<SharedString>,
        rows: Vec<FlatTreeRow>,
        enabled_indices: Vec<usize>,
        index_by_id: HashMap<SharedString, usize>,
        seen: HashSet<SharedString>,
    }

    impl Accumulator<'_> {
        fn walk(&mut self, nodes: &[TreeNode], parent_id: Option<&SharedString>, depth: usize) {
            for node in nodes {
                if !self.seen.insert(node.id.clone()) {
                    continue;
                }
                let is_branch = node.is_branch();
                let is_expanded = is_branch && self.expanded.contains(&node.id);
                let row_idx = self.rows.len();
                self.index_by_id.insert(node.id.clone(), row_idx);
                if !node.disabled {
                    self.enabled_indices.push(row_idx);
                }
                self.rows.push(FlatTreeRow {
                    id: node.id.clone(),
                    parent_id: parent_id.cloned(),
                    depth,
                    label: node.label.clone(),
                    icon: node.icon.clone(),
                    expanded_icon: node.expanded_icon.clone(),
                    badge: node.badge.clone(),
                    disabled: node.disabled,
                    is_branch,
                    is_expanded,
                });
                if is_expanded && !node.children.is_empty() {
                    self.walk(&node.children, Some(&node.id), depth + 1);
                }
            }
        }
    }

    let mut acc = Accumulator {
        expanded,
        rows: Vec::new(),
        enabled_indices: Vec::new(),
        index_by_id: HashMap::new(),
        seen: HashSet::new(),
    };
    acc.walk(roots, None, 0);

    FlattenedTree {
        rows: acc.rows,
        enabled_indices: acc.enabled_indices,
        index_by_id: acc.index_by_id,
    }
}

pub(super) fn step_visible_enabled(
    flat: &FlattenedTree,
    current_row: Option<usize>,
    delta: isize,
) -> Option<usize> {
    if flat.enabled_indices.is_empty() {
        return None;
    }
    let Some(cur) = current_row else {
        return if delta >= 0 {
            flat.enabled_indices.first().copied()
        } else {
            flat.enabled_indices.last().copied()
        };
    };
    if let Some(pos) = flat.enabled_indices.iter().position(|&idx| idx == cur) {
        let next = (pos as isize + delta).clamp(0, (flat.enabled_indices.len() - 1) as isize);
        return Some(flat.enabled_indices[next as usize]);
    }
    if delta >= 0 {
        flat.enabled_indices
            .iter()
            .copied()
            .find(|&idx| idx > cur)
            .or_else(|| flat.enabled_indices.last().copied())
    } else {
        flat.enabled_indices
            .iter()
            .copied()
            .rev()
            .find(|&idx| idx < cur)
            .or_else(|| flat.enabled_indices.first().copied())
    }
}

pub(super) fn find_first_enabled_child(flat: &FlattenedTree, branch_idx: usize) -> Option<usize> {
    let branch_depth = flat.rows.get(branch_idx)?.depth;
    for (idx, row) in flat.rows.iter().enumerate().skip(branch_idx + 1) {
        if row.depth <= branch_depth {
            break;
        }
        if !row.disabled {
            return Some(idx);
        }
    }
    None
}

pub(super) fn find_nearest_enabled_ancestor(flat: &FlattenedTree, mut idx: usize) -> Option<usize> {
    while let Some(parent_id) = flat.rows.get(idx).and_then(|r| r.parent_id.as_ref()) {
        let &parent_idx = flat.index_by_id.get(parent_id)?;
        if !flat.rows[parent_idx].disabled {
            return Some(parent_idx);
        }
        idx = parent_idx;
    }
    None
}

pub(super) fn compute_checked_map(
    roots: &[TreeNode],
    checked: &BTreeSet<SharedString>,
    mode: TreeCheckMode,
) -> HashMap<SharedString, Checked> {
    let mut map = HashMap::new();
    match mode {
        TreeCheckMode::Independent => {
            fn walk_independent(
                nodes: &[TreeNode],
                checked: &BTreeSet<SharedString>,
                out: &mut HashMap<SharedString, Checked>,
            ) {
                for node in nodes {
                    let state = if checked.contains(&node.id) {
                        Checked::Checked
                    } else {
                        Checked::Unchecked
                    };
                    out.insert(node.id.clone(), state);
                    walk_independent(&node.children, checked, out);
                }
            }
            walk_independent(roots, checked, &mut map);
        }
        TreeCheckMode::Cascade => {
            /// Returns `(any_checked_enabled, any_unchecked_enabled)` across this subtree's enabled descendants (or self if leaf).
            fn walk_cascade(
                nodes: &[TreeNode],
                checked: &BTreeSet<SharedString>,
                out: &mut HashMap<SharedString, Checked>,
            ) -> (bool, bool) {
                let mut any_checked = false;
                let mut any_unchecked = false;
                for node in nodes {
                    let (child_checked, child_unchecked) =
                        walk_cascade(&node.children, checked, out);
                    let has_enabled_descendants = child_checked || child_unchecked;
                    let state = if has_enabled_descendants {
                        match (child_checked, child_unchecked) {
                            (true, false) => Checked::Checked,
                            (false, true) => Checked::Unchecked,
                            _ => Checked::Mixed,
                        }
                    } else if checked.contains(&node.id) {
                        Checked::Checked
                    } else {
                        Checked::Unchecked
                    };
                    out.insert(node.id.clone(), state);

                    if !node.disabled {
                        if has_enabled_descendants {
                            any_checked |= child_checked;
                            any_unchecked |= child_unchecked;
                        } else if state == Checked::Checked {
                            any_checked = true;
                        } else {
                            any_unchecked = true;
                        }
                    }
                }
                (any_checked, any_unchecked)
            }
            walk_cascade(roots, checked, &mut map);
        }
    }
    map
}

fn find_node<'a>(nodes: &'a [TreeNode], id: &SharedString) -> Option<&'a TreeNode> {
    for node in nodes {
        if &node.id == id {
            return Some(node);
        }
        if let Some(found) = find_node(&node.children, id) {
            return Some(found);
        }
    }
    None
}

pub(super) fn toggle_checked_node(
    roots: &[TreeNode],
    checked: &BTreeSet<SharedString>,
    target_id: &SharedString,
    mode: TreeCheckMode,
) -> BTreeSet<SharedString> {
    let mut next = checked.clone();
    match mode {
        TreeCheckMode::Independent => {
            if !next.remove(target_id) {
                next.insert(target_id.clone());
            }
            next
        }
        TreeCheckMode::Cascade => {
            let Some(target) = find_node(roots, target_id) else {
                return next;
            };
            if target.disabled {
                return next;
            }
            let current_map = compute_checked_map(roots, checked, TreeCheckMode::Cascade);
            let target_next = current_map.get(target_id).copied() != Some(Checked::Checked);

            fn set_subtree_enabled(
                node: &TreeNode,
                value: bool,
                next: &mut BTreeSet<SharedString>,
            ) {
                if node.disabled {
                    return;
                }
                if value {
                    next.insert(node.id.clone());
                } else {
                    next.remove(&node.id);
                }
                for child in &node.children {
                    set_subtree_enabled(child, value, next);
                }
            }

            set_subtree_enabled(target, target_next, &mut next);

            fn normalize_ancestors(
                nodes: &[TreeNode],
                next: &mut BTreeSet<SharedString>,
            ) -> (bool, bool) {
                let mut any_checked = false;
                let mut any_unchecked = false;
                for node in nodes {
                    let (child_checked, child_unchecked) =
                        normalize_ancestors(&node.children, next);
                    let has_enabled_descendants = child_checked || child_unchecked;
                    if has_enabled_descendants && !node.disabled {
                        if !child_unchecked && child_checked {
                            next.insert(node.id.clone());
                        } else {
                            next.remove(&node.id);
                        }
                    }
                    if !node.disabled {
                        if has_enabled_descendants {
                            any_checked |= child_checked;
                            any_unchecked |= child_unchecked;
                        } else if next.contains(&node.id) {
                            any_checked = true;
                        } else {
                            any_unchecked = true;
                        }
                    }
                }
                (any_checked, any_unchecked)
            }

            normalize_ancestors(roots, &mut next);
            next
        }
    }
}

fn node_contains_id(node: &TreeNode, id: &SharedString) -> bool {
    if &node.id == id {
        return true;
    }
    node.children.iter().any(|c| node_contains_id(c, id))
}

fn is_valid_drop_lineage(
    roots: &[TreeNode],
    source_ids: &[SharedString],
    target_id: &SharedString,
) -> bool {
    if source_ids.is_empty() || source_ids.iter().any(|s| s == target_id) {
        return false;
    }
    !source_ids
        .iter()
        .filter_map(|sid| find_node(roots, sid))
        .any(|src_node| node_contains_id(src_node, target_id))
}

pub(super) fn can_drop(
    roots: &[TreeNode],
    flat: &FlattenedTree,
    source_ids: &[SharedString],
    target_id: &SharedString,
    position: TreeDropPosition,
) -> bool {
    if !is_valid_drop_lineage(roots, source_ids, target_id) {
        return false;
    }
    let Some(&target_idx) = flat.index_by_id.get(target_id) else {
        return false;
    };
    let target_row = &flat.rows[target_idx];
    position != TreeDropPosition::Inside || (target_row.is_branch && !target_row.disabled)
}

pub(super) fn resolve_drop_target(
    roots: &[TreeNode],
    flat: &FlattenedTree,
    source_ids: &[SharedString],
    content_y: f32,
    row_height_px: f32,
) -> Option<(SharedString, TreeDropPosition)> {
    if flat.rows.is_empty() || row_height_px <= 0.0 || !content_y.is_finite() {
        return None;
    }
    let clamped_y = content_y.clamp(0.0, flat.rows.len() as f32 * row_height_px - 0.01);
    let idx = ((clamped_y / row_height_px).floor() as usize).min(flat.rows.len() - 1);
    let fraction = ((clamped_y - idx as f32 * row_height_px) / row_height_px).clamp(0.0, 1.0);
    let row = &flat.rows[idx];
    let position = if row.is_branch && !row.disabled {
        if fraction < 0.25 {
            TreeDropPosition::Before
        } else if fraction <= 0.75 {
            TreeDropPosition::Inside
        } else {
            TreeDropPosition::After
        }
    } else if fraction < 0.5 {
        TreeDropPosition::Before
    } else {
        TreeDropPosition::After
    };
    can_drop(roots, flat, source_ids, &row.id, position).then(|| (row.id.clone(), position))
}

/// Applies a [`TreeDropEvent`] in-place to a mutable tree node list, preventing invalid self/descendant cycles.
///
/// Returns `true` if `nodes` was modified.
pub fn apply_tree_drop(nodes: &mut Vec<TreeNode>, event: &TreeDropEvent) -> bool {
    if !is_valid_drop_lineage(nodes, &event.source_ids, &event.target_id) {
        return false;
    }
    let Some(target_node) = find_node(nodes, &event.target_id) else {
        return false;
    };
    if event.position == TreeDropPosition::Inside
        && (!target_node.is_branch() || target_node.disabled)
    {
        return false;
    }

    // Filter out source IDs that are descendants of another source ID so subtrees stay intact.
    let raw_sources: HashSet<&SharedString> = event.source_ids.iter().collect();
    let mut top_sources = HashSet::new();
    for sid in &event.source_ids {
        let covered_by_ancestor = raw_sources.iter().any(|&other| {
            other != sid && find_node(nodes, other).is_some_and(|anc| node_contains_id(anc, sid))
        });
        if !covered_by_ancestor {
            top_sources.insert(sid.clone());
        }
    }
    if top_sources.is_empty() {
        return false;
    }

    fn take_sources(
        list: &mut Vec<TreeNode>,
        sources: &HashSet<SharedString>,
        extracted: &mut Vec<TreeNode>,
    ) {
        let mut idx = 0;
        while idx < list.len() {
            if sources.contains(&list[idx].id) {
                extracted.push(list.remove(idx));
            } else {
                take_sources(&mut list[idx].children, sources, extracted);
                idx += 1;
            }
        }
    }

    fn insert_extracted(
        list: &mut Vec<TreeNode>,
        target_id: &SharedString,
        position: TreeDropPosition,
        extracted: &mut Vec<TreeNode>,
    ) -> bool {
        for idx in 0..list.len() {
            if &list[idx].id == target_id {
                let items = std::mem::take(extracted);
                match position {
                    TreeDropPosition::Before => {
                        list.splice(idx..idx, items);
                    }
                    TreeDropPosition::Inside => {
                        list[idx].children.extend(items);
                    }
                    TreeDropPosition::After => {
                        let insert_at = idx + 1;
                        list.splice(insert_at..insert_at, items);
                    }
                }
                return true;
            }
            if insert_extracted(&mut list[idx].children, target_id, position, extracted) {
                return true;
            }
        }
        false
    }

    let mut extracted = Vec::new();
    take_sources(nodes, &top_sources, &mut extracted);
    if extracted.is_empty() {
        return false;
    }
    insert_extracted(nodes, &event.target_id, event.position, &mut extracted)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_nodes() -> Vec<TreeNode> {
        vec![
            TreeNode::new("src", "src").children([
                TreeNode::new("main", "main.rs"),
                TreeNode::new("locked", "locked.rs").disabled(true),
                TreeNode::new("widgets", "widgets").children([
                    TreeNode::new("tree", "tree_view.rs"),
                    TreeNode::new("btn", "button.rs"),
                ]),
            ]),
            TreeNode::new("disabled-dir", "target")
                .disabled(true)
                .children([TreeNode::new("debug", "debug")]),
            TreeNode::new("cargo", "Cargo.toml"),
            TreeNode::new("lazy", "Remote").has_children(true),
        ]
    }

    #[test]
    fn flatten_tree_respects_expanded_branches_depths_and_duplicate_ids() {
        let mut nodes = sample_nodes();
        nodes.push(TreeNode::new("cargo", "Duplicate Cargo"));

        let expanded = BTreeSet::from([SharedString::from("src")]);
        let flat = flatten_tree(&nodes, &expanded);

        let summary: Vec<(&str, usize, bool, bool)> = flat
            .rows
            .iter()
            .map(|r| (r.id.as_str(), r.depth, r.is_branch, r.is_expanded))
            .collect();
        assert_eq!(
            summary,
            vec![
                ("src", 0, true, true),
                ("main", 1, false, false),
                ("locked", 1, false, false),
                ("widgets", 1, true, false),
                ("disabled-dir", 0, true, false),
                ("cargo", 0, false, false),
                ("lazy", 0, true, false),
            ]
        );
        assert_eq!(flat.enabled_indices, vec![0, 1, 3, 5, 6]);
        assert_eq!(
            flat.rows[3].parent_id.as_ref().map(SharedString::as_str),
            Some("src")
        );
    }

    #[test]
    fn step_and_tree_traversal_skip_disabled_rows_and_find_ancestors() {
        let expanded = BTreeSet::from([SharedString::from("src"), SharedString::from("widgets")]);
        let flat = flatten_tree(&sample_nodes(), &expanded);
        assert_eq!(step_visible_enabled(&flat, Some(1), 1), Some(3));
        assert_eq!(step_visible_enabled(&flat, Some(3), -1), Some(1));
        assert_eq!(step_visible_enabled(&flat, Some(5), 1), Some(7));
        assert_eq!(step_visible_enabled(&flat, Some(0), -1), Some(0));
        assert_eq!(step_visible_enabled(&flat, Some(8), 1), Some(8));

        assert_eq!(find_first_enabled_child(&flat, 0), Some(1));
        assert_eq!(find_nearest_enabled_ancestor(&flat, 4), Some(3));
        assert_eq!(find_nearest_enabled_ancestor(&flat, 3), Some(0));
        assert_eq!(find_nearest_enabled_ancestor(&flat, 0), None);

        let mut all_branches = BTreeSet::new();
        collect_all_branch_ids(&sample_nodes(), &mut all_branches);
        assert!(all_branches.contains(&SharedString::from("src")));
        assert!(all_branches.contains(&SharedString::from("widgets")));
        assert!(all_branches.contains(&SharedString::from("lazy")));
        assert!(!all_branches.contains(&SharedString::from("cargo")));
    }

    #[test]
    fn cascade_check_computes_mixed_states_and_skips_disabled_leaves() {
        let nodes = sample_nodes();
        let partial = BTreeSet::from([SharedString::from("tree")]);
        let map = compute_checked_map(&nodes, &partial, TreeCheckMode::Cascade);
        assert_eq!(
            map.get(&SharedString::from("tree")),
            Some(&Checked::Checked)
        );
        assert_eq!(
            map.get(&SharedString::from("btn")),
            Some(&Checked::Unchecked)
        );
        assert_eq!(
            map.get(&SharedString::from("widgets")),
            Some(&Checked::Mixed)
        );
        assert_eq!(map.get(&SharedString::from("src")), Some(&Checked::Mixed));

        // Checking "src" selects all enabled descendants ("main", "widgets", "tree", "btn")
        // while leaving disabled "locked" unchecked.
        let checked_src = toggle_checked_node(
            &nodes,
            &partial,
            &SharedString::from("src"),
            TreeCheckMode::Cascade,
        );
        assert!(checked_src.contains(&SharedString::from("main")));
        assert!(checked_src.contains(&SharedString::from("tree")));
        assert!(checked_src.contains(&SharedString::from("btn")));
        assert!(!checked_src.contains(&SharedString::from("locked")));

        let full_map = compute_checked_map(&nodes, &checked_src, TreeCheckMode::Cascade);
        assert_eq!(
            full_map.get(&SharedString::from("src")),
            Some(&Checked::Checked)
        );
        assert_eq!(
            full_map.get(&SharedString::from("widgets")),
            Some(&Checked::Checked)
        );

        // Unchecking "btn" drops "widgets" and "src" back to Mixed.
        let after_uncheck = toggle_checked_node(
            &nodes,
            &checked_src,
            &SharedString::from("btn"),
            TreeCheckMode::Cascade,
        );
        let mixed_map = compute_checked_map(&nodes, &after_uncheck, TreeCheckMode::Cascade);
        assert_eq!(
            mixed_map.get(&SharedString::from("widgets")),
            Some(&Checked::Mixed)
        );
        assert_eq!(
            mixed_map.get(&SharedString::from("src")),
            Some(&Checked::Mixed)
        );
        assert_eq!(
            mixed_map.get(&SharedString::from("main")),
            Some(&Checked::Checked)
        );
    }

    #[test]
    fn drop_target_resolution_and_apply_tree_drop_prevent_cycles() {
        let mut nodes = sample_nodes();
        let expanded = BTreeSet::from([SharedString::from("src"), SharedString::from("widgets")]);
        let flat = flatten_tree(&nodes, &expanded);

        // Self/descendant cycle must be rejected.
        assert!(!can_drop(
            &nodes,
            &flat,
            &[SharedString::from("src")],
            &SharedString::from("tree"),
            TreeDropPosition::Before
        ));
        // Leaf cannot accept Inside drops.
        assert!(!can_drop(
            &nodes,
            &flat,
            &[SharedString::from("main")],
            &SharedString::from("cargo"),
            TreeDropPosition::Inside
        ));
        // Branch middle region resolves to Inside.
        assert_eq!(
            resolve_drop_target(
                &nodes,
                &flat,
                &[SharedString::from("cargo")],
                3.5 * 28.0,
                28.0
            ),
            Some((SharedString::from("widgets"), TreeDropPosition::Inside))
        );

        let invalid = apply_tree_drop(
            &mut nodes,
            &TreeDropEvent {
                source_ids: vec![SharedString::from("src")],
                target_id: SharedString::from("tree"),
                position: TreeDropPosition::After,
            },
        );
        assert!(!invalid);

        assert!(apply_tree_drop(
            &mut nodes,
            &TreeDropEvent {
                source_ids: vec![SharedString::from("cargo")],
                target_id: SharedString::from("widgets"),
                position: TreeDropPosition::Inside,
            },
        ));
        let widgets = find_node(&nodes, &SharedString::from("widgets")).expect("widgets");
        assert!(widgets.children.iter().any(|c| c.id == "cargo"));
        assert!(!nodes.iter().any(|n| n.id == "cargo"));
    }
}
