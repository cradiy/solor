//! Pixel-level verification of `Style::transform` in `solor-render-cpu`.
use std::{rc::Rc, task::Waker, time::Duration};

use anyhow::Result;
use solor::{
    Styled, Ui, component, div,
    layout::Size,
    platform::{WindowEvent, WindowHandler},
    px,
    raster::{DeviceSize, RasterScale},
    rgb,
    style::{Property, Transform},
};
use solor_render_cpu::{CpuWindow, pixels::Surface};

fn px_rgb(rgba: &[u8], width: u32, x: usize, y: usize) -> [u8; 3] {
    let i = (y * width as usize + x) * 4;
    [rgba[i], rgba[i + 1], rgba[i + 2]]
}

#[test]
fn transform_translate_scale_and_clockwise_rotation_render_expected_pixels() -> Result<()> {
    let size = DeviceSize {
        width: 120,
        height: 100,
    };

    // 1. Two-tone box (top half red, bottom half blue) at (20, 20), size (40, 40),
    //    rotated 90deg clockwise around its center (40, 40):
    //    Top half rotates to the RIGHT half (x in 40..60); bottom half rotates to the LEFT half (x in 20..40).
    let mut ui = Ui::new();
    let view = ui.mount(component(|_| {
        div().w_full().h_full().p(px(20.0)).child(
            div()
                .w(px(40.0))
                .h(px(40.0))
                .flex()
                .flex_col()
                .transform(Rc::from([Transform::RotateDegrees(90.0)]))
                .child(div().w_full().h(px(20.0)).bg(rgb(0xff0000)))
                .child(div().w_full().h(px(20.0)).bg(rgb(0x0000ff))),
        )
    }))?;
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(120.0),
            height: px(100.0),
        },
    )?;
    let frame = ui.record_frame(view)?;
    let surface = Surface::draw_view(&frame, size, RasterScale::ONE)?;

    // Center-left (30, 40) should now be BLUE (rotated from bottom).
    assert_eq!(px_rgb(&surface.rgba, size.width, 30, 40), [0, 0, 255]);
    // Center-right (50, 40) should now be RED (rotated from top).
    assert_eq!(px_rgb(&surface.rgba, size.width, 50, 40), [255, 0, 0]);
    // Outside rotated box remains opaque white.
    assert_eq!(px_rgb(&surface.rgba, size.width, 10, 40), [255, 255, 255]);

    // 2. Scale(2.0, 0.5) around center of a 20x20 box at (30, 30) -> (20..60, 35..45).
    let mut ui_scale = Ui::new();
    let scale_view = ui_scale.mount(component(|_| {
        div().w_full().h_full().p(px(30.0)).child(
            div()
                .w(px(20.0))
                .h(px(20.0))
                .bg(rgb(0x00aa00))
                .transform(Rc::from([Transform::Scale(2.0, 0.5)])),
        )
    }))?;
    ui_scale.flush()?;
    ui_scale.layout(
        scale_view,
        Size {
            width: px(120.0),
            height: px(100.0),
        },
    )?;
    let scale_frame = ui_scale.record_frame(scale_view)?;
    let scale_surf = Surface::draw_view(&scale_frame, size, RasterScale::ONE)?;

    assert_eq!(px_rgb(&scale_surf.rgba, size.width, 22, 40), [0, 0xaa, 0]);
    assert_eq!(px_rgb(&scale_surf.rgba, size.width, 57, 40), [0, 0xaa, 0]);
    // Halved vertically: y=32 and y=47 (which were inside 30..50 before scale) are now white.
    assert_eq!(
        px_rgb(&scale_surf.rgba, size.width, 40, 32),
        [255, 255, 255]
    );
    assert_eq!(
        px_rgb(&scale_surf.rgba, size.width, 40, 47),
        [255, 255, 255]
    );

    Ok(())
}

#[test]
fn transform_overflow_clip_and_incremental_cpu_window_damage_repair() -> Result<()> {
    let scene = |tx: f32| {
        component(move |cx| {
            let offset = cx.signal(tx);
            let transform = cx
                .derived(move |r| {
                    let dx = *r.read(offset)?;
                    Ok(Rc::<[Transform]>::from([Transform::Translate(
                        px(dx).into(),
                        px(0.0).into(),
                    )]))
                })
                .expect("transform signal");

            div().w_full().h_full().p(px(10.0)).child(
                div()
                    .w(px(50.0))
                    .h(px(30.0))
                    .overflow_hidden()
                    .on_frame(move |_, cx| cx.set(offset, 30.0))
                    .child(
                        div()
                            .w(px(30.0))
                            .h(px(30.0))
                            .bg(rgb(0x112233))
                            .transform(Property::from_signal(transform, |t| t.clone())),
                    ),
            )
        })
    };

    let size = Size {
        width: px(90.0),
        height: px(50.0),
    };
    let scale = RasterScale::ONE;
    let mut window = CpuWindow::mount(Ui::new(), scene(0.0))?;
    let first = window.frame(size, scale)?;
    // Initially at (10..40, 10..40).
    assert_eq!(
        px_rgb(first.rgba, first.size.width, 20, 25),
        [0x11, 0x22, 0x33]
    );
    assert_eq!(
        px_rgb(first.rgba, first.size.width, 50, 25),
        [255, 255, 255]
    );

    window.frame_submitted()?;
    window.event(WindowEvent::FrameReady(Duration::ZERO))?;
    let repaired = window.frame(size, scale)?;

    let mut reference = CpuWindow::mount(Ui::new(), scene(30.0))?;
    let expected = reference.frame(size, scale)?;
    assert_eq!(repaired.rgba, expected.rgba);

    // After translating +30px within parent clip [10..60]:
    // Old left strip (20, 25) repaired back to white;
    // Inside clip (50, 25) is now colored;
    // Past parent right clip edge (65, 25) remains white (clipped).
    assert_eq!(
        px_rgb(repaired.rgba, repaired.size.width, 20, 25),
        [255, 255, 255]
    );
    assert_eq!(
        px_rgb(repaired.rgba, repaired.size.width, 50, 25),
        [0x11, 0x22, 0x33]
    );
    assert_eq!(
        px_rgb(repaired.rgba, repaired.size.width, 65, 25),
        [255, 255, 255]
    );

    let _ = Waker::noop();
    Ok(())
}

#[test]
fn pure_translation_group_matches_direct_layout_and_preserves_clip_and_opacity() -> Result<()> {
    let size = DeviceSize {
        width: 120,
        height: 100,
    };

    let render =
        |overlapping: bool, translate: Option<(f32, f32)>, group_opacity: f32| -> Result<Vec<u8>> {
            let mut ui = Ui::new();
            let view = ui.mount(component(move |_| {
                let mut inner = if overlapping {
                    div()
                        .w(px(40.0))
                        .h(px(40.0))
                        .p(px(8.0))
                        .bg(rgb(0xd93838))
                        .child(div().w_full().h_full().bg(rgb(0x2563eb)))
                } else {
                    div()
                        .w(px(40.0))
                        .h(px(40.0))
                        .flex()
                        .flex_col()
                        .child(div().w_full().h(px(20.0)).bg(rgb(0xd93838)))
                        .child(div().w_full().h(px(20.0)).bg(rgb(0x2563eb)))
                };
                if let Some((tx, ty)) = translate {
                    inner = inner.transform(Rc::from([Transform::Translate(
                        px(tx).into(),
                        px(ty).into(),
                    )]));
                } else {
                    inner = inner.ml(px(24.0)).mt(px(12.0));
                }
                if group_opacity < 1.0 {
                    inner = inner.opacity(group_opacity);
                }

                let body = if overlapping {
                    inner
                } else {
                    div()
                        .w(px(50.0))
                        .h(px(45.0))
                        .rounded(px(12.0))
                        .overflow_hidden()
                        .child(inner)
                };

                div().w_full().h_full().p(px(20.0)).child(body)
            }))?;
            ui.flush()?;
            ui.layout(
                view,
                Size {
                    width: px(120.0),
                    height: px(100.0),
                },
            )?;
            let frame = ui.record_frame(view)?;
            Ok(Surface::draw_view(&frame, size, RasterScale::ONE)?.rgba)
        };

    // Opaque pure translation hits the direct shifted replay fast path and must match direct
    // layout pixel-for-pixel, including rounded ancestor clipping on the right/bottom edges.
    let fast_translated = render(false, Some((24.0, 12.0)), 1.0)?;
    let direct_layout = render(false, None, 1.0)?;
    assert_eq!(fast_translated, direct_layout);
    assert_eq!(
        px_rgb(&fast_translated, size.width, 50, 40),
        [0xd9, 0x38, 0x38]
    );
    assert_eq!(
        px_rgb(&fast_translated, size.width, 50, 56),
        [0x25, 0x63, 0xeb]
    );
    assert_eq!(
        px_rgb(&fast_translated, size.width, 69, 64),
        [255, 255, 255]
    );
    assert_eq!(
        px_rgb(&fast_translated, size.width, 72, 40),
        [255, 255, 255]
    );

    // Translucent pure translation must still composite atomically as a group rather than
    // blending child fills independently.
    let translucent_translated = render(true, Some((24.0, 12.0)), 0.5)?;
    let translucent_direct = render(true, None, 0.5)?;
    assert_eq!(translucent_translated, translucent_direct);
    let overlap_px = px_rgb(&translucent_translated, size.width, 60, 50);
    assert_ne!(overlap_px, [0x25, 0x63, 0xeb]);
    assert_ne!(overlap_px, [255, 255, 255]);

    Ok(())
}
