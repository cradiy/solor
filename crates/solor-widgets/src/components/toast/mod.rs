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
    AbsoluteLength, AnyElement, AsyncContext, Context, Div, Fill, Instant, IntoElement, Length,
    Overlay, OverlayPosition, ParentElement, Pixels, ReadContext, Rgba, SharedString, Signal,
    StyleRefinement, Styled, component, div,
    keyboard::{Key, NamedKey},
    layout::Origin,
    percent,
    platform::WindowInsets,
    px,
    semantics::Role,
    sleep,
    style::{Background, BorderStyle, Corners, Cursor, PointerEvents, Property, Transform},
    text,
};
use state::{DEFAULT_ESTIMATED_CARD_HEIGHT, Entry, Motion, ShiftMotion};

use crate::{
    appearance::{
        FocusRingStyle, ToastSpec, ToastStyle, WidgetThemeRuntime, resolve_widget_theme,
        resolve_window_insets,
    },
    icon::{BuiltinIcon, IconContext, WidgetIcons, resolve_icons},
    style::ControlSize,
};

const STACK_GAP: f32 = 10.0;

type ToastStyleOverride = Rc<dyn Fn(&mut ToastStyle, ToastKind)>;
type ToastStyleCxOverride = Rc<dyn Fn(&mut ToastStyle, ToastKind, &ReadContext<'_>) -> Result<()>>;
type ToastDecorator = Rc<dyn Fn(Div, &mut Context<'_>) -> Div>;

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
struct ToastHostVisual {
    by_kind: [ToastStyle; 5],
    reduced_motion: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct ToastCloseVisual {
    size: Pixels,
    radius: Pixels,
    bg: Fill,
    fg: Rgba,
    focus_ring: FocusRingStyle,
}

#[derive(Clone)]
struct ToastStyleContext {
    theme: Option<WidgetThemeRuntime>,
    variant: Option<String>,
    size: ControlSize,
    style_override: Option<ToastStyleOverride>,
    style_cx_override: Option<ToastStyleCxOverride>,
}

fn compute_toast_visual(
    r: &ReadContext<'_>,
    style_cx: &ToastStyleContext,
) -> Result<ToastHostVisual> {
    let mut reduced_motion = false;
    let mut styles: Vec<ToastStyle> = Vec::with_capacity(5);
    match style_cx.theme {
        Some(rt) => {
            let snap = r.read(rt.state_signal())?;
            reduced_motion = snap.reduced_motion;
            for kind in ToastKind::ALL {
                let spec = ToastSpec {
                    variant: style_cx.variant.as_deref(),
                    kind,
                    size: style_cx.size,
                };
                let mut st = snap.theme.toast_style(spec);
                if let Some(f) = &style_cx.style_override {
                    f(&mut st, kind);
                }
                if let Some(f) = &style_cx.style_cx_override {
                    f(&mut st, kind, r)?;
                }
                styles.push(st);
            }
        }
        None => {
            for kind in ToastKind::ALL {
                let spec = ToastSpec {
                    variant: style_cx.variant.as_deref(),
                    kind,
                    size: style_cx.size,
                };
                let mut st = ToastStyle::unstyled(spec);
                if let Some(f) = &style_cx.style_override {
                    f(&mut st, kind);
                }
                if let Some(f) = &style_cx.style_cx_override {
                    f(&mut st, kind, r)?;
                }
                styles.push(st);
            }
        }
    }

    let by_kind: [ToastStyle; 5] = styles.try_into().expect("all 5 ToastKind styles resolved");
    Ok(ToastHostVisual {
        by_kind,
        reduced_motion,
    })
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
    size: ControlSize,
    icons: WidgetIcons,
    theme: Option<WidgetThemeRuntime>,
    insets: Option<Signal<WindowInsets>>,
    user_style: StyleRefinement,
    style_override: Option<ToastStyleOverride>,
    style_cx_override: Option<ToastStyleCxOverride>,
    decorator: Option<ToastDecorator>,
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
            size: ControlSize::Md,
            icons: WidgetIcons::default(),
            theme: None,
            insets: None,
            user_style: StyleRefinement::default(),
            style_override: None,
            style_cx_override: None,
            decorator: None,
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

    /// Overrides the enter/exit transition duration (`280ms` by default; `Duration::ZERO` snaps).
    pub fn transition_duration(mut self, duration: Duration) -> Self {
        self.duration = duration;
        self
    }

    /// Enables or disables enter/exit motion and loading spinner rotation (`true` by default).
    pub fn animated(mut self, enabled: bool) -> Self {
        self.animated = enabled;
        self
    }

    /// Forces a named toast variant for all cards instead of mapping from [`ToastKind`].
    pub fn variant(mut self, name: impl Into<String>) -> Self {
        self.variant = Some(name.into());
        self
    }

    /// Chooses a preset card size (`Sm`, `Md`, or `Lg`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    /// Overrides built-in status, spinner, and close button icons.
    pub fn icons(mut self, icons: WidgetIcons) -> Self {
        self.icons = icons;
        self
    }

    /// Binds an explicit [`WidgetThemeRuntime`] instead of reading from context.
    pub fn theme(mut self, runtime: WidgetThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Overrides the [`WindowInsets`] signal used for safe-area and software-keyboard avoidance
    /// instead of reading the nearest ancestor [`crate::provide_window_insets`].
    pub fn insets(mut self, insets: Signal<WindowInsets>) -> Self {
        self.insets = Some(insets);
        self
    }

    /// Customizes the resolved [`ToastStyle`] for each [`ToastKind`] after theme resolution.
    pub fn style_with(mut self, f: impl Fn(&mut ToastStyle, ToastKind) + 'static) -> Self {
        self.style_override = Some(Rc::new(f));
        self
    }

    /// Reactively customizes the resolved [`ToastStyle`] for each [`ToastKind`] using a
    /// [`ReadContext`].
    pub fn style_with_cx(
        mut self,
        f: impl Fn(&mut ToastStyle, ToastKind, &ReadContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.style_cx_override = Some(Rc::new(f));
        self
    }

    /// Wraps or decorates each built toast card [`Div`] before final user style refinement.
    pub fn decorate(mut self, f: impl Fn(Div, &mut Context<'_>) -> Div + 'static) -> Self {
        self.decorator = Some(Rc::new(f));
        self
    }
}

impl Styled for ToastHost {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.user_style
    }
}

impl IntoElement for ToastHost {
    fn into_element(self) -> AnyElement {
        component(move |cx| {
            let theme = resolve_widget_theme(cx, self.theme);
            let resolved_icons = resolve_icons(cx, &self.icons);
            let style_cx = Rc::new(ToastStyleContext {
                theme,
                variant: self.variant,
                size: self.size,
                style_override: self.style_override,
                style_cx_override: self.style_cx_override,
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
            let user_style = Rc::new(self.user_style);
            let decorator = self.decorator;
            let build_overlay = {
                let handle = handle.clone();
                let resolved_icons = resolved_icons.clone();
                let user_style = Rc::clone(&user_style);
                let decorator = decorator.clone();
                move || {
                    let handle_cards = handle.clone();
                    let resolved_icons_cards = resolved_icons.clone();
                    let user_style_cards = Rc::clone(&user_style);
                    let decorator_cards = decorator.clone();
                    let stack = div()
                        .flex()
                        .flex_col()
                        .gap(px(STACK_GAP))
                        .max_w(percent(100.0))
                        .pointer_events(PointerEvents::None)
                        .keyed_children(visible_ids_sig, move |id| {
                            build_toast_card(
                                id,
                                &handle_cards,
                                visual,
                                &resolved_icons_cards,
                                &user_style_cards,
                                decorator_cards.clone(),
                            )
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
    user_style: &Rc<StyleRefinement>,
    decorator: Option<ToastDecorator>,
) -> AnyElement {
    let Some(sigs) = handle.inner.borrow().signals.get(&id).copied() else {
        return div().w(px(0.0)).h(px(0.0)).into_element();
    };
    let handle = handle.clone();
    let icons = icons.clone();
    let user_style = Rc::clone(user_style);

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
            size: Property::from_signal(card_style, |s| Length::from(s.icon_size)),
            color: icon_fg_sig,
        };
        let has_backdrop_init = cx
            .read(card_style)
            .map(|s| s.backdrop.is_some())
            .unwrap_or(false);

        let mut icon_nodes = div()
            .bind_base_style(card_style, true, |st, s| s.w(st.icon_size).h(st.icon_size))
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

        let mut text_col = div()
            .flex_1()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(text(msg_prop).bind_base_style(card_style, true, |st, s| {
                s.text_color(st.message_fg)
                    .text_size(st.message_size)
                    .font_weight(st.message_weight)
            }))
            .child_when(has_description, move || {
                text(desc_prop.clone()).bind_base_style(card_style, true, |st, s| {
                    s.text_color(st.description_fg)
                        .text_size(st.description_size)
                        .font_weight(st.description_weight)
                })
            });

        let close_hovered = cx.signal(false);
        let close_pressed = cx.signal(false);
        let close_focus_visible = cx.signal(false);
        let close_visual = cx
            .derived(move |r| {
                let style = r.read(card_style)?;
                let hovered = *r.read(close_hovered)?;
                let pressed = *r.read(close_pressed)?;
                let focused = *r.read(close_focus_visible)?;
                let bg = if pressed {
                    style.close_press_bg.clone()
                } else if hovered {
                    style.close_hover_bg.clone()
                } else {
                    Fill::Solid(Rgba::new(0, 0, 0, 0))
                };
                let fg = if hovered || pressed {
                    style.close_hover_fg
                } else {
                    style.close_fg
                };
                let focus_ring = if focused {
                    style.close_focus_ring
                } else {
                    FocusRingStyle::NONE
                };
                Ok(ToastCloseVisual {
                    size: style.close_size,
                    radius: style.close_radius,
                    bg,
                    fg,
                    focus_ring,
                })
            })
            .expect("toast close visual");

        let close_fg_sig = cx
            .derived(move |r| Ok(r.read(close_visual)?.fg))
            .expect("toast close fg");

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
                    .bind_base_style(close_visual, true, |v, s| {
                        s.w(v.size)
                            .h(v.size)
                            .rounded(v.radius)
                            .bg(Background::Fixed(v.bg.clone()))
                            .outline_style(v.focus_ring.style)
                            .outline_width(v.focus_ring.width)
                            .outline_offset(v.focus_ring.offset)
                            .outline_color(v.focus_ring.color)
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .flex_shrink(0.0)
                    .cursor(Cursor::Pointer)
                    .focusable()
                    .tab_index(0)
                    .role(Role::Button)
                    .label("Dismiss notification")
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
            .max_w(percent(100.0))
            .bind_base_style(card_style, true, move |st, s| {
                let s = s
                    .w(st.width)
                    .min_h(st.min_height)
                    .gap(st.gap)
                    .pt(st.padding.top)
                    .pr(st.padding.right)
                    .pb(st.padding.bottom)
                    .pl(st.padding.left)
                    .rounded(st.radius)
                    .bg(Background::Fixed(st.bg.clone()))
                    .border(st.border_width)
                    .border_style(if st.border_width.get() > 0.0 {
                        st.border_style
                    } else {
                        BorderStyle::None
                    })
                    .border_color(st.border_color);
                if !has_backdrop_init {
                    s.shadow(Rc::clone(&st.shadows))
                } else {
                    s
                }
            })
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
                if has_backdrop_init {
                    let st = paint_cx.read(card_style)?;
                    let fade = paint_cx.read(motion_sig)?.opacity.clamp(0.0, 1.0);
                    let pad = st.padding;
                    let box_origin = Origin {
                        x: px(-pad.left.get()),
                        y: px(-pad.top.get()),
                    };
                    let box_size = solor::layout::Size {
                        width: px(paint_cx.size.width.get() + pad.left.get() + pad.right.get()),
                        height: px(paint_cx.size.height.get() + pad.top.get() + pad.bottom.get()),
                    };
                    let radii = Corners::all(st.radius);
                    if fade > 0.01 {
                        for shadow in st.shadows.iter().filter(|s| !s.inset) {
                            let mut s = *shadow;
                            s.color.alpha = (f32::from(s.color.alpha) * fade).round() as u8;
                            if s.color.alpha > 0 {
                                paint_cx.paint_shadow(box_origin, box_size, radii, s)?;
                            }
                        }
                    }
                    if let Some(backdrop) = &st.backdrop {
                        backdrop.paint_in_transformed(
                            paint_cx, box_origin, box_size, 1.0, 1.0, None, fade,
                        )?;
                    }
                }
                Ok(())
            });

        if has_backdrop_init {
            icon_nodes = icon_nodes.opacity(Property::from_signal(motion_sig, |m| m.opacity));
            text_col = text_col.opacity(Property::from_signal(motion_sig, |m| m.opacity));
        }

        let mut card = card
            .child(icon_nodes)
            .child(text_col)
            .child_when(is_not_exiting, move || {
                let close = make_close();
                if has_backdrop_init {
                    close.opacity(Property::from_signal(motion_sig, |m| m.opacity))
                } else {
                    close
                }
            })
            .child_when(is_exiting, move || {
                div()
                    .bind_base_style(card_style, true, |st, s| {
                        s.w(st.close_size).h(st.close_size)
                    })
                    .flex_shrink(0.0)
            });

        if let Some(decorator) = decorator {
            card = decorator(card, cx);
        }
        card.style().refine(&user_style);

        let mut wrapper = div().flex().flex_shrink(0.0).transform(translate_prop);
        if !has_backdrop_init {
            wrapper = wrapper.opacity(Property::from_signal(motion_sig, |m| m.opacity));
        }
        wrapper.child(card).into_element()
    })
    .into_element()
}
