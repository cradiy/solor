//! Component composition, retained elements and explicit update boundaries.
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

use crate::layout::Scene;
use crate::state::{BindingId, Runtime, SignalId};
use anyhow::Result;
use rustc_hash::{FxHashMap, FxHashSet};

macro_rules! impl_event_context {
    ($name:ident) => {
        impl<'a> std::ops::Deref for $name<'a> {
            type Target = crate::Context<'a>;

            fn deref(&self) -> &Self::Target {
                &self.context
            }
        }

        impl std::ops::DerefMut for $name<'_> {
            fn deref_mut(&mut self) -> &mut Self::Target {
                &mut self.context
            }
        }
    };
}

mod transition;
pub use transition::{Transition, TransitionProperty};
extern crate self as solor;

pub use solor_macros::lazy_page;

mod lazy_page;
pub use lazy_page::{LazyPage, PageRetry};

#[cfg(any(
    test,
    all(feature = "web-split", target_arch = "wasm32", target_os = "unknown")
))]
mod web_pages;

#[doc(hidden)]
pub mod __private {
    //! Implementation details for Solor's source annotations.

    #[cfg(all(feature = "web-split", target_arch = "wasm32", target_os = "unknown"))]
    pub use crate::web_pages::complete_page;
    #[cfg(all(feature = "web-split", target_arch = "wasm32", target_os = "unknown"))]
    pub use wasm_bindgen;
}

mod tasks;
pub use solor_base::Instant;
pub use solor_io::sleep;
pub use tasks::{AsyncContext, TaskHandle};
use tasks::{TaskScope, Tasks};
#[cfg(feature = "url")]
pub use url::Url;
mod assets;
mod back;
pub use assets::{AssetSource, Assets, EmbeddedSvg, ImageResource};
pub use back::{BackEdge, BackEvent, BackGesture};
mod capacity;
mod clip;
pub mod clipboard;
pub use clip::{ContentClip, RoundedClip, RoundedClips};
mod column;
mod debounce;
pub use debounce::{Debounce, debounce};
mod element;
mod fill;
#[cfg(feature = "shader")]
mod shader;
#[cfg(feature = "shader")]
pub use shader::{EffectShader, ShaderFill};
mod frame;
pub use frame::ViewFrame;
pub mod inspect;
pub use inspect::{
    InspectorBinding, InspectorBoxModel, InspectorComputedStyle, InspectorFrameStats,
    InspectorNode, InspectorNodeKind, InspectorOverrides, InspectorRect, InspectorSignalInfo,
    InspectorSnapshot, InspectorStyleOverride,
};
pub mod keyboard;
pub mod layout;
mod length;
pub mod node_store;
pub mod overlay;
pub use overlay::{
    AnchorHandle, AnchorOptions, Overlay, OverlayAlignment, OverlayPlacement, OverlayPosition,
};
mod pixels;
pub mod platform;
pub mod pointer;
pub mod raster;
mod scroll_position;
pub mod semantics;
pub use semantics::{
    Checked, LiveRegion, Orientation, Role, SemanticAction, SemanticActionKind, SemanticContext,
    SemanticHandle, SemanticNode, SemanticNodeId, SemanticTree, SemanticUpdate, SyntheticNode,
    TextRun,
};
mod shared_string;
pub mod state;
pub mod style;
mod styled_body;
/// Shared font shaping and retained text measurement.
pub mod text;
mod transform;
pub use transform::Transform2D;
pub mod tree;
mod uniform_list;
pub use uniform_list::{
    ListItems, ListScrollHandle, ScrollAlignment, VirtualList, uniform_list, variable_list,
};

pub use crate::layout::Edges;
pub use crate::{
    state::{ReadContext, Signal, SignalVec},
    tree::NodeId,
};
mod bitmap;
#[cfg(all(
    target_arch = "wasm32",
    target_os = "unknown",
    any(feature = "network", feature = "svg-raster")
))]
mod web_worker;
#[cfg(feature = "image")]
pub use bitmap::ImageFile;
#[cfg(all(feature = "network", target_arch = "wasm32", target_os = "unknown"))]
#[doc(hidden)]
pub use bitmap::web_decode::decode_in_worker as __decode_image_worker;
pub use bitmap::{
    CustomImage, DisplayImage, ImageAsset, ImageCache, ImageFill, ImageRegion, ImageRenderer,
    ImageSampling, ImageSurface, WeakImageAsset,
};
pub use element::image::{ImageBatch, ImageSource, image};
pub use element::svg::{Svg, SvgAsset, SvgSource, svg};
#[cfg(all(feature = "svg-raster", target_arch = "wasm32", target_os = "unknown"))]
#[doc(hidden)]
pub use raster::svg::web::rasterize as __rasterize_svg_worker;
mod snapshot_transition;
pub use element::{
    AnyElement, BlendMode, Bloom, BlurEdge, ChildSource, Children, CpuLayerEffect, CpuLayerPair,
    CpuSubtreeFilter, Div, Draw, Element, FillRule, FilterRegion, HostPrimitive, IntoElement,
    Label, LayerShader, LineCap, LineJoin, NavigationAction, NavigationStack, Node, PageDrag,
    PaintContext, ParentElement, Pixelate, ProgressiveBlur, RefreshMode, RefreshPolicy, Render,
    Stroke, StrokeDash, StrokeSide, TextContent, alpha_mask, bloom, div, element, layer_pair,
    pixelate, progressive_blur, subtree_filter, subtree_filter_with_params, text,
};
pub use fill::{
    Checkerboard, ColorSpace, ColorStop, DiagonalStripes, Fill, Gradient, GradientColor,
    GradientError, GradientKind, GradientMap, GradientPoint, Ink, PointGradient, Rgba,
    checkerboard, color_stop, diagonal_stripes, gradient_bottom_to_top, gradient_left_to_right,
    gradient_right_to_left, gradient_top_to_bottom, linear_gradient, rgb, rgba,
};
pub use keyboard::FocusHandle;
use length::UnitResolver;
pub use length::{AbsoluteLength, Length, percent, rem};
pub use pixels::{Pixels, px};
pub use platform::{ResizeEdge, WindowControl};
pub use pointer::{ScrollHandle, ScrollMetrics, TouchFlingConfig};
pub use scroll_position::{ListScrollPosition, ScrollAxis, ScrollPosition};
pub use shared_string::SharedString;
pub use snapshot_transition::{
    SnapshotTransition, SnapshotTransitionSpec, ease_out_cubic, snapshot_transition,
};
pub use style::{CornerCurve, Style, StyleRefinement, Styled};
pub use text::{
    FontFamily, Fonts, GenericFontFamily, TextRangeFragment, TextSelectionHandle,
    TextSelectionSnapshot, TextShaper,
};

use element::{Child, Factory, Installation, MatchEvaluator, MatchStep, MountedNode, Watch};
use styled_body::StyledBody;
use text::{Text, TextSystem};

#[cfg(test)]
#[path = "../tests/unit/mod.rs"]
mod tests;

struct Mount<'a> {
    state: &'a mut Runtime<()>,
    owned: Owned,
}

struct ContextScope {
    parent: Option<Rc<ContextScope>>,
    key: std::any::TypeId,
    value: Box<dyn std::any::Any>,
}

impl ContextScope {
    fn extend<T: 'static>(parent: Option<Rc<Self>>, value: T) -> Rc<Self> {
        Rc::new(Self {
            parent,
            key: std::any::TypeId::of::<T>(),
            value: Box::new(value),
        })
    }

    fn get<T: 'static>(&self) -> Option<&T> {
        let target = std::any::TypeId::of::<T>();
        let mut current = Some(self);
        while let Some(scope) = current {
            if scope.key == target {
                return scope.value.downcast_ref::<T>();
            }
            current = scope.parent.as_deref();
        }
        None
    }
}

#[derive(Default)]
struct Owned {
    signals: Vec<SignalId>,
    subscriptions: Option<NodeId>,
    tasks: TaskScope,
    context_scope: Option<Rc<ContextScope>>,
}

impl Owned {
    fn release_state(&mut self, state: &mut Runtime<()>) -> Result<()> {
        if let Some(target) = self.subscriptions.take() {
            state.remove_subtree(target)?;
        }
        for signal in self.signals.drain(..) {
            state.remove_signal_by_id(signal)?;
        }
        Ok(())
    }
}

impl Mount<'_> {
    fn context<'a>(&'a mut self, engine: &'a TextSystem, tasks: &'a Tasks) -> Context<'a> {
        Context {
            focus: None,
            state: self.state,
            tasks,
            engine,
            owned: Some(&mut self.owned),
        }
    }
}

impl Drop for Mount<'_> {
    fn drop(&mut self) {
        self.owned
            .release_state(self.state)
            .expect("live mount state");
    }
}

/// State access during an application operation, component mount, or event.
pub struct Context<'a> {
    focus: Option<keyboard::CallbackFocus<'a>>,
    tasks: &'a Tasks,
    engine: &'a TextSystem,
    state: &'a mut Runtime<()>,
    // Application-owned signals live with the runtime. Component scopes retire theirs together.
    owned: Option<&'a mut Owned>,
}

impl Context<'_> {
    /// Returns the UI's clipboard handle.
    pub fn clipboard(&self) -> clipboard::Clipboard {
        self.tasks.clipboard.clone()
    }

    /// Returns the primary selection independently of the copy/paste clipboard.
    pub fn primary_selection(&self) -> clipboard::Clipboard {
        self.tasks
            .primary_selection
            .get_or_init(Default::default)
            .clone()
    }

    /// Whether the host draws the caret and preedit text over the focused editor.
    pub fn host_draws_caret(&self) -> bool {
        self.engine.host_draws_caret()
    }

    /// Logical dimensions of one character cell on a fixed-grid display.
    pub fn text_cell_size(&self) -> Option<layout::Size> {
        self.engine.cell_size()
    }

    /// A font size in scalable pixels, for example `text("Name").text_size(cx.sp(16.))`.
    /// Follows system font preferences on supported hosts and uses logical pixels elsewhere.
    pub fn sp(&self, size: f32) -> style::Property<AbsoluteLength> {
        match self.tasks.font_scaler {
            Some(scaler) => {
                style::Property::from_signal(scaler, move |scale| scale(px(size)).into())
            }
            None => px(size).into(),
        }
    }

    /// Re-evaluates scalable text sizes after the host's font preferences change.
    pub fn refresh_font_scale(&mut self) -> Result<()> {
        if let Some(scaler) = self.tasks.font_scaler {
            self.notify(scaler)?;
        }
        Ok(())
    }

    /// Returns a cloneable shaper sharing this UI's fonts and bounded shaping cache.
    pub fn text_shaper(&self) -> TextShaper {
        TextShaper::from_system(self.engine.clone())
    }

    /// Shapes text using this UI's fonts for drawing a retained paragraph.
    pub fn shape_text(
        &self,
        content: impl Into<SharedString>,
        typography: &style::Typography,
        query: layout::Query,
    ) -> Result<Rc<text::Paragraph>> {
        self.shape_text_runs(content, typography, &[], query)
    }

    /// Shapes ordered font ranges together, inheriting paragraph typography in the gaps.
    /// Mixed fonts require a local shaping engine with fonts available.
    pub fn shape_text_runs(
        &self,
        content: impl Into<SharedString>,
        typography: &style::Typography,
        runs: &[text::FontRun],
        query: layout::Query,
    ) -> Result<Rc<text::Paragraph>> {
        self.engine
            .shape_text_runs(content, typography, runs, query)
    }

    /// Creates a typed signal owned by the active mount or application.
    pub fn signal<T: 'static>(&mut self, initial: T) -> Signal<T> {
        let signal = self.state.create_signal(initial);
        if let Some(owned) = &mut self.owned {
            owned.signals.push(signal.id());
        }
        signal
    }

    /// Creates a derived signal recomputed on flush when any read source changes.
    /// Owned by the current component mount (or application if outside a component).
    pub fn derived<T: PartialEq + 'static>(
        &mut self,
        compute: impl Fn(&ReadContext<'_>) -> Result<T> + 'static,
    ) -> Result<Signal<T>> {
        let owner = if self.owned.is_some() {
            Some(self.subscription_target()?)
        } else {
            None
        };
        let signal = self.state.create_derived(owner, compute)?;
        if let Some(owned) = self.owned.as_deref_mut() {
            owned.signals.push(signal.id());
        }
        Ok(signal)
    }

    /// Reads the nearest ancestor-provided context value of type `T`.
    pub fn use_context<T: 'static>(&self) -> Option<&T> {
        self.owned
            .as_deref()
            .and_then(|owned| owned.context_scope.as_deref())
            .and_then(ContextScope::get::<T>)
    }

    /// Borrows the signal's current value.
    pub fn read<T: 'static>(&self, signal: Signal<T>) -> Result<&T> {
        Ok(self.state.read(signal)?)
    }

    /// Subscribes to future changes. A batch of writes delivers the latest value once.
    /// Removing the signal, unmounting the owning element or closing the UI cancels it.
    /// Keep the returned handle to unsubscribe earlier.
    pub fn subscribe<T: 'static>(
        &mut self,
        signal: Signal<T>,
        mut changed: impl FnMut(&T) + 'static,
    ) -> Result<BindingId> {
        self.state.read(signal)?;
        let target = self.subscription_target()?;
        Ok(self
            .state
            .bind_value(signal, target, false, move |value, _| changed(value))?)
    }

    pub(crate) fn subscription_target(&mut self) -> Result<NodeId> {
        let root = self.state.tree().root();
        Ok(match &mut self.owned {
            None => root,
            Some(owner) => match owner.subscriptions {
                Some(target) => target,
                None => {
                    let target = self.state.append(root, ())?;
                    owner.subscriptions = Some(target);
                    target
                }
            },
        })
    }

    /// Cancels a live subscription, including a queued notification.
    pub fn unsubscribe(&mut self, subscription: BindingId) -> Result<()> {
        Ok(self.state.unbind(subscription)?)
    }

    /// Writes a value and queues subscribers when it differs.
    pub fn set<T: PartialEq + 'static>(&mut self, signal: Signal<T>, value: T) -> Result<()> {
        self.state.set(signal, value)?;
        Ok(())
    }

    /// Edits the stored value directly and publishes it unconditionally at the next flush.
    pub fn update_in_place<T: 'static, R>(
        &mut self,
        signal: Signal<T>,
        edit: impl FnOnce(&mut T) -> R,
    ) -> Result<R> {
        Ok(self.state.update_in_place(signal, edit)?)
    }

    /// Schedules subscribers after the application mutates shared signal data separately.
    pub fn notify<T: 'static>(&mut self, signal: Signal<T>) -> Result<()> {
        Ok(self.state.notify(signal)?)
    }

    /// Edits a clone of the value and publishes it on change.
    pub fn update<T: Clone + PartialEq + 'static>(
        &mut self,
        signal: Signal<T>,
        change: impl FnOnce(&mut T),
    ) -> Result<()> {
        let mut value = self.read(signal)?.clone();
        change(&mut value);
        self.set(signal, value)
    }
}

/// A component whose factory runs once per attachment.
pub struct Component<F>(F);

/// Declares a component using a closure.
pub fn component<E: IntoElement, F: FnOnce(&mut Context<'_>) -> E>(factory: F) -> Component<F> {
    Component(factory)
}

impl<E: IntoElement, F: FnOnce(&mut Context<'_>) -> E> Render for Component<F> {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        (self.0)(cx)
    }
}

/// Element wrapper providing a typed context value to its subtree and callbacks.
pub struct ProvideContext {
    build: Box<dyn FnOnce(Option<Rc<ContextScope>>) -> Rc<ContextScope>>,
    child: AnyElement,
}

/// Provides a context value of type `T` to `child`, its subtree, and its callbacks.
/// Nested providers of the same type shadow outer values within their subtree without affecting siblings.
pub fn provide_context<T: 'static>(value: T, child: impl IntoElement) -> ProvideContext {
    ProvideContext {
        build: Box::new(move |parent| ContextScope::extend(parent, value)),
        child: child.into_element(),
    }
}

impl IntoElement for ProvideContext {
    fn into_element(self) -> AnyElement {
        let build = self.build;
        self.child.with_mount_hook(move |cx| {
            if let Some(owned) = cx.owned.as_deref_mut() {
                owned.context_scope = Some(build(owned.context_scope.clone()));
            }
        })
    }
}

// Indices in the declaration stay fixed while live sibling indices change.
type Path = Vec<usize>;
#[derive(Clone, Copy)]
enum BranchUpdate {
    Toggle(bool),
    Match,
}
type Updates = BTreeMap<Path, BranchUpdate>;
type Pending = Rc<RefCell<HashMap<NodeId, Updates>>>;
type OverlayPending = Rc<RefCell<HashMap<NodeId, BTreeMap<Path, bool>>>>;
type OverlayPointUpdates = Rc<RefCell<HashMap<NodeId, BTreeMap<Path, layout::Origin>>>>;

enum BranchKind {
    Toggle(Factory),
    Match(MatchEvaluator),
}

struct Branch {
    target: NodeId,
    kind: BranchKind,
}

struct OverlayRegistration {
    target: NodeId,
    declarer: NodeId,
    make: Factory,
    position: OverlayPosition,
    point: Option<style::Property<layout::Origin>>,
    modal: bool,
    restore_focus: bool,
    dismiss_on_escape: bool,
    dismiss_on_outside_pointer: bool,
    consume_outside_pointer: bool,
    ignore_declarer_on_outside_pointer: bool,
    on_dismiss: Option<overlay::DismissHandler>,
    on_enter: Option<overlay::EnterHandler>,
}

struct MountedOverlay {
    path: Path,
    slot_path: Path,
    declarer: NodeId,
    slot_node: NodeId,
    content_node: NodeId,
    position: OverlayPosition,
    modal: bool,
    dismiss_on_escape: bool,
    dismiss_on_outside_pointer: bool,
    consume_outside_pointer: bool,
    ignore_declarer_on_outside_pointer: bool,
    on_dismiss: Option<overlay::DismissHandler>,
    on_enter: Option<overlay::EnterHandler>,
}

#[derive(Default)]
struct PaintState {
    #[cfg(feature = "svg-raster")]
    painted_zoom_preview: bool,
    #[cfg(any(feature = "gif", feature = "webp"))]
    image_deadlines: FxHashMap<NodeId, Instant>,
    dirty: FxHashSet<NodeId>,
    commands: FxHashMap<NodeId, frame::CachedPaint>,
    layout_epoch: u64,
}

impl PaintState {
    fn recheck_clips(&mut self) {
        self.layout_epoch = self.layout_epoch.wrapping_add(1);
    }

    fn clear_commands(&mut self) {
        self.commands.clear();
        #[cfg(any(feature = "gif", feature = "webp"))]
        self.image_deadlines.clear();
    }

    fn has_cached_paint(&self) -> bool {
        #[cfg(any(feature = "gif", feature = "webp"))]
        if !self.image_deadlines.is_empty() {
            return true;
        }
        !self.commands.is_empty()
    }

    fn forget_commands(&mut self, node: NodeId) {
        self.commands.remove(&node);
        #[cfg(any(feature = "gif", feature = "webp"))]
        self.image_deadlines.remove(&node);
    }

    fn invalidate(&mut self, node: NodeId) {
        if !self.commands.is_empty()
            && let std::collections::hash_map::Entry::Occupied(mut entry) =
                self.commands.entry(node)
            && !entry.get_mut().recycle()
        {
            entry.remove();
        }
        #[cfg(any(feature = "gif", feature = "webp"))]
        self.image_deadlines.remove(&node);
        self.dirty.insert(node);
    }

    fn shrink_if_sparse(&mut self) {
        capacity::maybe_shrink_set(&mut self.dirty);
        state::maybe_shrink_map(&mut self.commands);
        #[cfg(any(feature = "gif", feature = "webp"))]
        state::maybe_shrink_map(&mut self.image_deadlines);
    }
}

type Repaints = Rc<RefCell<PaintState>>;
type VisibilityBatch = BTreeMap<Rc<[usize]>, (NodeId, bool)>;
type VisibilityUpdates = Rc<RefCell<HashMap<ViewId, VisibilityBatch>>>;
#[derive(Clone, Copy, Default)]
pub(crate) struct InertDelta {
    pub(crate) inert: Option<bool>,
    pub(crate) back_inert: Option<bool>,
}
type InertBatch = BTreeMap<Rc<[usize]>, (NodeId, InertDelta)>;
type InertUpdates = Rc<RefCell<HashMap<ViewId, InertBatch>>>;
type FocusTrapUpdates = Rc<RefCell<HashMap<(ViewId, NodeId), bool>>>;
type SemanticUpdates = Rc<RefCell<HashSet<(ViewId, NodeId)>>>;
type Restyle = Rc<dyn Fn(&mut Instance, NodeId, &mut Runtime<()>, bool) -> Result<()>>;
type StyleUpdates = Rc<RefCell<HashMap<(ViewId, NodeId), PendingStyle>>>;

#[derive(Default)]
struct PendingStyle {
    restyle: Option<(Restyle, bool)>,
    foreground: Option<TextColorTarget>,
}

impl PendingStyle {
    fn apply(
        &mut self,
        instance: &mut Instance,
        id: NodeId,
        state: &mut Runtime<()>,
    ) -> Result<()> {
        if let Some((apply, layout)) = &self.restyle {
            apply(instance, id, state, *layout)?;
            self.restyle = None;
        }
        if let Some(target) = &self.foreground {
            target.apply(instance, id, state)?;
        }
        Ok(())
    }
}

struct TextColorTarget {
    ink: Ink,
    displayed: Signal<Ink>,
    timing: Transition,
}

impl TextColorTarget {
    fn apply(&self, instance: &mut Instance, id: NodeId, state: &mut Runtime<()>) -> Result<()> {
        let tracks = &mut instance.transitions.foregrounds;
        let ink = match (state.read(self.displayed)?, &self.ink) {
            (Ink::Solid(current), Ink::Solid(target)) => Ink::Solid(tracks.retarget_with_data(
                id,
                *current,
                *target,
                instance.bodies[&id].visible.then_some(self.timing),
                self.displayed,
            )),
            _ => {
                tracks.remove_with_data(id);
                self.ink.clone()
            }
        };
        state.set(self.displayed, ink)?;
        Ok(())
    }
}

#[derive(Clone)]
enum ContentUpdate {
    InputText(Signal<text::TextInputState>),
    StyledText(Signal<text::StyledText>),
    Text(Signal<SharedString>),
    PropertyText(crate::style::Property<SharedString>),
    Image(Signal<ImageAsset>),
    ImageRegion(Signal<ImageFill>),
    #[cfg(feature = "network")]
    RemoteImage(Signal<Option<ImageAsset>>),
    Svg(Signal<SvgAsset>, bool),
    SvgName(crate::style::Property<SharedString>, bool),
    CustomImage(Signal<CustomImage>),
}
type ContentUpdates = Rc<RefCell<HashMap<(ViewId, NodeId), ContentUpdate>>>;

type MountedNodes = FxHashMap<NodeId, MountedNode>;

struct Instance {
    engine: TextSystem,
    focus_targets: HashMap<FocusHandle, NodeId>,
    anchor_targets: HashMap<AnchorHandle, NodeId>,
    semantic_targets: HashMap<SemanticHandle, NodeId>,
    focused: Option<NodeId>,
    keyboard_active: bool,
    show_focus_indicator: bool,
    focus_generation: Rc<std::cell::Cell<u64>>,
    tab_order: Option<keyboard::TabOrder>,
    active_focus_traps: Vec<NodeId>,
    pending_focus_restore: Vec<NodeId>,
    pending_focus_request: Option<NodeId>,
    pending_auto_focus: Option<NodeId>,
    semantic_state: semantics::SemanticTracker,
    transitions: transition::Transitions,
    frame_handlers: HashMap<NodeId, element::FrameHandler>,
    scope: NodeId,
    content_root: NodeId,
    paint_reads: RefCell<Vec<SignalId>>,
    observers: RefCell<FxHashMap<NodeId, Vec<(SignalId, BindingId)>>>,
    pointer: pointer::PointerRouter,
    mouse_position: Signal<Option<layout::Origin>>,
    units: UnitResolver,
    repaints: Repaints,
    scene: Scene,
    bodies: MountedNodes,
    visible_nodes: usize,
    nodes: BTreeMap<Path, NodeId>,
    branches: BTreeMap<Path, Branch>,
    overlay_registrations: BTreeMap<Path, OverlayRegistration>,
    active_overlays: Vec<MountedOverlay>,
    back: back::Routing,
    next_overlay_id: usize,
    lists: BTreeMap<Path, uniform_list::UpdateList>,
    list_handles: HashMap<NodeId, uniform_list::ListScrollHandle>,
    tracked_scroll: HashMap<NodeId, pointer::TrackedScroll>,
    focused_caret_scroll: Option<pointer::CaretScrollKey>,
    debug_names: FxHashMap<NodeId, SharedString>,
    #[cfg(debug_assertions)]
    call_sites: FxHashMap<NodeId, &'static std::panic::Location<'static>>,
    inspector: Option<inspect::InspectorRegistration>,
    inspector_saved: FxHashMap<NodeId, inspect::SavedInspectorNode>,
    inspector_applied: inspect::InspectorOverrides,
}

struct Attachment<'a> {
    tasks: &'a Tasks,
    assets: &'a assets::Resources,
    scope: NodeId,
    state: &'a mut Runtime<()>,
    pending: &'a Pending,
    overlay_pending: &'a OverlayPending,
    overlay_point_updates: &'a OverlayPointUpdates,
    styles: &'a StyleUpdates,
    content_updates: &'a ContentUpdates,
    visibility: &'a VisibilityUpdates,
    disabled_updates: &'a VisibilityUpdates,
    inert_updates: &'a InertUpdates,
    focus_trap_updates: &'a FocusTrapUpdates,
    semantic_updates: &'a SemanticUpdates,
    snapshot_pending: &'a snapshot_transition::SnapshotPending,
    engine: &'a TextSystem,
}

impl Instance {
    fn layout_pass(&mut self, size: layout::Size) -> Result<(usize, bool)> {
        let layout_pending = self.scene.is_pending();
        let mut retained = 0;
        let track_layout = self.inspector.is_some();
        let mut raw_changed: Vec<NodeId> = Vec::new();
        let viewports = self.focused_scroll_viewports(size);
        let mut changed = self.scene.run_view(
            size,
            &mut |id, old, new| {
                let body = self.bodies.get_mut(&id).expect("mounted layout node");
                if old.origin == new.origin && old.metrics.size == new.metrics.size {
                    if body.scroll_axes == pointer::ScrollAxes::default()
                        || self
                            .pointer
                            .update_scroll_limit(id, body.scroll_axes.limit(new))
                    {
                        retained += 1;
                    }
                    return;
                }
                if body.scroll_axes != pointer::ScrollAxes::default() {
                    return;
                }
                body.reflow_box = true;
                if self.pointer.update_reflow_box(body, new) {
                    retained += 1;
                }
            },
            track_layout.then_some(&mut raw_changed),
        )?;
        if viewports.iter().any(|&(id, old)| {
            self.scene.geometry(id).is_some_and(|new| {
                let axes = self.bodies[&id].scroll_axes;
                (axes.y && new.metrics.size.height < old.height)
                    || (axes.x && new.metrics.size.width < old.width)
            })
        }) {
            self.focused_caret_scroll = None;
        }
        let layout_changed_nodes: Vec<NodeId> = if track_layout {
            raw_changed
                .into_iter()
                .filter(|id| self.bodies.get(id).is_some_and(|b| !b.inspector_ignored))
                .collect()
        } else {
            Vec::new()
        };
        changed += self.sync_anchored_overlays(size)?;
        if changed != 0 {
            self.pointer.scroll_offsets.retain(|id, offset| {
                self.scene.geometry(*id).is_none_or(|geometry| {
                    self.bodies[id].scroll_axes.clamp_offset(offset, geometry)
                })
            });
            if retained != changed || !self.pointer.try_refresh_clips(&self.bodies) {
                self.pointer.invalidate_geometry();
            }
        }
        if layout_pending || changed != 0 {
            if let Some(reg) = self.inspector.as_ref()
                && !layout_changed_nodes.is_empty()
            {
                reg.telemetry.borrow_mut().layout_changed_nodes = layout_changed_nodes;
            }
            let mut paint = self.repaints.borrow_mut();
            paint.layout_epoch = paint.layout_epoch.wrapping_add(1);
            #[cfg(any(feature = "gif", feature = "webp"))]
            {
                let PaintState {
                    commands,
                    image_deadlines,
                    ..
                } = &mut *paint;
                for (id, _) in image_deadlines.drain() {
                    commands.remove(&id);
                }
            }
            self.semantic_state.mark_structure_dirty();
        }
        Ok((changed, layout_pending || changed != 0))
    }

    pub(crate) fn refresh_anchored_overlays_if_needed(&mut self) -> Result<()> {
        if !self.active_overlays.iter().any(|ov| {
            matches!(
                ov.position,
                OverlayPosition::Anchor(_, _) | OverlayPosition::Point(_, _)
            )
        }) {
            return Ok(());
        }
        let Some(viewport) = self
            .scene
            .geometry(self.scene.root())
            .map(|g| g.metrics.size)
        else {
            return Ok(());
        };
        if self.sync_anchored_overlays(viewport)? != 0 {
            self.invalidate_geometry();
            self.semantic_state.mark_structure_dirty();
        }
        Ok(())
    }

    fn anchor_viewport_rect(&self, anchor: NodeId) -> Option<platform::SurfaceRect> {
        let anchor_geom = self.scene.geometry(anchor)?;
        let mut origin = layout::Origin::default();
        let mut current = anchor;
        let host_root = self.scene.root();
        while let Ok(Some(parent)) = self.scene.parent(current) {
            let geom = self.scene.geometry(current)?;
            origin.x += geom.origin.x;
            origin.y += geom.origin.y;
            if let Some(scroll) = self.pointer.scroll_offsets.get(&parent)
                && let Some(parent_geom) = self.scene.geometry(parent)
            {
                let limit = self.bodies[&parent].scroll_axes.limit(parent_geom);
                origin.x = origin.x - scroll.x.min(limit.width);
                origin.y = origin.y - scroll.y.min(limit.height);
            }
            if parent == host_root {
                return Some(platform::SurfaceRect {
                    origin,
                    size: anchor_geom.metrics.size,
                });
            }
            current = parent;
        }
        None
    }

    fn sync_anchored_overlays(&mut self, viewport: layout::Size) -> Result<usize> {
        if !self.active_overlays.iter().any(|ov| {
            matches!(
                ov.position,
                OverlayPosition::Anchor(_, _) | OverlayPosition::Point(_, _)
            )
        }) {
            return Ok(0);
        }
        let mut total_changed = 0;
        for _ in 0..2 {
            let mut updates: Vec<(usize, overlay::OverlaySlotLayout)> = Vec::new();
            let host = self
                .scene
                .body::<overlay::ViewportHost>(self.scene.root())?;
            for (idx, ov) in self.active_overlays.iter().enumerate() {
                let (anchor_rect, options) = match ov.position {
                    OverlayPosition::Anchor(handle, options) => {
                        let Some(&anchor_id) = self.anchor_targets.get(&handle) else {
                            continue;
                        };
                        let Some(anchor_rect) = self.anchor_viewport_rect(anchor_id) else {
                            continue;
                        };
                        (anchor_rect, options)
                    }
                    OverlayPosition::Point(origin, options) => (
                        platform::SurfaceRect {
                            origin,
                            size: layout::Size::default(),
                        },
                        options,
                    ),
                    OverlayPosition::Viewport | OverlayPosition::Centered => continue,
                };
                let overlay_size = self
                    .scene
                    .geometry(ov.content_node)
                    .or_else(|| self.scene.geometry(ov.slot_node))
                    .map(|g| g.metrics.size)
                    .unwrap_or_default();
                let next_layout =
                    overlay::resolve_anchor_layout(anchor_rect, overlay_size, viewport, &options);
                if host.placements.get(idx).copied() != Some(next_layout) {
                    updates.push((idx, next_layout));
                }
            }
            if updates.is_empty() {
                break;
            }
            self.scene
                .edit_layout::<overlay::ViewportHost>(self.scene.root(), |host| {
                    for (idx, next) in updates {
                        if let Some(slot) = host.placements.get_mut(idx) {
                            *slot = next;
                        }
                    }
                })?;
            total_changed += self.scene.run_assigned(viewport, false)?;
        }
        Ok(total_changed)
    }

    pub(crate) fn is_descendant_or_self(&self, mut node: NodeId, ancestor: NodeId) -> bool {
        loop {
            if node == ancestor {
                return true;
            }
            let Ok(Some(parent)) = self.scene.parent(node) else {
                return false;
            };
            node = parent;
        }
    }

    pub(crate) fn blocked_by_modal(&self, node: NodeId) -> bool {
        let Some(modal_index) = self.active_overlays.iter().rposition(|ov| ov.modal) else {
            return false;
        };
        !self.active_overlays[modal_index..]
            .iter()
            .any(|ov| self.is_descendant_or_self(node, ov.slot_node))
    }

    pub(crate) fn logical_key_parent(&self, id: NodeId) -> Result<Option<NodeId>> {
        if let Some(ov) = self.active_overlays.iter().find(|ov| ov.slot_node == id) {
            if ov.modal {
                return Ok(None);
            }
            return Ok(self
                .bodies
                .contains_key(&ov.declarer)
                .then_some(ov.declarer));
        }
        Ok(self.scene.parent(id)?)
    }

    fn back_overlay(&self) -> Option<&MountedOverlay> {
        self.active_overlays
            .iter()
            .rev()
            .find(|ov| ov.modal || (ov.dismiss_on_escape && ov.on_dismiss.is_some()))
    }

    pub(crate) fn has_dismissible_overlay(&self) -> bool {
        self.back_overlay()
            .is_some_and(|ov| ov.dismiss_on_escape && ov.on_dismiss.is_some())
    }

    pub(crate) fn dismiss_top_overlay_on_escape(
        &mut self,
        tasks: &Tasks,
        engine: &TextSystem,
        state: &mut Runtime<()>,
        request: &mut Option<FocusHandle>,
    ) -> Option<Result<()>> {
        let overlay = self.back_overlay().filter(|ov| ov.dismiss_on_escape)?;
        let slot_node = overlay.slot_node;
        let handler = overlay.on_dismiss.clone()?;
        let body = self.bodies.get_mut(&slot_node)?;
        Some(handler(&mut Context {
            focus: Some(self.pointer.callback_focus(self.focused, request)),
            tasks,
            engine,
            state,
            owned: Some(&mut body.owned),
        }))
    }

    pub(crate) fn handle_top_overlay_on_enter(
        &mut self,
        tasks: &Tasks,
        engine: &TextSystem,
        state: &mut Runtime<()>,
        request: &mut Option<FocusHandle>,
    ) -> Option<Result<bool>> {
        let top = self.active_overlays.last()?;
        let slot_node = top.slot_node;
        let handler = top.on_enter.as_ref()?.clone();
        let body = self.bodies.get_mut(&slot_node)?;
        Some(handler(&mut Context {
            focus: Some(self.pointer.callback_focus(self.focused, request)),
            tasks,
            engine,
            state,
            owned: Some(&mut body.owned),
        }))
    }

    pub(crate) fn handle_overlay_pointer_down(
        &mut self,
        hit_leaf: Option<NodeId>,
        tasks: &Tasks,
        engine: &TextSystem,
        state: &mut Runtime<()>,
        request: &mut Option<FocusHandle>,
    ) -> Result<bool> {
        if self.active_overlays.is_empty() {
            return Ok(false);
        }
        let count = self.active_overlays.len();
        for idx in (0..count).rev() {
            let slot_node = self.active_overlays[idx].slot_node;
            if hit_leaf.is_some_and(|leaf| self.is_descendant_or_self(leaf, slot_node)) {
                return Ok(false);
            }
            let declarer = self.active_overlays[idx].declarer;
            if self.active_overlays[idx].ignore_declarer_on_outside_pointer
                && hit_leaf.is_some_and(|leaf| self.is_descendant_or_self(leaf, declarer))
            {
                return Ok(false);
            }
            if self.active_overlays[idx].dismiss_on_outside_pointer {
                let consume = self.active_overlays[idx].modal
                    || self.active_overlays[idx].consume_outside_pointer;
                if let Some(handler) = self.active_overlays[idx].on_dismiss.as_ref()
                    && let Some(body) = self.bodies.get_mut(&slot_node)
                {
                    handler(&mut Context {
                        focus: Some(self.pointer.callback_focus(self.focused, request)),
                        tasks,
                        engine,
                        state,
                        owned: Some(&mut body.owned),
                    })?;
                }
                if consume {
                    return Ok(true);
                }
            } else if self.active_overlays[idx].modal {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn observe_paint(&self, body: &MountedNode, runtime: &mut Runtime<()>) -> Result<()> {
        let node = body.id;
        let reads = self.paint_reads.borrow();
        let mut observers = self.observers.borrow_mut();
        if reads.is_empty() && !observers.contains_key(&node) {
            return Ok(());
        }
        let bindings = observers.entry(node).or_default();
        bindings.retain(|(source, binding)| {
            if reads.contains(source) {
                true
            } else {
                // Source disposal may already have removed this binding.
                let _ = runtime.unbind(*binding);
                false
            }
        });
        for &source in reads.iter() {
            if !bindings.iter().any(|(id, _)| *id == source) {
                let binding = element::PaintSubscription::observe(
                    runtime,
                    source,
                    self.scope,
                    body,
                    &self.repaints,
                )?;
                bindings.push((source, binding));
            }
        }
        if bindings.is_empty() {
            observers.remove(&node);
        }
        Ok(())
    }

    fn unobserve_paint(&mut self, node: NodeId, state: &mut Runtime<()>) {
        self.repaints.borrow_mut().forget_commands(node);
        if let Some(bindings) = self.observers.get_mut().remove(&node) {
            for (_, binding) in bindings {
                let _ = state.unbind(binding);
            }
        }
    }

    fn invalidate_geometry(&mut self) {
        self.pointer.invalidate_geometry();
        self.repaints.borrow_mut().clear_commands();
    }

    fn apply_visibility(
        &mut self,
        updates: VisibilityBatch,
        state: &mut Runtime<()>,
        engine: &TextSystem,
        tasks: &Tasks,
    ) -> Result<()> {
        // Resolve all local declarations before propagating from parents to children.
        // A branch may have retired or replaced the mount that queued an update.
        for &(id, visible) in updates.values() {
            if let Some(body) = self.bodies.get_mut(&id) {
                body.local_visible = visible;
            }
        }
        let had_focus = self.focused;
        let mut restore_candidates = Vec::new();
        let mut pending = Vec::new();
        let mut changed = false;
        for (path, (id, _)) in updates {
            if !self.bodies.contains_key(&id) {
                continue;
            }
            let parent_visible = path
                .split_last()
                .is_none_or(|(_, path)| self.bodies[&self.nodes[path]].visible);
            pending.push((id, parent_visible));
            while let Some((id, parent_visible)) = pending.pop() {
                let body = self.bodies.get_mut(&id).expect("mounted visibility target");
                let visible = body.local_visible && parent_visible;
                if body.visible == visible {
                    continue;
                }
                body.visible = visible;
                if visible {
                    self.visible_nodes += 1;
                    if body.restore_focus && !body.inert {
                        body.saved_focus = had_focus;
                    }
                    self.sync_focus_trap(id);
                } else {
                    self.visible_nodes -= 1;
                    if let Some(handler) = self.frame_handlers.get(&id) {
                        handler.suspend();
                    }
                    if body.restore_focus
                        && let Some(saved) = body.saved_focus.take()
                    {
                        restore_candidates.push(saved);
                    }
                    self.snap_node_transitions(id, state)?;
                    self.remove_focus_trap(id);
                    if self.focused == Some(id) {
                        self.set_focus(None, false, state, engine, tasks);
                    }
                    self.unobserve_paint(id, state);
                }
                changed = true;
                self.repaints.borrow_mut().invalidate(id);
                pending.extend(self.scene.children(id)?.map(|child| (child, visible)));
            }
        }
        if changed {
            self.tab_order = None;
            for list in self.lists.values() {
                list.dirty.set(true);
            }
            self.pointer.invalidate_geometry();
            self.semantic_state.mark_structure_dirty();
            if self.focused.is_none() && !restore_candidates.is_empty() {
                self.restore_focus_if_needed(&restore_candidates, state, engine, tasks);
                if self.focused.is_none() {
                    self.pending_focus_restore.extend(restore_candidates);
                }
            }
        }
        Ok(())
    }

    fn snap_node_transitions(&mut self, id: NodeId, state: &mut Runtime<()>) -> Result<bool> {
        let Some(body) = self.bodies.get_mut(&id) else {
            return Ok(false);
        };
        let mut snapped = false;
        for dimension in layout::Dimension::ALL {
            if let Some(value) = self.transitions.dimensions.remove((id, dimension)) {
                self.scene.set_dimension(id, dimension, value)?;
                snapped = true;
            }
        }
        if let Some(gap) = self.transitions.gaps.remove(id) {
            self.scene.set_flex_gap(id, gap)?;
            snapped = true;
        }
        for factor in layout::FlexFactor::ALL {
            if let Some(value) = self.transitions.flex_factors.remove((id, factor)) {
                self.scene.set_flex_factor(id, factor, value)?;
                snapped = true;
            }
        }
        for kind in styled_body::BoxEdges::ALL {
            if let Some((value, apply)) = self.transitions.box_edges.remove_with_data((id, kind)) {
                if let Some(insets) = apply(&mut self.scene, id, kind, value)?
                    && let Some(handlers) = body.handlers.as_mut()
                {
                    handlers.padding = insets;
                }
                if kind == styled_body::BoxEdges::Border {
                    body.set_border_widths(value);
                }
                snapped = true;
            }
        }
        if let Some((target, apply)) = self.transitions.margins.remove_with_data(id) {
            apply(&mut self.scene, id, target)?;
            snapped = true;
        }
        if let Some((_, final_radii)) = self.transitions.radii.remove_with_data(id) {
            body.set_corner_radii(final_radii);
            snapped = true;
        }
        if let Some(layers) = self.transitions.shadows.remove(id) {
            body.set_shadows(layers);
            snapped = true;
        }
        if let Some((target, displayed)) = self.transitions.foregrounds.remove_with_data(id) {
            state.set(displayed, Ink::Solid(target))?;
            snapped = true;
        }
        if let Some(target) = self.transitions.opacity.remove(id) {
            body.opacity = target;
            snapped = true;
        }
        for property in TransitionProperty::COLORS {
            if let Some(color) = self.transitions.colors.remove((id, property)) {
                body.set_transition_color(property, color);
                snapped = true;
            }
        }
        for property in TransitionProperty::PAINT_LENGTHS {
            if let Some(length) = self.transitions.lengths.remove((id, property)) {
                body.set_transition_length(property, length);
                snapped = true;
            }
        }
        if let Some(position) = self.transitions.palette_position.remove(id) {
            body.set_palette_position(position);
            snapped = true;
        }
        Ok(snapped)
    }

    fn snap_subtree_transitions(&mut self, root: NodeId, state: &mut Runtime<()>) -> Result<()> {
        if !self.transitions.is_active() {
            return Ok(());
        }
        let mut stack = vec![root];
        let mut any_snapped = false;
        while let Some(id) = stack.pop() {
            if self.snap_node_transitions(id, state)? {
                self.repaints.borrow_mut().invalidate(id);
                any_snapped = true;
            }
            if let Ok(children) = self.scene.children(id) {
                stack.extend(children);
            }
        }
        if any_snapped {
            self.pointer.clear_fixed_draws();
        }
        Ok(())
    }

    fn apply_disabled(
        &mut self,
        updates: VisibilityBatch,
        state: &mut Runtime<()>,
        engine: &TextSystem,
        tasks: &Tasks,
    ) -> Result<()> {
        for &(id, disabled) in updates.values() {
            if let Some(body) = self.bodies.get_mut(&id) {
                body.local_disabled = disabled;
            }
        }
        let mut pending = Vec::new();
        let mut changed = false;
        for (path, (id, _)) in updates {
            if !self.bodies.contains_key(&id) {
                continue;
            }
            let parent_disabled = path
                .split_last()
                .is_some_and(|(_, path)| self.bodies[&self.nodes[path]].disabled);
            pending.push((id, parent_disabled));
            while let Some((id, parent_disabled)) = pending.pop() {
                let body = self.bodies.get_mut(&id).expect("mounted disabled target");
                let disabled = body.local_disabled || parent_disabled;
                if body.disabled == disabled {
                    continue;
                }
                body.disabled = disabled;
                if disabled && self.focused == Some(id) {
                    self.set_focus(None, false, state, engine, tasks);
                }
                self.mark_semantic_node_dirty(id);
                changed = true;
                pending.extend(self.scene.children(id)?.map(|child| (child, disabled)));
            }
        }
        if changed {
            self.tab_order = None;
            self.pointer.invalidate_geometry();
        }
        Ok(())
    }

    fn apply_inert(
        &mut self,
        updates: InertBatch,
        state: &mut Runtime<()>,
        engine: &TextSystem,
        tasks: &Tasks,
    ) -> Result<()> {
        for &(id, delta) in updates.values() {
            if let Some(body) = self.bodies.get_mut(&id) {
                if let Some(inert) = delta.inert {
                    body.local_inert = inert;
                }
                if let Some(back_inert) = delta.back_inert {
                    body.local_back_inert = back_inert;
                }
            }
        }
        let had_focus = self.focused;
        let mut restore_candidates = Vec::new();
        let mut pending = Vec::new();
        let mut changed = false;
        for (path, (id, _)) in updates {
            if !self.bodies.contains_key(&id) {
                continue;
            }
            let (parent_inert, parent_back_inert) =
                path.split_last().map_or((false, false), |(_, path)| {
                    let parent = &self.bodies[&self.nodes[path]];
                    (parent.inert, parent.back_inert)
                });
            pending.push((id, parent_inert, parent_back_inert));
            while let Some((id, parent_inert, parent_back_inert)) = pending.pop() {
                let body = self.bodies.get_mut(&id).expect("mounted inert target");
                let inert = body.local_inert || parent_inert;
                let back_inert = body.local_back_inert || parent_back_inert;
                if body.inert == inert && body.back_inert == back_inert {
                    continue;
                }
                let inert_changed = body.inert != inert;
                body.inert = inert;
                body.back_inert = back_inert;
                if inert_changed {
                    if inert {
                        if body.restore_focus
                            && let Some(saved) = body.saved_focus.take()
                        {
                            restore_candidates.push(saved);
                        }
                        self.remove_focus_trap(id);
                        if self.focused == Some(id) {
                            self.set_focus(None, false, state, engine, tasks);
                        }
                    } else {
                        if body.restore_focus && body.visible {
                            body.saved_focus = had_focus;
                        }
                        self.sync_focus_trap(id);
                    }
                    changed = true;
                }
                pending.extend(
                    self.scene
                        .children(id)?
                        .map(|child| (child, inert, back_inert)),
                );
            }
        }
        if changed {
            self.tab_order = None;
            self.pointer.invalidate_geometry();
            self.semantic_state.mark_structure_dirty();
            if self.focused.is_none() && !restore_candidates.is_empty() {
                self.restore_focus_if_needed(&restore_candidates, state, engine, tasks);
                if self.focused.is_none() {
                    self.pending_focus_restore.extend(restore_candidates);
                }
            }
        }
        Ok(())
    }

    fn remove_focus_trap(&mut self, id: NodeId) {
        if let Some(index) = self.active_focus_traps.iter().position(|&trap| trap == id) {
            self.active_focus_traps.remove(index);
            self.tab_order = None;
        }
    }

    fn sync_focus_trap(&mut self, id: NodeId) {
        let active = self
            .bodies
            .get(&id)
            .is_some_and(MountedNode::is_active_focus_trap);
        if active {
            if !self.active_focus_traps.contains(&id) {
                self.active_focus_traps.push(id);
                self.tab_order = None;
            }
        } else {
            self.remove_focus_trap(id);
        }
    }

    pub(crate) fn active_focus_trap(&self) -> Option<NodeId> {
        let mut current = self.focused;
        while let Some(id) = current {
            if self
                .bodies
                .get(&id)
                .is_some_and(MountedNode::is_active_focus_trap)
            {
                return Some(id);
            }
            current = self.scene.parent(id).ok().flatten();
        }
        self.active_focus_traps.iter().rev().copied().find(|id| {
            self.bodies
                .get(id)
                .is_some_and(MountedNode::is_active_focus_trap)
        })
    }

    fn restore_focus_if_needed(
        &mut self,
        candidates: &[NodeId],
        state: &mut Runtime<()>,
        engine: &TextSystem,
        tasks: &Tasks,
    ) {
        if self.focused.is_none()
            && let Some(&saved) = candidates
                .iter()
                .rev()
                .find(|id| self.bodies.get(id).is_some_and(MountedNode::can_focus))
        {
            self.set_focus(Some(saved), self.show_focus_indicator, state, engine, tasks);
        }
    }

    fn settle_pending_focus(
        &mut self,
        state: &mut Runtime<()>,
        engine: &TextSystem,
        tasks: &Tasks,
    ) {
        let restore = std::mem::take(&mut self.pending_focus_restore);
        let auto_focus = self.pending_auto_focus.take();
        if let Some(target) = self.pending_focus_request.take()
            && self.bodies.get(&target).is_some_and(MountedNode::can_focus)
            && !self.blocked_by_modal(target)
        {
            self.set_focus(Some(target), true, state, engine, tasks);
            return;
        }
        if self.focused.is_none() && !restore.is_empty() {
            self.restore_focus_if_needed(&restore, state, engine, tasks);
        }
        if let Some(target) = auto_focus
            && self.bodies.get(&target).is_some_and(MountedNode::can_focus)
            && self
                .focused
                .is_none_or(|cur| cur != target && self.is_descendant_or_self(target, cur))
        {
            self.set_focus(Some(target), false, state, engine, tasks);
        }
    }

    fn update_styled_label(
        &mut self,
        node: NodeId,
        content: impl AsRef<str> + Into<SharedString>,
        runs: Option<std::sync::Arc<text::TextRuns>>,
    ) -> Result<()> {
        let leaf = &self.scene.body::<StyledBody<Text>>(node)?.content;
        let previous = &leaf.runs;
        let same_runs = match (previous, &runs) {
            (Some(a), Some(b)) => std::sync::Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if leaf.content() != content.as_ref() || !text::TextRuns::same_fonts(previous, &runs) {
            self.scene
                .edit_leaf_content::<StyledBody<Text>>(node, |body| {
                    let leaf = &mut body.content;
                    if leaf.content() != content.as_ref() {
                        leaf.replace_content(content.into());
                    } else {
                        leaf.release_cache();
                    }
                    leaf.runs = runs;
                })?;
            self.mark_semantic_node_dirty(node);
        } else if !same_runs {
            self.scene.body_mut::<StyledBody<Text>>(node)?.content.runs = runs;
        }
        if self.bodies[&node].visible {
            self.repaints.borrow_mut().invalidate(node);
        }
        Ok(())
    }

    fn update_label(
        &mut self,
        node: NodeId,
        value: impl AsRef<str> + Into<SharedString>,
    ) -> Result<()> {
        if self.scene.body::<StyledBody<Text>>(node)?.content.content() != value.as_ref() {
            self.scene
                .edit_leaf_content::<StyledBody<Text>>(node, |body| {
                    body.content.replace_content(value.into())
                })?;
            if self.bodies[&node].visible {
                self.repaints.borrow_mut().invalidate(node);
            }
            self.mark_semantic_node_dirty(node);
        }
        Ok(())
    }

    fn dispose(self, state: &mut Runtime<()>) -> Result<()> {
        self.cancel_focused_preedit(state);
        let _ = state.remove_signal(self.mouse_position);
        for tracked in self.tracked_scroll.values() {
            tracked.detach(state);
        }
        for handle in self.lists.values().filter_map(|list| list.scroll.as_ref()) {
            handle.detach(state);
        }
        for mut node in self.bodies.into_values() {
            node.owned.release_state(state)?;
        }
        Ok(())
    }

    fn finish_attachment(
        &mut self,
        parent: NodeId,
        path: &[usize],
        watches: Vec<Watch>,
        children: Vec<Child>,
        scroll_handle: Option<ScrollHandle>,
        cx: &mut Attachment<'_>,
    ) -> Result<()> {
        if self.bodies[&parent]
            .handlers
            .as_ref()
            .is_some_and(|h| h.back.is_some())
        {
            self.back.nodes.push(parent);
        }
        if let Some(handle) = self.bodies[&parent]
            .handlers
            .as_deref()
            .and_then(|h| h.focus_handle)
        {
            match self.focus_targets.entry(handle) {
                std::collections::hash_map::Entry::Vacant(slot) => {
                    slot.insert(parent);
                }
                std::collections::hash_map::Entry::Occupied(_) => {
                    anyhow::bail!("focus handle already attached in this view")
                }
            }
        }
        if let Some(handle) = self.bodies[&parent]
            .handlers
            .as_deref()
            .and_then(|h| h.anchor_handle)
        {
            match self.anchor_targets.entry(handle) {
                std::collections::hash_map::Entry::Vacant(slot) => {
                    slot.insert(parent);
                }
                std::collections::hash_map::Entry::Occupied(_) => {
                    anyhow::bail!("anchor handle already attached in this view")
                }
            }
        }
        if let Some(handle) = self.bodies[&parent]
            .semantics
            .as_deref()
            .and_then(|s| s.handle)
        {
            match self.semantic_targets.entry(handle) {
                std::collections::hash_map::Entry::Vacant(slot) => {
                    slot.insert(parent);
                }
                std::collections::hash_map::Entry::Occupied(_) => {
                    anyhow::bail!("semantic handle already attached in this view")
                }
            }
        }
        if let Some(handle) = scroll_handle {
            self.tracked_scroll
                .insert(parent, pointer::TrackedScroll::attach(handle)?);
        }
        let snapshot_inner = self
            .bodies
            .get(&parent)
            .and_then(|node| node.snapshot_host.as_ref())
            .map(|host| Rc::clone(&host.inner));
        if let Some(inner) = snapshot_inner {
            inner.mounted.set(true);
            let target = match self.bodies[&parent].binding_target {
                Some(existing) => existing,
                None => {
                    let target = cx.state.append(cx.scope, ())?;
                    self.bodies
                        .get_mut(&parent)
                        .expect("mounted node")
                        .binding_target = Some(target);
                    target
                }
            };
            let queue = Rc::clone(cx.snapshot_pending);
            let view = ViewId(cx.scope);
            let inner_for_cb = Rc::clone(&inner);
            cx.state.register_binding(
                inner.trigger.id(),
                target,
                false,
                Box::new(move |_, _| {
                    queue
                        .borrow_mut()
                        .push((view, parent, Rc::clone(&inner_for_cb)));
                }),
            )?;
        }
        if !watches.is_empty() {
            let target = match self.bodies[&parent].binding_target {
                Some(existing) => existing,
                None => {
                    let target = cx.state.append(cx.scope, ())?;
                    self.bodies
                        .get_mut(&parent)
                        .expect("mounted node")
                        .binding_target = Some(target);
                    target
                }
            };
            let repaints = self.bodies[&parent].visible.then_some(&self.repaints);
            for watch in watches {
                watch(cx, target, parent, path, repaints)?;
            }
        }
        if self
            .bodies
            .get(&parent)
            .is_some_and(|node| node.auto_focus && node.can_focus())
        {
            if self.focused.is_none() {
                self.set_focus(Some(parent), false, cx.state, cx.engine, cx.tasks);
            } else {
                let replace_pending = match self.pending_auto_focus {
                    None => true,
                    Some(existing) => self.is_descendant_or_self(parent, existing),
                };
                if replace_pending {
                    self.pending_auto_focus = Some(parent);
                }
            }
        }
        self.register_children(parent, path, children, cx)
    }

    fn register_children(
        &mut self,
        parent: NodeId,
        path: &[usize],
        children: Vec<Child>,
        cx: &mut Attachment<'_>,
    ) -> Result<()> {
        let mut index = 0;
        for (offset, child) in children.into_iter().enumerate() {
            let mut position = path.to_vec();
            position.push(offset);
            match child {
                Child::List(update) => {
                    if let Some(handle) = update.scroll.clone() {
                        self.list_handles.insert(parent, handle);
                    }
                    self.lists.insert(path.to_vec(), update);
                }
                Child::Fixed(element) => {
                    self.insert(parent, index, &position, element, cx)?;
                    index += 1;
                }
                Child::When(open, make) => {
                    let target = cx.state.append(cx.scope, ())?;
                    let pending = cx.pending.clone();
                    let key = position.clone();
                    let scope = cx.scope;
                    if open.is_signal() {
                        if let Err(error) = open.observe_value(cx.state, target, move |value| {
                            pending
                                .borrow_mut()
                                .entry(scope)
                                .or_default()
                                .insert(key.clone(), BranchUpdate::Toggle(value));
                        }) {
                            cx.state.remove_subtree(target)?;
                            return Err(error);
                        }
                    } else if open.read(cx.state)? {
                        pending
                            .borrow_mut()
                            .entry(scope)
                            .or_default()
                            .insert(key, BranchUpdate::Toggle(true));
                    }
                    self.branches.insert(
                        position,
                        Branch {
                            target,
                            kind: BranchKind::Toggle(make),
                        },
                    );
                }
                Child::Match(matcher) => {
                    let target = cx.state.append(cx.scope, ())?;
                    let pending = cx.pending.clone();
                    let key = position.clone();
                    let scope = cx.scope;
                    if let Some(source) = matcher.source {
                        if let Err(error) = cx.state.register_binding(
                            source,
                            target,
                            true,
                            Box::new(move |_, _| {
                                pending
                                    .borrow_mut()
                                    .entry(scope)
                                    .or_default()
                                    .insert(key.clone(), BranchUpdate::Match);
                            }),
                        ) {
                            cx.state.remove_subtree(target)?;
                            return Err(error.into());
                        }
                    } else {
                        pending
                            .borrow_mut()
                            .entry(scope)
                            .or_default()
                            .insert(key, BranchUpdate::Match);
                    }
                    self.branches.insert(
                        position,
                        Branch {
                            target,
                            kind: BranchKind::Match(matcher.eval),
                        },
                    );
                }
                Child::Overlay(overlay) => {
                    let initial = overlay.open.read(cx.state)?;
                    let is_signal = overlay.open.is_signal();
                    let target = cx.state.append(cx.scope, ())?;
                    let overlay_pending = cx.overlay_pending.clone();
                    let key = position.clone();
                    let scope = cx.scope;
                    let restore_focus = overlay.restore_focus.unwrap_or(overlay.modal);
                    let consume_outside_pointer = overlay.modal
                        || overlay
                            .consume_outside_pointer
                            .unwrap_or(overlay.dismiss_on_outside_pointer);
                    if is_signal
                        && let Err(error) =
                            overlay.open.observe_value(cx.state, target, move |open| {
                                overlay_pending
                                    .borrow_mut()
                                    .entry(scope)
                                    .or_default()
                                    .insert(key.clone(), open);
                            })
                    {
                        cx.state.remove_subtree(target)?;
                        return Err(error);
                    }
                    if let Some(point_prop) = &overlay.point
                        && point_prop.is_signal()
                    {
                        let point_updates = cx.overlay_point_updates.clone();
                        let point_key = position.clone();
                        if let Err(error) =
                            point_prop
                                .clone()
                                .observe_value(cx.state, target, move |origin| {
                                    point_updates
                                        .borrow_mut()
                                        .entry(scope)
                                        .or_default()
                                        .insert(point_key.clone(), origin);
                                })
                        {
                            cx.state.remove_subtree(target)?;
                            return Err(error);
                        }
                    }
                    self.overlay_registrations.insert(
                        position.clone(),
                        OverlayRegistration {
                            target,
                            declarer: parent,
                            make: overlay.make,
                            position: overlay.position,
                            point: overlay.point,
                            modal: overlay.modal,
                            restore_focus,
                            dismiss_on_escape: overlay.dismiss_on_escape,
                            dismiss_on_outside_pointer: overlay.dismiss_on_outside_pointer,
                            consume_outside_pointer,
                            ignore_declarer_on_outside_pointer: overlay
                                .ignore_declarer_on_outside_pointer,
                            on_dismiss: overlay.on_dismiss,
                            on_enter: overlay.on_enter,
                        },
                    );
                    if initial {
                        self.reconcile_overlay(&position, true, cx)?;
                    }
                }
            }
        }
        Ok(())
    }

    fn insert(
        &mut self,
        parent: NodeId,
        index: usize,
        path: &[usize],
        element: AnyElement,
        cx: &mut Attachment<'_>,
    ) -> Result<()> {
        let mut mount = Mount {
            state: cx.state,
            owned: Owned {
                context_scope: self.bodies[&parent].owned.context_scope.clone(),
                ..Owned::default()
            },
        };
        let Installation {
            mut node,
            scroll_handle,
            on_frame,
            debug_name,
            #[cfg(debug_assertions)]
            call_site,
            inspector,
            children,
            watches,
        } = element.attach(
            &mut self.scene,
            parent,
            index,
            self.bodies[&parent].text_style.clone(),
            (self.units, cx.assets),
            &mut mount.context(cx.engine, cx.tasks),
        )?;
        node.owned = std::mem::take(&mut mount.owned);
        drop(mount);
        node.offset = *path.last().expect("child position");
        let id = node.id;
        let parent_body = &self.bodies[&parent];
        node.visible &= parent_body.visible;
        node.disabled |= parent_body.disabled;
        node.inert |= parent_body.inert;
        node.back_inert |= parent_body.back_inert;
        if node.restore_focus && node.visible && !node.inert {
            node.saved_focus = self.focused;
        }
        self.visible_nodes += usize::from(node.visible);
        self.bodies.insert(id, node);
        self.sync_focus_trap(id);
        if let Some(handler) = on_frame {
            self.frame_handlers.insert(id, handler);
        }
        if let Some(name) = debug_name {
            self.debug_names.insert(id, name);
        }
        #[cfg(debug_assertions)]
        if let Some(loc) = call_site {
            self.call_sites.insert(id, loc);
        }
        if let Some(binding) = inspector {
            self.inspector = Some(inspect::InspectorRegistration {
                owner: id,
                binding,
                telemetry: Default::default(),
            });
        }
        self.nodes.insert(path.to_vec(), id);
        self.tab_order = None;
        self.invalidate_geometry();
        self.semantic_state.mark_structure_dirty();
        if let Err(error) = self.finish_attachment(id, path, watches, children, scroll_handle, cx) {
            self.remove(path, cx)?;
            return Err(error);
        }
        Ok(())
    }

    fn remove(&mut self, path: &[usize], cx: &mut Attachment<'_>) -> Result<()> {
        let Some(&root_node) = self.nodes.get(path) else {
            return Ok(());
        };
        let keys = subtree_keys(&self.nodes, path);
        let focus_in_subtree = self
            .focused
            .is_some_and(|focused| keys.iter().any(|k| self.nodes.get(k) == Some(&focused)));
        if focus_in_subtree {
            // Unregister focus handles inside the removing subtree before firing blur so
            // blur/focus_within handlers cannot redirect focus back into a dying node, while
            // keeping the scene hierarchy and component-owned signals alive for those handlers.
            for key in &keys {
                if let Some(&id) = self.nodes.get(key)
                    && let Some(handle) = self
                        .bodies
                        .get(&id)
                        .and_then(|body| body.handlers.as_deref())
                        .and_then(|h| h.focus_handle)
                    && self.focus_targets.get(&handle) == Some(&id)
                {
                    self.focus_targets.remove(&handle);
                }
            }
            self.set_focus(None, false, cx.state, cx.engine, cx.tasks);
        }
        self.scene.unmount_subtree(root_node)?;
        self.tab_order = None;
        self.invalidate_geometry();
        self.semantic_state.mark_structure_dirty();
        for key in subtree_keys(&self.lists, path) {
            if let Some(handle) = self.lists.remove(&key).and_then(|list| list.scroll) {
                handle.detach(cx.state);
            }
        }
        // Keep this slot's subscription so a later opening can mount fresh content.
        for key in subtree_keys(&self.branches, path)
            .into_iter()
            .filter(|key| key != path)
        {
            let branch = self.branches.remove(&key).expect("registered branch");
            cx.state.remove_subtree(branch.target)?;
        }
        for key in subtree_keys(&self.overlay_registrations, path) {
            self.reconcile_overlay(&key, false, cx)?;
            if let Some(reg) = self.overlay_registrations.remove(&key) {
                cx.state.remove_subtree(reg.target)?;
            }
        }
        let restore_candidates: Vec<_> = keys
            .iter()
            .filter_map(|key| self.nodes.get(key))
            .filter_map(|id| self.bodies.get(id))
            .filter(|body| body.restore_focus)
            .filter_map(|body| body.saved_focus)
            .collect();
        // Retire children before parents so descendant cleanup runs before an enclosing
        // component scope releases its owned signals.
        for key in keys.into_iter().rev() {
            let node = self.nodes.remove(&key).expect("mounted node");
            self.retire_node(node, cx)?;
        }
        self.shrink_if_sparse();
        if self.focused.is_none() && !restore_candidates.is_empty() {
            self.restore_focus_if_needed(&restore_candidates, cx.state, cx.engine, cx.tasks);
            if self.focused.is_none() {
                self.pending_focus_restore.extend(restore_candidates);
            }
        }
        Ok(())
    }

    fn shrink_if_sparse(&mut self) {
        state::maybe_shrink_map(&mut self.bodies);
        state::maybe_shrink_map(&mut self.focus_targets);
        state::maybe_shrink_map(&mut self.anchor_targets);
        state::maybe_shrink_map(&mut self.semantic_targets);
        state::maybe_shrink_map(&mut self.frame_handlers);
        state::maybe_shrink_map(&mut self.list_handles);
        state::maybe_shrink_map(&mut self.tracked_scroll);
        state::maybe_shrink_map(&mut self.debug_names);
        #[cfg(debug_assertions)]
        state::maybe_shrink_map(&mut self.call_sites);
        state::maybe_shrink_map(&mut self.inspector_saved);
        state::maybe_shrink_map(&mut self.pointer.scroll_offsets);
        state::maybe_shrink_map(&mut self.observers.borrow_mut());
        capacity::maybe_shrink_vec(&mut self.paint_reads.borrow_mut());
        capacity::maybe_shrink_vec(&mut self.pending_focus_restore);
        capacity::maybe_shrink_vec(&mut self.active_overlays);
        capacity::maybe_shrink_vec(&mut self.back.nodes);
        capacity::maybe_shrink_vec(&mut self.inspector_applied);
        self.repaints.borrow_mut().shrink_if_sparse();
    }

    fn retire_node(&mut self, node: NodeId, cx: &mut Attachment<'_>) -> Result<()> {
        if let Some(handle) = self.bodies[&node]
            .handlers
            .as_deref()
            .and_then(|h| h.focus_handle)
            && self.focus_targets.get(&handle) == Some(&node)
        {
            self.focus_targets.remove(&handle);
        }
        if let Some(handle) = self.bodies[&node]
            .handlers
            .as_deref()
            .and_then(|h| h.anchor_handle)
            && self.anchor_targets.get(&handle) == Some(&node)
        {
            self.anchor_targets.remove(&handle);
        }
        if let Some(handle) = self.bodies[&node]
            .semantics
            .as_deref()
            .and_then(|s| s.handle)
            && self.semantic_targets.get(&handle) == Some(&node)
        {
            self.semantic_targets.remove(&handle);
        }
        self.list_handles.remove(&node);
        self.debug_names.remove(&node);
        #[cfg(debug_assertions)]
        self.call_sites.remove(&node);
        self.inspector_saved.remove(&node);
        self.inspector_applied.retain(|(id, _)| *id != node);
        if self.inspector.as_ref().is_some_and(|reg| reg.owner == node) {
            self.inspector = None;
        }
        if self.focused == Some(node) {
            self.set_focus(None, false, cx.state, cx.engine, cx.tasks);
        }
        self.remove_focus_trap(node);
        let mut node = self.bodies.remove(&node).expect("mounted body");
        self.visible_nodes -= usize::from(node.visible);
        if let Some(tracked) = self.tracked_scroll.remove(&node.id) {
            tracked.detach(cx.state);
        }
        self.pointer.retire(node.id);
        if node.handlers.as_ref().is_some_and(|h| h.back.is_some()) {
            self.back.nodes.retain(|&id| id != node.id);
        }
        self.frame_handlers.remove(&node.id);
        self.transitions.remove(node.id);
        self.unobserve_paint(node.id, cx.state);
        self.repaints.borrow_mut().dirty.remove(&node.id);
        if let Some(target) = node.binding_target {
            cx.state.remove_subtree(target)?;
            cx.styles.borrow_mut().remove(&(ViewId(cx.scope), node.id));
            cx.content_updates
                .borrow_mut()
                .remove(&(ViewId(cx.scope), node.id));
            cx.focus_trap_updates
                .borrow_mut()
                .remove(&(ViewId(cx.scope), node.id));
            cx.semantic_updates
                .borrow_mut()
                .remove(&(ViewId(cx.scope), node.id));
        }
        node.owned.release_state(cx.state)
    }

    fn insert_at_path(
        &mut self,
        path: &Path,
        element: AnyElement,
        cx: &mut Attachment<'_>,
    ) -> Result<()> {
        let (&offset, parent_path) = path.split_last().expect("child position");
        let parent = self.nodes[parent_path];
        // Live children stay sorted by their immutable declaration offsets.
        let mut index = 0;
        let mut end = self.scene.children(parent)?.len();
        while index < end {
            let mid = index + (end - index) / 2;
            let child = self
                .scene
                .children(parent)?
                .nth(mid)
                .expect("live child index");
            if self.bodies[&child].offset < offset {
                index = mid + 1;
            } else {
                end = mid;
            }
        }
        self.insert(parent, index, path, element, cx)
    }

    fn reconcile(
        &mut self,
        path: &Path,
        update: BranchUpdate,
        cx: &mut Attachment<'_>,
    ) -> Result<()> {
        match update {
            BranchUpdate::Toggle(open) => {
                let Some(branch) = self.branches.get(path) else {
                    return Ok(());
                };
                let BranchKind::Toggle(make) = &branch.kind else {
                    return Ok(());
                };
                if self.nodes.contains_key(path) == open {
                    return Ok(());
                }
                if !open {
                    return self.remove(path, cx);
                }
                let element = make();
                self.insert_at_path(path, element, cx)
            }
            BranchUpdate::Match => {
                let is_mounted = self.nodes.contains_key(path);
                let step = {
                    let Some(branch) = self.branches.get_mut(path) else {
                        return Ok(());
                    };
                    let BranchKind::Match(matcher) = &mut branch.kind else {
                        return Ok(());
                    };
                    matcher(cx.state, is_mounted)?
                };
                match step {
                    MatchStep::Unchanged => Ok(()),
                    MatchStep::Unmount => self.remove(path, cx),
                    MatchStep::Replace(element) => {
                        if is_mounted {
                            self.remove(path, cx)?;
                        }
                        self.insert_at_path(path, element, cx)
                    }
                }
            }
        }
    }

    fn reconcile_overlay(
        &mut self,
        path: &Path,
        open: bool,
        cx: &mut Attachment<'_>,
    ) -> Result<()> {
        let active_index = self.active_overlays.iter().position(|ov| ov.path == *path);
        if active_index.is_some() == open {
            return Ok(());
        }
        if !open {
            let idx = active_index.expect("active overlay");
            let mounted = self.active_overlays.remove(idx);
            self.scene
                .edit_layout::<overlay::ViewportHost>(self.scene.root(), |host| {
                    if idx < host.placements.len() {
                        host.placements.remove(idx);
                    }
                })?;
            return self.remove(&mounted.slot_path, cx);
        }
        let Some(reg) = self.overlay_registrations.get(path) else {
            return Ok(());
        };
        let declarer = reg.declarer;
        let position = match (reg.position, &reg.point) {
            (OverlayPosition::Point(_, options), Some(point_prop)) => {
                OverlayPosition::Point(point_prop.read(cx.state)?, options)
            }
            (position, _) => position,
        };
        let modal = reg.modal;
        let restore_focus = reg.restore_focus;
        let dismiss_on_escape = reg.dismiss_on_escape;
        let dismiss_on_outside_pointer = reg.dismiss_on_outside_pointer;
        let consume_outside_pointer = reg.consume_outside_pointer;
        let ignore_declarer_on_outside_pointer = reg.ignore_declarer_on_outside_pointer;
        let on_dismiss = reg.on_dismiss.clone();
        let on_enter = reg.on_enter.clone();
        let element = (reg.make)();

        let declarer_scope = self
            .bodies
            .get(&declarer)
            .and_then(|body| body.owned.context_scope.clone());
        let saved_focus = restore_focus.then_some(self.focused).flatten();
        if modal && self.focused.is_some() {
            self.set_focus(None, false, cx.state, cx.engine, cx.tasks);
        }

        let host_root = self.scene.root();
        let slot_node = self.scene.mount(host_root, overlay::OverlaySlot)?;
        self.scene
            .edit_layout::<overlay::ViewportHost>(host_root, |host| {
                host.placements.push(position.into());
            })?;
        self.bodies.insert(
            slot_node,
            MountedNode::overlay_slot(slot_node, modal, restore_focus, saved_focus, declarer_scope),
        );
        self.visible_nodes += 1;
        self.sync_focus_trap(slot_node);

        let overlay_id = self.next_overlay_id;
        self.next_overlay_id += 1;
        let slot_path = vec![usize::MAX, overlay_id];
        let content_path = vec![usize::MAX, overlay_id, 0];
        self.nodes.insert(slot_path.clone(), slot_node);

        let prev_auto_focus = self.pending_auto_focus.take();
        if let Err(error) = self.insert(slot_node, 0, &content_path, element, cx) {
            self.pending_auto_focus = prev_auto_focus;
            self.remove(&slot_path, cx)?;
            self.scene
                .edit_layout::<overlay::ViewportHost>(host_root, |host| {
                    host.placements.pop();
                })?;
            return Err(error);
        }
        if let Some(target) = self.pending_auto_focus.take() {
            let keep_existing = self.focused.is_some_and(|cur| {
                self.is_descendant_or_self(cur, slot_node)
                    && !self.is_descendant_or_self(target, cur)
            });
            if !keep_existing && self.bodies.get(&target).is_some_and(MountedNode::can_focus) {
                self.set_focus(Some(target), false, cx.state, cx.engine, cx.tasks);
            }
        } else {
            self.pending_auto_focus = prev_auto_focus;
        }
        let content_node = self.nodes[&content_path];
        self.active_overlays.push(MountedOverlay {
            path: path.clone(),
            slot_path,
            declarer,
            slot_node,
            content_node,
            position,
            modal,
            dismiss_on_escape,
            dismiss_on_outside_pointer,
            consume_outside_pointer,
            ignore_declarer_on_outside_pointer,
            on_dismiss,
            on_enter,
        });
        self.tab_order = None;
        self.invalidate_geometry();
        self.semantic_state.mark_structure_dirty();
        Ok(())
    }
}

fn subtree_keys<V>(map: &BTreeMap<Path, V>, path: &[usize]) -> Vec<Path> {
    map.range(path.to_vec()..)
        .map(|(key, _)| key)
        .take_while(|key| key.starts_with(path))
        .cloned()
        .collect()
}

/// Identifies a mounted component tree within its UI.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ViewId(NodeId);

/// Owns the application signals and its mounted component trees.
#[derive(Default)]
pub struct Ui {
    tasks: Tasks,
    assets: assets::Resources,
    touch_fling: pointer::TouchFlingConfig,
    keymap: HashMap<keyboard::Shortcut, Vec<keyboard::BoundAction>>,
    binding_sequence: u64,
    state: tasks::UiState,
    engine: TextSystem,
    instances: HashMap<ViewId, Instance>,
    pending: Pending,
    overlay_pending: OverlayPending,
    overlay_point_updates: OverlayPointUpdates,
    styles: StyleUpdates,
    content_updates: ContentUpdates,
    visibility: VisibilityUpdates,
    disabled_updates: VisibilityUpdates,
    inert_updates: InertUpdates,
    focus_trap_updates: FocusTrapUpdates,
    semantic_updates: SemanticUpdates,
    snapshot_pending: snapshot_transition::SnapshotPending,
    snapshot_after_layout: Vec<(ViewId, NodeId, Rc<snapshot_transition::SnapshotInner>)>,
}

impl Ui {
    /// Creates a UI that discovers system fonts on first use of text.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a UI using an application's registered fonts and language preferences.
    pub fn with_fonts(fonts: Fonts) -> Self {
        Self {
            engine: TextSystem::with_fonts(fonts),
            ..Self::default()
        }
    }

    /// Creates a UI using this font as its primary family in an isolated font collection.
    pub fn with_font(bytes: Vec<u8>) -> Result<Self> {
        let mut fonts = Fonts::empty();
        let name = fonts.add_font(bytes)?;
        fonts.set_default_family(&name)?;
        Ok(Self::with_fonts(fonts))
    }

    /// Supplies the native host's interface font for first use of system text.
    /// Already shaped views retain their font settings.
    pub fn set_system_font_provider(&mut self, provider: fn() -> Option<String>) {
        self.engine.set_platform_family(Some(provider));
    }

    /// Returns a cloneable shaper sharing this UI's fonts and bounded shaping cache.
    pub fn text_shaper(&self) -> TextShaper {
        TextShaper::from_system(self.engine.clone())
    }

    /// Releases rebuildable shaping caches and shrinks sparse internal tables after a visible
    /// window goes idle.
    pub fn trim_idle_caches(&mut self) {
        self.engine.clear_recent_shapes();
        self.engine.clear_shaped_cache();
        self.state.get_mut().shrink_if_sparse();
        for instance in self.instances.values_mut() {
            instance.shrink_if_sparse();
        }
        state::maybe_shrink_map(&mut self.pending.borrow_mut());
        state::maybe_shrink_map(&mut self.overlay_pending.borrow_mut());
        state::maybe_shrink_map(&mut self.overlay_point_updates.borrow_mut());
        state::maybe_shrink_map(&mut self.styles.borrow_mut());
        state::maybe_shrink_map(&mut self.content_updates.borrow_mut());
        state::maybe_shrink_map(&mut self.visibility.borrow_mut());
        state::maybe_shrink_map(&mut self.disabled_updates.borrow_mut());
        state::maybe_shrink_map(&mut self.inert_updates.borrow_mut());
        state::maybe_shrink_map(&mut self.focus_trap_updates.borrow_mut());
        capacity::maybe_shrink_set(&mut self.semantic_updates.borrow_mut());
    }

    /// Releases rebuildable shaping caches and shrinks sparse internal tables while a window is
    /// hidden or minimized.
    pub fn trim_hidden_caches(&mut self) {
        self.trim_idle_caches();
    }

    /// Uses the font's missing glyph when registered fonts cannot cover a character.
    ///
    /// Enabled by default on `Ui`; call this after [`Ui::reject_missing_glyphs`] to
    /// restore placeholder fallback.
    pub fn use_missing_glyph_placeholders(&mut self) {
        self.engine.use_missing_glyph_placeholders();
    }

    /// Rejects layouts when any character lacks coverage in the configured fonts, returning
    /// `"glyph unavailable"` instead of substituting a placeholder.
    pub fn reject_missing_glyphs(&mut self) {
        self.engine.reject_missing_glyphs();
    }

    /// Set before mounting views when the host draws the caret and handles preedit locally.
    pub fn set_host_draws_caret(&mut self, external: bool) {
        self.engine.set_host_draws_caret(external);
    }

    /// Installs the host's scalable-to-logical font size conversion before mounting views.
    pub fn set_font_scaler(&mut self, scale: impl Fn(Pixels) -> Pixels + 'static) -> Result<()> {
        let scale: tasks::FontScaler = Box::new(scale);
        if let Some(scaler) = self.tasks.font_scaler {
            self.context()
                .update_in_place(scaler, |value| *value = scale)?;
        } else {
            self.tasks.font_scaler = Some(self.context().signal(scale));
        }
        Ok(())
    }

    /// Installs host text layout before mounting views. Registered and isolated fonts
    /// use their own metrics unless the host requires native metrics.
    pub fn set_default_platform_text(&mut self, text: Rc<dyn text::PlatformText>) {
        self.engine.set_platform_text(text);
    }

    /// Returns the default touch-fling momentum configuration used by views without an override.
    pub fn touch_fling(&self) -> TouchFlingConfig {
        self.touch_fling
    }

    /// Configures the default touch-fling momentum parameters for views without a container override.
    pub fn set_touch_fling(&mut self, config: TouchFlingConfig) -> Result<()> {
        config.validate()?;
        self.touch_fling = config;
        Ok(())
    }

    /// Sets the default touch-fling damping constant (`1 / s`) while preserving velocity bounds and
    /// enabled state.
    pub fn set_touch_fling_friction(&mut self, friction_per_sec: f32) -> Result<()> {
        let next = self.touch_fling.with_friction(friction_per_sec);
        next.validate()?;
        self.touch_fling = next;
        Ok(())
    }

    /// Renders once and attaches the declaration. Flush to initialize conditional children.
    pub fn mount(&mut self, item: impl Render) -> Result<ViewId> {
        self.mount_with_rem_size(item, px(16.0))
    }

    /// Attaches a view with its own positive, finite logical-pixel basis for rem lengths.
    pub fn mount_with_rem_size(&mut self, item: impl Render, rem_size: Pixels) -> Result<ViewId> {
        self.mount_view(item, rem_size, true)
    }

    fn mount_view(
        &mut self,
        item: impl Render,
        rem_size: Pixels,
        keyboard_active: bool,
    ) -> Result<ViewId> {
        let units = UnitResolver::new(rem_size)?;
        let mut mount = Mount {
            state: self.state.get_mut(),
            owned: Owned::default(),
        };
        let mut cx = mount.context(&self.engine, &self.tasks);
        let item = item.render(&mut cx).into_element();
        let mut scene = Scene::new(overlay::ViewportHost::default());
        let host_root = scene.root();
        let Installation {
            node: mut root_node,
            scroll_handle,
            on_frame,
            debug_name,
            #[cfg(debug_assertions)]
            call_site,
            inspector,
            children,
            watches,
        } = item.attach_root(&mut scene, host_root, &mut cx, (units, &self.assets))?;
        let scope = mount.state.append(mount.state.tree().root(), ())?;
        root_node.owned = std::mem::take(&mut mount.owned);
        drop(mount);
        let root = root_node.id;
        let mouse_position = self.state.get_mut().create_signal(None::<layout::Origin>);
        let mut instance = Instance {
            engine: self.engine.clone(),
            focus_targets: HashMap::new(),
            anchor_targets: HashMap::new(),
            semantic_targets: HashMap::new(),
            focused: None,
            keyboard_active,
            show_focus_indicator: false,
            focus_generation: Rc::default(),
            tab_order: None,
            active_focus_traps: Vec::new(),
            pending_focus_restore: Vec::new(),
            pending_focus_request: None,
            pending_auto_focus: None,
            semantic_state: Default::default(),
            transitions: Default::default(),
            frame_handlers: on_frame
                .into_iter()
                .map(|handler| (root, handler))
                .collect(),
            scope,
            content_root: root,
            paint_reads: Default::default(),
            observers: Default::default(),
            pointer: Default::default(),
            mouse_position,
            units,
            repaints: Repaints::default(),
            scene,
            visible_nodes: 1 + usize::from(root_node.visible),
            bodies: MountedNodes::from_iter([
                (host_root, MountedNode::host_root(host_root)),
                (root, root_node),
            ]),
            nodes: BTreeMap::from([(Vec::new(), root)]),
            branches: BTreeMap::new(),
            overlay_registrations: BTreeMap::new(),
            active_overlays: Vec::new(),
            back: back::Routing::default(),
            next_overlay_id: 0,
            lists: BTreeMap::new(),
            list_handles: HashMap::new(),
            tracked_scroll: HashMap::new(),
            focused_caret_scroll: None,
            debug_names: debug_name.into_iter().map(|name| (root, name)).collect(),
            #[cfg(debug_assertions)]
            call_sites: call_site.into_iter().map(|loc| (root, loc)).collect(),
            inspector: inspector.map(|binding| inspect::InspectorRegistration {
                owner: root,
                binding,
                telemetry: Default::default(),
            }),
            inspector_saved: FxHashMap::default(),
            inspector_applied: Vec::new(),
        };
        let mut cx = Attachment {
            tasks: &self.tasks,
            assets: &self.assets,
            scope,
            state: self.state.get_mut(),
            pending: &self.pending,
            overlay_pending: &self.overlay_pending,
            overlay_point_updates: &self.overlay_point_updates,
            styles: &self.styles,
            content_updates: &self.content_updates,
            visibility: &self.visibility,
            disabled_updates: &self.disabled_updates,
            inert_updates: &self.inert_updates,
            focus_trap_updates: &self.focus_trap_updates,
            semantic_updates: &self.semantic_updates,
            snapshot_pending: &self.snapshot_pending,
            engine: &self.engine,
        };
        instance.sync_focus_trap(root);
        if let Err(error) =
            instance.finish_attachment(root, &[], watches, children, scroll_handle, &mut cx)
        {
            cx.state.remove_subtree(scope)?;
            instance.dispose(cx.state)?;
            return Err(error);
        }
        let view = ViewId(scope);
        self.instances.insert(view, instance);
        Ok(view)
    }

    /// Opens an application-owned state context.
    pub fn context(&mut self) -> Context<'_> {
        Context {
            focus: None,
            tasks: &self.tasks,
            state: self.state.get_mut(),
            engine: &self.engine,
            owned: None,
        }
    }

    /// Dispatches to the registered handler and reports whether it ran.
    pub fn click(&mut self, scope: ViewId, target: NodeId) -> Result<bool> {
        let Some(instance) = self.instances.get_mut(&scope) else {
            return Ok(false);
        };
        let Some(node) = instance.bodies.get_mut(&target) else {
            return Ok(false);
        };
        if !node.visible || node.disabled || node.inert {
            return Ok(false);
        }
        let Some(click) = node.handlers.as_deref().and_then(|h| h.click.as_ref()) else {
            return Ok(false);
        };
        let mut request = None;
        click(&mut Context {
            focus: Some(
                instance
                    .pointer
                    .callback_focus(instance.focused, &mut request),
            ),
            tasks: &self.tasks,
            state: self.state.get_mut(),
            engine: &self.engine,
            owned: Some(&mut node.owned),
        })?;
        instance.apply_focus_request(request, self.state.get_mut(), &self.engine, &self.tasks);
        Ok(true)
    }

    /// Whether bindings are queued for the next flush, including work retained for retry.
    pub fn has_pending_bindings(&self) -> bool {
        self.state.borrow().pending_count() != 0
            || !self.pending.borrow().is_empty()
            || !self.overlay_pending.borrow().is_empty()
            || !self.overlay_point_updates.borrow().is_empty()
            || !self.styles.borrow().is_empty()
            || !self.content_updates.borrow().is_empty()
            || !self.visibility.borrow().is_empty()
            || !self.disabled_updates.borrow().is_empty()
            || !self.inert_updates.borrow().is_empty()
            || !self.focus_trap_updates.borrow().is_empty()
            || !self.semantic_updates.borrow().is_empty()
    }

    /// Applies structural, visibility, label and paint bindings. Returns the number of branch positions visited.
    pub fn flush(&mut self) -> Result<usize> {
        let mut visited = 0;
        let mut snap_subtrees: Vec<(ViewId, NodeId)> = Vec::new();
        loop {
            self.state.get_mut().flush();
            let pending_snapshots = std::mem::take(&mut *self.snapshot_pending.borrow_mut());
            if !pending_snapshots.is_empty() {
                for (view, owner, inner) in pending_snapshots {
                    let Some(action) = inner.pending.borrow_mut().take() else {
                        continue;
                    };
                    match action {
                        snapshot_transition::PendingAction::SnapOnly => {
                            snap_subtrees.push((view, owner));
                        }
                        snapshot_transition::PendingAction::Capture {
                            mut spec,
                            commit,
                            interactive,
                            progress,
                            direction,
                        } => {
                            let (has_geometry, layout_pending) =
                                self.instances.get(&view).map_or((false, false), |inst| {
                                    (
                                        inst.scene.geometry(owner).is_some(),
                                        inst.scene.is_pending(),
                                    )
                                });
                            if has_geometry
                                && layout_pending
                                && (interactive || !spec.duration.is_zero())
                            {
                                *inner.pending.borrow_mut() =
                                    Some(snapshot_transition::PendingAction::Capture {
                                        spec,
                                        commit,
                                        interactive,
                                        progress,
                                        direction,
                                    });
                                if !self.snapshot_after_layout.iter().any(|(v, o, existing)| {
                                    *v == view && *o == owner && Rc::ptr_eq(existing, &inner)
                                }) {
                                    self.snapshot_after_layout.push((view, owner, inner));
                                }
                                continue;
                            }
                            if has_geometry && (interactive || !spec.duration.is_zero()) {
                                let (old_draws, interrupted) = inner.capture(|composed| {
                                    self.record_subtree(view, owner, composed)
                                })?;
                                if interactive && direction.is_some() {
                                    spec.direction = direction;
                                }
                                let key = snapshot_transition::next_snapshot_key();
                                let initial_linear = if interactive { progress } else { 0.0 };
                                let initial_eased = if interactive {
                                    progress
                                } else {
                                    spec.eval_easing(0.0)
                                };
                                let playback = if interactive {
                                    snapshot_transition::TransitionPlayback::Interactive
                                } else {
                                    snapshot_transition::TransitionPlayback::Timed {
                                        from: 0.0,
                                        to: 1.0,
                                        started_at: crate::Instant::now(),
                                        start_time: None,
                                        duration: spec.duration,
                                        rollback: None,
                                    }
                                };
                                *inner.active.borrow_mut() =
                                    Some(snapshot_transition::ActiveSnapshot {
                                        key,
                                        old_draws,
                                        cached_second: None,
                                        interrupted,
                                        spec,
                                        playback,
                                        linear: initial_linear,
                                        eased: initial_eased,
                                    });
                                {
                                    let mut cx = self.context();
                                    commit(&mut cx)?;
                                    cx.set(inner.progress_sig, initial_linear)?;
                                    cx.set(inner.active_sig, true)?;
                                    cx.set(inner.animating_sig, !interactive)?;
                                }
                                if let Some(inst) = self.instances.get_mut(&view) {
                                    inst.repaints.borrow_mut().invalidate(owner);
                                    inst.pointer.clear_fixed_draws();
                                }
                                snap_subtrees.push((view, owner));
                            } else {
                                let mut cx = self.context();
                                commit(&mut cx)?;
                            }
                        }
                    }
                }
                continue;
            }
            let batch = std::mem::take(&mut *self.pending.borrow_mut());
            let overlay_batch = std::mem::take(&mut *self.overlay_pending.borrow_mut());
            let overlay_points = std::mem::take(&mut *self.overlay_point_updates.borrow_mut());
            if batch.is_empty() && overlay_batch.is_empty() && overlay_points.is_empty() {
                let mut failure = None;
                self.styles.borrow_mut().retain(|&(view, id), update| {
                    if let Some(instance) = self.instances.get_mut(&view)
                        && let Err(error) = update.apply(instance, id, self.state.get_mut())
                    {
                        failure.get_or_insert(error);
                        return true;
                    }
                    false
                });
                for (view, updates) in self.visibility.borrow_mut().drain() {
                    if let Some(instance) = self.instances.get_mut(&view) {
                        instance.apply_visibility(
                            updates,
                            self.state.get_mut(),
                            &self.engine,
                            &self.tasks,
                        )?;
                    }
                }
                for (view, updates) in self.disabled_updates.borrow_mut().drain() {
                    if let Some(instance) = self.instances.get_mut(&view) {
                        instance.apply_disabled(
                            updates,
                            self.state.get_mut(),
                            &self.engine,
                            &self.tasks,
                        )?;
                    }
                }
                for (view, updates) in self.inert_updates.borrow_mut().drain() {
                    if let Some(instance) = self.instances.get_mut(&view) {
                        instance.apply_inert(
                            updates,
                            self.state.get_mut(),
                            &self.engine,
                            &self.tasks,
                        )?;
                    }
                }
                for ((view, id), enabled) in self.focus_trap_updates.borrow_mut().drain() {
                    if let Some(instance) = self.instances.get_mut(&view)
                        && let Some(body) = instance.bodies.get_mut(&id)
                    {
                        body.focus_trap = enabled;
                        instance.sync_focus_trap(id);
                    }
                }
                for (view, id) in self.semantic_updates.borrow_mut().drain() {
                    if let Some(instance) = self.instances.get_mut(&view) {
                        instance.mark_semantic_node_dirty(id);
                    }
                }
                if let Some(error) = failure {
                    return Err(error);
                }
                self.flush_content_updates()?;
                if self.state.get_mut().pending_count() == 0 {
                    if !snap_subtrees.is_empty() {
                        for (view, owner) in snap_subtrees.drain(..) {
                            if let Some(instance) = self.instances.get_mut(&view) {
                                instance.snap_subtree_transitions(owner, self.state.get_mut())?;
                            }
                        }
                        if self.state.get_mut().pending_count() > 0 {
                            continue;
                        }
                    }
                    let state = self.state.get_mut();
                    for instance in self.instances.values_mut() {
                        instance.settle_pending_focus(state, &self.engine, &self.tasks);
                    }
                    return Ok(visited);
                }
                continue;
            }
            let mut failure = None;
            for (scope, updates) in batch {
                let instance = self
                    .instances
                    .get_mut(&ViewId(scope))
                    .expect("queued scope is live");
                let mut cx = Attachment {
                    tasks: &self.tasks,
                    assets: &self.assets,
                    scope,
                    state: self.state.get_mut(),
                    pending: &self.pending,
                    overlay_pending: &self.overlay_pending,
                    overlay_point_updates: &self.overlay_point_updates,
                    styles: &self.styles,
                    content_updates: &self.content_updates,
                    visibility: &self.visibility,
                    disabled_updates: &self.disabled_updates,
                    inert_updates: &self.inert_updates,
                    focus_trap_updates: &self.focus_trap_updates,
                    semantic_updates: &self.semantic_updates,
                    snapshot_pending: &self.snapshot_pending,
                    engine: &self.engine,
                };
                // Lexicographic paths apply parent removals before updates to their descendants.
                for (path, update) in updates {
                    visited += 1;
                    if let Err(error) = instance.reconcile(&path, update, &mut cx) {
                        self.pending
                            .borrow_mut()
                            .entry(scope)
                            .or_default()
                            .insert(path, update);
                        failure.get_or_insert(error);
                    }
                }
            }
            for (scope, updates) in overlay_batch {
                let instance = self
                    .instances
                    .get_mut(&ViewId(scope))
                    .expect("queued scope is live");
                let mut cx = Attachment {
                    tasks: &self.tasks,
                    assets: &self.assets,
                    scope,
                    state: self.state.get_mut(),
                    pending: &self.pending,
                    overlay_pending: &self.overlay_pending,
                    overlay_point_updates: &self.overlay_point_updates,
                    styles: &self.styles,
                    content_updates: &self.content_updates,
                    visibility: &self.visibility,
                    disabled_updates: &self.disabled_updates,
                    inert_updates: &self.inert_updates,
                    focus_trap_updates: &self.focus_trap_updates,
                    semantic_updates: &self.semantic_updates,
                    snapshot_pending: &self.snapshot_pending,
                    engine: &self.engine,
                };
                for (path, open) in updates {
                    visited += 1;
                    if let Err(error) = instance.reconcile_overlay(&path, open, &mut cx) {
                        self.overlay_pending
                            .borrow_mut()
                            .entry(scope)
                            .or_default()
                            .insert(path, open);
                        failure.get_or_insert(error);
                    }
                }
            }
            for (scope, updates) in overlay_points {
                let instance = self
                    .instances
                    .get_mut(&ViewId(scope))
                    .expect("queued scope is live");
                let mut refreshed = false;
                for (path, origin) in updates {
                    if let Some(ov) = instance
                        .active_overlays
                        .iter_mut()
                        .find(|ov| ov.path == path)
                        && let OverlayPosition::Point(_, options) = ov.position
                    {
                        ov.position = OverlayPosition::Point(origin, options);
                        refreshed = true;
                    }
                }
                if refreshed {
                    instance.refresh_anchored_overlays_if_needed()?;
                }
            }
            if let Some(error) = failure {
                return Err(error);
            }
            // A newly mounted subtree can register initial bindings in this same boundary.
        }
    }

    fn flush_content_updates(&mut self) -> Result<()> {
        let mut content_updates = self.content_updates.borrow_mut();
        if content_updates.is_empty() {
            return Ok(());
        }
        let mut failure = None;
        content_updates.retain(|&(view, id), source| {
            let instance = self.instances.get_mut(&view).expect("live content view");
            let state = self.state.get_mut();
            let result = match source {
                ContentUpdate::InputText(source) => state.read(*source).ok().map(|input| {
                    instance.update_styled_label(
                        id,
                        input.label_content().as_ref(),
                        input.display_runs(),
                    )
                }),
                ContentUpdate::StyledText(source) => state
                    .read(*source)
                    .ok()
                    .map(|value| instance.update_styled_label(id, &value.text, value.runs.clone())),
                ContentUpdate::Text(source) => state
                    .read(*source)
                    .ok()
                    .map(|value| instance.update_label(id, value)),
                ContentUpdate::PropertyText(prop) => prop
                    .read(state)
                    .ok()
                    .map(|value| instance.update_label(id, &value)),
                ContentUpdate::CustomImage(source) => state
                    .read(*source)
                    .ok()
                    .map(|value| instance.update_custom_image(id, value)),
                ContentUpdate::Svg(source, preserve_colors) => state
                    .read(*source)
                    .ok()
                    .map(|value| instance.update_svg(id, value, *preserve_colors)),
                ContentUpdate::SvgName(prop, preserve_colors) => {
                    prop.read(state).ok().map(|name| {
                        let asset = element::svg::resolve_dynamic_svg_name(&self.assets, &name);
                        instance.update_optional_svg(id, asset, *preserve_colors)
                    })
                }
                #[cfg(feature = "network")]
                ContentUpdate::RemoteImage(source) => state
                    .read(*source)
                    .ok()
                    .and_then(Option::as_ref)
                    .map(|value| instance.update_image(id, value)),
                ContentUpdate::Image(source) => state
                    .read(*source)
                    .ok()
                    .map(|value| instance.update_image(id, value)),
                ContentUpdate::ImageRegion(source) => state
                    .read(*source)
                    .ok()
                    .map(|value| instance.update_image(id, value)),
            };
            if let Some(Err(error)) = result {
                failure.get_or_insert(error);
                return true;
            }
            if matches!(
                source,
                ContentUpdate::StyledText(_)
                    | ContentUpdate::Text(_)
                    | ContentUpdate::PropertyText(_)
            ) && let Ok(body) = instance
                .scene
                .body::<styled_body::StyledBody<text::Text>>(id)
                && let Some(sel) = body.content.selection.as_ref()
            {
                sel.sync_signal(state);
            }
            false
        });
        failure.map_or(Ok(()), Err)
    }

    /// Appends nodes with outstanding signal-driven paint requests in unspecified order.
    /// Successful local recording acknowledges a node. The caller can reuse its output buffer.
    pub fn collect_repaints(&self, view: ViewId, nodes: &mut Vec<NodeId>) -> Result<()> {
        let ready = self.instance(view)?.repaints.borrow();
        nodes.extend(ready.dirty.iter().copied());
        Ok(())
    }

    /// Returns the retained root of a mounted view.
    pub fn root(&self, view: ViewId) -> Result<NodeId> {
        Ok(self.instance(view)?.content_root)
    }

    /// Returns the element holding logical focus in this view.
    pub fn focused(&self, view: ViewId) -> Result<Option<NodeId>> {
        Ok(self.instance(view)?.focused)
    }

    /// Gives focus to a visible, focusable element. An invalid request preserves existing focus.
    pub fn focus(&mut self, view: ViewId, target: NodeId) -> Result<()> {
        let instance = self
            .instances
            .get_mut(&view)
            .ok_or(tree::TreeError::InvalidNode(view.0))?;
        let body = instance
            .bodies
            .get(&target)
            .ok_or(tree::TreeError::InvalidNode(target))?;
        anyhow::ensure!(
            body.can_focus(),
            "focus requires a visible, enabled, non-inert, focusable element"
        );
        instance.set_focus(
            Some(target),
            true,
            self.state.get_mut(),
            &self.engine,
            &self.tasks,
        );
        Ok(())
    }

    /// Clears logical focus in this view.
    pub fn blur(&mut self, view: ViewId) -> Result<()> {
        let instance = self
            .instances
            .get_mut(&view)
            .ok_or(tree::TreeError::InvalidNode(view.0))?;
        instance.pending_focus_request = None;
        instance.set_focus(None, false, self.state.get_mut(), &self.engine, &self.tasks);
        Ok(())
    }

    /// Iterates over mounted direct children in layout order.
    pub fn children(
        &self,
        view: ViewId,
        parent: NodeId,
    ) -> Result<impl ExactSizeIterator<Item = NodeId> + '_> {
        Ok(self.instance(view)?.scene.children(parent)?)
    }

    fn instance(&self, view: ViewId) -> Result<&Instance> {
        self.instances
            .get(&view)
            .ok_or_else(|| crate::tree::TreeError::InvalidNode(view.0).into())
    }

    fn instance_and_state(&mut self, view: ViewId) -> Result<(&mut Instance, &mut Runtime<()>)> {
        let instance = self
            .instances
            .get_mut(&view)
            .ok_or(tree::TreeError::InvalidNode(view.0))?;
        Ok((instance, self.state.get_mut()))
    }

    /// Applies the viewport allocation, materializes visible list rows and returns the total
    /// number of geometry changes across the required layout passes.
    /// Call flush first to apply queued structural changes.
    pub fn layout(&mut self, view: ViewId, size: layout::Size) -> Result<usize> {
        self.sync_inspector_overrides(view)?;
        let track_timing = self
            .instances
            .get(&view)
            .is_some_and(|inst| inst.is_inspector_active(self.state.get_mut()));
        let layout_start = track_timing.then(crate::Instant::now);
        if track_timing
            && let Some(reg) = self
                .instances
                .get(&view)
                .and_then(|inst| inst.inspector.as_ref())
        {
            reg.telemetry.borrow_mut().layout_changed_nodes.clear();
        }
        let mut total = 0;
        let instance = loop {
            let instance = self
                .instances
                .get_mut(&view)
                .ok_or(crate::tree::TreeError::InvalidNode(view.0))?;
            let (changed, layout_changed) = instance.layout_pass(size)?;
            total += changed;
            if !instance.lists.is_empty() {
                let mut cx = Attachment {
                    tasks: &self.tasks,
                    assets: &self.assets,
                    scope: view.0,
                    state: self.state.get_mut(),
                    pending: &self.pending,
                    overlay_pending: &self.overlay_pending,
                    overlay_point_updates: &self.overlay_point_updates,
                    styles: &self.styles,
                    content_updates: &self.content_updates,
                    visibility: &self.visibility,
                    disabled_updates: &self.disabled_updates,
                    inert_updates: &self.inert_updates,
                    focus_trap_updates: &self.focus_trap_updates,
                    semantic_updates: &self.semantic_updates,
                    snapshot_pending: &self.snapshot_pending,
                    engine: &self.engine,
                };
                instance.update_lists(&mut cx, layout_changed)?;
                if instance.scene.is_pending() {
                    // Newly mounted rows may declare bindings or contain another list.
                    self.flush()?;
                    continue;
                }
                for list in instance.lists.values() {
                    if let Some(handle) = &list.scroll {
                        handle.publish(cx.state);
                    }
                }
            }
            if self.drain_deferred_snapshots(view)? {
                continue;
            }
            break self
                .instances
                .get_mut(&view)
                .ok_or(crate::tree::TreeError::InvalidNode(view.0))?;
        };
        instance.reveal_focused_caret(self.state.get_mut())?;
        if !instance.tracked_scroll.is_empty() {
            instance.update_tracked_scroll(self.state.get_mut())?;
        }
        instance.notify_list_ranges(self.state.get_mut(), &self.engine, &self.tasks)?;
        if let Some(start) = layout_start
            && let Some(reg) = self
                .instances
                .get(&view)
                .and_then(|inst| inst.inspector.as_ref())
        {
            let mut tel = reg.telemetry.borrow_mut();
            if !tel.layout_changed_nodes.is_empty() {
                tel.layout_duration_us = start.elapsed().as_micros() as u64;
            }
        }
        if self.sync_inspector(view, size)? {
            loop {
                let instance = self
                    .instances
                    .get_mut(&view)
                    .ok_or(crate::tree::TreeError::InvalidNode(view.0))?;
                let (changed, layout_changed) = instance.layout_pass(size)?;
                total += changed;
                if instance.lists.is_empty() {
                    break;
                }
                let mut cx = Attachment {
                    tasks: &self.tasks,
                    assets: &self.assets,
                    scope: view.0,
                    state: self.state.get_mut(),
                    pending: &self.pending,
                    overlay_pending: &self.overlay_pending,
                    overlay_point_updates: &self.overlay_point_updates,
                    styles: &self.styles,
                    content_updates: &self.content_updates,
                    visibility: &self.visibility,
                    disabled_updates: &self.disabled_updates,
                    inert_updates: &self.inert_updates,
                    focus_trap_updates: &self.focus_trap_updates,
                    semantic_updates: &self.semantic_updates,
                    snapshot_pending: &self.snapshot_pending,
                    engine: &self.engine,
                };
                instance.update_lists(&mut cx, layout_changed)?;
                if !instance.scene.is_pending() {
                    for list in instance.lists.values() {
                        if let Some(handle) = &list.scroll {
                            handle.publish(cx.state);
                        }
                    }
                    break;
                }
                self.flush()?;
            }
        }
        if track_timing {
            self.state.get_mut().advance_signal_epoch();
        }
        Ok(total)
    }

    fn drain_deferred_snapshots(&mut self, view: ViewId) -> Result<bool> {
        if !self
            .snapshot_after_layout
            .iter()
            .any(|(v, _, _)| *v == view)
        {
            return Ok(false);
        }
        let mut remaining = Vec::with_capacity(self.snapshot_after_layout.len());
        let mut ready = Vec::new();
        for entry in self.snapshot_after_layout.drain(..) {
            if entry.0 == view {
                if entry.2.pending.borrow().is_some() {
                    ready.push(entry);
                }
            } else {
                remaining.push(entry);
            }
        }
        self.snapshot_after_layout = remaining;
        if ready.is_empty() {
            return Ok(false);
        }
        self.snapshot_pending.borrow_mut().extend(ready);
        self.flush()?;
        Ok(self
            .instances
            .get(&view)
            .is_some_and(|instance| instance.scene.is_pending()))
    }

    /// Published geometry in parent-local coordinates after a completed layout.
    pub fn geometry(&self, view: ViewId, node: NodeId) -> Option<layout::Geometry> {
        let scene = &self.instances.get(&view)?.scene;
        if scene.is_pending() {
            return None;
        }
        scene.geometry(node)
    }

    /// Appends one node's local commands. The caller selects the nodes to repaint.
    pub fn paint(&self, view: ViewId, node: NodeId, commands: &mut Vec<Draw>) -> Result<()> {
        let instance = self.instance(view)?;
        let body = instance
            .bodies
            .get(&node)
            .ok_or(crate::tree::TreeError::InvalidNode(node))?;
        let mut state = self.state.try_borrow_mut()?;
        let start = commands.len();
        body.paint(instance, &state, None, commands)?;
        frame::wrap_group(
            commands,
            start,
            body.alpha(),
            body.gradient_map.as_ref(),
            body.blend_mode,
            None,
            None,
        );
        instance.observe_paint(body, &mut state)?;
        let mut repaints = instance.repaints.borrow_mut();
        repaints.commands.remove(&node);
        repaints.dirty.remove(&node);
        Ok(())
    }

    /// Reports whether `view` has an active overlay that responds to Escape or system back dismissal.
    pub fn has_dismissible_overlay(&self, view: ViewId) -> bool {
        self.instances
            .get(&view)
            .is_some_and(Instance::has_dismissible_overlay)
    }

    /// Dismisses the topmost dismissible overlay in `view` using the same LIFO rules as Escape.
    /// Returns `Ok(true)` when an overlay handled the dismissal.
    pub fn dismiss_top_overlay(&mut self, view: ViewId) -> Result<bool> {
        let tasks = &self.tasks;
        let engine = &self.engine;
        let (instance, state) = self
            .instances
            .get_mut(&view)
            .ok_or_else(|| anyhow::anyhow!("view is no longer mounted"))
            .map(|instance| (instance, self.state.get_mut()))?;
        let mut dismiss_request = None;
        let Some(result) =
            instance.dismiss_top_overlay_on_escape(tasks, engine, state, &mut dismiss_request)
        else {
            return Ok(false);
        };
        result?;
        instance.apply_focus_request(dismiss_request, state, engine, tasks);
        Ok(true)
    }

    /// Retires a mounted tree, its local signals and subscriptions.
    pub fn unmount(&mut self, scope: ViewId) -> Result<()> {
        self.set_window_keyboard_focus(scope, false)?;
        self.state.get_mut().remove_subtree(scope.0)?;
        self.pending.borrow_mut().remove(&scope.0);
        self.overlay_pending.borrow_mut().remove(&scope.0);
        self.overlay_point_updates.borrow_mut().remove(&scope.0);
        self.visibility.borrow_mut().remove(&scope);
        self.disabled_updates.borrow_mut().remove(&scope);
        self.inert_updates.borrow_mut().remove(&scope);
        self.focus_trap_updates
            .borrow_mut()
            .retain(|(view, _), _| *view != scope);
        self.semantic_updates
            .borrow_mut()
            .retain(|(view, _)| *view != scope);
        self.snapshot_pending
            .borrow_mut()
            .retain(|(view, _, _)| *view != scope);
        self.snapshot_after_layout
            .retain(|(view, _, _)| *view != scope);
        self.styles
            .borrow_mut()
            .retain(|(view, _), _| *view != scope);
        self.content_updates
            .borrow_mut()
            .retain(|(view, _), _| *view != scope);
        let instance = self.instances.remove(&scope).expect("live mounted scope");
        instance.dispose(self.state.get_mut())
    }
}
