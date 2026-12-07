//! Vector sticky elastic tether painted behind a dragged dismissible [`super::Badge`].
use anyhow::Result;
use solor::{Fill, PaintContext, layout::Origin, px};

use super::motion::Vec2;

const BRIDGE_SAMPLES: usize = 12;

pub(super) fn paint_elastic_tether(
    paint_cx: &mut PaintContext<'_>,
    offset: Vec2,
    threshold: f32,
    fill: Fill,
) -> Result<()> {
    let distance = offset.length();
    if distance <= 3.0 || distance >= threshold || threshold <= 0.0 {
        return Ok(());
    }
    let width = paint_cx.size.width.get();
    let height = paint_cx.size.height.get();
    if width <= 0.0 || height <= 0.0 {
        return Ok(());
    }

    let anchor_center = Vec2::new(width * 0.5, height * 0.5);
    let dragged_center = anchor_center + offset;
    let tension = (distance / threshold).clamp(0.0, 1.0);
    let bubble_radius = (height * 0.5).max(1.0);
    let anchor_radius = bubble_radius * (1.0 - tension * 0.55).max(0.35);
    let target_radius = bubble_radius * (1.0 - tension * 0.05);

    let unit = Vec2::new(offset.x / distance, offset.y / distance);
    let normal = Vec2::new(-unit.y, unit.x);

    let a1 = anchor_center + normal * anchor_radius;
    let a2 = anchor_center - normal * anchor_radius;
    let b1 = dragged_center + normal * target_radius;
    let b2 = dragged_center - normal * target_radius;

    let mid = (anchor_center + dragged_center) * 0.5;
    let mid_half = anchor_radius.min(target_radius) * (0.72 - tension * 0.60).max(0.10);
    let ctrl_offset = 2.0 * mid_half - 0.5 * (anchor_radius + target_radius);
    let c1 = mid + normal * ctrl_offset;
    let c2 = mid - normal * ctrl_offset;

    let mut points = Vec::with_capacity((BRIDGE_SAMPLES + 1) * 2);
    for i in 0..=BRIDGE_SAMPLES {
        let t = i as f32 / BRIDGE_SAMPLES as f32;
        points.push(quad_bezier(a1, c1, b1, t));
    }
    for i in 0..=BRIDGE_SAMPLES {
        let t = i as f32 / BRIDGE_SAMPLES as f32;
        points.push(quad_bezier(b2, c2, a2, t));
    }

    paint_cx.fill_circle(
        Origin {
            x: px(anchor_center.x),
            y: px(anchor_center.y),
        },
        px(anchor_radius),
        fill.clone(),
    )?;
    paint_cx.fill_polygon(points, fill.clone())?;
    paint_cx.fill_circle(
        Origin {
            x: px(dragged_center.x),
            y: px(dragged_center.y),
        },
        px(target_radius),
        fill,
    )?;

    Ok(())
}

fn quad_bezier(p0: Vec2, p1: Vec2, p2: Vec2, t: f32) -> Origin {
    let inv = 1.0 - t;
    let w0 = inv * inv;
    let w1 = 2.0 * inv * t;
    let w2 = t * t;
    Origin {
        x: px(p0.x * w0 + p1.x * w1 + p2.x * w2),
        y: px(p0.y * w0 + p1.y * w1 + p2.y * w2),
    }
}
