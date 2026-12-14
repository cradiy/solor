//! Pixel composition and damage of retained box shadows.
use anyhow::Result;
use solor::{
    Styled, Ui, component, div,
    layout::{Origin, Size},
    platform::{WindowEvent, WindowHandler},
    px,
    raster::RasterScale,
    rgb,
    style::BoxShadow,
};
use solor_render_cpu::CpuWindow;
use std::time::Duration;

#[test]
fn shadows_respect_transparent_interiors_and_layer_order() -> Result<()> {
    let mut window = CpuWindow::mount(
        Ui::new(),
        component(|_| {
            div().p(px(10.)).child(
                div()
                    .size(px(24.))
                    .overflow_hidden()
                    .border(px(1.))
                    .border_color(rgb(0))
                    .shadow([
                        BoxShadow::new(px(0.), px(0.), rgb(0xcc0000)).spread(px(2.)),
                        BoxShadow::new(px(0.), px(0.), rgb(0x0000cc)).spread(px(4.)),
                        BoxShadow::new(px(3.), px(0.), rgb(0x00cc00)).inset(),
                    ]),
            )
        }),
    )?;
    let frame = window.frame(
        Size {
            width: px(50.),
            height: px(48.),
        },
        RasterScale::ONE,
    )?;
    let at = |x: usize, y: usize| &frame.rgba[4 * (y * 50 + x)..4 * (y * 50 + x) + 3];
    assert_eq!(at(6, 20), [0, 0, 204]);
    assert_eq!(at(8, 20), [204, 0, 0]);
    assert_eq!(at(10, 20), [0, 0, 0]);
    assert_eq!(at(11, 20), [0, 204, 0]);
    assert_eq!(at(17, 20), [255; 3]);
    Ok(())
}

#[test]
fn a_centered_soft_shadow_fades_evenly_from_both_sides() -> Result<()> {
    let mut window = CpuWindow::mount(
        Ui::new(),
        component(|_| {
            div().p(px(32.)).child(
                div()
                    .size(px(64.))
                    .shadow([BoxShadow::new(px(0.), px(0.), rgb(0)).blur(px(16.))]),
            )
        }),
    )?;
    let frame = window.frame(
        Size {
            width: px(128.),
            height: px(128.),
        },
        RasterScale::ONE,
    )?;
    let gray = |x: usize| frame.rgba[4 * (64 * 128 + x)];
    assert!(gray(31) < gray(28) && gray(96) < gray(99));
    assert!(gray(31).abs_diff(gray(96)) <= 2);
    Ok(())
}

#[test]
fn moving_a_soft_shadow_repairs_its_tail_through_an_ancestor_clip() -> Result<()> {
    let shadows = |x| {
        [
            BoxShadow::new(px(x), px(0.), rgb(0)).blur(solor::rem(0.375)),
            BoxShadow::new(px(2.), px(0.), rgb(0x114477)).inset(),
        ]
    };
    let scene = |initial, custom| {
        component(move |cx| {
            let layers = cx.signal(shadows(initial));
            let card = div().size(px(24.)).rounded(px(6.));
            let card = if custom {
                card.paint(move |cx| {
                    let layers = *cx.read(layers)?;
                    for shadow in layers {
                        cx.paint_shadow(Origin::default(), cx.size, px(6.), shadow)?;
                    }
                    Ok(())
                })
            } else {
                card.shadow(layers)
            };
            div().p(px(8.)).child(
                div()
                    .w(px(64.))
                    .h(px(40.))
                    .overflow_hidden()
                    .p(px(8.))
                    .child(card.on_frame(move |_, cx| cx.set(layers, shadows(-8.)))),
            )
        })
    };
    let size = Size {
        width: px(96.),
        height: px(60.),
    };
    let scale = RasterScale(1.5);
    let mut reference = CpuWindow::mount(Ui::new(), scene(-8., false))?;
    let reference = reference.frame(size, scale)?;
    for custom in [false, true] {
        let mut window = CpuWindow::mount(Ui::new(), scene(8., custom))?;
        let frame = window.frame(size, scale)?;
        let gray = |x: usize, y: usize| frame.rgba[4 * (y * frame.size.width as usize + x)];
        assert_eq!(gray(56, 40), 255);
        assert!(gray(66, 40) < gray(72, 40) && gray(72, 40) < gray(78, 40) && gray(78, 40) < 255);
        assert!(gray(66, 24) > gray(66, 40));
        window.frame_submitted()?;
        window.event(WindowEvent::FrameReady(Duration::ZERO))?;
        let changed = window.frame(size, scale)?;
        let damage = changed.damage.bounds().unwrap();
        assert!(damage.left >= 12 && damage.right < i64::from(changed.size.width));
        assert_eq!(changed.rgba, reference.rgba);
        let gray = |x: usize, y: usize| changed.rgba[4 * (y * changed.size.width as usize + x)];
        assert_eq!(gray(11, 40), 255);
        assert!(gray(12, 40) < 255);
    }
    Ok(())
}

#[test]
fn a_soft_shadow_along_the_top_edge_is_independent_of_distant_bottom_corners() -> Result<()> {
    let size = Size {
        width: px(180.),
        height: px(180.),
    };
    let scale = RasterScale(1.5);
    let render = |bottom_radius: f32, inset: bool| -> Result<Vec<u8>> {
        let shadow = BoxShadow::new(px(1.5), px(2.25), solor::rgba(0x283e6580))
            .spread(px(1.25))
            .blur(px(8.5));
        let mut window = CpuWindow::mount_with_background(
            Ui::new(),
            component(move |_| {
                div().p(px(17.25)).bg(solor::rgba(0xef9e4440)).child(
                    div()
                        .size(px(140.))
                        .rounded(px(5.))
                        .rounded_tr(px(10.))
                        .rounded_bl(px(bottom_radius))
                        .rounded_br(px(bottom_radius))
                        .shadow([if inset { shadow.inset() } else { shadow }]),
                )
            }),
            solor::platform::WindowBackground::Transparent,
        )?;
        let frame = window.frame(size, scale)?;
        // The blur kernel on these rows cannot reach either bottom corner.
        Ok(frame.rgba[..60 * frame.size.width as usize * 4].to_vec())
    };
    for inset in [false, true] {
        let round = render(70., inset)?;
        let square = render(0., inset)?;
        assert!(round.as_chunks::<4>().0.iter().any(|pixel| pixel[3] > 64));
        assert_eq!(square, round);
    }
    Ok(())
}

#[test]
fn tall_shadow_stays_continuous_when_scrolled_past_the_top_edge() -> Result<()> {
    let mut window = CpuWindow::mount(
        Ui::new(),
        component(|cx| {
            let top = cx.signal(px(24.));
            div()
                .w_full()
                .h_full()
                .paint(move |cx| {
                    cx.paint_shadow(
                        Origin {
                            x: px(32.),
                            y: *cx.read(top)?,
                        },
                        Size {
                            width: px(64.),
                            height: px(520.),
                        },
                        px(12.),
                        BoxShadow::new(px(0.), px(0.), rgb(0)).blur(px(16.)),
                    )
                })
                .on_frame(move |_, cx| cx.set(top, px(-128.)))
        }),
    )?;
    let size = Size {
        width: px(128.),
        height: px(576.),
    };
    let frame = window.frame(size, RasterScale::ONE)?;
    let stride = 128 * 4;
    let expected = frame.rgba[152 * stride..].to_vec();
    assert!(expected[31 * 4] < 255);
    window.frame_submitted()?;
    window.event(WindowEvent::FrameReady(Duration::from_millis(16)))?;
    let frame = window.frame(size, RasterScale::ONE)?;
    assert!(frame.rgba[..expected.len()] == expected);
    Ok(())
}

#[test]
fn scrolling_shadows_match_fresh_frames_across_clips_and_tints() -> Result<()> {
    let scene = |initial: usize| {
        component(move |cx| {
            let step = cx.signal(initial);
            div()
                .w_full()
                .h_full()
                .overflow_hidden()
                .paint(move |cx| {
                    let i = *cx.read(step)?;
                    let x = [32., 24., 8., 10., 10.5][i];
                    let tint = if i < 2 { 0x18385380 } else { 0x85331380 };
                    cx.fill(cx.size, rgb(if i < 2 { 0xffffff } else { 0xe0f0df }));
                    cx.paint_shadow(
                        Origin {
                            x: px(x),
                            y: px(28. - 8. * i as f32),
                        },
                        Size {
                            width: px(64.),
                            height: px(40.),
                        },
                        px(12.),
                        BoxShadow::new(px(0.), px(2.), solor::rgba(tint)).blur(px(12.)),
                    )
                })
                .on_frame(move |_, cx| cx.update(step, |i| *i += 1))
        })
    };
    let size = Size {
        width: px(136.),
        height: px(100.),
    };
    let scale = RasterScale(1.5);
    let mut window = CpuWindow::mount(Ui::new(), scene(0))?;
    for step in 0..5 {
        if step > 0 {
            window.event(WindowEvent::FrameReady(Duration::from_millis(
                step as u64 * 16,
            )))?;
        }
        let mut fresh = CpuWindow::mount(Ui::new(), scene(step))?;
        let frame = window.frame(size, scale)?;
        assert!(frame.rgba == fresh.frame(size, scale)?.rgba, "frame {step}");
        window.frame_submitted()?;
    }
    Ok(())
}
