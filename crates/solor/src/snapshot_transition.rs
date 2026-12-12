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

/// Configuration for a single [`SnapshotTransition`] run.
#[derive(Clone)]
pub struct SnapshotTransitionSpec {
    /// GPU shader compositing `sample_first` (frozen old snapshot) and `sample_second` (live new UI).
    pub shader: LayerShader,
    /// Optional CPU compositor matching `shader` for software rendering parity.
    pub cpu: Option<CpuLayerPair>,
    /// Total animation duration. `Duration::ZERO` commits immediately with no snapshot capture.
    pub duration: Duration,
    /// Easing curve mapping normalized linear time `0.0..=1.0` to eased progress `0.0..=1.0`.
    pub easing: fn(f32) -> f32,
    /// Extra shader parameters packed into `params[1..4]` (while `params[0]` is eased progress).
    pub params: [f32; 3],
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
        }
    }

    /// Attaches an equivalent CPU compositor for software-rendered views.
    pub fn with_cpu(mut self, cpu: CpuLayerPair) -> Self {
        self.cpu = Some(cpu);
        self
    }

    /// Sets the easing function applied to normalized progress.
    pub fn easing(mut self, easing: fn(f32) -> f32) -> Self {
        self.easing = easing;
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
}

type CommitFn = Box<dyn FnOnce(&mut Context<'_>) -> Result<()>>;

pub(crate) struct PendingCapture {
    pub spec: SnapshotTransitionSpec,
    pub commit: CommitFn,
}

pub(crate) struct ActiveSnapshot {
    pub key: u64,
    pub old_draws: Vec<Draw>,
    pub spec: SnapshotTransitionSpec,
    pub start_time: Option<Duration>,
}

pub(crate) struct SnapshotInner {
    pub mounted: Cell<bool>,
    pub capturing: Cell<bool>,
    pub pending: RefCell<Option<PendingCapture>>,
    pub active: RefCell<Option<ActiveSnapshot>>,
    pub trigger: Signal<u64>,
    pub active_sig: Signal<bool>,
    pub progress_sig: Signal<f32>,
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
        Self {
            inner: Rc::new(SnapshotInner {
                mounted: Cell::new(false),
                capturing: Cell::new(false),
                pending: RefCell::new(None),
                active: RefCell::new(None),
                trigger: cx.signal(0_u64),
                active_sig: cx.signal(false),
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
            cx.set(self.inner.active_sig, false)?;
            cx.set(self.inner.progress_sig, 0.0)?;
            return commit(cx);
        }
        *self.inner.pending.borrow_mut() = Some(PendingCapture {
            spec,
            commit: Box::new(commit),
        });
        cx.update(self.inner.trigger, |rev| *rev = rev.wrapping_add(1))
    }

    /// Cancels any active or pending transition immediately, releasing its retained snapshot.
    pub fn cancel(&self, cx: &mut Context<'_>) -> Result<()> {
        *self.inner.pending.borrow_mut() = None;
        *self.inner.active.borrow_mut() = None;
        cx.set(self.inner.active_sig, false)?;
        cx.set(self.inner.progress_sig, 0.0)
    }

    /// Returns `true` while a snapshot transition is actively animating.
    pub fn is_active(&self) -> bool {
        self.inner.active.borrow().is_some()
    }

    /// Reactive signal reporting whether a transition is currently active.
    pub fn active_signal(&self) -> Signal<bool> {
        self.inner.active_sig
    }

    /// Reactive signal reporting the current linear progress (`0.0..=1.0`).
    pub fn progress_signal(&self) -> Signal<f32> {
        self.inner.progress_sig
    }
}

pub(crate) struct SnapshotHost {
    pub inner: Rc<SnapshotInner>,
}

impl SnapshotHost {
    pub(crate) fn old_draws_for(&self, key: u64) -> Option<Vec<Draw>> {
        let active = self.inner.active.borrow();
        let active = active.as_ref()?;
        (active.key == key).then(|| active.old_draws.clone())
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

/// Wraps `content` so [`SnapshotTransition::start`] freezes the subtree's previous
/// recorded output and composites it with the live updated subtree using a custom shader.
///
/// While idle, `content` renders directly with zero offscreen capture or wrapper overhead.
pub fn snapshot_transition(controller: SnapshotTransition, content: impl IntoElement) -> Div {
    let inner_paint = Rc::clone(&controller.inner);
    let inner_frame = Rc::clone(&controller.inner);
    let active_sig = controller.inner.active_sig;
    let progress_sig = controller.inner.progress_sig;

    let mut owner = div()
        .relative()
        .w_full()
        .h_full()
        .overflow_hidden()
        .items_stretch()
        .on_frame_when(active_sig, move |now, cx| {
            let mut finished = false;
            let next_progress = {
                let mut guard = inner_frame.active.borrow_mut();
                let Some(active) = guard.as_mut() else {
                    cx.set(active_sig, false)?;
                    return Ok(());
                };
                let start = *active.start_time.get_or_insert(now);
                let elapsed = now.saturating_sub(start).as_secs_f32();
                let dur = active.spec.duration.as_secs_f32().max(f32::EPSILON);
                let linear = (elapsed / dur).clamp(0.0, 1.0);
                if linear >= 1.0 {
                    finished = true;
                    *guard = None;
                }
                linear
            };
            if finished {
                cx.set(progress_sig, 1.0)?;
                cx.set(active_sig, false)?;
            } else {
                cx.set(progress_sig, next_progress)?;
            }
            Ok(())
        })
        .paint(move |cx| {
            // Subscribe to progress_sig and active_sig so owner repaints on every animation frame
            // and on Idle <-> Active transitions.
            let _ = cx.read(active_sig)?;
            let linear = *cx.read(progress_sig)?;
            if inner_paint.capturing.get() {
                return Ok(());
            }
            let guard = inner_paint.active.borrow();
            let Some(active) = guard.as_ref() else {
                return Ok(());
            };
            let eased = (active.spec.easing)(linear).clamp(0.0, 1.0);
            let p = active.spec.params;
            cx.push_snapshot_pair(
                active.spec.shader.clone(),
                [eased, p[0], p[1], p[2]],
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
