//! Backend-agnostic subtree snapshot transitions (`old_snapshot` + live `new_subtree`).
//!
//! Wrap any mounted subtree with [`snapshot_transition`] and trigger [`SnapshotTransition::start`]
//! to freeze the subtree's previous recorded display list, execute a state mutation (such as
//! switching themes or routes), snap descendant style transitions to their new targets, and
//! composite the frozen old layer with the live updated subtree using a custom GPU/CPU shader.
//!
//! While idle, [`snapshot_transition`] renders its child directly with zero offscreen capture or
//! extra draw-command allocation.
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

use anyhow::Result;

use crate::{
    Context, CpuLayerEffect, CpuLayerPair, Div, Draw, IntoElement, LayerShader, NodeId, Signal,
    Styled, div, element::LayerPairRole,
};

static NEXT_SNAPSHOT_KEY: AtomicU64 = AtomicU64::new(1);

pub(crate) fn next_snapshot_key() -> u64 {
    NEXT_SNAPSHOT_KEY.fetch_add(1, Ordering::Relaxed)
}

/// Default cubic ease-out curve used by [`SnapshotTransitionSpec`].
pub fn ease_out_cubic(t: f32) -> f32 {
    let inv = 1.0 - t.clamp(0.0, 1.0);
    1.0 - inv * inv * inv
}

type EasingFn = Rc<dyn Fn(f32) -> f32>;
type ParamsFn = Rc<dyn Fn(f32, f32, Option<[f32; 2]>) -> [f32; 4]>;

/// Configuration for a single [`SnapshotTransition`] run.
#[derive(Clone)]
pub struct SnapshotTransitionSpec {
    /// GPU shader compositing `sample_first` (frozen old snapshot) and `sample_second` (live new UI).
    pub shader: LayerShader,
    /// Optional CPU compositor matching `shader` for software rendering parity.
    pub cpu: Option<CpuLayerPair>,
    /// Total animation duration. `Duration::ZERO` commits immediately with no snapshot capture.
    pub duration: Duration,
    /// Easing curve mapping normalized linear time `0.0..=1.0` to eased progress (may overshoot).
    pub easing: fn(f32) -> f32,
    /// Extra shader parameters packed into `params[1..4]` (while `params[0]` is eased progress).
    pub params: [f32; 3],
    pub(crate) back_preview_limit: f32,
    easing_fn: Option<EasingFn>,
    params_fn: Option<ParamsFn>,
    pub(crate) direction: Option<[f32; 2]>,
}

impl SnapshotTransitionSpec {
    /// Creates a transition spec driven by `shader` over `duration` using [`ease_out_cubic`].
    pub fn new(shader: impl Into<LayerShader>, duration: Duration) -> Self {
        Self {
            shader: shader.into(),
            cpu: None,
            duration,
            easing: ease_out_cubic,
            params: [0.5, 0.5, 0.0],
            back_preview_limit: 1.,
            easing_fn: None,
            params_fn: None,
            direction: None,
        }
    }

    /// Attaches an equivalent CPU compositor for software-rendered views.
    pub fn with_cpu(mut self, cpu: CpuLayerPair) -> Self {
        self.cpu = Some(cpu);
        self
    }

    /// Limits the portion of this transition scrubbed by a navigation Back gesture.
    /// The remaining portion plays only on commit. Defaults to the full range.
    pub fn back_preview_limit(mut self, limit: f32) -> Self {
        if limit.is_finite() {
            self.back_preview_limit = limit.clamp(0., 1.);
        }
        self
    }

    /// Sets the easing function applied to normalized progress.
    ///
    /// Return values are not clamped so spring and elastic curves may overshoot past `1.0` or
    /// anticipate below `0.0`.
    pub fn easing(mut self, easing: fn(f32) -> f32) -> Self {
        self.easing = easing;
        self.easing_fn = None;
        self
    }

    /// Sets a custom easing closure (for parameterized springs or stateful curves).
    ///
    /// Return values are not clamped so spring and elastic curves may overshoot.
    pub fn easing_fn(mut self, easing: impl Fn(f32) -> f32 + 'static) -> Self {
        self.easing_fn = Some(Rc::new(easing));
        self
    }

    /// Sets the normalized origin `(x, y)` in `0.0..=1.0` packed into `params[1..=2]`.
    pub fn origin(mut self, x: f32, y: f32) -> Self {
        self.params[0] = x;
        self.params[1] = y;
        self
    }

    /// Sets the extra shader parameter packed into `params[3]`.
    pub fn extra(mut self, value: f32) -> Self {
        self.params[2] = value;
        self
    }

    /// Sets all three extra shader parameters (`params[1..4]`).
    pub fn params(mut self, params: [f32; 3]) -> Self {
        self.params = params;
        self
    }

    /// Supplies a dynamic per-frame uniform evaluator receiving `(linear_progress, eased_progress)`
    /// and returning the full `[f32; 4]` `params` vector passed to both GPU WGSL and CPU compositors.
    pub fn with_params_fn(self, eval: impl Fn(f32, f32) -> [f32; 4] + 'static) -> Self {
        self.with_motion_params_fn(move |linear, eased, _| eval(linear, eased))
    }

    /// As `with_params_fn`, with an optional page drag direction. Multiply the
    /// direction by eased progress for the current offset in viewport fractions.
    /// On release the direction stays fixed through completion or rollback.
    pub fn with_motion_params_fn(
        mut self,
        eval: impl Fn(f32, f32, Option<[f32; 2]>) -> [f32; 4] + 'static,
    ) -> Self {
        self.params_fn = Some(Rc::new(eval));
        self
    }

    pub(crate) fn eval_easing(&self, t: f32) -> f32 {
        if let Some(custom) = &self.easing_fn {
            custom(t)
        } else {
            (self.easing)(t)
        }
    }

    pub(crate) fn eval_params(&self, linear: f32, eased: f32) -> [f32; 4] {
        if let Some(custom) = &self.params_fn {
            custom(linear, eased, self.direction)
        } else {
            [eased, self.params[0], self.params[1], self.params[2]]
        }
    }
}

type CommitFn = Box<dyn FnOnce(&mut Context<'_>) -> Result<()>>;

pub(crate) enum PendingAction {
    Capture {
        spec: SnapshotTransitionSpec,
        commit: CommitFn,
        interactive: bool,
        progress: f32,
        direction: Option<[f32; 2]>,
    },
    SnapOnly,
}

pub(crate) enum TransitionPlayback {
    Timed {
        from: f32,
        to: f32,
        started_at: crate::Instant,
        start_time: Option<Duration>,
        duration: Duration,
        rollback: Option<CommitFn>,
    },
    Interactive,
}

pub(crate) type SharedDraws = Rc<Vec<Draw>>;

pub(crate) struct CachedSecondDraws {
    pub layout_epoch: u64,
    pub draws: SharedDraws,
}

pub(crate) struct ActiveSnapshot {
    pub key: u64,
    pub old_draws: SharedDraws,
    pub cached_second: Option<CachedSecondDraws>,
    pub interrupted: Option<Box<Interrupted>>,
    pub spec: SnapshotTransitionSpec,
    pub playback: TransitionPlayback,
    pub linear: f32,
    pub eased: f32,
}

// Only the playback state needs to survive a cancelled interruption. The frozen
// layer already contains the earlier source commands.
pub(crate) struct Interrupted {
    spec: SnapshotTransitionSpec,
    linear: f32,
    eased: f32,
}

impl ActiveSnapshot {
    fn resume(mut self) -> Option<Self> {
        let previous = self.interrupted.take()?;
        let Draw::LayerPair {
            inputs: [source, _],
            snapshot_key: Some(key),
            ..
        } = self.old_draws.last()?
        else {
            return None;
        };
        let duration = previous
            .spec
            .duration
            .mul_f32(1. - previous.linear.clamp(0., 1.));
        if duration.is_zero() {
            return None;
        }
        Some(Self {
            key: *key,
            old_draws: Rc::clone(source),
            cached_second: None,
            interrupted: None,
            playback: TransitionPlayback::Timed {
                from: previous.eased,
                to: 1.,
                duration,
                started_at: crate::Instant::now(),
                start_time: None,
                rollback: None,
            },
            spec: previous.spec,
            linear: previous.linear,
            eased: previous.eased,
        })
    }
}

pub(crate) struct SnapshotInner {
    pub mounted: Cell<bool>,
    pub navigation: bool,
    pub pending: RefCell<Option<PendingAction>>,
    pub active: RefCell<Option<ActiveSnapshot>>,
    pub warm_shaders: RefCell<Vec<LayerShader>>,
    pub trigger: Signal<u64>,
    pub active_sig: Signal<bool>,
    pub animating_sig: Signal<bool>,
    pub progress_sig: Signal<f32>,
}

impl SnapshotInner {
    pub(crate) fn capture(
        &self,
        record: impl FnOnce(bool) -> Result<Vec<Draw>>,
    ) -> Result<(SharedDraws, Option<Box<Interrupted>>)> {
        // Keep only one interrupted composition. Repeated retargets at progress
        // zero share the same source instead of building a recursive layer tree.
        let mut guard = self.active.borrow_mut();
        if self.navigation
            && let Some(active) = guard.as_mut()
        {
            if active.interrupted.is_some() && active.linear == 0. && active.eased == 0. {
                return Ok((Rc::clone(&active.old_draws), active.interrupted.take()));
            }
            if active.interrupted.is_none() {
                let previous = Box::new(Interrupted {
                    spec: active.spec.clone(),
                    linear: active.linear,
                    eased: active.eased,
                });
                drop(guard);
                return Ok((Rc::new(record(true)?), Some(previous)));
            }
        }
        drop(guard);
        Ok((Rc::new(record(false)?), None))
    }

    fn rollback(
        &self,
        cx: &mut Context<'_>,
        rollback: impl FnOnce(&mut Context<'_>) -> Result<()>,
    ) -> Result<()> {
        let resumed = self.active.take().and_then(ActiveSnapshot::resume);
        if let Some(active) = resumed {
            cx.update_in_place(self.progress_sig, |value| *value = active.linear)?;
            *self.active.borrow_mut() = Some(active);
            cx.set(self.animating_sig, true)?;
        } else {
            cx.set(self.animating_sig, false)?;
            cx.set(self.active_sig, false)?;
            cx.set(self.progress_sig, 0.)?;
        }
        rollback(cx)?;
        if self.mounted.get() {
            *self.pending.borrow_mut() = Some(PendingAction::SnapOnly);
            cx.update(self.trigger, |rev| *rev = rev.wrapping_add(1))?;
        }
        Ok(())
    }
}

/// Retained controller driving [`snapshot_transition`] for a mounted subtree.
#[derive(Clone)]
pub struct SnapshotTransition {
    pub(crate) inner: Rc<SnapshotInner>,
}

impl PartialEq for SnapshotTransition {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.inner, &other.inner)
    }
}

impl Eq for SnapshotTransition {}

impl SnapshotTransition {
    /// Creates a new transition controller scoped to `cx`.
    pub fn new(cx: &mut Context<'_>) -> Self {
        Self::create(cx, false)
    }

    pub(crate) fn create(cx: &mut Context<'_>, navigation: bool) -> Self {
        Self {
            inner: Rc::new(SnapshotInner {
                mounted: Cell::new(false),
                navigation,
                pending: RefCell::new(None),
                active: RefCell::new(None),
                warm_shaders: RefCell::new(Vec::new()),
                trigger: cx.signal(0_u64),
                active_sig: cx.signal(false),
                animating_sig: cx.signal(false),
                progress_sig: cx.signal(0.0_f32),
            }),
        }
    }

    /// Freezes the wrapped subtree's current rendered frame, executes `commit(cx)` to mutate
    /// state (such as switching themes), snaps descendant style transitions to their new targets,
    /// and animates from the frozen old snapshot to the live updated subtree using `spec`.
    ///
    /// When `spec.duration` is zero or no [`snapshot_transition`] host is currently mounted,
    /// `commit(cx)` runs immediately without allocating a snapshot.
    pub fn start(
        &self,
        cx: &mut Context<'_>,
        spec: SnapshotTransitionSpec,
        commit: impl FnOnce(&mut Context<'_>) -> Result<()> + 'static,
    ) -> Result<()> {
        if spec.duration.is_zero() || !self.inner.mounted.get() {
            *self.inner.pending.borrow_mut() = None;
            *self.inner.active.borrow_mut() = None;
            cx.set(self.inner.animating_sig, false)?;
            cx.set(self.inner.active_sig, false)?;
            cx.set(self.inner.progress_sig, 0.0)?;
            return commit(cx);
        }
        *self.inner.pending.borrow_mut() = Some(PendingAction::Capture {
            spec,
            commit: Box::new(commit),
            interactive: false,
            progress: 0.0,
            direction: None,
        });
        cx.update(self.inner.trigger, |rev| *rev = rev.wrapping_add(1))
    }

    /// Begins an interactive (scrubbable) snapshot transition.
    ///
    /// Freezes the current subtree, runs `commit(cx)` to switch to the target state, snaps
    /// descendant transitions, and holds at progress `0.0` without ticking frame callbacks until
    /// driven by [`Self::set_progress`], [`Self::finish`], [`Self::revert`], or [`Self::cancel`].
    ///
    /// When no [`snapshot_transition`] host is mounted, `commit(cx)` runs immediately.
    pub fn start_interactive(
        &self,
        cx: &mut Context<'_>,
        spec: SnapshotTransitionSpec,
        commit: impl FnOnce(&mut Context<'_>) -> Result<()> + 'static,
    ) -> Result<()> {
        if !self.inner.mounted.get() {
            *self.inner.pending.borrow_mut() = None;
            *self.inner.active.borrow_mut() = None;
            cx.set(self.inner.animating_sig, false)?;
            cx.set(self.inner.active_sig, false)?;
            cx.set(self.inner.progress_sig, 0.0)?;
            return commit(cx);
        }
        *self.inner.pending.borrow_mut() = Some(PendingAction::Capture {
            spec,
            commit: Box::new(commit),
            interactive: true,
            progress: 0.0,
            direction: None,
        });
        cx.update(self.inner.trigger, |rev| *rev = rev.wrapping_add(1))
    }

    pub(crate) fn has_pending_capture(&self) -> bool {
        matches!(
            *self.inner.pending.borrow(),
            Some(PendingAction::Capture { .. })
        )
    }

    pub(crate) fn discard_pending(&self) {
        *self.inner.pending.borrow_mut() = None;
    }

    pub(crate) fn replay_interactive(
        &self,
        cx: &mut Context<'_>,
        mut spec: SnapshotTransitionSpec,
    ) -> Result<f32> {
        *self.inner.pending.borrow_mut() = None;
        let mut guard = self.inner.active.borrow_mut();
        let Some(active) = guard.as_mut() else {
            return Ok(0.);
        };
        let start = if active.spec.shader == spec.shader {
            spec.direction = active.spec.direction;
            active.eased.clamp(0., spec.back_preview_limit)
        } else {
            0.
        };
        active.spec = spec;
        active.playback = TransitionPlayback::Interactive;
        active.linear = start;
        active.eased = start;
        cx.set(self.inner.animating_sig, false)?;
        cx.update_in_place(self.inner.progress_sig, |progress| *progress = start)?;
        Ok(start)
    }

    /// Updates progress directly during an interactive transition (e.g. from a pointer drag).
    ///
    /// Switches any timed playback into interactive scrubbing mode at `progress` and requests an
    /// on-demand repaint without starting a frame loop. No-op when idle.
    pub fn set_progress(&self, cx: &mut Context<'_>, progress: f32) -> Result<()> {
        self.set_drag_progress(cx, progress, None)
    }

    pub(crate) fn set_drag_progress(
        &self,
        cx: &mut Context<'_>,
        progress: f32,
        direction: Option<[f32; 2]>,
    ) -> Result<()> {
        let updated_pending = {
            let mut pending = self.inner.pending.borrow_mut();
            if let Some(PendingAction::Capture {
                interactive: true,
                progress: pending_progress,
                direction: pending_direction,
                ..
            }) = pending.as_mut()
            {
                *pending_progress = progress;
                *pending_direction = direction;
                true
            } else {
                false
            }
        };
        if updated_pending {
            cx.set(self.inner.animating_sig, false)?;
            return cx.set(self.inner.progress_sig, progress);
        }
        {
            let mut guard = self.inner.active.borrow_mut();
            let Some(active) = guard.as_mut() else {
                return Ok(());
            };
            if active.spec.direction != direction {
                active.spec.direction = direction;
                if active.linear == progress {
                    cx.notify(self.inner.progress_sig)?;
                }
            }
            active.playback = TransitionPlayback::Interactive;
            active.linear = progress;
            active.eased = progress;
        }
        cx.set(self.inner.animating_sig, false)?;
        cx.set(self.inner.progress_sig, progress)
    }

    /// Smoothly finishes an active transition from its current progress to `1.0` over `duration`.
    ///
    /// When `duration` is zero, drops the snapshot immediately and leaves the committed target UI
    /// visible.
    pub fn finish(&self, cx: &mut Context<'_>, duration: Duration) -> Result<()> {
        if self.has_pending_capture() {
            if duration.is_zero() {
                let pending = self.inner.pending.borrow_mut().take();
                *self.inner.active.borrow_mut() = None;
                cx.set(self.inner.animating_sig, false)?;
                cx.set(self.inner.progress_sig, 1.0)?;
                cx.set(self.inner.active_sig, false)?;
                if let Some(PendingAction::Capture { commit, .. }) = pending {
                    commit(cx)?;
                }
                return Ok(());
            }
            if let Some(PendingAction::Capture {
                spec, interactive, ..
            }) = self.inner.pending.borrow_mut().as_mut()
            {
                *interactive = false;
                spec.duration = duration;
            }
            return Ok(());
        }
        if duration.is_zero() {
            *self.inner.pending.borrow_mut() = None;
            *self.inner.active.borrow_mut() = None;
            cx.set(self.inner.animating_sig, false)?;
            cx.set(self.inner.progress_sig, 1.0)?;
            return cx.set(self.inner.active_sig, false);
        }
        let has_active = {
            let mut guard = self.inner.active.borrow_mut();
            if let Some(active) = guard.as_mut() {
                let from = active.eased;
                active.playback = TransitionPlayback::Timed {
                    from,
                    to: 1.0,
                    started_at: crate::Instant::now(),
                    start_time: None,
                    duration,
                    rollback: None,
                };
                true
            } else {
                false
            }
        };
        if has_active {
            cx.set(self.inner.animating_sig, true)?;
        }
        Ok(())
    }

    /// Smoothly animates an active transition back to `0.0` over `duration`, then runs
    /// `rollback(cx)` to restore the pre-transition state, snaps descendant transitions, and drops
    /// the retained snapshot.
    pub fn revert(
        &self,
        cx: &mut Context<'_>,
        duration: Duration,
        rollback: impl FnOnce(&mut Context<'_>) -> Result<()> + 'static,
    ) -> Result<()> {
        if self.has_pending_capture() {
            *self.inner.pending.borrow_mut() = None;
            if self.inner.active.borrow().is_none() {
                return self.inner.rollback(cx, rollback);
            }
            return Ok(());
        }
        if duration.is_zero() || self.inner.active.borrow().is_none() {
            *self.inner.pending.borrow_mut() = None;
            return self.inner.rollback(cx, rollback);
        }
        {
            let mut guard = self.inner.active.borrow_mut();
            if let Some(active) = guard.as_mut() {
                let from = active.eased;
                active.playback = TransitionPlayback::Timed {
                    from,
                    to: 0.0,
                    started_at: crate::Instant::now(),
                    start_time: None,
                    duration,
                    rollback: Some(Box::new(rollback)),
                };
            }
        }
        cx.set(self.inner.animating_sig, true)
    }

    /// Cancels any active or pending transition immediately, releasing its retained snapshot.
    pub fn cancel(&self, cx: &mut Context<'_>) -> Result<()> {
        *self.inner.pending.borrow_mut() = None;
        *self.inner.active.borrow_mut() = None;
        cx.set(self.inner.animating_sig, false)?;
        cx.set(self.inner.active_sig, false)?;
        cx.set(self.inner.progress_sig, 0.0)
    }

    /// Returns `true` while a snapshot transition is actively animating or scrubbing.
    pub fn is_active(&self) -> bool {
        self.inner.active.borrow().is_some()
    }

    /// Reactive signal reporting whether a transition is currently active.
    pub fn active_signal(&self) -> Signal<bool> {
        self.inner.active_sig
    }

    /// Reactive signal reporting the current linear progress (`0.0..=1.0`, or interactive value).
    pub fn progress_signal(&self) -> Signal<f32> {
        self.inner.progress_sig
    }

    /// Registers `shader` for eager GPU pipeline compilation on mount so the first transition
    /// starts without a shader-compilation hitch.
    pub fn prewarm(&self, shader: impl Into<LayerShader>) {
        let shader = shader.into();
        let mut list = self.inner.warm_shaders.borrow_mut();
        if !list.contains(&shader) {
            list.push(shader);
        }
    }
}

pub(crate) struct SnapshotHost {
    pub inner: Rc<SnapshotInner>,
}

impl SnapshotHost {
    pub(crate) fn old_draws_for(&self, key: u64) -> Option<SharedDraws> {
        let active = self.inner.active.borrow();
        let active = active.as_ref()?;
        (active.key == key).then(|| Rc::clone(&active.old_draws))
    }

    pub(crate) fn cached_second_for(&self, key: u64, layout_epoch: u64) -> Option<SharedDraws> {
        let active = self.inner.active.borrow();
        let active = active.as_ref()?;
        if active.key != key {
            return None;
        }
        active
            .cached_second
            .as_ref()
            .filter(|cached| cached.layout_epoch == layout_epoch)
            .map(|cached| Rc::clone(&cached.draws))
    }

    pub(crate) fn store_second_for(&self, key: u64, layout_epoch: u64, draws: Option<SharedDraws>) {
        let mut active = self.inner.active.borrow_mut();
        if let Some(active) = active.as_mut().filter(|active| active.key == key) {
            active.cached_second = draws.map(|draws| CachedSecondDraws {
                layout_epoch,
                draws,
            });
        }
    }

    pub(crate) fn append_warm_shaders(&self, out: &mut Vec<LayerShader>) {
        let list = self.inner.warm_shaders.borrow();
        for shader in list.iter() {
            if !out.contains(shader) {
                out.push(shader.clone());
            }
        }
    }
}

impl Drop for SnapshotHost {
    fn drop(&mut self) {
        self.inner.mounted.set(false);
        *self.inner.pending.borrow_mut() = None;
        *self.inner.active.borrow_mut() = None;
    }
}

pub(crate) type SnapshotPending = Rc<RefCell<Vec<(crate::ViewId, NodeId, Rc<SnapshotInner>)>>>;

/// Wraps `content` so [`SnapshotTransition::start`] or [`SnapshotTransition::start_interactive`]
/// freezes the subtree's previous recorded output and composites it with the live updated subtree
/// using a custom shader.
///
/// While idle, `content` renders directly with zero offscreen capture or wrapper overhead.
pub fn snapshot_transition(controller: SnapshotTransition, content: impl IntoElement) -> Div {
    let inner_paint = Rc::clone(&controller.inner);
    let inner_frame = Rc::clone(&controller.inner);
    let active_sig = controller.inner.active_sig;
    let animating_sig = controller.inner.animating_sig;
    let progress_sig = controller.inner.progress_sig;

    let mut owner = div()
        .relative()
        .w_full()
        .h_full()
        .overflow_hidden()
        .items_stretch()
        .on_frame_when(animating_sig, move |now, cx| {
            let mut finished_target = None;
            let mut rollback = None;
            let next_linear = {
                let mut guard = inner_frame.active.borrow_mut();
                let Some(active) = guard.as_mut() else {
                    cx.set(animating_sig, false)?;
                    cx.set(active_sig, false)?;
                    return Ok(());
                };
                match &mut active.playback {
                    TransitionPlayback::Interactive => {
                        cx.set(animating_sig, false)?;
                        return Ok(());
                    }
                    TransitionPlayback::Timed {
                        from,
                        to,
                        started_at,
                        start_time,
                        duration,
                        rollback: pending_rollback,
                    } => {
                        let start = *start_time.get_or_insert_with(|| {
                            let lead = started_at.elapsed().min(Duration::from_millis(33));
                            now.saturating_sub(lead)
                        });
                        let elapsed = now.saturating_sub(start).as_secs_f32();
                        let dur = duration.as_secs_f32().max(f32::EPSILON);
                        let u = (elapsed / dur).clamp(0.0, 1.0);
                        let linear = *from + (*to - *from) * u;
                        let eased_u = active.spec.eval_easing(u);
                        let eased = *from + (*to - *from) * eased_u;
                        active.linear = linear;
                        active.eased = eased;
                        if u >= 1.0 {
                            finished_target = Some(*to);
                            rollback = pending_rollback.take();
                            if rollback.is_none() {
                                *guard = None;
                            }
                        }
                        linear
                    }
                }
            };
            if let Some(rollback) = rollback {
                inner_frame.rollback(cx, rollback)?;
            } else if let Some(target) = finished_target {
                cx.set(progress_sig, target)?;
                cx.set(animating_sig, false)?;
                cx.set(active_sig, false)?;
            } else {
                cx.set(progress_sig, next_linear)?;
            }
            Ok(())
        })
        .paint(move |cx| {
            // Subscribe to progress_sig and active_sig so owner repaints on every animation frame,
            // interactive scrub, and Idle <-> Active transition.
            let _ = cx.read(active_sig)?;
            let _ = *cx.read(progress_sig)?;
            let guard = inner_paint.active.borrow();
            let Some(active) = guard.as_ref() else {
                return Ok(());
            };
            let params = active.spec.eval_params(active.linear, active.eased);
            cx.push_snapshot_pair(
                active.spec.shader.clone(),
                params,
                active.spec.cpu.clone().map(CpuLayerEffect::Pair),
                active.key,
            );
            Ok(())
        })
        .child(content);

    owner.layer_pair_role = LayerPairRole::Owner;
    owner.snapshot_host = Some(Rc::clone(&controller.inner));
    owner
}
