//! Per-toast queue entry, hover/focus deadline pause logic, cubic ease-out enter/exit motion,
//! and FLIP stack-repositioning motion (`ShiftMotion`).
use std::time::Duration;

use super::{Toast, ToastId};

const FIRST_FRAME_ENTER_LEAD: Duration = Duration::from_millis(16);
const FIRST_FRAME_EXIT_LEAD: Duration = Duration::from_millis(8);
pub(super) const DEFAULT_ESTIMATED_CARD_HEIGHT: f32 = 74.0;

pub(super) struct Entry {
    pub id: ToastId,
    pub toast: Toast,
    pub hovered: bool,
    pub focused: bool,
    pub remaining: Option<Duration>,
    pub deadline: Option<Duration>,
    pub motion: Motion,
    pub shift: ShiftMotion,
    pub measured_height: f32,
}

impl Entry {
    pub fn sync_deadline(&mut self, now: Duration, active: bool) {
        if self.motion.exiting() {
            self.deadline = None;
            return;
        }
        if self.hovered || self.focused || !active {
            if let Some(deadline) = self.deadline.take() {
                self.remaining = Some(deadline.saturating_sub(now));
            }
        } else if self.deadline.is_none() {
            self.deadline = self
                .remaining
                .and_then(|duration| now.checked_add(duration));
        }
    }
}

pub(super) struct Motion {
    from: f32,
    target: f32,
    start: Duration,
    lead: Duration,
    duration: Duration,
}

impl Motion {
    pub fn new(now: Duration, duration: Duration) -> Self {
        Self {
            from: 0.0,
            target: 1.0,
            start: now,
            lead: FIRST_FRAME_ENTER_LEAD.min(duration),
            duration,
        }
    }

    pub fn started(&self) -> Duration {
        self.start
    }

    pub fn sample(&self, now: Duration) -> (f32, bool) {
        let elapsed = now.saturating_sub(self.start).saturating_add(self.lead);
        if self.duration.is_zero() || elapsed >= self.duration {
            return (self.target, false);
        }
        let t = (elapsed.as_secs_f32() / self.duration.as_secs_f32()).clamp(0.0, 1.0);
        let eased = 1.0 - (1.0 - t).powi(3);
        (self.from + (self.target - self.from) * eased, true)
    }

    pub fn retarget(&mut self, target: f32, now: Duration, duration: Duration) {
        self.from = self.sample(now).0;
        self.target = target;
        let scaled = if target == 0.0 {
            duration.mul_f32(0.78)
        } else {
            duration
        };
        self.duration = scaled.mul_f32((target - self.from).abs());
        self.lead = if target == 0.0 && (self.from - 1.0).abs() < 1e-4 {
            FIRST_FRAME_EXIT_LEAD.min(self.duration)
        } else {
            Duration::ZERO
        };
        self.start = now;
    }

    pub fn exiting(&self) -> bool {
        self.target == 0.0
    }

    pub fn end(&self) -> Duration {
        self.start + self.duration.saturating_sub(self.lead)
    }
}

/// Composable Y-axis FLIP offset transition settling smoothly back to `0.0`.
#[derive(Clone, Copy, Debug)]
pub(super) struct ShiftMotion {
    from: f32,
    start: Duration,
    lead: Duration,
    duration: Duration,
}

impl ShiftMotion {
    pub const fn none() -> Self {
        Self {
            from: 0.0,
            start: Duration::ZERO,
            lead: Duration::ZERO,
            duration: Duration::ZERO,
        }
    }

    pub fn add_delta(&mut self, delta_y: f32, now: Duration, duration: Duration) {
        if delta_y.abs() <= 0.5 {
            return;
        }
        let (current, _) = self.sample(now);
        let combined = current + delta_y;
        if combined.abs() <= 0.5 || duration.is_zero() {
            *self = Self::none();
            return;
        }
        self.from = combined;
        self.start = now;
        self.lead = FIRST_FRAME_ENTER_LEAD.min(duration);
        self.duration = duration;
    }

    pub fn sample(&self, now: Duration) -> (f32, bool) {
        if self.duration.is_zero() || self.from.abs() <= 0.05 {
            return (0.0, false);
        }
        let elapsed = now.saturating_sub(self.start).saturating_add(self.lead);
        if elapsed >= self.duration {
            return (0.0, false);
        }
        let t = (elapsed.as_secs_f32() / self.duration.as_secs_f32()).clamp(0.0, 1.0);
        let remaining = (1.0 - t).powi(3);
        (self.from * remaining, true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn motion_cubic_ease_out_immediate_first_frame_and_retarget() {
        let t0 = Duration::from_secs(1);
        let dur = Duration::from_millis(280);
        let mut motion = Motion::new(t0, dur);

        // First-frame lead ensures enter starts visibly rather than stalling at 0.0.
        let (initial, active) = motion.sample(t0);
        assert!(active);
        assert!(initial > 0.1 && initial < 0.3, "initial={initial}");

        // Midpoint cubic ease-out reaches higher than linear (0.5).
        let (mid, mid_active) = motion.sample(t0 + Duration::from_millis(124));
        assert!(mid_active);
        assert!(mid > 0.75, "mid={mid}");

        // Retargeting mid-transition back to exit runs smoothly without jumping.
        motion.retarget(0.0, t0 + Duration::from_millis(124), dur);
        assert!(motion.exiting());
        let (at_turn, _) = motion.sample(t0 + Duration::from_millis(124));
        assert!((at_turn - mid).abs() < 1e-4);
        assert_eq!(motion.sample(motion.end()), (0.0, false));

        // Ensure lead still works cleanly even when now == Duration::ZERO.
        let zero_motion = Motion::new(Duration::ZERO, dur);
        let (zero_initial, zero_active) = zero_motion.sample(Duration::ZERO);
        assert!(zero_active);
        assert!(zero_initial > 0.1, "zero_initial={zero_initial}");
    }

    #[test]
    fn shift_motion_composes_in_flight_deltas() {
        let t0 = Duration::from_secs(2);
        let dur = Duration::from_millis(260);
        let mut shift = ShiftMotion::none();
        assert_eq!(shift.sample(t0), (0.0, false));

        shift.add_delta(84.0, t0, dur);
        let (offset_a, active_a) = shift.sample(t0 + Duration::from_millis(100));
        assert!(active_a);
        assert!(offset_a > 0.0 && offset_a < 84.0);

        // Adding another delta mid-flight preserves remaining offset without snapping.
        shift.add_delta(84.0, t0 + Duration::from_millis(100), dur);
        let (offset_b, active_b) = shift.sample(t0 + Duration::from_millis(100));
        assert!(active_b);
        assert!(offset_b > offset_a);
        assert_eq!(shift.sample(t0 + Duration::from_secs(1)), (0.0, false));
    }

    #[test]
    fn entry_pauses_and_resumes_deadline_on_hover_focus_and_window_activity() {
        let t0 = Duration::from_secs(10);
        let mut entry = Entry {
            id: ToastId(1),
            toast: Toast::new("Saved"),
            hovered: false,
            focused: false,
            remaining: Some(Duration::from_secs(4)),
            deadline: None,
            motion: Motion::new(t0, Duration::ZERO),
            shift: ShiftMotion::none(),
            measured_height: DEFAULT_ESTIMATED_CARD_HEIGHT,
        };

        entry.sync_deadline(t0, true);
        assert_eq!(entry.deadline, Some(t0 + Duration::from_secs(4)));

        // Hover after 1.5s preserves 2.5s remaining and clears deadline.
        entry.hovered = true;
        entry.sync_deadline(t0 + Duration::from_millis(1500), true);
        assert_eq!(entry.deadline, None);
        assert_eq!(entry.remaining, Some(Duration::from_millis(2500)));

        // Unhover resumes for remaining 2.5s.
        entry.hovered = false;
        entry.sync_deadline(t0 + Duration::from_secs(3), true);
        assert_eq!(entry.deadline, Some(t0 + Duration::from_millis(5500)));

        // Inactive window also pauses countdown.
        entry.sync_deadline(t0 + Duration::from_millis(3500), false);
        assert_eq!(entry.deadline, None);
        assert_eq!(entry.remaining, Some(Duration::from_millis(2000)));
    }
}
