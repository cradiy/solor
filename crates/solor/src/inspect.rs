//! Opt-in read-only scene inspection primitives for developer tools.
//!
//! When no inspector is attached to a view, inspection incurs zero per-frame work.
//! When active, [`InspectorSnapshot`] captures the laid-out tree (excluding any
//! subtrees marked with [`crate::Node::inspector_ignored`]), resolved box-model
//! metrics, computed layout/appearance properties, semantics, and view-space
//! hit-test picking in visual stacking order.
use std::{cell::RefCell, collections::HashSet, rc::Rc};

use crate::{
    Context, Edges, Fill, Instance, Length, NodeId, Pixels, Rgba, SharedString, Signal, SignalId,
    element::MountedNode,
    keyboard::KeyEvent,
    layout::{FlexDirection, Origin, Size},
    semantics::Role,
    state::Runtime,
    style::{Align, BoxSizing, Corners, Cursor, Distribution, FlexWrap, Property},
    tree::TreeError,
};
use anyhow::Result;

pub(crate) type InspectorKeyHandler = Rc<dyn Fn(&KeyEvent, &mut Context<'_>) -> Result<bool>>;

/// Ordered list of live style overrides keyed by [`NodeId`].
pub type InspectorOverrides = Vec<(NodeId, InspectorStyleOverride)>;

/// Reversible live style override applied by a developer inspector to a mounted node.
///
/// Any field left as `None` keeps the node's original value.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InspectorStyleOverride {
    /// Overrides local visibility (`Some(false)` hides the node subtree).
    pub visible: Option<bool>,
    /// Overrides layer opacity (`0.0..=1.0`).
    pub opacity: Option<f32>,
    /// Overrides preferred width (`Some(Length::Auto)` clears fixed width).
    pub width: Option<Length>,
    /// Overrides preferred height (`Some(Length::Auto)` clears fixed height).
    pub height: Option<Length>,
    /// Overrides minimum width constraint (`Some(Length::Auto)` clears min width).
    pub min_width: Option<Length>,
    /// Overrides maximum width constraint (`Some(Length::Auto)` clears max width).
    pub max_width: Option<Length>,
    /// Overrides minimum height constraint (`Some(Length::Auto)` clears min height).
    pub min_height: Option<Length>,
    /// Overrides maximum height constraint (`Some(Length::Auto)` clears max height).
    pub max_height: Option<Length>,
    /// Overrides inner padding edges.
    pub padding: Option<Edges>,
    /// Overrides outer margin edges.
    pub margin: Option<Edges>,
    /// Overrides border edge widths.
    pub border_width: Option<Edges>,
    /// Overrides border stroke color (`Some(Some(color))` sets solid border fill, `Some(None)` clears).
    pub border_color: Option<Option<Rgba>>,
    /// Overrides corner radii in logical pixels.
    pub border_radius: Option<Corners<Pixels>>,
    /// Overrides overflow clipping along `(x, y)` axes.
    pub overflow_clip: Option<(bool, bool)>,
    /// Overrides flex main-axis direction (for flex containers).
    pub flex_direction: Option<FlexDirection>,
    /// Overrides flex wrap mode (for flex containers).
    pub flex_wrap: Option<FlexWrap>,
    /// Overrides flex main-axis gap (for flex containers).
    pub gap: Option<Pixels>,
    /// Overrides flex cross-axis gap (for flex containers).
    pub cross_gap: Option<Pixels>,
    /// Overrides flex cross-axis alignment (for flex containers).
    pub align_items: Option<Align>,
    /// Overrides flex main-axis distribution (for flex containers).
    pub justify_content: Option<Distribution>,
    /// Overrides flex item grow factor.
    pub flex_grow: Option<f32>,
    /// Overrides flex item shrink factor.
    pub flex_shrink: Option<f32>,
    /// Overrides flex item cross-axis `align_self`.
    pub align_self: Option<Align>,
    /// Overrides background fill (`Some(Some(color))` sets solid fill, `Some(None)` clears fill).
    pub background: Option<Option<Rgba>>,
    /// Overrides stacking `z_index`.
    pub z_index: Option<i32>,
}

impl InspectorStyleOverride {
    /// Returns `true` when no field is overridden.
    pub fn is_empty(&self) -> bool {
        self.visible.is_none()
            && self.opacity.is_none()
            && self.width.is_none()
            && self.height.is_none()
            && self.min_width.is_none()
            && self.max_width.is_none()
            && self.min_height.is_none()
            && self.max_height.is_none()
            && self.padding.is_none()
            && self.margin.is_none()
            && self.border_width.is_none()
            && self.border_color.is_none()
            && self.border_radius.is_none()
            && self.overflow_clip.is_none()
            && self.flex_direction.is_none()
            && self.flex_wrap.is_none()
            && self.gap.is_none()
            && self.cross_gap.is_none()
            && self.align_items.is_none()
            && self.justify_content.is_none()
            && self.flex_grow.is_none()
            && self.flex_shrink.is_none()
            && self.align_self.is_none()
            && self.background.is_none()
            && self.z_index.is_none()
    }
}

/// Layout-body mutation payload dispatched through [`crate::layout::LayoutNode::apply_inspect_edit`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LayoutInspectEdit {
    /// Replacement padding edges, if overridden.
    pub padding: Option<Edges>,
    /// Replacement border edge widths, if overridden.
    pub border: Option<Edges>,
    /// Replacement margin edges, if overridden.
    pub margin: Option<Edges>,
    /// Replacement flex direction, if overridden.
    pub flex_direction: Option<FlexDirection>,
    /// Replacement flex wrap mode, if overridden.
    pub flex_wrap: Option<FlexWrap>,
    /// Replacement main-axis gap, if overridden.
    pub gap: Option<Pixels>,
    /// Replacement cross-axis gap, if overridden.
    pub cross_gap: Option<Pixels>,
    /// Replacement cross-axis alignment, if overridden.
    pub align_items: Option<Align>,
    /// Replacement main-axis distribution, if overridden.
    pub justify_content: Option<Distribution>,
}

/// Diagnostic summary of a live reactive signal captured in an [`InspectorSnapshot`].
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct InspectorSignalInfo {
    /// Runtime-local signal identity.
    pub id: SignalId,
    /// Compact numeric display identifier derived from the signal slot key.
    pub display_id: u32,
    /// Rust type name of the stored signal value (`std::any::type_name::<S>()`).
    pub type_name: &'static str,
    /// Whether this signal is a derived computation (`cx.derived(...)`).
    pub is_derived: bool,
    /// Number of live node bindings observing this signal.
    pub binding_count: usize,
    /// Number of live derived signals depending on this signal.
    pub derived_subscriber_count: usize,
    /// Cumulative number of value changes / notifications since creation.
    pub write_count: u64,
    /// Whether this signal changed since the previous inspector snapshot epoch.
    pub changed_last_frame: bool,
}

/// Per-frame layout and paint telemetry captured while an inspector is active.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InspectorFrameStats {
    /// Number of non-ignored nodes whose geometry changed on the most recent layout pass.
    pub layout_changed_count: usize,
    /// Number of non-ignored nodes that re-recorded paint commands on the most recent frame.
    pub painted_node_count: usize,
    /// Total draw commands produced on the most recent recorded frame.
    pub draw_count: usize,
    /// Duration of the most recent layout pass in microseconds.
    pub layout_duration_us: u64,
    /// Duration of the most recent frame recording pass in microseconds.
    pub paint_duration_us: u64,
    /// Whether the view requested another animation frame.
    pub requests_animation_frame: bool,
}

#[derive(Default)]
pub(crate) struct InspectorTelemetry {
    pub(crate) stable_revisions: Option<(u64, u64)>,
    pub(crate) layout_changed_nodes: Vec<NodeId>,
    pub(crate) painted_nodes: Vec<NodeId>,
    pub(crate) layout_duration_us: u64,
    pub(crate) paint_duration_us: u64,
    pub(crate) draw_count: usize,
    pub(crate) requests_animation_frame: bool,
}

pub(crate) struct SavedInspectorNode {
    pub(crate) local_visible: bool,
    pub(crate) opacity: f32,
    pub(crate) z_index: i32,
    pub(crate) background: crate::element::SavedBackground,
    pub(crate) border_paint: Option<Rc<crate::style::BorderPaint>>,
    pub(crate) corner_radii: Corners<Pixels>,
    pub(crate) overflow_clip: crate::layout::OverflowClip,
    pub(crate) item_style: crate::layout::FlexItemStyle,
    pub(crate) width_limits: Option<crate::layout::AxisLimits>,
    pub(crate) height_limits: Option<crate::layout::AxisLimits>,
    pub(crate) padding: Edges,
    pub(crate) border: Edges,
    pub(crate) margin: Edges,
    pub(crate) flex: Option<InspectorFlexStyle>,
}

/// Connects an in-view inspector UI to its host view's live inspection snapshot,
/// optional live style override signal, and optional view-level keyboard shortcut interceptor.
#[derive(Clone)]
pub struct InspectorBinding {
    pub(crate) enabled: Property<bool>,
    pub(crate) snapshot: Signal<Option<Rc<InspectorSnapshot>>>,
    pub(crate) overrides: Option<Signal<InspectorOverrides>>,
    pub(crate) on_key: Option<InspectorKeyHandler>,
}

impl InspectorBinding {
    /// Creates an inspector binding that writes snapshots to `snapshot` whenever `enabled` is true.
    pub fn new(
        enabled: impl Into<Property<bool>>,
        snapshot: Signal<Option<Rc<InspectorSnapshot>>>,
    ) -> Self {
        Self {
            enabled: enabled.into(),
            snapshot,
            overrides: None,
            on_key: None,
        }
    }

    /// Connects a reactive signal carrying live style overrides applied while the inspector is active.
    pub fn with_overrides(mut self, overrides: Signal<InspectorOverrides>) -> Self {
        self.overrides = Some(overrides);
        self
    }

    /// Registers a view-level key-down interceptor that runs before focus-path routing
    /// (even when no node is focused or a modal overlay is active). Returning `Ok(true)`
    /// consumes the key event.
    pub fn on_key_down(
        mut self,
        handler: impl Fn(&KeyEvent, &mut Context<'_>) -> Result<bool> + 'static,
    ) -> Self {
        self.on_key = Some(Rc::new(handler));
        self
    }
}

pub(crate) struct InspectorRegistration {
    pub(crate) owner: NodeId,
    pub(crate) binding: InspectorBinding,
    pub(crate) telemetry: RefCell<InspectorTelemetry>,
}

/// High-level element category reported for an inspected node.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InspectorNodeKind {
    /// Layout container (`div()`).
    Div,
    /// Read-only text node (`text(...)`).
    Text,
    /// Editable text input node.
    TextInput,
    /// Raster or vector image node.
    Image,
    /// Virtualized list container (`uniform_list` / `variable_list`).
    VirtualList,
    /// Viewport-level overlay slot.
    Overlay,
    /// Generic or custom `Element`.
    #[default]
    Element,
}

impl InspectorNodeKind {
    /// Short lowercase tag name used in tree listings (for example `"div"` or `"text"`).
    pub const fn tag(self) -> &'static str {
        match self {
            Self::Div => "div",
            Self::Text => "text",
            Self::TextInput => "input",
            Self::Image => "image",
            Self::VirtualList => "list",
            Self::Overlay => "overlay",
            Self::Element => "element",
        }
    }
}

/// Axis-aligned rectangle in view-space logical pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct InspectorRect {
    /// Left edge in view coordinates.
    pub x: f32,
    /// Top edge in view coordinates.
    pub y: f32,
    /// Horizontal extent.
    pub width: f32,
    /// Vertical extent.
    pub height: f32,
}

impl InspectorRect {
    /// Constructs a rectangle from view-space origin and size.
    pub fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width: width.max(0.0),
            height: height.max(0.0),
        }
    }

    /// Right edge (`x + width`).
    pub fn right(self) -> f32 {
        self.x + self.width
    }

    /// Bottom edge (`y + height`).
    pub fn bottom(self) -> f32 {
        self.y + self.height
    }

    /// Returns `true` when `point` lies inside this rectangle (half-open on right/bottom).
    pub fn contains(self, point: Origin) -> bool {
        let px = point.x.get();
        let py = point.y.get();
        px >= self.x && px < self.right() && py >= self.y && py < self.bottom()
    }

    /// Returns the intersection of two rectangles, or `None` if disjoint or empty.
    pub fn intersect(self, other: Self) -> Option<Self> {
        let x0 = self.x.max(other.x);
        let y0 = self.y.max(other.y);
        let x1 = self.right().min(other.right());
        let y1 = self.bottom().min(other.bottom());
        if x1 > x0 && y1 > y0 {
            Some(Self::new(x0, y0, x1 - x0, y1 - y0))
        } else {
            None
        }
    }

    /// Expands this rectangle outward by `edges`.
    pub fn expand(self, edges: Edges) -> Self {
        let left = edges.left.get().max(0.0);
        let top = edges.top.get().max(0.0);
        let right = edges.right.get().max(0.0);
        let bottom = edges.bottom.get().max(0.0);
        Self::new(
            self.x - left,
            self.y - top,
            self.width + left + right,
            self.height + top + bottom,
        )
    }

    /// Shrinks this rectangle inward by `edges`, clamping extents at `0.0`.
    pub fn inset(self, edges: Edges) -> Self {
        let left = edges.left.get().max(0.0);
        let top = edges.top.get().max(0.0);
        let right = edges.right.get().max(0.0);
        let bottom = edges.bottom.get().max(0.0);
        Self::new(
            self.x + left,
            self.y + top,
            (self.width - left - right).max(0.0),
            (self.height - top - bottom).max(0.0),
        )
    }
}

/// Resolved CSS-style box model geometry for an inspected node.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct InspectorBoxModel {
    /// View-space border box of the node.
    pub border_box: InspectorRect,
    /// Resolved outer margins in logical pixels.
    pub margin: Edges,
    /// Border edge widths in logical pixels.
    pub border: Edges,
    /// Inner padding in logical pixels.
    pub padding: Edges,
    /// Inner content box dimensions after subtracting border and padding.
    pub content_size: Size,
}

impl InspectorBoxModel {
    /// Outer margin box in view coordinates.
    pub fn margin_box(self) -> InspectorRect {
        self.border_box.expand(self.margin)
    }

    /// Padding box (border box inset by border widths) in view coordinates.
    pub fn padding_box(self) -> InspectorRect {
        self.border_box.inset(self.border)
    }

    /// Inner content box (padding box inset by padding) in view coordinates.
    pub fn content_box(self) -> InspectorRect {
        self.padding_box().inset(self.padding)
    }
}

/// Computed flex container properties for a `div()` node.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InspectorFlexStyle {
    /// Main axis direction.
    pub direction: FlexDirection,
    /// Main-axis gap between items.
    pub gap: Pixels,
    /// Cross-axis gap between wrapped lines.
    pub cross_gap: Pixels,
    /// Line wrapping mode.
    pub wrap: FlexWrap,
    /// Main-axis distribution.
    pub justify_content: Distribution,
    /// Cross-axis alignment.
    pub align_items: Align,
}

/// Computed typography summary for a text or text-input node.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InspectorTextStyle {
    /// Font size in logical pixels.
    pub font_size: Pixels,
    /// Line height in logical pixels.
    pub line_height: Pixels,
    /// Solid foreground color, when resolved.
    pub color: Option<Rgba>,
    /// Whether read-only text selection is enabled.
    pub selectable: bool,
    /// Whether this node is bound to an editable `TextInputState`.
    pub editable: bool,
}

/// Read-only computed layout and appearance summary for an inspected node.
#[derive(Clone, Debug, PartialEq)]
pub struct InspectorComputedStyle {
    /// Flex container settings when this node is a flex container.
    pub flex: Option<InspectorFlexStyle>,
    /// Flex grow factor as a child item.
    pub flex_grow: f32,
    /// Flex shrink factor as a child item.
    pub flex_shrink: f32,
    /// Cross-axis self alignment.
    pub align_self: Align,
    /// Positioning mode (`"flow"`, `"relative"`, or `"absolute"`).
    pub positioning: &'static str,
    /// Box sizing mode.
    pub box_sizing: BoxSizing,
    /// Optional aspect ratio constraint.
    pub aspect_ratio: Option<f32>,
    /// Whether horizontal overflow is clipped.
    pub overflow_x_clip: bool,
    /// Whether vertical overflow is clipped.
    pub overflow_y_clip: bool,
    /// Whether horizontal scrolling is enabled.
    pub scroll_x: bool,
    /// Whether vertical scrolling is enabled.
    pub scroll_y: bool,
    /// Current scroll offset inside this container.
    pub scroll_offset: Origin,
    /// Full content extent reported by layout (including scrollable overflow).
    pub content_extent: Size,
    /// Stacking z-index.
    pub z_index: i32,
    /// Layer opacity (`0.0..=1.0`).
    pub opacity: f32,
    /// Short human-readable summary of the background fill.
    pub background: Option<SharedString>,
    /// Solid background color when the background is a solid fill.
    pub background_color: Option<Rgba>,
    /// Representative solid border color when a border is present.
    pub border_color: Option<Rgba>,
    /// Corner radii in logical pixels.
    pub corner_radii: Corners<Pixels>,
    /// Number of box shadows attached to this node.
    pub shadow_count: usize,
    /// Backdrop blur radius in logical pixels.
    pub backdrop_blur: Pixels,
    /// Explicit pointer cursor, if set.
    pub cursor: Option<Cursor>,
    /// Whether pointer events can hit this node.
    pub hit_testable: bool,
    /// Whether a 2D transform is attached.
    pub has_transform: bool,
    /// Text properties when this node is a text leaf.
    pub text: Option<InspectorTextStyle>,
}

/// Semantic and interaction flags for an inspected node.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InspectorSemantics {
    /// Explicit semantic role, if declared.
    pub role: Option<Role>,
    /// Resolved accessible label, if any.
    pub label: Option<SharedString>,
    /// Resolved accessible value text, if any.
    pub value: Option<SharedString>,
    /// Whether the node can receive keyboard focus.
    pub focusable: bool,
    /// Whether the node currently holds keyboard focus.
    pub focused: bool,
    /// Whether the node is effectively disabled.
    pub disabled: bool,
    /// Whether the node is effectively inert.
    pub inert: bool,
}

/// Complete read-only inspection record for one mounted node in a view.
#[derive(Clone, Debug, PartialEq)]
pub struct InspectorNode {
    /// Live handle identifying this mounted node.
    pub id: NodeId,
    /// Compact numeric slot index for concise `#N` display and search.
    pub display_id: u64,
    /// Index of this node's parent inside [`InspectorSnapshot::nodes`], if any.
    pub parent: Option<usize>,
    /// Indices of this node's direct children inside [`InspectorSnapshot::nodes`].
    pub children: Vec<usize>,
    /// Nesting depth (`0` for root entries).
    pub depth: usize,
    /// Element category.
    pub kind: InspectorNodeKind,
    /// Lowercase tag label (`"div"`, `"text"`, `"input"`, `"image"`, `"list"`, `"overlay"`).
    pub tag: &'static str,
    /// Optional developer-assigned [`crate::Node::debug_name`].
    pub debug_name: Option<SharedString>,
    /// Source file and line (`file:line`) where this element was constructed in debug builds.
    pub source_location: Option<SharedString>,
    /// Single-line truncated text content preview for text nodes.
    pub text_preview: Option<SharedString>,
    /// Effective visibility of this node.
    pub visible: bool,
    /// Whether this node belongs to a viewport-level overlay layer.
    pub is_overlay: bool,
    /// View-space border box rectangle.
    pub bounds: InspectorRect,
    /// Effective view-space clip rectangle imposed by ancestor clipping containers.
    pub clip: Option<InspectorRect>,
    /// Resolved box-model geometry.
    pub box_model: InspectorBoxModel,
    /// Computed layout and appearance properties.
    pub style: InspectorComputedStyle,
    /// Accessibility and interaction state.
    pub semantics: InspectorSemantics,
}

/// Immutable read-only snapshot of a laid-out view for developer inspection.
#[derive(Clone, Debug, PartialEq)]
pub struct InspectorSnapshot {
    /// Viewport dimensions used for the layout pass.
    pub viewport: Size,
    /// Total number of inspected (non-ignored) nodes in [`Self::nodes`].
    pub total_node_count: usize,
    /// Currently focused node in the view, if any.
    pub focused: Option<NodeId>,
    /// Total live signals in the UI runtime.
    pub signal_count: usize,
    /// Total active bindings in the UI runtime.
    pub binding_count: usize,
    /// Top-level root indices (main content root followed by active non-ignored overlays).
    pub roots: Vec<usize>,
    /// Flat arena of all inspected nodes in pre-order traversal order.
    pub nodes: Vec<InspectorNode>,
    /// Indices into [`Self::nodes`] ordered back-to-front in visual stacking order.
    pub paint_order: Vec<usize>,
    /// Per-frame layout and paint timing/count metrics captured while inspecting.
    pub frame_stats: InspectorFrameStats,
    /// View-space rectangles of non-ignored nodes whose geometry changed on the latest layout pass.
    pub flashed_layout: Vec<InspectorRect>,
    /// View-space rectangles of non-ignored nodes that repainted on the latest recorded frame.
    pub flashed_paint: Vec<InspectorRect>,
    /// Live application signals (excluding inspector-internal signals) with write/subscriber telemetry.
    pub signals: Vec<InspectorSignalInfo>,
}

impl InspectorSnapshot {
    /// Looks up the index of `id` in [`Self::nodes`].
    pub fn index_of(&self, id: NodeId) -> Option<usize> {
        self.nodes.iter().position(|n| n.id == id)
    }

    /// Looks up an inspected node by its live [`NodeId`].
    pub fn get(&self, id: NodeId) -> Option<&InspectorNode> {
        self.index_of(id).map(|idx| &self.nodes[idx])
    }

    /// Returns the chain of ancestor node IDs from the root down to `id` (inclusive).
    pub fn ancestors(&self, id: NodeId) -> Vec<NodeId> {
        let Some(mut cur) = self.index_of(id) else {
            return Vec::new();
        };
        let mut chain = Vec::new();
        loop {
            chain.push(self.nodes[cur].id);
            match self.nodes[cur].parent {
                Some(parent) => cur = parent,
                None => break,
            }
        }
        chain.reverse();
        chain
    }

    /// Finds the topmost visible inspected node under view-space `point`.
    ///
    /// Respects visual stacking (`z_index` and active overlays) and ancestor overflow clips,
    /// and skips nodes marked with [`crate::Node::inspector_ignored`].
    pub fn pick(&self, point: Origin) -> Option<NodeId> {
        for &idx in self.paint_order.iter().rev() {
            let node = &self.nodes[idx];
            if !node.visible || node.bounds.width <= 0.0 || node.bounds.height <= 0.0 {
                continue;
            }
            if !node.bounds.contains(point) {
                continue;
            }
            if let Some(clip) = node.clip
                && !clip.contains(point)
            {
                continue;
            }
            return Some(node.id);
        }
        None
    }

    /// Returns indices of nodes whose tag, `#id`, debug name, text preview, role, or
    /// accessible label matches `query` (case-insensitive substring match).
    pub fn search(&self, query: &str) -> Vec<usize> {
        let q = query.trim().to_ascii_lowercase();
        if q.is_empty() {
            return Vec::new();
        }
        let id_query = q.strip_prefix('#').and_then(|s| s.parse::<u64>().ok());
        self.nodes
            .iter()
            .enumerate()
            .filter_map(|(idx, node)| {
                if let Some(target_id) = id_query
                    && node.display_id == target_id
                {
                    return Some(idx);
                }
                if node.tag.contains(&q)
                    || node
                        .debug_name
                        .as_deref()
                        .is_some_and(|s| s.to_ascii_lowercase().contains(&q))
                    || node
                        .source_location
                        .as_deref()
                        .is_some_and(|s| s.to_ascii_lowercase().contains(&q))
                    || node
                        .text_preview
                        .as_deref()
                        .is_some_and(|s| s.to_ascii_lowercase().contains(&q))
                    || node
                        .semantics
                        .label
                        .as_deref()
                        .is_some_and(|s| s.to_ascii_lowercase().contains(&q))
                    || node
                        .semantics
                        .role
                        .is_some_and(|r| format!("{r:?}").to_ascii_lowercase().contains(&q))
                {
                    Some(idx)
                } else {
                    None
                }
            })
            .collect()
    }

    /// Formats the inspected tree as an indented multi-line text summary.
    pub fn format_tree_text(&self) -> String {
        let mut out = String::new();
        for node in &self.nodes {
            for _ in 0..node.depth {
                out.push_str("  ");
            }
            out.push('<');
            out.push_str(node.tag);
            out.push_str(&format!(" #{}", node.display_id));
            if let Some(name) = &node.debug_name {
                out.push_str(&format!(" name=\"{name}\""));
            }
            if let Some(role) = node.semantics.role {
                out.push_str(&format!(" role={role:?}"));
            }
            if let Some(text) = &node.text_preview {
                out.push_str(&format!(" \"{text}\""));
            }
            out.push_str(&format!(
                " {:.0}x{:.0}>\n",
                node.bounds.width, node.bounds.height
            ));
        }
        out
    }
}

// ============================================================================
// Internal scene -> snapshot extraction
// ============================================================================

/// Read-only layout body summary returned by [`crate::layout::LayoutNode::inspect`].
#[derive(Clone, Debug)]
pub struct LayoutInspectInfo {
    /// High-level element category.
    pub kind: InspectorNodeKind,
    /// Computed flex container style, if this body is a flex container.
    pub flex: Option<InspectorFlexStyle>,
    /// Truncated single-line text preview for text leaves.
    pub text_preview: Option<SharedString>,
    /// Computed text properties for text leaves.
    pub text_style: Option<InspectorTextStyle>,
    /// Resolved inner padding in logical pixels.
    pub padding: Edges,
    /// Resolved border widths in logical pixels.
    pub border: Edges,
    /// Resolved outer margins in logical pixels.
    pub margin: Edges,
    /// Box sizing mode.
    pub box_sizing: BoxSizing,
    /// Optional aspect ratio constraint.
    pub aspect_ratio: Option<f32>,
}

impl Default for LayoutInspectInfo {
    fn default() -> Self {
        Self {
            kind: InspectorNodeKind::default(),
            flex: None,
            text_preview: None,
            text_style: None,
            padding: Edges::default(),
            border: Edges::default(),
            margin: Edges::default(),
            box_sizing: BoxSizing::BorderBox,
            aspect_ratio: None,
        }
    }
}

pub(crate) struct SceneInspectEntry {
    pub(crate) geometry: Option<crate::layout::Geometry>,
    pub(crate) flex_grow: f32,
    pub(crate) flex_shrink: f32,
    pub(crate) align_self: Align,
    pub(crate) positioning: &'static str,
    pub(crate) body: LayoutInspectInfo,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct MountedInspectAppearance {
    pub(crate) background: Option<SharedString>,
    pub(crate) background_color: Option<Rgba>,
    pub(crate) border_color: Option<Rgba>,
    pub(crate) shadow_count: usize,
    pub(crate) backdrop_blur: Pixels,
    pub(crate) text_color: Option<Rgba>,
}

pub(crate) fn format_rgba(color: Rgba) -> String {
    if color.alpha == 255 {
        format!("#{:02x}{:02x}{:02x}", color.red, color.green, color.blue)
    } else {
        format!(
            "rgba({}, {}, {}, {:.2})",
            color.red,
            color.green,
            color.blue,
            f32::from(color.alpha) / 255.0
        )
    }
}

pub(crate) fn format_fill(fill: &Fill) -> (SharedString, Option<Rgba>) {
    match fill {
        Fill::Solid(color) => (SharedString::from(format_rgba(*color)), Some(*color)),
        Fill::Gradient(_) => (SharedString::from_static("linear-gradient(...)"), None),
        Fill::PointGradient(_) => (SharedString::from_static("point-gradient(...)"), None),
        Fill::Checkerboard(_) => (SharedString::from_static("checkerboard(...)"), None),
        Fill::DiagonalStripes(_) => (SharedString::from_static("diagonal-stripes(...)"), None),
        Fill::Image(_) | Fill::CustomImage(_) => (SharedString::from_static("image(...)"), None),
        #[cfg(feature = "image")]
        Fill::ImageFile(_) => (SharedString::from_static("image-file(...)"), None),
        #[cfg(feature = "shader")]
        Fill::Shader(_) => (SharedString::from_static("shader(...)"), None),
    }
}

pub(crate) fn truncate_preview(text: &str) -> Option<SharedString> {
    let collapsed: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        return None;
    }
    let mut chars = collapsed.chars();
    let head: String = chars.by_ref().take(64).collect();
    if chars.next().is_some() {
        Some(SharedString::from(format!("{head}...")))
    } else {
        Some(SharedString::from(head))
    }
}

pub(crate) fn build_snapshot(
    instance: &Instance,
    state: &Runtime<()>,
    viewport: Size,
) -> Result<InspectorSnapshot> {
    let mut nodes = Vec::new();
    let mut roots = Vec::new();
    let mut paint_order = Vec::new();

    let mut ignored_targets: HashSet<NodeId> = HashSet::new();
    let mut ignored_signals: HashSet<SignalId> = HashSet::new();
    if let Some(reg) = instance.inspector.as_ref() {
        ignored_signals.insert(reg.binding.snapshot.id());
        if let Some(ov) = reg.binding.overrides {
            ignored_signals.insert(ov.id());
        }
        if let Some(en) = reg.binding.enabled.source_id() {
            ignored_signals.insert(en);
        }
    }

    if let Some(root_idx) = visit_subtree(
        instance,
        state,
        instance.content_root,
        None,
        0,
        Origin::default(),
        viewport.width,
        None,
        false,
        &mut nodes,
        &mut paint_order,
        &mut ignored_targets,
    )? {
        roots.push(root_idx);
    }

    for overlay in &instance.active_overlays {
        let has_non_ignored_child =
            instance
                .scene
                .children(overlay.slot_node)
                .ok()
                .is_some_and(|mut children| {
                    children.any(|child| {
                        instance
                            .bodies
                            .get(&child)
                            .is_some_and(|b| !b.inspector_ignored)
                    })
                });
        if !has_non_ignored_child {
            collect_ignored_targets(instance, overlay.slot_node, &mut ignored_targets);
            continue;
        }
        if let Some(overlay_idx) = visit_subtree(
            instance,
            state,
            overlay.slot_node,
            None,
            0,
            Origin::default(),
            viewport.width,
            None,
            true,
            &mut nodes,
            &mut paint_order,
            &mut ignored_targets,
        )? {
            roots.push(overlay_idx);
        }
    }

    let signals = state.inspect_signals(&ignored_signals, &ignored_targets);

    let (frame_stats, flashed_layout, flashed_paint) =
        if let Some(reg) = instance.inspector.as_ref() {
            let tel = reg.telemetry.borrow();
            let layout_rects: Vec<InspectorRect> = tel
                .layout_changed_nodes
                .iter()
                .filter_map(|id| nodes.iter().find(|n| n.id == *id).map(|n| n.bounds))
                .filter(|r| r.width > 0.0 && r.height > 0.0)
                .collect();
            let paint_rects: Vec<InspectorRect> = tel
                .painted_nodes
                .iter()
                .filter_map(|id| nodes.iter().find(|n| n.id == *id).map(|n| n.bounds))
                .filter(|r| r.width > 0.0 && r.height > 0.0)
                .collect();
            let stats = InspectorFrameStats {
                layout_changed_count: layout_rects.len(),
                painted_node_count: paint_rects.len(),
                draw_count: tel.draw_count,
                layout_duration_us: tel.layout_duration_us,
                paint_duration_us: tel.paint_duration_us,
                requests_animation_frame: tel.requests_animation_frame,
            };
            (stats, layout_rects, paint_rects)
        } else {
            (InspectorFrameStats::default(), Vec::new(), Vec::new())
        };

    Ok(InspectorSnapshot {
        viewport,
        total_node_count: nodes.len(),
        focused: instance.focused,
        signal_count: signals.len(),
        binding_count: state.binding_count(),
        roots,
        nodes,
        paint_order,
        frame_stats,
        flashed_layout,
        flashed_paint,
        signals,
    })
}

fn collect_ignored_targets(instance: &Instance, id: NodeId, ignored_targets: &mut HashSet<NodeId>) {
    if let Some(body) = instance.bodies.get(&id)
        && let Some(target) = body.binding_target
    {
        ignored_targets.insert(target);
    }
    if let Ok(children) = instance.scene.children(id) {
        for child in children {
            collect_ignored_targets(instance, child, ignored_targets);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn visit_subtree(
    instance: &Instance,
    state: &Runtime<()>,
    id: NodeId,
    parent: Option<usize>,
    depth: usize,
    parent_origin: Origin,
    parent_basis_w: Pixels,
    inherited_clip: Option<InspectorRect>,
    is_overlay: bool,
    nodes: &mut Vec<InspectorNode>,
    paint_order: &mut Vec<usize>,
    ignored_targets: &mut HashSet<NodeId>,
) -> Result<Option<usize>> {
    let Some(body) = instance.bodies.get(&id) else {
        return Ok(None);
    };
    if body.inspector_ignored {
        collect_ignored_targets(instance, id, ignored_targets);
        return Ok(None);
    }

    let scene_entry = instance.scene.inspect_entry(id, Some(parent_basis_w));
    let (local_origin, size, content_extent) = scene_entry
        .as_ref()
        .and_then(|e| e.geometry)
        .map(|g| (g.origin, g.metrics.size, g.content))
        .unwrap_or((Origin::default(), Size::default(), Size::default()));

    let abs_x = parent_origin.x.get() + local_origin.x.get();
    let abs_y = parent_origin.y.get() + local_origin.y.get();
    let border_box = InspectorRect::new(abs_x, abs_y, size.width.get(), size.height.get());

    let (
        padding,
        border,
        margin,
        box_sizing,
        aspect_ratio,
        flex,
        kind,
        text_preview,
        mut text_style,
    ) = match scene_entry.as_ref() {
        Some(entry) => {
            let info = &entry.body;
            (
                info.padding,
                info.border,
                info.margin,
                info.box_sizing,
                info.aspect_ratio,
                info.flex,
                info.kind,
                info.text_preview.clone(),
                info.text_style,
            )
        }
        None => (
            Edges::default(),
            Edges::default(),
            Edges::default(),
            BoxSizing::BorderBox,
            None,
            None,
            InspectorNodeKind::Element,
            None,
            None,
        ),
    };

    let appearance = body.inspect_appearance(state);
    if let Some(ts) = &mut text_style {
        ts.color = appearance.text_color;
    }

    let content_rect = border_box.inset(border).inset(padding);
    let box_model = InspectorBoxModel {
        border_box,
        margin,
        border,
        padding,
        content_size: Size {
            width: crate::px(content_rect.width),
            height: crate::px(content_rect.height),
        },
    };

    let scroll_offset = instance
        .pointer
        .scroll_offsets
        .get(&id)
        .copied()
        .unwrap_or_default();

    let positioning = scene_entry.as_ref().map_or("flow", |e| e.positioning);

    let style = InspectorComputedStyle {
        flex,
        flex_grow: scene_entry.as_ref().map_or(0.0, |e| e.flex_grow),
        flex_shrink: scene_entry.as_ref().map_or(0.0, |e| e.flex_shrink),
        align_self: scene_entry.as_ref().map_or(Align::Auto, |e| e.align_self),
        positioning,
        box_sizing,
        aspect_ratio,
        overflow_x_clip: body.overflow_clip.x,
        overflow_y_clip: body.overflow_clip.y,
        scroll_x: body.scroll_axes.x,
        scroll_y: body.scroll_axes.y,
        scroll_offset,
        content_extent,
        z_index: body.z_index,
        opacity: body.opacity,
        background: appearance.background,
        background_color: appearance.background_color,
        border_color: appearance.border_color,
        corner_radii: body.corner_radii,
        shadow_count: appearance.shadow_count,
        backdrop_blur: appearance.backdrop_blur,
        cursor: body.cursor,
        hit_testable: body.hit_testable,
        has_transform: body.transform.is_some(),
        text: text_style,
    };

    let semantics = read_semantics(body, state, instance.focused == Some(id));
    let debug_name = instance.debug_names.get(&id).cloned();
    #[cfg(debug_assertions)]
    let source_location = instance.call_sites.get(&id).map(|loc| {
        SharedString::from(format!(
            "{}:{}",
            shorten_source_path(loc.file()),
            loc.line()
        ))
    });
    #[cfg(not(debug_assertions))]
    let source_location = None;

    let my_idx = nodes.len();
    nodes.push(InspectorNode {
        id,
        display_id: id.display_index(),
        parent,
        children: Vec::new(),
        depth,
        kind,
        tag: kind.tag(),
        debug_name,
        source_location,
        text_preview,
        visible: body.visible,
        is_overlay,
        bounds: border_box,
        clip: inherited_clip,
        box_model,
        style,
        semantics,
    });
    paint_order.push(my_idx);

    let child_clip = if body.overflow_clip.x || body.overflow_clip.y {
        let clip_rect = InspectorRect::new(
            if body.overflow_clip.x {
                border_box.x
            } else {
                -1e7
            },
            if body.overflow_clip.y {
                border_box.y
            } else {
                -1e7
            },
            if body.overflow_clip.x {
                border_box.width
            } else {
                2e7
            },
            if body.overflow_clip.y {
                border_box.height
            } else {
                2e7
            },
        );
        match inherited_clip {
            Some(existing) => existing.intersect(clip_rect),
            None => Some(clip_rect),
        }
    } else {
        inherited_clip
    };

    let child_origin = Origin {
        x: crate::px(abs_x - scroll_offset.x.get()),
        y: crate::px(abs_y - scroll_offset.y.get()),
    };
    let child_basis_w = crate::px(content_rect.width);

    let mut raw_children: Vec<(i32, usize, NodeId)> = Vec::new();
    for (ord, child_id) in instance.scene.children(id)?.enumerate() {
        let Some(child_body) = instance.bodies.get(&child_id) else {
            continue;
        };
        if child_body.inspector_ignored {
            collect_ignored_targets(instance, child_id, ignored_targets);
            continue;
        }
        raw_children.push((child_body.z_index, ord, child_id));
    }

    // Visit children in DOM order for `nodes`, while sorting sub-trees by z_index for `paint_order`.
    let has_z_reordering = raw_children.iter().any(|(z, _, _)| *z != 0);
    if !has_z_reordering {
        let mut child_indices = Vec::with_capacity(raw_children.len());
        for (_, _, child_id) in raw_children {
            if let Some(child_idx) = visit_subtree(
                instance,
                state,
                child_id,
                Some(my_idx),
                depth + 1,
                child_origin,
                child_basis_w,
                child_clip,
                is_overlay,
                nodes,
                paint_order,
                ignored_targets,
            )? {
                child_indices.push(child_idx);
            }
        }
        nodes[my_idx].children = child_indices;
    } else {
        let mut child_indices = Vec::with_capacity(raw_children.len());
        let mut per_child_paint: Vec<(i32, usize, Vec<usize>)> =
            Vec::with_capacity(raw_children.len());
        for (z, ord, child_id) in raw_children.drain(..) {
            let mut sub_paint = Vec::new();
            if let Some(child_idx) = visit_subtree(
                instance,
                state,
                child_id,
                Some(my_idx),
                depth + 1,
                child_origin,
                child_basis_w,
                child_clip,
                is_overlay,
                nodes,
                &mut sub_paint,
                ignored_targets,
            )? {
                child_indices.push(child_idx);
                per_child_paint.push((z, ord, sub_paint));
            }
        }
        nodes[my_idx].children = child_indices;
        per_child_paint.sort_by_key(|(z, ord, _)| (*z, *ord));
        for (_, _, sub) in per_child_paint {
            paint_order.extend(sub);
        }
    }

    Ok(Some(my_idx))
}

fn read_semantics(body: &MountedNode, state: &Runtime<()>, focused: bool) -> InspectorSemantics {
    let mut sem = InspectorSemantics {
        focusable: body.focusable,
        focused,
        disabled: body.disabled,
        inert: body.inert,
        ..InspectorSemantics::default()
    };
    if let Some(node_sem) = body.semantics.as_deref() {
        sem.role = node_sem.role;
        sem.label = node_sem
            .label
            .as_ref()
            .and_then(|prop| prop.read(state).ok());
        sem.value = node_sem
            .value
            .as_ref()
            .and_then(|prop| prop.read(state).ok());
    }
    sem
}

impl crate::Ui {
    /// Captures a read-only inspection snapshot of the laid-out view.
    ///
    /// Nodes marked with [`crate::Node::inspector_ignored`] (and their subtrees) are omitted.
    pub fn inspect_view(&self, view: crate::ViewId) -> Result<InspectorSnapshot> {
        let instance = self
            .instances
            .get(&view)
            .ok_or(TreeError::InvalidNode(view.0))?;
        let state = self.state.try_borrow()?;
        let viewport = instance
            .scene
            .geometry(instance.scene.root())
            .map(|g| g.metrics.size)
            .unwrap_or_default();
        build_snapshot(instance, &state, viewport)
    }

    pub(crate) fn sync_inspector(&mut self, view: crate::ViewId, size: Size) -> Result<bool> {
        let Some(instance) = self.instances.get(&view) else {
            return Ok(false);
        };
        let Some(reg) = instance.inspector.as_ref() else {
            return Ok(false);
        };
        let snapshot_sig = reg.binding.snapshot;
        let state = self.state.get_mut();
        let Ok(previous) = state.read(snapshot_sig) else {
            return Ok(false);
        };
        let previous = previous.as_deref();
        if !reg.binding.enabled.read(state).unwrap_or(false) {
            if previous.is_none() {
                return Ok(false);
            }
            state.set(snapshot_sig, None)?;
            self.flush()?;
            return Ok(true);
        }

        let revisions = {
            let paint = instance.repaints.borrow();
            let tel = reg.telemetry.borrow();
            let revisions = (state.inspection_revision(), paint.layout_epoch);
            if tel.stable_revisions == Some(revisions)
                && paint.dirty.is_empty()
                && previous.is_some_and(|prev| {
                    prev.viewport == size
                        && prev.focused == instance.focused
                        && prev.frame_stats.draw_count == tel.draw_count
                        && prev.frame_stats.requests_animation_frame == tel.requests_animation_frame
                })
            {
                return Ok(false);
            }
            revisions
        };

        let snapshot = build_snapshot(instance, state, size)?;
        if previous.is_some_and(|prev| snapshots_equivalent(prev, &snapshot)) {
            // Wait for one-frame layout and signal markers to settle before reusing a snapshot.
            let settled = snapshot.flashed_layout.is_empty()
                && !snapshot
                    .signals
                    .iter()
                    .any(|signal| signal.changed_last_frame);
            reg.telemetry.borrow_mut().stable_revisions = settled.then_some(revisions);
            return Ok(false);
        }

        state.set(snapshot_sig, Some(Rc::new(snapshot)))?;
        self.flush()?;
        Ok(true)
    }

    /// Applies or replaces a reversible live style override on `node`.
    ///
    /// Passing an empty [`InspectorStyleOverride`] restores the node's original style.
    pub fn set_inspector_override(
        &mut self,
        view: crate::ViewId,
        node: NodeId,
        override_style: InspectorStyleOverride,
    ) -> Result<()> {
        let instance = self
            .instances
            .get_mut(&view)
            .ok_or(TreeError::InvalidNode(view.0))?;
        if override_style.is_empty() {
            instance.restore_inspector_override(node)?;
            instance.inspector_applied.retain(|(id, _)| *id != node);
        } else {
            instance.apply_inspector_override(node, &override_style)?;
            if let Some((_, existing)) = instance
                .inspector_applied
                .iter_mut()
                .find(|(id, _)| *id == node)
            {
                *existing = override_style;
            } else {
                instance.inspector_applied.push((node, override_style));
            }
        }
        Ok(())
    }

    /// Restores every active inspector style override in `view`.
    pub fn clear_inspector_overrides(&mut self, view: crate::ViewId) -> Result<()> {
        let instance = self
            .instances
            .get_mut(&view)
            .ok_or(TreeError::InvalidNode(view.0))?;
        instance.restore_all_inspector_overrides()
    }

    pub(crate) fn sync_inspector_overrides(&mut self, view: crate::ViewId) -> Result<()> {
        let (enabled, desired) = {
            let Some(instance) = self.instances.get(&view) else {
                return Ok(());
            };
            let Some(reg) = instance.inspector.as_ref() else {
                return Ok(());
            };
            let Some(overrides_sig) = reg.binding.overrides else {
                return Ok(());
            };
            let state = self.state.try_borrow()?;
            let enabled = reg.binding.enabled.read(&state).unwrap_or(false);
            let desired = if enabled {
                state.read(overrides_sig).ok().cloned().unwrap_or_default()
            } else {
                Vec::new()
            };
            (enabled, desired)
        };

        let instance = self
            .instances
            .get_mut(&view)
            .ok_or(TreeError::InvalidNode(view.0))?;
        if !enabled {
            if !instance.inspector_saved.is_empty() {
                instance.restore_all_inspector_overrides()?;
            }
            return Ok(());
        }
        if instance.inspector_applied == desired {
            return Ok(());
        }
        // Restore any nodes removed from `desired` (or emptied).
        let to_restore: Vec<NodeId> = instance
            .inspector_saved
            .keys()
            .copied()
            .filter(|id| {
                !desired
                    .iter()
                    .any(|(d_id, ov)| d_id == id && !ov.is_empty())
            })
            .collect();
        for id in to_restore {
            instance.restore_inspector_override(id)?;
        }
        // Apply current overrides for all live nodes.
        for (id, ov) in &desired {
            if !ov.is_empty() {
                let _ = instance.apply_inspector_override(*id, ov);
            }
        }
        instance.inspector_applied = desired;
        Ok(())
    }
}

fn snapshots_equivalent(a: &InspectorSnapshot, b: &InspectorSnapshot) -> bool {
    a.viewport == b.viewport
        && a.total_node_count == b.total_node_count
        && a.focused == b.focused
        && a.signal_count == b.signal_count
        && a.binding_count == b.binding_count
        && a.roots == b.roots
        && a.nodes == b.nodes
        && a.paint_order == b.paint_order
        && a.flashed_layout == b.flashed_layout
        && a.flashed_paint == b.flashed_paint
        && a.signals == b.signals
        && a.frame_stats.requests_animation_frame == b.frame_stats.requests_animation_frame
        && a.frame_stats.draw_count == b.frame_stats.draw_count
}

#[cfg(debug_assertions)]
fn shorten_source_path(file: &str) -> &str {
    if let Some(idx) = file.rfind("crates/") {
        return &file[idx..];
    }
    if let Some(idx) = file.rfind("src/") {
        return &file[idx..];
    }
    file
}

impl Instance {
    pub(crate) fn is_inspector_active(&self, state: &Runtime<()>) -> bool {
        self.inspector
            .as_ref()
            .is_some_and(|reg| reg.binding.enabled.read(state).unwrap_or(false))
    }

    pub(crate) fn capture_inspector_baseline(&mut self, id: NodeId) -> Result<bool> {
        if self.inspector_saved.contains_key(&id) {
            return Ok(true);
        }
        let Some(body) = self.bodies.get(&id) else {
            return Ok(false);
        };
        let (item_style, width_limits, height_limits) = self.scene.inspect_item_state(id)?;
        let entry = self.scene.inspect_entry(id, None);
        let (padding, border, margin, flex) = entry
            .as_ref()
            .map(|e| (e.body.padding, e.body.border, e.body.margin, e.body.flex))
            .unwrap_or((Edges::default(), Edges::default(), Edges::default(), None));
        let saved = SavedInspectorNode {
            local_visible: body.local_visible,
            opacity: body.opacity,
            z_index: body.z_index,
            background: body.inspect_save_background(),
            border_paint: body.inspect_save_border(),
            corner_radii: body.corner_radii,
            overflow_clip: body.overflow_clip,
            item_style,
            width_limits,
            height_limits,
            padding,
            border,
            margin,
            flex,
        };
        self.inspector_saved.insert(id, saved);
        Ok(true)
    }

    pub(crate) fn apply_inspector_override(
        &mut self,
        id: NodeId,
        ov: &InspectorStyleOverride,
    ) -> Result<()> {
        if !self.capture_inspector_baseline(id)? {
            return Ok(());
        }
        let saved = &self.inspector_saved[&id];
        let mut item_style = saved.item_style;
        if let Some(w) = ov.width {
            item_style.preferred.width = self.units.dimension(w)?;
        }
        if let Some(h) = ov.height {
            item_style.preferred.height = self.units.dimension(h)?;
        }
        if let Some(grow) = ov.flex_grow {
            item_style.grow = grow.max(0.0);
        }
        if let Some(shrink) = ov.flex_shrink {
            item_style.shrink = shrink.max(0.0);
        }
        if let Some(align_self) = ov.align_self {
            item_style.align_self = align_self;
        }
        let target_clip = match ov.overflow_clip {
            Some((x, y)) => crate::layout::OverflowClip { x, y },
            None => saved.overflow_clip,
        };
        item_style.overflow_clip = target_clip;

        let mut width_limits = saved.width_limits;
        if ov.min_width.is_some() || ov.max_width.is_some() {
            let mut lim = width_limits.unwrap_or(crate::layout::AxisLimits {
                min: None,
                max: None,
                extra: Pixels::default(),
            });
            if let Some(min_w) = ov.min_width {
                lim.min = self.units.dimension(min_w)?;
            }
            if let Some(max_w) = ov.max_width {
                lim.max = self.units.dimension(max_w)?;
            }
            width_limits = (lim.min.is_some() || lim.max.is_some()).then_some(lim);
        }

        let mut height_limits = saved.height_limits;
        if ov.min_height.is_some() || ov.max_height.is_some() {
            let mut lim = height_limits.unwrap_or(crate::layout::AxisLimits {
                min: None,
                max: None,
                extra: Pixels::default(),
            });
            if let Some(min_h) = ov.min_height {
                lim.min = self.units.dimension(min_h)?;
            }
            if let Some(max_h) = ov.max_height {
                lim.max = self.units.dimension(max_h)?;
            }
            height_limits = (lim.min.is_some() || lim.max.is_some()).then_some(lim);
        }

        self.scene
            .set_inspect_item_state(id, item_style, width_limits, height_limits)?;

        let target_border_widths = ov.border_width.unwrap_or(saved.border);
        let target_radii = ov.border_radius.unwrap_or(saved.corner_radii);
        let edit = LayoutInspectEdit {
            padding: Some(ov.padding.unwrap_or(saved.padding)),
            border: Some(target_border_widths),
            margin: Some(ov.margin.unwrap_or(saved.margin)),
            flex_direction: ov
                .flex_direction
                .or_else(|| saved.flex.map(|f| f.direction)),
            flex_wrap: ov.flex_wrap.or_else(|| saved.flex.map(|f| f.wrap)),
            gap: ov.gap.or_else(|| saved.flex.map(|f| f.gap)),
            cross_gap: ov.cross_gap.or_else(|| saved.flex.map(|f| f.cross_gap)),
            align_items: ov.align_items.or_else(|| saved.flex.map(|f| f.align_items)),
            justify_content: ov
                .justify_content
                .or_else(|| saved.flex.map(|f| f.justify_content)),
        };
        self.scene.apply_inspect_edit(id, &edit)?;

        let target_visible = ov.visible.unwrap_or(saved.local_visible);
        let target_opacity = ov.opacity.unwrap_or(saved.opacity).clamp(0.0, 1.0);
        let target_z = ov.z_index.unwrap_or(saved.z_index);
        let saved_bg = saved.background.clone();
        let saved_border = saved.border_paint.clone();

        let next_border = if ov.border_width.is_some()
            || ov.border_color.is_some()
            || ov.border_radius.is_some()
        {
            let has_any_width = target_border_widths.top.get() > 0.0
                || target_border_widths.right.get() > 0.0
                || target_border_widths.bottom.get() > 0.0
                || target_border_widths.left.get() > 0.0;
            match ov.border_color {
                Some(None) => None,
                Some(Some(color)) => {
                    let widths = if has_any_width {
                        target_border_widths
                    } else {
                        Edges::all(crate::px(1.0))
                    };
                    let mut bp = crate::style::BorderPaint::solid(crate::px(1.0), color);
                    bp.widths = widths;
                    bp.radii = target_radii;
                    Some(Rc::new(bp))
                }
                None => {
                    if let Some(existing) = saved_border.as_deref() {
                        if has_any_width {
                            let mut bp = existing.clone();
                            bp.widths = target_border_widths;
                            bp.radii = target_radii;
                            Some(Rc::new(bp))
                        } else {
                            None
                        }
                    } else if has_any_width {
                        let mut bp =
                            crate::style::BorderPaint::solid(crate::px(1.0), crate::rgb(0x64748b));
                        bp.widths = target_border_widths;
                        bp.radii = target_radii;
                        Some(Rc::new(bp))
                    } else {
                        None
                    }
                }
            }
        } else {
            saved_border
        };

        let mut needs_pointer_invalidation = false;
        let mut visibility_changed = false;
        if let Some(body) = self.bodies.get_mut(&id) {
            let was_group = body.is_group();
            if body.opacity != target_opacity {
                body.opacity = target_opacity;
            }
            if body.z_index != target_z {
                body.z_index = target_z;
                needs_pointer_invalidation = true;
            }
            if body.overflow_clip != target_clip {
                body.overflow_clip = target_clip;
                needs_pointer_invalidation = true;
            }
            body.corner_radii = target_radii;
            body.inspect_set_border(next_border);
            if body.is_group() != was_group {
                needs_pointer_invalidation = true;
            }
            match ov.background {
                Some(Some(color)) => body.inspect_set_solid_background(color),
                Some(None) => body.inspect_clear_background(),
                None => body.inspect_restore_background(saved_bg),
            }
            if body.local_visible != target_visible {
                body.local_visible = target_visible;
                visibility_changed = true;
            }
        }
        if visibility_changed {
            self.propagate_inspector_visibility(id)?;
            needs_pointer_invalidation = true;
        }
        self.repaints.borrow_mut().invalidate(id);
        if needs_pointer_invalidation {
            self.pointer.invalidate_geometry();
        }
        Ok(())
    }

    pub(crate) fn restore_inspector_override(&mut self, id: NodeId) -> Result<()> {
        let Some(saved) = self.inspector_saved.remove(&id) else {
            return Ok(());
        };
        if !self.bodies.contains_key(&id) {
            return Ok(());
        }
        self.scene.set_inspect_item_state(
            id,
            saved.item_style,
            saved.width_limits,
            saved.height_limits,
        )?;
        let edit = LayoutInspectEdit {
            padding: Some(saved.padding),
            border: Some(saved.border),
            margin: Some(saved.margin),
            flex_direction: saved.flex.map(|f| f.direction),
            flex_wrap: saved.flex.map(|f| f.wrap),
            gap: saved.flex.map(|f| f.gap),
            cross_gap: saved.flex.map(|f| f.cross_gap),
            align_items: saved.flex.map(|f| f.align_items),
            justify_content: saved.flex.map(|f| f.justify_content),
        };
        self.scene.apply_inspect_edit(id, &edit)?;

        let mut visibility_changed = false;
        if let Some(body) = self.bodies.get_mut(&id) {
            body.opacity = saved.opacity;
            body.z_index = saved.z_index;
            body.corner_radii = saved.corner_radii;
            body.overflow_clip = saved.overflow_clip;
            body.inspect_set_border(saved.border_paint);
            body.inspect_restore_background(saved.background);
            if body.local_visible != saved.local_visible {
                body.local_visible = saved.local_visible;
                visibility_changed = true;
            }
        }
        if visibility_changed {
            self.propagate_inspector_visibility(id)?;
        }
        self.repaints.borrow_mut().invalidate(id);
        self.pointer.invalidate_geometry();
        Ok(())
    }

    pub(crate) fn restore_all_inspector_overrides(&mut self) -> Result<()> {
        let ids: Vec<NodeId> = self.inspector_saved.keys().copied().collect();
        for id in ids {
            self.restore_inspector_override(id)?;
        }
        self.inspector_applied.clear();
        Ok(())
    }

    fn propagate_inspector_visibility(&mut self, root: NodeId) -> Result<()> {
        let parent_visible = self
            .scene
            .parent(root)?
            .and_then(|p| self.bodies.get(&p))
            .is_none_or(|b| b.visible);
        let mut stack = vec![(root, parent_visible)];
        while let Some((id, pv)) = stack.pop() {
            let Some(body) = self.bodies.get_mut(&id) else {
                continue;
            };
            let next_vis = body.local_visible && pv;
            if body.visible != next_vis {
                body.visible = next_vis;
                if next_vis {
                    self.visible_nodes += 1;
                } else {
                    self.visible_nodes = self.visible_nodes.saturating_sub(1);
                }
                self.repaints.borrow_mut().invalidate(id);
            }
            for child in self.scene.children(id)? {
                stack.push((child, next_vis));
            }
        }
        Ok(())
    }
}
