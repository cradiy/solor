//! Geometry, spine-binding, interactive commit/rebound, and CPU compositor tests for [`PageCurl`].
use std::time::Duration;

use anyhow::Result;
use solor::{
    SnapshotTransition, Styled, Ui, component, div,
    layout::Size,
    px,
    raster::RasterScale,
    rgb, snapshot_transition,
    style::{Background, Property},
};
use solor_effects::{PageCurl, PageCurlBack, PageCurlDirection, PageCurlLayout};
use solor_render_cpu::pixels::Surface;

fn render_curl_frame(
    layout: PageCurlLayout,
    direction: PageCurlDirection,
    back: PageCurlBack,
    progress: f32,
    width: f32,
    height: f32,
) -> Result<Vec<u8>> {
    let mut ui = Ui::new();
    let page = ui.context().signal(0_u8);
    let transition = SnapshotTransition::new(&mut ui.context());
    let view =
        ui.mount(component({
            let transition = transition.clone();
            move |_| {
                snapshot_transition(
                    transition,
                    div()
                        .w_full()
                        .h_full()
                        .flex()
                        .flex_row()
                        .child(div().w_full().h_full().flex_1().bg(Property::from_signal(
                            page,
                            |&p| {
                                Background::from(if p == 0 {
                                    rgb(0xdc2626) // page 0 left: red
                                } else {
                                    rgb(0x16a34a) // page 1 left: green
                                })
                            },
                        )))
                        .child(div().w_full().h_full().flex_1().bg(Property::from_signal(
                            page,
                            |&p| {
                                Background::from(if p == 0 {
                                    rgb(0x2563eb) // page 0 right: blue
                                } else {
                                    rgb(0xeab308) // page 1 right: yellow
                                })
                            },
                        ))),
                )
            }
        }))?;

    let size = Size {
        width: px(width),
        height: px(height),
    };
    let scale = RasterScale::ONE;
    let physical = scale.buffer_size(size)?;

    // Prime initial page 0 frame.
    ui.flush()?;
    ui.layout(view, size)?;
    let _ = ui.record_frame(view)?;

    let spec = PageCurl::next()
        .layout(layout)
        .direction(direction)
        .back(back)
        .duration(Duration::from_millis(400))
        .into_spec();

    transition.start_interactive(&mut ui.context(), spec, move |cx| cx.set(page, 1))?;
    transition.set_progress(&mut ui.context(), progress)?;
    ui.flush()?;
    ui.layout(view, size)?;
    let frame = ui.record_frame(view)?;
    let surface = Surface::draw_view(&frame, physical, scale)?;
    Ok(surface.rgba)
}

fn pixel(rgba: &[u8], width: usize, x: usize, y: usize) -> [u8; 4] {
    let i = (y * width + x) * 4;
    [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
}

#[test]
fn single_page_curl_endpoints_and_midpoint_render_cleanly() -> Result<()> {
    let w = 160;
    let h = 120;

    // Forward Next: at 0.0 shows page 0 (red left, blue right); at 1.0 shows page 1 (green, yellow).
    let start = render_curl_frame(
        PageCurlLayout::Single,
        PageCurlDirection::Next,
        PageCurlBack::default(),
        0.0,
        w as f32,
        h as f32,
    )?;
    assert_eq!(pixel(&start, w, 20, 60), [0xdc, 0x26, 0x26, 255]);
    assert_eq!(pixel(&start, w, 140, 60), [0x25, 0x63, 0xeb, 255]);

    let end = render_curl_frame(
        PageCurlLayout::Single,
        PageCurlDirection::Next,
        PageCurlBack::default(),
        1.0,
        w as f32,
        h as f32,
    )?;
    assert_eq!(pixel(&end, w, 20, 60), [0x16, 0xa3, 0x4a, 255]);
    assert_eq!(pixel(&end, w, 140, 60), [0xea, 0xb3, 0x08, 255]);

    // At 0.30: far-left still shows uncovered page 0 (red), middle shows the solid warm paper back
    // flap (#f0ece0), and far-right already reveals page 1 (yellow).
    let mid = render_curl_frame(
        PageCurlLayout::Single,
        PageCurlDirection::Next,
        PageCurlBack::Solid(rgb(0xf0ece0)),
        0.30,
        w as f32,
        h as f32,
    )?;
    let left_px = pixel(&mid, w, 6, 60);
    assert!(
        left_px[0] > 180 && left_px[1] < 70 && left_px[2] < 70,
        "far left should remain on uncovered page 0 red at progress 0.30: {left_px:?}"
    );
    let has_paper_back = (0..w).any(|x| {
        let px = pixel(&mid, w, x, 60);
        px[0] > 190 && px[1] > 185 && px[2] > 165
    });
    assert!(
        has_paper_back,
        "curled-over solid paper back (#f0ece0) should be visible across the fold"
    );
    let right_px = pixel(&mid, w, 154, 60);
    assert!(
        right_px[0] > 180 && right_px[1] > 130 && right_px[2] < 40,
        "far right should reveal page 1 yellow at progress 0.30: {right_px:?}"
    );

    // Backward Previous: at 0.0 shows page 0; at 1.0 shows page 1; at 0.5 left side shows page 1 green,
    // right side still shows page 0 blue.
    let prev_start = render_curl_frame(
        PageCurlLayout::Single,
        PageCurlDirection::Previous,
        PageCurlBack::default(),
        0.0,
        w as f32,
        h as f32,
    )?;
    assert_eq!(pixel(&prev_start, w, 140, 60), [0x25, 0x63, 0xeb, 255]);

    let prev_mid = render_curl_frame(
        PageCurlLayout::Single,
        PageCurlDirection::Previous,
        PageCurlBack::default(),
        0.5,
        w as f32,
        h as f32,
    )?;
    let prev_left = pixel(&prev_mid, w, 10, 60);
    let prev_right = pixel(&prev_mid, w, 150, 60);
    assert!(
        prev_left[1] > 120 && prev_left[0] < 80,
        "previous turn at 0.5 should show incoming page 1 green on left: {prev_left:?}"
    );
    assert!(
        prev_right[2] > 180 && prev_right[0] < 80,
        "previous turn at 0.5 should still show page 0 blue on right: {prev_right:?}"
    );

    let prev_end = render_curl_frame(
        PageCurlLayout::Single,
        PageCurlDirection::Previous,
        PageCurlBack::default(),
        1.0,
        w as f32,
        h as f32,
    )?;
    assert_eq!(pixel(&prev_end, w, 20, 60), [0x16, 0xa3, 0x4a, 255]);
    assert_eq!(pixel(&prev_end, w, 140, 60), [0xea, 0xb3, 0x08, 255]);

    Ok(())
}

#[test]
fn spread_page_curl_lands_opposite_page_seamlessly_in_both_directions() -> Result<()> {
    let w = 200;
    let h = 120;

    for direction in [PageCurlDirection::Next, PageCurlDirection::Previous] {
        let start = render_curl_frame(
            PageCurlLayout::Spread,
            direction,
            PageCurlBack::default(),
            0.0,
            w as f32,
            h as f32,
        )?;
        assert_eq!(pixel(&start, w, 25, 60), [0xdc, 0x26, 0x26, 255]);
        assert_eq!(pixel(&start, w, 175, 60), [0x25, 0x63, 0xeb, 255]);

        let end = render_curl_frame(
            PageCurlLayout::Spread,
            direction,
            PageCurlBack::default(),
            1.0,
            w as f32,
            h as f32,
        )?;
        // Both halves (including right next to the center spine x = 99, 100) must match page 1 cleanly!
        assert_eq!(pixel(&end, w, 25, 60), [0x16, 0xa3, 0x4a, 255]);
        assert_eq!(pixel(&end, w, 99, 60), [0x16, 0xa3, 0x4a, 255]);
        assert_eq!(pixel(&end, w, 101, 60), [0xea, 0xb3, 0x08, 255]);
        assert_eq!(pixel(&end, w, 175, 60), [0xea, 0xb3, 0x08, 255]);
    }

    // Midpoint of Spread Next: far-right reveals page 1 yellow, far-left still shows page 0 red.
    let mid = render_curl_frame(
        PageCurlLayout::Spread,
        PageCurlDirection::Next,
        PageCurlBack::default(),
        0.45,
        w as f32,
        h as f32,
    )?;
    let mid_left = pixel(&mid, w, 10, 60);
    let mid_right = pixel(&mid, w, 190, 60);
    assert!(
        mid_left[0] > 180 && mid_left[1] < 60,
        "spread next at 0.45 keeps left half of page 0 visible: {mid_left:?}"
    );
    assert!(
        mid_right[0] > 180 && mid_right[1] > 140 && mid_right[2] < 40,
        "spread next at 0.45 reveals right half of page 1: {mid_right:?}"
    );

    Ok(())
}

#[test]
fn interactive_handle_preserves_exact_pose_on_commit_and_revert() {
    let curl = PageCurl::next().layout(PageCurlLayout::Single);
    let (_spec, handle) = curl.into_interactive_spec([1.0, 0.85], 1.4);

    // Drag bottom-right corner up and left.
    let p = handle.set_finger([0.42, 0.62], 1.4);
    assert!((p - 0.58).abs() < 1e-4);
    let dragged = handle.pose(p);
    assert!(
        dragged.angle > 0.05 && dragged.radius > 0.01,
        "up-left pull from bottom-right should tilt positively with positive curl radius: {dragged:?}"
    );

    // Starting commit at `p` must match the exact dragged pose on the first frame (zero jump).
    handle.begin_commit(p);
    let commit_start = handle.pose(p);
    assert!(
        (commit_start.angle - dragged.angle).abs() < 1e-4
            && (commit_start.fold_pos - dragged.fold_pos).abs() < 1e-4
            && (commit_start.radius - dragged.radius).abs() < 1e-4,
        "commit must start from exact release pose: dragged={dragged:?}, commit_start={commit_start:?}"
    );
    let commit_end = handle.pose(1.0);
    assert_eq!(commit_end.radius, 0.0);

    // Starting revert at `p` must also match the exact dragged pose on the first frame (zero jump)
    // and unwind cleanly back to flat at 0.0.
    let p2 = handle.set_finger([0.55, 0.70], 1.4);
    let dragged2 = handle.pose(p2);
    handle.begin_revert(p2);
    let revert_start = handle.pose(p2);
    assert!(
        (revert_start.angle - dragged2.angle).abs() < 1e-4
            && (revert_start.fold_pos - dragged2.fold_pos).abs() < 1e-4
            && (revert_start.radius - dragged2.radius).abs() < 1e-4,
        "revert must start from exact release pose: dragged={dragged2:?}, revert_start={revert_start:?}"
    );
    let revert_end = handle.pose(0.0);
    assert_eq!(revert_end.radius, 0.0);
    assert!(revert_end.fold_pos >= 1.0);
}

#[test]
fn diagonal_curl_has_continuous_fold_shadow_and_no_outer_ridge_color_bleed() -> Result<()> {
    // Reproduces the exact high-contrast scenario: bright green front page curling over a dark
    // navy next page (with dark navy back-face in Spread mode), pulled diagonally from top-right.
    let mut ui = Ui::new();
    let page = ui.context().signal(0_u8);
    let transition = SnapshotTransition::new(&mut ui.context());
    let view = ui.mount(component({
        let transition = transition.clone();
        move |_| {
            snapshot_transition(
                transition,
                div()
                    .w_full()
                    .h_full()
                    .bg(Property::from_signal(page, |&p| {
                        Background::from(if p == 0 {
                            rgb(0xdbe8d8) // bright pale green front
                        } else {
                            rgb(0x141828) // dark navy back + revealed next page
                        })
                    })),
            )
        }
    }))?;

    let w = 240usize;
    let h = 180usize;
    let size = Size {
        width: px(w as f32),
        height: px(h as f32),
    };
    let scale = RasterScale::ONE;
    let physical = scale.buffer_size(size)?;

    ui.flush()?;
    ui.layout(view, size)?;
    let _ = ui.record_frame(view)?;

    let (spec, handle) = PageCurl::next()
        .layout(PageCurlLayout::Spread)
        .duration(Duration::from_millis(400))
        .into_interactive_spec([1.0, 0.08], h as f32 / w as f32);
    transition.start_interactive(&mut ui.context(), spec, move |cx| cx.set(page, 1))?;
    let p = handle.set_finger([0.62, 0.44], h as f32 / w as f32);
    transition.set_progress(&mut ui.context(), p)?;
    ui.flush()?;
    ui.layout(view, size)?;
    let frame = ui.record_frame(view)?;
    let surface = Surface::draw_view(&frame, physical, scale)?;
    let rgba = &surface.rgba;

    let pose = handle.pose(p);
    let nx = pose.angle.cos();
    let ny = pose.angle.sin();
    let fold_c = pose.fold_pos * w as f32;
    let r = pose.radius * w as f32;

    // 1. Along `d == 0` on the green background outside the dark flap, adjacent pixels across
    //    `d < 0` and `d >= 0` must transition smoothly without a sharp shadow cut step.
    let mut checked_fold = 0usize;
    for y in 4..(h - 4) {
        for x in 4..(w - 4) {
            let d = (x as f32 + 0.5) * nx + (y as f32 + 0.5) * ny - fold_c;
            if d.abs() < 0.8 {
                let c_here = pixel(rgba, w, x, y);
                // Only inspect exposed bright-green front pixels outside the dark navy flap.
                if c_here[1] > 150 {
                    let prev_x = ((x as f32) - nx * 1.5).round() as usize;
                    let prev_y = ((y as f32) - ny * 1.5).round() as usize;
                    let next_x = ((x as f32) + nx * 1.5).round() as usize;
                    let next_y = ((y as f32) + ny * 1.5).round() as usize;
                    let c_neg = pixel(rgba, w, prev_x, prev_y);
                    let c_pos = pixel(rgba, w, next_x, next_y);
                    if c_neg[1] > 150 && c_pos[1] > 150 {
                        // Second difference checks C0/C1 continuity across `d == 0`: a steep
                        // smooth shadow has small curvature, whereas a missing-shadow cutoff
                        // produces a large kink (> 30).
                        let d_left = i16::from(c_here[1]) - i16::from(c_neg[1]);
                        let d_right = i16::from(c_pos[1]) - i16::from(c_here[1]);
                        let kink = (d_right - d_left).abs();
                        assert!(
                            kink <= 10,
                            "shadow kink ({kink}) across d==0 at ({x},{y}): neg={c_neg:?}, here={c_here:?}, pos={c_pos:?}"
                        );
                        checked_fold += 1;
                    }
                }
            }
        }
    }
    assert!(
        checked_fold > 10,
        "expected green fold-line samples to inspect"
    );

    // 2. Along `d == r` inside the dark navy back/underneath overlap, zero pale-green front
    //    pixels may bleed through the 1px outer silhouette.
    let mut checked_ridge = 0usize;
    for y in 8..(h - 8) {
        for x in (w / 2 + 4)..(w - 4) {
            let d = (x as f32 + 0.5) * nx + (y as f32 + 0.5) * ny - fold_c;
            if d >= r - 1.2 && d < r {
                let theta = (d / r).clamp(0.0, 1.0).asin();
                let qb_x = (x as f32 + 0.5) + nx * (r * (std::f32::consts::PI - theta) - d);
                let qb_y = (y as f32 + 0.5) + ny * (r * (std::f32::consts::PI - theta) - d);
                if qb_x > (w as f32 * 0.5 + 3.0)
                    && qb_x < (w as f32 - 3.0)
                    && qb_y > 3.0
                    && qb_y < (h as f32 - 3.0)
                {
                    let c = pixel(rgba, w, x, y);
                    assert!(
                        c[1] <= 55,
                        "green front leaked through dark back along d==r at ({x},{y}): {c:?}"
                    );
                    checked_ridge += 1;
                }
            }
        }
    }
    assert!(checked_ridge > 10, "expected ridge samples to inspect");

    Ok(())
}
