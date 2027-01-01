use std::time::Duration;

use solor::{Fill, Rgba, layout::Origin, px};

#[inline]
pub(crate) fn lerp_f32(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Evaluates a 1D CSS `cubic-bezier(x1, y1, x2, y2)` easing curve at linear progress `x`.
pub(crate) fn cubic_bezier_1d(x1: f32, y1: f32, x2: f32, y2: f32, x: f32) -> f32 {
    if x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    let at = |a: f32, b: f32, t: f32| {
        let inv = 1.0 - t;
        3.0 * a * t * inv * inv + 3.0 * b * t * t * inv + t * t * t
    };
    let mut lo = 0.0_f32;
    let mut hi = 1.0_f32;
    let mut t = x;
    for _ in 0..16 {
        if at(x1, x2, t) < x {
            lo = t;
        } else {
            hi = t;
        }
        t = 0.5 * (lo + hi);
    }
    at(y1, y2, t)
}

pub(crate) const FIRST_FRAME_LEAD: Duration = Duration::from_millis(16);

#[inline]
pub(crate) fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t >= 1.0 {
        1.0
    } else {
        1.0 - (1.0 - t).powi(3)
    }
}

#[inline]
pub(crate) fn eased_progress(elapsed: Duration, duration: Duration) -> f32 {
    let duration_secs = duration.as_secs_f32();
    if duration_secs <= 0.0 {
        return 1.0;
    }
    ease_out_cubic(elapsed.as_secs_f32() / duration_secs)
}

/// Scalar transition state with immediate first-frame lead and cubic ease-out settling.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ValueTransition {
    from: f32,
    target: f32,
    start: Option<Duration>,
}

impl ValueTransition {
    pub(crate) fn new(initial: f32) -> Self {
        Self {
            from: initial,
            target: initial,
            start: None,
        }
    }

    /// Advances the scalar transition at frame timestamp `now` and returns the next interpolated value.
    pub(crate) fn step(
        &mut self,
        now: Duration,
        current: f32,
        target: f32,
        duration: Duration,
    ) -> f32 {
        let duration_secs = duration.as_secs_f32();
        if duration_secs <= 0.0 {
            self.start = None;
            self.from = target;
            self.target = target;
            return target;
        }
        if (self.target - target).abs() > 1e-4 || self.start.is_none() {
            self.from = current;
            self.target = target;
            self.start = Some(now);
        }
        let start = self.start.unwrap_or(now);
        let elapsed = now.saturating_sub(start).saturating_add(FIRST_FRAME_LEAD);
        let raw_t = (elapsed.as_secs_f32() / duration_secs).clamp(0.0, 1.0);
        if raw_t >= 1.0 {
            self.start = None;
            self.from = target;
            target
        } else {
            self.from + (target - self.from) * ease_out_cubic(raw_t)
        }
    }
}

pub(crate) const SPRING_PRESS: (f32, f32) = (26.0, 0.78);
pub(crate) const SPRING_BUTTON_PRESS_IN: (f32, f32) = (27.5, 0.76);
pub(crate) const SPRING_BUTTON_PRESS_OUT: (f32, f32) = (18.5, 0.60);
pub(crate) const SPRING_HOVER_X: (f32, f32) = (20.0, 0.76);
pub(crate) const SPRING_HOVER_Y: (f32, f32) = (17.0, 0.72);
pub(crate) const SPRING_FOLLOW: (f32, f32) = (30.0, 1.0);
pub(crate) const SPRING_DRAG: (f32, f32) = (40.0, 0.999);
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct SpringState {
    pub value: f32,
    pub velocity: f32,
}

impl SpringState {
    pub(crate) const fn settled(initial: f32) -> Self {
        Self {
            value: initial,
            velocity: 0.0,
        }
    }

    pub(crate) fn snap(&mut self, target: f32) {
        self.value = target;
        self.velocity = 0.0;
    }

    /// Advances the spring toward `target` over `dt` seconds with angular speed `omega` (rad/s)
    /// and damping ratio `zeta` (`< 1.0` bounces). Returns `true` while still in motion.
    pub(crate) fn step(&mut self, target: f32, omega: f32, zeta: f32, dt: f32) -> bool {
        if !dt.is_finite() || dt <= 0.0 || !omega.is_finite() || omega <= 0.0 {
            return (self.value - target).abs() > 1e-4;
        }
        let dt = dt.min(0.05);
        let d = self.value - target;
        if zeta > 0.9995 {
            let b = self.velocity + omega * d;
            let e = (-omega * dt).exp();
            self.value = target + (d + b * dt) * e;
            self.velocity = (self.velocity - omega * b * dt) * e;
        } else {
            let wd = omega * (1.0 - zeta * zeta).sqrt();
            let b = (self.velocity + zeta * omega * d) / wd;
            let e = (-zeta * omega * dt).exp();
            let cos = (wd * dt).cos();
            let sin = (wd * dt).sin();
            let x = (d * cos + b * sin) * e;
            self.value = target + x;
            self.velocity = e * wd * (b * cos - d * sin) - zeta * omega * x;
        }
        let scale = target.abs().max(1.0);
        let settled =
            (self.value - target).abs() < 5e-4 * scale && self.velocity.abs() < 0.005 * scale;
        if settled {
            self.snap(target);
        }
        !settled
    }
}

/// Frame delta tracker that prevents stale deltas when waking from idle.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct FrameClock {
    last: Option<Duration>,
}

impl FrameClock {
    pub(crate) fn dt(&mut self, now: Duration) -> f32 {
        let dt = match self.last {
            Some(prev) => now.saturating_sub(prev).as_secs_f32().clamp(0.004, 0.05),
            None => 1.0 / 60.0,
        };
        self.last = Some(now);
        dt
    }

    pub(crate) fn reset(&mut self) {
        self.last = None;
    }
}

#[inline]
pub(crate) fn scale_fill_alpha(fill: Fill, factor: f32) -> Fill {
    let f = factor.clamp(0.0, 1.0);
    match fill {
        Fill::Solid(c) => Fill::Solid(Rgba::new(
            c.red,
            c.green,
            c.blue,
            (f32::from(c.alpha) * f).round().clamp(0.0, 255.0) as u8,
        )),
        other => other,
    }
}

#[inline]
pub(crate) fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    if (edge1 - edge0).abs() <= 1e-6 {
        return if x >= edge1 { 1.0 } else { 0.0 };
    }
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
pub(crate) fn rubber_band(offset: f32, limit: f32, resistance: f32) -> f32 {
    if limit <= 0.0 || !offset.is_finite() {
        return 0.0;
    }
    offset.signum() * limit * (1.0 - 1.0 / ((offset.abs() * resistance) / limit + 1.0))
}

#[inline]
pub(crate) fn arc_points(
    cx: f32,
    cy: f32,
    radius: f32,
    start_angle: f32,
    sweep: f32,
    segments: usize,
) -> Vec<Origin> {
    let n = segments.max(2);
    (0..=n)
        .map(|i| {
            let theta = start_angle + sweep * (i as f32 / n as f32);
            Origin {
                x: px(cx + radius * theta.cos()),
                y: px(cy + radius * theta.sin()),
            }
        })
        .collect()
}

#[inline]
pub(crate) fn stagger_item_reveal(progress: f32, is_open: bool, item_index: usize) -> f32 {
    if !is_open {
        smoothstep(0.0, 0.70, progress)
    } else {
        let delay = (item_index.min(8) as f32) * 0.045;
        smoothstep(delay, (delay + 0.36).min(1.0), progress)
    }
}

pub(crate) fn circle_points(
    cx: f32,
    cy: f32,
    radius: f32,
    steps: usize,
) -> Vec<solor::layout::Origin> {
    (0..steps)
        .map(|i| {
            let angle = (i as f32 / steps as f32) * std::f32::consts::TAU;
            solor::layout::Origin {
                x: solor::px(cx + radius * angle.cos()),
                y: solor::px(cy + radius * angle.sin()),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn value_transition_advances_first_frame_retargets_and_settles() {
        let duration = Duration::from_millis(100);
        let mut tr = ValueTransition::new(0.0);

        // First frame immediately steps forward due to FIRST_FRAME_LEAD rather than stalling at 0.0.
        let v1 = tr.step(Duration::from_millis(50), 0.0, 1.0, duration);
        assert!(
            v1 > 0.3 && v1 < 1.0,
            "expected immediate first-frame lead, got {v1}"
        );

        // Mid-flight retarget preserves current position and reverses cleanly toward 0.0.
        let v2 = tr.step(Duration::from_millis(70), v1, 0.0, duration);
        assert!(
            v2 < v1 && v2 > 0.0,
            "expected retarget toward 0.0, got {v2} (from {v1})"
        );

        // Reaching duration settles strictly at exact target.
        let settled = tr.step(Duration::from_millis(200), v2, 0.0, duration);
        assert_eq!(settled, 0.0);

        // Zero duration snaps immediately.
        assert_eq!(tr.step(Duration::ZERO, 0.25, 1.0, Duration::ZERO), 1.0);
    }

    #[test]
    fn cubic_bezier_1d_matches_endpoints_symmetry_and_anticipation() {
        assert_eq!(cubic_bezier_1d(0.4, 0.0, 0.6, 1.0, 0.0), 0.0);
        assert_eq!(cubic_bezier_1d(0.4, 0.0, 0.6, 1.0, 1.0), 1.0);
        assert!((cubic_bezier_1d(0.4, 0.0, 0.6, 1.0, 0.5) - 0.5).abs() < 1e-3);

        let early = cubic_bezier_1d(0.35, -0.02, 0.43, 1.0, 0.008);
        assert!(early < 0.0, "expected anticipation dip < 0, got {early}");
        assert_eq!(cubic_bezier_1d(0.35, -0.02, 0.43, 1.0, 1.0), 1.0);
    }
}
