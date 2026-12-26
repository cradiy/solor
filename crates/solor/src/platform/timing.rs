use super::{WindowListeners, WindowSubscription};
use crate::{Context, Instant, ViewFrame};
use std::{cell::Cell, rc::Rc, time::Duration};

/// CPU time for a successful renderer call, sampled before presentation feedback.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameTiming {
    /// Render sequence within this mounted window, including unpresented frames.
    pub sequence: u64,
    /// Start of the window's pre-layout flush.
    pub started_at: Instant,
    /// Elapsed time through the renderer's return, excluding observer callbacks.
    pub total: Duration,
    /// Pending reactive updates processed at the start of this frame.
    pub flush: Duration,
    /// Layout including any additional passes for newly mounted rows.
    pub layout: Duration,
    /// Geometry changes reported across layout passes.
    pub geometry_changes: usize,
    /// Recording paint commands and pointer geometry.
    pub record: Duration,
    /// Number of recorded commands, including reused commands.
    pub draw_count: usize,
    /// Time in the renderer, including any surface acquisition and submission.
    pub render: Duration,
    /// Breakdown within `render` when the backend submitted a timed command buffer.
    pub submission: Option<SubmissionTiming>,
}

/// Host-side submission costs. Neither interval measures GPU execution or display latency.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SubmissionTiming {
    /// Command preparation through encoder finalization, including custom passes.
    pub encode: Duration,
    /// Time spent inside the queue submission call.
    pub submit: Duration,
}

impl Context<'_> {
    /// Observes successful render attempts by the owning UiWindow, including offscreen
    /// frames. Keep the subscription or bind it to the component with `bind_to`.
    pub fn observe_frame_timing(
        &self,
        listener: impl FnMut(FrameTiming) + 'static,
    ) -> WindowSubscription {
        self.tasks.frame_timings.observe(Box::new(listener))
    }
}

pub(super) struct Measurement {
    start: Instant,
    flushed: Instant,
    laid_out: Instant,
    recorded: Instant,
    geometry_changes: usize,
    draw_count: usize,
    submission: Rc<Cell<Option<SubmissionTiming>>>,
}

impl Measurement {
    pub(super) fn record(
        start: Instant,
        flushed: Instant,
        laid_out: Instant,
        geometry_changes: usize,
        frame: &mut ViewFrame,
    ) -> Self {
        let recorded = Instant::now();
        let submission = Rc::default();
        frame.submission = Some(Rc::clone(&submission));
        Self {
            start,
            flushed,
            laid_out,
            recorded,
            geometry_changes,
            draw_count: frame.draws().len(),
            submission,
        }
    }

    pub(super) fn finish(
        self,
        sequence: u64,
        render_start: Instant,
        listeners: &WindowListeners<FrameTiming>,
    ) {
        let end = Instant::now();
        listeners.notify(FrameTiming {
            sequence,
            started_at: self.start,
            total: end - self.start,
            flush: self.flushed - self.start,
            layout: self.laid_out - self.flushed,
            geometry_changes: self.geometry_changes,
            record: self.recorded - self.laid_out,
            draw_count: self.draw_count,
            render: end - render_start,
            submission: self.submission.get(),
        });
    }
}

/// Measures a backend's command encoding and queue submission for one frame.
pub struct SubmissionTimer<'a>(Option<(&'a Cell<Option<SubmissionTiming>>, Instant)>);

impl ViewFrame {
    /// Start just before encoding. With no observers this skips clock reads.
    pub fn submission_timer(&self) -> SubmissionTimer<'_> {
        SubmissionTimer(
            self.submission
                .as_deref()
                .map(|slot| (slot, Instant::now())),
        )
    }
}

impl SubmissionTimer<'_> {
    /// Call after finalizing the command buffer, wrapping only the queue submission.
    pub fn submit<T>(self, submit: impl FnOnce() -> T) -> T {
        let Some((slot, start)) = self.0 else {
            return submit();
        };
        let encoded = Instant::now();
        let result = submit();
        slot.set(Some(SubmissionTiming {
            encode: encoded - start,
            submit: encoded.elapsed(),
        }));
        result
    }
}
