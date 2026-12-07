//! Drag physics, velocity projection, quartic dismiss flight, and damped-spring snapback
//! matching `gpui-fusion`'s `Badge` motion model.
use std::time::Duration;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Vec2 {
    pub x: f32,
    pub y: f32,
}

impl Vec2 {
    pub const ZERO: Self = Self { x: 0.0, y: 0.0 };

    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    pub fn length(self) -> f32 {
        self.x.hypot(self.y)
    }
}

impl std::ops::Add for Vec2 {
    type Output = Self;

    fn add(self, rhs: Self) -> Self {
        Self::new(self.x + rhs.x, self.y + rhs.y)
    }
}

impl std::ops::Sub for Vec2 {
    type Output = Self;

    fn sub(self, rhs: Self) -> Self {
        Self::new(self.x - rhs.x, self.y - rhs.y)
    }
}

impl std::ops::Mul<f32> for Vec2 {
    type Output = Self;

    fn mul(self, rhs: f32) -> Self {
        Self::new(self.x * rhs, self.y * rhs)
    }
}

#[derive(Clone, Copy)]
struct Drag {
    pointer: Vec2,
    origin: Vec2,
    last: Vec2,
    sampled: Duration,
}

#[derive(Clone, Copy)]
struct Motion {
    id: u64,
    start: Duration,
    duration: Duration,
    from: Vec2,
    velocity: Vec2,
    target: Vec2,
    dismiss: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct DragVisual {
    pub offset: Vec2,
    pub opacity: f32,
    pub active: bool,
    pub dismissing: bool,
    pub completion: Option<u64>,
}

#[derive(Default)]
pub(super) struct DragState {
    offset: Vec2,
    velocity: Vec2,
    drag: Option<Drag>,
    motion: Option<Motion>,
    generation: u64,
    dismissed: bool,
}

impl DragState {
    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    pub fn is_dismissed(&self) -> bool {
        self.dismissed
    }

    pub fn reset(&mut self) {
        self.offset = Vec2::ZERO;
        self.velocity = Vec2::ZERO;
        self.drag = None;
        self.motion = None;
        self.dismissed = false;
        self.generation = self.generation.wrapping_add(1);
    }

    pub fn start(&mut self, pointer: Vec2, now: Duration) {
        self.offset = self.visual(now).offset;
        self.velocity = Vec2::ZERO;
        self.motion = None;
        self.drag = Some(Drag {
            pointer,
            origin: self.offset,
            last: pointer,
            sampled: now,
        });
    }

    pub fn move_to(&mut self, pointer: Vec2, now: Duration) {
        let Some(drag) = &mut self.drag else {
            return;
        };
        let dt = now.saturating_sub(drag.sampled).as_secs_f32();
        // A release at the last sampled position must not erase the flick velocity.
        if pointer != drag.last || dt > 0.08 {
            let denom = dt.max(0.001);
            let sample = Vec2::new(
                (pointer.x - drag.last.x) / denom,
                (pointer.y - drag.last.y) / denom,
            );
            let retain = (-dt / 0.045).exp();
            self.velocity = Vec2::new(
                self.velocity.x * retain + sample.x * (1.0 - retain),
                self.velocity.y * retain + sample.y * (1.0 - retain),
            );
            drag.last = pointer;
            drag.sampled = now;
        }
        self.offset = drag.origin + pointer - drag.pointer;
    }

    pub fn release(&mut self, pointer: Vec2, threshold: f32, now: Duration, animated: bool) {
        if self.drag.is_none() {
            return;
        }
        self.move_to(pointer, now);
        self.drag = None;
        let projected = self.offset + Vec2::new(self.velocity.x * 0.085, self.velocity.y * 0.085);
        let dismiss = projected.length() >= threshold;
        let target = if dismiss {
            let distance = projected.length().max(0.001);
            let travel = 150.0 + (self.velocity.length() * 0.055).min(170.0);
            self.offset + projected * (travel / distance)
        } else {
            Vec2::ZERO
        };
        self.animate(target, dismiss, now, animated);
    }

    pub fn cancel(&mut self, now: Duration, animated: bool) {
        self.offset = self.visual(now).offset;
        self.drag = None;
        self.velocity = Vec2::ZERO;
        self.animate(Vec2::ZERO, false, now, animated);
    }

    fn animate(&mut self, target: Vec2, dismiss: bool, now: Duration, animated: bool) {
        self.generation = self.generation.wrapping_add(1);
        self.motion = Some(Motion {
            id: self.generation,
            start: now,
            duration: if !animated {
                Duration::ZERO
            } else {
                Duration::from_millis(if dismiss { 280 } else { 460 })
            },
            from: self.offset,
            velocity: self.velocity,
            target,
            dismiss,
        });
    }

    pub fn visual(&self, now: Duration) -> DragVisual {
        let Some(m) = self.motion else {
            return DragVisual {
                offset: self.offset,
                opacity: if self.dismissed { 0.0 } else { 1.0 },
                active: false,
                dismissing: false,
                completion: None,
            };
        };
        let t = if m.duration.is_zero() {
            1.0
        } else {
            (now.saturating_sub(m.start).as_secs_f32() / m.duration.as_secs_f32()).clamp(0.0, 1.0)
        };
        let offset = if t >= 1.0 {
            m.target
        } else if m.dismiss {
            m.from + (m.target - m.from) * (1.0 - (1.0 - t).powi(4))
        } else {
            let elapsed = t * m.duration.as_secs_f32();
            let decay = (-12.0 * elapsed).exp();
            let angular = 14.0;
            // The endpoint correction settles exactly without a final position jump.
            let settle = 1.0 - t * t * t;
            let axis = |from: f32, to: f32, v: f32| {
                let x = from - to;
                to + (x * (angular * elapsed).cos()
                    + ((v + 12.0 * x) / angular) * (angular * elapsed).sin())
                    * decay
                    * settle
            };
            Vec2::new(
                axis(m.from.x, m.target.x, m.velocity.x),
                axis(m.from.y, m.target.y, m.velocity.y),
            )
        };
        DragVisual {
            offset,
            opacity: if m.dismiss {
                1.0 - t * t * (3.0 - 2.0 * t)
            } else {
                1.0
            },
            active: t < 1.0,
            dismissing: m.dismiss,
            completion: (t >= 1.0).then_some(m.id),
        }
    }

    pub fn finish(&mut self, id: u64) -> bool {
        let Some(m) = self.motion else {
            return false;
        };
        if m.id != id {
            return false;
        }
        self.offset = m.target;
        self.motion = None;
        self.velocity = Vec2::ZERO;
        self.dismissed = m.dismiss;
        m.dismiss
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flick_projection_hold_and_stale_completions() {
        let now = Duration::from_secs(10);
        let origin = Vec2::ZERO;
        let release = Vec2::new(32.0, 0.0);
        let mut state = DragState::default();
        state.start(origin, now);
        state.move_to(release, now + Duration::from_millis(20));
        state.release(release, 72.0, now + Duration::from_millis(21), false);
        let exit = state.visual(now + Duration::from_millis(21));
        assert!(exit.dismissing && !exit.active);
        let stale = exit.completion.expect("completion id");
        state.reset();
        assert!(!state.finish(stale));
        assert!(!state.is_dismissed());

        state.start(origin, now);
        state.move_to(release, now + Duration::from_millis(20));
        state.release(release, 72.0, now + Duration::from_millis(500), true);
        let returning = state.visual(now + Duration::from_millis(500));
        assert!(!returning.dismissing && returning.active);
        assert_eq!(returning.offset, release);

        let settled = state.visual(now + Duration::from_secs(1));
        assert_eq!(settled.offset, origin);
        assert!(!settled.active);
        assert!(!state.finish(settled.completion.expect("snapback completion")));
        assert!(
            state
                .visual(now + Duration::from_secs(2))
                .completion
                .is_none()
        );
    }
}
