//! Complete mounted frames keep drawing, resource lifetime and hit geometry in sync.
use std::cell::Cell;

use anyhow::Result;
use solor::{
    Fill, Styled, Ui, color_stop, component, div, gradient_left_to_right,
    layout::Origin,
    pointer::{PointerButton, PointerId, PointerInput, PointerKind, PointerSample},
    px,
    raster::{DeviceSize, RasterScale},
    rgb, rgba, text,
};
use solor_render_cpu::pixels::Surface;

fn pixel(surface: &Surface, x: usize, y: usize) -> &[u8] {
    let i = (y * surface.size.width as usize + x) * 4;
    &surface.rgba[i..i + 4]
}

#[test]
fn host_anchors_keep_full_size_and_follow_only_submitted_scroll_clips() -> Result<()> {
    use solor::platform::{SurfaceRect, WindowHandler};
    use solor_render_cpu::CpuWindow;

    let anchor = solor::AnchorHandle::new();
    let scroll = solor::ScrollHandle::new();
    let tracked = scroll.clone();
    let mut window = CpuWindow::mount(
        Ui::new(),
        component(move |_| {
            div()
                .flex_col()
                .overflow_y_scroll()
                .track_scroll(&tracked)
                .child(
                    div()
                        .w_full()
                        .h(px(50.))
                        .flex_shrink(0.)
                        .track_anchor(anchor),
                )
                .child(div().h(px(120.)).flex_shrink(0.))
        }),
    )?;
    let size = DeviceSize {
        width: 100,
        height: 60,
    }
    .at_unit_scale();
    window.frame(size, RasterScale::ONE)?;
    assert!(window.anchor_bounds(anchor).is_none());
    window.frame_submitted()?;
    let initial = window.anchor_bounds(anchor).unwrap();
    scroll.scroll_to_offset(Origin {
        x: px(0.),
        y: px(20.),
    })?;
    window.frame(size, RasterScale::ONE)?;
    assert_eq!(window.anchor_bounds(anchor), Some(initial));
    window.frame_submitted()?;
    let placement = window.anchor_bounds(anchor).unwrap();
    assert_eq!(
        placement.bounds,
        SurfaceRect::new(px(0.), px(-20.), px(100.), px(50.))
    );
    assert_eq!(
        placement.visible,
        SurfaceRect::new(px(0.), px(0.), px(100.), px(30.))
    );

    scroll.scroll_to_offset(Origin {
        x: px(0.),
        y: px(70.),
    })?;
    window.frame(size, RasterScale::ONE)?;
    window.frame_submitted()?;
    assert!(window.anchor_bounds(anchor).is_none());
    Ok(())
}

#[test]
fn configured_cpu_window_renders_a_six_k_target_after_resize() -> Result<()> {
    use solor::platform::{ViewRenderer, WindowBackground};
    use solor_render_cpu::CpuRenderer;

    let mut ui = Ui::new();
    let view = ui.mount(component(|_| div()))?;
    ui.flush()?;
    let six_k = DeviceSize {
        width: 6016,
        height: 3384,
    };
    let pixels = u64::from(six_k.width) * u64::from(six_k.height);
    let mut renderer = CpuRenderer::new(WindowBackground::Opaque, Some(pixels));
    for size in [
        DeviceSize {
            width: 48,
            height: 32,
        },
        six_k,
    ] {
        let logical = size.at_unit_scale();
        ui.layout(view, logical)?;
        let frame = renderer.render(ui.record_frame(view)?, logical, RasterScale::ONE, false)?;
        frame.validate(size)?;
        assert_eq!(frame.rgba.last(), Some(&255));
    }
    Ok(())
}

#[test]
fn large_heading_uses_inherited_line_spacing_in_layout_and_paint() -> Result<()> {
    let font = include_bytes!("../../../fixtures/fonts/NotoSansCJKsc-fixture.otf");
    let mut ui = Ui::with_font(font.to_vec())?;
    let spacing = ui.context().signal(px(160.));
    let view = ui.mount(component(|_| {
        div()
            .flex_col()
            .bg(rgb(0xffffff))
            .text_color(rgb(0))
            .line_height(spacing)
            .child(text("H\nH").text_size(px(192.)))
    }))?;
    let size = DeviceSize {
        width: 320,
        height: 640,
    };
    for height in [160, 300] {
        ui.context().set(spacing, px(height as f32))?;
        ui.flush()?;
        ui.layout(view, size.at_unit_scale())?;
        let frame = ui.record_frame(view)?;
        let paragraph = frame
            .draws()
            .iter()
            .find_map(|draw| match draw {
                solor::Draw::Text { paragraph, .. } => Some(paragraph),
                _ => None,
            })
            .unwrap();
        assert_eq!(paragraph.content.height, px(2. * height as f32));
        let [first, second] = paragraph.lines.as_slice() else {
            panic!("expected two lines")
        };
        assert!((second.baseline - first.baseline - height as f32).abs() < 0.001);
        let surface = Surface::draw_view(&frame, size, RasterScale::ONE)?;
        let stride = size.width as usize * 4;
        let band = height / 4 * stride..(height * 3 / 4) * stride;
        let first_ink = &surface.rgba[band.clone()];
        let second_ink = &surface.rgba[band.start + height * stride..band.end + height * stride];
        assert!(first_ink.as_chunks::<4>().0.contains(&[0, 0, 0, 255]));
        assert!(first_ink == second_ink);
    }
    Ok(())
}

#[test]
fn nested_paint_and_input_share_the_published_origin() -> Result<()> {
    let size = DeviceSize {
        width: 100,
        height: 64,
    };
    let font = include_bytes!("../../../fixtures/fonts/NotoSansCJKsc-fixture.otf");
    let mut ui = Ui::with_font(font.to_vec())?;
    let clicked = ui.context().signal(false);
    let view = ui.mount(component(|_| {
        div().bg(rgb(0)).p(px(4.5)).child(
            div().p(px(2.5)).bg(rgba(0xff000080)).child(
                div()
                    .p(px(2.0))
                    .w(px(52.0))
                    .h(px(28.0))
                    .bg(rgb(0xffffff))
                    .rounded(px(6.0))
                    .child(text("Solor").text_color(rgb(0)))
                    .on_click(move |cx| cx.set(clicked, true)),
            ),
        )
    }))?;
    ui.flush()?;
    ui.layout(view, size.at_unit_scale())?;
    let frame = ui.record_frame(view)?;
    let scale = RasterScale(2.0);
    let physical = scale.buffer_size(size.at_unit_scale())?;
    let image = Surface::draw_view(&frame, physical, scale)?;
    assert_eq!(pixel(&image, 0, 0), [0, 0, 0, 255]);
    assert_eq!(pixel(&image, 9, 9), [128, 0, 0, 255]);
    assert_eq!(pixel(&image, 14, 14), [128, 0, 0, 255]);
    assert_eq!(pixel(&image, 26, 14), [255; 4]);
    assert!((19..63).any(|y| (19..100).any(|x| pixel(&image, x, y) == [0, 0, 0, 255])));

    let sample = PointerSample {
        id: PointerId(1),
        kind: PointerKind::Mouse,
        position: Origin {
            x: px(9.0),
            y: px(12.0),
        },
        modifiers: Default::default(),
    };
    let click = |ui: &mut Ui| -> Result<()> {
        ui.dispatch_pointer(view, PointerInput::Down(sample, PointerButton::Primary))?;
        ui.dispatch_pointer(view, PointerInput::Up(sample, PointerButton::Primary))?;
        Ok(())
    };
    click(&mut ui)?;
    assert!(!*ui.context().read(clicked)?);
    ui.accept_pointer_frame(frame.into_pointer_frame())?;
    click(&mut ui)?;
    assert!(*ui.context().read(clicked)?);
    let held = ui.record_frame(view)?;
    ui.unmount(view)?;
    drop(ui);
    assert_eq!(Surface::draw_view(&held, physical, scale)?.rgba, image.rgba);
    Ok(())
}

#[test]
fn clipped_gradient_samples_use_the_entire_box() -> Result<()> {
    let mut ui = Ui::new();
    let ramp = gradient_left_to_right([
        color_stop(rgb(0xff0000), 0.0),
        color_stop(rgb(0x00ff00), 0.5),
        color_stop(rgb(0x0000ff), 1.0),
    ])?;
    let view = ui.mount(component(|_| div().bg(ramp.clone())))?;
    let full = DeviceSize {
        width: 9,
        height: 3,
    };
    ui.layout(view, full.at_unit_scale())?;
    let frame = ui.record_frame(view)?;
    let crop = Surface::draw_view(
        &frame,
        DeviceSize {
            width: 5,
            height: 1,
        },
        RasterScale::ONE,
    )?;
    for x in 0..5 {
        let c = ramp.sample_at(x as f32 + 0.5, 0.5, full.at_unit_scale())?;
        assert_eq!(pixel(&crop, x, 0), [c.red, c.green, c.blue, 255]);
    }
    assert_eq!(pixel(&crop, 4, 0), [0, 255, 0, 255]);
    Ok(())
}

#[test]
fn large_diagonal_gradient_respects_clip_and_device_row_offsets() -> Result<()> {
    use solor::{layout::Size, linear_gradient, raster::OpaqueLinearGradient};

    let scale = RasterScale(1.5);
    let canvas = DeviceSize {
        width: 720,
        height: 502,
    }
    .at_unit_scale();
    let origin = Origin {
        x: px(4.),
        y: px(6.),
    };
    let size = Size {
        width: px(800.),
        height: px(600.),
    };
    let ramp = linear_gradient(
        135.,
        [
            color_stop(rgb(0x802156), 0.),
            color_stop(rgb(0x23fbee), 0.4),
            color_stop(rgb(0xffbc23), 1.),
        ],
    )?;
    let mut ui = Ui::new();
    let view = ui.mount(component(|_| {
        div().bg(rgb(0x123456)).child(
            div()
                .absolute()
                .left(origin.x)
                .top(origin.y)
                .w(size.width)
                .h(size.height)
                .bg(ramp.clone()),
        )
    }))?;
    ui.layout(view, canvas)?;
    let image = Surface::draw_view(&ui.record_frame(view)?, scale.buffer_size(canvas)?, scale)?;
    let sampler = OpaqueLinearGradient::new(&ramp, origin, size, scale).unwrap();
    let mut row = vec![[0x12, 0x34, 0x56, 255]; image.size.width as usize];
    for (y, actual) in image.rgba.chunks_exact(row.len() * 4).enumerate() {
        if y >= 9 {
            sampler.write_span(6, y as u32, &mut row[6..])?;
        }
        assert!(actual == row.as_flattened(), "unexpected pixels in row {y}");
    }
    Ok(())
}

#[test]
fn translucent_gradient_spans_composite_over_the_previous_fill() -> Result<()> {
    use solor::ColorSpace;

    let ramp = gradient_left_to_right([
        color_stop(rgb(0xff9061), 0.0),
        color_stop(rgba(0x4880c800), 0.5),
        color_stop(rgba(0xcd40cc88), 1.0),
    ])?;
    let under = rgb(0x594a6b);
    let size = DeviceSize {
        width: 35,
        height: 4,
    };
    let scale = RasterScale(1.5);
    for space in [ColorSpace::Srgb, ColorSpace::Oklab] {
        let gradient = ramp.clone().color_space(space);
        let mut ui = Ui::new();
        let view = ui.mount(component(|_| {
            div()
                .bg(under)
                .child(div().w(px(35.0)).h(px(4.0)).bg(gradient.clone()))
        }))?;
        ui.layout(view, size.at_unit_scale())?;
        let image = Surface::draw_view(
            &ui.record_frame(view)?,
            scale.buffer_size(size.at_unit_scale())?,
            scale,
        )?;
        for x in 0..52 {
            let sample = gradient.sample_at(
                ((x as f64 + 0.5) / scale.0) as f32,
                1.0,
                size.at_unit_scale(),
            )?;
            let blend = |src: u8, dst: u8| {
                let a = u32::from(sample.alpha);
                ((u32::from(src) * a + u32::from(dst) * (255 - a) + 127) / 255) as u8
            };
            assert_eq!(
                pixel(&image, x, 1),
                [
                    blend(sample.red, under.red),
                    blend(sample.green, under.green),
                    blend(sample.blue, under.blue),
                    255
                ]
            );
        }
    }
    Ok(())
}

#[test]
fn vertical_gradient_rows_match_solid_compositing_at_fractional_edges() -> Result<()> {
    use solor::{
        ColorSpace,
        layout::Size,
        linear_gradient,
        platform::{WindowBackground, WindowHandler},
    };
    use solor_render_cpu::CpuWindow;

    let scale = RasterScale(1.5);
    let canvas = Size {
        width: px(164.),
        height: px(11.),
    };
    let box_size = Size {
        width: px(160.),
        height: px(9.),
    };
    let render = |fill: Fill| -> Result<Vec<u8>> {
        let mut window = CpuWindow::mount_with_background(
            Ui::new(),
            component(move |_| {
                div()
                    .bg(rgba(0x38266070))
                    .child(div().absolute().w(px(80.)).h_full().bg(rgb(0x64728a)))
                    .child(
                        div()
                            .absolute()
                            .left(px(1.25))
                            .top(px(0.5))
                            .w(box_size.width)
                            .h(box_size.height)
                            .rounded(px(3.))
                            .bg(fill),
                    )
            }),
            WindowBackground::Transparent,
        )?;
        Ok(window.frame(canvas, scale)?.rgba.to_vec())
    };

    for angle in [0., 180.] {
        let gradient = linear_gradient(
            angle,
            [
                color_stop(rgba(0x12bb8800), 0.),
                color_stop(rgba(0x906018b0), 0.5),
                color_stop(rgba(0x366fdd80), 0.5),
                color_stop(rgb(0xffffff), 1.),
            ],
        )?
        .color_space(ColorSpace::Oklab)
        .gradient_midpoint(0, 0.3)?
        .opacity(0.8)?;
        let actual = render(gradient.clone().into())?;
        let stride = scale.buffer_size(canvas)?.width as usize * 4;
        for (y, row) in actual.chunks_exact(stride).enumerate() {
            let local_y = ((y as f64 + 0.5) / scale.0 - 0.5) as f32;
            let color = gradient.sample_at(0., local_y, box_size)?;
            assert_eq!(
                color,
                gradient.sample_at(box_size.width.get(), local_y, box_size)?
            );
            let expected = render(Fill::Solid(color))?;
            assert_eq!(
                row,
                &expected[y * stride..(y + 1) * stride],
                "angle {angle}, row {y}"
            );
        }
    }
    Ok(())
}

#[test]
fn a_failed_background_does_not_hide_children_or_siblings() -> Result<()> {
    let mut ui = Ui::new();
    let source = Cell::new(None);
    let owner = ui.mount(component(|cx| {
        source.set(Some(cx.signal(Fill::Solid(rgb(0xffffff)))));
        div()
    }))?;
    let first = ui.context().signal(Fill::Solid(rgb(0)));
    let last = source.get().unwrap();
    let view = ui.mount(component(|_| {
        div()
            .bg(first)
            .flex_row()
            .child(
                div()
                    .size(px(8.))
                    .bg(last)
                    .child(div().size(px(8.)).bg(rgb(0x00ff00))),
            )
            .child(div().size(px(8.)).bg(rgb(0x0000ff)))
    }))?;
    let size = DeviceSize {
        width: 24,
        height: 8,
    };
    let scale = RasterScale::ONE;
    ui.flush()?;
    ui.layout(view, size.at_unit_scale())?;
    ui.record_frame(view)?;
    ui.context().set(first, Fill::Solid(rgb(0xff0000)))?;
    ui.flush()?;
    ui.unmount(owner)?;

    let frame = ui.record_frame(view)?;
    assert_eq!(frame.draws().len(), 3);
    let mut ready = Vec::new();
    ui.collect_repaints(view, &mut ready)?;
    assert!(ready.is_empty());
    let surface = Surface::draw_view(&frame, size, scale)?;
    let row = &surface.rgba.as_chunks::<4>().0[..24];
    assert_eq!(row[4], [0, 255, 0, 255]);
    assert_eq!(row[12], [0, 0, 255, 255]);
    assert_eq!(row[20], [255, 0, 0, 255]);
    Ok(())
}

#[test]
fn shared_background_colors_repair_rounded_boxes_and_retire_with_the_source() -> Result<()> {
    use solor::platform::{ViewRenderer, WindowBackground};
    use solor::style::Property;
    use solor_render_cpu::CpuRenderer;

    let mut ui = Ui::new();
    let handle = Cell::new(None);
    let owner = ui.mount(component(|cx| {
        handle.set(Some(cx.signal(rgb(0xff0000))));
        div()
    }))?;
    let color = handle.get().unwrap();
    let mapped = Property::from_signal(
        color,
        |&c| if c == rgb(0xff0000) { rgb(0x0000ff) } else { c },
    );
    let view = ui.mount(component(move |_| {
        div()
            .flex_row()
            .bg(rgb(0))
            .child(div().size(px(8.)).rounded_full().bg(color))
            .child(div().size(px(8.)).bg(mapped))
            .child(div().size(px(8.)).bg(rgb(0xffffff)))
    }))?;
    let size = DeviceSize {
        width: 24,
        height: 8,
    };
    let logical = size.at_unit_scale();
    let scale = RasterScale::ONE;
    ui.flush()?;
    ui.layout(view, logical)?;
    let mut renderer = CpuRenderer::from(WindowBackground::Opaque);
    for _ in 0..2 {
        renderer.render(ui.record_frame(view)?, logical, scale, false)?;
    }
    let held = ui.record_frame(view)?;
    ui.context().set(color, rgb(0x00ff00))?;
    ui.flush()?;
    let changed = renderer.render(ui.record_frame(view)?, logical, scale, false)?;
    let at =
        |pixels: &[u8], x: usize, y: usize| pixels.as_chunks::<4>().0[y * size.width as usize + x];
    assert_eq!(at(changed.rgba, 0, 0), [0, 0, 0, 255]);
    assert_eq!(at(changed.rgba, 4, 4), [0, 255, 0, 255]);
    assert_eq!(at(changed.rgba, 12, 4), [0, 255, 0, 255]);
    ui.unmount(owner)?;
    let retired = renderer.render(ui.record_frame(view)?, logical, scale, false)?;
    assert_eq!(at(retired.rgba, 4, 4), [0, 0, 0, 255]);
    assert_eq!(at(retired.rgba, 12, 4), [0, 0, 0, 255]);
    assert_eq!(at(retired.rgba, 20, 4), [255; 4]);
    let old = Surface::draw_view(&held, size, scale)?;
    assert_eq!(pixel(&old, 4, 4), [255, 0, 0, 255]);
    assert_eq!(pixel(&old, 12, 4), [0, 0, 255, 255]);
    Ok(())
}

#[test]
fn fixed_label_recording_matches_live_text_across_edits_and_relayout() -> Result<()> {
    use solor::{SharedString, TextContent};

    let font = include_bytes!("../../../fixtures/fonts/NotoSansCJKsc-fixture.otf");
    let mut ui = Ui::with_font(font.to_vec())?;
    let fixed = ui.context().signal(SharedString::from("Output level"));
    let value = ui.context().signal(SharedString::from("A"));
    let background = ui.context().signal(Fill::Solid(rgb(0xffffff)));
    let open = ui.context().signal(false);
    let panel = |use_fixed: bool| {
        let label = move || {
            text(if use_fixed {
                TextContent::from("Output level")
            } else {
                TextContent::Bound(fixed)
            })
        };
        component(move |_| {
            div()
                .p(px(2.5))
                .child_when(open, move || label().text_color(rgb(0x903010)))
                .child(label().text_color(rgb(0x152030)))
                .child(text(value))
                .child(label().bg(background))
                .child(label().p(px(1.25)))
        })
    };
    let cached = ui.mount(panel(true))?;
    let live = ui.mount(panel(false))?;
    for (width, visible, content, color) in [
        (120, false, "A", 0xffffff),
        (120, false, "B", 0x233040),
        (120, true, "B", 0x233040),
        (46, true, "Output level", 0xffffff),
        (46, false, "A", 0x233040),
    ] {
        ui.context().set(value, SharedString::from(content))?;
        ui.context().set(open, visible)?;
        ui.context().set(background, Fill::Solid(rgb(color)))?;
        ui.flush()?;
        let size = DeviceSize { width, height: 180 }.at_unit_scale();
        ui.layout(cached, size)?;
        ui.layout(live, size)?;
        let reference = ui.record_frame(live)?;
        for _ in 0..3 {
            assert_eq!(ui.record_frame(cached)?.draws(), reference.draws());
        }
    }
    Ok(())
}

#[test]
fn overlapping_subtrees_share_paint_and_accepted_hit_order() -> Result<()> {
    let size = DeviceSize {
        width: 32,
        height: 32,
    };
    let mut ui = Ui::new();
    let open = ui.context().signal(false);
    let clicked = ui.context().signal(0u8);
    let layer = || div().size(px(16.0)).mb(px(-16.0));
    let view = ui.mount(component(|_| {
        div()
            .flex_col()
            .child_when(open, move || {
                layer()
                    .z_index(1)
                    .on_click(move |cx| cx.set(clicked, 1))
                    .child(div().size(px(16.0)).bg(rgb(0x0000ff)))
            })
            .child(
                layer()
                    .bg(rgb(0xff0000))
                    .on_click(move |cx| cx.set(clicked, 2)),
            )
            .child(
                layer()
                    .bg(rgb(0x00ff00))
                    .on_click(move |cx| cx.set(clicked, 3)),
            )
            .child(
                layer().z_index(-1).child(
                    div()
                        .size(px(16.0))
                        .z_index(i32::MAX)
                        .bg(rgb(0xffffff))
                        .on_click(move |cx| cx.set(clicked, 4)),
                ),
            )
    }))?;
    let sample = PointerSample {
        id: PointerId(1),
        kind: PointerKind::Mouse,
        position: Origin {
            x: px(5.0),
            y: px(5.0),
        },
        modifiers: Default::default(),
    };
    let click = |ui: &mut Ui| -> Result<u8> {
        ui.context().set(clicked, 0)?;
        ui.dispatch_pointer(view, PointerInput::Down(sample, PointerButton::Primary))?;
        ui.dispatch_pointer(view, PointerInput::Up(sample, PointerButton::Primary))?;
        Ok(*ui.context().read(clicked)?)
    };

    ui.flush()?;
    ui.layout(view, size.at_unit_scale())?;
    let root = ui.root(view)?;
    let initial_children: Vec<_> = ui.children(view, root)?.collect();
    let initial = ui.record_frame(view)?;
    let image = Surface::draw_view(&initial, size, RasterScale::ONE)?;
    assert_eq!(pixel(&image, 5, 5), [0, 255, 0, 255]);
    ui.accept_pointer_frame(initial.into_pointer_frame())?;
    assert_eq!(click(&mut ui)?, 3);

    ui.context().set(open, true)?;
    ui.flush()?;
    ui.layout(view, size.at_unit_scale())?;
    assert!(
        ui.children(view, root)?
            .skip(1)
            .eq(initial_children.iter().copied())
    );
    let pending = ui.record_frame(view)?;
    let image = Surface::draw_view(&pending, size, RasterScale::ONE)?;
    assert_eq!(pixel(&image, 5, 5), [0, 0, 255, 255]);
    drop(pending);
    assert_eq!(click(&mut ui)?, 3);
    let retry = ui.record_frame(view)?;
    ui.accept_pointer_frame(retry.into_pointer_frame())?;
    assert_eq!(click(&mut ui)?, 1);

    ui.context().set(open, false)?;
    ui.flush()?;
    ui.layout(view, size.at_unit_scale())?;
    let closed = ui.record_frame(view)?;
    ui.accept_pointer_frame(closed.into_pointer_frame())?;
    assert_eq!(click(&mut ui)?, 3);
    Ok(())
}

#[test]
fn painted_circle_matches_a_round_box_at_fractional_scale() -> Result<()> {
    let mut ui = Ui::new();
    let radius = px(4.5);
    let center = Origin {
        x: radius,
        y: radius,
    };
    let ring = gradient_left_to_right([
        color_stop(rgb(0x124272), 0.0),
        color_stop(rgb(0x67a234), 1.0),
    ])?;
    let circle = ui.mount(component(|_| {
        let fill = ring.clone();
        div().p(px(2.5)).paint(move |cx| {
            assert!(cx.fill_circle(center, px(-1.0), rgb(0)).is_err());
            assert!(cx.fill_circle(center, px(f32::MAX), rgb(0)).is_err());
            cx.fill_circle(center, px(0.0), rgb(0))?;
            cx.fill_circle(center, radius, fill.clone())
        })
    }))?;
    let reference = ui.mount(component(|_| {
        div()
            .p(px(2.5))
            .child(div().size(px(9.0)).rounded(radius).bg(ring))
    }))?;
    let viewport = DeviceSize {
        width: 16,
        height: 16,
    }
    .at_unit_scale();
    let scale = RasterScale(1.5);
    let physical = scale.buffer_size(viewport)?;
    ui.layout(circle, viewport)?;
    ui.layout(reference, viewport)?;
    let frame = ui.record_frame(circle)?;
    assert_eq!(frame.draws().len(), 1);
    let painted = Surface::draw_view(&frame, physical, scale)?;
    let rounded = Surface::draw_view(&ui.record_frame(reference)?, physical, scale)?;
    assert!(painted.rgba == rounded.rgba);
    Ok(())
}

#[test]
fn g2_fill_border_and_clipped_children_follow_the_same_contour() -> Result<()> {
    let mut ui = Ui::new();
    let view = ui.mount(component(|_| {
        div()
            .flex_row()
            .child(div().size(px(48.)).rounded(px(24.)).bg(rgb(0)))
            .child(div().size(px(48.)).rounded_g2(px(24.)).bg(rgb(0)))
            .child(
                div()
                    .size(px(48.))
                    .rounded_g2(px(24.))
                    .overflow_hidden()
                    .child(div().size(px(48.)).bg(rgb(0))),
            )
            .child(
                div()
                    .size(px(48.))
                    .rounded_g2(px(24.))
                    .border(px(4.))
                    .border_dotted()
                    .border_color(rgb(0)),
            )
    }))?;
    let size = DeviceSize {
        width: 192,
        height: 48,
    };
    ui.layout(view, size.at_unit_scale())?;
    let image = Surface::draw_view(&ui.record_frame(view)?, size, RasterScale::ONE)?;
    assert_eq!(pixel(&image, 5, 5), [255; 4]);
    for x in [48, 96, 144] {
        assert_eq!(pixel(&image, x + 1, 1), [255; 4]);
        assert_eq!(pixel(&image, x + 5, 5), [0, 0, 0, 255]);
    }
    Ok(())
}

#[test]
fn fractional_rounded_edges_preserve_sample_coverage_at_each_corner() -> Result<()> {
    let mut ui = Ui::new();
    let view = ui.mount(component(|_| {
        div()
            .p(px(0.5))
            .child(div().w(px(14.0)).h(px(12.0)).rounded(px(4.0)).bg(rgb(0)))
    }))?;
    let size = DeviceSize {
        width: 15,
        height: 13,
    };
    ui.layout(view, size.at_unit_scale())?;
    let image = Surface::draw_view(&ui.record_frame(view)?, size, RasterScale::ONE)?;

    // The arc meets a half-pixel horizontal edge. Check both the arc samples
    // and the coverage at the center of the straight edge.
    for (x, y, shade) in [
        (0, 0, 255),
        (1, 1, 207),
        (2, 1, 16),
        (2, 2, 0),
        (4, 0, 127),
        (7, 0, 127),
    ] {
        for row in [y, 12 - y] {
            for column in [x, 14 - x] {
                assert_eq!(pixel(&image, column, row), [shade, shade, shade, 255]);
            }
        }
    }
    Ok(())
}

#[test]
fn asymmetric_background_radii_fit_each_allocation_and_survive_replay() -> Result<()> {
    use solor::{Draw, rem, style::Corners};

    let mut ui = Ui::new();
    let view = ui.mount(component(|_| {
        div()
            .bg(rgb(0))
            .rounded_tl(rem(1.5))
            .rounded_tr(px(8.0))
            .rounded_br(px(4.0))
    }))?;
    let radii = Corners {
        top_left: px(24.0),
        top_right: px(8.0),
        bottom_right: px(4.0),
        bottom_left: px(0.0),
    };
    let painted = ui.mount(component(move |_| {
        div().paint(move |cx| cx.fill_rounded_rect(Origin::default(), cx.size, radii, rgb(0)))
    }))?;
    let mut held = None;
    for (width, height, factor) in [(16, 24, 0.5), (32, 6, 0.25), (32, 24, 1.0)] {
        let size = DeviceSize { width, height }.at_unit_scale();
        ui.layout(view, size)?;
        let frame = ui.record_frame(view)?;
        ui.layout(painted, size)?;
        assert_eq!(ui.record_frame(painted)?.draws(), frame.draws());
        assert!(matches!(frame.draws(), [Draw::Fill { corner_radii, .. }]
            if *corner_radii == radii.map(|r| r * factor)));
        for _ in 0..2 {
            assert_eq!(ui.record_frame(view)?.draws(), frame.draws());
        }
        if held.is_none() {
            held = Some(frame);
        }
    }

    let frame = held.unwrap();
    let scale = RasterScale(1.5);
    let image = Surface::draw_view(
        &frame,
        DeviceSize {
            width: 24,
            height: 36,
        },
        scale,
    )?;
    // The large top-left arc extends beyond the middle of the top edge.
    assert_eq!(pixel(&image, 8, 0), [255; 4]);
    assert_eq!(pixel(&image, 18, 0), [0, 0, 0, 255]);
    assert_eq!(pixel(&image, 23, 0), [255; 4]);
    assert_eq!(pixel(&image, 0, 35), [0, 0, 0, 255]);
    assert_eq!(pixel(&image, 23, 35), [255; 4]);
    let edge = pixel(&image, 22, 35);
    assert!(edge[0] > 0 && edge[0] < 255);
    let crop = Surface::draw_view(
        &frame,
        DeviceSize {
            width: 10,
            height: 8,
        },
        scale,
    )?;
    for y in 0..8 {
        for x in 0..10 {
            assert_eq!(pixel(&crop, x, y), pixel(&image, x, y));
        }
    }
    Ok(())
}

#[test]
fn aligned_labels_use_each_visual_lines_allocated_width() -> Result<()> {
    use solor::{Draw, SharedString, percent};

    let font = include_bytes!("../../../fixtures/fonts/NotoSansCJKsc-fixture.otf");
    let mut ui = Ui::with_font(font.to_vec())?;
    let value = ui.context().signal(SharedString::from("A"));
    let view = ui.mount(component(|_| {
        div()
            .text_center()
            .child(text("A").w(percent(100.0)).px(px(3.5)))
            .child(text(value).w(percent(100.0)).px(px(3.5)).text_right())
    }))?;
    for (width, content) in [(104, "A"), (72, "Output level A")] {
        ui.context().set(value, SharedString::from(content))?;
        ui.flush()?;
        let size = DeviceSize { width, height: 120 };
        ui.layout(view, size.at_unit_scale())?;
        let frame = ui.record_frame(view)?;
        let image = Surface::draw_view(&frame, size, RasterScale::ONE)?;
        for (index, draw) in frame.draws().iter().enumerate() {
            let Draw::Text {
                origin,
                size: inner,
                paragraph,
                ..
            } = draw
            else {
                panic!("expected a label");
            };
            assert_eq!(inner.width, px(width as f32 - 7.0));
            if index == 1 && content != "A" {
                assert!(paragraph.lines.len() > 1);
            }
            for line in &paragraph.lines {
                let spare = inner.width.get() - line.width;
                let offset = if index == 0 { spare / 2.0 } else { spare };
                assert!((line.glyphs[0].x - offset).abs() < 0.01);
                let left = (origin.x.get() + offset).floor() as usize;
                let y = (origin.y.get() + line.top) as usize;
                let first_ink = (0..width as usize)
                    .find(|&x| {
                        (y..y + line.height as usize).any(|y| pixel(&image, x, y) != [255; 4])
                    })
                    .expect("visible glyphs");
                assert!(first_ink.abs_diff(left) <= 3);
            }
        }
        assert_eq!(frame.draws().len(), 2);
    }
    Ok(())
}

#[test]
fn logical_alignment_follows_paragraph_direction_and_justification_skips_last_line() -> Result<()> {
    use solor::Draw;

    let font = include_bytes!("../../../fixtures/fonts/NotoSansCJKsc-fixture.otf");
    let mut ui = Ui::with_font(font.to_vec())?;
    // The leading right-to-left mark selects the base direction for this paragraph.
    let rtl = "\u{200f}A";
    let view = ui.mount(component(|_| {
        div()
            .child(text(rtl).w(px(90.0)).text_start())
            .child(text(rtl).w(px(90.0)).text_end())
            .child(text("A A A A A A A").w(px(62.0)).text_justify())
            .child(text("A A A A A A A").w(px(62.0)).text_left())
    }))?;
    ui.layout(
        view,
        DeviceSize {
            width: 100,
            height: 180,
        }
        .at_unit_scale(),
    )?;
    let frame = ui.record_frame(view)?;
    let paragraphs: Vec<_> = frame
        .draws()
        .iter()
        .map(|draw| match draw {
            Draw::Text { paragraph, .. } => paragraph,
            _ => panic!("expected a label"),
        })
        .collect();
    let letter_x = |i: usize| {
        paragraphs[i].lines[0]
            .glyphs
            .iter()
            .find(|g| g.start == '\u{200f}'.len_utf8())
            .unwrap()
            .x
    };
    assert!(letter_x(0) - letter_x(1) > 70.0);

    let justified = &paragraphs[2].lines;
    let left = &paragraphs[3].lines;
    assert_eq!(justified.len(), 2);
    assert_eq!(justified.len(), left.len());
    assert!((justified[0].width - 62.0).abs() < 0.01);
    assert!(justified[0].glyphs.last().unwrap().x > left[0].glyphs.last().unwrap().x);
    assert_eq!(justified[1].glyphs, left[1].glyphs);
    Ok(())
}

#[test]
fn resizing_preformatted_text_repositions_each_paragraph_by_its_direction() -> Result<()> {
    use solor::{Draw, style::WhiteSpace};

    let font = include_bytes!("../../../fixtures/fonts/NotoSansCJKsc-fixture.otf");
    let mut ui = Ui::with_font(font.to_vec())?;
    let view = ui.mount(component(|_| {
        text("A\n\u{200f}A").w_full().white_space(WhiteSpace::Pre)
    }))?;
    for width in [72, 144, 96] {
        ui.layout(view, DeviceSize { width, height: 80 }.at_unit_scale())?;
        let frame = ui.record_frame(view)?;
        let [Draw::Text { paragraph, .. }] = frame.draws() else {
            panic!("expected one label");
        };
        let [ltr, rtl] = paragraph.lines.as_slice() else {
            panic!("expected two lines");
        };
        assert_eq!(ltr.glyphs[0].x, 0.0);
        let letter = rtl
            .glyphs
            .iter()
            .find(|g| g.start == '\u{200f}'.len_utf8())
            .unwrap();
        assert!((letter.x + letter.width - width as f32).abs() < 0.01);
    }
    Ok(())
}

#[test]
fn inherited_line_clamp_sizes_and_paints_only_visible_lines() -> Result<()> {
    use solor::{Draw, SharedString, percent};
    use std::num::NonZeroUsize;

    let font = include_bytes!("../../../fixtures/fonts/NotoSansCJKsc-fixture.otf");
    let mut ui = Ui::with_font(font.to_vec())?;
    let value = ui.context().signal(SharedString::from("A"));
    let view = ui.mount(component(|_| {
        div()
            .line_height(px(24.0))
            .line_clamp(NonZeroUsize::new(2).unwrap())
            .child(text(value).w(percent(100.0)))
            .child(div().w(percent(100.0)).h(px(2.0)).bg(rgb(0xff0000)))
            .child(text(value).w(percent(100.0)).clear_line_clamp())
    }))?;
    for (width, source, clipped) in [
        (60, "Output level Output level", true),
        (240, "Output level Output level", false),
        (80, "A\n\nB", true),
        (80, "B", false),
    ] {
        ui.context().set(value, SharedString::from(source))?;
        ui.flush()?;
        let size = DeviceSize { width, height: 240 };
        ui.layout(view, size.at_unit_scale())?;
        let frame = ui.record_frame(view)?;
        let [
            Draw::Text {
                paragraph: preview, ..
            },
            Draw::Fill {
                origin: divider, ..
            },
            Draw::Text {
                origin: below,
                paragraph: full,
                ..
            },
        ] = frame.draws()
        else {
            panic!("expected two labels separated by a divider");
        };
        assert_eq!(full.lines.len() > 2, clipped);
        assert_eq!(preview.lines, full.lines[..full.lines.len().min(2)]);
        assert_eq!(preview.text.as_str(), source);
        let height = preview.lines.len() * 24;
        assert_eq!(preview.content.height, px(height as f32));
        assert_eq!(divider.y, preview.content.height);
        assert_eq!(below.y, divider.y + px(2.0));
        let image = Surface::draw_view(&frame, size, RasterScale::ONE)?;
        let stride = width as usize * 4;
        assert_eq!(pixel(&image, 0, height), [255, 0, 0, 255]);
        assert_eq!(
            image.rgba[..height * stride],
            image.rgba[(height + 2) * stride..(2 * height + 2) * stride]
        );
    }
    Ok(())
}

#[test]
fn single_line_ellipsis_keeps_source_ranges_across_resize_and_edits() -> Result<()> {
    use solor::{Draw, SharedString, percent};

    let font = include_bytes!("../../../fixtures/fonts/NotoSansCJKsc-fixture.otf");
    let mut ui = Ui::with_font(font.to_vec())?;
    let source = ui.context().signal(SharedString::default());
    let view = ui.mount(component(|_| {
        div()
            .line_height(px(24.0))
            .truncate()
            .child(text(source).w(percent(100.0)))
            .child(text(source).w(percent(100.0)).text_ellipsis_start())
            .child(text(source).w(percent(100.0)).text_ellipsis_middle())
    }))?;
    for (width, value, clipped) in [
        (80, "1234567890中文世界", true),
        (240, "1234567890中文世界", false),
        (80, "  A\r\n\t 中  ", false),
    ] {
        ui.context().set(source, SharedString::from(value))?;
        ui.flush()?;
        let size = DeviceSize { width, height: 72 };
        ui.layout(view, size.at_unit_scale())?;
        let frame = ui.record_frame(view)?;
        let image = Surface::draw_view(&frame, size, RasterScale::ONE)?;
        assert_eq!(frame.draws().len(), 3);
        for (index, draw) in frame.draws().iter().enumerate() {
            let Draw::Text { paragraph, .. } = draw else {
                panic!("expected label");
            };
            assert_eq!(paragraph.text.as_str(), value);
            let [line] = paragraph.lines.as_slice() else {
                panic!("expected one line");
            };
            let slices: Vec<_> = line.glyphs.iter().map(|g| &value[g.start..g.end]).collect();
            if clipped {
                let marker = slices
                    .iter()
                    .position(|s| s.is_empty())
                    .expect("ellipsis at elision boundary");
                let prefix = slices[..marker].concat();
                let suffix = slices[marker..].concat();
                assert!(value.starts_with(&prefix) && value.ends_with(&suffix));
                assert_eq!(prefix.is_empty(), index == 1);
                assert_eq!(suffix.is_empty(), index == 0);
                assert!(prefix.len() + suffix.len() < value.len());
                assert!(line.width <= width as f32);
            } else if value.starts_with(' ') {
                assert_eq!(slices, ["A", "\r\n\t ", "中"]);
            } else {
                assert_eq!(slices.concat(), value);
            }
        }
        let row = 24 * width as usize * 4;
        let images: Vec<_> = image.rgba.chunks_exact(row).collect();
        assert!(images[0].iter().any(|&v| v != 255));
        assert_eq!(images[0] != images[1], clipped);
        assert_eq!(images[0] != images[2], clipped);
    }
    Ok(())
}

#[test]
fn multiline_ellipsis_marks_only_the_last_visible_line() -> Result<()> {
    use solor::{Draw, SharedString, percent};
    use std::num::NonZeroUsize;

    let font = include_bytes!("../../../fixtures/fonts/NotoSansCJKsc-fixture.otf");
    let mut ui = Ui::with_font(font.to_vec())?;
    let value = ui.context().signal(SharedString::default());
    let view = ui.mount(component(|_| {
        div()
            .line_height(px(24.0))
            .child(
                text(value)
                    .w(percent(100.0))
                    .line_clamp(NonZeroUsize::new(2).unwrap())
                    .text_ellipsis(),
            )
            .child(text(value).w(percent(100.0)))
    }))?;
    for (width, source, expected) in [
        (62, "Output level Output level", true),
        (240, "Output level Output level", false),
        (48, "A\n中文世界中文世界", true),
        (48, "A\n中文\nC", true),
        (48, "A\n\nC", true),
        (48, "A\n中文", false),
        (48, "A\n", false),
        (48, "A\nB\n", true),
        (1, "word a abcdefghi\nmore", true),
        (45, "\u{200f}1234567890中文世界", true),
    ] {
        ui.context().set(value, SharedString::from(source))?;
        ui.flush()?;
        let size = DeviceSize { width, height: 192 };
        ui.layout(view, size.at_unit_scale())?;
        let frame = ui.record_frame(view)?;
        let [
            Draw::Text {
                paragraph: preview, ..
            },
            Draw::Text {
                paragraph: full,
                origin,
                ..
            },
        ] = frame.draws()
        else {
            panic!("expected two labels")
        };
        let hidden = full.lines.len() > 2;
        assert_eq!(expected, hidden);
        assert_eq!(preview.text.as_str(), source);
        assert_eq!(
            preview.lines.len(),
            full.lines.len().min(2),
            "{width} {source:?}"
        );
        let last = preview.lines.len() - 1;
        assert_eq!(
            preview.lines[..last],
            full.lines[..last],
            "{width} {source}"
        );
        let line = &preview.lines[last];
        assert_eq!(line.source_line, full.lines[last].source_line);
        let source_line = source.split('\n').nth(line.source_line).unwrap();
        assert!(
            line.glyphs
                .iter()
                .all(|g| source_line.get(g.start..g.end).is_some())
        );
        assert_eq!(
            line.glyphs.iter().any(|g| g.start == g.end),
            hidden,
            "{source:?}"
        );
        assert_eq!(origin.y, preview.content.height);
        // A sub-glyph viewport can clip the entire marker.
        if width == 1 {
            continue;
        }
        let image = Surface::draw_view(&frame, size, RasterScale::ONE)?;
        let row = width as usize * 4 * 24;
        let reference = (last + 1) * row;
        assert_eq!(
            image.rgba[..last * row],
            image.rgba[reference..reference + last * row]
        );
        assert_eq!(
            image.rgba[last * row..reference] != image.rgba[reference + last * row..2 * reference],
            hidden,
            "{source:?}"
        );
    }
    Ok(())
}

#[test]
fn invisible_overlay_keeps_flow_space_and_exposes_the_button_underneath() -> Result<()> {
    use solor::RefreshMode;

    let size = DeviceSize {
        width: 40,
        height: 40,
    };
    let mut ui = Ui::new();
    let clicks = ui.context().signal(0);
    let show = ui.context().signal(false);
    let view = ui.mount(component(|_| {
        div()
            .child(
                div()
                    .size(px(10.0))
                    .bg(rgb(0xff0000))
                    .on_click(move |cx| cx.update(clicks, |n| *n += 1)),
            )
            .child_when(show, || {
                div()
                    .invisible()
                    .mt(px(-10.0))
                    .size(px(20.0))
                    .bg(rgb(0x00ff00))
                    .child(
                        div()
                            .visible()
                            .size(px(20.0))
                            .bg(rgb(0x00ff00))
                            .refresh_mode(RefreshMode::Continuous)
                            .on_click(|_| panic!("invisible descendant received a click")),
                    )
            })
            .child(div().size(px(4.0)).bg(rgb(0x0000ff)))
    }))?;
    let click = PointerSample {
        id: PointerId(1),
        kind: PointerKind::Mouse,
        position: Origin {
            x: px(2.0),
            y: px(2.0),
        },
        modifiers: Default::default(),
    };
    for (i, attached) in [false, true, false, true].into_iter().enumerate() {
        ui.context().set(show, attached)?;
        ui.flush()?;
        ui.layout(view, size.at_unit_scale())?;
        let frame = ui.record_frame(view)?;
        assert!(!frame.requests_animation_frame());
        let image = Surface::draw_view(&frame, size, RasterScale::ONE)?;
        assert_eq!(pixel(&image, 2, 2), [255, 0, 0, 255]);
        assert_eq!(pixel(&image, 2, 16), [255; 4]);
        assert_eq!(
            pixel(&image, 2, if attached { 20 } else { 10 }),
            [0, 0, 255, 255]
        );
        ui.accept_pointer_frame(frame.into_pointer_frame())?;
        ui.dispatch_pointer(view, PointerInput::Down(click, PointerButton::Primary))?;
        ui.dispatch_pointer(view, PointerInput::Up(click, PointerButton::Primary))?;
        assert_eq!(*ui.context().read(clicks)?, i + 1);
    }
    Ok(())
}

#[test]
fn nested_axis_clips_crop_text_and_gradient_and_limit_hits_at_the_same_edges() -> Result<()> {
    use solor::style::Overflow;

    let viewport = DeviceSize {
        width: 48,
        height: 40,
    }
    .at_unit_scale();
    let scale = RasterScale(1.5);
    let physical = scale.buffer_size(viewport)?;
    let ramp = gradient_left_to_right([
        color_stop(rgb(0xff3311), 0.0),
        color_stop(rgb(0x2288ff), 1.0),
    ])?;
    let font = include_bytes!("../../../fixtures/fonts/NotoSansCJKsc-fixture.otf");
    let mut ui = Ui::with_font(font.to_vec())?;
    let clicked = ui.context().signal(0);
    let scene = |clipped| {
        let ramp = ramp.clone();
        component(move |_| {
            div().p(px(2.5)).child(
                div()
                    .w(px(18.0))
                    .h(px(12.0))
                    .when(clipped, |d| d.overflow_x(Overflow::Hidden))
                    .child(
                        div()
                            .relative()
                            .left(px(-2.0))
                            .top(px(4.0))
                            .min_w(px(25.0))
                            .h(px(16.0))
                            .when(clipped, |d| d.overflow_y(Overflow::Hidden))
                            .child(
                                div()
                                    .relative()
                                    .left(px(-0.5))
                                    .top(px(-6.5))
                                    .min_w(px(34.0))
                                    .h(px(30.0))
                                    .bg(ramp)
                                    .child(text("ABC").whitespace_nowrap().text_color(rgb(0)))
                                    .on_click(move |cx| cx.update(clicked, |n| *n += 1)),
                            ),
                    ),
            )
        })
    };
    let plain = ui.mount(scene(false))?;
    let clipped = ui.mount(scene(true))?;
    ui.layout(plain, viewport)?;
    ui.layout(clipped, viewport)?;
    let reference = Surface::draw_view(&ui.record_frame(plain)?, physical, scale)?;
    // Exercise the cold, warming and cached fixed-label recording paths.
    for _ in 0..3 {
        let frame = ui.record_frame(clipped)?;
        let image = Surface::draw_view(&frame, physical, scale)?;
        for y in 0..physical.height as usize {
            for x in 0..physical.width as usize {
                let expected = if (4..31).contains(&x) && (10..34).contains(&y) {
                    pixel(&reference, x, y)
                } else {
                    &[255; 4]
                };
                assert_eq!(pixel(&image, x, y), expected, "pixel ({x}, {y})");
            }
        }
        ui.accept_pointer_frame(frame.into_pointer_frame())?;
    }
    for (x, y, expected) in [
        (2.49, 10.0, 0),
        (2.5, 6.5, 1),
        (20.5, 10.0, 1),
        (10.0, 22.5, 1),
        (19.0, 20.0, 2),
    ] {
        let point = PointerSample {
            id: PointerId(1),
            kind: PointerKind::Mouse,
            position: Origin { x: px(x), y: px(y) },
            modifiers: Default::default(),
        };
        ui.dispatch_pointer(clipped, PointerInput::Down(point, PointerButton::Primary))?;
        ui.dispatch_pointer(clipped, PointerInput::Up(point, PointerButton::Primary))?;
        assert_eq!(*ui.context().read(clicked)?, expected);
    }
    Ok(())
}

#[test]
fn scrollport_pixels_and_clicks_follow_each_accepted_overflow_axis() -> Result<()> {
    use solor::style::Overflow::{Auto, Scroll, Visible};
    let mut ui = Ui::new();
    let x_policy = ui.context().signal(Visible);
    let y_policy = ui.context().signal(Visible);
    let clicks = ui.context().signal(0);
    let view = ui.mount(component(|_| {
        div().bg(rgb(0xffffff)).p(px(4.0)).child(
            div()
                .size(px(10.0))
                .overflow_x(x_policy)
                .overflow_y(y_policy)
                .child(
                    div()
                        .min_w(px(24.0))
                        .min_h(px(24.0))
                        .bg(rgb(0))
                        .on_click(move |cx| cx.update(clicks, |count| *count += 1)),
                ),
        )
    }))?;
    let size = DeviceSize {
        width: 32,
        height: 32,
    };
    let probes = [(9, 9), (14, 9), (9, 14), (14, 14)];
    let check_hits = |ui: &mut Ui, expected: [bool; 4]| -> Result<()> {
        for ((x, y), enabled) in probes.into_iter().zip(expected) {
            let sample = PointerSample {
                id: PointerId(1),
                kind: PointerKind::Mouse,
                position: Origin {
                    x: px(x as f32),
                    y: px(y as f32),
                },
                modifiers: Default::default(),
            };
            let before = *ui.context().read(clicks)?;
            ui.dispatch_pointer(view, PointerInput::Down(sample, PointerButton::Primary))?;
            ui.dispatch_pointer(view, PointerInput::Up(sample, PointerButton::Primary))?;
            assert_eq!(
                *ui.context().read(clicks)? != before,
                enabled,
                "hit ({x}, {y})"
            );
        }
        Ok(())
    };
    let mut accepted = [false; 4];
    for (x_policy_value, y_policy_value, expected) in [
        (Visible, Visible, [true, true, true, true]),
        (Scroll, Visible, [true, false, true, false]),
        (Visible, Auto, [true, true, false, false]),
        (Auto, Scroll, [true, false, false, false]),
        (Visible, Visible, [true, true, true, true]),
    ] {
        ui.context().set(x_policy, x_policy_value)?;
        ui.context().set(y_policy, y_policy_value)?;
        ui.flush()?;
        ui.layout(view, size.at_unit_scale())?;
        let frame = ui.record_frame(view)?;
        let image = Surface::draw_view(&frame, size, RasterScale::ONE)?;
        for ((x, y), painted) in probes.into_iter().zip(expected) {
            assert_eq!(
                pixel(&image, x, y) == [0, 0, 0, 255],
                painted,
                "pixel ({x}, {y})"
            );
        }
        check_hits(&mut ui, accepted)?;
        ui.accept_pointer_frame(frame.into_pointer_frame())?;
        check_hits(&mut ui, expected)?;
        accepted = expected;
    }
    Ok(())
}

#[test]
fn a_clipped_background_keeps_its_visible_child_in_the_opacity_group() -> Result<()> {
    let mut ui = Ui::new();
    let view = ui.mount(component(|_| {
        div().overflow_hidden().child(
            div()
                .relative()
                .top(px(16.0))
                .size(px(16.0))
                .opacity(0.5)
                .bg(rgb(0xff0000))
                .child(div().relative().top(px(-8.0)).size(px(8.0)).bg(rgb(0))),
        )
    }))?;
    let size = DeviceSize {
        width: 16,
        height: 16,
    };
    ui.flush()?;
    ui.layout(view, size.at_unit_scale())?;
    for _ in 0..3 {
        let frame = ui.record_frame(view)?;
        let [solor::Draw::Group { draws, .. }] = frame.draws() else {
            panic!("expected an opacity group");
        };
        assert_eq!(draws.len(), 1);
        let image = Surface::draw_view(&frame, size, RasterScale::ONE)?;
        assert_eq!(pixel(&image, 3, 5), [255; 4]);
        assert_eq!(pixel(&image, 3, 12), [127, 127, 127, 255]);
        ui.accept_pointer_frame(frame.into_pointer_frame())?;
    }
    Ok(())
}

#[test]
fn fixed_text_at_fractional_scroll_clip_edges_matches_the_unclipped_pixels() -> Result<()> {
    use solor::{Draw, style::Overflow};
    let font = include_bytes!("../../../fixtures/fonts/NotoSansCJKsc-fixture.otf");
    let mut ui = Ui::with_font(font.to_vec())?;
    let left = ui.context().signal(px(0.0));
    let scene = |clipped| {
        component(move |_| {
            div().pl(px(10.5)).items_start().child(
                div()
                    .w(px(20.5))
                    .items_start()
                    .when(clipped, |d| d.overflow_x(Overflow::Hidden))
                    .child(
                        div()
                            .relative()
                            .left(left)
                            .items_start()
                            .child(text("AB").w(px(20.5)).pl(px(1.0)).whitespace_nowrap()),
                    ),
            )
        })
    };
    let clipped = ui.mount(scene(true))?;
    let plain = ui.mount(scene(false))?;
    let size = DeviceSize {
        width: 64,
        height: 32,
    }
    .at_unit_scale();
    for (offset, retained) in [
        (20.5, false),
        (20.25, true),
        (0.0, true),
        (-20.25, true),
        (-20.5, false),
    ] {
        ui.context().set(left, px(offset))?;
        ui.flush()?;
        ui.layout(clipped, size)?;
        ui.layout(plain, size)?;
        let reference = ui.record_frame(plain)?;
        for _ in 0..3 {
            let frame = ui.record_frame(clipped)?;
            assert_eq!(
                frame.draws().iter().any(|d| matches!(d, Draw::Text { .. })),
                retained,
                "offset {offset}"
            );
            for scale in [RasterScale::ONE, RasterScale(1.5)] {
                let physical = scale.buffer_size(size)?;
                let original = Surface::draw_view(&reference, physical, scale)?;
                let actual = Surface::draw_view(&frame, physical, scale)?;
                let inside = scale.edge(10.5)..scale.edge(31.0);
                for y in 0..physical.height as usize {
                    for x in 0..physical.width as usize {
                        let expected = if inside.contains(&(x as i64)) {
                            pixel(&original, x, y)
                        } else {
                            &[255; 4]
                        };
                        assert_eq!(
                            pixel(&actual, x, y),
                            expected,
                            "offset {offset}, pixel ({x},{y})"
                        );
                    }
                }
            }
        }
    }
    Ok(())
}

#[test]
fn automatic_heading_height_preserves_descenders() -> Result<()> {
    let font = include_bytes!("../../../fixtures/fonts/NotoSansCJKsc-fixture.otf");
    let mut ui = Ui::with_font(font.to_vec())?;
    let mut heading = |height: Option<solor::Pixels>| {
        ui.mount(component(move |_| {
            let label = text("Kingfisher").text_size(px(30.0));
            div().child(match height {
                Some(height) => label.h(height),
                None => label,
            })
        }))
    };
    let automatic = heading(None)?;
    let expanded = heading(Some(px(64.0)))?;
    let cropped = heading(Some(px(20.0)))?;
    let viewport = DeviceSize {
        width: 256,
        height: 80,
    }
    .at_unit_scale();
    for view in [automatic, expanded, cropped] {
        ui.layout(view, viewport)?;
    }
    for scale in [RasterScale::ONE, RasterScale(1.5), RasterScale(2.0)] {
        let size = scale.buffer_size(viewport)?;
        let render = |view| -> Result<Surface> {
            Ok(Surface::draw_view(&ui.record_frame(view)?, size, scale)?)
        };
        let actual = render(automatic)?;
        let reference = render(expanded)?;
        let clipped = render(cropped)?;
        assert!(
            actual.rgba == reference.rgba,
            "heading lost ink at {scale:?}"
        );
        let cut = scale.edge(20.0) as usize * size.width as usize * 4;
        assert_eq!(clipped.rgba[..cut], reference.rgba[..cut]);
        assert!(clipped.rgba[cut..] != reference.rgba[cut..]);
    }
    Ok(())
}

#[test]
fn checkerboard_cells_keep_their_phase_across_partial_repairs() -> Result<()> {
    use solor::platform::{WindowEvent, WindowHandler};
    use solor_render_cpu::CpuWindow;
    use std::time::Duration;

    let pattern = solor::checkerboard(rgb(0x000000), px(3.0))?;
    let mut window = CpuWindow::mount(
        Ui::new(),
        component(move |cx| {
            let overlay = cx.signal(rgba(0));
            div().bg(pattern).child(
                div()
                    .absolute()
                    .left(px(7.))
                    .top(px(3.))
                    .size(px(10.))
                    .bg(overlay)
                    .on_frame(move |_, cx| {
                        cx.update(overlay, |color| {
                            *color = if color.alpha == 0 {
                                rgb(0xff0000)
                            } else {
                                rgba(0)
                            };
                        })
                    }),
            )
        }),
    )?;
    let size = DeviceSize {
        width: 64,
        height: 36,
    }
    .at_unit_scale();
    let scale = RasterScale(1.5);
    let first = window.frame(size, scale)?;
    let stride = first.size.width as usize * 4;
    let offset = |x: usize, y: usize| y * stride + x * 4;
    // At this scale a cell is 4.5 device pixels wide.
    for (x, gray) in [(3, 255), (4, 127), (5, 0), (9, 255)] {
        assert_eq!(&first.rgba[offset(x, 1)..][..4], &[gray, gray, gray, 255]);
    }
    let initial = first.rgba.to_vec();
    window.frame_submitted()?;
    for step in 1..=2 {
        window.event(WindowEvent::FrameReady(Duration::from_millis(8 * step)))?;
        let frame = window.frame(size, scale)?;
        let rect = frame.damage.bounds().unwrap();
        assert!(rect.left > 0 && rect.top > 0);
        if step == 1 {
            assert_eq!(&frame.rgba[offset(15, 9)..][..4], &[255, 0, 0, 255]);
        } else {
            assert_eq!(frame.rgba, initial.as_slice());
        }
        window.frame_submitted()?;
    }
    Ok(())
}

#[test]
fn transparent_window_repairs_corners_when_the_candidate_radius_changes() -> Result<()> {
    use solor::platform::{WindowBackground, WindowEvent, WindowHandler};
    use solor_render_cpu::CpuWindow;
    use std::time::Duration;

    let mut window = CpuWindow::mount_with_background(
        Ui::new(),
        component(|cx| {
            let radius = cx.signal(px(0.));
            div().child(
                div()
                    .absolute()
                    .top(px(4.))
                    .left(px(4.))
                    .size(px(24.))
                    .rounded(radius)
                    .overflow_hidden()
                    .child(div().w_full().h_full().bg(rgb(0x44bb99)))
                    .on_frame(move |_, cx| {
                        cx.update(radius, |r| *r = if *r == px(0.) { px(10.) } else { px(0.) })
                    }),
            )
        }),
        WindowBackground::Transparent,
    )?;
    let size = DeviceSize {
        width: 48,
        height: 40,
    }
    .at_unit_scale();
    let scale = RasterScale(1.5);
    for (step, alpha) in [255, 0, 255].into_iter().enumerate() {
        if step > 0 {
            window.event(WindowEvent::FrameReady(Duration::from_millis(
                8 * step as u64,
            )))?;
        }
        let frame = window.frame(size, scale)?;
        let pixel_alpha = |x, y| frame.rgba[(y * frame.size.width as usize + x) * 4 + 3];
        assert_eq!(pixel_alpha(6usize, 6usize), alpha);
        assert_eq!(pixel_alpha(24usize, 24usize), 255);
        if step > 0 {
            assert_eq!(frame.damage.bounds().unwrap().left, 6);
        }
        window.frame_submitted()?;
    }
    Ok(())
}

#[test]
fn an_invalid_draw_does_not_abort_pixel_repair_or_hide_its_siblings() -> Result<()> {
    use solor::{
        DisplayImage, ImageAsset, ImageFill, ImageSurface, image,
        layout::Size,
        platform::{ViewRenderer, WindowBackground},
        rgba,
    };
    use solor_render_cpu::CpuRenderer;
    use std::sync::Arc;

    struct Unreadable;

    impl ImageSurface for Unreadable {
        fn dimensions(&self) -> DeviceSize {
            DeviceSize {
                width: 1,
                height: 1,
            }
        }

        fn readback(&self) -> Result<&ImageAsset> {
            anyhow::bail!("readback unavailable");
        }
    }

    let mut ui = Ui::new();
    let invalid = ui.context().signal(false);
    let sibling = ui.context().signal(rgb(0x00ff00));
    let view = ui.mount(component(move |_| {
        let unreadable = DisplayImage::Surface(Arc::new(Unreadable));
        div()
            .flex_row()
            .child(div().size(px(8.)).paint(move |cx| {
                let width = if *cx.read(invalid)? { px(-8.) } else { px(8.) };
                cx.fill(
                    Size {
                        width,
                        height: px(8.),
                    },
                    rgba(0xff000066),
                );
                Ok(())
            }))
            .child(image(ImageFill::from(&unreadable)).size(px(8.)))
            .child(div().size(px(8.)).bg(sibling))
    }))?;
    let size = DeviceSize {
        width: 24,
        height: 8,
    }
    .at_unit_scale();
    let scale = RasterScale::ONE;
    ui.flush()?;
    ui.layout(view, size)?;
    let mut renderer = CpuRenderer::from(WindowBackground::Opaque);
    let before = renderer.render(ui.record_frame(view)?, size, scale, false)?;
    assert_eq!(before.rgba.as_chunks::<4>().0[20], [0, 255, 0, 255]);

    ui.context().set(invalid, true)?;
    ui.context().set(sibling, rgb(0x0000ff))?;
    ui.flush()?;
    let after = renderer.render(ui.record_frame(view)?, size, scale, false)?;
    let row = &after.rgba.as_chunks::<4>().0[..24];
    assert_eq!(row[4], [255; 4]);
    assert_eq!(row[12], [255; 4]);
    assert_eq!(row[20], [0, 0, 255, 255]);
    Ok(())
}

#[test]
fn text_edits_reuse_stationary_paint_and_refresh_moved_or_clipped_content() -> Result<()> {
    use solor::text::{TextInputEvent, TextInputState};
    use std::rc::Rc;

    let font = include_bytes!("../../../fixtures/fonts/NotoSansCJKsc-fixture.otf");
    let mut ui = Ui::with_font(font.to_vec())?;
    let input = ui.context().signal(TextInputState::new("Aa"));
    let left = ui.context().signal(px(0.));
    let width = ui.context().signal(px(40.));
    let scene = |calls: Rc<Cell<usize>>| {
        component(move |_| {
            div()
                .flex_col()
                .items_start()
                .child(
                    div()
                        .w_full()
                        .h(px(32.))
                        .auto_focus()
                        .text_input(input)
                        .child(text(input).w_full()),
                )
                .child(
                    div()
                        .relative()
                        .left(left)
                        .w(width)
                        .h(px(16.))
                        .items_start()
                        .rounded(px(5.))
                        .overflow_hidden()
                        .child(
                            div()
                                .w(px(80.))
                                .h(px(16.))
                                .flex_shrink(0.)
                                .paint(move |cx| {
                                    calls.set(calls.get() + 1);
                                    cx.fill(cx.size, rgb(0x349876));
                                    Ok(())
                                }),
                        ),
                )
        })
    };
    let calls = Rc::new(Cell::new(0));
    let view = ui.mount(scene(calls.clone()))?;
    let size = DeviceSize {
        width: 200,
        height: 100,
    };
    let render = |ui: &mut Ui, view| -> Result<Surface> {
        ui.flush()?;
        ui.layout(view, size.at_unit_scale())?;
        Ok(Surface::draw_view(
            &ui.record_frame(view)?,
            size,
            RasterScale::ONE,
        )?)
    };
    render(&mut ui, view)?;
    assert_eq!(calls.get(), 1);
    assert!(ui.dispatch_text_input(view, TextInputEvent::Commit("b".into()))?);
    for (x, width_px, expected_calls) in [(0., 40., 1), (8., 40., 2), (8., 28., 3)] {
        ui.context().set(left, px(x))?;
        ui.context().set(width, px(width_px))?;
        let retained = render(&mut ui, view)?;
        assert_eq!(calls.get(), expected_calls);
        let fresh = ui.mount(scene(Rc::default()))?;
        let reference = render(&mut ui, fresh)?;
        assert!(retained.rgba == reference.rgba);
        ui.unmount(fresh)?;
    }
    Ok(())
}
