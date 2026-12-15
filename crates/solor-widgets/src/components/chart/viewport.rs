//! Horizontal zoom/pan viewport state supporting pointer-anchored zoom, constrained pan,
//! and auto-follow tail tracking for live streaming charts.
use std::{cell::RefCell, rc::Rc};

use anyhow::Result;
use solor::{Context, Instant, Signal, layout::Origin, pointer::PointerId, px};

use super::{data::ChartReadContext, scale::NumericDomain};

/// Snapshot of a chart's current horizontal view window and zoom limits.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChartViewport {
    /// Explicit visible X range `(min, max)`; `None` auto-fits the full data domain.
    pub x_domain: Option<(f64, f64)>,
    /// Minimum allowed horizontal zoom multiplier (`>= 1.0`).
    pub min_zoom: f64,
    /// Maximum allowed horizontal zoom multiplier.
    pub max_zoom: f64,
    /// When `true` and zoomed in near the trailing edge, newly streamed points advance the window.
    pub follow_latest: bool,
}

impl Default for ChartViewport {
    fn default() -> Self {
        Self {
            x_domain: None,
            min_zoom: 1.0,
            max_zoom: 120.0,
            follow_latest: true,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct DragSession {
    pointer: Option<PointerId>,
    last_x: f32,
    start_x: f32,
    dragging: bool,
    last_click_at: Option<Instant>,
    last_click_pos: Origin,
}

/// Shared reactive handle controlling horizontal zoom and pan on a chart.
#[derive(Clone)]
pub struct ChartViewportState {
    state: Signal<ChartViewport>,
    drag: Rc<RefCell<DragSession>>,
}

impl ChartViewportState {
    /// Creates a fit-all [`ChartViewportState`] with default zoom bounds (`1x..=120x`).
    pub fn new(cx: &mut Context<'_>) -> Self {
        Self::with_max_zoom(cx, 120.0)
    }

    /// Creates a [`ChartViewportState`] with custom maximum horizontal zoom factor.
    pub fn with_max_zoom(cx: &mut Context<'_>, max_zoom: f64) -> Self {
        Self {
            state: cx.signal(ChartViewport {
                max_zoom: max_zoom.max(1.0),
                ..Default::default()
            }),
            drag: Rc::new(RefCell::new(DragSession::default())),
        }
    }

    /// Reads the current [`ChartViewport`] snapshot.
    pub fn viewport(&self, cx: &impl ChartReadContext) -> Result<ChartViewport> {
        Ok(*cx.read_sig(self.state)?)
    }

    pub(crate) fn signal(&self) -> Signal<ChartViewport> {
        self.state
    }

    /// Resolves the active horizontal domain clamped inside `full`.
    pub fn effective_x_domain(
        &self,
        cx: &impl ChartReadContext,
        full: NumericDomain,
    ) -> Result<NumericDomain> {
        let full = full.normalize();
        let vp = *cx.read_sig(self.state)?;
        let Some((mut min, mut max)) = vp.x_domain else {
            return Ok(full);
        };
        if !min.is_finite() || !max.is_finite() || max <= min {
            return Ok(full);
        }
        let full_span = full.span();
        let min_span = (full_span / vp.max_zoom.max(1.0)).max(f64::EPSILON);
        let span = (max - min).clamp(min_span, full_span);
        if vp.follow_latest {
            max = full.max;
            min = (max - span).max(full.min);
        } else {
            if min < full.min {
                min = full.min;
                max = (min + span).min(full.max);
            }
            if max > full.max {
                max = full.max;
                min = (max - span).max(full.min);
            }
        }
        Ok(NumericDomain { min, max }.normalize())
    }

    /// Current horizontal zoom multiplier (`>= 1.0`) relative to `full`.
    pub fn zoom_level(&self, cx: &impl ChartReadContext, full: NumericDomain) -> Result<f64> {
        let full = full.normalize();
        let eff = self.effective_x_domain(cx, full)?;
        Ok((full.span() / eff.span().max(f64::EPSILON)).max(1.0))
    }

    /// Sets an explicit X window `(min, max)` and updates `follow_latest`.
    pub fn set_x_domain(&self, cx: &mut Context<'_>, min: f64, max: f64) -> Result<ChartViewport> {
        let Some(ordered) = NumericDomain::new(min, max) else {
            return Ok(*cx.read(self.state)?);
        };
        let mut vp = *cx.read(self.state)?;
        vp.x_domain = Some((ordered.min, ordered.max));
        vp.follow_latest = false;
        cx.set(self.state, vp)?;
        Ok(vp)
    }

    /// Zooms by `factor` (`> 1.0` zooms in, `< 1.0` zooms out) anchored at `anchor_fraction` (`0..=1`).
    pub fn zoom_at(
        &self,
        cx: &mut Context<'_>,
        factor: f64,
        anchor_fraction: f64,
        full: NumericDomain,
    ) -> Result<ChartViewport> {
        let full = full.normalize();
        let full_span = full.span();
        let mut vp = *cx.read(self.state)?;
        if !factor.is_finite() || factor <= 0.0 || full_span <= f64::EPSILON {
            return Ok(vp);
        }

        let current = self.effective_x_domain(cx, full)?;
        let cur_span = current.span();
        let min_span = (full_span / vp.max_zoom.max(1.0)).max(f64::EPSILON);
        let max_span = (full_span / vp.min_zoom.max(1.0)).max(min_span);
        let target_span = (cur_span / factor).clamp(min_span, max_span);

        if target_span >= full_span * 0.998 && vp.min_zoom <= 1.001 {
            vp.x_domain = None;
            vp.follow_latest = true;
            cx.set(self.state, vp)?;
            return Ok(vp);
        }

        let anchor_t = anchor_fraction.clamp(0.0, 1.0);
        let anchor_x = current.min + anchor_t * cur_span;
        let mut next_min = anchor_x - anchor_t * target_span;
        let mut next_max = next_min + target_span;
        if next_min < full.min {
            next_min = full.min;
            next_max = (next_min + target_span).min(full.max);
        }
        if next_max > full.max {
            next_max = full.max;
            next_min = (next_max - target_span).max(full.min);
        }

        vp.x_domain = Some((next_min, next_max));
        vp.follow_latest = (full.max - next_max).abs() <= full_span * 0.015;
        cx.set(self.state, vp)?;
        Ok(vp)
    }

    /// Pans horizontally by `delta_fraction` of the current visible span, clamped inside `full`.
    pub fn pan_by_fraction(
        &self,
        cx: &mut Context<'_>,
        delta_fraction: f64,
        full: NumericDomain,
    ) -> Result<ChartViewport> {
        let full = full.normalize();
        let full_span = full.span();
        let mut vp = *cx.read(self.state)?;
        if !delta_fraction.is_finite() || vp.x_domain.is_none() {
            return Ok(vp);
        }
        let current = self.effective_x_domain(cx, full)?;
        let span = current.span();
        if span >= full_span * 0.998 {
            return Ok(vp);
        }
        let shift = delta_fraction * span;
        let mut next_min = current.min + shift;
        let mut next_max = next_min + span;
        if next_min < full.min {
            next_min = full.min;
            next_max = (next_min + span).min(full.max);
        }
        if next_max > full.max {
            next_max = full.max;
            next_min = (next_max - span).max(full.min);
        }
        vp.x_domain = Some((next_min, next_max));
        vp.follow_latest = (full.max - next_max).abs() <= full_span * 0.015;
        cx.set(self.state, vp)?;
        Ok(vp)
    }

    /// Resets the viewport to auto-fit the full domain with `follow_latest = true`.
    pub fn reset(&self, cx: &mut Context<'_>) -> Result<ChartViewport> {
        let mut vp = *cx.read(self.state)?;
        vp.x_domain = None;
        vp.follow_latest = true;
        cx.set(self.state, vp)?;
        Ok(vp)
    }

    pub(crate) fn record_click_is_double(&self, now: Instant, pos: Origin) -> bool {
        let mut drag = self.drag.borrow_mut();
        let is_double = drag.last_click_at.is_some_and(|prev| {
            let dt = now.duration_since(prev).as_secs_f32();
            let dx = pos.x.get() - drag.last_click_pos.x.get();
            let dy = pos.y.get() - drag.last_click_pos.y.get();
            dt <= 0.35 && (dx * dx + dy * dy) <= 64.0
        });
        drag.last_click_at = if is_double { None } else { Some(now) };
        drag.last_click_pos = pos;
        is_double
    }

    pub(crate) fn begin_drag(&self, pointer: PointerId, x: f32) {
        let mut drag = self.drag.borrow_mut();
        drag.pointer = Some(pointer);
        drag.last_x = x;
        drag.start_x = x;
        drag.dragging = true;
    }

    pub(crate) fn move_drag_dx(&self, pointer: PointerId, x: f32) -> Option<f32> {
        let mut drag = self.drag.borrow_mut();
        if !drag.dragging || drag.pointer != Some(pointer) {
            return None;
        }
        let dx = x - drag.last_x;
        drag.last_x = x;
        Some(dx)
    }

    pub(crate) fn end_drag(&self, pointer: PointerId) -> bool {
        let mut drag = self.drag.borrow_mut();
        if drag.pointer == Some(pointer) {
            let moved = (drag.last_x - drag.start_x).abs() > px(3.0).get();
            drag.pointer = None;
            drag.dragging = false;
            return moved;
        }
        false
    }

    pub(crate) fn cancel_drag(&self) {
        let mut drag = self.drag.borrow_mut();
        drag.pointer = None;
        drag.dragging = false;
    }

    pub(crate) fn is_dragging(&self) -> bool {
        self.drag.borrow().dragging
    }
}
