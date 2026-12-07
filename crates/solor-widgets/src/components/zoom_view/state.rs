//! Reactive viewport geometry, zoom, and clamped pan state for [`super::ZoomView`].
use std::{cell::RefCell, rc::Rc, time::Duration};

use anyhow::{Result, ensure};
use solor::{
    Context, Instant, Signal,
    layout::{Origin, Size},
    platform::SurfaceRect,
    pointer::PointerId,
    px,
};

const DEFAULT_MAX_ZOOM: f32 = 8.0;
const DRAG_THRESHOLD_PX: f32 = 4.0;
const DOUBLE_CLICK_WINDOW: Duration = Duration::from_millis(380);
const DOUBLE_CLICK_SLOP_PX: f32 = 8.0;

/// Reactive viewport zoom and pan metrics exposed by [`ZoomState`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ZoomSnapshot {
    /// Current zoom multiplier relative to fit (`1.0` = full fit inside viewport).
    pub zoom: f32,
    /// Clamped pan offset in logical pixels relative to viewport center.
    pub offset: Origin,
    /// Intrinsic logical size / aspect reference of the zoomed content.
    pub content_size: Size,
    /// Maximum allowed zoom multiplier (`>= 1.0`).
    pub max_zoom: f32,
}

#[derive(Clone, Copy, Debug)]
struct ZoomDrag {
    pointer_id: PointerId,
    start: Origin,
    start_pan: Origin,
    claimed: bool,
}

#[derive(Clone, Copy, Debug)]
struct ClickRecord {
    at: Instant,
    position: Origin,
}

#[derive(Default)]
struct ZoomRuntime {
    viewport: Option<SurfaceRect>,
    drag: Option<ZoomDrag>,
    last_click: Option<ClickRecord>,
}

/// Validates finite, strictly positive content dimensions.
pub(crate) fn validate_content_size(size: Size) -> Result<()> {
    let w = size.width.get();
    let h = size.height.get();
    ensure!(
        w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0,
        "zoom content dimensions must be finite and positive, got ({w}, {h})"
    );
    Ok(())
}

/// Computes the aspect-preserving fit box for `content` inside `viewport`.
pub(crate) fn fitted_size(viewport: Size, content: Size) -> Size {
    let vw = viewport.width.get();
    let vh = viewport.height.get();
    let cw = content.width.get();
    let ch = content.height.get();
    if vw <= 0.0 || vh <= 0.0 || cw <= 0.0 || ch <= 0.0 {
        return viewport;
    }
    let scale = (vw / cw).min(vh / ch);
    Size {
        width: px(cw * scale),
        height: px(ch * scale),
    }
}

/// Clamps pan offset so zoomed content cannot leave empty gaps past viewport edges.
pub(crate) fn clamp_pan(pan: Origin, zoom: f32, fitted: Size, viewport: Size) -> Origin {
    let max_x = ((fitted.width.get() * zoom - viewport.width.get()) * 0.5).max(0.0);
    let max_y = ((fitted.height.get() * zoom - viewport.height.get()) * 0.5).max(0.0);
    Origin {
        x: px(pan.x.get().clamp(-max_x, max_x)),
        y: px(pan.y.get().clamp(-max_y, max_y)),
    }
}

/// Computes the updated `(zoom, offset)` after zooming toward `target_zoom` anchored at `pointer`.
pub(crate) fn zoom_around_point(
    snap: ZoomSnapshot,
    target_zoom: f32,
    viewport_bounds: SurfaceRect,
    pointer: Origin,
) -> (f32, Origin) {
    if !target_zoom.is_finite() || !pointer.x.get().is_finite() || !pointer.y.get().is_finite() {
        return (snap.zoom, snap.offset);
    }
    let next_zoom = target_zoom.clamp(1.0, snap.max_zoom);
    let vp_size = viewport_bounds.size;
    let fitted = fitted_size(vp_size, snap.content_size);
    let center_x = viewport_bounds.origin.x.get() + vp_size.width.get() * 0.5;
    let center_y = viewport_bounds.origin.y.get() + vp_size.height.get() * 0.5;
    let rel_x = pointer.x.get() - center_x;
    let rel_y = pointer.y.get() - center_y;
    let ratio = if snap.zoom > 0.0 {
        next_zoom / snap.zoom
    } else {
        1.0
    };
    let raw_pan = Origin {
        x: px(rel_x - (rel_x - snap.offset.x.get()) * ratio),
        y: px(rel_y - (rel_y - snap.offset.y.get()) * ratio),
    };
    let clamped = clamp_pan(raw_pan, next_zoom, fitted, vp_size);
    (next_zoom, clamped)
}

/// Retained zoom and pan controller shared with [`super::ZoomView`].
///
/// Zoom `1.0` fits the entire content inside the viewport while preserving the
/// configured `content_size` aspect ratio.
#[derive(Clone)]
pub struct ZoomState {
    snapshot: Signal<ZoomSnapshot>,
    runtime: Rc<RefCell<ZoomRuntime>>,
}

impl ZoomState {
    /// Creates retained zoom state initialized at fit (`1.0`) for `content_size`.
    pub fn new(cx: &mut Context<'_>, content_size: Size) -> Result<Self> {
        validate_content_size(content_size)?;
        Ok(Self {
            snapshot: cx.signal(ZoomSnapshot {
                zoom: 1.0,
                offset: Origin::default(),
                content_size,
                max_zoom: DEFAULT_MAX_ZOOM,
            }),
            runtime: Rc::new(RefCell::new(ZoomRuntime::default())),
        })
    }

    /// Returns the reactive [`Signal<ZoomSnapshot>`] updated on zoom, pan, or reset.
    pub fn state_signal(&self) -> Signal<ZoomSnapshot> {
        self.snapshot
    }

    /// Reads the current snapshot.
    pub fn snapshot(&self, cx: &Context<'_>) -> Result<ZoomSnapshot> {
        Ok(*cx.read(self.snapshot)?)
    }

    /// Returns the current zoom multiplier (`1.0` = fit).
    pub fn zoom(&self, cx: &Context<'_>) -> Result<f32> {
        Ok(cx.read(self.snapshot)?.zoom)
    }

    /// Returns the current pan offset in logical pixels relative to viewport center.
    pub fn offset(&self, cx: &Context<'_>) -> Result<Origin> {
        Ok(cx.read(self.snapshot)?.offset)
    }

    /// Returns the configured logical content dimensions.
    pub fn content_size(&self, cx: &Context<'_>) -> Result<Size> {
        Ok(cx.read(self.snapshot)?.content_size)
    }

    /// Returns the maximum zoom multiplier.
    pub fn max_zoom(&self, cx: &Context<'_>) -> Result<f32> {
        Ok(cx.read(self.snapshot)?.max_zoom)
    }

    /// Replaces the content dimensions / aspect ratio and resets zoom back to fit (`1.0`).
    pub fn set_content_size(&self, cx: &mut Context<'_>, content_size: Size) -> Result<()> {
        validate_content_size(content_size)?;
        let current = *cx.read(self.snapshot)?;
        if current.content_size != content_size {
            self.cancel_drag();
            cx.set(
                self.snapshot,
                ZoomSnapshot {
                    zoom: 1.0,
                    offset: Origin::default(),
                    content_size,
                    max_zoom: current.max_zoom,
                },
            )?;
        }
        Ok(())
    }

    /// Updates the maximum zoom multiplier (`>= 1.0`, default `8.0`) and re-clamps current zoom.
    pub fn set_max_zoom(&self, cx: &mut Context<'_>, max_zoom: f32) -> Result<()> {
        ensure!(
            max_zoom.is_finite() && max_zoom >= 1.0,
            "maximum zoom must be finite and at least 1.0, got {max_zoom}"
        );
        let mut current = *cx.read(self.snapshot)?;
        current.max_zoom = max_zoom;
        current.zoom = current.zoom.clamp(1.0, max_zoom);
        if let Some(vp) = self.runtime.borrow().viewport {
            let fitted = fitted_size(vp.size, current.content_size);
            current.offset = clamp_pan(current.offset, current.zoom, fitted, vp.size);
        }
        cx.set(self.snapshot, current)
    }

    /// Zooms around the current viewport center, clamped to `1.0..=max_zoom`.
    pub fn zoom_to(&self, cx: &mut Context<'_>, zoom: f32) -> Result<ZoomSnapshot> {
        ensure!(zoom.is_finite(), "zoom factor must be finite");
        self.cancel_drag();
        let center = self
            .runtime
            .borrow()
            .viewport
            .map(|vp| Origin {
                x: px(vp.origin.x.get() + vp.size.width.get() * 0.5),
                y: px(vp.origin.y.get() + vp.size.height.get() * 0.5),
            })
            .unwrap_or_default();
        self.zoom_at(cx, zoom, center)
    }

    /// Zooms anchored around `position` (in view-local logical pixels), clamped to `1.0..=max_zoom`.
    pub fn zoom_at(
        &self,
        cx: &mut Context<'_>,
        zoom: f32,
        position: Origin,
    ) -> Result<ZoomSnapshot> {
        ensure!(zoom.is_finite(), "zoom factor must be finite");
        let current = *cx.read(self.snapshot)?;
        let Some(vp) = self.runtime.borrow().viewport else {
            let next_zoom = zoom.clamp(1.0, current.max_zoom);
            let next = ZoomSnapshot {
                zoom: next_zoom,
                offset: if next_zoom <= 1.0 {
                    Origin::default()
                } else {
                    current.offset
                },
                ..current
            };
            cx.set(self.snapshot, next)?;
            return Ok(next);
        };
        let (next_zoom, offset) = zoom_around_point(current, zoom, vp, position);
        let next = ZoomSnapshot {
            zoom: next_zoom,
            offset,
            ..current
        };
        cx.set(self.snapshot, next)?;
        Ok(next)
    }

    /// Pans by `(dx, dy)` logical pixels, clamped within the active zoomed bounds.
    pub fn pan_by(&self, cx: &mut Context<'_>, dx: f32, dy: f32) -> Result<ZoomSnapshot> {
        ensure!(dx.is_finite() && dy.is_finite(), "pan delta must be finite");
        let current = *cx.read(self.snapshot)?;
        if current.zoom <= 1.0 {
            return Ok(current);
        }
        let raw = Origin {
            x: px(current.offset.x.get() + dx),
            y: px(current.offset.y.get() + dy),
        };
        let clamped = match self.runtime.borrow().viewport {
            Some(vp) => clamp_pan(
                raw,
                current.zoom,
                fitted_size(vp.size, current.content_size),
                vp.size,
            ),
            None => raw,
        };
        let next = ZoomSnapshot {
            offset: clamped,
            ..current
        };
        cx.set(self.snapshot, next)?;
        Ok(next)
    }

    /// Resets zoom to fit (`1.0`) and clears pan offset.
    pub fn reset(&self, cx: &mut Context<'_>) -> Result<ZoomSnapshot> {
        self.cancel_drag();
        let current = *cx.read(self.snapshot)?;
        let next = ZoomSnapshot {
            zoom: 1.0,
            offset: Origin::default(),
            ..current
        };
        cx.set(self.snapshot, next)?;
        Ok(next)
    }

    pub(crate) fn record_viewport(&self, bounds: SurfaceRect) {
        self.runtime.borrow_mut().viewport = Some(bounds);
    }

    pub(crate) fn record_click_is_double(&self, now: Instant, position: Origin) -> bool {
        let mut rt = self.runtime.borrow_mut();
        if let Some(prev) = rt.last_click
            && now.saturating_duration_since(prev.at) <= DOUBLE_CLICK_WINDOW
        {
            let dx = position.x.get() - prev.position.x.get();
            let dy = position.y.get() - prev.position.y.get();
            if dx.hypot(dy) <= DOUBLE_CLICK_SLOP_PX {
                rt.last_click = None;
                return true;
            }
        }
        rt.last_click = Some(ClickRecord { at: now, position });
        false
    }

    pub(crate) fn begin_drag(
        &self,
        pointer_id: PointerId,
        position: Origin,
        cx: &Context<'_>,
    ) -> Result<bool> {
        let snap = *cx.read(self.snapshot)?;
        if snap.zoom <= 1.0 || !position.x.get().is_finite() || !position.y.get().is_finite() {
            return Ok(false);
        }
        self.runtime.borrow_mut().drag = Some(ZoomDrag {
            pointer_id,
            start: position,
            start_pan: snap.offset,
            claimed: false,
        });
        Ok(true)
    }

    pub(crate) fn move_drag(
        &self,
        pointer_id: PointerId,
        position: Origin,
        cx: &mut Context<'_>,
    ) -> Result<Option<ZoomSnapshot>> {
        if !position.x.get().is_finite() || !position.y.get().is_finite() {
            return Ok(None);
        }
        let (start, start_pan, claimed, viewport) = {
            let mut rt = self.runtime.borrow_mut();
            let viewport = rt.viewport;
            let Some(drag) = rt.drag.as_mut().filter(|d| d.pointer_id == pointer_id) else {
                return Ok(None);
            };
            let dx = position.x.get() - drag.start.x.get();
            let dy = position.y.get() - drag.start.y.get();
            if !drag.claimed && dx.abs().max(dy.abs()) <= DRAG_THRESHOLD_PX {
                return Ok(None);
            }
            drag.claimed = true;
            let start = drag.start;
            let start_pan = drag.start_pan;
            rt.last_click = None;
            (start, start_pan, true, viewport)
        };
        if !claimed {
            return Ok(None);
        }
        let current = *cx.read(self.snapshot)?;
        let raw = Origin {
            x: px(start_pan.x.get() + (position.x.get() - start.x.get())),
            y: px(start_pan.y.get() + (position.y.get() - start.y.get())),
        };
        let clamped = match viewport {
            Some(vp) => clamp_pan(
                raw,
                current.zoom,
                fitted_size(vp.size, current.content_size),
                vp.size,
            ),
            None => raw,
        };
        let next = ZoomSnapshot {
            offset: clamped,
            ..current
        };
        if next != current {
            cx.set(self.snapshot, next)?;
            Ok(Some(next))
        } else {
            Ok(None)
        }
    }

    pub(crate) fn on_pointer_up(&self, pointer_id: PointerId, position: Origin) -> bool {
        let mut rt = self.runtime.borrow_mut();
        if let Some(last) = rt.last_click {
            let dx = position.x.get() - last.position.x.get();
            let dy = position.y.get() - last.position.y.get();
            if dx.hypot(dy) > DOUBLE_CLICK_SLOP_PX {
                rt.last_click = None;
            }
        }
        if rt.drag.is_some_and(|d| d.pointer_id == pointer_id) {
            return rt.drag.take().is_some_and(|d| d.claimed);
        }
        false
    }

    pub(crate) fn cancel_drag(&self) {
        let mut rt = self.runtime.borrow_mut();
        rt.drag = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn size_px(w: f32, h: f32) -> Size {
        Size {
            width: px(w),
            height: px(h),
        }
    }

    #[test]
    fn fit_math_preserves_aspect_and_clamps_pan_to_viewport_edges() {
        let viewport = size_px(400.0, 300.0);
        // 1200x800 (3:2) fits width=400, height=266.667 inside 400x300.
        let fitted = fitted_size(viewport, size_px(1200.0, 800.0));
        assert!((fitted.width.get() - 400.0).abs() < 1e-3);
        assert!((fitted.height.get() - (800.0 / 3.0)).abs() < 1e-3);

        // At zoom=1.0, pan must clamp to (0, 0).
        let at_fit = clamp_pan(
            Origin {
                x: px(50.0),
                y: px(-40.0),
            },
            1.0,
            fitted,
            viewport,
        );
        assert_eq!(at_fit, Origin::default());

        // At zoom=2.0, fitted size is 800 x 533.333 -> max pan is (200, 116.667).
        let zoomed = clamp_pan(
            Origin {
                x: px(999.0),
                y: px(-999.0),
            },
            2.0,
            fitted,
            viewport,
        );
        assert!((zoomed.x.get() - 200.0).abs() < 1e-3);
        assert!((zoomed.y.get() + ((800.0 / 3.0) * 2.0 - 300.0) * 0.5).abs() < 1e-3);
    }

    #[test]
    fn pointer_anchored_zoom_keeps_focal_point_stationary() {
        let vp_rect = SurfaceRect {
            origin: Origin {
                x: px(10.0),
                y: px(20.0),
            },
            size: size_px(400.0, 300.0),
        };
        let snap = ZoomSnapshot {
            zoom: 1.0,
            offset: Origin::default(),
            content_size: size_px(1200.0, 800.0),
            max_zoom: 8.0,
        };
        // Pointer 60px right of viewport center: relative = (60, 0).
        // Zooming 1 -> 2 shifts pan by rel - rel * 2 = -60 (bounded within max_x = 200).
        let pointer = Origin {
            x: px(210.0 + 60.0),
            y: px(170.0),
        };
        let (zoom, pan) = zoom_around_point(snap, 2.0, vp_rect, pointer);
        assert_eq!(zoom, 2.0);
        assert!((pan.x.get() + 60.0).abs() < 1e-4);
        assert!(pan.y.get().abs() < 1e-4);
    }
}
