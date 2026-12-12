//! Platform-independent semantic tree, state properties, and accessible actions.
use std::{
    collections::{HashMap, HashSet},
    num::NonZeroU64,
    sync::atomic::{AtomicU64, Ordering},
};

use anyhow::Result;

use crate::{
    ContentClip, Context, Element, Instance, Node, NodeId, SharedString, Signal, Ui, ViewId,
    layout::{Origin, Query, Size},
    platform::SurfaceRect,
    pointer::ScrollAxes,
    state::{Runtime, SignalId},
    style::Property,
    styled_body::{ContentInsets, StyledBody},
    text::{Text, TextSelection, TextSelectionBounds},
    tree::TreeError,
    uniform_list::RowLayout,
};

/// Identifies a node in a view's semantic control tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SemanticNodeId {
    /// A semantic node backed by a mounted element in the scene tree.
    Element(NodeId),
    /// A synthetic semantic child owned by a mounted element.
    Synthetic {
        /// Mounted element that emitted this synthetic child.
        owner: NodeId,
        /// Owner-scoped key distinguishing synthetic siblings under the same owner.
        key: u64,
    },
}

impl SemanticNodeId {
    /// Constructs a semantic identifier for a synthetic child owned by `owner`.
    pub fn synthetic(owner: NodeId, key: u64) -> Self {
        Self::Synthetic { owner, key }
    }

    /// Returns the mounted element backing or owning this semantic node.
    pub fn owner(self) -> NodeId {
        match self {
            Self::Element(id) | Self::Synthetic { owner: id, .. } => id,
        }
    }

    /// Returns the mounted element identifier when this node is element-backed.
    pub fn element(self) -> Option<NodeId> {
        match self {
            Self::Element(id) => Some(id),
            Self::Synthetic { .. } => None,
        }
    }

    /// Returns the owner-scoped key when this node is synthetic.
    pub fn synthetic_key(self) -> Option<u64> {
        match self {
            Self::Element(_) => None,
            Self::Synthetic { key, .. } => Some(key),
        }
    }
}

impl From<NodeId> for SemanticNodeId {
    fn from(id: NodeId) -> Self {
        Self::Element(id)
    }
}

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
    /// Hierarchical tree container.
    Tree,
    /// Item inside a tree container.
    TreeItem,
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
    /// Contextual hover or focus hint popup.
    Tooltip,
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
    /// Formatted line or inline run of editable text with character/word metrics.
    TextRun,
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
    /// Replace the active selection in an editable text control.
    SetTextSelection,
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
    /// Replace the active selection in an editable text control.
    SetTextSelection(TextSelection),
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
            Self::SetTextSelection(_) => SemanticActionKind::SetTextSelection,
            Self::ScrollIntoView => SemanticActionKind::ScrollIntoView,
        }
    }
}

/// Per-character and word boundary layout metrics for a [`Role::TextRun`] node.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextRun {
    /// UTF-8 byte length of each grapheme cluster in the run's `value`.
    pub character_lengths: Vec<u32>,
    /// Leading horizontal coordinate of each grapheme cluster in run-local logical pixels.
    pub character_positions: Vec<f32>,
    /// Horizontal advance width of each grapheme cluster in logical pixels.
    pub character_widths: Vec<f32>,
    /// Grapheme cluster count of each word segment in the run's `value`.
    pub word_lengths: Vec<u32>,
}

/// Builder description for a synthetic child emitted during semantic tree collection.
#[derive(Clone, Debug)]
pub struct SyntheticNode {
    key: u64,
    role: Role,
    automation_id: Option<SharedString>,
    bounds: Option<SurfaceRect>,
    label: Option<SharedString>,
    description: Option<SharedString>,
    value: Option<SharedString>,
    numeric_value: Option<f64>,
    min_value: Option<f64>,
    max_value: Option<f64>,
    step_value: Option<f64>,
    checked: Option<Checked>,
    selected: Option<bool>,
    expanded: Option<bool>,
    orientation: Option<Orientation>,
    level: Option<usize>,
    position_in_set: Option<usize>,
    size_of_set: Option<usize>,
    row_index: Option<usize>,
    column_index: Option<usize>,
    row_count: Option<usize>,
    column_count: Option<usize>,
    live: LiveRegion,
    text_run: Option<TextRun>,
    disabled: bool,
    read_only: bool,
    focusable: bool,
    active_descendant: bool,
    actions: Vec<SemanticActionKind>,
}

impl SyntheticNode {
    /// Creates a synthetic child node with an owner-scoped `key` and `role`.
    pub fn new(key: u64, role: Role) -> Self {
        Self {
            key,
            role,
            automation_id: None,
            bounds: None,
            label: None,
            description: None,
            value: None,
            numeric_value: None,
            min_value: None,
            max_value: None,
            step_value: None,
            checked: None,
            selected: None,
            expanded: None,
            orientation: None,
            level: None,
            position_in_set: None,
            size_of_set: None,
            row_index: None,
            column_index: None,
            row_count: None,
            column_count: None,
            live: LiveRegion::Off,
            text_run: None,
            disabled: false,
            read_only: false,
            focusable: false,
            active_descendant: false,
            actions: Vec::new(),
        }
    }

    /// Assigns an automation identifier.
    pub fn automation_id(mut self, id: impl Into<SharedString>) -> Self {
        self.automation_id = Some(id.into());
        self
    }

    /// Assigns the view-local bounding rectangle for this synthetic node.
    pub fn bounds(mut self, bounds: SurfaceRect) -> Self {
        self.bounds = Some(bounds);
        self
    }

    /// Assigns the accessible label.
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Assigns a supplemental description.
    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Assigns the textual value.
    pub fn value(mut self, value: impl Into<SharedString>) -> Self {
        self.value = Some(value.into());
        self
    }

    /// Assigns the current numeric value.
    pub fn numeric_value(mut self, value: f64) -> Self {
        self.numeric_value = Some(value);
        self
    }

    /// Assigns the minimum and maximum numeric bounds.
    pub fn value_range(mut self, min: f64, max: f64) -> Self {
        self.min_value = Some(min);
        self.max_value = Some(max);
        self
    }

    /// Assigns the step increment for a range control.
    pub fn value_step(mut self, step: f64) -> Self {
        self.step_value = Some(step);
        self
    }

    /// Assigns the checkable state.
    pub fn checked(mut self, checked: impl Into<Checked>) -> Self {
        self.checked = Some(checked.into());
        self
    }

    /// Assigns the selection state.
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = Some(selected);
        self
    }

    /// Assigns the expansion state.
    pub fn expanded(mut self, expanded: bool) -> Self {
        self.expanded = Some(expanded);
        self
    }

    /// Assigns the control orientation.
    pub fn orientation(mut self, orientation: Orientation) -> Self {
        self.orientation = Some(orientation);
        self
    }

    /// Assigns the hierarchy level.
    pub fn level(mut self, level: usize) -> Self {
        self.level = Some(level);
        self
    }

    /// Assigns the 1-based position in a set.
    pub fn position_in_set(mut self, position: usize) -> Self {
        self.position_in_set = Some(position);
        self
    }

    /// Assigns the total item count of the enclosing set.
    pub fn size_of_set(mut self, size: usize) -> Self {
        self.size_of_set = Some(size);
        self
    }

    /// Assigns the table row and column indices.
    pub fn table_position(mut self, row: usize, column: usize) -> Self {
        self.row_index = Some(row);
        self.column_index = Some(column);
        self
    }

    /// Assigns the table row and column counts.
    pub fn table_size(mut self, rows: usize, columns: usize) -> Self {
        self.row_count = Some(rows);
        self.column_count = Some(columns);
        self
    }

    /// Assigns the live-region announcement policy.
    pub fn live(mut self, region: LiveRegion) -> Self {
        self.live = region;
        self
    }

    /// Attaches inline character and word layout metrics for a `Role::TextRun` node.
    pub fn text_run(mut self, run: TextRun) -> Self {
        self.text_run = Some(run);
        self
    }

    /// Marks whether this synthetic node is disabled.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Marks whether this synthetic node is read-only.
    pub fn read_only(mut self, read_only: bool) -> Self {
        self.read_only = read_only;
        self
    }

    /// Marks whether this synthetic node is focusable.
    pub fn focusable(mut self, focusable: bool) -> Self {
        self.focusable = focusable;
        self
    }

    /// Marks this synthetic child as the active semantic descendant while an ancestor is focused.
    pub fn active_descendant(mut self, active: bool) -> Self {
        self.active_descendant = active;
        self
    }

    /// Declares semantic action kinds accepted by this synthetic node.
    pub fn actions(mut self, actions: impl IntoIterator<Item = SemanticActionKind>) -> Self {
        for action in actions {
            if !self.actions.contains(&action) {
                self.actions.push(action);
            }
        }
        self
    }
}

pub(crate) type ElementSemanticHook =
    fn(&crate::layout::Scene, NodeId, &mut SemanticContext<'_>) -> Result<()>;

/// Context supplied to [`Element::semantics`](crate::Element::semantics) for enriching the
/// owner node or emitting synthetic child nodes.
pub struct SemanticContext<'a> {
    owner: NodeId,
    state: &'a Runtime<()>,
    bounds: Option<SurfaceRect>,
    content_origin: Origin,
    content_size: Option<Size>,
    layout_ready: bool,
    redacted: bool,
    disabled: bool,
    node: &'a mut SemanticNode,
    children: Vec<SyntheticNode>,
}

impl<'a> SemanticContext<'a> {
    /// Returns the mounted node identifier owning this custom element.
    pub fn owner(&self) -> NodeId {
        self.owner
    }

    /// Reads a reactive signal in the view's runtime.
    pub fn read<T: 'static>(&self, signal: Signal<T>) -> Result<&T> {
        Ok(self.state.read(signal)?)
    }

    /// Returns the owner element's view-local border bounds, if layout is ready.
    pub fn bounds(&self) -> Option<SurfaceRect> {
        self.bounds
    }

    /// Returns the view-local origin of the element's content box.
    pub fn content_origin(&self) -> Origin {
        self.content_origin
    }

    /// Returns the element's content-box extent, if layout is ready.
    pub fn content_size(&self) -> Option<Size> {
        self.content_size
    }

    /// Reports whether the view has completed layout for this snapshot.
    pub fn layout_ready(&self) -> bool {
        self.layout_ready
    }

    /// Reports whether sensitive values are redacted under a `PasswordInput`.
    pub fn is_redacted(&self) -> bool {
        self.redacted
    }

    /// Reports whether this element or an ancestor is disabled.
    pub fn is_disabled(&self) -> bool {
        self.disabled
    }

    /// Returns a mutable reference to the owner element's resolved semantic node.
    pub fn node_mut(&mut self) -> &mut SemanticNode {
        self.node
    }

    /// Appends a synthetic semantic child under the owner element.
    pub fn push_child(&mut self, child: SyntheticNode) {
        self.children.push(child);
    }

    pub(crate) fn set_content_insets(&mut self, insets: ContentInsets) {
        if let Some(bounds) = self.bounds {
            self.content_origin = Origin {
                x: bounds.origin.x + insets.origin.x,
                y: bounds.origin.y + insets.origin.y,
            };
            self.content_size = Some(insets.content_size(bounds.size));
        } else {
            self.content_origin = Origin::default();
            self.content_size = None;
        }
    }
}

/// Resolved snapshot of one node in a view's semantic tree.
#[derive(Clone, Debug, PartialEq)]
pub struct SemanticNode {
    /// Stable runtime identifier of this semantic node or synthetic child.
    pub id: SemanticNodeId,
    /// Application-supplied identifier for testing or automation.
    pub automation_id: Option<SharedString>,
    /// Resolved semantic role.
    pub role: Role,
    /// Ordered child semantic node identifiers.
    pub children: Vec<SemanticNodeId>,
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
    /// Active UTF-8 byte selection for editable text controls when not redacted.
    pub text_selection: Option<TextSelection>,
    /// Visible endpoints of the active selection or caret in view-local coordinates, if ready.
    pub text_selection_bounds: Option<TextSelectionBounds>,
    /// Character and word boundary layout metrics when `role` is [`Role::TextRun`].
    pub text_run: Option<TextRun>,
    /// Target node providing this element's label, if live in the tree.
    pub labelled_by: Option<SemanticNodeId>,
    /// Target node providing this element's description, if live in the tree.
    pub described_by: Option<SemanticNodeId>,
    /// Target node controlled by this element, if live in the tree.
    pub controls: Option<SemanticNodeId>,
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
    pub root: SemanticNodeId,
    /// All live semantic nodes indexed by identifier.
    pub nodes: HashMap<SemanticNodeId, SemanticNode>,
    /// Currently focused semantic node (including active-descendant overrides), if any.
    pub focused: Option<SemanticNodeId>,
}

impl SemanticTree {
    /// Returns the semantic node for `id` if present in the tree.
    pub fn get(&self, id: impl Into<SemanticNodeId>) -> Option<&SemanticNode> {
        self.nodes.get(&id.into())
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
    pub root: SemanticNodeId,
    /// Nodes added or modified since the previous snapshot.
    pub updated: Vec<SemanticNode>,
    /// Node identifiers removed from the semantic tree since the previous snapshot.
    pub removed: Vec<SemanticNodeId>,
    /// Currently focused semantic node, if any.
    pub focused: Option<SemanticNodeId>,
}

pub(crate) type SemanticActionHandler =
    Box<dyn Fn(&SemanticAction, &mut Context<'_>) -> Result<bool>>;
pub(crate) type SyntheticSemanticActionHandler =
    Box<dyn Fn(u64, &SemanticAction, &mut Context<'_>) -> Result<bool>>;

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
    pub(crate) on_synthetic_action: Option<SyntheticSemanticActionHandler>,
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
            || self.on_synthetic_action.is_some()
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
    active_synthetic_descendants: Vec<SemanticNodeId>,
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
            active_synthetic_descendants: Vec::new(),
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
            self.active_synthetic_descendants.clear();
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
    pub(crate) fn semantics_mut(&mut self) -> &mut NodeSemantics {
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
    /// Multiple calls run in registration order until one returns `Ok(true)`.
    pub fn on_semantic_action(
        mut self,
        handler: impl Fn(&SemanticAction, &mut Context<'_>) -> Result<bool> + 'static,
    ) -> Self {
        let slot = &mut self.semantics_mut().on_action;
        *slot = match slot.take() {
            Some(prev) => Some(Box::new(move |action, cx| {
                if prev(action, cx)? {
                    return Ok(true);
                }
                handler(action, cx)
            })),
            None => Some(Box::new(handler)),
        };
        self
    }

    /// Handles semantic actions dispatched to synthetic children owned by this element.
    /// Receives the synthetic child key, dispatched action, and runtime context.
    pub fn on_synthetic_semantic_action(
        mut self,
        handler: impl Fn(u64, &SemanticAction, &mut Context<'_>) -> Result<bool> + 'static,
    ) -> Self {
        self.semantics_mut().on_synthetic_action = Some(Box::new(handler));
        self
    }
}

impl Instance {
    pub(crate) fn mark_semantic_node_dirty(&mut self, id: NodeId) {
        if self
            .bodies
            .get(&id)
            .is_some_and(|body| body.semantic_hook.is_some())
        {
            self.semantic_state.mark_structure_dirty();
        }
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

    fn list_item_context(&self, id: NodeId) -> Option<ListItemContext> {
        let parent = self.scene.parent(id).ok()??;
        let row_layout = self.scene.body::<StyledBody<RowLayout>>(parent).ok()?;
        let child_idx = self.scene.children(parent).ok()?.position(|c| c == id)?;
        let parent_role = self
            .bodies
            .get(&parent)
            .and_then(|body| body.semantics.as_deref())
            .and_then(|sem| sem.role)
            .unwrap_or(Role::List);
        let default_role = match parent_role {
            Role::ListBox => Role::ListBoxOption,
            Role::Tree => Role::TreeItem,
            _ => Role::ListItem,
        };
        Some(ListItemContext {
            position_in_set: row_layout.content.range_start + child_idx + 1,
            size_of_set: row_layout.content.total_count,
            default_role,
        })
    }

    fn is_semantic_node(&self, id: NodeId) -> bool {
        if id == self.content_root {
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
            || body.semantic_hook.is_some()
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
            || self.scene.body::<StyledBody<RowLayout>>(id).is_ok()
            || self.list_item_context(id).is_some()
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
        nodes: &HashMap<SemanticNodeId, SemanticNode>,
        active_synthetic: &[SemanticNodeId],
        state: &Runtime<()>,
    ) -> Result<Option<SemanticNodeId>> {
        let Some(focused) = self.effective_focus() else {
            return Ok(None);
        };
        let mut base = None;
        let mut current = Some(focused);
        while let Some(id) = current {
            let sem_id = SemanticNodeId::Element(id);
            if nodes.contains_key(&sem_id) {
                base = Some(sem_id);
                break;
            }
            current = self.scene.parent(id).ok().flatten();
        }
        let mut active_descendant = None;
        let mut stack = vec![focused];
        while let Some(id) = stack.pop() {
            let Some(body) = self.bodies.get(&id) else {
                continue;
            };
            if !body.visible || body.inert {
                continue;
            }
            let sem = body.semantics.as_deref();
            if id != focused && sem.is_some_and(|s| s.exclude) {
                continue;
            }
            if id != focused
                && let element_id = SemanticNodeId::Element(id)
                && nodes.contains_key(&element_id)
                && let Some(prop) = sem.and_then(|s| s.active_descendant.as_ref())
                && prop.read(state)?
            {
                active_descendant = Some(element_id);
            }
            for &syn_id in active_synthetic {
                if syn_id.owner() == id && nodes.contains_key(&syn_id) {
                    active_descendant = Some(syn_id);
                }
            }
            if !sem.is_some_and(|s| s.merge) {
                stack.extend(self.scene.children(id)?.rev());
            }
        }
        Ok(active_descendant.or(base))
    }

    fn text_selection_bounds_for_input(
        &self,
        owner: NodeId,
        owner_origin: Origin,
        input_signal: Signal<crate::text::TextInputState>,
        state: &Runtime<()>,
    ) -> Result<Option<TextSelectionBounds>> {
        if self.scene.is_pending() {
            return Ok(None);
        }
        let mut stack = vec![(owner, owner_origin)];
        let mut found = None;
        while let Some((curr, curr_origin)) = stack.pop() {
            let Some(body) = self.bodies.get(&curr) else {
                continue;
            };
            if !body.visible || body.inert {
                continue;
            }
            if let Ok(styled_text) = self.scene.body::<StyledBody<Text>>(curr)
                && styled_text
                    .content
                    .input
                    .as_ref()
                    .is_some_and(|binding| binding.source == input_signal)
            {
                found = Some((curr, curr_origin, styled_text));
                break;
            }
            let mut child_origin = curr_origin;
            if body.scroll_axes != ScrollAxes::default()
                && let Some(geom) = self.scene.geometry(curr)
                && self.scene.children(curr)?.len() != 0
            {
                let limit = body.scroll_axes.limit(geom);
                if let Some(offset) = self.pointer.scroll_offsets.get(&curr) {
                    child_origin.x = child_origin.x - offset.x.min(limit.width);
                    child_origin.y = child_origin.y - offset.y.min(limit.height);
                }
            }
            for child in self.scene.children(curr)?.rev() {
                let origin = if let Some(geom) = self.scene.geometry(child) {
                    Origin {
                        x: child_origin.x + geom.origin.x,
                        y: child_origin.y + geom.origin.y,
                    }
                } else {
                    child_origin
                };
                stack.push((child, origin));
            }
        }
        let Some((text_id, text_origin, styled_text)) = found else {
            return Ok(None);
        };
        let Some(text_geom) = self.scene.geometry(text_id) else {
            return Ok(None);
        };
        let insets = styled_text.bounds.content_insets();
        let content_size = insets.content_size(text_geom.metrics.size);
        let content_origin = Origin {
            x: text_origin.x + insets.origin.x,
            y: text_origin.y + insets.origin.y,
        };
        let paragraph = styled_text
            .content
            .resolve(Query::Exact(content_size.width))?;
        let input_state = state.read(input_signal)?;
        let reveal_offset = input_state.reveal_offset();
        let selection = input_state.display_selection();
        let head = selection.map_or(reveal_offset, |s| s.head);
        let anchor = selection.map_or(reveal_offset, |s| s.anchor);
        let scroll =
            styled_text
                .content
                .scroll_for_caret(&paragraph, content_size.width, reveal_offset);
        let (draw_origin, draw_size, clip) = if let Some(scroll) = scroll {
            (
                Origin {
                    x: content_origin.x - scroll.offset,
                    y: content_origin.y,
                },
                Size {
                    width: content_size.width + scroll.offset,
                    height: content_size.height,
                },
                Some(ContentClip {
                    x: Some(content_origin.x..content_origin.x + content_size.width),
                    y: Some(content_origin.y..content_origin.y + content_size.height),
                    ..Default::default()
                }),
            )
        } else {
            (content_origin, content_size, None)
        };
        let caret_width = styled_text
            .content
            .input
            .as_ref()
            .map(|input| input.caret_width)
            .unwrap_or(crate::px(1.));
        let bounds_at = |byte| {
            paragraph
                .caret_bounds(byte, caret_width)
                .and_then(|bounds| bounds.clipped(draw_origin, draw_size, clip.as_ref()))
        };
        let head_bounds = bounds_at(head);
        let anchor_bounds = if anchor == head {
            head_bounds
        } else {
            bounds_at(anchor)
        };
        Ok(Some(TextSelectionBounds {
            anchor: anchor_bounds,
            head: head_bounds,
        }))
    }

    fn resolve_semantic_node(
        &self,
        id: NodeId,
        children: Vec<SemanticNodeId>,
        bounds: Option<SurfaceRect>,
        secret_parent: bool,
        state: &Runtime<()>,
    ) -> Result<SemanticNode> {
        let body = self.bodies.get(&id).ok_or(TreeError::InvalidNode(id))?;
        let sem = body.semantics.as_deref();
        let handlers = body.handlers.as_deref();
        let text_body = self.scene.body::<StyledBody<Text>>(id).ok();
        let row_layout = self.scene.body::<StyledBody<RowLayout>>(id).ok();
        let list_item = self.list_item_context(id);

        let role = sem.and_then(|s| s.role).unwrap_or_else(|| {
            if id == self.content_root {
                Role::Window
            } else if let Some(input) = handlers.and_then(|h| h.text_input.as_ref()) {
                match input.mode {
                    crate::text::TextInputMode::SingleLine => Role::TextInput,
                    crate::text::TextInputMode::Multiline => Role::TextArea,
                    crate::text::TextInputMode::Password => Role::PasswordInput,
                }
            } else if text_body.is_some() {
                Role::Label
            } else if row_layout.is_some() {
                Role::List
            } else if body.scroll_axes != ScrollAxes::default() {
                Role::ScrollView
            } else if handlers.is_some_and(|h| h.click.is_some()) {
                Role::Button
            } else if let Some(item) = list_item {
                item.default_role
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
            && let Some(input) = handlers.and_then(|h| h.text_input.as_ref())
        {
            value = Some(SharedString::from(
                state.read(input.state)?.text().to_owned(),
            ));
        }

        let (text_selection, text_selection_bounds) = if !redacted
            && let Some(input) = handlers.and_then(|h| h.text_input.as_ref())
        {
            let selection = Some(state.read(input.state)?.selection());
            let sel_bounds = if let Some(node_bounds) = bounds {
                self.text_selection_bounds_for_input(id, node_bounds.origin, input.state, state)?
            } else {
                None
            };
            (selection, sel_bounds)
        } else {
            (None, None)
        };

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
        let mut orientation = sem
            .and_then(|s| s.orientation.as_ref())
            .map(|prop| prop.read(state))
            .transpose()?;
        if orientation.is_none() && row_layout.is_some() {
            orientation = Some(Orientation::Vertical);
        }
        let level = sem
            .and_then(|s| s.level.as_ref())
            .map(|prop| prop.read(state))
            .transpose()?;
        let mut position_in_set = sem
            .and_then(|s| s.position_in_set.as_ref())
            .map(|prop| prop.read(state))
            .transpose()?;
        let mut size_of_set = sem
            .and_then(|s| s.size_of_set.as_ref())
            .map(|prop| prop.read(state))
            .transpose()?;
        if size_of_set.is_none()
            && let Some(list) = row_layout
        {
            size_of_set = Some(list.content.total_count);
        }
        if let Some(item) = list_item {
            position_in_set.get_or_insert(item.position_in_set);
            size_of_set.get_or_insert(item.size_of_set);
        }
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
            .and_then(|handle| self.semantic_targets.get(&handle).copied())
            .map(SemanticNodeId::Element);
        let described_by = sem
            .and_then(|s| s.described_by)
            .and_then(|handle| self.semantic_targets.get(&handle).copied())
            .map(SemanticNodeId::Element);
        let controls = sem
            .and_then(|s| s.controls)
            .and_then(|handle| self.semantic_targets.get(&handle).copied())
            .map(SemanticNodeId::Element);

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
            if handlers.is_some_and(|h| h.text_input.is_some()) {
                if !read_only && !actions.contains(&SemanticActionKind::SetValue) {
                    actions.push(SemanticActionKind::SetValue);
                }
                if !redacted && !actions.contains(&SemanticActionKind::SetTextSelection) {
                    actions.push(SemanticActionKind::SetTextSelection);
                }
            }
            if self.has_scrollable_ancestor(id)
                && !actions.contains(&SemanticActionKind::ScrollIntoView)
            {
                actions.push(SemanticActionKind::ScrollIntoView);
            }
        }

        Ok(SemanticNode {
            id: SemanticNodeId::Element(id),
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
            text_selection,
            text_selection_bounds,
            text_run: None,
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
        out_children: &mut Vec<SemanticNodeId>,
    ) -> Result<()> {
        let Some(body) = self.bodies.get(&id) else {
            return Ok(());
        };
        let is_root = id == self.content_root;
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
            collect_children: true,
        };
        let stop_descent = merge || (is_root && (!body.visible || body.inert));
        let include = self.is_semantic_node(id);

        if include {
            let mut semantic_children = Vec::new();
            if !stop_descent && scope.collect_children {
                for child in self.scene.children(id)? {
                    self.collect_semantic_subtree(
                        child,
                        SemanticCollectScope {
                            collect_children: true,
                            ..child_scope
                        },
                        cx,
                        &mut semantic_children,
                    )?;
                }
            }
            let mut node = self.resolve_semantic_node(
                id,
                semantic_children,
                bounds,
                scope.secret_parent,
                cx.state,
            )?;
            if !stop_descent
                && scope.collect_children
                && let Some(hook) = body.semantic_hook
            {
                let synthetic = {
                    let mut sem_cx = SemanticContext {
                        owner: id,
                        state: cx.state,
                        bounds: node.bounds,
                        content_origin: Origin::default(),
                        content_size: None,
                        layout_ready: scope.layout_ready,
                        redacted: node.redacted,
                        disabled: node.disabled,
                        node: &mut node,
                        children: Vec::new(),
                    };
                    hook(&self.scene, id, &mut sem_cx)?;
                    sem_cx.children
                };
                self.materialize_synthetic_children(
                    id,
                    body.visible && !body.inert,
                    &mut node,
                    synthetic,
                    cx,
                );
            }
            let sem_id = node.id;
            cx.nodes.insert(sem_id, node);
            out_children.push(sem_id);
        } else if !stop_descent {
            for child in self.scene.children(id)? {
                self.collect_semantic_subtree(child, child_scope, cx, out_children)?;
            }
        }
        Ok(())
    }

    fn materialize_synthetic_children(
        &self,
        owner: NodeId,
        owner_active: bool,
        node: &mut SemanticNode,
        synthetic: Vec<SyntheticNode>,
        cx: &mut SemanticCollectContext<'_>,
    ) {
        if synthetic.is_empty() {
            return;
        }
        let has_scrollable = self.has_scrollable_ancestor(owner);
        let mut seen_keys = HashSet::with_capacity(synthetic.len());
        for child in synthetic {
            if !seen_keys.insert(child.key) {
                continue;
            }
            let syn_id = SemanticNodeId::synthetic(owner, child.key);
            let syn_disabled = node.disabled || child.disabled;
            let syn_redacted = node.redacted || child.role == Role::PasswordInput;
            let mut actions = if syn_disabled || !owner_active {
                Vec::new()
            } else {
                child.actions
            };
            if !syn_disabled
                && owner_active
                && has_scrollable
                && !actions.contains(&SemanticActionKind::ScrollIntoView)
            {
                actions.push(SemanticActionKind::ScrollIntoView);
            }
            if child.active_descendant && !syn_disabled && owner_active {
                cx.active_synthetic.push(syn_id);
            }
            let syn_node = SemanticNode {
                id: syn_id,
                automation_id: child.automation_id,
                role: child.role,
                children: Vec::new(),
                bounds: child.bounds.filter(finite_rect),
                label: child.label,
                description: child.description,
                placeholder: None,
                value: if syn_redacted { None } else { child.value },
                numeric_value: if syn_redacted {
                    None
                } else {
                    child.numeric_value
                },
                min_value: child.min_value,
                max_value: child.max_value,
                step_value: child.step_value,
                checked: child.checked,
                selected: child.selected,
                expanded: child.expanded,
                orientation: child.orientation,
                level: child.level,
                position_in_set: child.position_in_set,
                size_of_set: child.size_of_set,
                row_index: child.row_index,
                column_index: child.column_index,
                row_count: child.row_count,
                column_count: child.column_count,
                live: child.live,
                modal: false,
                redacted: syn_redacted,
                text_selection: None,
                text_selection_bounds: None,
                text_run: if syn_redacted { None } else { child.text_run },
                labelled_by: None,
                described_by: None,
                controls: None,
                disabled: syn_disabled,
                read_only: child.read_only,
                focusable: !syn_disabled && child.focusable,
                actions,
            };
            node.children.push(syn_id);
            cx.nodes.insert(syn_id, syn_node);
        }
    }

    pub(crate) fn build_semantic_tree(
        &self,
        state: &Runtime<()>,
    ) -> Result<(SemanticTree, Vec<SemanticNodeId>)> {
        let root_node = self.content_root;
        let root = SemanticNodeId::Element(root_node);
        let mut nodes = HashMap::new();
        let mut root_ids = Vec::new();
        let mut active_synthetic = Vec::new();
        let layout_ready = !self.scene.is_pending();
        let mut cx = SemanticCollectContext {
            state,
            nodes: &mut nodes,
            active_synthetic: &mut active_synthetic,
        };
        let modal_index = self.active_overlays.iter().rposition(|ov| ov.modal);
        let scope = SemanticCollectScope {
            parent_origin: Origin::default(),
            layout_ready,
            secret_parent: false,
            collect_children: modal_index.is_none(),
        };
        self.collect_semantic_subtree(root_node, scope, &mut cx, &mut root_ids)?;
        let overlays = match modal_index {
            Some(idx) => &self.active_overlays[idx..],
            None => &self.active_overlays[..],
        };
        if !overlays.is_empty() {
            let mut overlay_children = Vec::new();
            for ov in overlays {
                let parent_origin = if layout_ready {
                    self.scene
                        .geometry(ov.slot_node)
                        .map(|g| g.origin)
                        .unwrap_or_default()
                } else {
                    Origin::default()
                };
                self.collect_semantic_subtree(
                    ov.content_node,
                    SemanticCollectScope {
                        parent_origin,
                        layout_ready,
                        secret_parent: false,
                        collect_children: true,
                    },
                    &mut cx,
                    &mut overlay_children,
                )?;
            }
            if let Some(root_semantic) = nodes.get_mut(&root) {
                root_semantic.children.extend(overlay_children);
            }
        }
        let focused = self.resolved_semantic_focus(&nodes, &active_synthetic, state)?;
        let mut tree = SemanticTree {
            generation: self.semantic_state.generation,
            root,
            nodes,
            focused,
        };
        repair_tree(&mut tree);
        Ok((tree, active_synthetic))
    }
}

#[derive(Clone, Copy)]
struct ListItemContext {
    position_in_set: usize,
    size_of_set: usize,
    default_role: Role,
}

#[derive(Clone, Copy)]
struct SemanticCollectScope {
    parent_origin: Origin,
    layout_ready: bool,
    secret_parent: bool,
    collect_children: bool,
}

struct SemanticCollectContext<'a> {
    state: &'a Runtime<()>,
    nodes: &'a mut HashMap<SemanticNodeId, SemanticNode>,
    active_synthetic: &'a mut Vec<SemanticNodeId>,
}

fn finite_rect(rect: &SurfaceRect) -> bool {
    rect.origin.x.get().is_finite()
        && rect.origin.y.get().is_finite()
        && rect.size.width.get().is_finite()
        && rect.size.height.get().is_finite()
}

fn repair_tree(tree: &mut SemanticTree) {
    let live_ids: HashSet<SemanticNodeId> = tree.nodes.keys().copied().collect();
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
        let (tree, _) = instance.build_semantic_tree(&state)?;
        Ok(tree)
    }

    /// Enables semantic tracking for `view`, rebuilds and stores a baseline snapshot,
    /// advances the semantic generation, and returns the full tree.
    /// Subsequent calls to [`Ui::take_semantic_updates`] emit incremental diffs against this snapshot.
    pub fn snapshot_semantic_tree(&mut self, view: ViewId) -> Result<SemanticTree> {
        let instance = self
            .instances
            .get_mut(&view)
            .ok_or(TreeError::InvalidNode(view.0))?;
        instance.semantic_state.enabled = true;
        let state = self.state.get_mut();
        let (mut tree, active_synthetic) = instance.build_semantic_tree(state)?;
        instance.semantic_state.structure_dirty = false;
        instance.semantic_state.dirty_nodes.clear();
        instance.semantic_state.focus_dirty = false;
        instance.semantic_state.active_synthetic_descendants = active_synthetic;
        instance.semantic_state.generation += 1;
        tree.generation = instance.semantic_state.generation;
        instance.semantic_state.last_snapshot = Some(tree.clone());
        Ok(tree)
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
                let sem_id = SemanticNodeId::Element(id);
                let Some(existing) = snapshot.nodes.get(&sem_id) else {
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
                    snapshot.nodes.insert(sem_id, new_node);
                }
            }
            let next_focused = if focus_dirty {
                instance
                    .resolved_semantic_focus(
                        &snapshot.nodes,
                        &instance.semantic_state.active_synthetic_descendants,
                        state,
                    )?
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

        let (mut next, active_synthetic) = instance.build_semantic_tree(state)?;
        let prev = instance.semantic_state.last_snapshot.take();
        instance.semantic_state.structure_dirty = false;
        instance.semantic_state.dirty_nodes.clear();
        instance.semantic_state.focus_dirty = false;
        instance.semantic_state.active_synthetic_descendants = active_synthetic;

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
        target: impl Into<SemanticNodeId>,
        action: SemanticAction,
    ) -> Result<bool> {
        let target = target.into();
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
        target: impl Into<SemanticNodeId>,
        action: SemanticAction,
    ) -> Result<bool> {
        let target = target.into();
        let Some(instance) = self.instances.get_mut(&view) else {
            return Ok(false);
        };
        let state = self.state.get_mut();
        match target {
            SemanticNodeId::Element(target) => {
                let secret_parent = instance.has_secret_ancestor(target);
                let Some(node) = instance.bodies.get_mut(&target) else {
                    return Ok(false);
                };
                if !node.visible || node.inert || node.disabled {
                    return Ok(false);
                }
                let mut request = None;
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
                        if let Some(click) = node.handlers.as_deref().and_then(|h| h.click.as_ref())
                        {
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
                            instance.set_focus(
                                Some(target),
                                true,
                                state,
                                &self.engine,
                                &self.tasks,
                            );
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
                            && let Some(input_state) = node
                                .handlers
                                .as_deref()
                                .and_then(|h| h.text_input.as_ref())
                                .map(|input| input.state)
                        {
                            state.update_in_place(input_state, |editor| {
                                editor.cancel_preedit();
                                editor.select_all();
                                editor.commit(text.as_str());
                            })?;
                            true
                        } else {
                            false
                        }
                    }
                    SemanticAction::SetTextSelection(selection) => {
                        let redacted = node
                            .semantics
                            .as_deref()
                            .is_some_and(|s| s.role == Some(Role::PasswordInput))
                            || secret_parent;
                        if !redacted
                            && let Some(input_state) = node
                                .handlers
                                .as_deref()
                                .and_then(|h| h.text_input.as_ref())
                                .map(|input| input.state)
                        {
                            selection.validate(state.read(input_state)?.text())?;
                            state.update_in_place(input_state, |editor| {
                                editor.select(selection)
                            })??;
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
            SemanticNodeId::Synthetic { owner, key } => {
                let Some(node) = instance.bodies.get_mut(&owner) else {
                    return Ok(false);
                };
                if !node.visible || node.inert || node.disabled {
                    return Ok(false);
                }
                let mut request = None;
                if let Some(handler) = node
                    .semantics
                    .as_deref()
                    .and_then(|sem| sem.on_synthetic_action.as_ref())
                {
                    let handled = handler(
                        key,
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
                    SemanticAction::ScrollIntoView => instance.scroll_into_view(owner, state)?,
                    _ => false,
                };
                instance.apply_focus_request(request, state, &self.engine, &self.tasks);
                Ok(handled)
            }
        }
    }
}
