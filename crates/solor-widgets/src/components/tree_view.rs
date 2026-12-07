//! Virtualized hierarchical tree list (`TreeView`) with single/multiple selection,
//! expand/collapse state, indent guides, ARIA tree semantics, and customizable key bindings.
use std::{
    cell::RefCell,
    collections::{BTreeSet, HashMap, HashSet},
    hash::Hash,
    rc::Rc,
    time::{Duration, Instant},
};

use anyhow::Result;
use solor::{
    AbsoluteLength, Context, Fill, FocusHandle, IntoElement, Length, ListScrollHandle, Pixels,
    ReadContext, Render, Rgba, ScrollAlignment, SharedString, Signal, Styled, component, div,
    keyboard::{Key, Modifier, NamedKey, Shortcut},
    px, rgb,
    semantics::{Role, SemanticActionKind},
    style::{Background, BorderStyle, Cursor, Display, Property, Transform},
    text, uniform_list,
};

use super::{
    ThemedScrollbar,
    shared::{
        IntoSelectionValue, PatchValidationCache, SelectionValue, build_resolve_context,
        build_state_selector, focus_ring, key_context, read_dynamic_style, resolve_material_mode,
        resolve_with_layers, resolved_color, resolved_opacity, resolved_px,
        validate_component_style,
    },
};
use crate::{
    icon::{BuiltinIcon, IconContext, IconSource, WidgetIcons, resolve_icons},
    style::{
        ComputedStyle, MaterialMode, Part, Resolved, ResolvedGradient, StylePatch, WidgetStyled,
    },
    theme::{
        ControlSize, MaterialPreference, ResolveContext, StyleError, ThemeRuntime, ThemeScope,
        resolve_runtime, resolve_scope_stack,
    },
};

type SelectCallback = Rc<dyn Fn(SharedString, &mut Context<'_>) -> Result<()>>;
type SelectionChangeCallback = Rc<dyn Fn(Vec<SharedString>, &mut Context<'_>) -> Result<()>>;
type ToggleCallback = Rc<dyn Fn(SharedString, bool, &mut Context<'_>) -> Result<()>>;
type ActivateCallback = Rc<dyn Fn(SharedString, &mut Context<'_>) -> Result<()>>;
type ResolvedTreeParts = std::result::Result<(Vec<ComputedStyle>, MaterialMode), StyleError>;

const TREE_VIEW_PARTS: &[&str] = &[
    "row",
    "chevron",
    "icon",
    "label",
    "badge",
    "indent_guide",
    "empty",
];

const DEFAULT_ROW_HEIGHT_PX: f32 = 28.0;
const MIN_ROW_HEIGHT_PX: f32 = 16.0;
const DEFAULT_INDENT_WIDTH_PX: f32 = 16.0;
const CHEVRON_SLOT_WIDTH_PX: f32 = 18.0;
const DOUBLE_CLICK_MAX_INTERVAL: Duration = Duration::from_millis(500);

/// One node in a [`TreeView`] hierarchy.
#[derive(Clone, Debug)]
pub struct TreeNode {
    /// Unique identifier for selection, expansion, and callbacks.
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
enum TreeNodesSource {
    Fixed(Rc<[TreeNode]>),
    Signal(Signal<Vec<TreeNode>>),
    Property(Property<Vec<TreeNode>>),
}

impl TreeNodesSource {
    fn read_rc(&self, r: &ReadContext<'_>) -> Result<Rc<[TreeNode]>> {
        match self {
            Self::Fixed(nodes) => Ok(Rc::clone(nodes)),
            Self::Signal(sig) => Ok(Rc::from(r.read(*sig)?.as_slice())),
            Self::Property(prop) => Ok(Rc::from(r.read_prop(prop)?.as_slice())),
        }
    }

    fn read_in(&self, cx: &Context<'_>) -> Result<Rc<[TreeNode]>> {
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
pub struct TreeNodes(TreeNodesSource);

/// Converts vectors, slices, signals, or properties of [`TreeNode`] into a [`TreeView`] data source.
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

/// Row selection cardinality supported by [`TreeView`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TreeSelectionMode {
    /// Only one node may be selected at a time.
    #[default]
    Single,
    /// Multiple nodes may be selected via Ctrl/Cmd+Click, Shift+Click, Space, or SelectAll.
    Multiple,
}

/// Keyboard navigation, expansion, and selection actions supported by [`TreeView`].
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
    /// Select the active node and invoke [`TreeView::on_activate`] (or toggle a branch if unset).
    Activate,
    /// Select all currently visible enabled nodes when in [`TreeSelectionMode::Multiple`].
    SelectAll,
}

fn default_tree_bindings() -> Vec<(Shortcut, TreeViewAction)> {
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
    ]
}

/// Sub-part selectors exposed by [`TreeView`] through [`WidgetStyled::part`].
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
            Self::Empty => "empty",
        }
    }
}

#[derive(Clone)]
struct FlatTreeRow {
    id: SharedString,
    parent_id: Option<SharedString>,
    depth: usize,
    label: SharedString,
    icon: Option<IconSource>,
    expanded_icon: Option<IconSource>,
    badge: Option<SharedString>,
    disabled: bool,
    is_branch: bool,
    is_expanded: bool,
}

#[derive(Clone)]
struct FlattenedTree {
    rows: Vec<FlatTreeRow>,
    enabled_indices: Vec<usize>,
    index_by_id: HashMap<SharedString, usize>,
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
struct TreeRowKey {
    id: SharedString,
    is_branch: bool,
    depth: usize,
}

fn collect_all_branch_ids(roots: &[TreeNode], out: &mut BTreeSet<SharedString>) {
    for node in roots {
        if node.is_branch() {
            out.insert(node.id.clone());
        }
        collect_all_branch_ids(&node.children, out);
    }
}

fn flatten_tree(roots: &[TreeNode], expanded: &BTreeSet<SharedString>) -> FlattenedTree {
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

fn step_visible_enabled(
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

fn find_first_enabled_child(flat: &FlattenedTree, branch_idx: usize) -> Option<usize> {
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

fn find_nearest_enabled_ancestor(flat: &FlattenedTree, mut idx: usize) -> Option<usize> {
    while let Some(parent_id) = flat.rows.get(idx).and_then(|r| r.parent_id.as_ref()) {
        let &parent_idx = flat.index_by_id.get(parent_id)?;
        if !flat.rows[parent_idx].disabled {
            return Some(parent_idx);
        }
        idx = parent_idx;
    }
    None
}

#[derive(Clone)]
struct TreeStyleConfig {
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

impl TreeStyleConfig {
    fn resolve_parts(
        &self,
        r: &ReadContext<'_>,
        states: &crate::style::StateSelector,
        parts: &[Option<&str>],
    ) -> Result<ResolvedTreeParts> {
        let state = r.read(self.runtime.state_signal())?;
        let material_mode = resolve_material_mode(r, self.runtime, self.material_pref)?;
        let dynamic_style = read_dynamic_style(r, self.dynamic_patch)?;

        let build = || -> std::result::Result<_, StyleError> {
            let recipe = state.styles.recipe("tree_view")?;
            if recipe
                .parts
                .iter()
                .any(|part| !TREE_VIEW_PARTS.contains(&part.as_str()))
            {
                return Err(StyleError::new(
                    "tree_view.parts",
                    "unsupported tree_view part",
                ));
            }

            let context =
                build_resolve_context(state, &self.ancestor_scopes, &self.instance_scopes)?;
            self.validation_cache.validate(
                state.revision,
                &self.instance_patch,
                &context,
                TREE_VIEW_PARTS,
            )?;
            if let Some(dynamic) = dynamic_style {
                dynamic.validate(&context, TREE_VIEW_PARTS)?;
            }

            let variant = self.variant.as_deref();
            let mut resolved = Vec::with_capacity(parts.len());
            for part in parts {
                resolved.push(resolve_with_layers(
                    recipe,
                    variant,
                    material_mode,
                    self.size_layer.as_ref(),
                    &self.instance_patch,
                    dynamic_style,
                    &context,
                    states,
                    *part,
                )?);
            }
            Ok((resolved, material_mode))
        };

        Ok(build())
    }
}

#[derive(Clone, Debug, PartialEq)]
struct TreeRootVisual {
    width: Length,
    min_width: Length,
    height: Length,
    padding_top: AbsoluteLength,
    padding_right: AbsoluteLength,
    padding_bottom: AbsoluteLength,
    padding_left: AbsoluteLength,
    radius: AbsoluteLength,
    border_width: AbsoluteLength,
    border_style: BorderStyle,
    border_color: Rgba,
    bg: Fill,
    opacity: f32,
    outline_style: BorderStyle,
    outline_width: AbsoluteLength,
    outline_offset: AbsoluteLength,
    outline_color: Rgba,
    guide_width: AbsoluteLength,
    guide_bg: Fill,
    empty_px: AbsoluteLength,
    empty_py: AbsoluteLength,
    empty_font_size: AbsoluteLength,
    empty_fg: Rgba,
    default_row_height: Pixels,
}

impl TreeRootVisual {
    fn error_fallback(disabled: bool) -> Self {
        let err = rgb(0xb91c1c);
        Self {
            width: px(260.0).into(),
            min_width: px(160.0).into(),
            height: px(280.0).into(),
            padding_top: px(4.0).into(),
            padding_right: px(4.0).into(),
            padding_bottom: px(4.0).into(),
            padding_left: px(4.0).into(),
            radius: px(8.0).into(),
            border_width: px(1.0).into(),
            border_style: BorderStyle::Solid,
            border_color: err,
            bg: Fill::Solid(rgb(0xffffff)),
            opacity: if disabled { 0.65 } else { 1.0 },
            outline_style: BorderStyle::None,
            outline_width: px(0.0).into(),
            outline_offset: px(0.0).into(),
            outline_color: Rgba::new(0, 0, 0, 0),
            guide_width: px(1.0).into(),
            guide_bg: Fill::Solid(rgb(0xe7e9ee)),
            empty_px: px(12.0).into(),
            empty_py: px(20.0).into(),
            empty_font_size: px(13.0).into(),
            empty_fg: rgb(0x626c7b),
            default_row_height: px(DEFAULT_ROW_HEIGHT_PX),
        }
    }
}

fn fill_of(gradient: &Option<ResolvedGradient>, bg: &Resolved<Rgba>, default: Rgba) -> Fill {
    if let Some(grad) = gradient {
        Fill::Gradient(grad.to_solor(0.0))
    } else {
        Fill::Solid(resolved_color(bg, default))
    }
}

fn length_from_resolved(resolved: &Resolved<Pixels>, default_px: f32) -> Length {
    match resolved {
        Resolved::Value(v) => Length::from(*v),
        Resolved::Clear => Length::Auto,
        Resolved::Unset => Length::from(px(default_px)),
    }
}

fn compute_root_visual(
    r: &ReadContext<'_>,
    cfg: &TreeStyleConfig,
    disabled_prop: &Property<bool>,
    focus_visible_sig: Signal<bool>,
) -> Result<TreeRootVisual> {
    let disabled = r.read_prop(disabled_prop)?;
    let focus_visible = !disabled && *r.read(focus_visible_sig)?;
    let states = build_state_selector(disabled, false, false, focus_visible, false, false);
    let resolved = cfg.resolve_parts(
        r,
        &states,
        &[None, Some("indent_guide"), Some("empty"), Some("row")],
    )?;

    let Ok((parts, _)) = resolved else {
        return Ok(TreeRootVisual::error_fallback(disabled));
    };

    let root = &parts[0];
    let guide = &parts[1];
    let empty = &parts[2];
    let row = &parts[3];

    let (outline_style, outline_width, outline_offset, outline_color) =
        focus_ring(focus_visible, disabled, &root.focus_ring_color);

    Ok(TreeRootVisual {
        width: length_from_resolved(&root.width, 260.0),
        min_width: Length::from(resolved_px(&root.min_width, 160.0)),
        height: length_from_resolved(&root.height, 280.0),
        padding_top: resolved_px(&root.padding_top, 4.0).into(),
        padding_right: resolved_px(&root.padding_right, 4.0).into(),
        padding_bottom: resolved_px(&root.padding_bottom, 4.0).into(),
        padding_left: resolved_px(&root.padding_left, 4.0).into(),
        radius: resolved_px(&root.radius, 8.0).into(),
        border_width: resolved_px(&root.border_width, 1.0).into(),
        border_style: root.border_style.unwrap_or(BorderStyle::Solid),
        border_color: resolved_color(&root.border_color, rgb(0xe7e9ee)),
        bg: fill_of(
            &root.background_gradient,
            &root.background,
            Rgba::new(0, 0, 0, 0),
        ),
        opacity: resolved_opacity(&root.opacity, 1.0),
        outline_style,
        outline_width,
        outline_offset,
        outline_color,
        guide_width: resolved_px(&guide.width, 1.0).into(),
        guide_bg: fill_of(&guide.background_gradient, &guide.background, rgb(0xe7e9ee)),
        empty_px: resolved_px(&empty.padding_left, 12.0).into(),
        empty_py: resolved_px(&empty.padding_top, 20.0).into(),
        empty_font_size: resolved_px(&empty.font_size, 13.0).into(),
        empty_fg: resolved_color(&empty.foreground, rgb(0x626c7b)),
        default_row_height: resolved_px(&row.min_height, DEFAULT_ROW_HEIGHT_PX)
            .max(px(MIN_ROW_HEIGHT_PX)),
    })
}

#[derive(Clone, Debug, PartialEq)]
struct TreeRowVisual {
    min_height: AbsoluteLength,
    padding_left: AbsoluteLength,
    padding_right: AbsoluteLength,
    gap: AbsoluteLength,
    radius: AbsoluteLength,
    bg: Fill,
    opacity: f32,
    label_fg: Rgba,
    font_size: AbsoluteLength,
    font_weight: u16,
    chevron_size: Length,
    chevron_fg: Rgba,
    icon_size: Length,
    icon_fg: Rgba,
    badge_size: AbsoluteLength,
    badge_weight: u16,
    badge_fg: Rgba,
    focus_ring_color: Rgba,
    cursor: Cursor,
}

impl TreeRowVisual {
    fn error_fallback(disabled: bool, selected: bool, highlighted: bool) -> Self {
        let bg = if selected {
            rgb(0xeaf3ff)
        } else if highlighted && !disabled {
            rgb(0xe9ecf1)
        } else {
            Rgba::new(0, 0, 0, 0)
        };
        let fg = if disabled {
            rgb(0x929292)
        } else if selected {
            rgb(0x0958d9)
        } else {
            rgb(0x202126)
        };
        Self {
            min_height: px(28.0).into(),
            padding_left: px(8.0).into(),
            padding_right: px(8.0).into(),
            gap: px(6.0).into(),
            radius: px(6.0).into(),
            bg: Fill::Solid(bg),
            opacity: if disabled { 0.55 } else { 1.0 },
            label_fg: fg,
            font_size: px(14.0).into(),
            font_weight: if selected { 500 } else { 400 },
            chevron_size: Length::from(px(14.0)),
            chevron_fg: rgb(0x626c7b),
            icon_size: Length::from(px(15.0)),
            icon_fg: fg,
            badge_size: px(11.5).into(),
            badge_weight: 500,
            badge_fg: rgb(0x626c7b),
            focus_ring_color: rgb(0x2563eb),
            cursor: if disabled {
                Cursor::NotAllowed
            } else {
                Cursor::Pointer
            },
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn compute_row_visual(
    r: &ReadContext<'_>,
    cfg: &TreeStyleConfig,
    row_disabled: bool,
    tree_disabled: &Property<bool>,
    selected: Signal<bool>,
    highlighted: Signal<bool>,
    focus_visible: Signal<bool>,
) -> Result<TreeRowVisual> {
    let disabled = row_disabled || r.read_prop(tree_disabled)?;
    let is_selected = *r.read(selected)?;
    let is_highlighted = !disabled && *r.read(highlighted)?;
    let is_focus_visible = !disabled && *r.read(focus_visible)?;
    let states = build_state_selector(
        disabled,
        is_highlighted,
        false,
        is_focus_visible,
        is_selected,
        false,
    );
    let resolved = cfg.resolve_parts(
        r,
        &states,
        &[
            Some("row"),
            Some("chevron"),
            Some("icon"),
            Some("label"),
            Some("badge"),
        ],
    )?;

    let Ok((parts, _)) = resolved else {
        return Ok(TreeRowVisual::error_fallback(
            disabled,
            is_selected,
            is_highlighted,
        ));
    };

    let row = &parts[0];
    let chevron = &parts[1];
    let icon = &parts[2];
    let label = &parts[3];
    let badge = &parts[4];
    let row_fg = resolved_color(&row.foreground, rgb(0x202126));

    Ok(TreeRowVisual {
        min_height: resolved_px(&row.min_height, DEFAULT_ROW_HEIGHT_PX).into(),
        padding_left: resolved_px(&row.padding_left, 8.0).into(),
        padding_right: resolved_px(&row.padding_right, 8.0).into(),
        gap: resolved_px(&row.gap, 6.0).into(),
        radius: resolved_px(&row.radius, 6.0).into(),
        bg: fill_of(
            &row.background_gradient,
            &row.background,
            Rgba::new(0, 0, 0, 0),
        ),
        opacity: resolved_opacity(&row.opacity, 1.0),
        label_fg: resolved_color(&label.foreground, row_fg),
        font_size: resolved_px(&label.font_size, resolved_px(&row.font_size, 14.0).get()).into(),
        font_weight: label.font_weight.or(row.font_weight).unwrap_or(400),
        chevron_size: Length::from(resolved_px(&chevron.width, 14.0)),
        chevron_fg: resolved_color(&chevron.foreground, rgb(0x626c7b)),
        icon_size: Length::from(resolved_px(&icon.width, 15.0)),
        icon_fg: resolved_color(&icon.foreground, row_fg),
        badge_size: resolved_px(&badge.font_size, 11.5).into(),
        badge_weight: badge.font_weight.unwrap_or(500),
        badge_fg: resolved_color(&badge.foreground, rgb(0x626c7b)),
        focus_ring_color: resolved_color(&row.focus_ring_color, rgb(0x2563eb)),
        cursor: if disabled {
            Cursor::NotAllowed
        } else {
            Cursor::Pointer
        },
    })
}

/// Virtualized hierarchical tree widget (`"tree_view"` recipe) supporting single/multiple selection,
/// branch expand/collapse, indent guides, ARIA `Tree`/`TreeItem` semantics, and custom key bindings.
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
    on_select: Option<SelectCallback>,
    on_selection_change: Option<SelectionChangeCallback>,
    on_toggle: Option<ToggleCallback>,
    on_activate: Option<ActivateCallback>,
    key_bindings: Vec<(Shortcut, TreeViewAction)>,
    icons: WidgetIcons,
    size: Option<ControlSize>,
    variant: Option<String>,
    scopes: Vec<ThemeScope>,
    theme: Option<ThemeRuntime>,
    material: MaterialPreference,
    style: StylePatch,
    dynamic_style: Option<Signal<StylePatch>>,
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
            on_select: None,
            on_selection_change: None,
            on_toggle: None,
            on_activate: None,
            key_bindings: default_tree_bindings(),
            icons: WidgetIcons::default(),
            size: None,
            variant: None,
            scopes: Vec::new(),
            theme: None,
            material: MaterialPreference::Follow,
            style: StylePatch::default(),
            dynamic_style: None,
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

    /// Sets the fixed row height used by the virtualized list (`28px` by default, minimum `16px`).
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

    /// Registers a callback invoked with the newly selected (or primary clicked) node ID.
    pub fn on_select(
        mut self,
        handler: impl Fn(SharedString, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }

    /// Registers a callback invoked whenever the full selection set changes (in visible/tree order or ID order).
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

    /// Applies a preset [`ControlSize`] density layer (`Sm`, `Md`, `Lg`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = Some(size);
        self
    }

    /// Selects a named variant from `"tree_view"` (`"default"`, `"plain"`, `"compact"`, `"comfortable"`).
    pub fn variant(mut self, name: impl Into<String>) -> Self {
        self.variant = Some(name.into());
        self
    }

    /// Applies an instance theme scope (`"light"`, `"dark"`, style set, or overlay).
    pub fn scope(mut self, scope: ThemeScope) -> Self {
        self.scopes.push(scope);
        self
    }

    /// Pins this tree view to a specific [`ThemeRuntime`] instead of resolving from context.
    pub fn theme(mut self, theme: ThemeRuntime) -> Self {
        self.theme = Some(theme);
        self
    }

    /// Pins this widget to a fixed [`MaterialMode`], unsubscribing from global material changes.
    pub fn material_mode(mut self, mode: MaterialMode) -> Self {
        self.material = MaterialPreference::Fixed(mode);
        self
    }

    /// Binds a reactive `Option<MaterialMode>` signal (`None` follows global material).
    pub fn material_mode_signal(mut self, signal: Signal<Option<MaterialMode>>) -> Self {
        self.material = MaterialPreference::Dynamic(signal);
        self
    }

    /// Attaches a live reactive [`StylePatch`] signal layered above static overrides.
    pub fn dynamic_style(mut self, patch: Signal<StylePatch>) -> Self {
        self.dynamic_style = Some(patch);
        self
    }

    /// Validates this tree view's scopes, style overrides, and variant against `"tree_view"`.
    pub fn validate(
        &self,
        context: &ResolveContext<'_>,
        styles: &crate::style::ComponentStyles,
    ) -> std::result::Result<(), StyleError> {
        validate_component_style(
            context,
            styles,
            "tree_view",
            TREE_VIEW_PARTS,
            &self.scopes,
            &self.style,
            self.variant.as_deref(),
        )
    }
}

impl WidgetStyled for TreeView {
    type Part = TreeViewPart;

    fn style_mut(&mut self) -> &mut StylePatch {
        &mut self.style
    }
}

fn tree_size_patch(size: ControlSize) -> Option<StylePatch> {
    match size {
        ControlSize::Md => None,
        ControlSize::Sm => Some(
            StylePatch::default()
                .part(crate::style::PartName("row".into()), |s| {
                    s.min_h(px(24.0))
                        .px(px(6.0))
                        .gap(px(5.0))
                        .text_size(px(12.5))
                })
                .part(crate::style::PartName("label".into()), |s| {
                    s.text_size(px(12.5))
                }),
        ),
        ControlSize::Lg => Some(
            StylePatch::default()
                .part(crate::style::PartName("row".into()), |s| {
                    s.min_h(px(34.0))
                        .px(px(10.0))
                        .gap(px(8.0))
                        .text_size(px(14.0))
                })
                .part(crate::style::PartName("label".into()), |s| {
                    s.text_size(px(14.0))
                }),
        ),
    }
}

#[derive(Clone)]
struct TreeController {
    selection_mode: TreeSelectionMode,
    toggle_on_click: bool,
    nodes_source: TreeNodesSource,
    expanded_sig: Signal<BTreeSet<SharedString>>,
    selected_prop: Option<SelectionValue>,
    internal_selected: Signal<Option<SharedString>>,
    selected_ids_sig: Signal<BTreeSet<SharedString>>,
    active_id: Signal<Option<SharedString>>,
    selection_anchor: Signal<Option<SharedString>>,
    scroll_handle: ListScrollHandle,
    disabled_prop: Property<bool>,
    tree_focus: FocusHandle,
    on_select: Option<SelectCallback>,
    on_selection_change: Option<SelectionChangeCallback>,
    on_toggle: Option<ToggleCallback>,
    on_activate: Option<ActivateCallback>,
    last_click: Rc<RefCell<Option<(Instant, SharedString)>>>,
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
}

fn render_indent_container(
    depth: usize,
    indent_width: Pixels,
    indent_guides: bool,
    root_visual: Signal<TreeRootVisual>,
) -> Option<solor::AnyElement> {
    if depth == 0 {
        return None;
    }
    let mut container = div()
        .h_full()
        .flex_shrink(0.0)
        .flex()
        .flex_row()
        .items_stretch();
    for _ in 0..depth {
        let mut slot = div()
            .w(indent_width)
            .h_full()
            .flex_shrink(0.0)
            .flex()
            .flex_row()
            .justify_center();
        if indent_guides {
            slot = slot.child(
                div()
                    .w(Property::from_signal(root_visual, |v| v.guide_width))
                    .h_full()
                    .bg(Property::from_signal(root_visual, |v| {
                        Background::Fixed(v.guide_bg.clone())
                    })),
            );
        }
        container = container.child(slot);
    }
    Some(container.into_element())
}

impl Render for TreeView {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_runtime(cx, self.theme);
        let ancestor_scopes = resolve_scope_stack(cx).unwrap_or_else(|| Rc::from([]));
        let resolved_icons = Rc::new(resolve_icons(cx, &self.icons));
        let cfg = Rc::new(TreeStyleConfig {
            runtime,
            ancestor_scopes,
            instance_scopes: self.scopes,
            variant: self.variant,
            size_layer: self.size.and_then(tree_size_patch),
            instance_patch: self.style,
            validation_cache: PatchValidationCache::default(),
            dynamic_patch: self.dynamic_style,
            material_pref: self.material,
        });

        let nodes_source = self.nodes;
        let selection_mode = self
            .selection_mode
            .unwrap_or(if self.selected_ids.is_some() {
                TreeSelectionMode::Multiple
            } else {
                TreeSelectionMode::Single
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

        let row_keys = cx
            .derived(move |r| {
                let flat = r.read(flat_tree)?;
                Ok(flat
                    .rows
                    .iter()
                    .map(|row| TreeRowKey {
                        id: row.id.clone(),
                        is_branch: row.is_branch,
                        depth: row.depth,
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
        let scroll_handle = self.scroll_handle.unwrap_or_default();
        let tree_focus_visible = cx.signal(false);
        let disabled_prop = self.disabled;

        let root_visual = cx
            .derived({
                let cfg = Rc::clone(&cfg);
                let disabled_prop = disabled_prop.clone();
                move |r| compute_root_visual(r, &cfg, &disabled_prop, tree_focus_visible)
            })
            .expect("tree root visual signal");

        let has_rows = cx
            .derived(move |r| Ok(!r.read(flat_tree)?.rows.is_empty()))
            .expect("tree has_rows signal");

        let controller = Rc::new(TreeController {
            selection_mode,
            toggle_on_click: self.toggle_on_click,
            nodes_source,
            expanded_sig,
            selected_prop: selected_prop.clone(),
            internal_selected,
            selected_ids_sig,
            active_id,
            selection_anchor,
            scroll_handle: scroll_handle.clone(),
            disabled_prop: disabled_prop.clone(),
            tree_focus,
            on_select: self.on_select,
            on_selection_change: self.on_selection_change,
            on_toggle: self.on_toggle,
            on_activate: self.on_activate,
            last_click: Rc::new(RefCell::new(None)),
        });

        let chevron_glyph = resolved_icons.resolve(BuiltinIcon::ChevronRight);
        let indent_width = self.indent_width;
        let indent_guides = self.indent_guides;
        let row_height = self.row_height.unwrap_or_else(|| {
            cx.read(root_visual)
                .map(|v| v.default_row_height)
                .unwrap_or(px(DEFAULT_ROW_HEIGHT_PX))
        });

        let list = uniform_list(row_keys, row_height, {
            let cfg = Rc::clone(&cfg);
            let controller = Rc::clone(&controller);
            let chevron_glyph = chevron_glyph.clone();
            move |key: TreeRowKey| {
                let row_id = key.id.clone();
                let is_branch = key.is_branch;
                let controller = Rc::clone(&controller);
                let cfg = Rc::clone(&cfg);
                let chevron_glyph = chevron_glyph.clone();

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

                    let row_id_state = row_id.clone();
                    let row_hovered = cx.signal(false);
                    let row_disabled = initial_row.disabled;

                    let row_meta = cx
                        .derived({
                            let row_id = row_id_state.clone();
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
                            let row_id = row_id_state.clone();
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

                    let is_active = cx
                        .derived({
                            let row_id = row_id_state.clone();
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
                                compute_row_visual(
                                    r,
                                    &cfg,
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

                    let chevron_fg = cx
                        .derived(move |r| Ok(r.read(row_visual)?.chevron_fg))
                        .expect("tree chevron fg");
                    let icon_fg = cx
                        .derived(move |r| Ok(r.read(row_visual)?.icon_fg))
                        .expect("tree icon fg");

                    let mut chevron_slot = div()
                        .w(px(CHEVRON_SLOT_WIDTH_PX))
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
                                    size: Property::from_signal(row_visual, |v| v.chevron_size),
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

                    let mut row = div()
                        .w_full()
                        .h(row_height)
                        .min_h(Property::from_signal(row_visual, |v| v.min_height))
                        .pl(Property::from_signal(row_visual, |v| v.padding_left))
                        .pr(Property::from_signal(row_visual, |v| v.padding_right))
                        .gap(Property::from_signal(row_visual, |v| v.gap))
                        .rounded(Property::from_signal(row_visual, |v| v.radius))
                        .bg(Property::from_signal(row_visual, |v| {
                            Background::Fixed(v.bg.clone())
                        }))
                        .border(Property::from_signal(row_focus_visible, |&vis| {
                            if vis { px(1.5).into() } else { px(0.0).into() }
                        }))
                        .border_solid()
                        .border_color(Property::from_signal(row_visual, |v| v.focus_ring_color))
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
                        .children(render_indent_container(
                            initial_row.depth,
                            indent_width,
                            indent_guides,
                            root_visual,
                        ))
                        .child(chevron_slot);

                    if is_branch {
                        row = row.expanded(Property::from_signal(is_expanded_sig, |&e| e));
                    }

                    if let Some(icon) = &initial_row.icon {
                        let collapsed_el = icon.render(
                            &IconContext {
                                size: Property::from_signal(row_visual, |v| v.icon_size),
                                color: icon_fg,
                            },
                            cx,
                        );
                        if let Some(exp_icon) = &initial_row.expanded_icon {
                            let expanded_el = exp_icon.render(
                                &IconContext {
                                    size: Property::from_signal(row_visual, |v| v.icon_size),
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
                                .text_size(Property::from_signal(row_visual, |v| v.font_size))
                                .font_weight(Property::from_signal(row_visual, |v| v.font_weight))
                                .text_color(Property::from_signal(row_visual, |v| v.label_fg))
                                .truncate(),
                        ),
                    );

                    if initial_row.badge.is_some() {
                        row = row.child(
                            text(Property::from_signal(row_meta, |m| {
                                m.1.clone().unwrap_or_else(|| SharedString::from_static(""))
                            }))
                            .text_size(Property::from_signal(row_visual, |v| v.badge_size))
                            .font_weight(Property::from_signal(row_visual, |v| v.badge_weight))
                            .text_color(Property::from_signal(row_visual, |v| v.badge_fg))
                            .flex_shrink(0.0),
                        );
                    }

                    if !row_disabled {
                        row = row.on_hover(move |entered, cx| cx.set(row_hovered, entered));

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
                                    controller_ptr.toggle_branch_by_id(row_id_ptr.clone(), cx)?;
                                }
                            }
                            Ok(())
                        });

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
        .w_full()
        .flex_1()
        .min_h(px(0.0))
        .role(Role::Tree)
        .label(self.accessible_label);

        let list_section = div()
            .relative()
            .w_full()
            .flex_1()
            .min_h(px(0.0))
            .display(Property::from_signal(has_rows, |&show| {
                if show { Display::Flex } else { Display::None }
            }))
            .flex_col()
            .items_stretch()
            .child(list)
            .child(
                ThemedScrollbar::for_list(&scroll_handle)
                    .variant("thin")
                    .theme(cfg.runtime)
                    .overlay_vertical(px(2.0), px(2.0), px(2.0)),
            );

        let empty_section = div()
            .w_full()
            .flex_1()
            .min_h(px(0.0))
            .px(Property::from_signal(root_visual, |v| v.empty_px))
            .py(Property::from_signal(root_visual, |v| v.empty_py))
            .display(Property::from_signal(has_rows, |&show| {
                if show { Display::None } else { Display::Flex }
            }))
            .flex_row()
            .items_center()
            .justify_center()
            .child(
                text(self.empty_label)
                    .text_size(Property::from_signal(root_visual, |v| v.empty_font_size))
                    .text_color(Property::from_signal(root_visual, |v| v.empty_fg)),
            );

        let key_bindings: Rc<[(Shortcut, TreeViewAction)]> = Rc::from(self.key_bindings);

        div()
            .w(Property::from_signal(root_visual, |v| v.width))
            .min_w(Property::from_signal(root_visual, |v| v.min_width))
            .h(Property::from_signal(root_visual, |v| v.height))
            .pt(Property::from_signal(root_visual, |v| v.padding_top))
            .pr(Property::from_signal(root_visual, |v| v.padding_right))
            .pb(Property::from_signal(root_visual, |v| v.padding_bottom))
            .pl(Property::from_signal(root_visual, |v| v.padding_left))
            .rounded(Property::from_signal(root_visual, |v| v.radius))
            .border(Property::from_signal(root_visual, |v| v.border_width))
            .border_style(Property::from_signal(root_visual, |v| v.border_style))
            .border_color(Property::from_signal(root_visual, |v| v.border_color))
            .bg(Property::from_signal(root_visual, |v| {
                Background::Fixed(v.bg.clone())
            }))
            .opacity(Property::from_signal(root_visual, |v| v.opacity))
            .outline_style(Property::from_signal(root_visual, |v| v.outline_style))
            .outline_width(Property::from_signal(root_visual, |v| v.outline_width))
            .outline_offset(Property::from_signal(root_visual, |v| v.outline_offset))
            .outline_color(Property::from_signal(root_visual, |v| v.outline_color))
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
                if controller.disabled_prop.read_in(cx)? {
                    return Ok(());
                }
                let matched = key_bindings
                    .iter()
                    .rev()
                    .find(|(s, _)| s.matches(event))
                    .map(|(_, action)| *action);
                let action = match matched {
                    Some(action) => action,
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
                }
                Ok(())
            })
            .child(list_section)
            .child(empty_section)
    }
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
        // Visible rows: 0:src, 1:main, 2:locked(disabled), 3:widgets, 4:tree, 5:btn, 6:disabled-dir(disabled), 7:cargo, 8:lazy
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
}
