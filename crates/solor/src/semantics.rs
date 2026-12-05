//! Platform-independent semantic tree, state properties, and accessible actions.
use std::{
    collections::{HashMap, HashSet},
    num::NonZeroU64,
    sync::atomic::{AtomicU64, Ordering},
};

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

/// Identifies a semantic target without retaining its mounted element.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SemanticHandle(NonZeroU64);

impl SemanticHandle {
    /// Creates an independent handle for semantic relation properties.
    pub fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = NEXT
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
            .expect("semantic handle IDs exhausted");
        Self(NonZeroU64::new(id).expect("semantic handle IDs start at one"))
    }
}

impl Default for SemanticHandle {
    fn default() -> Self {
        Self::new()
    }
}

/// Primary layout or control axis exposed to assistive technology.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Orientation {
    /// Oriented along the horizontal axis.
    Horizontal,
    /// Oriented along the vertical axis.
    Vertical,
}

/// Politeness policy for dynamic status announcements.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LiveRegion {
    /// Changes are not announced automatically.
    #[default]
    Off,
    /// Changes are announced when the user is idle.
    Polite,
    /// Changes interrupt current speech immediately.
    Assertive,
}

/// Semantic role of a node in the accessible control tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Role {
    /// Root view container.
    Window,
    /// Top-level application landmark container.
    Application,
    /// Generic grouping container.
    Group,
    /// Landmark or named section container.
    Region,
    /// Section heading.
    Heading,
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
    /// Masked password input whose content is redacted from semantic snapshots.
    PasswordInput,
    /// Continuous or stepped range slider.
    Slider,
    /// Numeric or discrete spin button.
    SpinButton,
    /// Progress indicator.
    ProgressBar,
    /// List container.
    List,
    /// Item inside a list container.
    ListItem,
    /// Selection list container.
    ListBox,
    /// Selectable option inside a list box.
    ListBoxOption,
    /// Container of selectable tabs.
    TabList,
    /// Selectable tab trigger.
    Tab,
    /// Content panel controlled by a tab.
    TabPanel,
    /// Structured data table.
    Table,
    /// Row inside a table.
    Row,
    /// Cell inside a table row.
    Cell,
    /// Header cell for a table column.
    ColumnHeader,
    /// Toolbar container.
    Toolbar,
    /// Status line or non-interruptive live region.
    Status,
    /// High-priority alert message.
    Alert,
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
    /// Application-supplied identifier for testing or automation.
    pub automation_id: Option<SharedString>,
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
    /// Placeholder text shown when an input is empty.
    pub placeholder: Option<SharedString>,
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
    /// Control orientation, if applicable.
    pub orientation: Option<Orientation>,
    /// Heading or hierarchy level, if applicable.
    pub level: Option<usize>,
    /// 1-based position within a set or list, if applicable.
    pub position_in_set: Option<usize>,
    /// Total number of items in the containing set or list, if applicable.
    pub size_of_set: Option<usize>,
    /// 0-based or 1-based row index inside a table, if supplied.
    pub row_index: Option<usize>,
    /// 0-based or 1-based column index inside a table, if supplied.
    pub column_index: Option<usize>,
    /// Total row count of a table, if supplied.
    pub row_count: Option<usize>,
    /// Total column count of a table, if supplied.
    pub column_count: Option<usize>,
    /// Live-region announcement policy.
    pub live: LiveRegion,
    /// Whether this node presents a modal surface.
    pub modal: bool,
    /// Whether sensitive content was redacted because this node is or lies under a `PasswordInput`.
    pub redacted: bool,
    /// Target node providing this element's label, if live in the tree.
    pub labelled_by: Option<NodeId>,
    /// Target node providing this element's description, if live in the tree.
    pub described_by: Option<NodeId>,
    /// Target node controlled by this element, if live in the tree.
    pub controls: Option<NodeId>,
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
    /// Monotonically increasing semantic generation counter for this view.
    pub generation: u64,
    /// Identifier of the root semantic node.
    pub root: NodeId,
    /// All live semantic nodes indexed by identifier.
    pub nodes: HashMap<NodeId, SemanticNode>,
    /// Currently focused semantic node (including active-descendant overrides), if any.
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
    /// Snapshot generation produced by this update.
    pub generation: u64,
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
    pub(crate) handle: Option<SemanticHandle>,
    pub(crate) labelled_by: Option<SemanticHandle>,
    pub(crate) described_by: Option<SemanticHandle>,
    pub(crate) controls: Option<SemanticHandle>,
    pub(crate) automation_id: Option<Property<SharedString>>,
    pub(crate) role: Option<Role>,
    pub(crate) label: Option<Property<SharedString>>,
    pub(crate) description: Option<Property<SharedString>>,
    pub(crate) placeholder: Option<Property<SharedString>>,
    pub(crate) value: Option<Property<SharedString>>,
    pub(crate) numeric_value: Option<Property<f64>>,
    pub(crate) min_value: Option<Property<f64>>,
    pub(crate) max_value: Option<Property<f64>>,
    pub(crate) step_value: Option<Property<f64>>,
    pub(crate) checked: Option<Property<Checked>>,
    pub(crate) selected: Option<Property<bool>>,
    pub(crate) expanded: Option<Property<bool>>,
    pub(crate) read_only: Option<Property<bool>>,
    pub(crate) orientation: Option<Property<Orientation>>,
    pub(crate) level: Option<Property<usize>>,
    pub(crate) position_in_set: Option<Property<usize>>,
    pub(crate) size_of_set: Option<Property<usize>>,
    pub(crate) row_index: Option<Property<usize>>,
    pub(crate) column_index: Option<Property<usize>>,
    pub(crate) row_count: Option<Property<usize>>,
    pub(crate) column_count: Option<Property<usize>>,
    pub(crate) live: Option<Property<LiveRegion>>,
    pub(crate) modal: Option<Property<bool>>,
    pub(crate) active_descendant: Option<Property<bool>>,
    pub(crate) merge: bool,
    pub(crate) exclude: bool,
    pub(crate) actions: Vec<SemanticActionKind>,
    pub(crate) on_action: Option<SemanticActionHandler>,
}

impl NodeSemantics {
    fn has_declaration(&self) -> bool {
        self.handle.is_some()
            || self.labelled_by.is_some()
            || self.described_by.is_some()
            || self.controls.is_some()
            || self.automation_id.is_some()
            || self.role.is_some()
            || self.label.is_some()
            || self.description.is_some()
            || self.placeholder.is_some()
            || self.value.is_some()
            || self.numeric_value.is_some()
            || self.min_value.is_some()
            || self.max_value.is_some()
            || self.step_value.is_some()
            || self.checked.is_some()
            || self.selected.is_some()
            || self.expanded.is_some()
            || self.read_only.is_some()
            || self.orientation.is_some()
            || self.level.is_some()
            || self.position_in_set.is_some()
            || self.size_of_set.is_some()
            || self.row_index.is_some()
            || self.column_index.is_some()
            || self.row_count.is_some()
            || self.column_count.is_some()
            || self.live.is_some()
            || self.modal.is_some()
            || self.active_descendant.is_some()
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
        check(self.automation_id.as_ref(), state, &mut sources)?;
        check(self.label.as_ref(), state, &mut sources)?;
        check(self.description.as_ref(), state, &mut sources)?;
        check(self.placeholder.as_ref(), state, &mut sources)?;
        check(self.value.as_ref(), state, &mut sources)?;
        check(self.numeric_value.as_ref(), state, &mut sources)?;
        check(self.min_value.as_ref(), state, &mut sources)?;
        check(self.max_value.as_ref(), state, &mut sources)?;
        check(self.step_value.as_ref(), state, &mut sources)?;
        check(self.checked.as_ref(), state, &mut sources)?;
        check(self.selected.as_ref(), state, &mut sources)?;
        check(self.expanded.as_ref(), state, &mut sources)?;
        check(self.read_only.as_ref(), state, &mut sources)?;
        check(self.orientation.as_ref(), state, &mut sources)?;
        check(self.level.as_ref(), state, &mut sources)?;
        check(self.position_in_set.as_ref(), state, &mut sources)?;
        check(self.size_of_set.as_ref(), state, &mut sources)?;
        check(self.row_index.as_ref(), state, &mut sources)?;
        check(self.column_index.as_ref(), state, &mut sources)?;
        check(self.row_count.as_ref(), state, &mut sources)?;
        check(self.column_count.as_ref(), state, &mut sources)?;
        check(self.live.as_ref(), state, &mut sources)?;
        check(self.modal.as_ref(), state, &mut sources)?;
        check(self.active_descendant.as_ref(), state, &mut sources)?;
        Ok(sources)
    }
}

pub(crate) struct SemanticTracker {
    pub(crate) enabled: bool,
    pub(crate) generation: u64,
    structure_dirty: bool,
    dirty_nodes: HashSet<NodeId>,
    focus_dirty: bool,
    last_snapshot: Option<SemanticTree>,
}

impl Default for SemanticTracker {
    fn default() -> Self {
        Self {
            enabled: true,
            generation: 0,
            structure_dirty: true,
            dirty_nodes: HashSet::new(),
            focus_dirty: false,
            last_snapshot: None,
        }
    }
}

impl SemanticTracker {
    pub(crate) fn set_enabled(&mut self, enabled: bool) {
        if self.enabled == enabled {
            return;
        }
        self.enabled = enabled;
        self.dirty_nodes.clear();
        self.focus_dirty = false;
        if enabled {
            self.structure_dirty = true;
        } else {
            self.last_snapshot = None;
            self.structure_dirty = false;
        }
    }

    pub(crate) fn mark_structure_dirty(&mut self) {
        if self.enabled {
            self.structure_dirty = true;
        }
    }

    pub(crate) fn mark_focus_dirty(&mut self) {
        if self.enabled && self.last_snapshot.is_some() {
            self.focus_dirty = true;
        }
    }

    pub(crate) fn mark_node_dirty(&mut self, id: NodeId) {
        if self.enabled && self.last_snapshot.is_some() {
            self.dirty_nodes.insert(id);
        }
    }

    pub(crate) fn is_clean(&self) -> bool {
        !self.enabled
            || (self.last_snapshot.is_some()
                && !self.structure_dirty
                && self.dirty_nodes.is_empty()
                && !self.focus_dirty)
    }
}

impl<E: Element> Node<E> {
    fn semantics_mut(&mut self) -> &mut NodeSemantics {
        self.semantics.get_or_insert_with(Default::default)
    }

    /// Assigns an application-defined identifier for semantic lookup and automation.
    pub fn automation_id(mut self, id: impl Into<Property<SharedString>>) -> Self {
        self.semantics_mut().automation_id = Some(id.into());
        self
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

    /// Assigns placeholder text exposed when an input is empty.
    pub fn placeholder(mut self, placeholder: impl Into<Property<SharedString>>) -> Self {
        self.semantics_mut().placeholder = Some(placeholder.into());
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

    /// Assigns the orientation of a slider, tab list, toolbar, or separator.
    pub fn orientation(mut self, orientation: impl Into<Property<Orientation>>) -> Self {
        self.semantics_mut().orientation = Some(orientation.into());
        self
    }

    /// Assigns the 1-based heading or tree item level.
    pub fn level(mut self, level: impl Into<Property<usize>>) -> Self {
        self.semantics_mut().level = Some(level.into());
        self
    }

    /// Assigns the 1-based position of this item in a set.
    pub fn position_in_set(mut self, position: impl Into<Property<usize>>) -> Self {
        self.semantics_mut().position_in_set = Some(position.into());
        self
    }

    /// Assigns the total item count of the enclosing set.
    pub fn size_of_set(mut self, size: impl Into<Property<usize>>) -> Self {
        self.semantics_mut().size_of_set = Some(size.into());
        self
    }

    /// Assigns the row index of a cell or row inside a table.
    pub fn row_index(mut self, index: impl Into<Property<usize>>) -> Self {
        self.semantics_mut().row_index = Some(index.into());
        self
    }

    /// Assigns the column index of a cell inside a table.
    pub fn column_index(mut self, index: impl Into<Property<usize>>) -> Self {
        self.semantics_mut().column_index = Some(index.into());
        self
    }

    /// Assigns the total row count of a table.
    pub fn row_count(mut self, count: impl Into<Property<usize>>) -> Self {
        self.semantics_mut().row_count = Some(count.into());
        self
    }

    /// Assigns the total column count of a table.
    pub fn column_count(mut self, count: impl Into<Property<usize>>) -> Self {
        self.semantics_mut().column_count = Some(count.into());
        self
    }

    /// Assigns the live-region announcement policy for this element.
    pub fn live(mut self, region: impl Into<Property<LiveRegion>>) -> Self {
        self.semantics_mut().live = Some(region.into());
        self
    }

    /// Marks whether this element acts as a modal container.
    pub fn modal(mut self, modal: impl Into<Property<bool>>) -> Self {
        self.semantics_mut().modal = Some(modal.into());
        self
    }

    /// Reports this element as the active semantic descendant while a strict ancestor holds focus.
    pub fn active_descendant(mut self, active: impl Into<Property<bool>>) -> Self {
        self.semantics_mut().active_descendant = Some(active.into());
        self
    }

    /// Associates a [`SemanticHandle`] with this element for cross-node relations.
    pub fn track_semantics(mut self, handle: SemanticHandle) -> Self {
        self.semantics_mut().handle = Some(handle);
        self
    }

    /// References another element in the same view as this element's label.
    pub fn labelled_by(mut self, handle: SemanticHandle) -> Self {
        self.semantics_mut().labelled_by = Some(handle);
        self
    }

    /// References another element in the same view as this element's description.
    pub fn described_by(mut self, handle: SemanticHandle) -> Self {
        self.semantics_mut().described_by = Some(handle);
        self
    }

    /// References another element in the same view controlled by this element.
    pub fn controls(mut self, handle: SemanticHandle) -> Self {
        self.semantics_mut().controls = Some(handle);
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
        if self
            .bodies
            .get(&id)
            .and_then(|body| body.semantics.as_deref())
            .is_some_and(|sem| sem.active_descendant.is_some())
        {
            self.semantic_state.mark_focus_dirty();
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

    fn has_secret_ancestor(&self, mut id: NodeId) -> bool {
        while let Ok(Some(parent)) = self.scene.parent(id) {
            if self
                .bodies
                .get(&parent)
                .and_then(|body| body.semantics.as_deref())
                .is_some_and(|sem| sem.role == Some(Role::PasswordInput))
            {
                return true;
            }
            id = parent;
        }
        false
    }

    fn resolved_semantic_focus(
        &self,
        nodes: &HashMap<NodeId, SemanticNode>,
        state: &Runtime<()>,
    ) -> Result<Option<NodeId>> {
        let Some(focused) = self.effective_focus() else {
            return Ok(None);
        };
        let mut base = None;
        let mut current = Some(focused);
        while let Some(id) = current {
            if nodes.contains_key(&id) {
                base = Some(id);
                break;
            }
            current = self.scene.parent(id).ok().flatten();
        }
        let mut active_descendant = None;
        let mut stack: Vec<NodeId> = self.scene.children(focused)?.rev().collect();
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
            if nodes.contains_key(&id)
                && let Some(prop) = sem.and_then(|s| s.active_descendant.as_ref())
                && prop.read(state)?
            {
                active_descendant = Some(id);
            }
            if !sem.is_some_and(|s| s.merge) {
                stack.extend(self.scene.children(id)?.rev());
            }
        }
        Ok(active_descendant.or(base))
    }

    fn resolve_semantic_node(
        &self,
        id: NodeId,
        children: Vec<NodeId>,
        bounds: Option<SurfaceRect>,
        secret_parent: bool,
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
        let redacted = secret_parent || role == Role::PasswordInput;

        let automation_id = sem
            .and_then(|s| s.automation_id.as_ref())
            .map(|prop| prop.read(state))
            .transpose()?;

        let mut label = if secret_parent {
            None
        } else {
            sem.and_then(|s| s.label.as_ref())
                .map(|prop| prop.read(state))
                .transpose()?
        };
        if !secret_parent && label.is_none() {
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
        let placeholder = sem
            .and_then(|s| s.placeholder.as_ref())
            .map(|prop| prop.read(state))
            .transpose()?;

        let mut value = if redacted {
            None
        } else {
            sem.and_then(|s| s.value.as_ref())
                .map(|prop| prop.read(state))
                .transpose()?
        };
        if !redacted
            && value.is_none()
            && let Some(input) = handlers.and_then(|h| h.text_input)
        {
            value = Some(SharedString::from(
                state.read(input.state)?.text().to_owned(),
            ));
        }

        let numeric_value = if redacted {
            None
        } else {
            sem.and_then(|s| s.numeric_value.as_ref())
                .map(|prop| prop.read(state))
                .transpose()?
        };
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
        let orientation = sem
            .and_then(|s| s.orientation.as_ref())
            .map(|prop| prop.read(state))
            .transpose()?;
        let level = sem
            .and_then(|s| s.level.as_ref())
            .map(|prop| prop.read(state))
            .transpose()?;
        let position_in_set = sem
            .and_then(|s| s.position_in_set.as_ref())
            .map(|prop| prop.read(state))
            .transpose()?;
        let size_of_set = sem
            .and_then(|s| s.size_of_set.as_ref())
            .map(|prop| prop.read(state))
            .transpose()?;
        let row_index = sem
            .and_then(|s| s.row_index.as_ref())
            .map(|prop| prop.read(state))
            .transpose()?;
        let column_index = sem
            .and_then(|s| s.column_index.as_ref())
            .map(|prop| prop.read(state))
            .transpose()?;
        let row_count = sem
            .and_then(|s| s.row_count.as_ref())
            .map(|prop| prop.read(state))
            .transpose()?;
        let column_count = sem
            .and_then(|s| s.column_count.as_ref())
            .map(|prop| prop.read(state))
            .transpose()?;
        let live = sem
            .and_then(|s| s.live.as_ref())
            .map(|prop| prop.read(state))
            .transpose()?
            .unwrap_or_default();
        let modal = sem
            .and_then(|s| s.modal.as_ref())
            .map(|prop| prop.read(state))
            .transpose()?
            .unwrap_or(false);

        let labelled_by = sem
            .and_then(|s| s.labelled_by)
            .and_then(|handle| self.semantic_targets.get(&handle).copied());
        let described_by = sem
            .and_then(|s| s.described_by)
            .and_then(|handle| self.semantic_targets.get(&handle).copied());
        let controls = sem
            .and_then(|s| s.controls)
            .and_then(|handle| self.semantic_targets.get(&handle).copied());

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
            if self.has_scrollable_ancestor(id)
                && !actions.contains(&SemanticActionKind::ScrollIntoView)
            {
                actions.push(SemanticActionKind::ScrollIntoView);
            }
        }

        Ok(SemanticNode {
            id,
            automation_id,
            role,
            children,
            bounds: bounds.filter(finite_rect),
            label,
            description,
            placeholder,
            value,
            numeric_value,
            min_value,
            max_value,
            step_value,
            checked,
            selected,
            expanded,
            orientation,
            level,
            position_in_set,
            size_of_set,
            row_index,
            column_index,
            row_count,
            column_count,
            live,
            modal,
            redacted,
            labelled_by,
            described_by,
            controls,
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
            if sem.is_some_and(|s| s.exclude || s.role == Some(Role::PasswordInput)) {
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
        scope: SemanticCollectScope,
        cx: &mut SemanticCollectContext<'_>,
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

        let (bounds, child_origin) = if scope.layout_ready {
            if let Some(geometry) = self.scene.geometry(id) {
                let origin = Origin {
                    x: scope.parent_origin.x + geometry.origin.x,
                    y: scope.parent_origin.y + geometry.origin.y,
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
                (None, scope.parent_origin)
            }
        } else {
            (None, scope.parent_origin)
        };

        let sem = body.semantics.as_deref();
        let merge = sem.is_some_and(|s| s.merge);
        let child_scope = SemanticCollectScope {
            parent_origin: child_origin,
            layout_ready: scope.layout_ready,
            secret_parent: scope.secret_parent
                || sem.is_some_and(|s| s.role == Some(Role::PasswordInput)),
        };
        let stop_descent = merge || (is_root && (!body.visible || body.inert));
        let include = self.is_semantic_node(id);

        if include {
            let mut semantic_children = Vec::new();
            if !stop_descent {
                for child in self.scene.children(id)? {
                    self.collect_semantic_subtree(child, child_scope, cx, &mut semantic_children)?;
                }
            }
            let node = self.resolve_semantic_node(
                id,
                semantic_children,
                bounds,
                scope.secret_parent,
                cx.state,
            )?;
            cx.nodes.insert(id, node);
            out_children.push(id);
        } else if !stop_descent {
            for child in self.scene.children(id)? {
                self.collect_semantic_subtree(child, child_scope, cx, out_children)?;
            }
        }
        Ok(())
    }

    pub(crate) fn build_semantic_tree(&self, state: &Runtime<()>) -> Result<SemanticTree> {
        let root = self.scene.root();
        let mut nodes = HashMap::new();
        let mut root_ids = Vec::new();
        let mut cx = SemanticCollectContext {
            state,
            nodes: &mut nodes,
        };
        let scope = SemanticCollectScope {
            parent_origin: Origin::default(),
            layout_ready: !self.scene.is_pending(),
            secret_parent: false,
        };
        self.collect_semantic_subtree(root, scope, &mut cx, &mut root_ids)?;
        let focused = self.resolved_semantic_focus(&nodes, state)?;
        let mut tree = SemanticTree {
            generation: self.semantic_state.generation,
            root,
            nodes,
            focused,
        };
        repair_tree(&mut tree);
        Ok(tree)
    }
}

#[derive(Clone, Copy)]
struct SemanticCollectScope {
    parent_origin: Origin,
    layout_ready: bool,
    secret_parent: bool,
}

struct SemanticCollectContext<'a> {
    state: &'a Runtime<()>,
    nodes: &'a mut HashMap<NodeId, SemanticNode>,
}

fn finite_rect(rect: &SurfaceRect) -> bool {
    rect.origin.x.get().is_finite()
        && rect.origin.y.get().is_finite()
        && rect.size.width.get().is_finite()
        && rect.size.height.get().is_finite()
}

fn repair_tree(tree: &mut SemanticTree) {
    let live_ids: HashSet<NodeId> = tree.nodes.keys().copied().collect();
    if tree.focused.is_some_and(|id| !live_ids.contains(&id)) {
        tree.focused = None;
    }
    for (&id, node) in &mut tree.nodes {
        let mut seen = HashSet::with_capacity(node.children.len());
        node.children
            .retain(|&child| child != id && live_ids.contains(&child) && seen.insert(child));
        node.labelled_by = node.labelled_by.filter(|target| live_ids.contains(target));
        node.described_by = node.described_by.filter(|target| live_ids.contains(target));
        node.controls = node.controls.filter(|target| live_ids.contains(target));
        node.bounds = node.bounds.filter(finite_rect);
    }
}

impl Ui {
    /// Enables or disables semantic tracking and incremental updates for `view`.
    /// Disabling releases retained snapshot memory until re-enabled.
    pub fn set_semantics_enabled(&mut self, view: ViewId, enabled: bool) -> Result<()> {
        let instance = self
            .instances
            .get_mut(&view)
            .ok_or(TreeError::InvalidNode(view.0))?;
        instance.semantic_state.set_enabled(enabled);
        Ok(())
    }

    /// Returns whether semantic tracking is enabled for `view`.
    pub fn is_semantics_enabled(&self, view: ViewId) -> Result<bool> {
        Ok(self.instance(view)?.semantic_state.enabled)
    }

    /// Builds a snapshot of the view's semantic control tree.
    pub fn semantic_tree(&self, view: ViewId) -> Result<SemanticTree> {
        let instance = self.instance(view)?;
        let state = self.state.try_borrow()?;
        instance.build_semantic_tree(&state)
    }

    /// Returns incremental semantic node updates since the previous call for this view.
    /// Returns `Ok(None)` when disabled or when neither properties, structure, nor focus changed.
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
                let secret_parent = instance.has_secret_ancestor(id);
                let mut new_node = instance.resolve_semantic_node(
                    id,
                    existing.children.clone(),
                    existing.bounds,
                    secret_parent,
                    state,
                )?;
                new_node.labelled_by = new_node
                    .labelled_by
                    .filter(|target| snapshot.nodes.contains_key(target));
                new_node.described_by = new_node
                    .described_by
                    .filter(|target| snapshot.nodes.contains_key(target));
                new_node.controls = new_node
                    .controls
                    .filter(|target| snapshot.nodes.contains_key(target));
                if &new_node != existing {
                    updated.push(new_node.clone());
                    snapshot.nodes.insert(id, new_node);
                }
            }
            let next_focused = if focus_dirty {
                instance
                    .resolved_semantic_focus(&snapshot.nodes, state)?
                    .filter(|id| snapshot.nodes.contains_key(id))
            } else {
                snapshot.focused
            };
            let focus_changed = next_focused != snapshot.focused;
            snapshot.focused = next_focused;
            let root = snapshot.root;
            if updated.is_empty() && !focus_changed {
                instance.semantic_state.last_snapshot = Some(snapshot);
                return Ok(None);
            }
            instance.semantic_state.generation += 1;
            let generation = instance.semantic_state.generation;
            snapshot.generation = generation;
            instance.semantic_state.last_snapshot = Some(snapshot);
            return Ok(Some(SemanticUpdate {
                generation,
                root,
                updated,
                removed: Vec::new(),
                focused: next_focused,
            }));
        }

        let mut next = instance.build_semantic_tree(state)?;
        let prev = instance.semantic_state.last_snapshot.take();
        instance.semantic_state.structure_dirty = false;
        instance.semantic_state.dirty_nodes.clear();
        instance.semantic_state.focus_dirty = false;

        let (updated, removed, focus_changed) = match prev {
            None => (next.nodes.values().cloned().collect(), Vec::new(), true),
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
                    next.generation = prev.generation;
                    instance.semantic_state.last_snapshot = Some(next);
                    return Ok(None);
                }
                (updated, removed, focus_changed)
            }
        };
        let _ = focus_changed;
        instance.semantic_state.generation += 1;
        let generation = instance.semantic_state.generation;
        next.generation = generation;
        let root = next.root;
        let focused = next.focused;
        instance.semantic_state.last_snapshot = Some(next);
        Ok(Some(SemanticUpdate {
            generation,
            root,
            updated,
            removed,
            focused,
        }))
    }

    /// Dispatches a semantic action against a specific snapshot `generation`.
    /// Rejects stale generations, pending bindings, pending layout, disabled nodes, and
    /// unsupported actions.
    pub fn dispatch_semantic_action_for_generation(
        &mut self,
        view: ViewId,
        generation: u64,
        target: NodeId,
        action: SemanticAction,
    ) -> Result<bool> {
        anyhow::ensure!(
            !self.has_pending_bindings(),
            "view has pending state updates"
        );
        let instance = self.instance(view)?;
        anyhow::ensure!(!instance.scene.is_pending(), "view layout is pending");
        anyhow::ensure!(
            instance.semantic_state.enabled,
            "semantics are disabled for this view"
        );
        let snapshot = instance
            .semantic_state
            .last_snapshot
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("semantic snapshot is not ready"))?;
        anyhow::ensure!(
            snapshot.generation == generation,
            "stale semantic generation {generation} (current {})",
            snapshot.generation
        );
        let node = snapshot
            .get(target)
            .ok_or_else(|| anyhow::anyhow!("semantic node is no longer present"))?;
        anyhow::ensure!(!node.disabled, "semantic node is disabled");
        anyhow::ensure!(
            action.kind() != SemanticActionKind::SetValue || !node.read_only,
            "semantic node is read-only"
        );
        anyhow::ensure!(
            node.actions.contains(&action.kind()),
            "semantic node does not support {:?}",
            action.kind()
        );
        self.dispatch_semantic_action(view, target, action)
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
            SemanticAction::ScrollIntoView => instance.scroll_into_view(target, state)?,
            _ => false,
        };
        instance.apply_focus_request(request, state, &self.engine, &self.tasks);
        Ok(handled)
    }
}
