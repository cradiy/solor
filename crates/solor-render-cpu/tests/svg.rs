//! Pixel and layout contracts for retained SVG artwork.
use anyhow::Result;
use solor::{
    Styled, SvgAsset, Ui, component, div,
    layout::{Origin, Size},
    percent, px,
    raster::RasterScale,
    rem, rgb, rgba,
    style::{ObjectFit, Property, Transform},
    svg,
};
use solor_render_cpu::pixels::Surface;

const ART: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="4 2 16 8" width="16" height="8">
  <defs><linearGradient id="g"><stop stop-color="red"/><stop offset="1" stop-color="blue"/></linearGradient></defs>
  <path fill="url(#g)" d="M4 2h8v8H4z"/>
  <path fill="none" stroke="lime" stroke-opacity=".5" stroke-width="4" d="M12 6h8"/>
</svg>"##;

fn pixel(surface: &Surface, x: usize, y: usize) -> &[u8] {
    let index = (y * surface.size.width as usize + x) * 4;
    &surface.rgba[index..index + 4]
}

#[test]
fn inherited_mask_and_source_colors_survive_repaint_and_unmount() -> Result<()> {
    assert!(SvgAsset::from_bytes(b"<svg").is_err());
    let asset = SvgAsset::from_bytes(ART)?;
    let mut ui = Ui::new();
    let ink = ui.context().signal(rgba(0x0000ff80));
    let custom_asset = asset.clone();
    let canvas = ui.mount(component(move |_| {
        div().text_color(ink).paint(move |cx| {
            let tile = Size {
                width: px(16.),
                height: px(12.),
            };
            cx.paint_svg(Origin::default(), tile, &custom_asset, cx.text_color()?)?;
            cx.paint_color_svg(
                Origin {
                    x: tile.width,
                    y: px(0.),
                },
                tile,
                &custom_asset,
            )
        })
    }))?;
    let view = ui.mount(component(move |_| {
        div()
            .flex_row()
            .items_start()
            .text_color(ink)
            .child(svg(asset.clone()).w(px(16.)).h(px(12.)))
            .child(svg(asset).preserve_colors().w(px(16.)).h(px(12.)))
    }))?;
    let size = Size {
        width: px(32.0),
        height: px(12.0),
    };
    ui.layout(view, size)?;
    ui.layout(canvas, size)?;
    let before = ui.record_frame(view)?;
    let canvas_before = ui.record_frame(canvas)?;
    ui.context().set(ink, rgb(0xff0000))?;
    ui.flush()?;
    let after = ui.record_frame(view)?;
    let canvas_after = ui.record_frame(canvas)?;
    ui.unmount(view)?;
    ui.unmount(canvas)?;
    for scale in [RasterScale::ONE, RasterScale(1.5), RasterScale(2.0)] {
        let physical = scale.buffer_size(size)?;
        let original = Surface::draw_view(&before, physical, scale)?;
        let changed = Surface::draw_view(&after, physical, scale)?;
        assert_eq!(
            Surface::draw_view(&canvas_before, physical, scale)?.rgba,
            original.rgba
        );
        assert_eq!(
            Surface::draw_view(&canvas_after, physical, scale)?.rgba,
            changed.rgba
        );
        let at = |v: usize| (v as f64 * scale.0) as usize;
        assert_eq!(pixel(&original, at(2), at(6)), [127, 127, 255, 255]);
        assert_eq!(pixel(&changed, at(2), at(6)), [255, 0, 0, 255]);
        assert_eq!(pixel(&changed, at(12), at(6)), [255, 127, 127, 255]);
        assert_eq!(pixel(&changed, at(12), at(1)), [255; 4]);
        let red = pixel(&changed, at(17), at(6));
        let blue = pixel(&changed, at(23), at(6));
        assert!(red[0] > red[2] && blue[2] > blue[0]);
        assert_eq!(pixel(&changed, at(29), at(6)), [127, 255, 127, 255]);
        assert_eq!(
            pixel(&original, at(29), at(6)),
            pixel(&changed, at(29), at(6))
        );
    }
    Ok(())
}

#[test]
fn fit_and_position_use_the_padded_content_box_and_view_rem() -> Result<()> {
    let asset = SvgAsset::from_bytes(ART)?;
    let mut ui = Ui::new();
    let fit = ui.context().signal(ObjectFit::Contain);
    let view = ui.mount_with_rem_size(
        component(move |_| {
            div().items_start().child(
                svg(asset)
                    .size(px(12.0))
                    .p(px(2.0))
                    .object_fit(fit)
                    .object_position_x(percent(100.0))
                    .object_position_y(rem(0.5)),
            )
        }),
        px(4.0),
    )?;
    let size = Size {
        width: px(20.0),
        height: px(20.0),
    };
    let scale = RasterScale(1.5);
    ui.layout(view, size)?;
    let draw = |ui: &Ui| -> Result<_> {
        Ok(Surface::draw_view(
            &ui.record_frame(view)?,
            scale.buffer_size(size)?,
            scale,
        )?)
    };
    let contained = draw(&ui)?;
    assert_eq!(pixel(&contained, 4, 6), [0, 0, 0, 255]);
    assert_eq!(pixel(&contained, 4, 5), [255; 4]);
    ui.context().set(fit, ObjectFit::Cover)?;
    ui.flush()?;
    ui.layout(view, size)?;
    let covered = draw(&ui)?;
    assert_eq!(pixel(&covered, 4, 6), [255; 4]);
    assert_eq!(pixel(&covered, 4, 12), [127, 127, 127, 255]);
    assert_eq!(pixel(&covered, 2, 12), [255; 4]);
    assert_eq!(pixel(&covered, 15, 12), [255; 4]);
    Ok(())
}

#[test]
fn rounded_svg_clips_the_content_box_before_the_ancestor_crop() -> Result<()> {
    let asset = SvgAsset::from_bytes(br#"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="12"><rect width="32" height="12" fill="red" fill-opacity=".5"/></svg>"#)?;
    let mut ui = Ui::new();
    let radius = ui.context().signal(px(0.));
    fn tile<T: Styled>(node: T, radius: solor::Signal<solor::Pixels>) -> T {
        node.absolute()
            .left(px(-2.))
            .size(px(12.))
            .rounded_tl(radius)
            .rounded_br(px(4.))
    }
    fn crop(child: impl solor::IntoElement) -> solor::Div {
        div()
            .p(px(4.))
            .child(div().size(px(12.)).overflow_hidden().child(child))
    }
    let size = Size {
        width: px(24.),
        height: px(20.),
    };
    let scale = RasterScale(1.5);
    for original_colors in [false, true] {
        let asset = asset.clone();
        let art = ui.mount(component(move |_| {
            let node = svg(asset)
                .object_fit(ObjectFit::Cover)
                .object_position_x(percent(100.));
            let node = if original_colors {
                node.preserve_colors()
            } else {
                node.text_color(rgb(0x00ff00))
            };
            crop(tile(node, radius))
        }))?;
        let reference = ui.mount(component(move |_| {
            let color = if original_colors {
                rgba(0xff000080)
            } else {
                rgba(0x00ff0080)
            };
            crop(tile(div().bg(color), radius))
        }))?;
        for r in [0., 8.] {
            ui.context().set(radius, px(r))?;
            ui.flush()?;
            let mut render = |view| -> Result<Surface> {
                ui.layout(view, size)?;
                Ok(Surface::draw_view(
                    &ui.record_frame(view)?,
                    scale.buffer_size(size)?,
                    scale,
                )?)
            };
            let actual = render(art)?;
            let expected = render(reference)?;
            assert_ne!(pixel(&expected, 12, 15), [255; 4]);
            assert_eq!(actual.rgba, expected.rgba);
        }
    }
    Ok(())
}

#[test]
fn a_single_explicit_dimension_sizes_the_padded_svg_by_its_content_ratio() -> Result<()> {
    let asset = SvgAsset::from_bytes(ART)?;
    let mut ui = Ui::new();
    let view = ui.mount(component(move |_| {
        div()
            .items_start()
            .child(svg(asset.clone()).p(px(2.0)).h(px(12.0)))
            .child(svg(asset).p(px(2.0)).w(px(28.0)))
    }))?;
    ui.layout(
        view,
        Size {
            width: px(80.0),
            height: px(80.0),
        },
    )?;
    let sizes: Vec<_> = ui
        .children(view, ui.root(view)?)?
        .map(|id| ui.geometry(view, id).unwrap().metrics.size)
        .collect();
    assert_eq!(
        sizes,
        [
            Size {
                width: px(20.0),
                height: px(12.0)
            },
            Size {
                width: px(28.0),
                height: px(16.0)
            },
        ]
    );
    Ok(())
}

#[test]
fn a_window_repairs_only_the_tinted_icon_on_a_transparent_background() -> Result<()> {
    use solor::platform::{WindowBackground, WindowEvent, WindowHandler};
    use solor::raster::Clip;
    use solor_render_cpu::CpuWindow;

    let asset = SvgAsset::from_bytes(ART)?;
    let mut window = CpuWindow::mount_with_background(
        Ui::new(),
        component(move |cx| {
            let ink = cx.signal(rgb(0xff0000));
            div()
                .flex_row()
                .items_start()
                .on_frame(move |_, cx| cx.set(ink, rgba(0x0000ff80)))
                .text_color(ink)
                .child(svg(asset.clone()).rounded_tl(px(5.)))
                .child(svg(asset).preserve_colors())
        }),
        WindowBackground::Transparent,
    )?;
    let size = Size {
        width: px(32.0),
        height: px(12.0),
    };
    let scale = RasterScale(1.5);
    let before = window.frame(size, scale)?.rgba.to_vec();
    window.frame_submitted()?;
    window.event(WindowEvent::FrameReady(std::time::Duration::ZERO))?;
    let updated = window.frame(size, scale)?;
    assert_eq!(
        updated.damage.bounds(),
        Some(Clip {
            left: 0,
            top: 0,
            right: 24,
            bottom: 12
        })
    );
    let row = 6 * 48 * 4;
    assert_eq!(&updated.rgba[..4], &[0; 4]);
    assert_eq!(&updated.rgba[row + 18 * 4..row + 19 * 4], [0, 0, 64, 64]);
    assert_eq!(&updated.rgba[row + 42 * 4..row + 43 * 4], [0, 128, 0, 128]);
    assert_eq!(
        &updated.rgba[row + 24 * 4..row + 48 * 4],
        &before[row + 24 * 4..row + 48 * 4]
    );
    Ok(())
}

#[test]
fn bound_artwork_updates_pixels_and_only_remeasures_for_a_new_viewport() -> Result<()> {
    let artwork = |width: u32, x: u32, color: &str| {
        SvgAsset::from_bytes(format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="8"><rect x="{x}" width="4" height="8" fill="{color}"/></svg>"#
        ).as_bytes())
    };
    let mut ui = Ui::new();
    let pose = ui.context().signal(artwork(8, 0, "red")?);
    let view = ui.mount(component(|_| {
        div()
            .items_start()
            .text_color(rgb(0x00ff00))
            .child(svg(pose))
            .child(svg(pose).preserve_colors())
    }))?;
    let viewport = Size {
        width: px(32.),
        height: px(32.),
    };
    ui.layout(view, viewport)?;
    let root = ui.root(view)?;
    let nodes = ui.children(view, root)?.collect::<Vec<_>>();
    let original = ui.record_frame(view)?;

    ui.context().set(pose, artwork(8, 4, "blue")?)?;
    ui.flush()?;
    assert_eq!(ui.layout(view, viewport)?, 0);
    let updated = ui.record_frame(view)?;
    for (frame, inside, outside, color) in [
        (&original, 2, 6, [255, 0, 0, 255]),
        (&updated, 6, 2, [0, 0, 255, 255]),
    ] {
        let scale = RasterScale::ONE;
        let surface = Surface::draw_view(frame, scale.buffer_size(viewport)?, scale)?;
        assert_eq!(pixel(&surface, inside, 3), [0, 255, 0, 255]);
        assert_eq!(pixel(&surface, inside, 11), color);
        assert_eq!(pixel(&surface, outside, 3), [255; 4]);
    }

    ui.context().set(pose, artwork(16, 8, "red")?)?;
    ui.flush()?;
    assert!(ui.layout(view, viewport)? > 0);
    assert_eq!(ui.children(view, root)?.collect::<Vec<_>>(), nodes);
    for id in nodes {
        assert_eq!(ui.geometry(view, id).unwrap().metrics.size.width, px(16.));
    }
    Ok(())
}

const HAIRLINE: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64">
    <rect x="31" width="1" height="64" fill="red"/></svg>"#;

#[test]
fn releasing_zoom_restores_one_pixel_details_without_a_layout_change() -> Result<()> {
    use solor::platform::{ViewRenderer, WindowBackground};
    use solor_render_cpu::CpuRenderer;
    let asset = SvgAsset::from_bytes(HAIRLINE)?;
    let size = asset.size();
    let mut ui = Ui::new();
    let image = ui.context().signal(asset.clone().with_zoom_preview(true));
    let view = ui.mount(component(|_| svg(image).preserve_colors()))?;
    ui.layout(view, size)?;
    let mut renderer = CpuRenderer::from(WindowBackground::Transparent);
    let preview = renderer.render(ui.record_frame(view)?, size, RasterScale::ONE, false)?;
    assert!((1..255).contains(&preview.rgba[31 * 4 + 3]));
    ui.context().set(image, asset)?;
    ui.flush()?;
    assert_eq!(ui.layout(view, size)?, 0);
    let exact = renderer.render(ui.record_frame(view)?, size, RasterScale::ONE, false)?;
    assert_eq!(&exact.rgba[31 * 4..33 * 4], &[255, 0, 0, 255, 0, 0, 0, 0]);
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
fn zoom_host() -> (std::task::Waker, std::sync::mpsc::Receiver<()>) {
    use std::{
        sync::{Arc, mpsc},
        task::{Wake, Waker},
    };

    struct Host(mpsc::Sender<()>);
    impl Wake for Host {
        fn wake(self: Arc<Self>) {
            let _ = self.0.send(());
        }
    }
    let (tx, rx) = mpsc::channel();
    (Waker::from(Arc::new(Host(tx))), rx)
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn zoom_release_reuses_cached_color_and_refines_new_masks_and_icons_together() -> Result<()> {
    use solor::platform::{WindowBackground, WindowHandler};
    use solor_render_cpu::CpuWindow;

    let (host, rx) = zoom_host();
    let icon = SvgAsset::from_bytes(HAIRLINE)?;
    let other = SvgAsset::from_bytes(HAIRLINE)?;
    let size = icon.size();
    let viewport = Size {
        width: px(192.),
        height: size.height,
    };
    let mut ui = Ui::new();
    let state = ui.context().signal((false, false));
    let mut window = CpuWindow::mount_with_background(
        ui,
        component(move |_| {
            div().paint(move |cx| {
                let (preview, more) = *cx.read(state)?;
                let icon = icon.clone().with_zoom_preview(preview);
                let at = |x| Origin {
                    x: px(x),
                    y: px(0.),
                };
                cx.paint_color_svg(at(0.), size, &icon)?;
                if more {
                    cx.paint_svg(at(64.), size, &icon, rgb(0x00ff00))?;
                    cx.paint_color_svg(at(128.), size, &other.clone().with_zoom_preview(preview))?;
                }
                Ok(())
            })
        }),
        WindowBackground::Transparent,
    )?;
    window.poll_tasks(&host)?;
    window.frame(viewport, RasterScale::ONE)?;
    window.frame_submitted()?;
    window.context().set(state, (true, true))?;
    let preview = window.frame(viewport, RasterScale::ONE)?.rgba.to_vec();
    window.frame_submitted()?;
    window.context().set(state, (false, true))?;
    let release = window.frame(viewport, RasterScale::ONE)?;
    assert_eq!(&release.rgba[31 * 4..32 * 4], &[255, 0, 0, 255]);
    assert_eq!(&release.rgba[64 * 4..192 * 4], &preview[64 * 4..192 * 4]);
    window.frame_submitted()?;
    while window.next_redraw().is_none() {
        rx.recv_timeout(std::time::Duration::from_secs(5))?;
        window.poll_tasks(&host)?;
    }
    let refined = window.frame(viewport, RasterScale::ONE)?;
    assert_eq!(&refined.rgba[95 * 4..96 * 4], &[0, 255, 0, 255]);
    assert_eq!(&refined.rgba[159 * 4..160 * 4], &[255, 0, 0, 255]);
    window.frame_submitted()?;
    assert!(window.next_redraw().is_none());
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn zoom_release_keeps_the_preview_until_the_latest_crop_wakes_the_window() -> Result<()> {
    use solor::platform::{WindowBackground, WindowHandler};
    use solor_render_cpu::CpuWindow;
    use std::time::Duration;

    let (host, rx) = zoom_host();
    let image = SvgAsset::from_bytes(HAIRLINE)?;
    let size = image.size();
    let mut ui = Ui::new();
    let state = ui.context().signal((true, false));
    let mut window = CpuWindow::mount_with_background(
        ui,
        component(move |_| {
            div().paint(move |cx| {
                let (preview, moved) = *cx.read(state)?;
                let art = image.clone().with_zoom_preview(preview);
                if moved {
                    cx.paint_svg(
                        Origin {
                            x: px(-8.),
                            y: px(0.),
                        },
                        size,
                        &art,
                        rgb(0x00ff00),
                    )
                } else {
                    cx.paint_color_svg(Origin::default(), size, &art)
                }
            })
        }),
        WindowBackground::Transparent,
    )?;
    window.poll_tasks(&host)?;
    for moved in [false, true] {
        window.context().set(state, (true, moved))?;
        let preview = window.frame(size, RasterScale::ONE)?.rgba.to_vec();
        window.frame_submitted()?;
        window.context().set(state, (false, moved))?;
        let release = window.frame(size, RasterScale::ONE)?;
        assert_eq!(release.rgba, preview);
        assert!(release.damage.is_empty());
        window.frame_submitted()?;
        while window.next_redraw().is_none() {
            rx.recv_timeout(Duration::from_secs(5))?;
            window.poll_tasks(&host)?;
        }
        // Supersede the first completed raster before the host can present it.
    }
    let exact = window.frame(size, RasterScale::ONE)?;
    assert_eq!(&exact.rgba[23 * 4..25 * 4], &[0, 255, 0, 255, 0, 0, 0, 0]);
    assert_eq!(&exact.rgba[31 * 4..32 * 4], &[0; 4]);
    window.frame_submitted()?;
    assert!(window.next_redraw().is_none());
    Ok(())
}

#[test]
fn transformed_svg_direct_blit_matches_zoom_and_pan() -> Result<()> {
    let split = SvgAsset::from_bytes(
        br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" width="16" height="16">
  <rect x="0" y="0" width="8" height="16" fill="#ff0000"/>
  <rect x="8" y="0" width="8" height="16" fill="#0000ff"/>
</svg>"##,
    )?;
    let mut ui = Ui::new();
    let xform_state = ui.context().signal((1.0_f32, 0.0_f32));
    let view = ui.mount(component(move |_| {
        let xf = Property::from_signal(xform_state, |&(z, px_x)| {
            std::rc::Rc::from([
                Transform::Translate(px(px_x).into(), px(0.0).into()),
                Transform::Scale(z, z),
            ])
        });
        div()
            .w(px(32.0))
            .h(px(32.0))
            .p(px(8.0))
            .overflow_hidden()
            .child(
                div().w(px(16.0)).h(px(16.0)).transform(xf).child(
                    div()
                        .w(px(16.0))
                        .h(px(16.0))
                        .overflow_hidden()
                        .child(svg(split.clone()).preserve_colors().w(px(16.0)).h(px(16.0))),
                ),
            )
    }))?;

    let viewport = Size {
        width: px(32.0),
        height: px(32.0),
    };
    let scale = RasterScale::ONE;
    let buf = scale.buffer_size(viewport)?;

    // 1x centered fit: SVG sits at [8..24, 8..24]; left half red, right half blue.
    ui.flush()?;
    ui.layout(view, viewport)?;
    let frame_1x = ui.record_frame(view)?;
    let surf_1x = Surface::draw_view(&frame_1x, buf, scale)?;
    assert_eq!(pixel(&surf_1x, 10, 16), [255, 0, 0, 255]);
    assert_eq!(pixel(&surf_1x, 21, 16), [0, 0, 255, 255]);

    // 2x centered zoom: SVG expands to [0..32, 0..32]; red [0..16), blue [16..32).
    ui.context().set(xform_state, (2.0, 0.0))?;
    ui.flush()?;
    ui.layout(view, viewport)?;
    let frame_2x = ui.record_frame(view)?;
    let surf_2x = Surface::draw_view(&frame_2x, buf, scale)?;
    assert_eq!(pixel(&surf_2x, 2, 16), [255, 0, 0, 255]);
    assert_eq!(pixel(&surf_2x, 20, 16), [0, 0, 255, 255]);

    // 2x zoom + +8px pan right: red moves to [8..24), blue [24..32).
    ui.context().set(xform_state, (2.0, 8.0))?;
    ui.flush()?;
    ui.layout(view, viewport)?;
    let frame_pan = ui.record_frame(view)?;
    let surf_pan = Surface::draw_view(&frame_pan, buf, scale)?;
    assert_eq!(pixel(&surf_pan, 2, 16), [255, 255, 255, 255]);
    assert_eq!(pixel(&surf_pan, 10, 16), [255, 0, 0, 255]);
    assert_eq!(pixel(&surf_pan, 20, 16), [255, 0, 0, 255]);
    assert_eq!(pixel(&surf_pan, 28, 16), [0, 0, 255, 255]);

    Ok(())
}
