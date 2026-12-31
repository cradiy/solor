//! Two-pass layout frame for [`super::BottomSheet`] supporting content-fit detents,
//! full-viewport expansion, and real-height slide/drag placement.
use std::{cell::Cell, rc::Rc};

use solor::{
    Element, Signal,
    layout::{
        LayoutContext, LayoutNode, LayoutOutput, MeasureContext, Metrics, Origin, Query,
        Result as LayoutResult, Size,
    },
    px,
    state::SignalId,
};

/// Live animation and drag pose consumed synchronously by [`SheetFrame`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct SheetPose {
    /// Current detent expansion progress (`0.0` = collapsed content-fit, `1.0` = full viewport).
    pub expansion: f32,
    /// Current vertical drag offset in logical pixels (positive = downward, negative = upward
    /// for expandable sheets; clamped `>= 0.0` for non-expandable sheets where upward pull is
    /// expressed through [`Self::overpull`]).
    pub drag_offset: f32,
    /// Upward elastic overpull extent in logical pixels (`>= 0.0`) added to the bottom of a
    /// non-expandable sheet so its surface stays anchored flush to the bottom edge / bar.
    pub overpull: f32,
    /// Slide-in / slide-out progress (`0.0` = open at rest, `1.0` = completely below viewport).
    pub motion: f32,
}

/// Latest measured heights published by [`SheetFrame`] during layout.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct SheetMetrics {
    /// Assigned rendered height of the sheet panel in logical pixels.
    pub height: f32,
    /// Content-fit collapsed detent height in logical pixels.
    pub collapsed: f32,
    /// Maximum available safe-viewport height in logical pixels.
    pub max_height: f32,
}

impl Default for SheetMetrics {
    fn default() -> Self {
        Self {
            height: 360.0,
            collapsed: 360.0,
            max_height: 640.0,
        }
    }
}

/// Custom [`Element`] + [`LayoutNode`] that measures the sheet panel's intrinsic natural height,
/// resolves its collapsed/expanded detent height, and places it at the bottom edge with exact
/// drag and slide-motion offsets.
pub(super) struct SheetFrame {
    pub pose_signal: Signal<SheetPose>,
    pub pose: Rc<Cell<SheetPose>>,
    pub metrics: Rc<Cell<SheetMetrics>>,
    pub max_width: f32,
    pub expandable: bool,
}

impl LayoutNode for SheetFrame {
    fn measure(&mut self, _cx: &mut MeasureContext<'_, '_>, query: Query) -> LayoutResult<Metrics> {
        let width = match query {
            Query::Exact(w) | Query::AtMost(w) => w,
            _ => px(0.0),
        };
        Ok(Metrics {
            size: Size {
                width,
                height: px(0.0),
            },
            baseline: None,
        })
    }

    fn layout(
        &mut self,
        cx: &mut LayoutContext<'_, '_>,
        assigned: Size,
    ) -> LayoutResult<LayoutOutput> {
        if cx.child_count() == 0 {
            return Ok(LayoutOutput {
                baseline: None,
                content: assigned,
            });
        }
        let panel_width = assigned.width.min(px(self.max_width));
        let pose = self.pose.get();
        let natural = cx.measure_child(0, Query::Exact(panel_width))?;
        let max_h = assigned.height.get().max(1.0);
        let cap_ratio = if self.expandable { 0.72 } else { 0.90 };
        let measured_overpull = if self.expandable {
            0.0
        } else {
            pose.overpull.max(0.0)
        };
        let base_natural = (natural.size.height.get() - measured_overpull).max(1.0);
        let collapsed = base_natural.min(max_h * cap_ratio).max(1.0);
        let gap = (max_h - collapsed).max(0.0);

        let (height, offset) = if self.expandable {
            let desired = collapsed + gap * pose.expansion - pose.drag_offset;
            let h = desired.clamp(collapsed, max_h);
            let off = (collapsed - desired).max(0.0);
            (h, off)
        } else {
            let applied_overpull = measured_overpull.min(gap);
            (collapsed + applied_overpull, pose.drag_offset.max(0.0))
        };

        cx.layout_child(
            0,
            Size {
                width: panel_width,
                height: px(height),
            },
        )?;
        let x = ((assigned.width.get() - panel_width.get()) * 0.5).max(0.0);
        let motion = pose.motion.max(0.0);
        let y = max_h - height + offset + height * motion;
        cx.place_child(0, Origin { x: px(x), y: px(y) })?;

        self.metrics.set(SheetMetrics {
            height,
            collapsed,
            max_height: max_h,
        });

        Ok(LayoutOutput {
            baseline: None,
            content: assigned,
        })
    }
}

impl Element for SheetFrame {
    fn layout_sources(&self, sources: &mut Vec<SignalId>) {
        sources.push(self.pose_signal.id());
    }
}
