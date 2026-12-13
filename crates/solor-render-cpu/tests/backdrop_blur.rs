//! Pixel coverage and retained repair of filtered backgrounds.
use anyhow::Result;
use solor::{
    CpuSubtreeFilter, Rgba, Signal, Styled, Ui, component, div,
    layout::{Origin, Size},
    platform::{WindowBackground, WindowEvent, WindowHandler},
    px,
    raster::{DeviceSize, RasterScale},
    rgb, rgba,
};
use solor_render_cpu::CpuWindow;
use std::{
    cell::Cell,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

fn panel(changed: bool) -> Result<CpuWindow> {
    CpuWindow::mount_with_background(
        Ui::new(),
        component(move |cx| {
            let tint = cx.signal(if changed {
                rgba(0xff000080)
            } else {
                rgba(0x0000ff80)
            });
            div()
                .items_start()
                .child(
                    div()
                        .absolute()
                        .left(px(7.))
                        .top(px(2.))
                        .w(px(1.))
                        .h(px(18.))
                        .bg(tint),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(8.))
                        .top(px(2.))
                        .size(px(18.))
                        .rounded(px(4.))
                        .backdrop_blur(px(2.))
                        .child(
                            div()
                                .absolute()
                                .left(px(7.))
                                .top(px(7.))
                                .size(px(3.))
                                .bg(rgb(0x00ff00)),
                        ),
                )
                .on_frame(move |_, cx| cx.set(tint, rgba(0xff000080)))
        }),
        WindowBackground::Transparent,
    )
}

#[test]
fn background_change_outside_the_panel_reaches_its_rounded_output() -> Result<()> {
    let size = DeviceSize {
        width: 48,
        height: 28,
    }
    .at_unit_scale();
    for scale in [RasterScale::ONE, RasterScale(1.5)] {
        let mut retained = panel(false)?;
        retained.frame(size, scale)?;
        retained.frame_submitted()?;
        retained.event(WindowEvent::FrameReady(Duration::ZERO))?;
        let repaired = retained.frame(size, scale)?;
        let mut fresh = panel(true)?;
        assert_eq!(repaired.rgba, fresh.frame(size, scale)?.rgba);
        assert!(repaired.damage.bounds().unwrap().right < i64::from(repaired.size.width));
        if scale.0 == 1. {
            let pixel = |x, y| repaired.rgba.as_chunks::<4>().0[y * 48usize + x];
            assert_eq!(pixel(8, 10), [26, 0, 0, 26]);
            assert_eq!(pixel(8, 2), [0; 4]);
            assert_eq!(pixel(16, 10), [0, 255, 0, 255]);
            assert_eq!(pixel(7, 10), [128, 0, 0, 128]);
        }
    }
    Ok(())
}

#[test]
fn translucent_group_samples_across_rows_before_compositing() -> Result<()> {
    let mut window = CpuWindow::mount(
        Ui::new(),
        component(|_| {
            div().bg(rgb(0xff0000)).child(
                div()
                    .w_full()
                    .h_full()
                    .opacity(0.5)
                    .child(div().w_full().h(px(128.)).bg(rgb(0xffffff)))
                    .child(div().absolute().inset(px(0.)).backdrop_blur(px(1.))),
            )
        }),
    )?;
    let size = DeviceSize {
        width: 512,
        height: 256,
    }
    .at_unit_scale();
    let frame = window.frame(size, RasterScale::ONE)?;
    let pixel = |y| frame.rgba.as_chunks::<4>().0[y * 512usize + 256usize];
    assert_eq!(pixel(127), [255, 85, 85, 255]);
    assert_eq!(pixel(128), [255, 43, 43, 255]);
    assert_eq!(pixel(129), [255, 0, 0, 255]);
    Ok(())
}

#[test]
fn prefix_snapshot_skips_unchanged_backdrops_for_overlay_open_and_inner_control_updates()
-> Result<()> {
    type SceneState = Rc<Cell<(bool, u8, f32, f32)>>;

    #[derive(Clone, Copy)]
    struct Signals {
        open: Signal<bool>,
        scrim_alpha: Signal<u8>,
        dialog_scale: Signal<f32>,
        switch_x: Signal<f32>,
    }

    fn mount_scene(
        open_init: bool,
        scrim_init: u8,
        scale_init: f32,
        switch_init: f32,
        bg_calls: Arc<AtomicUsize>,
        dialog_calls: Arc<AtomicUsize>,
    ) -> Result<(CpuWindow, SceneState)> {
        let next_state = Rc::new(Cell::new((open_init, scrim_init, scale_init, switch_init)));
        let ui = Ui::new();
        let view = component({
            let next_state = Rc::clone(&next_state);
            move |cx| {
                let sigs = Signals {
                    open: cx.signal(open_init),
                    scrim_alpha: cx.signal(scrim_init),
                    dialog_scale: cx.signal(scale_init),
                    switch_x: cx.signal(switch_init),
                };
                let bg_filter_1 = CpuSubtreeFilter::new({
                    let bg_calls = Arc::clone(&bg_calls);
                    move |pixels, _region, _params| {
                        bg_calls.fetch_add(1, Ordering::Relaxed);
                        for p in pixels {
                            p[1] = p[1].saturating_add(40);
                        }
                    }
                });
                let bg_filter_2 = CpuSubtreeFilter::new({
                    let bg_calls = Arc::clone(&bg_calls);
                    move |pixels, _region, _params| {
                        bg_calls.fetch_add(1, Ordering::Relaxed);
                        for p in pixels {
                            p[2] = p[2].saturating_add(40);
                        }
                    }
                });
                let dialog_filter = CpuSubtreeFilter::new({
                    let dialog_calls = Arc::clone(&dialog_calls);
                    move |pixels, _region, _params| {
                        dialog_calls.fetch_add(1, Ordering::Relaxed);
                        for p in pixels {
                            p[0] = p[0].saturating_add(32);
                            p[1] = p[1].saturating_add(24);
                        }
                    }
                });

                let is_open = sigs.open;
                let scrim_sig = sigs.scrim_alpha;
                let scale_sig = sigs.dialog_scale;
                let sw_sig = sigs.switch_x;
                let state_cell = Rc::clone(&next_state);

                div()
                    .w_full()
                    .h_full()
                    .relative()
                    .bg(rgb(0x182848))
                    .on_frame(move |_, cx| {
                        let (op, sc_a, sc, sw) = state_cell.get();
                        cx.set(sigs.open, op)?;
                        cx.set(sigs.scrim_alpha, sc_a)?;
                        cx.set(sigs.dialog_scale, sc)?;
                        cx.set(sigs.switch_x, sw)
                    })
                    .child(
                        div()
                            .absolute()
                            .left(px(10.))
                            .top(px(10.))
                            .w(px(100.))
                            .h(px(140.))
                            .paint(move |pcx| {
                                pcx.backdrop_effect_with_cpu(
                                    "fn compose(uv: vec2f, params: vec4f, size: vec2f) -> vec4f { return sample_backdrop(uv); }",
                                    [0.0; 4],
                                    bg_filter_1.clone(),
                                );
                                Ok(())
                            }),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(px(120.))
                            .top(px(10.))
                            .w(px(110.))
                            .h(px(140.))
                            .paint(move |pcx| {
                                pcx.backdrop_effect_with_cpu(
                                    "fn compose(uv: vec2f, params: vec4f, size: vec2f) -> vec4f { return sample_backdrop(uv); }",
                                    [0.0; 4],
                                    bg_filter_2.clone(),
                                );
                                Ok(())
                            }),
                    )
                    .child_when(is_open, move || {
                        let dialog_filter = dialog_filter.clone();
                        div()
                            .absolute()
                            .inset(px(0.))
                            .paint(move |pcx| {
                                let a = *pcx.read(scrim_sig)?;
                                if a > 0 {
                                    pcx.fill_rect(
                                        Origin::default(),
                                        pcx.size,
                                        Rgba::new(0, 0, 0, a),
                                    )?;
                                }
                                Ok(())
                            })
                            .child(
                                div()
                                    .absolute()
                                    .left(px(50.))
                                    .top(px(30.))
                                    .w(px(140.))
                                    .h(px(120.))
                                    .paint(move |pcx| {
                                        let s = *pcx.read(scale_sig)?;
                                        let w = pcx.size.width.get();
                                        let h = pcx.size.height.get();
                                        let rw = w * s;
                                        let rh = h * s;
                                        pcx.backdrop_effect_in_with_cpu(
                                            Origin {
                                                x: px((w - rw) * 0.5),
                                                y: px((h - rh) * 0.5),
                                            },
                                            Size {
                                                width: px(rw),
                                                height: px(rh),
                                            },
                                            "fn compose(uv: vec2f, params: vec4f, size: vec2f) -> vec4f { return sample_backdrop(uv); }",
                                            [0.0; 4],
                                            dialog_filter.clone(),
                                        )
                                    })
                                    .child(
                                        div()
                                            .absolute()
                                            .left(px(15.))
                                            .top(px(50.))
                                            .w(px(40.))
                                            .h(px(20.))
                                            .bg(rgb(0x283858))
                                            .paint(move |pcx| {
                                                let thumb_x = *pcx.read(sw_sig)?;
                                                pcx.fill_rect(
                                                    Origin {
                                                        x: px(thumb_x),
                                                        y: px(2.),
                                                    },
                                                    Size {
                                                        width: px(16.),
                                                        height: px(16.),
                                                    },
                                                    rgb(0xf8fafc),
                                                )
                                            }),
                                    ),
                            )
                    })
            }
        });
        let window = CpuWindow::mount_with_background(ui, view, WindowBackground::Opaque)?;
        Ok((window, next_state))
    }

    let size = DeviceSize {
        width: 240,
        height: 180,
    }
    .at_unit_scale();
    let scale = RasterScale::ONE;
    let bg_calls = Arc::new(AtomicUsize::new(0));
    let dialog_calls = Arc::new(AtomicUsize::new(0));

    let (mut retained, next_state) = mount_scene(
        false,
        0,
        0.92,
        0.0,
        Arc::clone(&bg_calls),
        Arc::clone(&dialog_calls),
    )?;
    // Phase 1: Initial base render runs the 2 background backdrop filters once.
    retained.frame(size, scale)?;
    retained.frame_submitted()?;
    assert_eq!(bg_calls.load(Ordering::Relaxed), 2);
    assert_eq!(dialog_calls.load(Ordering::Relaxed), 0);

    // Phase 2: Open overlay and animate scrim + dialog scale across 5 frames.
    // Unchanged background cards must be reused via PrefixSnapshot with 0 extra filter runs.
    for (scrim, sc) in [
        (16_u8, 0.94_f32),
        (32, 0.96),
        (48, 0.98),
        (64, 1.00),
        (72, 1.00),
    ] {
        next_state.set((true, scrim, sc, 0.0));
        retained.event(WindowEvent::FrameReady(Duration::ZERO))?;
        let f = retained.frame(size, scale)?;
        let (mut fresh, _) = mount_scene(
            true,
            scrim,
            sc,
            0.0,
            Arc::new(AtomicUsize::new(0)),
            Arc::new(AtomicUsize::new(0)),
        )?;
        assert_eq!(
            f.rgba,
            fresh.frame(size, scale)?.rgba,
            "overlay open frame (scrim={scrim}, scale={sc}) diverged from fresh rasterization"
        );
        retained.frame_submitted()?;
        assert_eq!(
            bg_calls.load(Ordering::Relaxed),
            2,
            "opening/animating overlay must not rerun unchanged background backdrops"
        );
    }

    // Phase 3: Animate switch inside the settled dialog across 5 frames.
    // Frame 1 promotes the snapshot past the dialog backdrop; frames 2..5 run 0 dialog backdrops.
    let mut settled_dialog_calls = 0;
    for (step, sw_x) in [4.0_f32, 8.0, 12.0, 16.0, 20.0].into_iter().enumerate() {
        next_state.set((true, 72, 1.00, sw_x));
        retained.event(WindowEvent::FrameReady(Duration::ZERO))?;
        let f = retained.frame(size, scale)?;
        let (mut fresh, _) = mount_scene(
            true,
            72,
            1.00,
            sw_x,
            Arc::new(AtomicUsize::new(0)),
            Arc::new(AtomicUsize::new(0)),
        )?;
        assert_eq!(
            f.rgba,
            fresh.frame(size, scale)?.rgba,
            "inner switch frame (switch_x={sw_x}) diverged from fresh rasterization"
        );
        assert_eq!(
            bg_calls.load(Ordering::Relaxed),
            2,
            "inner switch animation must never rerun background backdrops"
        );
        if step == 0 {
            settled_dialog_calls = dialog_calls.load(Ordering::Relaxed);
        } else {
            assert_eq!(
                dialog_calls.load(Ordering::Relaxed),
                settled_dialog_calls,
                "inner switch animation frame {step} must reuse promoted dialog snapshot"
            );
            let bounds = f.damage.bounds().expect("switch frame damage");
            assert!(
                (bounds.right - bounds.left) < 80 && (bounds.bottom - bounds.top) < 60,
                "switch damage ({bounds:?}) leaked past the inner switch into the dialog backdrop"
            );
        }
        retained.frame_submitted()?;
    }

    // Phase 4: Closing the overlay cleanly repairs back to the base page.
    next_state.set((false, 72, 1.00, 20.0));
    retained.event(WindowEvent::FrameReady(Duration::ZERO))?;
    let closed = retained.frame(size, scale)?;
    let (mut fresh_closed, _) = mount_scene(
        false,
        72,
        1.00,
        20.0,
        Arc::new(AtomicUsize::new(0)),
        Arc::new(AtomicUsize::new(0)),
    )?;
    assert_eq!(
        closed.rgba,
        fresh_closed.frame(size, scale)?.rgba,
        "closing overlay must match fresh base frame"
    );
    Ok(())
}
