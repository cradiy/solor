//! Non-modal viewport notification queue ([`Toast`] & [`ToastHost`]) aligned with `gpui-fusion`.
mod state;

use std::{
    cell::RefCell,
    collections::{BTreeMap, VecDeque},
    rc::{Rc, Weak},
    time::Duration,
};

use anyhow::Result;
use solor::{
    AbsoluteLength, AnyElement, AsyncContext, Context, Fill, Instant, IntoElement, Length, Overlay,
    OverlayPosition, ParentElement, Pixels, ReadContext, Rgba, SharedString, Signal, Styled,
    component, div,
    keyboard::{Key, NamedKey},
    percent,
    platform::WindowInsets,
    px, rgb,
    semantics::Role,
    sleep,
    style::{Background, BorderStyle, BoxShadow, Cursor, PointerEvents, Property, Transform},
    text,
};
use state::{DEFAULT_ESTIMATED_CARD_HEIGHT, Entry, Motion, ShiftMotion};

use super::shared::{
    PatchValidationCache, build_resolve_context, build_state_selector, focus_ring,
    read_dynamic_style, resolve_with_layers, resolved_color, resolved_px, resolved_shadows,
    validate_component_style,
};
use crate::{
    StyleError,
    icon::{BuiltinIcon, IconContext, WidgetIcons, resolve_icons},
    style::{ControlSize, Part, Resolved, StateSelector, StylePatch, WidgetStyled},
    theme::{
        ResolveContext, ThemeRuntime, ThemeScope, resolve_runtime, resolve_scope_stack,
        resolve_window_insets,
    },
};

const TOAST_PARTS: &[&str] = &["message", "description", "icon", "close"];
const STACK_GAP: f32 = 10.0;

/// Semantic severity and icon preset for a [`Toast`] notification.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ToastKind {
    /// Informational notification (`4s` default timeout).
    #[default]
    Info,
    /// Positive completion notification (`4s` default timeout).
    Success,
    /// Caution / warning notification (`4s` default timeout).
    Warning,
    /// Critical / error notification (`4s` default timeout).
    Error,
    /// Indeterminate progress notification with spinning indicator (`None` timeout by default).
    Loading,
}

impl ToastKind {
    const ALL: [Self; 5] = [
        Self::Info,
        Self::Success,
        Self::Warning,
        Self::Error,
        Self::Loading,
    ];

    fn index(self) -> usize {
        match self {
            Self::Info => 0,
            Self::Success => 1,
            Self::Warning => 2,
            Self::Error => 3,
            Self::Loading => 4,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Info => "info",
            Self::Success => "success",
            Self::Warning => "warning",
            Self::Error => "error",
            Self::Loading => "loading",
        }
    }

    fn builtin_icon(self) -> BuiltinIcon {
        match self {
            Self::Info => BuiltinIcon::Info,
            Self::Success => BuiltinIcon::CircleCheck,
            Self::Warning => BuiltinIcon::CircleAlert,
            Self::Error => BuiltinIcon::CircleX,
            Self::Loading => BuiltinIcon::Loader,
        }
    }
}

/// Stable identifier returned by [`ToastHandle::show`] for updating or dismissing a toast.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ToastId(pub u64);

/// Viewport corner or edge where [`ToastHost`] anchors visible notifications.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ToastPlacement {
    /// Upper-left corner.
    TopLeft,
    /// Centered along the top edge.
    Top,
    /// Upper-right corner.
    TopRight,
    /// Lower-left corner.
    BottomLeft,
    /// Centered along the bottom edge.
    Bottom,
    /// Lower-right corner (default).
    #[default]
    BottomRight,
}

impl ToastPlacement {
    fn is_top(self) -> bool {
        matches!(self, Self::TopLeft | Self::Top | Self::TopRight)
    }
}

/// Notification payload displayed by [`ToastHost`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Toast {
    message: SharedString,
    description: Option<SharedString>,
    kind: ToastKind,
    timeout: Option<Duration>,
}

impl Toast {
    /// Creates an informational toast with a default `4s` auto-dismiss timeout.
    pub fn new(message: impl Into<SharedString>) -> Self {
        Self {
            message: message.into(),
            description: None,
            kind: ToastKind::Info,
            timeout: Some(Duration::from_secs(4)),
        }
    }

    /// Attaches secondary descriptive text below the main message.
    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Sets the semantic kind. [`ToastKind::Loading`] clears the auto-dismiss timeout unless
    /// [`Self::timeout`] is called afterward.
    pub fn kind(mut self, kind: ToastKind) -> Self {
        self.kind = kind;
        if kind == ToastKind::Loading {
            self.timeout = None;
        }
        self
    }

    /// Overrides the auto-dismiss timeout (`None` persists until manually dismissed or updated).
    pub fn timeout(mut self, timeout: Option<Duration>) -> Self {
        self.timeout = timeout;
        self
    }

    /// Primary notification message.
    pub fn message(&self) -> &SharedString {
        &self.message
    }

    /// Optional secondary description text.
    pub fn description_text(&self) -> Option<&SharedString> {
        self.description.as_ref()
    }

    /// Semantic kind of this notification.
    pub fn toast_kind(&self) -> ToastKind {
        self.kind
    }

    /// Configured auto-dismiss duration, or `None` if persistent.
    pub fn configured_timeout(&self) -> Option<Duration> {
        self.timeout
    }
}

/// Sub-part selectors exposed by [`ToastHost`] through [`WidgetStyled::part`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ToastPart {
    /// Primary toast message text.
    Message,
    /// Secondary description text below the message.
    Description,
    /// Leading severity or loading icon.
    Icon,
    /// Trailing dismiss button.
    Close,
}

impl Part for ToastPart {
    fn name(&self) -> &str {
        match self {
            Self::Message => "message",
            Self::Description => "description",
            Self::Icon => "icon",
            Self::Close => "close",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct ToastContentState {
    toast: Toast,
    exiting: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct CardMotion {
    offset_y: f32,
    opacity: f32,
}

#[derive(Clone, Copy)]
struct EntrySignals {
    content: Signal<ToastContentState>,
    motion: Signal<CardMotion>,
    spin_deg: Signal<f32>,
}

fn compute_entry_motion(
    entry: &Entry,
    now: Duration,
    animate: bool,
    is_top: bool,
) -> (ToastContentState, CardMotion, f32, bool) {
    let (raw_progress, moving) = entry.motion.sample(now);
    let exiting = entry.motion.exiting();
    let progress = if animate {
        raw_progress
    } else if exiting {
        0.0
    } else {
        1.0
    };
    let (shift_y, shifting) = if animate {
        entry.shift.sample(now)
    } else {
        (0.0, false)
    };
    let enter_offset = 14.0 * (1.0 - progress) * if is_top { -1.0 } else { 1.0 };
    let total_y = shift_y + enter_offset;
    let opacity = if progress >= 0.999 { 1.0 } else { progress };
    let spinning = entry.toast.kind == ToastKind::Loading && animate && !exiting;
    let spin_deg = if spinning {
        let phase = (now.saturating_sub(entry.motion.started()).as_secs_f32() / 0.9).fract();
        phase * 360.0
    } else {
        0.0
    };
    (
        ToastContentState {
            toast: entry.toast.clone(),
            exiting,
        },
        CardMotion {
            offset_y: if total_y.abs() < 0.05 { 0.0 } else { total_y },
            opacity,
        },
        spin_deg,
        (moving && animate) || (shifting && animate) || spinning,
    )
}

fn compute_stack_offsets(entries: &[Entry], is_top: bool) -> BTreeMap<ToastId, f32> {
    let mut out = BTreeMap::new();
    let mut cursor = 0.0f32;
    // All mounted entries (including exiting ones) occupy layout space until removed.
    for entry in entries {
        out.insert(entry.id, cursor);
        cursor += entry.measured_height + STACK_GAP;
    }
    let _ = is_top;
    out
}

struct Pending {
    id: ToastId,
    toast: Toast,
}

struct HostInner {
    self_weak: Weak<RefCell<HostInner>>,
    epoch: Instant,
    last_frame_clock: Option<Duration>,
    last_clock_now: Duration,
    entries: Vec<Entry>,
    pending: VecDeque<Pending>,
    signals: BTreeMap<ToastId, EntrySignals>,
    next_id: u64,
    max_visible: usize,
    duration: Duration,
    animated: bool,
    reduced_motion: bool,
    active: bool,
    placement_explicit: bool,
    last_is_top: bool,
    timer_gen: u64,
    wake_deadline: Option<Duration>,
    timer_waker: Option<std::task::Waker>,
    has_entries: Signal<bool>,
    visible_ids: Signal<Vec<ToastId>>,
    placement: Signal<ToastPlacement>,
    motion_active: Signal<bool>,
}

impl HostInner {
    fn now(&self) -> Duration {
        self.epoch.elapsed().max(self.last_clock_now)
    }

    fn advance_frame_clock(&mut self, frame_now: Duration) -> Duration {
        let wall = self.epoch.elapsed();
        let stepped = match self.last_frame_clock {
            Some(prev) if frame_now >= prev => {
                let dt = frame_now.saturating_sub(prev);
                self.last_clock_now.saturating_add(dt).max(wall)
            }
            _ => wall,
        };
        self.last_frame_clock = Some(frame_now);
        self.last_clock_now = stepped;
        stepped
    }

    fn effective_duration(&self) -> Duration {
        if self.animated && !self.reduced_motion {
            self.duration
        } else {
            Duration::ZERO
        }
    }

    fn effective_animate(&self) -> bool {
        self.animated && !self.reduced_motion
    }
}

/// Imperative controller handle for pushing, updating, and dismissing toasts on a [`ToastHost`].
#[derive(Clone)]
pub struct ToastHandle {
    inner: Rc<RefCell<HostInner>>,
}

trait ToastSignalCx {
    fn eq_read<T: PartialEq + 'static>(&mut self, signal: Signal<T>, value: &T) -> Result<bool>;
    fn set_signal<T: PartialEq + 'static>(&mut self, signal: Signal<T>, value: T) -> Result<()>;
}

impl ToastSignalCx for &mut Context<'_> {
    fn eq_read<T: PartialEq + 'static>(&mut self, signal: Signal<T>, value: &T) -> Result<bool> {
        Ok(self.read(signal)? == value)
    }

    fn set_signal<T: PartialEq + 'static>(&mut self, signal: Signal<T>, value: T) -> Result<()> {
        self.set(signal, value)
    }
}

impl ToastSignalCx for &AsyncContext {
    fn eq_read<T: PartialEq + 'static>(&mut self, signal: Signal<T>, value: &T) -> Result<bool> {
        self.read(signal, |cur| cur == value)
    }

    fn set_signal<T: PartialEq + 'static>(&mut self, signal: Signal<T>, value: T) -> Result<()> {
        self.set(signal, value)
    }
}

impl ToastHandle {
    /// Creates a [`ToastHandle`] bound to reactive signals in the current component scope.
    pub fn new(cx: &mut Context<'_>) -> Self {
        let inner = Rc::new(RefCell::new(HostInner {
            self_weak: Weak::new(),
            epoch: Instant::now(),
            last_frame_clock: None,
            last_clock_now: Duration::ZERO,
            entries: Vec::new(),
            pending: VecDeque::new(),
            signals: BTreeMap::new(),
            next_id: 1,
            max_visible: 3,
            duration: Duration::from_millis(280),
            animated: true,
            reduced_motion: false,
            active: true,
            placement_explicit: false,
            last_is_top: false,
            timer_gen: 0,
            wake_deadline: None,
            timer_waker: None,
            has_entries: cx.signal(false),
            visible_ids: cx.signal(Vec::new()),
            placement: cx.signal(ToastPlacement::default()),
            motion_active: cx.signal(false),
        }));
        inner.borrow_mut().self_weak = Rc::downgrade(&inner);
        Self { inner }
    }

    /// Enqueues `toast` and returns its stable [`ToastId`].
    pub fn show(&self, toast: Toast, cx: &mut Context<'_>) -> Result<ToastId> {
        let entry_signals = EntrySignals {
            content: cx.signal(ToastContentState {
                toast: toast.clone(),
                exiting: false,
            }),
            motion: cx.signal(CardMotion {
                offset_y: 0.0,
                opacity: 0.0,
            }),
            spin_deg: cx.signal(0.0),
        };
        let id = {
            let mut inner = self.inner.borrow_mut();
            let id = ToastId(inner.next_id);
            inner.next_id += 1;
            inner.signals.insert(id, entry_signals);
            inner.pending.push_back(Pending { id, toast });
            id
        };
        pump_host(&self.inner, Some(cx))?;
        Ok(id)
    }

    /// Replaces a queued or visible notification and restarts its auto-dismiss timeout.
    pub fn update_toast(&self, id: ToastId, toast: Toast, cx: &mut Context<'_>) -> Result<bool> {
        self.update_toast_with(id, toast, Some(cx))
    }

    /// Async-task variant of [`Self::update_toast`] for updating loading toasts from background tasks.
    pub fn update_toast_async(&self, id: ToastId, toast: Toast, cx: &AsyncContext) -> Result<bool> {
        self.update_toast_with(id, toast, Some(cx))
    }

    fn update_toast_with<C: ToastSignalCx>(
        &self,
        id: ToastId,
        toast: Toast,
        cx: Option<C>,
    ) -> Result<bool> {
        let updated = {
            let mut inner = self.inner.borrow_mut();
            let now = inner.now();
            let duration = inner.effective_duration();
            if let Some(entry) = inner.entries.iter_mut().find(|e| e.id == id) {
                entry.remaining = toast.timeout;
                entry.deadline = None;
                entry.toast = toast;
                if entry.motion.exiting() {
                    entry.motion.retarget(1.0, now, duration);
                }
                true
            } else if let Some(entry) = inner.pending.iter_mut().find(|e| e.id == id) {
                entry.toast = toast;
                true
            } else {
                false
            }
        };
        if updated {
            pump_host(&self.inner, cx)?;
        }
        Ok(updated)
    }

    /// Dismisses a queued or visible notification. Returns `false` if missing or already exiting.
    pub fn dismiss(&self, id: ToastId, cx: &mut Context<'_>) -> Result<bool> {
        let changed = {
            let mut inner = self.inner.borrow_mut();
            let now = inner.now();
            let duration = inner.effective_duration();
            if let Some(entry) = inner.entries.iter_mut().find(|e| e.id == id) {
                if entry.motion.exiting() {
                    false
                } else {
                    entry.motion.retarget(0.0, now, duration);
                    entry.deadline = None;
                    true
                }
            } else if let Some(index) = inner.pending.iter().position(|e| e.id == id) {
                inner.pending.remove(index);
                inner.signals.remove(&id);
                true
            } else {
                false
            }
        };
        if changed {
            pump_host(&self.inner, Some(cx))?;
        }
        Ok(changed)
    }

    /// Clears all queued notifications and dismisses all visible notifications.
    pub fn clear(&self, cx: &mut Context<'_>) -> Result<()> {
        {
            let mut inner = self.inner.borrow_mut();
            let now = inner.now();
            let duration = inner.effective_duration();
            let pending_ids: Vec<ToastId> = inner.pending.drain(..).map(|p| p.id).collect();
            for id in pending_ids {
                inner.signals.remove(&id);
            }
            for entry in &mut inner.entries {
                if !entry.motion.exiting() {
                    entry.motion.retarget(0.0, now, duration);
                    entry.deadline = None;
                }
            }
        }
        pump_host(&self.inner, Some(cx))
    }

    /// Returns whether `id` is currently queued or visible.
    pub fn contains(&self, id: ToastId) -> bool {
        let inner = self.inner.borrow();
        inner.entries.iter().any(|e| e.id == id) || inner.pending.iter().any(|e| e.id == id)
    }

    /// Number of currently mounted/visible toast entries (including exiting ones).
    pub fn visible_count(&self) -> usize {
        self.inner.borrow().entries.len()
    }

    /// Number of queued toast entries waiting for an open slot.
    pub fn pending_count(&self) -> usize {
        self.inner.borrow().pending.len()
    }

    /// Changes the anchor placement on the bound [`ToastHost`].
    pub fn set_placement(&self, placement: ToastPlacement, cx: &mut Context<'_>) -> Result<()> {
        let sig = {
            let mut inner = self.inner.borrow_mut();
            inner.placement_explicit = true;
            inner.placement
        };
        if *cx.read(sig)? != placement {
            cx.set(sig, placement)?;
            let mut cx_ref = cx;
            sync_visible_ids(&self.inner, &mut cx_ref)?;
        }
        Ok(())
    }

    /// Reads the active [`ToastPlacement`] reactively inside a derived signal or build closure.
    pub fn placement(&self, r: &ReadContext<'_>) -> Result<ToastPlacement> {
        let sig = self.inner.borrow().placement;
        Ok(*r.read(sig)?)
    }

    /// Notifies the toast queue whether its host window is active, pausing/resuming auto-dismiss timers.
    pub fn set_window_active(&self, active: bool, cx: &mut Context<'_>) -> Result<()> {
        let changed = {
            let mut inner = self.inner.borrow_mut();
            if inner.active == active {
                false
            } else {
                inner.active = active;
                true
            }
        };
        if changed {
            pump_host(&self.inner, Some(cx))?;
        }
        Ok(())
    }

    /// Returns whether any enter/exit fade, stack shift, or loading spinner animation is active.
    pub fn is_animating(&self, r: &ReadContext<'_>) -> Result<bool> {
        let sig = self.inner.borrow().motion_active;
        Ok(*r.read(sig)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use solor::{Ui, component, div, layout::Size};

    #[test]
    fn enter_and_shift_frames_keep_toast_content_signal_invariant() -> Result<()> {
        let handle_slot: Rc<std::cell::Cell<Option<ToastHandle>>> =
            Rc::new(std::cell::Cell::new(None));
        let mut ui = Ui::new();
        let view = {
            let handle_slot = Rc::clone(&handle_slot);
            ui.mount(component(move |cx| {
                let handle = ToastHandle::new(cx);
                handle_slot.set(Some(handle.clone()));
                div()
                    .w(px(640.0))
                    .h(px(480.0))
                    .child(ToastHost::new(handle))
            }))?
        };
        ui.flush()?;
        ui.layout(
            view,
            Size {
                width: px(640.0),
                height: px(480.0),
            },
        )?;

        let handle = handle_slot.take().expect("handle");
        let id1 = {
            let mut cx = ui.context();
            handle.show(Toast::new("Alpha"), &mut cx)?
        };
        let content_sig = handle.inner.borrow().signals[&id1].content;
        let content_updates = Rc::new(std::cell::Cell::new(0usize));
        let _sub = ui.context().subscribe(content_sig, {
            let content_updates = Rc::clone(&content_updates);
            move |_| content_updates.set(content_updates.get() + 1)
        })?;

        // Syncing multiple motion frames must only mutate motion/transform signals, never content.
        for ms in [16, 48, 96] {
            let mut cx = ui.context();
            let mut cx_ref = &mut cx;
            sync_entry_signals(&handle.inner, &mut cx_ref, Some(Duration::from_millis(ms)))?;
        }
        assert_eq!(content_updates.get(), 0);
        Ok(())
    }
}

fn read_is_top<C: ToastSignalCx>(inner_rc: &Rc<RefCell<HostInner>>, cx: &mut C) -> Result<bool> {
    let placement_sig = inner_rc.borrow().placement;
    for placement in [
        ToastPlacement::TopLeft,
        ToastPlacement::Top,
        ToastPlacement::TopRight,
    ] {
        if cx.eq_read(placement_sig, &placement)? {
            return Ok(true);
        }
    }
    Ok(false)
}

fn sync_visible_ids<C: ToastSignalCx>(
    inner_rc: &Rc<RefCell<HostInner>>,
    cx: &mut C,
) -> Result<bool> {
    let is_top = read_is_top(inner_rc, cx)?;
    let (visible_sig, has_sig, ids, has_entries) = {
        let mut inner = inner_rc.borrow_mut();
        inner.last_is_top = is_top;
        let mut ids: Vec<ToastId> = inner.entries.iter().map(|e| e.id).collect();
        if !is_top {
            ids.reverse();
        }
        let has = !inner.entries.is_empty();
        (inner.visible_ids, inner.has_entries, ids, has)
    };
    if !cx.eq_read(visible_sig, &ids)? {
        cx.set_signal(visible_sig, ids)?;
    }
    if !cx.eq_read(has_sig, &has_entries)? {
        cx.set_signal(has_sig, has_entries)?;
    }
    Ok(is_top)
}

fn sync_entry_signals<C: ToastSignalCx>(
    inner_rc: &Rc<RefCell<HostInner>>,
    cx: &mut C,
    frame_now: Option<Duration>,
) -> Result<(bool, Option<Duration>)> {
    let is_top = read_is_top(inner_rc, cx)?;
    let items = {
        let mut inner = inner_rc.borrow_mut();
        let now = match frame_now {
            Some(fn_now) => inner.advance_frame_clock(fn_now),
            None => inner.now(),
        };
        let animate = inner.effective_animate();
        inner
            .entries
            .iter()
            .map(|entry| {
                let sigs = inner.signals.get(&entry.id).copied();
                let (content, motion, spin_deg, needs_frame) =
                    compute_entry_motion(entry, now, animate, is_top);
                let exit_done = entry.motion.exiting() && entry.motion.end() <= now;
                let wake = if entry.motion.exiting() {
                    Some(entry.motion.end())
                } else {
                    entry.deadline
                };
                (
                    sigs,
                    content,
                    motion,
                    spin_deg,
                    needs_frame,
                    wake,
                    exit_done,
                )
            })
            .collect::<Vec<_>>()
    };
    let mut any_motion = false;
    let mut any_exit_done = false;
    let mut min_wake: Option<Duration> = None;

    for (sigs, content, motion, spin_deg, needs_frame, wake, exit_done) in items {
        any_motion |= needs_frame;
        any_exit_done |= exit_done;
        if let Some(w) = wake {
            min_wake = Some(min_wake.map_or(w, |cur| cur.min(w)));
        }
        if let Some(sigs) = sigs {
            if !cx.eq_read(sigs.content, &content)? {
                cx.set_signal(sigs.content, content)?;
            }
            if !cx.eq_read(sigs.motion, &motion)? {
                cx.set_signal(sigs.motion, motion)?;
            }
            if !cx.eq_read(sigs.spin_deg, &spin_deg)? {
                cx.set_signal(sigs.spin_deg, spin_deg)?;
            }
        }
    }

    let motion_sig = inner_rc.borrow().motion_active;
    if !cx.eq_read(motion_sig, &any_motion)? {
        cx.set_signal(motion_sig, any_motion)?;
    }
    Ok((any_exit_done, min_wake))
}

fn pause_entry(
    inner_rc: &Rc<RefCell<HostInner>>,
    id: ToastId,
    value: bool,
    focus: bool,
    cx: &mut Context<'_>,
) -> Result<()> {
    let matched = {
        let mut inner = inner_rc.borrow_mut();
        if let Some(entry) = inner.entries.iter_mut().find(|e| e.id == id) {
            if focus {
                entry.focused = value;
            } else {
                entry.hovered = value;
            }
            true
        } else {
            false
        }
    };
    if matched {
        pump_host(inner_rc, Some(cx))?;
    }
    Ok(())
}

fn pump_host<C: ToastSignalCx>(inner_rc: &Rc<RefCell<HostInner>>, cx_opt: Option<C>) -> Result<()> {
    let Some(mut cx) = cx_opt else {
        return Ok(());
    };
    let is_top = read_is_top(inner_rc, &mut cx)?;
    {
        let mut inner = inner_rc.borrow_mut();
        let now = inner.now();
        let duration = inner.effective_duration();
        let animate = inner.effective_animate();
        let active = inner.active;
        let same_side = inner.last_is_top == is_top;
        let old_offsets = compute_stack_offsets(&inner.entries, is_top);

        for entry in &mut inner.entries {
            entry.sync_deadline(now, active);
            if entry.deadline.is_some_and(|deadline| deadline <= now) {
                entry.deadline = None;
                entry.motion.retarget(0.0, now, duration);
            }
        }

        let mut removed_ids = Vec::new();
        inner.entries.retain(|entry| {
            let keep = !entry.motion.exiting() || entry.motion.end() > now;
            if !keep {
                removed_ids.push(entry.id);
            }
            keep
        });
        for id in removed_ids {
            inner.signals.remove(&id);
        }

        while inner.entries.len() < inner.max_visible {
            let Some(pending) = inner.pending.pop_front() else {
                break;
            };
            let id = pending.id;
            let mut entry = Entry {
                id,
                remaining: pending.toast.timeout,
                deadline: None,
                toast: pending.toast,
                hovered: false,
                focused: false,
                motion: Motion::new(now, duration),
                shift: ShiftMotion::none(),
                measured_height: DEFAULT_ESTIMATED_CARD_HEIGHT,
            };
            entry.sync_deadline(now, active);
            inner.entries.push(entry);
        }

        if same_side && animate {
            let new_offsets = compute_stack_offsets(&inner.entries, is_top);
            let shift_duration = duration.mul_f32(0.85);
            for entry in &mut inner.entries {
                if let (Some(&old_y), Some(&new_y)) =
                    (old_offsets.get(&entry.id), new_offsets.get(&entry.id))
                {
                    let delta = if is_top { old_y - new_y } else { new_y - old_y };
                    if delta.abs() > 0.5 {
                        entry.shift.add_delta(delta, now, shift_duration);
                    }
                }
            }
        } else {
            for entry in &mut inner.entries {
                entry.shift = ShiftMotion::none();
            }
        }

        let wake = inner
            .entries
            .iter()
            .filter_map(|entry| {
                if entry.motion.exiting() {
                    Some(entry.motion.end() + Duration::from_millis(50))
                } else {
                    entry.deadline
                }
            })
            .min();

        inner.timer_gen = inner.timer_gen.wrapping_add(1);
        inner.wake_deadline = wake;
        if let Some(waker) = inner.timer_waker.take() {
            waker.wake();
        }
    }

    sync_visible_ids(inner_rc, &mut cx)?;
    let (_, _) = sync_entry_signals(inner_rc, &mut cx, None)?;

    Ok(())
}

fn spawn_host_timer_loop(inner_rc: &Rc<RefCell<HostInner>>, cx: &mut Context<'_>) {
    let weak = Rc::downgrade(inner_rc);
    cx.spawn(move |async_cx| async move {
        loop {
            let step = {
                let Some(rc) = weak.upgrade() else {
                    break;
                };
                let inner = rc.borrow();
                let now = inner.now();
                let gen_snap = inner.timer_gen;
                (inner.wake_deadline, now, gen_snap)
            };

            let (wake, now, gen_snap) = step;
            match wake {
                None => {
                    std::future::poll_fn(|task_cx| {
                        let Some(rc) = weak.upgrade() else {
                            return std::task::Poll::Ready(false);
                        };
                        let mut inner = rc.borrow_mut();
                        if inner.timer_gen != gen_snap || inner.wake_deadline.is_some() {
                            return std::task::Poll::Ready(true);
                        }
                        inner.timer_waker = Some(task_cx.waker().clone());
                        std::task::Poll::Pending
                    })
                    .await;
                    if weak.upgrade().is_none() {
                        break;
                    }
                }
                Some(deadline) if deadline <= now => {
                    let Some(rc) = weak.upgrade() else {
                        break;
                    };
                    pump_host(&rc, Some(&async_cx))?;
                }
                Some(deadline) => {
                    let mut sleeper = Box::pin(sleep(deadline.saturating_sub(now)));
                    let fired = std::future::poll_fn(|task_cx| {
                        let Some(rc) = weak.upgrade() else {
                            return std::task::Poll::Ready(None);
                        };
                        {
                            let inner = rc.borrow();
                            if inner.timer_gen != gen_snap {
                                return std::task::Poll::Ready(Some(false));
                            }
                        }
                        match sleeper.as_mut().poll(task_cx) {
                            std::task::Poll::Ready(res) => {
                                std::task::Poll::Ready(Some(res.is_ok()))
                            }
                            std::task::Poll::Pending => {
                                rc.borrow_mut().timer_waker = Some(task_cx.waker().clone());
                                std::task::Poll::Pending
                            }
                        }
                    })
                    .await;
                    match fired {
                        None => break,
                        Some(true) => {
                            let Some(rc) = weak.upgrade() else {
                                break;
                            };
                            pump_host(&rc, Some(&async_cx))?;
                        }
                        Some(false) => {}
                    }
                }
            }
        }
        Ok(())
    })
    .detach();
}

#[derive(Clone, Debug, PartialEq)]
struct ToastCardStyle {
    width: Length,
    padding_top: AbsoluteLength,
    padding_bottom: AbsoluteLength,
    padding_left: AbsoluteLength,
    padding_right: AbsoluteLength,
    radius: AbsoluteLength,
    bg: Fill,
    border_width: AbsoluteLength,
    border_style: BorderStyle,
    border_color: Rgba,
    shadows: Rc<[BoxShadow]>,
    message_fg: Rgba,
    message_font_size: AbsoluteLength,
    message_font_weight: u16,
    desc_fg: Rgba,
    desc_font_size: AbsoluteLength,
    desc_font_weight: u16,
    icon_fg: Rgba,
    close_fg: Rgba,
    close_hover_bg: Fill,
    close_hover_fg: Rgba,
    close_pressed_bg: Fill,
    close_ring_color: Resolved<Rgba>,
}

impl ToastCardStyle {
    fn fallback() -> Self {
        let fg = rgb(0x202126);
        let muted = rgb(0x505866);
        Self {
            width: px(360.0).into(),
            padding_top: px(16.0).into(),
            padding_bottom: px(16.0).into(),
            padding_left: px(16.0).into(),
            padding_right: px(16.0).into(),
            radius: px(16.0).into(),
            bg: Fill::Solid(rgb(0xffffff)),
            border_width: px(1.0).into(),
            border_style: BorderStyle::Solid,
            border_color: rgb(0xe7e9ee),
            shadows: Rc::from([]),
            message_fg: fg,
            message_font_size: px(14.0).into(),
            message_font_weight: 500,
            desc_fg: muted,
            desc_font_size: px(12.0).into(),
            desc_font_weight: 400,
            icon_fg: rgb(0x0369a1),
            close_fg: muted,
            close_hover_bg: Fill::Solid(rgb(0xe9ecf1)),
            close_hover_fg: fg,
            close_pressed_bg: Fill::Solid(rgb(0xdce1e8)),
            close_ring_color: Resolved::Value(rgb(0x2866c7)),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct ToastHostVisual {
    by_kind: [ToastCardStyle; 5],
    reduced_motion: bool,
    error: Option<StyleError>,
}

impl ToastHostVisual {
    fn fallback(error: StyleError) -> Self {
        let base = ToastCardStyle::fallback();
        Self {
            by_kind: [base.clone(), base.clone(), base.clone(), base.clone(), base],
            reduced_motion: false,
            error: Some(error),
        }
    }
}

#[derive(Clone)]
struct ToastStyleContext {
    runtime: ThemeRuntime,
    ancestor_scopes: Rc<[ThemeScope]>,
    instance_scopes: Vec<ThemeScope>,
    variant: Option<String>,
    size: Option<ControlSize>,
    instance_patch: StylePatch,
    validation_cache: PatchValidationCache,
    dynamic_patch: Option<Signal<StylePatch>>,
}

fn compute_toast_visual(
    r: &ReadContext<'_>,
    style_cx: &ToastStyleContext,
) -> Result<ToastHostVisual> {
    let state = r.read(style_cx.runtime.state_signal())?;
    let dynamic_style = read_dynamic_style(r, style_cx.dynamic_patch)?;

    let build = || -> Result<ToastHostVisual, StyleError> {
        let recipe = state.styles.recipe("toast")?;
        let size_layer = recipe.size(style_cx.size);
        let context =
            build_resolve_context(state, &style_cx.ancestor_scopes, &style_cx.instance_scopes)?;
        style_cx.validation_cache.validate(
            state.revision,
            &style_cx.instance_patch,
            &context,
            TOAST_PARTS,
        )?;
        if let Some(dynamic) = dynamic_style {
            dynamic.validate(&context, TOAST_PARTS)?;
        }

        let resting = StateSelector::default();
        let hover_sel = build_state_selector(false, true, false, false, false, false);
        let pressed_sel = build_state_selector(false, true, true, false, false, false);
        let focus_sel = build_state_selector(false, false, false, true, false, false);

        let mut styles: Vec<ToastCardStyle> = Vec::with_capacity(5);
        for kind in ToastKind::ALL {
            let variant = Some(style_cx.variant.as_deref().unwrap_or(kind.name()));
            let resolve = |part, sel: &StateSelector| {
                resolve_with_layers(
                    recipe,
                    variant,
                    size_layer,
                    &style_cx.instance_patch,
                    dynamic_style,
                    &context,
                    sel,
                    part,
                )
            };
            let root = resolve(None, &resting)?;
            let message = resolve(Some("message"), &resting)?;
            let desc = resolve(Some("description"), &resting)?;
            let icon = resolve(Some("icon"), &resting)?;
            let close_rest = resolve(Some("close"), &resting)?;
            let close_hover = resolve(Some("close"), &hover_sel)?;
            let close_pressed = resolve(Some("close"), &pressed_sel)?;
            let close_focus = resolve(Some("close"), &focus_sel)?;

            let root_fg = resolved_color(&root.foreground, rgb(0x202126));
            let msg_fg = message.foreground.value().copied().unwrap_or(root_fg);
            let msg_size = message
                .font_size
                .value()
                .copied()
                .unwrap_or_else(|| resolved_px(&root.font_size, 14.0));
            let msg_weight = message.font_weight.or(root.font_weight).unwrap_or(500);

            styles.push(ToastCardStyle {
                width: root
                    .width
                    .value()
                    .copied()
                    .map_or(px(360.0).into(), Length::from),
                padding_top: resolved_px(&root.padding_top, 16.0).into(),
                padding_bottom: resolved_px(&root.padding_bottom, 16.0).into(),
                padding_left: resolved_px(&root.padding_left, 16.0).into(),
                padding_right: resolved_px(&root.padding_right, 16.0).into(),
                radius: resolved_px(&root.radius, 16.0).into(),
                bg: Fill::from(resolved_color(&root.background, rgb(0xffffff))),
                border_width: resolved_px(&root.border_width, 1.0).into(),
                border_style: root.border_style.unwrap_or(BorderStyle::Solid),
                border_color: resolved_color(&root.border_color, rgb(0xe7e9ee)),
                shadows: resolved_shadows(&root.shadows),
                message_fg: msg_fg,
                message_font_size: msg_size.into(),
                message_font_weight: msg_weight,
                desc_fg: resolved_color(&desc.foreground, rgb(0x505866)),
                desc_font_size: resolved_px(&desc.font_size, 12.0).into(),
                desc_font_weight: desc.font_weight.unwrap_or(400),
                icon_fg: resolved_color(&icon.foreground, rgb(0x0369a1)),
                close_fg: resolved_color(&close_rest.foreground, rgb(0x505866)),
                close_hover_bg: Fill::from(resolved_color(&close_hover.background, rgb(0xe9ecf1))),
                close_hover_fg: resolved_color(&close_hover.foreground, root_fg),
                close_pressed_bg: Fill::from(resolved_color(
                    &close_pressed.background,
                    rgb(0xdce1e8),
                )),
                close_ring_color: if close_focus.focus_ring_color.value().is_some() {
                    close_focus.focus_ring_color
                } else {
                    close_focus.border_color
                },
            });
        }

        let by_kind: [ToastCardStyle; 5] =
            styles.try_into().expect("all 5 ToastKind styles resolved");
        Ok(ToastHostVisual {
            by_kind,
            reduced_motion: state.reduced_motion,
            error: None,
        })
    };

    Ok(build().unwrap_or_else(ToastHostVisual::fallback))
}

/// Non-modal notification overlay host mounted inside a view root and controlled via [`ToastHandle`].
pub struct ToastHost {
    handle: ToastHandle,
    placement: ToastPlacement,
    max_visible: usize,
    margin: Pixels,
    duration: Duration,
    animated: bool,
    variant: Option<String>,
    size: Option<ControlSize>,
    icons: WidgetIcons,
    scopes: Vec<ThemeScope>,
    theme: Option<ThemeRuntime>,
    insets: Option<Signal<WindowInsets>>,
    style: StylePatch,
    dynamic_style: Option<Signal<StylePatch>>,
}

impl ToastHost {
    /// Creates a [`ToastHost`] driven by `handle`.
    pub fn new(handle: ToastHandle) -> Self {
        Self {
            handle,
            placement: ToastPlacement::default(),
            max_visible: 3,
            margin: px(20.0),
            duration: Duration::from_millis(280),
            animated: true,
            variant: None,
            size: None,
            icons: WidgetIcons::default(),
            scopes: Vec::new(),
            theme: None,
            insets: None,
            style: StylePatch::default(),
            dynamic_style: None,
        }
    }

    /// Sets the initial [`ToastPlacement`] unless [`ToastHandle::set_placement`] was already called.
    pub fn placement(mut self, placement: ToastPlacement) -> Self {
        self.placement = placement;
        self
    }

    /// Maximum number of concurrent visible toast cards (`3` by default, minimum `1`).
    pub fn max_visible(mut self, count: usize) -> Self {
        self.max_visible = count.max(1);
        self
    }

    /// Viewport margin surrounding the notification stack (`20px` by default).
    pub fn margin(mut self, margin: Pixels) -> Self {
        self.margin = px(margin.get().max(0.0));
        self
    }

    /// Overrides the enter/exit transition duration (`320ms` by default; `Duration::ZERO` snaps).
    pub fn transition_duration(mut self, duration: Duration) -> Self {
        self.duration = duration;
        self
    }

    /// Enables or disables enter/exit motion and loading spinner rotation (`true` by default).
    pub fn animated(mut self, enabled: bool) -> Self {
        self.animated = enabled;
        self
    }

    /// Forces a named `"toast"` recipe variant for all cards instead of mapping from [`ToastKind`].
    pub fn variant(mut self, name: impl Into<String>) -> Self {
        self.variant = Some(name.into());
        self
    }

    /// Chooses a preset card size (`Sm`, `Md`, or `Lg`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = Some(size);
        self
    }

    /// Overrides built-in status, spinner, and close button icons.
    pub fn icons(mut self, icons: WidgetIcons) -> Self {
        self.icons = icons;
        self
    }

    /// Attaches an additional [`ThemeScope`] to this host.
    pub fn scope(mut self, scope: ThemeScope) -> Self {
        self.scopes.push(scope);
        self
    }

    /// Binds an explicit [`ThemeRuntime`] instead of reading from context.
    pub fn theme(mut self, runtime: ThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Overrides the [`WindowInsets`] signal used for safe-area and software-keyboard avoidance
    /// instead of reading the nearest ancestor [`crate::provide_window_insets`].
    pub fn insets(mut self, insets: Signal<WindowInsets>) -> Self {
        self.insets = Some(insets);
        self
    }

    /// Binds a reactive [`StylePatch`] signal layered above static overrides.
    pub fn dynamic_style(mut self, style: Signal<StylePatch>) -> Self {
        self.dynamic_style = Some(style);
        self
    }

    /// Validates this host's variant, part overrides, and theme token references.
    pub fn validate(
        &self,
        context: &ResolveContext<'_>,
        styles: &crate::style::ComponentStyles,
    ) -> std::result::Result<(), StyleError> {
        validate_component_style(
            context,
            styles,
            "toast",
            TOAST_PARTS,
            &self.scopes,
            &self.style,
            self.variant.as_deref(),
        )
    }
}

impl WidgetStyled for ToastHost {
    type Part = ToastPart;

    fn style_mut(&mut self) -> &mut StylePatch {
        &mut self.style
    }
}

impl IntoElement for ToastHost {
    fn into_element(self) -> AnyElement {
        component(move |cx| {
            let runtime = resolve_runtime(cx, self.theme);
            let ancestor_scopes = resolve_scope_stack(cx).unwrap_or_else(|| Rc::from([]));
            let resolved_icons = resolve_icons(cx, &self.icons);
            let style_cx = Rc::new(ToastStyleContext {
                runtime,
                ancestor_scopes,
                instance_scopes: self.scopes,
                variant: self.variant,
                size: self.size,
                instance_patch: self.style,
                validation_cache: PatchValidationCache::default(),
                dynamic_patch: self.dynamic_style,
            });
            let visual = cx
                .derived({
                    let style_cx = Rc::clone(&style_cx);
                    move |r| compute_toast_visual(r, &style_cx)
                })
                .expect("toast visual");

            let initial_reduced = cx.read(visual).expect("toast visual").reduced_motion;
            let handle = self.handle;
            let placement_sig = {
                let mut inner = handle.inner.borrow_mut();
                inner.max_visible = self.max_visible;
                inner.duration = self.duration;
                inner.animated = self.animated;
                inner.reduced_motion = initial_reduced;
                if !inner.placement_explicit {
                    let sig = inner.placement;
                    drop(inner);
                    cx.set(sig, self.placement)
                        .expect("toast initial placement");
                    sig
                } else {
                    inner.placement
                }
            };

            let (has_entries_sig, visible_ids_sig, motion_active_sig) = {
                let inner = handle.inner.borrow();
                (inner.has_entries, inner.visible_ids, inner.motion_active)
            };

            let _reduced_sub = cx
                .subscribe(visual, {
                    let handle = handle.clone();
                    move |vis| {
                        let mut inner = handle.inner.borrow_mut();
                        inner.reduced_motion = vis.reduced_motion;
                    }
                })
                .expect("toast reduced motion subscription");

            let insets_sig = resolve_window_insets(cx, self.insets);
            // Start the persistent timer loop and pump any entries queued before ToastHost mounted.
            spawn_host_timer_loop(&handle.inner, cx);
            pump_host(&handle.inner, Some(cx)).expect("toast initial pump");

            let margin = self.margin;
            let build_overlay = {
                let handle = handle.clone();
                let resolved_icons = resolved_icons.clone();
                move || {
                    let handle_cards = handle.clone();
                    let resolved_icons_cards = resolved_icons.clone();
                    let stack = div()
                        .flex()
                        .flex_col()
                        .gap(px(STACK_GAP))
                        .max_w(percent(100.0))
                        .pointer_events(PointerEvents::None)
                        .keyed_children(visible_ids_sig, move |id| {
                            build_toast_card(id, &handle_cards, visual, &resolved_icons_cards)
                        });

                    let mut viewport = div()
                        .w_full()
                        .h_full()
                        .pt(Property::from_signal(insets_sig, move |i| {
                            AbsoluteLength::from(px(margin.get() + i.effective().top.get()))
                        }))
                        .pr(Property::from_signal(insets_sig, move |i| {
                            AbsoluteLength::from(px(margin.get() + i.effective().right.get()))
                        }))
                        .pb(Property::from_signal(insets_sig, move |i| {
                            AbsoluteLength::from(px(margin.get() + i.effective().bottom.get()))
                        }))
                        .pl(Property::from_signal(insets_sig, move |i| {
                            AbsoluteLength::from(px(margin.get() + i.effective().left.get()))
                        }))
                        .flex()
                        .flex_col()
                        .pointer_events(PointerEvents::None)
                        .justify_content(Property::from_signal(placement_sig, |&p| {
                            if p.is_top() {
                                solor::style::Distribution::Start
                            } else {
                                solor::style::Distribution::End
                            }
                        }))
                        .align_items(Property::from_signal(placement_sig, |&p| match p {
                            ToastPlacement::TopLeft | ToastPlacement::BottomLeft => {
                                solor::style::Align::Start
                            }
                            ToastPlacement::Top | ToastPlacement::Bottom => {
                                solor::style::Align::Center
                            }
                            ToastPlacement::TopRight | ToastPlacement::BottomRight => {
                                solor::style::Align::End
                            }
                        }))
                        .child(stack);

                    let handle_frame = handle.clone();
                    viewport =
                        viewport.on_frame_when(motion_active_sig, move |frame_now, mut cx| {
                            let (exit_done, _) =
                                sync_entry_signals(&handle_frame.inner, &mut cx, Some(frame_now))?;
                            if exit_done {
                                pump_host(&handle_frame.inner, Some(cx))?;
                            }
                            Ok(())
                        });
                    viewport
                }
            };

            let overlay = Overlay::new(
                Property::from_signal(has_entries_sig, |&v| v),
                build_overlay,
            )
            .position(OverlayPosition::Viewport)
            .modal(false)
            .restore_focus(false)
            .dismiss_on_escape(false)
            .dismiss_on_outside_pointer(false)
            .consume_outside_pointer(false);

            div()
                .w(px(0.0))
                .h(px(0.0))
                .pointer_events(PointerEvents::None)
                .overlay(overlay)
                .into_element()
        })
        .into_element()
    }
}

fn build_toast_card(
    id: ToastId,
    handle: &ToastHandle,
    visual: Signal<ToastHostVisual>,
    icons: &WidgetIcons,
) -> AnyElement {
    let Some(sigs) = handle.inner.borrow().signals.get(&id).copied() else {
        return div().w(px(0.0)).h(px(0.0)).into_element();
    };
    let handle = handle.clone();
    let icons = icons.clone();

    component(move |cx| {
        let content_sig = sigs.content;
        let motion_sig = sigs.motion;
        let spin_sig = sigs.spin_deg;

        let card_style = cx
            .derived(move |r| {
                let vis = r.read(visual)?;
                let kind = r.read(content_sig)?.toast.kind;
                Ok(vis.by_kind[kind.index()].clone())
            })
            .expect("toast card style");

        let has_description = cx
            .derived(move |r| Ok(r.read(content_sig)?.toast.description.is_some()))
            .expect("toast has_description");
        let is_exiting = cx
            .derived(move |r| Ok(r.read(content_sig)?.exiting))
            .expect("toast exiting");
        let is_not_exiting = cx
            .derived(move |r| Ok(!r.read(content_sig)?.exiting))
            .expect("toast not exiting");
        let msg_prop = Property::from_signal(content_sig, |s| s.toast.message.clone());
        let desc_prop = Property::from_signal(content_sig, |s| {
            s.toast.description.clone().unwrap_or_default()
        });

        let translate_prop = Property::from_signal(motion_sig, |m| {
            if m.offset_y.abs() < 0.05 {
                Rc::from([])
            } else {
                Rc::from([Transform::Translate(px(0.0).into(), px(m.offset_y).into())])
            }
        });

        let icon_fg_sig = cx
            .derived(move |r| Ok(r.read(card_style)?.icon_fg))
            .expect("toast icon fg");
        let icon_kind_sig = cx
            .derived(move |r| Ok(r.read(content_sig)?.toast.kind))
            .expect("toast icon kind");
        let icon_rotate_prop = Property::from_signal(spin_sig, |&deg| {
            if deg.abs() > 0.01 {
                Rc::from([Transform::RotateDegrees(deg)])
            } else {
                Rc::from([])
            }
        });

        let icon_cx = IconContext {
            size: Length::from(px(20.0)).into(),
            color: icon_fg_sig,
        };
        let mut icon_nodes = div()
            .w(px(20.0))
            .h(px(20.0))
            .flex_shrink(0.0)
            .flex()
            .items_center()
            .justify_center()
            .transform(icon_rotate_prop);
        for kind in ToastKind::ALL {
            let icon_src = icons.resolve(kind.builtin_icon());
            let show_kind = cx
                .derived(move |r| Ok(*r.read(icon_kind_sig)? == kind))
                .expect("toast icon visibility");
            let icon_cx_c = icon_cx.clone();
            icon_nodes = icon_nodes.child_when(show_kind, move || {
                let icon_src = icon_src.clone();
                let icon_cx = icon_cx_c.clone();
                component(move |inner_cx| icon_src.render(&icon_cx, inner_cx))
            });
        }

        let text_col = div()
            .flex_1()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(
                text(msg_prop)
                    .text_color(Property::from_signal(card_style, |s| s.message_fg))
                    .text_size(Property::from_signal(card_style, |s| s.message_font_size))
                    .font_weight(Property::from_signal(card_style, |s| s.message_font_weight)),
            )
            .child_when(has_description, move || {
                text(desc_prop.clone())
                    .text_color(Property::from_signal(card_style, |s| s.desc_fg))
                    .text_size(Property::from_signal(card_style, |s| s.desc_font_size))
                    .font_weight(Property::from_signal(card_style, |s| s.desc_font_weight))
            });

        let close_hovered = cx.signal(false);
        let close_pressed = cx.signal(false);
        let close_focus_visible = cx.signal(false);
        let close_fill_sig = cx
            .derived(move |r| {
                let style = r.read(card_style)?;
                Ok(if *r.read(close_pressed)? {
                    style.close_pressed_bg.clone()
                } else if *r.read(close_hovered)? {
                    style.close_hover_bg.clone()
                } else {
                    Fill::Solid(Rgba::new(0, 0, 0, 0))
                })
            })
            .expect("toast close fill");
        let close_bg_prop =
            Property::from_signal(close_fill_sig, |fill| Background::Fixed(fill.clone()));
        let close_fg_sig = cx
            .derived(move |r| {
                let style = r.read(card_style)?;
                Ok(if *r.read(close_hovered)? || *r.read(close_pressed)? {
                    style.close_hover_fg
                } else {
                    style.close_fg
                })
            })
            .expect("toast close fg");
        let close_ring_sig = cx
            .derived(move |r| {
                let vis = *r.read(close_focus_visible)?;
                let style = r.read(card_style)?;
                Ok(focus_ring(vis, false, &style.close_ring_color))
            })
            .expect("toast close ring");

        let close_icon_src = icons.resolve(BuiltinIcon::WindowClose);
        let close_icon_cx = IconContext {
            size: Length::from(px(14.0)).into(),
            color: close_fg_sig,
        };

        let make_close = {
            let handle = handle.clone();
            let close_icon_src = close_icon_src.clone();
            let close_icon_cx = close_icon_cx.clone();
            move || {
                let icon_src = close_icon_src.clone();
                let icon_cx = close_icon_cx.clone();
                let dismiss_handle = handle.clone();
                let key_handle = handle.clone();
                let focus_inner = Rc::clone(&handle.inner);
                let blur_inner = Rc::clone(&handle.inner);

                div()
                    .w(px(24.0))
                    .h(px(24.0))
                    .rounded(px(6.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .flex_shrink(0.0)
                    .cursor(Cursor::Pointer)
                    .focusable()
                    .tab_index(0)
                    .role(Role::Button)
                    .label("Dismiss notification")
                    .bg(close_bg_prop.clone())
                    .outline_style(Property::from_signal(close_ring_sig, |r| r.0))
                    .outline_width(Property::from_signal(close_ring_sig, |r| r.1))
                    .outline_offset(Property::from_signal(close_ring_sig, |r| r.2))
                    .outline_color(Property::from_signal(close_ring_sig, |r| r.3))
                    .on_hover(move |entered, cx| cx.set(close_hovered, entered))
                    .on_focus_visible(move |vis, cx| cx.set(close_focus_visible, vis))
                    .on_focus(move |cx| pause_entry(&focus_inner, id, true, true, cx))
                    .on_blur(move |cx| pause_entry(&blur_inner, id, false, true, cx))
                    .on_click(move |cx| {
                        let _ = dismiss_handle.dismiss(id, cx)?;
                        Ok(())
                    })
                    .on_pointer_down(move |_, cx| cx.set(close_pressed, true))
                    .on_pointer_up(move |_, cx| cx.set(close_pressed, false))
                    .on_pointer_cancel(move |_, cx| cx.set(close_pressed, false))
                    .on_key_down(move |event, cx| {
                        if !event.repeat
                            && (matches!(event.key, Key::Named(NamedKey::Escape | NamedKey::Enter))
                                || matches!(event.key, Key::Character(' ')))
                        {
                            let _ = key_handle.dismiss(id, cx)?;
                        }
                        Ok(())
                    })
                    .child(component(move |inner_cx| {
                        icon_src.render(&icon_cx, inner_cx)
                    }))
            }
        };

        let card_label = Property::from_signal(content_sig, |s| s.toast.message.clone());
        let hover_inner = Rc::clone(&handle.inner);
        let measure_inner = Rc::clone(&handle.inner);

        let card = div()
            .flex()
            .flex_row()
            .items_start()
            .gap(px(12.0))
            .w(Property::from_signal(card_style, |s| s.width))
            .max_w(percent(100.0))
            .pt(Property::from_signal(card_style, |s| s.padding_top))
            .pb(Property::from_signal(card_style, |s| s.padding_bottom))
            .pl(Property::from_signal(card_style, |s| s.padding_left))
            .pr(Property::from_signal(card_style, |s| s.padding_right))
            .rounded(Property::from_signal(card_style, |s| s.radius))
            .bg(Property::from_signal(card_style, |s| {
                Background::Fixed(s.bg.clone())
            }))
            .border(Property::from_signal(card_style, |s| s.border_width))
            .border_style(Property::from_signal(card_style, |s| s.border_style))
            .border_color(Property::from_signal(card_style, |s| s.border_color))
            .shadow(Property::from_signal(card_style, |s| s.shadows.clone()))
            .pointer_events(PointerEvents::Auto)
            .role(Role::Status)
            .label(card_label)
            .on_hover(move |entered, cx| pause_entry(&hover_inner, id, entered, false, cx))
            .paint(move |paint_cx| {
                let h = paint_cx.size.height.get();
                if h > 1.0
                    && let Ok(mut inner) = measure_inner.try_borrow_mut()
                    && let Some(entry) = inner.entries.iter_mut().find(|e| e.id == id)
                    && (entry.measured_height - h).abs() > 0.5
                {
                    entry.measured_height = h;
                }
                Ok(())
            })
            .child(icon_nodes)
            .child(text_col)
            .child_when(is_not_exiting, make_close)
            .child_when(is_exiting, || {
                div().w(px(24.0)).h(px(24.0)).flex_shrink(0.0)
            });

        div()
            .flex()
            .flex_shrink(0.0)
            .transform(translate_prop)
            .opacity(Property::from_signal(motion_sig, |m| m.opacity))
            .child(card)
            .into_element()
    })
    .into_element()
}
