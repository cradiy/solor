//! View-local pointer input, capture and accepted-frame hit testing.
mod frame;
mod hover;
mod routing;
mod scroll;
mod scroll_rows;
mod velocity;
pub(crate) use scroll::{CaretScrollKey, ScrollAxes, TrackedScroll};
pub use scroll::{ScrollHandle, ScrollMetrics};
pub use velocity::PointerVelocityTracker;

use crate::{
    Context, Result,
    layout::{Origin, Size},
    platform::SurfaceRect,
};
pub use frame::PointerFrame;
pub(crate) use frame::{GroupEvent, PaintEntry};
pub(crate) use routing::PointerRouter;

/// Lifecycle phase delivered to an ancestor [`crate::Node::on_touch_pan`] coordinator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TouchPanPhase {
    /// Initial primary touch contact started inside this subtree.
    Start,
    /// Touch contact moved since the previous sample.
    Move,
    /// Touch contact lifted normally.
    End,
    /// Touch contact was cancelled, interrupted by a second contact, or lost on deactivation.
    Cancel,
}

/// Touch gesture sample delivered to an ancestor [`crate::Node::on_touch_pan`] coordinator.
#[derive(Clone, Copy, Debug)]
pub struct TouchPanEvent {
    /// Current view-local pointer sample.
    pub sample: PointerSample,
    /// Current gesture phase.
    pub phase: TouchPanPhase,
    /// View-local origin where this touch contact started.
    pub start: Origin,
    /// Logical-pixel movement since the previous sample (`current - previous`).
    pub delta: ScrollDelta,
}

/// Decision returned by an ancestor [`crate::Node::on_touch_pan`] coordinator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TouchPanResponse {
    /// Yield this contact to children and built-in touch scrolling.
    Ignore,
    /// Keep observing this contact without cancelling presses or blocking taps yet.
    Pending,
    /// Exclusively claim this contact, cancelling active uncaptured presses and suppressing built-in touch scroll.
    Claim,
}

type TouchPanHandler = Box<dyn Fn(&TouchPanEvent, &mut Context<'_>) -> Result<TouchPanResponse>>;

/// Touch-fling deceleration and velocity thresholds for built-in touch scrolling.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TouchFlingConfig {
    /// Whether releasing an active touch scroll starts fling momentum.
    pub enabled: bool,
    /// Exponential velocity damping constant in `1 / s`. Higher values stop sooner.
    pub friction_per_sec: f32,
    /// Minimum release speed in logical pixels per second required to start a fling.
    pub min_velocity: f32,
    /// Speed in logical pixels per second below which an active fling settles and stops.
    pub stop_velocity: f32,
    /// Maximum initial fling velocity magnitude along each axis in logical pixels per second.
    pub max_velocity: f32,
}

impl TouchFlingConfig {
    /// Default exponential velocity damping constant in `1 / s`.
    pub const DEFAULT_FRICTION_PER_SEC: f32 = 2.2;
    /// Default minimum release velocity in logical pixels per second to trigger fling momentum.
    pub const DEFAULT_MIN_VELOCITY: f32 = 60.0;
    /// Default velocity threshold in logical pixels per second at which fling settles.
    pub const DEFAULT_STOP_VELOCITY: f32 = 12.0;
    /// Default maximum clamped initial fling velocity per axis in logical pixels per second.
    pub const DEFAULT_MAX_VELOCITY: f32 = 6000.0;

    /// Returns a configuration with touch fling momentum disabled while keeping direct touch scrolling active.
    pub const fn disabled() -> Self {
        Self {
            enabled: false,
            friction_per_sec: Self::DEFAULT_FRICTION_PER_SEC,
            min_velocity: Self::DEFAULT_MIN_VELOCITY,
            stop_velocity: Self::DEFAULT_STOP_VELOCITY,
            max_velocity: Self::DEFAULT_MAX_VELOCITY,
        }
    }

    /// Sets [`Self::friction_per_sec`] in `1 / s` (must be finite and strictly positive).
    pub const fn with_friction(mut self, friction_per_sec: f32) -> Self {
        self.friction_per_sec = friction_per_sec;
        self
    }

    /// Sets [`Self::min_velocity`] in logical pixels per second.
    pub const fn with_min_velocity(mut self, min_velocity: f32) -> Self {
        self.min_velocity = min_velocity;
        self
    }

    /// Sets [`Self::stop_velocity`] in logical pixels per second.
    pub const fn with_stop_velocity(mut self, stop_velocity: f32) -> Self {
        self.stop_velocity = stop_velocity;
        self
    }

    /// Sets [`Self::max_velocity`] in logical pixels per second.
    pub const fn with_max_velocity(mut self, max_velocity: f32) -> Self {
        self.max_velocity = max_velocity;
        self
    }

    /// Validates that damping and velocity bounds are finite and consistent.
    pub fn validate(&self) -> Result<()> {
        anyhow::ensure!(
            self.friction_per_sec.is_finite() && self.friction_per_sec > 0.0,
            "touch fling friction must be finite and greater than zero"
        );
        anyhow::ensure!(
            self.min_velocity.is_finite() && self.min_velocity >= 0.0,
            "touch fling minimum velocity must be finite and non-negative"
        );
        anyhow::ensure!(
            self.stop_velocity.is_finite() && self.stop_velocity > 0.0,
            "touch fling stop velocity must be finite and greater than zero"
        );
        anyhow::ensure!(
            self.max_velocity.is_finite() && self.max_velocity >= self.min_velocity,
            "touch fling maximum velocity must be finite and at least minimum velocity"
        );
        anyhow::ensure!(
            self.stop_velocity <= self.max_velocity,
            "touch fling stop velocity must not exceed maximum velocity"
        );
        Ok(())
    }
}

impl Default for TouchFlingConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            friction_per_sec: Self::DEFAULT_FRICTION_PER_SEC,
            min_velocity: Self::DEFAULT_MIN_VELOCITY,
            stop_velocity: Self::DEFAULT_STOP_VELOCITY,
            max_velocity: Self::DEFAULT_MAX_VELOCITY,
        }
    }
}

#[derive(Default)]
pub(crate) struct TouchFlingOverride {
    pub(crate) config: Option<crate::style::Property<TouchFlingConfig>>,
    pub(crate) friction: Option<crate::style::Property<f32>>,
}

impl TouchFlingOverride {
    pub(crate) fn validate(&self, state: &crate::state::Runtime<()>) -> Result<()> {
        if let Some(config) = &self.config {
            config.read(state)?.validate()?;
        }
        if let Some(friction) = &self.friction {
            let value = friction.read(state)?;
            anyhow::ensure!(
                value.is_finite() && value > 0.0,
                "touch fling friction must be finite and greater than zero"
            );
        }
        Ok(())
    }
}

/// Identity supplied by the host, unique among simultaneous pointers in a view.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PointerId(pub u64);

/// Input device that produced a positioned sample.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerKind {
    /// Mouse or trackpad cursor.
    Mouse,
    /// Individual touch contact.
    Touch,
    /// Stylus.
    Pen,
}

/// Button that changed in a down or up event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerButton {
    /// Primary mouse action, touch contact or pen tip.
    Primary,
    /// Secondary mouse or pen action.
    Secondary,
    /// Middle mouse button.
    Middle,
    /// Additional button identified by the host.
    Other(u16),
}

/// Keyboard modifiers held when the sample was produced.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Modifiers {
    /// Shift is held.
    pub shift: bool,
    /// Control is held.
    pub control: bool,
    /// Alt or Option is held.
    pub alt: bool,
    /// Super or Command is held.
    pub meta: bool,
}

impl Modifiers {
    /// Returns whether the host's primary editing shortcut modifier (`Cmd` on Apple hosts,
    /// `Ctrl` elsewhere) is held.
    pub fn secondary(self) -> bool {
        if crate::keyboard::uses_command_modifier() {
            self.meta
        } else {
            self.control
        }
    }

    /// Returns [`Modifiers`] with only the host's primary editing shortcut modifier set.
    pub fn secondary_key() -> Self {
        let command = crate::keyboard::uses_command_modifier();
        Self {
            meta: command,
            control: !command,
            ..Default::default()
        }
    }

    /// Returns whether an editing shortcut (`A/C/X/V/Z/Y/Enter/Home/End`) uses the host's
    /// secondary modifier exclusively (without the opposite Control/Meta key or Alt).
    pub fn is_secondary_shortcut(self) -> bool {
        if crate::keyboard::uses_command_modifier() {
            self.meta && !self.control && !self.alt
        } else {
            self.control && !self.meta && !self.alt
        }
    }

    /// Returns whether word-level navigation/deletion (`Option` on Apple hosts, `Ctrl` elsewhere)
    /// is active without conflicting modifiers.
    pub fn is_word_modifier(self) -> bool {
        if crate::keyboard::uses_command_modifier() {
            self.alt && !self.meta && !self.control
        } else {
            self.control && !self.meta && !self.alt
        }
    }

    /// Returns whether Apple-style line/document jump (`Cmd` + Arrow/Backspace/Delete) is active.
    pub fn is_line_modifier(self) -> bool {
        crate::keyboard::uses_command_modifier() && self.meta && !self.control && !self.alt
    }
}

/// A pointer sample in view-local logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointerSample {
    /// Pointer within the receiving view.
    pub id: PointerId,
    /// Source device type.
    pub kind: PointerKind,
    /// Position relative to the view origin.
    pub position: Origin,
    /// Modifiers at sample time.
    pub modifiers: Modifiers,
}

/// Scroll distance in logical pixels. Positive values move right and down.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScrollDelta {
    /// Horizontal distance.
    pub x: crate::Pixels,
    /// Vertical distance.
    pub y: crate::Pixels,
}

/// Physical mouse location in an element's accepted content box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HoverPosition {
    /// Logical coordinates relative to the content origin. Padding lies outside the content.
    pub position: Origin,
    /// Logical dimensions of the content box used by the paint callback.
    pub size: Size,
}

/// Scroll delivered to a listener on the hit branch of the accepted frame.
#[derive(Clone, Copy, Debug)]
pub struct ScrollEvent {
    /// Location and bounds in the listening element's accepted frame.
    pub pointer: PointerEvent,
    /// Logical distance available to this listener after descendants have handled their share.
    pub delta: ScrollDelta,
}

/// Lifecycle phase of a pinch zoom gesture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PinchPhase {
    /// A pinch gesture started.
    Start,
    /// Relative scale changed during an active pinch gesture.
    Update,
    /// The pinch gesture completed normally.
    End,
    /// The host cancelled the active pinch gesture.
    Cancel,
}

/// Pinch zoom delivered to a listener on the hit branch of the accepted frame.
#[derive(Clone, Copy, Debug)]
pub struct PinchEvent {
    /// Focal point, modifiers, and bounds in the listening element's accepted frame.
    pub pointer: PointerEvent,
    /// Multiplicative scale factor relative to the previous sample (`1.0` = unchanged,
    /// `> 1.0` zooms in, `< 1.0` zooms out). Always finite and positive.
    pub scale: f32,
    /// Lifecycle phase of this gesture sample.
    pub phase: PinchPhase,
}

/// Normalized input sent by a platform adapter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PointerInput {
    /// A button was pressed.
    Down(PointerSample, PointerButton),
    /// A wheel or trackpad scrolled at this position.
    Scroll(PointerSample, ScrollDelta),
    /// A pinch zoom gesture at this position with a relative multiplicative scale factor.
    Pinch {
        /// Focal point and modifiers in view-local logical pixels.
        sample: PointerSample,
        /// Multiplicative scale factor relative to the previous sample (`1.0` = unchanged).
        scale: f32,
        /// Lifecycle phase of the pinch gesture.
        phase: PinchPhase,
    },
    /// The pointer moved.
    Move(PointerSample),
    /// A button was released.
    Up(PointerSample, PointerButton),
    /// The pointer left the view; an existing capture can continue.
    Leave(PointerId),
    /// The host lost the sequence, including any capture.
    Cancel(PointerId),
}

/// Positioned input delivered in the recipient's accepted border box.
#[derive(Clone, Copy, Debug)]
pub struct PointerEvent {
    /// Original view-local sample.
    pub sample: PointerSample,
    /// Changed button on press or release.
    pub button: Option<PointerButton>,
    bounds: SurfaceRect,
    local_bounds: SurfaceRect,
    inv_transform: Option<crate::Transform2D>,
    padding: crate::styled_body::ContentInsets,
}

impl PointerEvent {
    /// Identifies the pointer producing this event.
    pub fn pointer_id(&self) -> PointerId {
        self.sample.id
    }
    /// Returns the position relative to the recipient's pre-transform border-box origin.
    pub fn local_position(&self) -> Origin {
        let pos = self.inv_transform.map_or(self.sample.position, |inv| {
            inv.map_point(self.sample.position)
        });
        Origin {
            x: pos.x - self.local_bounds.origin.x,
            y: pos.y - self.local_bounds.origin.y,
        }
    }
    /// Returns the recipient's enclosing border box in view coordinates from the accepted frame.
    pub fn bounds(&self) -> SurfaceRect {
        self.bounds
    }
    /// Position relative to the content origin used by the recipient's paint callback.
    /// Points in the padding or outside the box during capture can lie outside the content.
    pub fn content_position(&self) -> Origin {
        let local = self.local_position();
        Origin {
            x: local.x - self.padding.origin.x,
            y: local.y - self.padding.origin.y,
        }
    }
    /// Content dimensions used for drawing in the accepted frame, excluding padding.
    pub fn content_size(&self) -> Size {
        self.padding.content_size(self.local_bounds.size)
    }
    /// Whether the changed button represents the primary action.
    pub fn is_primary_action(&self) -> bool {
        self.button == Some(PointerButton::Primary)
    }
}

/// State access and capture requests during a pointer-down callback.
pub struct PointerDownContext<'a> {
    context: Context<'a>,
    capture: bool,
}

impl PointerDownContext<'_> {
    /// Captures this pointer for the recipient if the callback completes successfully.
    pub fn capture_pointer(&mut self) {
        self.capture = true;
    }
}

/// Consumer for explicit scroll handoff. Return the signed distance actually used.
pub trait ScrollTarget {
    /// Apply up to the supplied distance on each axis.
    fn consume_scroll(&self, delta: ScrollDelta, cx: &mut Context<'_>) -> Result<ScrollDelta>;
}

impl ScrollTarget for ScrollHandle {
    fn consume_scroll(&self, delta: ScrollDelta, _: &mut Context<'_>) -> Result<ScrollDelta> {
        self.scroll_by(delta)
    }
}

impl ScrollTarget for crate::ListScrollHandle {
    fn consume_scroll(&self, delta: ScrollDelta, cx: &mut Context<'_>) -> Result<ScrollDelta> {
        Ok(ScrollDelta {
            x: crate::px(0.),
            y: crate::px(self.scroll_by_px(delta.y.get(), cx)? as f32),
        })
    }
}

/// Origin of the current scroll step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ScrollPhase {
    /// Host-provided scroll input, including trackpads.
    Wheel,
    /// A finger is moving on the surface.
    Drag,
    /// A decaying touch fling after release.
    Fling {
        /// End-of-step scroll velocity in logical pixels per second, in delta order.
        velocity: [f32; 2],
    },
}

/// State access and event routing during a scroll callback.
pub struct ScrollContext<'a> {
    context: Context<'a>,
    phase: ScrollPhase,
    stopped: bool,
    available: ScrollDelta,
    remaining: Option<ScrollDelta>,
}

impl ScrollContext<'_> {
    /// Whether this step came from the host, a finger, or a fling.
    pub fn phase(&self) -> ScrollPhase {
        self.phase
    }

    /// Prevents any excess from reaching an ancestor after local scrolling.
    pub fn stop_propagation(&mut self) {
        self.stopped = true;
    }

    /// Sends the available distance to a specific viewport instead of its ancestors.
    /// Each call forwards only what earlier targets left unconsumed.
    pub fn forward_to(&mut self, target: &impl ScrollTarget) -> Result<()> {
        let delta = self.remaining.unwrap_or(self.available);
        self.available = delta;
        if delta != ScrollDelta::default() {
            let used = target.consume_scroll(delta, &mut self.context)?;
            let remaining = ScrollDelta {
                x: delta.x - used.x,
                y: delta.y - used.y,
            };
            self.propagate_remaining(remaining)?;
            self.available = remaining;
        }
        self.stop_propagation();
        Ok(())
    }

    /// Passes the available delta to this element's viewport, then any remainder to its parent.
    pub fn propagate(&mut self) {
        self.remaining = Some(self.available);
    }

    /// Forwards the unconsumed distance after this callback succeeds. Each signed component
    /// must be between zero and the corresponding received delta. A zero remainder ends delivery.
    /// The last successful propagation request in a callback determines what is forwarded.
    pub fn propagate_remaining(&mut self, remaining: ScrollDelta) -> Result<()> {
        let within = |received: crate::Pixels, part: crate::Pixels| {
            (received.get().min(0.0)..=received.get().max(0.0)).contains(&part.get())
        };
        anyhow::ensure!(
            within(self.available.x, remaining.x) && within(self.available.y, remaining.y),
            "scroll remainder outside the received delta"
        );
        self.remaining = Some(remaining);
        Ok(())
    }
}

/// State access and propagation control during a pinch callback.
pub struct PinchContext<'a> {
    context: Context<'a>,
    propagate: bool,
}

impl PinchContext<'_> {
    /// Forwards this pinch event to the next listening ancestor after the callback succeeds.
    ///
    /// By default, handling a pinch event consumes it and stops propagation, which also lets
    /// embedded hosts such as the browser suppress default page zoom.
    pub fn propagate(&mut self) {
        self.propagate = true;
    }
}

impl_event_context!(PointerDownContext);
impl_event_context!(ScrollContext);
impl_event_context!(PinchContext);

type HoverHandler = Box<dyn Fn(bool, &mut Context<'_>) -> Result<()>>;

type HoverPositionHandler = Box<dyn Fn(Option<HoverPosition>, &mut Context<'_>) -> Result<()>>;

type DownHandler = Box<dyn Fn(&PointerEvent, &mut PointerDownContext<'_>) -> Result<()>>;
type PositionHandler = Box<dyn Fn(&PointerEvent, &mut Context<'_>) -> Result<()>>;
type FileDropHandler = Box<dyn Fn(&[std::path::PathBuf], &mut Context<'_>) -> Result<()>>;
type FileHandleDropHandler = Box<dyn Fn(&[solor_io::FileHandle], &mut Context<'_>) -> Result<()>>;
pub(crate) type ScrollHandler = Box<dyn Fn(&ScrollEvent, &mut ScrollContext<'_>) -> Result<()>>;
pub(crate) type PinchHandler = Box<dyn Fn(&PinchEvent, &mut PinchContext<'_>) -> Result<()>>;
type CancelHandler = Box<dyn Fn(PointerId, &mut Context<'_>) -> Result<()>>;

#[derive(Default)]
pub(crate) struct Handlers {
    pub(crate) back: Option<Box<crate::back::Handler>>,
    pub(crate) focus_handle: Option<crate::FocusHandle>,
    pub(crate) anchor_handle: Option<crate::AnchorHandle>,
    pub(crate) text_input: Option<crate::text::TextInputBinding>,
    pub(crate) text_input_handler: Option<crate::text::TextInputEventHandler>,
    pub(crate) text_input_action: Option<crate::text::TextInputActionHandler>,
    pub(crate) tab_stop: Option<crate::style::Property<bool>>,
    pub(crate) tab_index: Option<crate::style::Property<i32>>,
    pub(crate) tab_group: Option<crate::style::Property<i32>>,
    pub(crate) focus_indicator: Option<crate::element::FocusIndicator>,
    pub(crate) padding: crate::styled_body::ContentInsets,
    pub(crate) touch_hit_slop: crate::Edges,
    pub(crate) touch_min_size: Option<Size>,
    hover: Option<HoverHandler>,
    hover_position: Option<HoverPositionHandler>,
    control: Option<crate::WindowControl>,
    pub(crate) down: Option<DownHandler>,
    pub(crate) context_menu: Option<PositionHandler>,
    moved: Option<PositionHandler>,
    scroll: Option<ScrollHandler>,
    pub(crate) scroll_remainder: Option<ScrollHandler>,
    pub(crate) pinch: Option<PinchHandler>,
    pub(crate) touch_pan: Option<TouchPanHandler>,
    pub(crate) touch_pan_exclude: bool,
    pub(crate) touch_fling: Option<TouchFlingOverride>,
    file_drop: Option<FileDropHandler>,
    file_handle_drop: Option<FileHandleDropHandler>,
    file_drop_hover: Option<HoverHandler>,
    pub(crate) up: Option<PositionHandler>,
    pub(crate) cancel: Option<CancelHandler>,
    pub(crate) key_context: Option<crate::SharedString>,
    pub(crate) actions: Vec<crate::keyboard::ActionHandler>,
    pub(crate) shortcuts: Vec<crate::keyboard::ShortcutHandler>,
    pub(crate) key_down: Option<crate::keyboard::KeyDownHandler>,
    pub(crate) key_up: Option<crate::keyboard::KeyHandler>,
    pub(crate) click: Option<crate::element::EventHandler>,
    pub(crate) focus: Option<crate::element::EventHandler>,
    pub(crate) blur: Option<crate::element::EventHandler>,
    pub(crate) focus_visible: Option<HoverHandler>,
    pub(crate) focus_within: Option<HoverHandler>,
    pub(crate) focus_within_visible: Option<HoverHandler>,
    pub(crate) hit_predicate: Option<Box<dyn Fn() -> bool>>,
}

impl Handlers {
    fn window_control(&self, fixed_size: bool) -> Option<crate::WindowControl> {
        use crate::WindowControl::{Resize, ToggleMaximize};
        self.control
            .filter(|control| !fixed_size || !matches!(control, Resize(_) | ToggleMaximize))
    }

    fn handles_pointer(&self) -> bool {
        self.down.is_some()
            || self.moved.is_some()
            || self.up.is_some()
            || self.cancel.is_some()
            || self.click.is_some()
            || self.control.is_some()
    }
}

macro_rules! event_handlers {
    ($($(#[$doc:meta])* $name:ident => $slot:ident ($event:ty, $cx:ty);)+) => {$(
        $(#[$doc])*
        pub fn $name(mut self, handler: impl Fn($event, $cx) -> Result<()> + 'static) -> Self {
            let slot = &mut self.handlers.get_or_insert_with(Default::default).$slot;
            *slot = match slot.take() {
                Some(prev) => Some(Box::new(move |event, cx| {
                    prev(event, cx)?;
                    handler(event, cx)
                })),
                None => Some(Box::new(handler)),
            };
            self
        }
    )+};
}
macro_rules! window_controls {
    ($($(#[$doc:meta])* $method:ident => $control:ident;)+) => {$(
        $(#[$doc])*
        pub fn $method(self) -> Self {
            self.window_control(crate::WindowControl::$control)
        }
    )+};
}

impl<E: crate::Element> crate::Node<E> {
    window_controls! {
        /// Starts a native window drag on primary press.
        window_drag_region => Drag;
        /// Requests window closure on a completed click.
        window_close_button => Close;
        /// Minimizes the window on a completed click.
        window_minimize_button => Minimize;
        /// Switches this window's native decorations on or off on a completed click.
        window_decorations_toggle => ToggleDecorations;
        /// Toggles maximization on a completed click.
        window_maximize_button => ToggleMaximize;
    }

    /// Starts an interactive window resize from the given edge or corner on primary press.
    pub fn window_resize_region(self, edge: crate::ResizeEdge) -> Self {
        self.window_control(crate::WindowControl::Resize(edge))
    }

    /// Assigns a native window operation to this element. Interactive children receive their own input.
    pub fn window_control(mut self, control: crate::WindowControl) -> Self {
        self.handlers.get_or_insert_with(Default::default).control = Some(control);
        self
    }

    /// Registers an ancestor touch-pan coordinator for uncaptured single-finger touch gestures
    /// starting within this subtree.
    ///
    /// Return [`TouchPanResponse::Pending`] while awaiting a slop threshold so taps on buttons
    /// keep working, [`TouchPanResponse::Claim`] to take exclusive ownership and cancel active
    /// uncaptured presses, or [`TouchPanResponse::Ignore`] to yield to built-in touch scrolling.
    pub fn on_touch_pan(
        mut self,
        handler: impl Fn(&TouchPanEvent, &mut Context<'_>) -> Result<TouchPanResponse> + 'static,
    ) -> Self {
        self.handlers.get_or_insert_with(Default::default).touch_pan = Some(Box::new(handler));
        self
    }

    /// Excludes this subtree from ancestor [`Self::on_touch_pan`] gesture interception when `excluded` is `true`.
    pub fn touch_pan_exclude(mut self, excluded: bool) -> Self {
        self.handlers
            .get_or_insert_with(Default::default)
            .touch_pan_exclude = excluded;
        self
    }

    /// Overrides touch-fling momentum configuration for touch scrolls owned by this subtree.
    ///
    /// Accepts a fixed [`TouchFlingConfig`] or a reactive [`Signal<TouchFlingConfig>`](crate::Signal).
    /// Unconfigured descendants inherit this override until another ancestor or [`Ui`](crate::Ui)
    /// default applies.
    pub fn touch_fling(
        mut self,
        config: impl Into<crate::style::Property<TouchFlingConfig>>,
    ) -> Self {
        self.handlers
            .get_or_insert_with(Default::default)
            .touch_fling = Some(TouchFlingOverride {
            config: Some(config.into()),
            friction: None,
        });
        self
    }

    /// Overrides the touch-fling damping constant (`1 / s`) for touch scrolls owned by this subtree.
    ///
    /// Accepts a finite positive `f32` or a reactive [`Signal<f32>`](crate::Signal), preserving any
    /// inherited or attached [`TouchFlingConfig`] velocity bounds and enabled flag.
    pub fn touch_fling_friction(
        mut self,
        friction_per_sec: impl Into<crate::style::Property<f32>>,
    ) -> Self {
        self.handlers
            .get_or_insert_with(Default::default)
            .touch_fling
            .get_or_insert_with(Default::default)
            .friction = Some(friction_per_sec.into());
        self
    }

    /// Handles a key press while focus is on this element or a descendant.
    ///
    /// Events bubble from the focused element outward along ancestors within any active
    /// modal boundary until `cx.prevent_default()` is called. Multiple listeners on the same
    /// element run in registration order and stop once `cx.prevent_default()` is called.
    pub fn on_key_down(
        mut self,
        handler: impl Fn(
            &crate::keyboard::KeyEvent,
            &mut crate::keyboard::KeyDownContext<'_>,
        ) -> Result<()>
        + 'static,
    ) -> Self {
        let slot = &mut self.handlers.get_or_insert_with(Default::default).key_down;
        *slot = match slot.take() {
            Some(prev) => Some(Box::new(move |event, cx| {
                prev(event, cx)?;
                if cx.is_default_prevented() {
                    return Ok(());
                }
                handler(event, cx)
            })),
            None => Some(Box::new(handler)),
        };
        self
    }

    /// Receives the delta before built-in scrolling. A scroll container applies the delta
    /// and passes any excess to its parent. Other elements consume it unless `cx.propagate()`
    /// is called. Use `cx.propagate_remaining(...)` to forward only part of the delta.
    /// For the actual offset, use [`ScrollHandle::observe_position`].
    pub fn on_scroll(
        mut self,
        handler: impl Fn(&ScrollEvent, &mut ScrollContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.handlers.get_or_insert_with(Default::default).scroll = Some(Box::new(handler));
        self
    }

    /// Handles excess distance after this viewport scrolls. It continues to
    /// the parent unless the callback stops propagation or forwards it elsewhere.
    pub fn on_scroll_remainder(
        mut self,
        handler: impl Fn(&ScrollEvent, &mut ScrollContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.handlers
            .get_or_insert_with(Default::default)
            .scroll_remainder = Some(Box::new(handler));
        self
    }

    /// Handles trackpad or touchscreen pinch zoom gestures over this element or its descendants.
    ///
    /// Events carry the focal pointer position and a relative multiplicative `scale` factor
    /// (`1.0` = unchanged, `> 1.0` zooms in, `< 1.0` zooms out). Handling an event consumes it
    /// unless `cx.propagate()` is called.
    pub fn on_pinch(
        mut self,
        handler: impl Fn(&PinchEvent, &mut PinchContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.handlers.get_or_insert_with(Default::default).pinch = Some(Box::new(handler));
        self
    }

    event_handlers! {
        /// Handles a key release while focus is on this element or a descendant.
        ///
        /// Events bubble from the focused element outward along ancestors within any active
        /// modal boundary.
        on_key_up => key_up (&crate::keyboard::KeyEvent, &mut Context<'_>);
        /// Notifies when the first mouse enters this subtree or the last mouse leaves it.
        on_hover => hover (bool, &mut Context<'_>);
        /// Observes the most recently sampled mouse over this subtree, independently of capture.
        /// Reports changes in content coordinates or dimensions after input or frame acceptance,
        /// and reports `None` when the last mouse leaves.
        on_hover_position => hover_position (Option<HoverPosition>, &mut Context<'_>);
        /// Observes when this element becomes or ceases to be the target of an external file drag.
        /// Attach alongside `on_drop_files` or `on_file_drop` on the receiving element.
        on_file_drop_hover => file_drop_hover (bool, &mut Context<'_>);
        /// Receives local paths dropped on this element or its descendants.
        /// The nearest listening ancestor of the hit element receives the drop.
        on_file_drop => file_drop (&[std::path::PathBuf], &mut Context<'_>);
        /// Receives dropped file handles on native hosts and in the browser.
        /// The nearest compatible listening ancestor receives the drop.
        on_drop_files => file_handle_drop (&[solor_io::FileHandle], &mut Context<'_>);
        /// Handles a button press on this element. The callback can capture the pointer.
        on_pointer_down => down (&PointerEvent, &mut PointerDownContext<'_>);
        /// Handles a secondary (context menu) button press on this element or its descendants.
        /// The nearest listening ancestor receives the event without interfering with primary clicks.
        on_context_menu => context_menu (&PointerEvent, &mut Context<'_>);
        /// Handles pointer motion over this element or during its capture.
        on_pointer_move => moved (&PointerEvent, &mut Context<'_>);
        /// Handles a tracked button release at the current target or capture owner.
        on_pointer_up => up (&PointerEvent, &mut Context<'_>);
        /// Handles the loss of a live press or capture once for this pointer.
        on_pointer_cancel => cancel (PointerId, &mut Context<'_>);
    }
}
