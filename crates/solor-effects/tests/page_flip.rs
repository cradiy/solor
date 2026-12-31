//! CPU rendering tests for [`PageFlip`] across horizontal and vertical hinges and both directions.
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
use solor_effects::{PageFlip, PageFlipAxis, PageFlipDirection};
use solor_render_cpu::pixels::Surface;

fn render_flip(
    axis: PageFlipAxis,
    direction: PageFlipDirection,
    progress: f32,
    w: usize,
    h: usize,
) -> Result<Vec<u8>> {
    let mut ui = Ui::new();
    let page = ui.context().signal(0_u8);
    let transition = SnapshotTransition::new(&mut ui.context());
    let view =
        ui.mount(component({
            let transition = transition.clone();
            move |_| {
                let split = match axis {
                    PageFlipAxis::Horizontal => div().w_full().h_full().flex().flex_row(),
                    PageFlipAxis::Vertical => div().w_full().h_full().flex().flex_col(),
                };
                snapshot_transition(
                    transition,
                    split
                        .child(div().w_full().h_full().flex_1().bg(Property::from_signal(
                            page,
                            |&p| {
                                Background::from(if p == 0 {
                                    rgb(0xdc2626) // page 0 first half: red
                                } else {
                                    rgb(0x16a34a) // page 1 first half: green
                                })
                            },
                        )))
                        .child(div().w_full().h_full().flex_1().bg(Property::from_signal(
                            page,
                            |&p| {
                                Background::from(if p == 0 {
                                    rgb(0x2563eb) // page 0 second half: blue
                                } else {
                                    rgb(0xeab308) // page 1 second half: yellow
                                })
                            },
                        ))),
                )
            }
        }))?;

    let size = Size {
        width: px(w as f32),
        height: px(h as f32),
    };
    let scale = RasterScale::ONE;
    let physical = scale.buffer_size(size)?;

    ui.flush()?;
    ui.layout(view, size)?;
    let _ = ui.record_frame(view)?;

    let spec = PageFlip::next()
        .axis(axis)
        .direction(direction)
        .duration(Duration::from_millis(400))
        .into_spec();
    transition.start_interactive(&mut ui.context(), spec, move |cx| cx.set(page, 1))?;
    transition.set_progress(&mut ui.context(), progress)?;
    ui.flush()?;
    ui.layout(view, size)?;
    let frame = ui.record_frame(view)?;
    Ok(Surface::draw_view(&frame, physical, scale)?.rgba)
}

fn pixel(rgba: &[u8], width: usize, x: usize, y: usize) -> [u8; 4] {
    let i = (y * width + x) * 4;
    [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
}

#[test]
fn horizontal_and_vertical_flip_preserve_endpoints_and_halves() -> Result<()> {
    let w = 200;
    let h = 140;

    for axis in [PageFlipAxis::Horizontal, PageFlipAxis::Vertical] {
        for direction in [PageFlipDirection::Next, PageFlipDirection::Previous] {
            let start = render_flip(axis, direction, 0.0, w, h)?;
            let end = render_flip(axis, direction, 1.0, w, h)?;
            let (p0_a, p0_b) = match axis {
                PageFlipAxis::Horizontal => (pixel(&start, w, 30, 70), pixel(&start, w, 170, 70)),
                PageFlipAxis::Vertical => (pixel(&start, w, 100, 25), pixel(&start, w, 100, 115)),
            };
            assert_eq!(p0_a, [0xdc, 0x26, 0x26, 255]);
            assert_eq!(p0_b, [0x25, 0x63, 0xeb, 255]);

            let (p1_a, p1_b) = match axis {
                PageFlipAxis::Horizontal => (pixel(&end, w, 30, 70), pixel(&end, w, 170, 70)),
                PageFlipAxis::Vertical => (pixel(&end, w, 100, 25), pixel(&end, w, 100, 115)),
            };
            assert_eq!(p1_a, [0x16, 0xa3, 0x4a, 255]);
            assert_eq!(p1_b, [0xea, 0xb3, 0x08, 255]);
        }
    }

    // Horizontal Next at p = 0.25: left half stays page 0 red; right half near hinge shows shaded
    // lifting blue leaf, while far-right edge reveals shadowed page 1 yellow underneath!
    let h25 = render_flip(
        PageFlipAxis::Horizontal,
        PageFlipDirection::Next,
        0.25,
        w,
        h,
    )?;
    assert_eq!(pixel(&h25, w, 25, 70), [0xdc, 0x26, 0x26, 255]);
    let lifting_blue = pixel(&h25, w, 125, 70);
    assert!(
        lifting_blue[2] > lifting_blue[0] && lifting_blue[2] > 100,
        "right half near hinge should still show lifting blue leaf at p=0.25: {lifting_blue:?}"
    );
    let revealed_yellow = pixel(&h25, w, 195, 70);
    assert!(
        revealed_yellow[0] > 100 && revealed_yellow[1] > 80 && revealed_yellow[2] < 40,
        "far right should reveal page 1 yellow at p=0.25: {revealed_yellow:?}"
    );

    // Horizontal Next at p = 0.75: right half is completely page 1 yellow; left half near hinge
    // shows landing green leaf while far-left still shows shadowed page 0 red underneath.
    let h75 = render_flip(
        PageFlipAxis::Horizontal,
        PageFlipDirection::Next,
        0.75,
        w,
        h,
    )?;
    let right_done = pixel(&h75, w, 175, 70);
    assert_eq!(right_done, [0xea, 0xb3, 0x08, 255]);
    let landing_green = pixel(&h75, w, 75, 70);
    assert!(
        landing_green[1] > landing_green[0] && landing_green[1] > 80,
        "left half near hinge should show landing green leaf at p=0.75: {landing_green:?}"
    );
    let left_under = pixel(&h75, w, 5, 70);
    assert!(
        left_under[0] > 100 && left_under[1] < 50,
        "far left should still show page 0 red underneath at p=0.75: {left_under:?}"
    );

    // Vertical Next at p = 0.50 (edge-on 90 deg): top half is page 0 red, bottom half is page 1 yellow!
    let v50 = render_flip(PageFlipAxis::Vertical, PageFlipDirection::Next, 0.50, w, h)?;
    let top_px = pixel(&v50, w, 100, 20);
    let bot_px = pixel(&v50, w, 100, 120);
    assert!(
        top_px[0] > 180 && top_px[1] < 60,
        "vertical 90-deg midpoint keeps top half on page 0 red: {top_px:?}"
    );
    assert!(
        bot_px[0] > 120 && bot_px[1] > 90 && bot_px[2] < 40,
        "vertical 90-deg midpoint reveals bottom half page 1 yellow: {bot_px:?}"
    );

    Ok(())
}
