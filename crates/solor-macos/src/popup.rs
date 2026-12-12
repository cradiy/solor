//! Anchored popup placement, screen edge constraint adjustments, and input regions.
use anyhow::{Result, ensure};
use objc2_foundation::{NSPoint, NSRect, NSSize};
use solor::{
    Pixels,
    layout::{Origin, Size},
    platform::{PopupAdjustment, PopupAnchor, PopupOptions, SurfaceRect},
    px,
};
use std::io;

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) enum InputRegion {
    #[default]
    Full,
    Rects(Vec<SurfaceRect>),
}

impl InputRegion {
    pub(crate) fn from_rects(rects: Option<&[SurfaceRect]>) -> io::Result<Self> {
        let Some(rects) = rects else {
            return Ok(Self::Full);
        };
        let mut validated = Vec::with_capacity(rects.len());
        for rect in rects {
            let x = validate_origin_coord(rect.origin.x)?;
            let y = validate_origin_coord(rect.origin.y)?;
            let width = validate_extent(rect.size.width)?;
            let height = validate_extent(rect.size.height)?;
            if width > 0.0 && height > 0.0 {
                validated.push(SurfaceRect::new(
                    px(x as f32),
                    px(y as f32),
                    px(width as f32),
                    px(height as f32),
                ));
            }
        }
        Ok(Self::Rects(validated))
    }

    pub(crate) fn is_empty(&self) -> bool {
        matches!(self, Self::Rects(rects) if rects.is_empty())
    }

    pub(crate) fn contains(&self, pos: Origin) -> bool {
        match self {
            Self::Full => true,
            Self::Rects(rects) => {
                let x = f64::from(pos.x);
                let y = f64::from(pos.y);
                rects.iter().any(|rect| {
                    let rx = f64::from(rect.origin.x);
                    let ry = f64::from(rect.origin.y);
                    let rw = f64::from(rect.size.width);
                    let rh = f64::from(rect.size.height);
                    x >= rx && x < rx + rw && y >= ry && y < ry + rh
                })
            }
        }
    }
}

fn validate_origin_coord(coord: Pixels) -> io::Result<f64> {
    let value = f64::from(coord);
    let range = f64::from(i32::MIN)..=f64::from(i32::MAX);
    if !value.is_finite() || !range.contains(&value) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid surface rectangle origin",
        ));
    }
    Ok(value)
}

fn validate_extent(extent: Pixels) -> io::Result<f64> {
    let value = f64::from(extent);
    if !extent.is_extent() || value > f64::from(i32::MAX) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid surface rectangle extent",
        ));
    }
    Ok(value)
}

pub(crate) fn validate_popup_size(size: Size) -> Result<Size> {
    let w = f64::from(size.width);
    let h = f64::from(size.height);
    ensure!(
        w.is_finite() && h.is_finite() && w <= f64::from(i32::MAX) && h <= f64::from(i32::MAX),
        "popup size must be finite"
    );
    let rw = w.round();
    let rh = h.round();
    ensure!(
        rw >= 1.0 && rh >= 1.0,
        "popup size must round to positive logical pixels"
    );
    Ok(Size {
        width: px(rw as f32),
        height: px(rh as f32),
    })
}

pub(crate) fn clip_anchor_rect(
    rect: SurfaceRect,
    parent_size: Size,
) -> Result<(f64, f64, f64, f64)> {
    let pw = f64::from(parent_size.width);
    let ph = f64::from(parent_size.height);
    ensure!(
        pw.is_finite() && ph.is_finite() && pw > 0.0 && ph > 0.0,
        "popup parent has invalid size"
    );
    let (x, w) = clip_anchor_axis(rect.origin.x, rect.size.width, pw)?;
    let (y, h) = clip_anchor_axis(rect.origin.y, rect.size.height, ph)?;
    Ok((x, y, w, h))
}

fn clip_anchor_axis(origin: Pixels, extent: Pixels, limit: f64) -> Result<(f64, f64)> {
    let start = f64::from(origin);
    let extent = f64::from(extent);
    ensure!(
        start.is_finite() && extent.is_finite() && extent > 0.0,
        "invalid popup anchor rectangle"
    );
    let end = (start + extent).ceil().min(limit);
    let start = start.floor().max(0.0);
    ensure!(end > start, "popup anchor is outside the parent window");
    Ok((start, end - start))
}

#[derive(Clone, Copy)]
enum AxisSide {
    Start,
    Center,
    End,
}

impl AxisSide {
    fn flip(self) -> Self {
        match self {
            Self::Start => Self::End,
            Self::Center => Self::Center,
            Self::End => Self::Start,
        }
    }
}

fn split_anchor(anchor: PopupAnchor) -> (AxisSide, AxisSide) {
    match anchor {
        PopupAnchor::Center => (AxisSide::Center, AxisSide::Center),
        PopupAnchor::Top => (AxisSide::Center, AxisSide::Start),
        PopupAnchor::Bottom => (AxisSide::Center, AxisSide::End),
        PopupAnchor::Left => (AxisSide::Start, AxisSide::Center),
        PopupAnchor::Right => (AxisSide::End, AxisSide::Center),
        PopupAnchor::TopLeft => (AxisSide::Start, AxisSide::Start),
        PopupAnchor::TopRight => (AxisSide::End, AxisSide::Start),
        PopupAnchor::BottomLeft => (AxisSide::Start, AxisSide::End),
        PopupAnchor::BottomRight => (AxisSide::End, AxisSide::End),
    }
}

fn anchor_point(start: f64, len: f64, side: AxisSide) -> f64 {
    match side {
        AxisSide::Start => start,
        AxisSide::Center => start + len * 0.5,
        AxisSide::End => start + len,
    }
}

fn attach_offset(popup_len: f64, side: AxisSide) -> f64 {
    match side {
        AxisSide::Start => 0.0,
        AxisSide::Center => popup_len * 0.5,
        AxisSide::End => popup_len,
    }
}

fn axis_overflow(pos: f64, len: f64, min_bound: f64, max_bound: f64) -> f64 {
    (min_bound - pos).max(0.0) + (pos + len - max_bound).max(0.0)
}

struct AxisRequest {
    anchor_start: f64,
    anchor_len: f64,
    popup_len: f64,
    anchor_side: AxisSide,
    attach_side: AxisSide,
    adjustment: PopupAdjustment,
    min_bound: f64,
    max_bound: f64,
}

fn place_axis(req: AxisRequest) -> (f64, f64) {
    let mut pos = anchor_point(req.anchor_start, req.anchor_len, req.anchor_side)
        - attach_offset(req.popup_len, req.attach_side);
    let len = req.popup_len;

    if axis_overflow(pos, len, req.min_bound, req.max_bound) > 0.0 && req.adjustment.flip {
        let flipped = anchor_point(req.anchor_start, req.anchor_len, req.anchor_side.flip())
            - attach_offset(len, req.attach_side.flip());
        if axis_overflow(flipped, len, req.min_bound, req.max_bound)
            < axis_overflow(pos, len, req.min_bound, req.max_bound)
        {
            pos = flipped;
        }
    }

    if axis_overflow(pos, len, req.min_bound, req.max_bound) > 0.0 && req.adjustment.slide {
        let max_start = (req.max_bound - len).max(req.min_bound);
        pos = pos.clamp(req.min_bound, max_start);
    }

    if axis_overflow(pos, len, req.min_bound, req.max_bound) > 0.0 && req.adjustment.resize {
        let clamped_start = pos.max(req.min_bound);
        let clamped_end = (pos + len).min(req.max_bound);
        let avail = (req.max_bound - req.min_bound).max(1.0);
        let new_len = (clamped_end - clamped_start).max(1.0).min(avail);
        let new_start = clamped_start.min((req.max_bound - new_len).max(req.min_bound));
        return (new_start, new_len);
    }

    (pos, len)
}

pub(crate) fn compute_popup_frame(
    options: &PopupOptions,
    parent_content_screen: NSRect,
    screen_visible: NSRect,
) -> Result<NSRect> {
    let size = validate_popup_size(options.size)?;
    let popup_w = f64::from(size.width);
    let popup_h = f64::from(size.height);

    let parent_size = Size {
        width: px(parent_content_screen.size.width as f32),
        height: px(parent_content_screen.size.height as f32),
    };
    let (ax, ay, aw, ah) = clip_anchor_rect(options.anchor_rect, parent_size)?;

    ensure!(
        screen_visible.size.width > 0.0 && screen_visible.size.height > 0.0,
        "popup target screen has empty visible frame"
    );

    let screen_top = screen_visible.origin.y + screen_visible.size.height;
    let screen_min_x = screen_visible.origin.x;
    let screen_max_x = screen_visible.origin.x + screen_visible.size.width;
    let screen_height = screen_visible.size.height;

    let parent_top_appkit = parent_content_screen.origin.y + parent_content_screen.size.height;
    let parent_top_y_down = screen_top - parent_top_appkit;

    let anchor_x_screen = parent_content_screen.origin.x + ax;
    let anchor_y_down = parent_top_y_down + ay;

    let (anchor_x_side, anchor_y_side) = split_anchor(options.anchor);
    let (attach_x_side, attach_y_side) = split_anchor(options.attachment);

    let (final_x, final_w) = place_axis(AxisRequest {
        anchor_start: anchor_x_screen,
        anchor_len: aw,
        popup_len: popup_w,
        anchor_side: anchor_x_side,
        attach_side: attach_x_side,
        adjustment: options.horizontal,
        min_bound: screen_min_x,
        max_bound: screen_max_x,
    });
    let (final_y_down, final_h) = place_axis(AxisRequest {
        anchor_start: anchor_y_down,
        anchor_len: ah,
        popup_len: popup_h,
        anchor_side: anchor_y_side,
        attach_side: attach_y_side,
        adjustment: options.vertical,
        min_bound: 0.0,
        max_bound: screen_height,
    });

    let appkit_y = screen_top - (final_y_down + final_h);
    let frame = NSRect::new(
        NSPoint::new(final_x, appkit_y),
        NSSize::new(final_w, final_h),
    );
    ensure!(
        frame.origin.x.is_finite()
            && frame.origin.y.is_finite()
            && frame.size.width.is_finite()
            && frame.size.height.is_finite(),
        "computed popup frame is not finite"
    );
    Ok(frame)
}

#[cfg(test)]
#[path = "../tests/unit/popup.rs"]
mod tests;
