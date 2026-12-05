//! Platform-independent semantic tree, state properties, and accessible actions.
use std::collections::{HashMap, HashSet};

use anyhow::Result;

use crate::{
    Context, Element, Instance, Node, NodeId, SharedString, Ui, ViewId,
    layout::Origin,
    platform::SurfaceRect,
    pointer::ScrollAxes,
    state::{Runtime, SignalId},
    style::Property,
    styled_body::StyledBody,
    text::Text,
    tree::TreeError,
};

/// Semantic role of a node in the accessible control tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Role {
    /// Root view container.
    Window,
    /// Generic grouping container.
    Group,
    /// Landmark or named section container.
    Region,
    /// Pressable button.
    Button,
    /// Checkable box with binary or mixed state.
    CheckBox,
    /// On/off toggle switch.
    Switch,
    /// Mutually exclusive option button.
    Radio,
    /// Single-line editable text input.
    TextInput,
    /// Multi-line editable text input.
    TextArea,
    /// Continuous or stepped range slider.
    Slider,
    /// List container.
    List,
    /// Item inside a list container.
    ListItem,
    /// Container of selectable tabs.
    TabList,
    /// Selectable tab trigger.
    Tab,
    /// Content panel controlled by a tab.
    TabPanel,
    /// Modal or non-modal dialog container.
    Dialog,
    /// Alert dialog requiring user attention.
    AlertDialog,
    /// Menu container.
    Menu,
    /// Actionable menu item.
    MenuItem,
    /// Composite input or button that opens a selection list.
    ComboBox,
    /// Read-only text label.
    Label,
    /// Image or icon with semantic meaning.
    Image,
    /// Scrollable viewport container.
    ScrollView,
}

/// Checkable state of a toggle or checkbox control.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Checked {
    /// Not checked.
    Unchecked,
    /// Checked.
    Checked,
    /// Partially checked / indeterminate.
    Mixed,
}

impl From<bool> for Checked {
    fn from(value: bool) -> Self {
        if value {
            Self::Checked
        } else {
            Self::Unchecked
        }
    }
}

/// Kind of semantic action supported by a node.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SemanticActionKind {
    /// Activate or press the control.
    Click,
    /// Move keyboard focus to the control.
    Focus,
    /// Remove keyboard focus from the control.
    Blur,
    /// Step a range or adjustable value upward.
    Increment,
    /// Step a range or adjustable value downward.
    Decrement,
    /// Replace the textual value of an input control.
    SetValue,
    /// Set the numeric value of a range control.
    SetNumericValue,
    /// Expand a collapsible control or popup trigger.
    Expand,
    /// Collapse an expanded control or popup trigger.
    Collapse,
    /// Scroll an ancestor viewport so the node becomes visible.
    ScrollIntoView,
}

/// Semantic action dispatched to a node independently of pointer coordinates.
#[derive(Clone, Debug, PartialEq)]
pub enum SemanticAction {
    /// Activate or press the control.
    Click,
    /// Move keyboard focus to the control.
    Focus,
    /// Remove keyboard focus from the control.
    Blur,
    /// Step a range or adjustable value upward.
    Increment,
    /// Step a range or adjustable value downward.
    Decrement,
    /// Replace the textual value of an input control.
    SetValue(SharedString),
    /// Set the numeric value of a range control.
    SetNumericValue(f64),
    /// Expand a collapsible control or popup trigger.
    Expand,
    /// Collapse an expanded control or popup trigger.
    Collapse,
    /// Scroll an ancestor viewport so the node becomes visible.
    ScrollIntoView,
}

impl SemanticAction {
    /// Returns the action kind discriminant for capability matching.
    pub fn kind(&self) -> SemanticActionKind {
        match self {
            Self::Click => SemanticActionKind::Click,
            Self::Focus => SemanticActionKind::Focus,
            Self::Blur => SemanticActionKind::Blur,
            Self::Increment => SemanticActionKind::Increment,
            Self::Decrement => SemanticActionKind::Decrement,
            Self::SetValue(_) => SemanticActionKind::SetValue,
            Self::SetNumericValue(_) => SemanticActionKind::SetNumericValue,
            Self::Expand => SemanticActionKind::Expand,
            Self::Collapse => SemanticActionKind::Collapse,
            Self::ScrollIntoView => SemanticActionKind::ScrollIntoView,
        }
    }
}

/// Resolved snapshot of one node in a view's semantic tree.
#[derive(Clone, Debug, PartialEq)]
pub struct SemanticNode {
    /// Stable runtime identifier of the underlying mounted node.
    pub id: NodeId,
    /// Resolved semantic role.
    pub role: Role,
    /// Ordered child semantic node identifiers.
    pub children: Vec<NodeId>,
    /// View-local bounding rectangle from the latest completed layout, if available.
    pub bounds: Option<SurfaceRect>,
    /// Accessible name or label.
    pub label: Option<SharedString>,
    /// Supplemental accessible description.
    pub description: Option<SharedString>,
    /// Current textual value.
    pub value: Option<SharedString>,
    /// Current numeric value for range controls.
    pub numeric_value: Option<f64>,
    /// Minimum numeric value for range controls.
    pub min_value: Option<f64>,
    /// Maximum numeric value for range controls.
    pub max_value: Option<f64>,
    /// Step increment for range controls.
    pub step_value: Option<f64>,
    /// Checkable state, if any.
    pub checked: Option<Checked>,
    /// Selection state, if any.
    pub selected: Option<bool>,
    /// Expansion state, if any.
    pub expanded: Option<bool>,
    /// Whether interaction is disabled on this node or an ancestor.
    pub disabled: bool,
    /// Whether an editable control is read-only.
    pub read_only: bool,
    /// Whether this node can currently receive keyboard focus.
    pub focusable: bool,
    /// Semantic actions currently accepted by this node.
    pub actions: Vec<SemanticActionKind>,
}

/// Platform-independent snapshot of a view's semantic control tree.
#[derive(Clone, Debug, PartialEq)]
pub struct SemanticTree {
    /// Identifier of the root semantic node.
    pub root: NodeId,
    /// All live semantic nodes indexed by identifier.
    pub nodes: HashMap<NodeId, SemanticNode>,
    /// Currently focused semantic node, if any.
    pub focused: Option<NodeId>,
}

impl SemanticTree {
    /// Returns the semantic node for `id` if present in the tree.
    pub fn get(&self, id: NodeId) -> Option<&SemanticNode> {
        self.nodes.get(&id)
    }

    /// Returns the root semantic node if present.
    pub fn root_node(&self) -> Option<&SemanticNode> {
        self.nodes.get(&self.root)
    }

    /// Returns the number of semantic nodes in the tree.
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// Returns true when the tree contains no nodes.
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }
}

/// Incremental diff between consecutive semantic snapshots of a view.
#[derive(Clone, Debug, PartialEq)]
pub struct SemanticUpdate {
    /// Identifier of the root semantic node.
    pub root: NodeId,
    /// Nodes added or modified since the previous snapshot.
    pub updated: Vec<SemanticNode>,
    /// Node identifiers removed from the semantic tree since the previous snapshot.
    pub removed: Vec<NodeId>,
    /// Currently focused semantic node, if any.
    pub focused: Option<NodeId>,
}

pub(crate) type SemanticActionHandler =
    Box<dyn Fn(&SemanticAction, &mut Context<'_>) -> Result<bool>>;

#[derive(Default)]
pub(crate) struct NodeSemantics {
    pub(crate) role: Option<Role>,
    pub(crate) label: Option<Property<SharedString>>,
    pub(crate) description: Option<Property<SharedString>>,
    pub(crate) value: Option<Property<SharedString>>,
    pub(crate) numeric_value: Option<Property<f64>>,
    pub(crate) min_value: Option<Property<f64>>,
    pub(crate) max_value: Option<Property<f64>>,
    pub(crate) step_value: Option<Property<f64>>,
    pub(crate) checked: Option<Property<Checked>>,
    pub(crate) selected: Option<Property<bool>>,
    pub(crate) expanded: Option<Property<bool>>,
    pub(crate) read_only: Option<Property<bool>>,
    pub(crate) merge: bool,
    pub(crate) exclude: bool,
    pub(crate) actions: Vec<SemanticActionKind>,
    pub(crate) on_action: Option<SemanticActionHandler>,
}

impl NodeSemantics {
    fn has_declaration(&self) -> bool {
        self.role.is_some()
            || self.label.is_some()
            || self.description.is_some()
            || self.value.is_some()
            || self.numeric_value.is_some()
            || self.min_value.is_some()
            || self.max_value.is_some()
            || self.step_value.is_some()
            || self.checked.is_some()
            || self.selected.is_some()
            || self.expanded.is_some()
            || self.read_only.is_some()
            || self.merge
            || !self.actions.is_empty()
            || self.on_action.is_some()
    }

    pub(crate) fn validate_and_sources(&self, state: &Runtime<()>) -> Result<Vec<SignalId>> {
        let mut sources = Vec::new();
        fn check<T: Clone + 'static>(
            prop: Option<&Property<T>>,
            state: &Runtime<()>,
            sources: &mut Vec<SignalId>,
        ) -> Result<()> {
            if let Some(prop) = prop {
                let _ = prop.read(state)?;
                if let Some(id) = prop.source_id()
                    && !sources.contains(&id)
                {
                    sources.push(id);
                }
            }
            Ok(())
        }
        check(self.label.as_ref(), state, &mut sources)?;
        check(self.description.as_ref(), state, &mut sources)?;
        check(self.value.as_ref(), state, &mut sources)?;
        check(self.numeric_value.as_ref(), state, &mut sources)?;
        check(self.min_value.as_ref(), state, &mut sources)?;
        check(self.max_value.as_ref(), state, &mut sources)?;
        check(self.step_value.as_ref(), state, &mut sources)?;
        check(self.checked.as_ref(), state, &mut sources)?;
        check(self.selected.as_ref(), state, &mut sources)?;
        check(self.expanded.as_ref(), state, &mut sources)?;
        check(self.read_only.as_ref(), state, &mut sources)?;
        Ok(sources)
    }
}

pub(crate) struct SemanticTracker {
    structure_dirty: bool,
    dirty_nodes: HashSet<NodeId>,
    focus_dirty: bool,
    last_snapshot: Option<SemanticTree>,
}

impl Default for SemanticTracker {
    fn default() -> Self {
        Self {
            structure_dirty: true,
            dirty_nodes: HashSet::new(),
            focus_dirty: false,
            last_snapshot: None,
        }
    }
}

impl SemanticTracker {
    pub(crate) fn mark_structure_dirty(&mut self) {
        self.structure_dirty = true;
    }

    pub(crate) fn mark_focus_dirty(&mut self) {
        self.focus_dirty = true;
    }

    pub(crate) fn mark_node_dirty(&mut self, id: NodeId) {
        self.dirty_nodes.insert(id);
    }

    pub(crate) fn is_clean(&self) -> bool {
        self.last_snapshot.is_some()
            && !self.structure_dirty
            && self.dirty_nodes.is_empty()
            && !self.focus_dirty
    }
}

impl<E: Element> Node<E> {
    fn semantics_mut(&mut self) -> &mut NodeSemantics {
        self.semantics.get_or_insert_with(Default::default)
    }

    /// Assigns the semantic role for this element.
    pub fn role(mut self, role: Role) -> Self {
        self.semantics_mut().role = Some(role);
        self
    }

    /// Assigns the accessible label for this element.
    pub fn label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.semantics_mut().label = Some(label.into());
        self
    }

    /// Assigns a supplemental accessible description for this element.
    pub fn description(mut self, description: impl Into<Property<SharedString>>) -> Self {
        self.semantics_mut().description = Some(description.into());
        self
    }

    /// Assigns the textual value exposed for this element.
    pub fn value(mut self, value: impl Into<Property<SharedString>>) -> Self {
        self.semantics_mut().value = Some(value.into());
        self
    }

    /// Assigns the current numeric value for a range control.
    pub fn numeric_value(mut self, value: impl Into<Property<f64>>) -> Self {
        self.semantics_mut().numeric_value = Some(value.into());
        self
    }

    /// Assigns the minimum and maximum numeric bounds for a range control.
    pub fn value_range(
        mut self,
        min: impl Into<Property<f64>>,
        max: impl Into<Property<f64>>,
    ) -> Self {
        let sem = self.semantics_mut();
        sem.min_value = Some(min.into());
        sem.max_value = Some(max.into());
        self
    }

    /// Assigns the step increment for a range control.
    pub fn value_step(mut self, step: impl Into<Property<f64>>) -> Self {
        self.semantics_mut().step_value = Some(step.into());
        self
    }

    /// Assigns the checkable state of this control.
    pub fn checked(mut self, checked: impl Into<Property<Checked>>) -> Self {
        self.semantics_mut().checked = Some(checked.into());
        self
    }

    /// Assigns whether this selectable item or tab is currently selected.
    pub fn selected(mut self, selected: impl Into<Property<bool>>) -> Self {
        self.semantics_mut().selected = Some(selected.into());
        self
    }

    /// Assigns whether this collapsible trigger or disclosure is expanded.
    pub fn expanded(mut self, expanded: impl Into<Property<bool>>) -> Self {
        self.semantics_mut().expanded = Some(expanded.into());
        self
    }

    /// Marks whether an editable control is read-only.
    pub fn read_only(mut self, read_only: impl Into<Property<bool>>) -> Self {
        self.semantics_mut().read_only = Some(read_only.into());
        self
    }

    /// Collapses visible descendants into this single semantic node.
    pub fn merge_semantics(mut self) -> Self {
        self.semantics_mut().merge = true;
        self
    }

    /// Hides this subtree from the semantic tree while preserving visuals and pointer input.
    pub fn exclude_semantics(mut self) -> Self {
        self.semantics_mut().exclude = true;
        self
    }

    /// Declares additional semantic action kinds supported by this element.
    pub fn semantic_actions(
        mut self,
        actions: impl IntoIterator<Item = SemanticActionKind>,
    ) -> Self {
        let existing = &mut self.semantics_mut().actions;
        for action in actions {
            if !existing.contains(&action) {
                existing.push(action);
            }
        }
        self
    }

    /// Handles semantic actions dispatched to this element.
    /// Return `Ok(true)` if the action was handled or `Ok(false)` to fall back to defaults.
    pub fn on_semantic_action(
        mut self,
        handler: impl Fn(&SemanticAction, &mut Context<'_>) -> Result<bool> + 'static,
    ) -> Self {
        self.semantics_mut().on_action = Some(Box::new(handler));
        self
    }
}

impl Instance {
    pub(crate) fn mark_semantic_node_dirty(&mut self, id: NodeId) {
        if let Some(target) = self.semantic_dirty_target(id) {
            self.semantic_state.mark_node_dirty(target);
        }
        let mut ancestor = self.scene.parent(id).ok().flatten();
        while let Some(parent) = ancestor {
            if let Some(body) = self.bodies.get(&parent)
                && body
                    .handlers
                    .as_deref()
                    .is_some_and(|h| h.text_input.is_some())
            {
                let target = self.semantic_dirty_target(parent).unwrap_or(parent);
                self.semantic_state.mark_node_dirty(target);
                break;
            }
            ancestor = self.scene.parent(parent).ok().flatten();
        }
    }

    fn semantic_dirty_target(&self, id: NodeId) -> Option<NodeId> {
        let mut outermost_merge = None;
        let mut current = Some(id);
        while let Some(node) = current {
            let body = self.bodies.get(&node)?;
            if body.semantics.as_deref().is_some_and(|s| s.merge) {
                outermost_merge = Some(node);
            }
            current = self.scene.parent(node).ok().flatten();
        }
        Some(outermost_merge.unwrap_or(id))
    }

    fn is_semantic_node(&self, id: NodeId) -> bool {
        if id == self.scene.root() {
            return true;
        }
        let Some(body) = self.bodies.get(&id) else {
            return false;
        };
        if !body.visible || body.inert {
            return false;
        }
        let sem = body.semantics.as_deref();
        if sem.is_some_and(|s| s.exclude) {
            return false;
        }
        if sem.is_some_and(NodeSemantics::has_declaration)
            || body.focusable
            || body
                .handlers
                .as_deref()
                .is_some_and(|h| h.click.is_some() || h.text_input.is_some())
            || body.scroll_axes != ScrollAxes::default()
        {
            return true;
        }
        self.scene.body::<StyledBody<Text>>(id).is_ok()
    }

    fn resolved_semantic_focus(&self, nodes: &HashMap<NodeId, SemanticNode>) -> Option<NodeId> {
        let mut current = self.effective_focus();
        while let Some(id) = current {
            if nodes.contains_key(&id) {
                return Some(id);
            }
            current = self.scene.parent(id).ok().flatten();
        }
        None
    }

    fn resolve_semantic_node(
        &self,
        id: NodeId,
        children: Vec<NodeId>,
        bounds: Option<SurfaceRect>,
        state: &Runtime<()>,
    ) -> Result<SemanticNode> {
        let body = self.bodies.get(&id).ok_or(TreeError::InvalidNode(id))?;
        let sem = body.semantics.as_deref();
        let handlers = body.handlers.as_deref();
        let text_body = self.scene.body::<StyledBody<Text>>(id).ok();

        let role = sem.and_then(|s| s.role).unwrap_or_else(|| {
            if id == self.scene.root() {
                Role::Window
            } else if let Some(input) = handlers.and_then(|h| h.text_input) {
                if input.multiline {
                    Role::TextArea
                } else {
                    Role::TextInput
                }
            } else if text_body.is_some() {
                Role::Label
            } else if body.scroll_axes != ScrollAxes::default() {
                Role::ScrollView
            } else if handlers.is_some_and(|h| h.click.is_some()) {
                Role::Button
            } else {
                Role::Group
            }
        });

        let mut label = sem
            .and_then(|s| s.label.as_ref())
            .map(|prop| prop.read(state))
            .transpose()?;
        if label.is_none() {
            if let Some(text) = text_body {
                label = Some(SharedString::from(text.content.content()));
            } else if sem.is_some_and(|s| s.merge) {
                label = self.collect_merged_label(id, state)?;
            }
        }

        let description = sem
            .and_then(|s| s.description.as_ref())
            .map(|prop| prop.read(state))
            .transpose()?;

        let mut value = sem
            .and_then(|s| s.value.as_ref())
            .map(|prop| prop.read(state))
            .transpose()?;
        if value.is_none()
            && let Some(input) = handlers.and_then(|h| h.text_input)
        {
            value = Some(SharedString::from(
                state.read(input.state)?.text().to_owned(),
            ));
        }

        let numeric_value = sem
            .and_then(|s| s.numeric_value.as_ref())
            .map(|prop| prop.read(state))
            .transpose()?;
        let min_value = sem
            .and_then(|s| s.min_value.as_ref())
            .map(|prop| prop.read(state))
            .transpose()?;
        let max_value = sem
            .and_then(|s| s.max_value.as_ref())
            .map(|prop| prop.read(state))
            .transpose()?;
        let step_value = sem
            .and_then(|s| s.step_value.as_ref())
            .map(|prop| prop.read(state))
            .transpose()?;
        let checked = sem
            .and_then(|s| s.checked.as_ref())
            .map(|prop| prop.read(state))
            .transpose()?;
        let selected = sem
            .and_then(|s| s.selected.as_ref())
            .map(|prop| prop.read(state))
            .transpose()?;
        let expanded = sem
            .and_then(|s| s.expanded.as_ref())
            .map(|prop| prop.read(state))
            .transpose()?;
        let read_only = sem
            .and_then(|s| s.read_only.as_ref())
            .map(|prop| prop.read(state))
            .transpose()?
            .unwrap_or(false);

        let mut actions = Vec::new();
        let active = body.visible && !body.disabled && !body.inert;
        if active {
            if let Some(sem) = sem {
                for &action in &sem.actions {
                    if !actions.contains(&action) {
                        actions.push(action);
                    }
                }
            }
            if handlers.is_some_and(|h| h.click.is_some())
                && !actions.contains(&SemanticActionKind::Click)
            {
                actions.push(SemanticActionKind::Click);
            }
            if body.can_focus() {
                if !actions.contains(&SemanticActionKind::Focus) {
                    actions.push(SemanticActionKind::Focus);
                }
                if !actions.contains(&SemanticActionKind::Blur) {
                    actions.push(SemanticActionKind::Blur);
                }
            }
            if handlers.is_some_and(|h| h.text_input.is_some())
                && !read_only
                && !actions.contains(&SemanticActionKind::SetValue)
            {
                actions.push(SemanticActionKind::SetValue);
            }
        }

        Ok(SemanticNode {
            id,
            role,
            children,
            bounds,
            label,
            description,
            value,
            numeric_value,
            min_value,
            max_value,
            step_value,
            checked,
            selected,
            expanded,
            disabled: body.disabled,
            read_only,
            focusable: body.can_focus(),
            actions,
        })
    }

    fn collect_merged_label(
        &self,
        owner: NodeId,
        state: &Runtime<()>,
    ) -> Result<Option<SharedString>> {
        let mut parts = Vec::new();
        let mut stack: Vec<NodeId> = self.scene.children(owner)?.rev().collect();
        while let Some(id) = stack.pop() {
            let Some(body) = self.bodies.get(&id) else {
                continue;
            };
            if !body.visible || body.inert {
                continue;
            }
            let sem = body.semantics.as_deref();
            if sem.is_some_and(|s| s.exclude) {
                continue;
            }
            if let Some(prop) = sem.and_then(|s| s.label.as_ref()) {
                let text = prop.read(state)?;
                if !text.is_empty() {
                    parts.push(text.to_string());
                }
                if sem.is_some_and(|s| s.merge) {
                    continue;
                }
            } else if let Ok(text_body) = self.scene.body::<StyledBody<Text>>(id) {
                let text = text_body.content.content();
                if !text.is_empty() {
                    parts.push(text.to_owned());
                }
                continue;
            }
            stack.extend(self.scene.children(id)?.rev());
        }
        if parts.is_empty() {
            Ok(None)
        } else {
            Ok(Some(SharedString::from(parts.join(" "))))
        }
    }

    fn collect_semantic_subtree(
        &self,
        id: NodeId,
        parent_origin: Origin,
        layout_ready: bool,
        state: &Runtime<()>,
        nodes: &mut HashMap<NodeId, SemanticNode>,
        out_children: &mut Vec<NodeId>,
    ) -> Result<()> {
        let Some(body) = self.bodies.get(&id) else {
            return Ok(());
        };
        let is_root = id == self.scene.root();
        if !is_root && (!body.visible || body.inert) {
            return Ok(());
        }
        if !is_root && body.semantics.as_deref().is_some_and(|s| s.exclude) {
            return Ok(());
        }

        let (bounds, child_origin) = if layout_ready {
            if let Some(geometry) = self.scene.geometry(id) {
                let origin = Origin {
                    x: parent_origin.x + geometry.origin.x,
                    y: parent_origin.y + geometry.origin.y,
                };
                let bounds = self
                    .pointer
                    .frame
                    .as_ref()
                    .and_then(|frame| frame.bounds(id))
                    .unwrap_or(SurfaceRect {
                        origin,
                        size: geometry.metrics.size,
                    });
                let mut child_origin = origin;
                if body.scroll_axes != ScrollAxes::default() && self.scene.children(id)?.len() != 0
                {
                    let limit = body.scroll_axes.limit(geometry);
                    if let Some(offset) = self.pointer.scroll_offsets.get(&id) {
                        child_origin.x = child_origin.x - offset.x.min(limit.width);
                        child_origin.y = child_origin.y - offset.y.min(limit.height);
                    }
                }
                (Some(bounds), child_origin)
            } else {
                (None, parent_origin)
            }
        } else {
            (None, parent_origin)
        };

        let merge = body.semantics.as_deref().is_some_and(|s| s.merge);
        let stop_descent = merge || (is_root && (!body.visible || body.inert));
        let include = self.is_semantic_node(id);

        if include {
            let mut semantic_children = Vec::new();
            if !stop_descent {
                for child in self.scene.children(id)? {
                    self.collect_semantic_subtree(
                        child,
                        child_origin,
                        layout_ready,
                        state,
                        nodes,
                        &mut semantic_children,
                    )?;
                }
            }
            let node = self.resolve_semantic_node(id, semantic_children, bounds, state)?;
            nodes.insert(id, node);
            out_children.push(id);
        } else if !stop_descent {
            for child in self.scene.children(id)? {
                self.collect_semantic_subtree(
                    child,
                    child_origin,
                    layout_ready,
                    state,
                    nodes,
                    out_children,
                )?;
            }
        }
        Ok(())
    }

    pub(crate) fn build_semantic_tree(&self, state: &Runtime<()>) -> Result<SemanticTree> {
        let root = self.scene.root();
        let mut nodes = HashMap::new();
        let mut root_ids = Vec::new();
        let layout_ready = !self.scene.is_pending();
        self.collect_semantic_subtree(
            root,
            Origin::default(),
            layout_ready,
            state,
            &mut nodes,
            &mut root_ids,
        )?;
        let focused = self.resolved_semantic_focus(&nodes);
        Ok(SemanticTree {
            root,
            nodes,
            focused,
        })
    }
}

impl Ui {
    /// Builds a snapshot of the view's semantic control tree.
    pub fn semantic_tree(&self, view: ViewId) -> Result<SemanticTree> {
        let instance = self.instance(view)?;
        let state = self.state.try_borrow()?;
        instance.build_semantic_tree(&state)
    }

    /// Returns incremental semantic node updates since the previous call for this view.
    /// Returns `Ok(None)` when neither semantic properties, tree structure, nor focus changed.
    pub fn take_semantic_updates(&mut self, view: ViewId) -> Result<Option<SemanticUpdate>> {
        let instance = self
            .instances
            .get_mut(&view)
            .ok_or(TreeError::InvalidNode(view.0))?;
        if instance.semantic_state.is_clean() {
            return Ok(None);
        }
        let state = self.state.get_mut();
        if !instance.semantic_state.structure_dirty
            && let Some(mut snapshot) = instance.semantic_state.last_snapshot.take()
        {
            let dirty = std::mem::take(&mut instance.semantic_state.dirty_nodes);
            let focus_dirty = std::mem::take(&mut instance.semantic_state.focus_dirty);
            let mut updated = Vec::new();
            for id in dirty {
                let Some(existing) = snapshot.nodes.get(&id) else {
                    continue;
                };
                let new_node = instance.resolve_semantic_node(
                    id,
                    existing.children.clone(),
                    existing.bounds,
                    state,
                )?;
                if &new_node != existing {
                    updated.push(new_node.clone());
                    snapshot.nodes.insert(id, new_node);
                }
            }
            let next_focused = if focus_dirty {
                instance.resolved_semantic_focus(&snapshot.nodes)
            } else {
                snapshot.focused
            };
            let focus_changed = next_focused != snapshot.focused;
            snapshot.focused = next_focused;
            let root = snapshot.root;
            instance.semantic_state.last_snapshot = Some(snapshot);
            if updated.is_empty() && !focus_changed {
                return Ok(None);
            }
            return Ok(Some(SemanticUpdate {
                root,
                updated,
                removed: Vec::new(),
                focused: next_focused,
            }));
        }

        let next = instance.build_semantic_tree(state)?;
        let prev = instance.semantic_state.last_snapshot.take();
        instance.semantic_state.structure_dirty = false;
        instance.semantic_state.dirty_nodes.clear();
        instance.semantic_state.focus_dirty = false;

        let update = match prev {
            None => {
                let updated: Vec<_> = next.nodes.values().cloned().collect();
                SemanticUpdate {
                    root: next.root,
                    updated,
                    removed: Vec::new(),
                    focused: next.focused,
                }
            }
            Some(prev) => {
                let mut updated = Vec::new();
                for (id, node) in &next.nodes {
                    if prev.nodes.get(id) != Some(node) {
                        updated.push(node.clone());
                    }
                }
                let mut removed = Vec::new();
                for id in prev.nodes.keys() {
                    if !next.nodes.contains_key(id) {
                        removed.push(*id);
                    }
                }
                let focus_changed = prev.focused != next.focused;
                if updated.is_empty() && removed.is_empty() && !focus_changed {
                    instance.semantic_state.last_snapshot = Some(next);
                    return Ok(None);
                }
                SemanticUpdate {
                    root: next.root,
                    updated,
                    removed,
                    focused: next.focused,
                }
            }
        };
        instance.semantic_state.last_snapshot = Some(next);
        Ok(Some(update))
    }

    /// Dispatches a semantic action directly to `target`, independent of pointer hit testing.
    /// Returns `Ok(true)` if a custom handler or built-in fallback processed the action.
    pub fn dispatch_semantic_action(
        &mut self,
        view: ViewId,
        target: NodeId,
        action: SemanticAction,
    ) -> Result<bool> {
        let Some(instance) = self.instances.get_mut(&view) else {
            return Ok(false);
        };
        let Some(node) = instance.bodies.get_mut(&target) else {
            return Ok(false);
        };
        if !node.visible || node.inert || node.disabled {
            return Ok(false);
        }
        let mut request = None;
        let state = self.state.get_mut();
        if let Some(handler) = node
            .semantics
            .as_deref()
            .and_then(|sem| sem.on_action.as_ref())
        {
            let handled = handler(
                &action,
                &mut Context {
                    focus: Some(
                        instance
                            .pointer
                            .callback_focus(instance.focused, &mut request),
                    ),
                    tasks: &self.tasks,
                    state,
                    engine: &self.engine,
                    owned: Some(&mut node.owned),
                },
            )?;
            if handled {
                instance.apply_focus_request(request, state, &self.engine, &self.tasks);
                return Ok(true);
            }
        }
        let handled = match action {
            SemanticAction::Click => {
                if let Some(click) = node.handlers.as_deref().and_then(|h| h.click.as_ref()) {
                    click(&mut Context {
                        focus: Some(
                            instance
                                .pointer
                                .callback_focus(instance.focused, &mut request),
                        ),
                        tasks: &self.tasks,
                        state,
                        engine: &self.engine,
                        owned: Some(&mut node.owned),
                    })?;
                    true
                } else {
                    false
                }
            }
            SemanticAction::Focus => {
                if node.can_focus() {
                    instance.set_focus(Some(target), true, state, &self.engine, &self.tasks);
                    true
                } else {
                    false
                }
            }
            SemanticAction::Blur => {
                if instance.focused == Some(target) {
                    instance.set_focus(None, false, state, &self.engine, &self.tasks);
                    true
                } else {
                    false
                }
            }
            SemanticAction::SetValue(text) => {
                let read_only = node
                    .semantics
                    .as_deref()
                    .and_then(|s| s.read_only.as_ref())
                    .map(|prop| prop.read(state))
                    .transpose()?
                    .unwrap_or(false);
                if !read_only
                    && let Some(input) = node.handlers.as_deref().and_then(|h| h.text_input)
                {
                    state.update_in_place(input.state, |editor| {
                        editor.cancel_preedit();
                        editor.select_all();
                        editor.commit(text.as_str());
                    })?;
                    true
                } else {
                    false
                }
            }
            _ => false,
        };
        instance.apply_focus_request(request, state, &self.engine, &self.tasks);
        Ok(handled)
    }
}
