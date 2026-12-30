//! Compare both renderers on a clipped, translucent paint stack.
use anyhow::Result;
use solor::{
    EffectShader, Styled, Ui, ViewFrame, color_stop, component, div,
    layout::{Origin, Size},
    linear_gradient, px,
    raster::{DeviceSize, RasterScale},
    rgb, rgba,
};
use solor_render_cpu::pixels::Surface;
use solor_render_gpu::Renderer;

fn scene(phase: f32) -> Result<(Size, ViewFrame)> {
    let gradient = linear_gradient(
        114.,
        [
            color_stop(rgb(0x18364e), 0.),
            color_stop(rgba(0xe696a0bb), 0.38),
            color_stop(rgb(0xf8eeb5), 1.),
        ],
    )?;
    let shader = EffectShader::wgsl(
        "fn effect(uv: vec2f, t: f32, size: vec2f) -> vec4f {
            let axes = select(uv, 1.0 - uv, uv >= vec2f(t));
            let inside = all((uv >= vec2f(t * 0.5)) & (uv < vec2f(0.93)));
            if inside && uv.y < t { return vec4f(t, axes.yx, 0.48); }
            var color = vec4f(axes, t, 0.67);
            if inside { color.b *= uv.y; } else { color.a = 0.5; }
            return color;
        }",
    )?;
    let size = |w, h| Size {
        width: px(w),
        height: px(h),
    };
    let at = |x, y| Origin { x: px(x), y: px(y) };
    let mut ui = Ui::new();
    let view = ui.mount(component(move |_| {
        div().w_full().h_full().paint(move |cx| {
            cx.fill(cx.size, gradient.clone());
            cx.fill_rounded_rect(at(4., 5.), size(35., 20.), px(6.), rgba(0x2b6fb583))?;
            cx.with_clip(at(24.36, 12.75), size(34., 30.), |cx| {
                cx.fill_rounded_rect(
                    at(17., 8.),
                    size(34., 22.),
                    px(3.),
                    shader.with_params(phase),
                )
            })
        })
    }))?;
    let logical = size(64., 48.);
    ui.layout(view, logical)?;
    Ok((logical, ui.record_frame(view)?))
}

fn pixels(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &mut Renderer,
    frame: &ViewFrame,
    size: DeviceSize,
    scale: RasterScale,
) -> Result<Vec<u8>> {
    pixels_with_clear(
        device,
        queue,
        renderer,
        frame,
        size,
        scale,
        wgpu::Color::WHITE,
    )
}

fn pixels_with_clear(
    device: &wgpu::Device,
    _queue: &wgpu::Queue,
    renderer: &mut Renderer,
    frame: &ViewFrame,
    size: DeviceSize,
    scale: RasterScale,
    clear: wgpu::Color,
) -> Result<Vec<u8>> {
    let (send, recv) = std::sync::mpsc::channel();
    let index = renderer.capture(frame, size, scale, clear, move |result| {
        let _ = send.send(result);
    })?;
    device.poll(wgpu::PollType::Wait {
        submission_index: Some(index),
        timeout: None,
    })?;
    let pixels = recv.recv()??;
    assert_eq!(pixels.len(), size.width as usize * size.height as usize * 4);
    Ok(pixels)
}

#[test]
#[ignore = "requires a GPU adapter"]
fn ordered_fills_match_cpu_across_scales() -> Result<()> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
    let mut renderer = Renderer::new(&device, &queue, wgpu::TextureFormat::Rgba8Unorm)?;
    for phase in [0.15, 0.85] {
        let (size, frame) = scene(phase)?;
        for scale in [1., 1.25, 2.].map(RasterScale) {
            let physical = scale.buffer_size(size)?;
            let cpu = Surface::draw_view(&frame, physical, scale)?;
            let gpu = pixels(&device, &queue, &mut renderer, &frame, physical, scale)?;
            let errors: Vec<_> = cpu
                .rgba
                .iter()
                .zip(&gpu)
                .map(|(c, g)| c.abs_diff(*g))
                .collect();
            let max = errors.iter().max().copied().unwrap();
            let above_two = errors.iter().filter(|e| **e > 2).count();
            eprintln!(
                "scale={} max={max} above_two={above_two}/{}",
                scale.0,
                errors.len()
            );
            assert!(max <= 16 && above_two * 500 < errors.len());
        }
    }
    draw_gpu_only_effect(&device, &queue, &mut renderer)?;
    compare_shadows(&device, &queue, &mut renderer)?;
    compare_backdrop_blur(&device, &queue, &mut renderer)?;
    check_rotated_glass(&device, &queue, &mut renderer)?;
    check_progressive_blur(&device, &queue, &mut renderer)?;
    check_pixelate(&device, &queue, &mut renderer)?;
    check_bloom(&device, &queue, &mut renderer)?;
    check_offscreen_backdrop(&device, &queue, &mut renderer)?;
    check_linear_input_sampling(&device, &queue, &mut renderer)?;
    check_downsampled_backdrop(&device, &queue, &mut renderer)?;
    check_backdrop_effects(&device, &queue, &mut renderer)?;
    compare_rounded_subtree(&device, &queue, &mut renderer)?;
    compare_groups(&device, &queue, &mut renderer)?;
    compare_resizing_mask(&device, &queue, &mut renderer)?;
    check_chromatic_aberration(&device, &queue, &mut renderer)?;
    check_wave(&device, &queue, &mut renderer)?;
    check_image_drift(&device, &queue, &mut renderer)?;
    check_native_glow(&device, &queue, &mut renderer)?;
    check_blended_glow(&device, &queue, &mut renderer)?;
    check_contour_glow(&device, &queue, &mut renderer)?;
    check_chained_pair(&device, &queue, &mut renderer)?;
    check_pixelated_pair(&device, &queue, &mut renderer)?;
    compare_alpha_masks(&device, &queue, &mut renderer)?;
    compare_mounted_path_mask(&device, &queue, &mut renderer)?;
    compare_transparent_blending(&device, &queue, &mut renderer)?;
    compare_paths(&device, &queue, &mut renderer)?;
    compare_borders(&device, &queue, &mut renderer)?;
    compare_patterns(&device, &queue, &mut renderer)?;
    compare_gradients(&device, &queue, &mut renderer)?;
    compare_replaced_images(&device, &queue, &mut renderer)?;
    compare_magnified_fills(&device, &queue, &mut renderer)?;
    compare_text(&device, &queue, &mut renderer)?;
    check_timed_text(&device, &queue, &mut renderer)?;
    check_text_pair(&device, &queue, &mut renderer)?;
    compare_text_runs(&device, &queue, &mut renderer)?;
    compare_host_text(&device, &queue, &mut renderer)?;
    compare_svg(&device, &queue, &mut renderer)?;
    compare_scrolling_svg(&device, &queue, &mut renderer)?;
    check_svg_path_preview(&device, &queue, &mut renderer)?;
    check_svg_pair(&device, &queue, &mut renderer)?;
    let mut bgra = Renderer::new(&device, &queue, wgpu::TextureFormat::Bgra8Unorm)?;
    compare_transparent_blending(&device, &queue, &mut bgra)
}

fn draw_gpu_only_effect(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &mut Renderer,
) -> Result<()> {
    let shader = EffectShader::wgsl(
        "const palette = array(vec3f(1, 0, 0), vec3f(0, 1, 0), vec3f(0, 0, 1));
         fn solor_paint(column: u32) -> vec3f {
             var color = vec3f(0);
             for (var i = 0u; i <= column; i++) { color += palette[i]; }
             return color;
         }
         fn effect(uv: vec2f, p: vec4f, size: vec2f) -> vec4f {
             return vec4f(solor_paint(u32(uv.x * size.x)) * p.rgb, p.a);
         }",
    )?;
    let mut ui = Ui::new();
    let view = ui.mount(component(move |_| {
        div().w_full().h_full().bg(shader.with_params([1.; 4]))
    }))?;
    let size = DeviceSize {
        width: 3,
        height: 1,
    };
    let scale = RasterScale(1.);
    ui.layout(view, size.at_unit_scale())?;
    let frame = ui.record_frame(view)?;
    let cpu = Surface::draw_view(&frame, size, scale)?;
    assert_eq!(cpu.rgba.as_slice(), &[255; 12]);
    assert_eq!(
        pixels(device, queue, renderer, &frame, size, scale)?,
        [255, 0, 0, 255, 255, 255, 0, 255, 255, 255, 255, 255]
    );
    Ok(())
}

fn compare_shadows(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &mut Renderer,
) -> Result<()> {
    use solor::style::BoxShadow;
    let card = |x, y| {
        div()
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(24.5))
            .h(px(20.25))
            .rounded_tr(px(9.))
            .rounded_br(px(6.5))
            .rounded_bl(px(3.5))
    };
    let mut ui = Ui::new();
    let border = ui.context().signal(rgb(0x763955));
    let shadows = |color| {
        std::rc::Rc::<[BoxShadow]>::from([
            BoxShadow::new(px(6.5), px(4.), color).spread(px(-2.)),
            BoxShadow::new(px(-3.5), px(2.), rgba(0x463f64b0))
                .spread(px(1.25))
                .inset(),
        ])
    };
    let shadow = ui.context().signal(shadows(rgb(0x2d7253)));
    let scene = move || {
        div().w_full().h_full().bg(rgb(0xf2ecdc)).child(
            div()
                .absolute()
                .left(px(4.))
                .top(px(3.))
                .w(px(61.))
                .h(px(44.))
                .overflow_hidden()
                .child(
                    card(2.25, 3.5).shadow([
                        BoxShadow::new(px(-2.), px(3.5), rgba(0x263b7dcc))
                            .blur(px(5.25))
                            .spread(px(2.)),
                        BoxShadow::new(px(3.), px(-1.75), rgba(0xce533cbf))
                            .blur(px(2.5))
                            .spread(px(-1.))
                            .inset(),
                    ]),
                )
                .child(
                    card(31.5, 5.25)
                        .shadow(shadow)
                        .border(px(2.))
                        .border_color(border),
                )
                .child(
                    card(23., 31.).shadow([BoxShadow::new(px(2.), px(0.), rgba(0x16345590))
                        .spread(px(16.))
                        .inset()]),
                ),
        )
    };
    let reference = ui.mount(component(move |_| scene()))?;
    let pair = ui.mount(component(move |_| {
        solor::layer_pair(
            "fn compose(uv: vec2f, p: vec4f, size: vec2f) -> vec4f { return sample_first(uv); }",
            [0.; 4],
            scene(),
            div(),
        )
    }))?;
    let logical = DeviceSize {
        width: 70,
        height: 50,
    }
    .at_unit_scale();
    ui.layout(reference, logical)?;
    ui.layout(pair, logical)?;
    for scale in [1., 1.25, 2.].map(RasterScale) {
        let size = scale.buffer_size(logical)?;
        for (edge, shade) in [
            (0x763955, 0x2d7253),
            (0x112288, 0x2d7253),
            (0x112288, 0xdd6622),
        ] {
            ui.context().set(border, rgb(edge))?;
            ui.context().set(shadow, shadows(rgb(shade)))?;
            ui.flush()?;
            let cpu = Surface::draw_view(&ui.record_frame(reference)?, size, scale)?;
            let gpu = pixels(
                device,
                queue,
                renderer,
                &ui.record_frame(pair)?,
                size,
                scale,
            )?;
            for (offset, (&c, &g)) in cpu.rgba.iter().zip(&gpu).enumerate() {
                assert!(
                    c.abs_diff(g) <= 2,
                    "shadow scale {}, byte {offset}: {c} / {g}",
                    scale.0
                );
            }
        }
    }
    Ok(())
}

fn compare_backdrop_blur(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &mut Renderer,
) -> Result<()> {
    let logical = DeviceSize {
        width: 40,
        height: 24,
    }
    .at_unit_scale();
    for (opacity, inset) in [(1., 0.), (0.55, 0.), (0.55, 12.)] {
        let mut ui = Ui::new();
        let view = ui.mount(component(move |_| {
            div().bg(rgb(0x18426a)).child(
                div()
                    .absolute()
                    .left(px(inset))
                    .top(px(inset * 0.5))
                    .w(px(40. - inset))
                    .h(px(24. - inset * 0.5))
                    .opacity(opacity)
                    .child(
                        div()
                            .absolute()
                            .left(px(5.))
                            .w(px(4.))
                            .h_full()
                            .bg(rgba(0xf68039bf)),
                    )
                    .child(
                        div()
                            .absolute()
                            .top(px(7.))
                            .h(px(5.))
                            .w_full()
                            .bg(rgba(0x41cd81aa)),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(px(1.))
                            .top(px(-2.))
                            .size(px(19.5))
                            .rounded(px(4.5))
                            .backdrop_blur(px(2.75)),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(px(10.))
                            .top(px(3.))
                            .size(px(13.))
                            .overflow_hidden()
                            .child(
                                div()
                                    .absolute()
                                    .left(px(-4.))
                                    .top(px(-2.))
                                    .size(px(22.))
                                    .backdrop_blur(px(4.5)),
                            ),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(px(12.))
                            .top(px(6.))
                            .size(px(3.))
                            .bg(rgb(0xec3058)),
                    ),
            )
        }))?;
        ui.layout(view, logical)?;
        let frame = ui.record_frame(view)?;
        for scale in [1., 1.25, 2.].map(RasterScale) {
            let physical = scale.buffer_size(logical)?;
            let cpu = Surface::draw_view(&frame, physical, scale)?;
            let gpu = pixels(device, queue, renderer, &frame, physical, scale)?;
            for (offset, (&c, &g)) in cpu.rgba.iter().zip(&gpu).enumerate() {
                assert!(
                    c.abs_diff(g) <= 2,
                    "blur at opacity {opacity}, scale {}, byte {offset}: {c} / {g}",
                    scale.0
                );
            }
        }
    }
    Ok(())
}

fn compare_groups(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &mut Renderer,
) -> Result<()> {
    let palette = linear_gradient(
        90.,
        [
            color_stop(rgba(0xd0295254), 0.),
            color_stop(rgba(0xe880259b), 0.35),
            color_stop(rgb(0x57c5bb), 1.),
        ],
    )?
    .color_space(solor::ColorSpace::Oklab);
    let map = solor::GradientMap::new(palette, 0.72)?;
    let mut ui = Ui::new();
    let size = |w, h| Size {
        width: px(w),
        height: px(h),
    };
    let at = |x: f32, y: f32| Origin {
        x: px(x + 37.),
        y: px(y + 21.),
    };
    let view = ui.mount(component(move |_| {
        div().w_full().h_full().paint(move |cx| {
            cx.fill(cx.size, rgb(0x293c46));
            cx.with_layer(|cx| {
                cx.fill_rect(at(-29., 5.), size(6., 8.), rgb(0xabcdef))?;
                cx.with_blend_mode(solor::BlendMode::SourceAtop, |cx| {
                    cx.fill_rect(at(-32., 5.), size(14., 8.), rgb(0xff0000))
                })
            })?;
            cx.with_opacity(0.55, |cx| {
                cx.fill_rect(at(2., 1.), size(19., 14.), rgba(0x1285e39a))?;
                cx.with_blend_mode(solor::BlendMode::Screen, |cx| {
                    cx.fill_rect(at(4., 2.), size(8., 8.), rgba(0xb349ce80))
                })?;
                cx.with_gradient_map(&map, |cx| {
                    cx.fill_rect(at(5., 5.), size(17., 11.), rgb(0xecb250))?;
                    cx.fill_rect(at(9., 1.), size(16., 10.), rgba(0x62c83582))
                })
            })?;
            cx.fill_rect(at(6., 7.), size(5., 7.), rgb(0x714c63))?;
            cx.with_opacity(0.4, |cx| {
                cx.fill_rect(at(1., 9.), size(12., 8.), rgb(0xff7540))
            })?;
            cx.fill_rect(at(-30., -15.), size(14., 10.), rgb(0x0000ff))?;
            cx.with_blend_mode(solor::BlendMode::Screen, |cx| {
                cx.fill_rect(at(-30., -15.), size(14., 10.), rgb(0xff0000))?;
                cx.fill_rect(at(-24., -15.), size(8., 10.), rgb(0x00ff00))
            })
        })
    }))?;
    let logical = size(73., 48.);
    ui.layout(view, logical)?;
    let frame = ui.record_frame(view)?;
    for scale in [1., 1.25, 2.].map(RasterScale) {
        let physical = scale.buffer_size(logical)?;
        let cpu = Surface::draw_view(&frame, physical, scale)?;
        let gpu = pixels(device, queue, renderer, &frame, physical, scale)?;
        for (x, expected) in [(9., [255, 0, 255, 255]), (15., [0, 255, 255, 255])] {
            let pixel =
                (scale.edge(8.) as usize * physical.width as usize + scale.edge(x) as usize) * 4;
            assert_eq!(gpu[pixel..pixel + 4], expected);
        }
        for (x, expected) in [(6., [41, 60, 70, 255]), (10., [255, 0, 0, 255])] {
            let pixel =
                (scale.edge(29.) as usize * physical.width as usize + scale.edge(x) as usize) * 4;
            assert_eq!(gpu[pixel..pixel + 4], expected);
        }
        for (offset, (&c, &g)) in cpu.rgba.iter().zip(&gpu).enumerate() {
            assert!(
                c.abs_diff(g) <= 2,
                "group scale {} byte {offset}: {c} / {g}",
                scale.0
            );
        }
    }
    Ok(())
}

fn compare_resizing_mask(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &mut Renderer,
) -> Result<()> {
    let mut ui = Ui::new();
    let width = ui.context().signal(71.0);
    let logical = Size {
        width: px(120.),
        height: px(72.),
    };
    let view = ui.mount(component(move |_| {
        div().w_full().h_full().paint(move |cx| {
            cx.with_alpha_mask(
                |cx| {
                    cx.fill_rounded_rect(
                        Origin {
                            x: px(6.),
                            y: px(3.),
                        },
                        Size {
                            width: px(*cx.read(width)?),
                            height: px(55.),
                        },
                        px(8.),
                        rgba(0x44aaffb0),
                    )
                },
                |cx| cx.fill_rect(Origin::default(), logical, rgba(0xdd6054b0)),
            )
        })
    }))?;
    ui.layout(view, logical)?;
    for scale in [1., 1.25, 2.].map(RasterScale) {
        let size = scale.buffer_size(logical)?;
        for w in [71., 72., 71., 72., 71., 72., 89., 71.] {
            ui.context().set(width, w)?;
            ui.flush()?;
            let frame = ui.record_frame(view)?;
            let cpu = Surface::draw_view(&frame, size, scale)?;
            let gpu = pixels(device, queue, renderer, &frame, size, scale)?;
            assert!(
                gpu.iter().zip(&cpu.rgba).all(|(a, b)| a.abs_diff(*b) <= 2),
                "width {w}, scale {}",
                scale.0
            );
        }
    }
    Ok(())
}

#[path = "../../solor-gallery/examples/backdrop_glass/glass.rs"]
mod glass;

fn check_rotated_glass(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &mut Renderer,
) -> Result<()> {
    let logical = Size {
        width: px(160.),
        height: px(128.),
    };
    for scale in [RasterScale(1.), RasterScale(1.5)] {
        let size = scale.buffer_size(logical)?;
        let density = scale.0 as f32;
        let mut ui = Ui::new();
        let angle = ui.context().signal(-0.3_f32);
        let view = ui.mount(component(move |_| {
            let glass = glass::shader();
            div().w_full().h_full().paint(move |cx| {
                cx.fill(cx.size, rgb(0));
                for x in (0..size.width).step_by(2) {
                    cx.fill_rect(
                        Origin {
                            x: px(x as f32 / density),
                            y: px(0.),
                        },
                        Size {
                            width: px(1. / density),
                            height: logical.height,
                        },
                        rgb(0xffffff),
                    )?;
                }
                let angle = *cx.read(angle)?;
                cx.with_clip(
                    Origin::default(),
                    Size {
                        width: px(110.),
                        height: logical.height,
                    },
                    |cx| glass::paint(cx, &glass, angle),
                )
            })
        }))?;
        ui.layout(view, logical)?;
        for radians in [-0.3_f32, 0.3] {
            ui.context().set(angle, radians)?;
            ui.flush()?;
            let bytes = pixels(
                device,
                queue,
                renderer,
                &ui.record_frame(view)?,
                size,
                scale,
            )?;
            let (sin, cos) = radians.sin_cos();
            for (i, rgba) in bytes.as_chunks::<4>().0.iter().enumerate() {
                let x = i % size.width as usize;
                let point_x = (x as f32 + 0.5) / density - 80.;
                let point_y = ((i / size.width as usize) as f32 + 0.5) / density - 64.;
                let half = [160. * 0.26, 128. * 0.18];
                let r = half[1] * 0.24;
                let dx = (cos * point_x + sin * point_y).abs() - half[0] + r;
                let dy = (cos * point_y - sin * point_x).abs() - half[1] + r;
                let distance = dx.max(0.).hypot(dy.max(0.)) + dx.max(dy).min(0.) - r;
                let coverage = if point_x < 30. {
                    (0.5 - distance * density).clamp(0., 1.)
                } else {
                    0.
                };
                let original = if x.is_multiple_of(2) { 255. } else { 0. };
                // A balanced four-pixel footprint averages the alternating stripes to mid-gray.
                let expected = (original + coverage * (127.5 - original)).round() as u8;
                assert!(
                    rgba[..3].iter().all(|v| v.abs_diff(expected) <= 2),
                    "pixel {i}, scale {density}, angle {radians}: {rgba:?} vs {expected}"
                );
                assert_eq!(rgba[3], 255);
            }
        }
    }
    Ok(())
}

fn check_progressive_blur(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &mut Renderer,
) -> Result<()> {
    use solor::{BlurEdge, ProgressiveBlur, progressive_blur};
    let mut ui = Ui::new();
    let settings = ui.context().signal(ProgressiveBlur {
        extent: px(12.),
        radius: px(8.),
        ..Default::default()
    });
    let view = ui.mount(component(move |_| {
        let grid = div().w_full().h_full().paint(|cx| {
            for y in (0..32).step_by(2) {
                for x in (0..32).step_by(2) {
                    cx.fill_rect(
                        Origin {
                            x: px(x as f32),
                            y: px(y as f32),
                        },
                        Size {
                            width: px(1.),
                            height: px(1.),
                        },
                        rgba(0x00000080),
                    )?;
                }
            }
            Ok(())
        });
        progressive_blur(grid, settings)
    }))?;
    let size = Size {
        width: px(32.),
        height: px(32.),
    };
    ui.layout(view, size)?;
    for (edge, (x, y)) in [
        (BlurEdge::Top, (16, 2)),
        (BlurEdge::Bottom, (16, 30)),
        (BlurEdge::Left, (2, 16)),
        (BlurEdge::Right, (30, 16)),
    ] {
        ui.context().update(settings, |s| s.edge = edge)?;
        ui.flush()?;
        let frame = ui.record_frame(view)?;
        for scale in [RasterScale(1.), RasterScale(1.5)] {
            let extent = scale.buffer_size(size)?;
            let image = pixels(device, queue, renderer, &frame, extent, scale)?;
            let cpu = Surface::draw_view(&frame, extent, scale)?;
            for (a, b) in cpu.rgba.iter().zip(&image) {
                assert!(
                    a.abs_diff(*b) <= 2,
                    "{edge:?} at {scale:?}: CPU {a}, GPU {b}"
                );
            }
            let red = |x: i32, y: i32| {
                image[(scale.edge(y as f64) as usize * extent.width as usize
                    + scale.edge(x as f64) as usize)
                    * 4]
            };
            assert!(
                (155..250).contains(&red(x, y)),
                "{edge:?} at {scale:?}: {}",
                red(x, y)
            );
            assert_eq!(red(16, 16), 127);
        }
    }
    Ok(())
}

fn check_pixelate(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &mut Renderer,
) -> Result<()> {
    let mut ui = Ui::new();
    let settings = ui.context().signal(solor::Pixelate {
        cell_size: px(8.),
        strength: 1.,
    });
    let view = ui.mount(component(move |_| {
        let stripes = div().w_full().h_full().paint(|cx| {
            for (x, width, color) in [(3., 3., rgba(0xff000080)), (16., 3., rgba(0x0000ffff))] {
                cx.fill_rect(
                    Origin {
                        x: px(x),
                        y: px(0.),
                    },
                    Size {
                        width: px(width),
                        height: cx.size.height,
                    },
                    color,
                )?;
            }
            Ok(())
        });
        solor::pixelate(stripes, settings)
    }))?;
    let size = Size {
        width: px(19.),
        height: px(12.),
    };
    ui.layout(view, size)?;
    for strength in [1., 0.5, 0.] {
        ui.context().update(settings, |s| s.strength = strength)?;
        ui.flush()?;
        let frame = ui.record_frame(view)?;
        for scale in [RasterScale(1.), RasterScale(1.5)] {
            let extent = scale.buffer_size(size)?;
            let cpu = Surface::draw_view(&frame, extent, scale)?;
            let gpu = pixels(device, queue, renderer, &frame, extent, scale)?;
            let pixel = |x| (extent.width as usize * 4 + scale.edge(x) as usize) * 4;
            for (x, expected) in [
                (
                    1.,
                    [
                        255,
                        255 - (128. * strength).round() as u8,
                        255 - (128. * strength).round() as u8,
                        255,
                    ],
                ),
                (10., [255; 4]),
                (17., [0, 0, 255, 255]),
            ] {
                for bytes in [&cpu.rgba, &gpu] {
                    let actual = &bytes[pixel(x)..pixel(x) + 4];
                    assert!(
                        actual.iter().zip(expected).all(|(a, b)| a.abs_diff(b) <= 1),
                        "x={x}, scale={scale:?}, strength={strength}: {actual:?} vs {expected:?}"
                    );
                }
            }
        }
    }
    Ok(())
}

fn check_bloom(device: &wgpu::Device, queue: &wgpu::Queue, renderer: &mut Renderer) -> Result<()> {
    let mut ui = Ui::new();
    let settings = ui.context().signal(solor::Bloom {
        intensity: 2.4,
        ..Default::default()
    });
    let view = ui.mount(component(move |_| {
        let emitter = div().w_full().h_full().paint(move |cx| {
            cx.fill_circle(
                Origin {
                    x: px(64.),
                    y: px(32.),
                },
                px(6.),
                rgb(0xff5000),
            )
        });
        div()
            .w_full()
            .h_full()
            .paint(|cx| {
                cx.fill(cx.size, rgb(0));
                cx.fill_circle(
                    Origin {
                        x: px(20.),
                        y: px(32.),
                    },
                    px(6.),
                    rgb(0xffffff),
                )
            })
            .child(solor::bloom(emitter, settings))
    }))?;
    let size = DeviceSize {
        width: 129,
        height: 65,
    };
    ui.layout(view, size.at_unit_scale())?;
    let frame = ui.record_frame(view)?;
    for scale in [RasterScale(1.), RasterScale(1.5)] {
        let extent = scale.buffer_size(size.at_unit_scale())?;
        let cpu = Surface::draw_view(&frame, extent, scale)?;
        let gpu = pixels(device, queue, renderer, &frame, extent, scale)?;
        // Compare the diffused light outside the emitter's antialiased contour.
        for y in 0..extent.height {
            for x in 0..extent.width {
                if ((f64::from(x) + 0.5) / scale.0 - 64.)
                    .hypot((f64::from(y) + 0.5) / scale.0 - 32.)
                    < 8.
                    || x < scale.edge(32.) as u32
                {
                    continue;
                }
                let i = (y as usize * extent.width as usize + x as usize) * 4;
                assert!(
                    cpu.rgba[i..i + 4]
                        .iter()
                        .zip(&gpu[i..i + 4])
                        .all(|(a, b)| a.abs_diff(*b) <= 5),
                    "bloom at {x},{y} scale {scale:?}: CPU {:?}, GPU {:?}",
                    &cpu.rgba[i..i + 4],
                    &gpu[i..i + 4]
                );
            }
        }
    }
    let bytes = pixels(device, queue, renderer, &frame, size, RasterScale(1.))?;
    let pixel = |x: usize| &bytes[(32 * size.width as usize + x) * 4..][..4];
    assert_eq!(pixel(64)[0], 255);
    let near = pixel(72);
    let far = pixel(82);
    assert!(
        near[0] > far[0] && far[0] > 0,
        "bloom falloff: {near:?}, {far:?}"
    );
    assert!(near[0] > near[1] && near[1] > 0);
    assert_eq!(&near[2..], &[0, 255]);
    assert_eq!(pixel(20), [255; 4]);
    assert_eq!(pixel(28), [0, 0, 0, 255]);
    ui.context()
        .update(settings, |bloom| bloom.intensity = 0.)?;
    ui.flush()?;
    let frame = ui.record_frame(view)?;
    assert!(
        !frame
            .draws()
            .iter()
            .any(|draw| matches!(draw, solor::Draw::Bloom { .. }))
    );
    let bytes = pixels(device, queue, renderer, &frame, size, RasterScale(1.))?;
    let pixel = |x: usize| &bytes[(32 * size.width as usize + x) * 4..][..4];
    assert_eq!(pixel(64), [255, 80, 0, 255]);
    assert_eq!(pixel(72), [0, 0, 0, 255]);
    Ok(())
}

fn check_offscreen_backdrop(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &mut Renderer,
) -> Result<()> {
    let logical = Size {
        width: px(40.),
        height: px(32.),
    };
    let area = Size {
        width: px(25.5),
        height: px(19.5),
    };
    let shader = solor::LayerShader::new(
        "fn compose(uv: vec2f, p: vec4f, size: vec2f) -> vec4f { return vec4f(uv, 0., 1.); }",
    )
    .at_downsample(4)
    .then(
        "fn compose(uv: vec2f, p: vec4f, size: vec2f) -> vec4f {
        let density = layer_texel_size().x / output_texel_size().x;
        return vec4f(sample_previous(uv).rg, density, 1.);
    }",
    )
    .at_downsample(1)
    .then("fn compose(uv: vec2f, p: vec4f, size: vec2f) -> vec4f { return sample_previous(uv); }");
    for (left, top) in [(-7.25, -3.75), (31.25, 18.75)] {
        let origin = Origin {
            x: px(left),
            y: px(top),
        };
        let mut ui = Ui::new();
        let shader = shader.clone();
        let view = ui.mount(component(move |_| {
            div()
                .w_full()
                .h_full()
                .paint(move |cx| cx.backdrop_effect_in(origin, area, shader.clone(), [0.; 4]))
        }))?;
        ui.layout(view, logical)?;
        let frame = ui.record_frame(view)?;
        for scale in [RasterScale(1.25), RasterScale(1.5)] {
            let size = scale.buffer_size(logical)?;
            let bounds = scale
                .bounds(origin, area)
                .intersect(solor::raster::Clip::canvas(size));
            let bytes = pixels_with_clear(
                device,
                queue,
                renderer,
                &frame,
                size,
                scale,
                wgpu::Color::TRANSPARENT,
            )?;
            // A nearest read of the reduced UV ramp returns the original rectangle's
            // UV at the center of the surviving intermediate texel.
            let channel = |position: i64, start: i64, end: i64, offset: f32, length: f32| {
                let span = (end - start) as f64;
                let count = (span / 4.).ceil();
                let cell = ((position as f64 + 0.5 - start as f64) * count / span).floor();
                let center = start as f64 + (cell + 0.5) * span / count;
                ((center / scale.0 - f64::from(offset)) / f64::from(length) * 255.).round() as u8
            };
            for (i, pixel) in bytes.as_chunks::<4>().0.iter().enumerate() {
                let x = (i % size.width as usize) as i64;
                let y = (i / size.width as usize) as i64;
                let expected = if (bounds.left..bounds.right).contains(&x)
                    && (bounds.top..bounds.bottom).contains(&y)
                {
                    [
                        channel(x, bounds.left, bounds.right, left, area.width.get()),
                        channel(y, bounds.top, bounds.bottom, top, area.height.get()),
                        255,
                        255,
                    ]
                } else {
                    [0; 4]
                };
                assert!(
                    pixel.iter().zip(expected).all(|(a, b)| a.abs_diff(b) <= 1),
                    "at {x},{y}, origin {origin:?}, scale {scale:?}: {pixel:?} vs {expected:?}"
                );
            }
        }
    }
    Ok(())
}

fn check_linear_input_sampling(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &mut Renderer,
) -> Result<()> {
    let size = DeviceSize {
        width: 8,
        height: 4,
    };
    let half = Size {
        width: px(4.),
        height: px(4.),
    };
    let right = Origin {
        x: px(4.),
        y: px(0.),
    };
    for backdrop in [false, true] {
        let mut ui = Ui::new();
        let view = ui.mount(component(move |_| {
            div().w_full().h_full().paint(move |cx| {
                if backdrop {
                    cx.fill_rect(Origin::default(), half, rgb(0xff0000))?;
                    cx.fill_rect(right, half, rgb(0x00ff00))?;
                    cx.backdrop_effect(
                        "fn compose(uv: vec2f, p: vec4f, size: vec2f) -> vec4f {
                    return sample_backdrop_linear(uv + vec2f(0.5, 0.) * layer_texel_size());
                }",
                        [0.; 4],
                    );
                    Ok(())
                } else {
                    cx.with_layer_pair(
                        "fn compose(uv: vec2f, p: vec4f, size: vec2f) -> vec4f {
                    let at = uv + vec2f(0.5, 0.) * layer_texel_size();
                    return sample_first_linear(at) + sample_second_linear(at);
                }",
                        [0.; 4],
                        |cx| cx.fill_rect(Origin::default(), half, rgb(0xff0000)),
                        |cx| cx.fill_rect(right, half, rgb(0x00ff00)),
                    )
                }
            })
        }))?;
        ui.layout(view, size.at_unit_scale())?;
        let pixels = pixels_with_clear(
            device,
            queue,
            renderer,
            &ui.record_frame(view)?,
            size,
            RasterScale(1.),
            wgpu::Color::TRANSPARENT,
        )?;
        let row = &pixels.as_chunks::<4>().0[8..16];
        for (index, expected) in [
            (2, [255, 0, 0, 255]),
            (3, [128, 128, 0, 255]),
            (7, [0, 128, 0, 128]),
        ] {
            assert!(
                row[index]
                    .iter()
                    .zip(expected)
                    .all(|(a, b)| a.abs_diff(b) <= 1),
                "backdrop={backdrop} x={index} got {:?}",
                row[index]
            );
        }
    }
    Ok(())
}

fn check_downsampled_backdrop(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &mut Renderer,
) -> Result<()> {
    let blur = "fn compose(uv: vec2f, axis: vec4f, size: vec2f) -> vec4f {
        let d = axis.xy * previous_texel_size();
        return (sample_previous(uv - d) + sample_previous(uv) + sample_previous(uv + d)) / 3.;
    }";
    let chain = solor::LayerShader::new(
        "fn compose(uv: vec2f, p: vec4f, size: vec2f) -> vec4f { return sample_backdrop(uv); }",
    )
    .then_with_params(blur, [1., 0., 0., 0.])
    .then_with_params(blur, [0., 1., 0., 0.])
    .then(
        "fn compose(uv: vec2f, p: vec4f, size: vec2f) -> vec4f {
        if length((uv - 0.5) * vec2f(2., 2.)) >= 1. { return sample_backdrop(uv); }
        return sample_previous_linear(uv);
     }",
    )
    .downsampled(4);
    let at = |x, y| Origin { x: px(x), y: px(y) };
    let rect = |w, h| Size {
        width: px(w),
        height: px(h),
    };
    let mut ui = Ui::new();
    let opacity = ui.context().signal(1.);
    let view = ui.mount(component(move |_| {
        div().w_full().h_full().child(
            div()
                .absolute()
                .left(px(1.))
                .top(px(2.))
                .w(px(36.))
                .h(px(23.))
                .opacity(opacity)
                .paint(move |cx| {
                    cx.fill_rect(at(2., 3.), rect(31., 17.), rgba(0x0000ff80))?;
                    cx.fill_rect(at(14., 10.), rect(3., 3.), rgb(0xff0000))?;
                    cx.fill_rect(at(31., 3.), rect(2., 2.), rgb(0x00ff00))?;
                    cx.with_clip(at(16., 3.), rect(17., 17.), |cx| {
                        cx.backdrop_effect_in(at(2., 3.), rect(31., 17.), chain.clone(), [0.; 4])
                    })
                }),
        )
    }))?;
    let size = DeviceSize {
        width: 40,
        height: 27,
    };
    ui.layout(view, size.at_unit_scale())?;
    for alpha in [1., 0.5] {
        ui.context().set(opacity, alpha)?;
        ui.flush()?;
        let bytes = pixels_with_clear(
            device,
            queue,
            renderer,
            &ui.record_frame(view)?,
            size,
            RasterScale(1.),
            wgpu::Color::TRANSPARENT,
        )?;
        // One red texel in the 8 by 5 intermediate image spreads across a 3 by 3 footprint.
        for (x, y, expected) in [
            (13, 8, [255, 0, 0, 255]),
            (16, 8, [28, 0, 114, 142]),
            (19, 8, [13, 0, 121, 135]),
            (30, 0, [0, 255, 0, 255]),
            (2, 2, [0, 0, 128, 128]),
        ] {
            let offset = ((y + 5) * size.width as usize + x + 3) * 4;
            for (&actual, reference) in bytes[offset..offset + 4].iter().zip(expected) {
                let reference = (reference as f32 * alpha).round() as u8;
                assert!(
                    actual.abs_diff(reference) <= 2,
                    "at {x},{y} alpha {alpha}: {actual} vs {reference}"
                );
            }
        }
    }
    Ok(())
}

fn check_backdrop_effects(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &mut Renderer,
) -> Result<()> {
    let at = |x, y| Origin { x: px(x), y: px(y) };
    let rect = |w, h| Size {
        width: px(w),
        height: px(h),
    };
    let mut ui = Ui::new();
    let canvas = rect(40., 20.);
    let opacity = ui.context().signal(1.);
    let view = ui.mount(component(move |_| {
        div().w_full().h_full().child(
            div()
                .absolute()
                .left(px(8.))
                .top(px(4.))
                .w(px(24.))
                .h(px(12.))
                .opacity(opacity)
                .paint(move |cx| {
                    cx.fill(cx.size, rgb(0x0000ff));
                    cx.fill_rect(at(0., 0.), rect(8., 12.), rgb(0xff0000))?;
                    let shader = "fn compose(uv: vec2f, p: vec4f, size: vec2f) -> vec4f {
                        let c = sample_backdrop(uv - vec2f(p.x / size.x, 0.));
                        return vec4f(c.brg, c.a) * p.y;
                    }";
                    for (x, strength) in [(8., 1.), (16., 0.5)] {
                        cx.with_clip(at(x, 0.), rect(8., 12.), |cx| {
                            cx.backdrop_effect(shader, [8., strength, 0., 0.]);
                            Ok(())
                        })?;
                    }
                    Ok(())
                }),
        )
    }))?;
    ui.layout(view, canvas)?;
    for alpha in [1., 0.5] {
        ui.context().set(opacity, alpha)?;
        ui.flush()?;
        let frame = ui.record_frame(view)?;
        for scale in [1., 1.25, 2.].map(RasterScale) {
            let size = scale.buffer_size(canvas)?;
            let pixels = pixels_with_clear(
                device,
                queue,
                renderer,
                &frame,
                size,
                scale,
                wgpu::Color::TRANSPARENT,
            )?;
            for (x, color) in [
                (4., [0; 4]),
                (12., [255, 0, 0, 255]),
                (20., [0, 255, 0, 255]),
                (28., [0, 0, 128, 128]),
                (36., [0; 4]),
            ] {
                let i =
                    (scale.edge(8.) as usize * size.width as usize + scale.edge(x) as usize) * 4;
                let expected = color.map(|channel| (channel as f32 * alpha).round() as u8);
                for (&actual, expected) in pixels[i..i + 4].iter().zip(expected) {
                    let tolerance = u8::from(expected != 0 && expected != 255);
                    assert!(
                        actual.abs_diff(expected) <= tolerance,
                        "x={x}, scale={}, alpha={alpha}: {actual} vs {expected}",
                        scale.0
                    );
                }
            }
        }
    }
    Ok(())
}

use solor_effects::ContourGlow;

fn check_image_drift(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &mut Renderer,
) -> Result<()> {
    use std::time::Duration;
    let solid = |r, g, b| solor::ImageAsset::from_rgba8(1, 1, vec![r, g, b, 255]);
    for (w, h, divisor) in [(497, 321, 1), (321, 497, 4)] {
        let mut ui = Ui::new();
        let source = ui.context().signal(solid(255, 0, 0)?);
        let clock = ui.context().signal(Duration::ZERO);
        let view = ui.mount(component(move |_| {
            solor_effects::ImageDrift {
                adaptive: true,
                downsample: divisor,
                brightness: 1.,
                saturation: 1.,
                contrast: 1.,
                ..Default::default()
            }
            .element(source, clock)
        }))?;
        let size = DeviceSize {
            width: w,
            height: h,
        };
        ui.layout(view, size.at_unit_scale())?;
        let mut render = |ui: &mut Ui| -> Result<Vec<u8>> {
            ui.flush()?;
            let frame = ui.record_frame(view)?;
            let gpu = pixels(device, queue, renderer, &frame, size, RasterScale(1.))?;
            let cpu = Surface::draw_view(&frame, size, RasterScale(1.))?;
            let total_error: u64 = gpu
                .iter()
                .zip(&cpu.rgba)
                .map(|(a, b)| u64::from(a.abs_diff(*b)))
                .sum();
            assert!(
                total_error < u64::from(w) * u64::from(h) * 3 * 2,
                "image drift CPU/GPU mean RGB error exceeded two levels"
            );
            Ok(gpu)
        };
        let red = render(&mut ui)?;
        assert!(
            red.as_chunks::<4>()
                .0
                .iter()
                .all(|p| p[0].abs_diff(134) <= 2
                    && p[1].abs_diff(13) <= 2
                    && p[2].abs_diff(13) <= 2
                    && p[3] == 255)
        );
        ui.context().set(source, solid(0, 0, 255)?)?;
        assert_eq!(render(&mut ui)?, red);
        ui.context().set(clock, Duration::from_millis(830))?;
        let middle = render(&mut ui)?;
        assert!(middle[0] > 55 && middle[2] > 55 && middle[0] < 90);
        ui.context().set(source, solid(0, 255, 0)?)?;
        let interrupted = render(&mut ui)?;
        assert!(
            interrupted
                .iter()
                .zip(&middle)
                .all(|(a, b)| a.abs_diff(*b) <= 2)
        );
        ui.context().set(clock, Duration::from_secs(3))?;
        let green = render(&mut ui)?;
        assert!(
            green
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| p[1].abs_diff(134) <= 2 && p[0].abs_diff(13) <= 2)
        );
        let pattern = solor::ImageAsset::from_rgba8(
            2,
            2,
            vec![
                240, 30, 40, 255, 20, 190, 120, 255, 40, 25, 200, 255, 220, 150, 10, 255,
            ],
        )?;
        ui.context().set(source, pattern)?;
        render(&mut ui)?;
        ui.context().set(clock, Duration::from_secs(5))?;
        let first = render(&mut ui)?;
        ui.context().set(clock, Duration::from_secs(12))?;
        let next = render(&mut ui)?;
        assert!(first.iter().zip(&next).any(|(a, b)| a.abs_diff(*b) > 4));
        assert!(
            next.as_chunks::<4>()
                .0
                .iter()
                .any(|p| p[0].abs_diff(next[0]) > 4)
        );
    }

    // Subpixel fractional-scale bounds (1.5x) where origin rounds inward and extent shrinks:
    // clamped edge sampling must keep solid input uniform without bright edge bands.
    let scale = RasterScale(1.5);
    let canvas_logical = Size {
        width: px(204.),
        height: px(154.),
    };
    let physical = scale.buffer_size(canvas_logical)?;
    for divisor in [1, 4] {
        let mut ui = Ui::new();
        let source = ui.context().signal(solid(255, 0, 0)?);
        let clock = ui.context().signal(Duration::ZERO);
        let view = ui.mount(component(move |_| {
            div().w_full().h_full().child(
                div()
                    .absolute()
                    .left(px(1.1))
                    .top(px(1.1))
                    .w(px(199.1))
                    .h(px(149.1))
                    .child(
                        solor_effects::ImageDrift {
                            adaptive: true,
                            downsample: divisor,
                            brightness: 1.,
                            saturation: 1.,
                            contrast: 1.,
                            ..Default::default()
                        }
                        .element(source, clock),
                    ),
            )
        }))?;
        ui.layout(view, canvas_logical)?;
        ui.flush()?;
        let frame = ui.record_frame(view)?;
        let gpu = pixels(device, queue, renderer, &frame, physical, scale)?;
        let bounds = scale.bounds(
            Origin {
                x: px(1.1),
                y: px(1.1),
            },
            Size {
                width: px(199.1),
                height: px(149.1),
            },
        );
        let rows = gpu.as_chunks::<4>().0;
        let stride = physical.width as usize;
        for y in bounds.top as usize..bounds.bottom as usize {
            for x in bounds.left as usize..bounds.right as usize {
                let p = rows[y * stride + x];
                assert!(
                    p[0].abs_diff(134) <= 2
                        && p[1].abs_diff(13) <= 2
                        && p[2].abs_diff(13) <= 2
                        && p[3] == 255,
                    "subpixel 1.5x ImageDrift (divisor={divisor}) edge artifact at ({x},{y}): {p:?}"
                );
            }
        }
    }
    Ok(())
}

fn check_chromatic_aberration(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &mut Renderer,
) -> Result<()> {
    use solor_effects::ChromaticAberration;
    let logical = Size {
        width: px(24.),
        height: px(16.),
    };
    for mode in [
        ChromaticAberration::Radial,
        ChromaticAberration::Directional { degrees: 0. },
    ] {
        let mut ui = Ui::new();
        let amount = ui.context().signal(px(0.));
        let view = ui.mount(component(move |_| {
            let shape = div().w_full().h_full().paint(|cx| {
                let tile = Size {
                    width: px(8.),
                    height: px(12.),
                };
                cx.fill_rect(
                    Origin {
                        x: px(2.),
                        y: px(2.),
                    },
                    tile,
                    rgba(0xff503080),
                )?;
                cx.fill_rect(
                    Origin {
                        x: px(10.),
                        y: px(2.),
                    },
                    tile,
                    rgb(0x1050f0),
                )
            });
            mode.apply(shape, amount)
        }))?;
        ui.layout(view, logical)?;
        for scale in [RasterScale(1.), RasterScale(1.5)] {
            let size = scale.buffer_size(logical)?;
            ui.context().set(amount, px(0.))?;
            ui.flush()?;
            let before = pixels_with_clear(
                device,
                queue,
                renderer,
                &ui.record_frame(view)?,
                size,
                scale,
                wgpu::Color::TRANSPARENT,
            )?;
            ui.context().set(amount, px(4.5))?;
            ui.flush()?;
            let frame = ui.record_frame(view)?;
            let after = pixels_with_clear(
                device,
                queue,
                renderer,
                &frame,
                size,
                scale,
                wgpu::Color::TRANSPARENT,
            )?;
            let cpu = Surface::draw_view(&frame, size, scale)?;
            assert_ne!(before, after);
            for ((before, after), cpu) in before
                .as_chunks::<4>()
                .0
                .iter()
                .zip(after.as_chunks::<4>().0)
                .zip(cpu.rgba.as_chunks::<4>().0)
            {
                assert_eq!((before[1], before[3]), (after[1], after[3]));
                for i in 0..3 {
                    assert!(after[i] <= after[3]);
                    assert!(cpu[i].abs_diff(after[i] + (255 - after[3])) <= 2);
                }
            }
        }
    }
    Ok(())
}

fn check_wave(device: &wgpu::Device, queue: &wgpu::Queue, renderer: &mut Renderer) -> Result<()> {
    let mut ui = Ui::new();
    let phase = ui.context().signal(0f32);
    let view = ui.mount(component(move |_| {
        let shape = div().w_full().h_full().paint(|cx| {
            cx.fill_rect(
                Origin {
                    x: px(0.),
                    y: px(4.),
                },
                Size {
                    width: px(16.),
                    height: px(8.),
                },
                rgba(0x20409099),
            )
        });
        div().w_full().h_full().child(
            div()
                .absolute()
                .left(px(-4.))
                .top(px(2.))
                .w(px(32.))
                .h(px(20.))
                .child(
                    solor_effects::Wave {
                        amplitude: px(2.5),
                        wavelength: px(14.),
                    }
                    .apply(shape, phase),
                ),
        )
    }))?;
    let size = Size {
        width: px(30.),
        height: px(24.),
    };
    ui.layout(view, size)?;
    for scale in [RasterScale(1.), RasterScale(1.5)] {
        let extent = scale.buffer_size(size)?;
        let mut previous = None;
        for angle in [0., 1.25] {
            ui.context().set(phase, angle)?;
            ui.flush()?;
            let frame = ui.record_frame(view)?;
            let cpu = Surface::draw_view(&frame, extent, scale)?;
            let gpu = pixels(device, queue, renderer, &frame, extent, scale)?;
            let error = cpu
                .rgba
                .iter()
                .zip(&gpu)
                .map(|(a, b)| a.abs_diff(*b))
                .max()
                .unwrap();
            assert!(error <= 3, "wave at {scale:?}, phase {angle}: {error}");
            if let Some(old) = previous {
                assert_ne!(cpu.rgba, old);
            }
            previous = Some(cpu.rgba);
        }
    }
    Ok(())
}

fn check_native_glow(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &mut Renderer,
) -> Result<()> {
    let tint = rgba(0xe33a26c0);
    for effect in [
        ContourGlow::Blended {
            spread: px(4.),
            intensity: 2.5,
            tint,
        },
        ContourGlow::Compact {
            radius: px(9.),
            tint,
        },
        ContourGlow::Wide {
            radius_device_pixels: 32,
            threshold: 0.35,
            tint,
        },
    ] {
        let mut ui = Ui::new();
        let view = ui.mount(component(move |_| {
            let shape = div().w_full().h_full().paint(|cx| {
                for (x, y, w, h) in [
                    (4., 6., 3., 14.),
                    (12., 6., 3., 14.),
                    (7., 6., 5., 2.),
                    (7., 18., 5., 2.),
                ] {
                    cx.fill_rect(
                        Origin { x: px(x), y: px(y) },
                        Size {
                            width: px(w),
                            height: px(h),
                        },
                        rgba(0x46528099),
                    )?;
                }
                Ok(())
            });
            effect.apply(shape)
        }))?;
        let size = Size {
            width: px(36.),
            height: px(28.),
        };
        ui.layout(view, size)?;
        let frame = ui.record_frame(view)?;
        for scale in [RasterScale(1.), RasterScale(1.5)] {
            let extent = scale.buffer_size(size)?;
            let cpu = Surface::draw_view(&frame, extent, scale)?;
            let gpu = pixels(device, queue, renderer, &frame, extent, scale)?;
            let error = cpu
                .rgba
                .iter()
                .zip(&gpu)
                .map(|(a, b)| a.abs_diff(*b))
                .max()
                .unwrap();
            assert!(
                error <= 3,
                "{effect:?} at {scale:?}: max channel error {error}"
            );
            let center =
                (scale.edge(13.) as usize * extent.width as usize + scale.edge(9.) as usize) * 4;
            assert!(
                cpu.rgba[center + 1] < 250,
                "expected light inside the contour"
            );
        }
    }
    Ok(())
}

fn check_blended_glow(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &mut Renderer,
) -> Result<()> {
    let mut ui = Ui::new();
    let both = ui.context().signal(false);
    let glow = ui.context().signal([6., 3., 0., 0.]);
    let view = ui.mount(component(move |_| {
        let strokes = div().w_full().h_full().paint(move |cx| {
            let count = if *cx.read(both)? { 2 } else { 1 };
            for x in [16., 28.].into_iter().take(count) {
                cx.fill_rect(
                    Origin {
                        x: px(x),
                        y: px(6.),
                    },
                    Size {
                        width: px(4.),
                        height: px(24.),
                    },
                    rgba(0xffffff80),
                )?;
            }
            Ok(())
        });
        solor::layer_pair(
            ContourGlow::Blended {
                spread: px(6.),
                intensity: 3.,
                tint: rgba(0xff000080),
            }
            .into_shader()
            .0,
            glow,
            strokes,
            div(),
        )
    }))?;
    let logical = DeviceSize {
        width: 48,
        height: 36,
    }
    .at_unit_scale();
    ui.layout(view, logical)?;
    for scale in [RasterScale(1.), RasterScale(1.5)] {
        let size = scale.buffer_size(logical)?;
        let mut single = 0;
        for (enabled, intensity) in [(false, 3.), (true, 3.), (true, 0.)] {
            ui.context().set(glow, [6., intensity, 0., 0.])?;
            ui.context().set(both, enabled)?;
            ui.flush()?;
            let image = pixels_with_clear(
                device,
                queue,
                renderer,
                &ui.record_frame(view)?,
                size,
                scale,
                wgpu::Color::TRANSPARENT,
            )?;
            let at = |x| {
                let i =
                    (scale.edge(18.) as usize * size.width as usize + scale.edge(x) as usize) * 4;
                &image[i..i + 4]
            };
            let stroke = at(18.);
            assert_eq!(stroke[1..3], [128; 2]);
            assert_eq!(stroke[0], stroke[3]);
            let gap = at(23.);
            assert_eq!(gap[1..3], [0; 2]);
            assert_eq!(gap[0], gap[3]);
            if intensity == 0. {
                assert_eq!(stroke, [128; 4]);
                assert_eq!(gap, [0; 4]);
            } else if enabled {
                assert!(gap[0] > single + 8, "one stroke {single}, both {gap:?}");
            } else {
                single = gap[0];
                assert!(single > 0);
            }
        }
    }
    Ok(())
}

fn check_contour_glow(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &mut Renderer,
) -> Result<()> {
    let tint = rgb(0xff0000);
    for (effect, radius, device_pixels) in [
        (
            ContourGlow::Compact {
                radius: px(4.),
                tint,
            },
            4.,
            false,
        ),
        (
            ContourGlow::Wide {
                radius_device_pixels: 64,
                threshold: 0.5,
                tint,
            },
            64.,
            true,
        ),
        (
            ContourGlow::Wide {
                radius_device_pixels: 8,
                threshold: 0.5,
                tint,
            },
            8.,
            true,
        ),
    ] {
        let mut ui = Ui::new();
        let (shader, initial_params) = effect.into_shader();
        let params = ui.context().signal(initial_params);
        let view = ui.mount(component(move |_| {
            let ring = div().w_full().h_full().paint(move |cx| {
                for (x, y, w, h) in [
                    (8., 8., 16., 2.),
                    (8., 22., 16., 2.),
                    (8., 10., 2., 12.),
                    (22., 10., 2., 12.),
                ] {
                    cx.fill_rect(
                        Origin { x: px(x), y: px(y) },
                        Size {
                            width: px(w),
                            height: px(h),
                        },
                        rgb(0xffffff),
                    )?;
                }
                if device_pixels {
                    cx.fill_rect(
                        Origin {
                            x: px(40.),
                            y: px(8.),
                        },
                        Size {
                            width: px(2.),
                            height: px(16.),
                        },
                        rgba(0xffffff60),
                    )?;
                }
                Ok(())
            });
            solor::layer_pair(shader, params, ring, div())
        }))?;
        let logical = DeviceSize {
            width: 96,
            height: 80,
        }
        .at_unit_scale();
        ui.layout(view, logical)?;
        for scale in [RasterScale(1.), RasterScale(1.5)] {
            let size = scale.buffer_size(logical)?;
            let thresholds: &[f32] = if device_pixels {
                &[0.5, 0.25, 0.5]
            } else {
                &[0.5]
            };
            for &threshold in thresholds {
                if device_pixels {
                    ui.context().set(params, [threshold, 0., 0., 0.])?;
                    ui.flush()?;
                }
                let image = pixels_with_clear(
                    device,
                    queue,
                    renderer,
                    &ui.record_frame(view)?,
                    size,
                    scale,
                    wgpu::Color::BLACK,
                )?;
                let outer = scale.edge(8.)..scale.edge(24.);
                let hole = scale.edge(10.)..scale.edge(22.);
                let stripe = scale.edge(40.)..scale.edge(42.);
                let coverage = |x, y| {
                    if outer.contains(&x)
                        && outer.contains(&y)
                        && !(hole.contains(&x) && hole.contains(&y))
                    {
                        255u8
                    } else if device_pixels && stripe.contains(&x) && outer.contains(&y) {
                        96
                    } else {
                        0
                    }
                };
                let mut seeds = Vec::new();
                for y in outer.clone() {
                    for x in outer.start..stripe.end {
                        let alpha = coverage(x, y);
                        if f32::from(alpha) < threshold * 255. {
                            continue;
                        }
                        if device_pixels {
                            for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                                if coverage(x + dx, y + dy) == 0 {
                                    let crossing = 1. - threshold * 255. / f32::from(alpha);
                                    seeds.push((
                                        x as f32 + dx as f32 * crossing,
                                        y as f32 + dy as f32 * crossing,
                                    ));
                                }
                            }
                        } else {
                            seeds.push((x as f32, y as f32));
                        }
                    }
                }
                for (i, &pixel) in image.as_chunks::<4>().0.iter().enumerate() {
                    let x = (i % size.width as usize) as i64;
                    let y = (i / size.width as usize) as i64;
                    let alpha = coverage(x, y);
                    let squared = seeds
                        .iter()
                        .map(|&(a, b)| (a - x as f32).powi(2) + (b - y as f32).powi(2))
                        .fold(f32::INFINITY, f32::min);
                    let distance = squared.sqrt() / if device_pixels { 1. } else { scale.0 as f32 };
                    let halo = (1. - distance / radius).max(0.).powi(2);
                    let red = (f32::from(alpha) + f32::from(255 - alpha) * halo).round() as u8;
                    assert!(
                        pixel[0].abs_diff(red) <= 2,
                        "({x}, {y}): {pixel:?}, expected red {red}"
                    );
                    assert_eq!(pixel[1..], [alpha, alpha, 255]);
                }
            }
        }
    }
    Ok(())
}

fn check_chained_pair(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &mut Renderer,
) -> Result<()> {
    let mix_inputs = "fn compose(uv:vec2f,p:vec4f,s:vec2f)->vec4f {
        return mix(sample_first(uv), sample_second(uv), p.x);
    }";
    let shader = solor::LayerShader::new(
        "fn compose(uv:vec2f,p:vec4f,s:vec2f)->vec4f { return sample_second(uv); }",
    )
    .then("fn compose(uv:vec2f,p:vec4f,s:vec2f)->vec4f { return sample_second(uv).rbga; }")
    .then_with_params(mix_inputs, [0.5; 4])
    .then(mix_inputs)
    .downsampled(3);
    let mut ui = Ui::new();
    let view = ui.mount(component(move |_| {
        let input = |color| div().w_full().h_full().bg(color);
        div().w_full().h_full().p(px(4.)).child(solor::layer_pair(
            shader,
            [0.25; 4],
            input(rgb(0xff0000)),
            input(rgb(0x0000ff)),
        ))
    }))?;
    let logical = DeviceSize {
        width: 32,
        height: 24,
    }
    .at_unit_scale();
    ui.layout(view, logical)?;
    for scale in [RasterScale(1.), RasterScale(1.5)] {
        let size = scale.buffer_size(logical)?;
        let rgba = pixels(
            device,
            queue,
            renderer,
            &ui.record_frame(view)?,
            size,
            scale,
        )?;
        let at = |x: usize, y: usize| {
            let i = 4 * (y * size.width as usize + x);
            &rgba[i..i + 4]
        };
        assert_eq!(at(0, 0), [255; 4]);
        let center = at(size.width as usize / 2, size.height as usize / 2);
        assert!(
            center[0].abs_diff(223) <= 1 && center[1].abs_diff(32) <= 1,
            "{center:?}"
        );
        assert_eq!(center[2..], [0, 255]);
    }
    Ok(())
}

fn check_pixelated_pair(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &mut Renderer,
) -> Result<()> {
    let canvas = Size {
        width: px(128.),
        height: px(80.),
    };
    let mut ui = Ui::new();
    let phase = ui.context().signal(0.);
    let tint = ui.context().signal(rgba(0xff000080));
    let blue = solor::ImageAsset::from_rgba8(1, 1, vec![0, 0, 255, 255])?;
    let red = solor::ImageAsset::from_rgba8(1, 1, vec![255, 0, 0, 255])?;
    let image = ui.context().signal(blue.clone());
    let line_y = ui.context().signal(6.);
    let view = ui.mount(component(move |_| {
        div()
            .w_full()
            .h_full()
            .p(px(8.))
            .child(div().w(px(64.)).h(px(32.)).child(solor::layer_pair(
                "fn compose(uv: vec2f, p: vec4f, size: vec2f) -> vec4f {
                    let block = 1. + 14. * min(p.x, 1.-p.x);
                    let at = (floor(uv * size / block) + 0.5) * block / size;
                    return mix(sample_first(at), sample_second(at), p.x);
                }",
                solor::style::Property::from_signal(phase, |p| [*p, 0., 0., 0.]),
                div().w_full().h_full().paint(move |cx| {
                    cx.fill_rect(
                        Origin {
                            x: px(3.),
                            y: px(2.),
                        },
                        Size {
                            width: px(16.),
                            height: px(16.),
                        },
                        *cx.read(tint)?,
                    )
                }),
                div().w_full().h_full().paint(move |cx| {
                    cx.fill_rect(
                        Origin {
                            x: px(12.),
                            y: px(2.),
                        },
                        Size {
                            width: px(12.),
                            height: px(16.),
                        },
                        cx.read(image)?.clone(),
                    )?;
                    let at = |x, y| Origin { x: px(x), y: px(y) };
                    let y = *cx.read(line_y)?;
                    cx.stroke_polyline(
                        [at(34., 6.), at(39., y), at(45., y), at(52., 22.)],
                        px(3.),
                        rgb(0xffffff),
                    )
                }),
            )))
    }))?;
    ui.layout(view, canvas)?;
    for scale in [1., 1.25, 2.].map(RasterScale) {
        let size = scale.buffer_size(canvas)?;
        for (progress, color, bitmap, y, expected) in [
            (0., 0xff000080, &blue, 6., [128, 0, 0, 128]),
            (0.5, 0xff000080, &blue, 6., [64, 0, 128, 192]),
            (0.5, 0x00ff0080, &blue, 6., [0, 64, 128, 192]),
            (1., 0x00ff0080, &blue, 6., [0, 0, 255, 255]),
            (1., 0x00ff0080, &red, 6., [255, 0, 0, 255]),
            (1., 0x00ff0080, &red, 22., [255, 0, 0, 255]),
        ] {
            ui.context().set(line_y, y)?;
            ui.context().set(image, bitmap.clone())?;
            ui.context().set(phase, progress)?;
            ui.context().set(tint, rgba(color))?;
            ui.flush()?;
            let frame = ui.record_frame(view)?;
            let data = pixels_with_clear(
                device,
                queue,
                renderer,
                &frame,
                size,
                scale,
                wgpu::Color::TRANSPARENT,
            )?;
            let pixel = |x: f64, y: f64| {
                let at =
                    4 * ((y * scale.0) as usize * size.width as usize + (x * scale.0) as usize);
                &data[at..at + 4]
            };
            // At mid-transition the entire second eight-pixel cell samples x=12.
            let x = if progress == 0.5 { 17. } else { 21. };
            assert!(
                pixel(x, 14.)
                    .iter()
                    .zip(expected)
                    .all(|(a, b)| a.abs_diff(b) <= 1),
                "{:?} at phase {progress}, scale {}",
                pixel(x, 14.),
                scale.0
            );
            assert_eq!(pixel(68., 14.), [0; 4]);
            if progress == 1. {
                assert_eq!(pixel(50., 8. + f64::from(y)), [255; 4]);
                assert_eq!(pixel(50., 8. + f64::from(28. - y)), [0; 4]);
            }
        }
    }
    Ok(())
}

fn compare_alpha_masks(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &mut Renderer,
) -> Result<()> {
    use solor::platform::{ViewRenderer, WindowBackground};
    let mut ui = Ui::new();
    let enabled = ui.context().signal(true);
    let rect = |w, h| Size {
        width: px(w),
        height: px(h),
    };
    let at = |x, y| Origin { x: px(x), y: px(y) };
    let view = ui.mount(component(move |_| {
        div().w_full().h_full().paint(move |cx| {
            cx.fill_rect(at(0., 0.), rect(4., 12.), rgb(0x123456))?;
            cx.with_clip(at(8., 2.), rect(16., 8.), |cx| {
                cx.with_alpha_mask(
                    |cx| {
                        if *cx.read(enabled)? {
                            cx.fill_rect(at(4., 1.), rect(10., 10.), rgba(0xff00ff80))?;
                            cx.fill_rect(at(18., 1.), rect(10., 10.), rgb(0x00ff00))?;
                        }
                        Ok(())
                    },
                    |cx| {
                        cx.with_alpha_mask(
                            |cx| cx.fill_rect(at(0., 0.), rect(40., 12.), rgba(0xffff0080)),
                            |cx| cx.fill_rect(at(1., 4.), rect(30., 8.), rgba(0xff000080)),
                        )
                    },
                )
            })
        })
    }))?;
    let size = rect(40., 12.);
    ui.layout(view, size)?;
    for scale in [1., 1.25, 2.].map(RasterScale) {
        let mut cpu = solor_render_cpu::CpuRenderer::from(WindowBackground::Transparent);
        for visible in [true, false, true] {
            ui.context().set(enabled, visible)?;
            ui.flush()?;
            let frame = ui.record_frame(view)?;
            let physical = scale.buffer_size(size)?;
            let gpu = pixels_with_clear(
                device,
                queue,
                renderer,
                &frame,
                physical,
                scale,
                wgpu::Color::TRANSPARENT,
            )?;
            let cpu = cpu.render(frame, size, scale, false)?;
            for (a, b) in gpu.iter().zip(cpu.rgba.iter()) {
                assert!(a.abs_diff(*b) <= 1);
            }
            for (x, expected) in [
                (2., [18, 52, 86, 255]),
                (6., [0; 4]),
                (10., [32, 0, 0, 32]),
                (16., [0; 4]),
                (20., [64, 0, 0, 64]),
                (26., [0; 4]),
            ] {
                let i = (scale.edge(6.) as usize * physical.width as usize
                    + scale.edge(x) as usize)
                    * 4;
                assert_eq!(
                    &gpu[i..i + 4],
                    if visible || x == 2. {
                        &expected
                    } else {
                        &[0; 4]
                    }
                );
            }
        }
    }
    Ok(())
}

fn compare_mounted_path_mask(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &mut Renderer,
) -> Result<()> {
    use solor::platform::{ViewRenderer, WindowBackground};
    let mut cpu_renderer = solor_render_cpu::CpuRenderer::from(WindowBackground::Transparent);
    let mut ui = Ui::new();
    let hole = ui.context().signal(false);
    let view = ui.mount(component(move |_| {
        let mask = div().w_full().h_full().paint(move |cx| {
            let square = |lo, hi| {
                [(lo, lo), (hi, lo), (hi, hi), (lo, hi)].map(|(x, y)| Origin { x: px(x), y: px(y) })
            };
            let rings =
                std::iter::once(square(2., 14.)).chain(cx.read(hole)?.then(|| square(6., 10.)));
            cx.fill_contours(rings, rgb(0xffffff), solor::FillRule::EvenOdd)
        });
        solor::alpha_mask(
            mask,
            div()
                .w_full()
                .h_full()
                .child(div().w_full().h_full().bg(rgb(0xff0000))),
        )
    }))?;
    let size = Size {
        width: px(16.),
        height: px(16.),
    };
    ui.layout(view, size)?;
    for cut in [false, true, false] {
        ui.context().set(hole, cut)?;
        ui.flush()?;
        let frame = ui.record_frame(view)?;
        let scale = RasterScale(1.);
        let physical = scale.buffer_size(size)?;
        let gpu = pixels_with_clear(
            device,
            queue,
            renderer,
            &frame,
            physical,
            scale,
            wgpu::Color::TRANSPARENT,
        )?;
        let cpu = cpu_renderer.render(frame, size, scale, false)?;
        for x in [0, 4, 8] {
            let i = (8 * 16 + x) * 4;
            let expected = if x == 0 || (x == 8 && cut) {
                [0; 4]
            } else {
                [255, 0, 0, 255]
            };
            assert_eq!(&gpu[i..i + 4], &expected);
            assert_eq!(&cpu.rgba[i..i + 4], &expected);
        }
    }
    Ok(())
}

fn compare_transparent_blending(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &mut Renderer,
) -> Result<()> {
    use solor::platform::{ViewRenderer, WindowBackground};
    let mut ui = Ui::new();
    let size = DeviceSize {
        width: 12,
        height: 4,
    }
    .at_unit_scale();
    let mode = ui.context().signal(solor::BlendMode::Multiply);
    let view = ui.mount(component(move |_| {
        div()
            .w_full()
            .h_full()
            .paint(move |cx| {
                let tile = Size {
                    width: px(4.),
                    height: size.height,
                };
                for (x, color) in [(4., rgba(0x00ffff80)), (8., rgb(0x00ffff))] {
                    cx.fill_rect(
                        Origin {
                            x: px(x),
                            y: px(0.),
                        },
                        tile,
                        color,
                    )?;
                }
                Ok(())
            })
            .child(
                div()
                    .absolute()
                    .w_full()
                    .h_full()
                    .blend_mode(mode)
                    .bg(rgba(0xff00ff80)),
            )
    }))?;
    ui.layout(view, size)?;
    let mut cpu = solor_render_cpu::CpuRenderer::from(WindowBackground::Transparent);
    for (blend, expected) in [
        (
            solor::BlendMode::Multiply,
            [[128u8, 0, 128, 128], [64, 64, 192, 192], [0, 127, 255, 255]],
        ),
        (
            solor::BlendMode::Overlay,
            [[128, 0, 128, 128], [64, 128, 192, 192], [0, 255, 255, 255]],
        ),
        (
            solor::BlendMode::Darken,
            [[128, 0, 128, 128], [64, 64, 192, 192], [0, 127, 255, 255]],
        ),
        (
            solor::BlendMode::Lighten,
            [
                [128, 0, 128, 128],
                [128, 128, 192, 192],
                [128, 255, 255, 255],
            ],
        ),
        (
            solor::BlendMode::SourceAtop,
            [[0, 0, 0, 0], [64, 64, 128, 128], [128, 127, 255, 255]],
        ),
        (
            solor::BlendMode::DestinationOut,
            [[0, 0, 0, 0], [0, 64, 64, 64], [0, 127, 127, 127]],
        ),
    ] {
        ui.context().set(mode, blend)?;
        ui.flush()?;
        for scale in [1., 1.25, 2.].map(RasterScale) {
            let frame = ui.record_frame(view)?;
            let gpu = pixels_with_clear(
                device,
                queue,
                renderer,
                &frame,
                scale.buffer_size(size)?,
                scale,
                wgpu::Color::TRANSPARENT,
            )?;
            let cpu = cpu.render(frame, size, scale, true)?;
            let tile_width = scale.edge(4.) as usize;
            for (i, pixel) in gpu.as_chunks::<4>().0.iter().enumerate() {
                let tile = (i % cpu.size.width as usize) / tile_width;
                for (channel, value) in pixel.iter().enumerate() {
                    assert!(value.abs_diff(expected[tile][channel]) <= 1);
                    assert!(value.abs_diff(cpu.rgba[4 * i + channel]) <= 1);
                }
            }
        }
    }
    Ok(())
}

fn compare_paths(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &mut Renderer,
) -> Result<()> {
    let size = Size {
        width: px(80.),
        height: px(116.),
    };
    let gradient = linear_gradient(
        33.,
        [
            color_stop(rgba(0x419c7890), 0.),
            color_stop(rgb(0x203772), 0.35),
            color_stop(rgba(0xdf702799), 1.),
        ],
    )?
    .color_space(solor::ColorSpace::Oklab);
    let shader = EffectShader::wgsl(
        "fn effect(uv: vec2f, p: vec4f, size: vec2f) -> vec4f {
            return vec4f(uv * p.xy, size.x / 128., p.a);
        }",
    )?;
    let mut ui = Ui::new();
    let view = ui.mount(component(move |_| {
        div().w_full().h_full().paint(move |cx| {
            let at = |x, y| Origin { x: px(x), y: px(y) };
            cx.with_clip(
                at(4., 2.),
                Size {
                    width: px(70.),
                    height: px(42.),
                },
                |cx| {
                    for (offset, rule, fill) in [
                        (
                            0.,
                            solor::FillRule::EvenOdd,
                            solor::Fill::from(gradient.clone()),
                        ),
                        (40., solor::FillRule::NonZero, rgba(0x40ce9480).into()),
                    ] {
                        let point = |x: f32, y| at(x + offset, y);
                        cx.fill_contours(
                            [
                                [
                                    point(0., 0.),
                                    point(38., 0.),
                                    point(38., 48.),
                                    point(0., 48.),
                                ],
                                [
                                    point(9.125, 10.125),
                                    point(25.75, 32.),
                                    point(9.125, 32.),
                                    point(25.75, 10.125),
                                ],
                                [
                                    point(9.45, 10.125),
                                    point(26.075, 32.),
                                    point(9.45, 32.),
                                    point(26.075, 10.125),
                                ],
                            ],
                            fill,
                            rule,
                        )?;
                    }
                    let fill = shader.with_params([0.8, 0.6, 0., 0.7]);
                    cx.fill_contours(
                        [
                            [at(23., -4.), at(69., -4.), at(69., 21.), at(23., 21.)],
                            [at(35., 4.), at(49., 4.), at(49., 13.), at(35., 13.)],
                        ],
                        fill.clone(),
                        solor::FillRule::EvenOdd,
                    )?;
                    cx.stroke_polyline([at(-6., 34.), at(55., 32.), at(80., 40.)], px(4.), fill)?;
                    cx.stroke_polyline([at(9., -12.), at(9., 42.)], px(5.5), gradient.clone())?;
                    cx.stroke_polyline(
                        [
                            at(0., 6.),
                            at(71., 39.),
                            at(17., 5.),
                            at(17., 5.),
                            at(71., 39.),
                        ],
                        px(2.5),
                        rgba(0xdf513680),
                    )
                },
            )?;
            for (x, cap, join) in [
                (
                    0.,
                    solor::LineCap::Square,
                    solor::LineJoin::Miter { limit: 4. },
                ),
                (
                    26.,
                    solor::LineCap::Butt,
                    solor::LineJoin::Miter { limit: 1. },
                ),
                (52., solor::LineCap::Round, solor::LineJoin::Bevel),
            ] {
                cx.stroke_polyline(
                    [at(x + 10., 70.), at(x + 10., 58.), at(x + 18., 58.)],
                    solor::Stroke {
                        width: px(8.),
                        cap,
                        join,
                        dash: None,
                    },
                    rgba(0xff000080),
                )?;
            }
            for (x, side, rule) in [
                (0., solor::StrokeSide::Inside, solor::FillRule::EvenOdd),
                (26., solor::StrokeSide::Outside, solor::FillRule::EvenOdd),
                (52., solor::StrokeSide::Inside, solor::FillRule::NonZero),
            ] {
                let rect = |left: f32, top, right: f32, bottom| {
                    [
                        at(x + left, top),
                        at(x + right, top),
                        at(x + right, bottom),
                        at(x + left, bottom),
                    ]
                };
                cx.stroke_aligned_contours(
                    [rect(4., 86., 22., 110.), rect(9., 92., 17., 104.)],
                    px(3.),
                    side,
                    rule,
                    rgba(0xff000080),
                )?;
            }
            let ring = [at(30., 68.), at(48., 68.), at(48., 77.), at(30., 77.)];
            let mut reversed = ring;
            reversed.reverse();
            cx.stroke_contours(
                [ring, reversed],
                solor::Stroke {
                    width: px(4.),
                    cap: solor::LineCap::Butt,
                    join: solor::LineJoin::Bevel,
                    dash: None,
                },
                rgba(0xff000080),
            )
        })
    }))?;
    ui.layout(view, size)?;
    let frame = ui.record_frame(view)?;
    for scale in [1., 1.25, 2.].map(RasterScale) {
        let physical = scale.buffer_size(size)?;
        let cpu = Surface::draw_view(&frame, physical, scale)?;
        let gpu = pixels(device, queue, renderer, &frame, physical, scale)?;
        for (x, y, painted) in [
            (6., 54., true),
            (32., 54., false),
            (58., 54., false),
            (20., 55., true),
            (46., 58., false),
            (72., 58., true),
            (43., 68., true),
            (43., 72., false),
            (5., 98., true),
            (8., 98., true),
            (10., 98., false),
            (28., 98., true),
            (31., 98., false),
            (36., 98., true),
            (39., 98., false),
            (57., 98., true),
            (60., 98., false),
        ] {
            let i = (scale.edge(y) as usize * physical.width as usize + scale.edge(x) as usize) * 4;
            let green = if painted { 127 } else { 255 };
            assert!(
                gpu[i + 1].abs_diff(green) <= 1,
                "stroke at ({x}, {y}) with scale {}: {}",
                scale.0,
                gpu[i + 1]
            );
        }
        for (i, (a, b)) in gpu.iter().zip(&cpu.rgba).enumerate() {
            assert!(
                a.abs_diff(*b) <= 2,
                "path byte {i} at scale {}: GPU={a} CPU={b}",
                scale.0
            );
        }
    }
    Ok(())
}

fn compare_borders(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &mut Renderer,
) -> Result<()> {
    use solor::style::BorderStyle;
    let gradient = linear_gradient(
        47.,
        [
            color_stop(rgba(0x9f426585), 0.),
            color_stop(rgb(0xf5b267), 0.3),
            color_stop(rgba(0x295f996c), 1.),
        ],
    )?
    .color_space(solor::ColorSpace::Oklab);
    let radial = gradient
        .clone()
        .gradient_kind(solor::GradientKind::Radial)
        .phase(0.27)?;
    let mut ui = Ui::new();
    let style = ui.context().signal(BorderStyle::Solid);
    let view = ui.mount(component(move |_| {
        div()
            .w_full()
            .h_full()
            .child(
                div().size(px(36.)).p(px(1.5)).child(
                    div()
                        .w_full()
                        .h_full()
                        .rounded(px(8.))
                        .border(px(1.))
                        .border_l(px(4.5))
                        .border_b(px(2.25))
                        .border_color(rgba(0x30629185))
                        .border_left_color(rgba(0xaf3546bc))
                        .border_top_style(style)
                        .border_left_style(BorderStyle::Dotted)
                        .border_right_style(solor::style::BorderStyle::None),
                ),
            )
            .children([(2., 30., 0.125), (35., 34., 4.), (73., 3., 4.)].map(
                |(left, length, width)| {
                    div()
                        .absolute()
                        .left(px(left))
                        .top(px(38.))
                        .w(px(length))
                        .h(px(6.))
                        .border_t(px(width))
                        .border_top_color(rgb(0x291c37))
                        .border_top_style(style)
                },
            ))
            .child(
                div()
                    .absolute()
                    .left(px(38.))
                    .top(px(2.))
                    .w(px(41.))
                    .h(px(32.))
                    .overflow_hidden()
                    .child(
                        div()
                            .absolute()
                            .left(px(-3.5))
                            .top(px(0.75))
                            .w(px(46.25))
                            .h(px(34.))
                            .rounded(px(8.5))
                            .border(px(3.25))
                            .border_l(px(5.75))
                            .border_style(style)
                            .border_fill(gradient)
                            .border_right_fill(radial)
                            .border_bottom_color(rgba(0x4272a5b2)),
                    ),
            )
    }))?;
    let size = Size {
        width: px(82.),
        height: px(47.),
    };
    ui.layout(view, size)?;
    for pattern in [BorderStyle::Solid, BorderStyle::Dashed, BorderStyle::Dotted] {
        ui.context().set(style, pattern)?;
        ui.flush()?;
        let frame = ui.record_frame(view)?;
        for scale in [1., 1.25, 2.].map(RasterScale) {
            let physical = scale.buffer_size(size)?;
            let cpu = Surface::draw_view(&frame, physical, scale)?;
            let gpu = pixels(device, queue, renderer, &frame, physical, scale)?;
            for (i, (a, b)) in gpu.iter().zip(&cpu.rgba).enumerate() {
                assert!(
                    a.abs_diff(*b) <= 3,
                    "{pattern:?} border byte {i} at scale {}: GPU={a} CPU={b}",
                    scale.0
                );
            }
        }
    }
    Ok(())
}

fn compare_patterns(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &mut Renderer,
) -> Result<()> {
    use solor::{Fill, checkerboard, diagonal_stripes};
    let ink = rgba(0x2a449bd3);
    let fills: [Fill; 5] = [
        checkerboard(ink, px(3.25))?.into(),
        checkerboard(ink, px(0.34))?.into(),
        diagonal_stripes(ink, px(1.8), px(3.1))?.into(),
        diagonal_stripes(ink, px(0.09), px(0.24))?.into(),
        diagonal_stripes(ink, px(1.15), px(0.))?.into(),
    ];
    let size = Size {
        width: px(40.),
        height: px(12.),
    };
    let viewport = Size {
        width: size.width,
        height: size.height * (2 * fills.len()) as f32,
    };
    let mut ui = Ui::new();
    let view = ui.mount(component(move |_| {
        div().w_full().h_full().bg(rgb(0xd4c1ae)).paint(move |cx| {
            cx.with_clip(
                Origin {
                    x: px(2.4),
                    y: px(0.),
                },
                viewport,
                |cx| {
                    for (i, fill) in fills.iter().enumerate() {
                        cx.fill_rounded_rect(
                            Origin {
                                x: px(-0.35),
                                y: px(0.25) + size.height * i as f32,
                            },
                            size,
                            px(3.),
                            fill.clone(),
                        )?;
                        let top = size.height * (fills.len() + i) as f32;
                        let at = |x, y| Origin {
                            x: px(x),
                            y: top + px(y),
                        };
                        cx.fill_contours(
                            [
                                [at(-2.25, 0.5), at(38.5, 0.5), at(35., 11.5), at(0., 11.5)],
                                [at(14., 3.), at(24., 3.), at(24., 9.), at(14., 9.)],
                            ],
                            fill.clone(),
                            solor::FillRule::EvenOdd,
                        )?;
                    }
                    Ok(())
                },
            )
        })
    }))?;
    ui.layout(view, viewport)?;
    let frame = ui.record_frame(view)?;
    for scale in [1., 1.25, 2.].map(RasterScale) {
        let physical = scale.buffer_size(viewport)?;
        let cpu = Surface::draw_view(&frame, physical, scale)?;
        let gpu = pixels(device, queue, renderer, &frame, physical, scale)?;
        for (i, (a, b)) in gpu.iter().zip(&cpu.rgba).enumerate() {
            let x = i / 4 % physical.width as usize;
            let y = i / 4 / physical.width as usize;
            assert!(
                a.abs_diff(*b) <= 2,
                "pattern at ({x},{y}) scale={} GPU={a} CPU={b}",
                scale.0
            );
        }
    }
    Ok(())
}

fn compare_gradients(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &mut Renderer,
) -> Result<()> {
    use solor::{
        ColorSpace, Gradient,
        GradientKind::{Angular, Diamond, Linear, Radial},
    };

    // Odd, rectangular bounds put a device sample exactly at the angular center at 1x.
    let tile = Size {
        width: px(37.),
        height: px(21.),
    };
    let viewport = Size {
        width: tile.width * 8.,
        height: tile.height * 4. + px(20.),
    };
    let mut tiles = Vec::new();
    let rows = [
        (0., None, 0.),
        (90., None, 0.18),
        (37., Some(0.), 0.),
        (37., Some(0.73), 0.),
    ];
    for (row, (angle, phase, seam)) in rows.into_iter().enumerate() {
        for (col, kind) in [Linear, Radial, Angular, Diamond].into_iter().enumerate() {
            let mut gradient = Gradient::new(
                kind,
                angle,
                [
                    color_stop(rgb(0x040119), 0.08),
                    color_stop(rgba(0xfea61691), 0.46),
                    color_stop(rgba(0x12856237), 0.46),
                    color_stop(rgba(0x00ff1100), 0.68),
                    color_stop(rgb(0x65aabc), 0.87),
                ],
            )?
            .gradient_midpoint(2, 0.27)?
            .opacity(0.82)?;
            if let Some(phase) = phase {
                gradient = gradient.phase(phase)?;
            }
            if kind == Angular {
                gradient = gradient.angular_seam_width(seam)?;
            }
            for (index, space) in [ColorSpace::Srgb, ColorSpace::Oklab]
                .into_iter()
                .enumerate()
            {
                let origin = Origin {
                    x: tile.width * (2 * col + index) as f32,
                    y: tile.height * row as f32,
                };
                tiles.push((origin, gradient.clone().color_space(space)));
            }
        }
    }
    let points = solor::PointGradient::new(
        [
            ([0.1, 0.3], rgba(0xf02010ff), 0.6),
            ([0.7, 0.1], rgba(0x40ff1080), 0.4),
            ([0.2, 0.9], rgba(0x0088ff00), 0.8),
            ([0.9, 0.7], rgba(0x6020b0bf), 0.5),
        ]
        .map(|(position, color, radius)| solor::GradientPoint {
            position,
            color,
            radius,
        }),
    )?;
    let equal_weights = solor::PointGradient::new(
        [
            rgb(0xff0000),
            rgba(0x00ff0000),
            rgba(0x00ff0000),
            rgba(0x00ff0000),
        ]
        .map(|color| solor::GradientPoint {
            position: [0.5; 2],
            color,
            radius: 0.5,
        }),
    )?;
    let mut ui = Ui::new();
    let view = ui.mount(component(move |_| {
        div().w_full().h_full().paint(move |cx| {
            for (origin, gradient) in &tiles {
                cx.fill_rect(*origin, tile, gradient.clone())?;
            }
            let at = |x, y| Origin { x: px(x), y: px(y) };
            cx.fill_rect(
                at(0., 84.),
                Size {
                    width: px(40.),
                    height: px(20.),
                },
                points.clone(),
            )?;
            cx.fill_polygon(
                [at(44., 84.), at(84., 84.), at(84., 104.), at(44., 104.)],
                points.clone(),
            )?;
            cx.fill_rect(
                at(88., 84.),
                Size {
                    width: px(40.),
                    height: px(20.),
                },
                equal_weights.clone(),
            )?;
            Ok(())
        })
    }))?;
    ui.layout(view, viewport)?;
    let frame = ui.record_frame(view)?;
    for scale in [1., 1.25, 2.].map(RasterScale) {
        let size = scale.buffer_size(viewport)?;
        let cpu = Surface::draw_view(&frame, size, scale)?;
        // Rectangles and contours use the same local paint box.
        let pixel = |x: f64, y: f64| {
            let offset =
                4 * ((y * scale.0) as usize * size.width as usize + (x * scale.0) as usize);
            &cpu.rgba[offset..offset + 4]
        };
        assert_eq!(pixel(100., 90.), [255, 191, 191, 255]);
        assert_eq!(pixel(4., 90.), pixel(48., 90.));
        assert_ne!(pixel(4., 90.), pixel(36., 98.));
        let gpu = pixels(device, queue, renderer, &frame, size, scale)?;
        for (i, (actual, expected)) in gpu.iter().zip(&cpu.rgba).enumerate() {
            assert!(
                actual.abs_diff(*expected) <= 2,
                "gradient at ({}, {}), scale={}, GPU={actual}, CPU={expected}",
                i / 4 % size.width as usize,
                i / 4 / size.width as usize,
                scale.0
            );
        }
    }
    Ok(())
}

fn compare_replaced_images(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &mut Renderer,
) -> Result<()> {
    use solor::{
        ImageAsset, ImageFill, ImageSampling, image, percent, raster::Clip, style::ObjectFit,
    };

    let asset = |t: u8| {
        let row = [
            [255, 0, 255, 255],
            [t, 44, 99, 255],
            [0, 255, 183, 96],
            [200, 0, 31, 0],
            [255, 0, 255, 255],
        ];
        ImageAsset::from_rgba8(5, 2, row.repeat(2).into_flattened())
    };
    let first = asset(200)?;
    let second = asset(40)?;
    let tile = first.region(Clip {
        left: 1,
        top: 0,
        right: 4,
        bottom: 2,
    })?;
    let translucent = first.region(Clip {
        left: 2,
        top: 0,
        right: 3,
        bottom: 1,
    })?;
    let mut ui = Ui::new();
    let current = ui.context().signal(first.clone());
    let fit = ui.context().signal(ObjectFit::Contain);
    let viewport = Size {
        width: px(48.),
        height: px(32.),
    };
    let view = ui.mount(component(move |_| {
        div()
            .w_full()
            .h_full()
            .bg(rgb(0x192b31))
            .child(
                image(current)
                    .absolute()
                    .left(px(1.))
                    .top(px(2.))
                    .w(px(19.))
                    .h(px(17.))
                    .object_fit(fit),
            )
            .child(
                div()
                    .absolute()
                    .left(px(14.))
                    .top(px(12.))
                    .w(px(21.))
                    .h(px(15.))
                    .bg(current)
                    .object_position_x(percent(100.))
                    .object_fit(ObjectFit::Cover),
            )
            .child(div().w_full().h_full().paint(move |cx| {
                for (y, sampling) in [
                    (3.0f32, ImageSampling::Linear),
                    (17., ImageSampling::Nearest),
                ] {
                    let region: ImageFill = tile.clone().with_sampling(sampling);
                    let at = |x, dy| Origin {
                        x: px(x),
                        y: px(y + dy),
                    };
                    cx.with_clip(
                        at(2., 0.),
                        Size {
                            width: px(24.),
                            height: px(11.),
                        },
                        |cx| {
                            cx.fill_contours(
                                [
                                    [at(-3., 1.), at(28., -1.), at(26., 12.), at(0., 9.)],
                                    [at(9., 2.), at(16., 2.), at(16., 8.), at(9., 8.)],
                                ],
                                region.clone(),
                                solor::FillRule::EvenOdd,
                            )
                        },
                    )?;
                    for x in [30., 37.] {
                        cx.paint_image(
                            at(x, 0.),
                            Size {
                                width: px(14.),
                                height: px(12.),
                            },
                            &region,
                            ObjectFit::Fill,
                        )?;
                    }
                    for x in [29.25, 35.75, 42.25] {
                        cx.paint_tile(
                            at(x, 9.25),
                            Size {
                                width: px(6.5),
                                height: px(3.5),
                            },
                            &translucent,
                        )?;
                    }
                }
                Ok(())
            }))
    }))?;
    for (next, mode) in [
        (first.clone(), ObjectFit::Contain),
        (second, ObjectFit::Cover),
        (asset(130)?, ObjectFit::ScaleDown),
        (first, ObjectFit::None),
    ] {
        ui.context().set(current, next)?;
        ui.context().set(fit, mode)?;
        ui.flush()?;
        ui.layout(view, viewport)?;
        let frame = ui.record_frame(view)?;
        for scale in [1., 1.25, 2.].map(RasterScale) {
            let size = scale.buffer_size(viewport)?;
            let expected = Surface::draw_view(&frame, size, scale)?;
            let actual = pixels(device, queue, renderer, &frame, size, scale)?;
            for (i, (a, b)) in actual
                .as_chunks::<4>()
                .0
                .iter()
                .zip(expected.rgba.as_chunks::<4>().0)
                .enumerate()
            {
                assert!(
                    a.iter().zip(b).all(|(a, b)| a.abs_diff(*b) <= 3),
                    "fit={mode:?}, scale={}, pixel=({},{}), GPU={a:?}, CPU={b:?}",
                    scale.0,
                    i % size.width as usize,
                    i / size.width as usize
                );
            }
        }
    }
    Ok(())
}

fn compare_magnified_fills(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &mut Renderer,
) -> Result<()> {
    let mut ui = Ui::new();
    let image =
        solor::ImageFill::from(solor::ImageAsset::from_rgba8(1, 1, vec![36, 170, 20, 255])?);
    let split = solor::ImageFill::from(solor::ImageAsset::from_rgba8(
        2,
        1,
        vec![220, 35, 15, 255, 14, 77, 194, 255],
    )?)
    .with_sampling(solor::ImageSampling::Nearest);
    let logical = Size {
        width: px(32.),
        height: px(24.),
    };
    let view = ui.mount(component(move |_| {
        div().w_full().h_full().paint(move |cx| {
            let size = Size {
                width: px(33_554_432.),
                height: px(8.),
            };
            let at = |y| Origin {
                x: px(-16_777_216.),
                y: px(y),
            };
            cx.fill_rect(at(0.), size, rgb(0xe8aa14))?;
            cx.paint_image(at(8.), size, &image, solor::style::ObjectFit::Fill)?;
            cx.paint_image(
                Origin {
                    x: px(-134_217_712.),
                    y: px(16.),
                },
                Size {
                    width: px(268_435_456.),
                    height: px(8.),
                },
                &split,
                solor::style::ObjectFit::Fill,
            )
        })
    }))?;
    ui.layout(view, logical)?;
    let frame = ui.record_frame(view)?;
    let size = RasterScale::ONE.buffer_size(logical)?;
    let actual = pixels(device, queue, renderer, &frame, size, RasterScale::ONE)?;
    let expected = Surface::draw_view(&frame, size, RasterScale::ONE)?;
    assert!(
        actual
            .iter()
            .zip(&expected.rgba)
            .all(|(a, b)| a.abs_diff(*b) <= 1)
    );
    Ok(())
}

fn check_timed_text(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &mut Renderer,
) -> Result<()> {
    use solor_effects::{TimedText, TimedTextStyle, TimedTextUnit};
    use std::time::Duration;
    let ms = Duration::from_millis;
    let mut ui = Ui::with_font(
        include_bytes!("../../../fixtures/fonts/NotoSansCJKsc-fixture.otf").to_vec(),
    )?;
    let position = ui.context().signal(ms(0));
    let line = TimedText::new(
        &ui.context(),
        "Ag",
        vec![
            TimedTextUnit::new(0..1, ms(0)..ms(100)).group(0),
            TimedTextUnit::new(1..2, ms(120)..ms(200)).group(0),
        ],
        &solor::style::Typography {
            size: px(20.),
            line_height: px(30.),
            ..Default::default()
        },
        TimedTextStyle {
            active: rgb(0xff1111),
            inactive: rgb(0x181818),
            ..Default::default()
        },
    )?;
    let view = ui.mount(component(move |_| line.element(position)))?;
    let logical = Size {
        width: px(64.),
        height: px(40.),
    };
    ui.layout(view, logical)?;
    let scale = RasterScale(1.25);
    let size = scale.buffer_size(logical)?;
    let mut frames = Vec::new();
    for t in [0, 60, 110, 200, 60] {
        ui.context().set(position, ms(t))?;
        ui.flush()?;
        let frame = ui.record_frame(view)?;
        let offsets: Vec<_> = frame
            .draws()
            .iter()
            .filter_map(|draw| match draw {
                solor::Draw::Text { origin, .. } => Some(origin.y),
                _ => None,
            })
            .collect();
        assert!(offsets.len() >= 2 && offsets.iter().all(|y| *y == offsets[0]));
        frames.push((
            Surface::draw_view(&frame, size, scale)?.rgba,
            pixels(device, queue, renderer, &frame, size, scale)?,
        ));
    }
    for pair in frames[..4].windows(2) {
        assert!(pair[0].0 != pair[1].0 && pair[0].1 != pair[1].1);
    }
    assert!(
        frames[1] == frames[4],
        "seek must reproduce the earlier frame on both renderers"
    );
    Ok(())
}

fn check_text_pair(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &mut Renderer,
) -> Result<()> {
    let mut ui = Ui::with_font(
        include_bytes!("../../../fixtures/fonts/NotoSansCJKsc-fixture.otf").to_vec(),
    )?;
    let label = ui.context().signal(solor::SharedString::from("Ag"));
    let tint = ui.context().signal(solor::Ink::Solid(rgb(0xff0000)));
    let text = move || {
        solor::text(label)
            .w_full()
            .text_size(px(20.))
            .text_color(tint)
    };
    let pair = ui.mount(component(move |_| {
        solor::layer_pair(
            "fn compose(uv: vec2f, p: vec4f, size: vec2f) -> vec4f { return sample_first(uv); }",
            [0.; 4],
            text(),
            div(),
        )
    }))?;
    let reference = ui.mount(component(move |_| div().w_full().h_full().child(text())))?;
    let size = Size {
        width: px(80.),
        height: px(32.),
    };
    let scale = RasterScale(1.25);
    let dims = scale.buffer_size(size)?;
    let edits = [("Ag", 0xff0000), ("Ag", 0x0000ff), ("gA", 0x0000ff)];
    let mut expected = Vec::new();
    for (value, color) in edits {
        ui.context().set(label, value.into())?;
        ui.context().set(tint, solor::Ink::Solid(rgb(color)))?;
        ui.flush()?;
        ui.layout(reference, size)?;
        expected.push(pixels(
            device,
            queue,
            renderer,
            &ui.record_frame(reference)?,
            dims,
            scale,
        )?);
    }
    assert!(expected.windows(2).all(|frames| frames[0] != frames[1]));
    for ((value, color), expected) in edits.into_iter().zip(expected) {
        ui.context().set(label, value.into())?;
        ui.context().set(tint, solor::Ink::Solid(rgb(color)))?;
        ui.flush()?;
        ui.layout(pair, size)?;
        let actual = pixels(
            device,
            queue,
            renderer,
            &ui.record_frame(pair)?,
            dims,
            scale,
        )?;
        assert!(actual.iter().zip(expected).all(|(a, b)| a.abs_diff(b) <= 1));
    }
    Ok(())
}

fn compare_text(device: &wgpu::Device, queue: &wgpu::Queue, renderer: &mut Renderer) -> Result<()> {
    let mut ui = Ui::with_font(
        include_bytes!("../../../fixtures/fonts/NotoSansCJKsc-fixture.otf").to_vec(),
    )?;
    use solor::{ColorSpace, GradientKind, Ink};
    let blue = Ink::from(rgb(0x143a91));
    let tint = ui.context().signal(blue.clone());
    let size = Size {
        width: px(72.),
        height: px(58.),
    };
    let effect = EffectShader::wgsl(
        "fn effect(uv: vec2f, p: vec4f, size: vec2f) -> vec4f {
            let front = smoothstep(p.x - 5., p.x + 5., uv.x * size.x);
            return vec4f(p.y, uv.y, uv.x, (1. - front) * p.z + p.w);
        }",
    )?;
    let background = effect.with_params([24., 0.8, 0.08, 0.08]);
    let view = ui.mount(component(move |_| {
        div().w_full().h_full().bg(background).child(
            div()
                .absolute()
                .left(px(5.25))
                .top(px(4.5))
                .w(px(54.))
                .h(px(47.))
                .overflow_hidden()
                .child(
                    solor::text("Ag 中 Ag Ag 中 Ag Ag")
                        .relative()
                        .left(px(-6.25))
                        .w(px(67.))
                        .text_size(px(18.))
                        .underline_wavy()
                        .underline_thickness(px(1.35))
                        .text_color(tint),
                ),
        )
    }))?;
    let ramp = linear_gradient(
        124.,
        [
            color_stop(rgb(0x032b56), 0.),
            color_stop(rgba(0xe3323e90), 0.52),
            color_stop(rgb(0x0b8247), 1.),
        ],
    )?;
    let angular = ramp
        .clone()
        .gradient_kind(GradientKind::Angular)
        .color_space(ColorSpace::Oklab)
        .phase(0.24)?;
    for color in [
        blue,
        ramp.into(),
        effect.with_params([19., 0.12, 1.4, 0.04]).into(),
        effect.with_params([43., 0.55, 0.75, 0.1]).into(),
        angular.into(),
        rgba(0xad153fa0).into(),
    ] {
        ui.context().set(tint, color)?;
        ui.flush()?;
        ui.layout(view, size)?;
        let frame = ui.record_frame(view)?;
        assert!(frame.draws().iter().any(
            |d| matches!(d, solor::Draw::Text { paragraph, .. } if paragraph.lines.len() > 1)
        ));
        assert!(
            frame
                .draws()
                .iter()
                .any(|d| matches!(d, solor::Draw::WavyUnderline { .. }))
        );
        for scale in [1., 1.25, 2.].map(RasterScale) {
            let physical = scale.buffer_size(size)?;
            let cpu = Surface::draw_view(&frame, physical, scale)?;
            let gpu = pixels(device, queue, renderer, &frame, physical, scale)?;
            assert!(cpu.rgba.iter().any(|c| *c < 180));
            for (i, (a, b)) in gpu.iter().zip(&cpu.rgba).enumerate() {
                assert!(
                    a.abs_diff(*b) <= 2,
                    "scale={}, byte={i}, GPU={a}, CPU={b}",
                    scale.0
                );
            }
        }
    }
    Ok(())
}

fn compare_text_runs(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &mut Renderer,
) -> Result<()> {
    use solor::{
        Ink,
        layout::Query,
        style::FontStyle,
        text::{FontRun, InkRun},
    };
    let mut ui = Ui::with_font(
        include_bytes!("../../../fixtures/fonts/NotoSansCJKsc-fixture.otf").to_vec(),
    )?;
    let run = FontRun {
        range: 1..4,
        weight: Some(650),
        style: Some(FontStyle::Italic),
        letter_spacing: Some(px(1.5)),
        ..Default::default()
    };
    let paragraph = ui.context().shape_text_runs(
        "A中 B中",
        &Default::default(),
        &[run],
        Query::Exact(px(36.)),
    )?;
    assert!(paragraph.lines.len() > 1);
    let size = Size {
        width: px(40.),
        height: px(64.),
    };
    let neutral = Ink::from(rgb(0x181818));
    let tint = ui.context().signal(neutral.clone());
    let highlight = ui.context().signal(false);
    let mut rectangles = Vec::new();
    paragraph.visit_range_bounds(1..6, size, |at, extent| rectangles.push((at, extent)));
    assert_eq!(rectangles.len(), 2);
    let view = ui.mount(component(move |_| {
        div().w_full().h_full().paint(move |cx| {
            if *cx.read(highlight)? {
                cx.highlight_text_ranges(
                    &paragraph,
                    size,
                    &[
                        InkRun {
                            range: 1..6,
                            ink: rgba(0x33cc667f).into(),
                        },
                        InkRun {
                            range: 6..9,
                            ink: rgb(0xffaa33).into(),
                        },
                    ],
                )?;
            }
            let run = InkRun {
                range: 1..6,
                ink: cx.read(tint)?.clone(),
            };
            cx.draw_paragraph_runs(paragraph.clone(), size, neutral.clone(), &[run])
        })
    }))?;
    ui.layout(view, size)?;
    let gradient = linear_gradient(
        75.,
        [color_stop(rgb(0xff2040), 0.), color_stop(rgb(0x9020ff), 1.)],
    )?;
    let before = ui.record_frame(view)?;
    ui.context().set(tint, gradient.into())?;
    ui.flush()?;
    let after = ui.record_frame(view)?;
    ui.context().set(highlight, true)?;
    ui.flush()?;
    let highlighted = ui.record_frame(view)?;
    let (backgrounds, glyphs) = highlighted.draws().split_at(3);
    assert_eq!(glyphs, after.draws());
    for (draw, (at, extent)) in backgrounds.iter().zip(&rectangles) {
        assert!(
            matches!(draw, solor::Draw::Fill { origin, size, .. } if origin == at && size == extent)
        );
    }
    for scale in [1., 1.25, 2.].map(RasterScale) {
        let physical = scale.buffer_size(size)?;
        let plain = Surface::draw_view(&before, physical, scale)?;
        let cpu = Surface::draw_view(&after, physical, scale)?;
        let gpu = pixels(device, queue, renderer, &after, physical, scale)?;
        assert!(gpu.iter().zip(&cpu.rgba).all(|(a, b)| a.abs_diff(*b) <= 2));
        let highlighted_cpu = Surface::draw_view(&highlighted, physical, scale)?;
        let highlighted_gpu = pixels(device, queue, renderer, &highlighted, physical, scale)?;
        assert!(
            highlighted_gpu
                .iter()
                .zip(&highlighted_cpu.rgba)
                .all(|(a, b)| a.abs_diff(*b) <= 2)
        );
        assert_ne!(cpu.rgba, highlighted_cpu.rgba);
        let pairs = plain
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .zip(cpu.rgba.as_chunks::<4>().0);
        assert!(pairs.clone().any(|(a, b)| a != b));
        assert!(pairs.clone().any(|(a, b)| a == b && a[0] < 100));
    }
    Ok(())
}

fn compare_host_text(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &mut Renderer,
) -> Result<()> {
    use solor::{
        raster::Clip,
        text::{
            Line, PlatformText, PlatformTextLayout, PlatformTextRaster, PlatformTextRequest,
            TextMaskSink, TextMaskSource,
        },
    };
    use std::{cell::Cell, io, rc::Rc};

    struct HostText(Rc<Cell<usize>>);
    impl PlatformText for HostText {
        fn layout(&self, _: PlatformTextRequest<'_>) -> solor::layout::Result<PlatformTextLayout> {
            Ok(PlatformTextLayout {
                lines: vec![Line {
                    source_line: 0,
                    source_start: 0,
                    top: 0.,
                    baseline: 12.,
                    height: 16.,
                    width: 16.,
                    glyphs: Default::default(),
                }],
                raster: PlatformTextRaster::new(Self(self.0.clone())),
            })
        }
    }
    impl TextMaskSource for HostText {
        fn rasterize(
            &self,
            origin: Origin,
            scale: RasterScale,
            clip: Clip,
            sink: &mut TextMaskSink<'_>,
        ) -> io::Result<()> {
            self.0.set(self.0.get() + 1);
            for (x, y, w, h, alpha) in [
                (0., 0., 10., 6., 160),
                (10., 0., 6., 10., 210),
                (0., 6., 10., 10., 90),
            ] {
                let at = Origin {
                    x: origin.x + px(x),
                    y: origin.y + px(y),
                };
                let bounds = scale
                    .bounds(
                        at,
                        Size {
                            width: px(w),
                            height: px(h),
                        },
                    )
                    .intersect(clip);
                if !bounds.empty() {
                    let len = (bounds.right - bounds.left) * (bounds.bottom - bounds.top);
                    sink(bounds, &vec![alpha; len as usize])?;
                }
            }
            Ok(())
        }
    }

    let calls = Rc::new(Cell::new(0));
    let mut ui = Ui::new();
    ui.set_default_platform_text(Rc::new(HostText(calls.clone())));
    let view = ui.mount(component(|_| {
        div()
            .p(px(3.))
            .child(solor::text("Host text").text_color(rgb(0x143a91)))
    }))?;
    let size = Size {
        width: px(40.),
        height: px(30.),
    };
    ui.layout(view, size)?;
    let frame = ui.record_frame(view)?;
    // Wrap a partially occupied row, then check the original masks after a page change.
    renderer.trim_cache();
    for (scale, misses) in [(1., 1), (1.5, 1), (24., 1), (32., 1), (1., 0)] {
        let scale = RasterScale(scale);
        let physical = scale.buffer_size(size)?;
        let before = calls.get();
        let first = pixels(device, queue, renderer, &frame, physical, scale)?;
        let cached = pixels(device, queue, renderer, &frame, physical, scale)?;
        assert_eq!(calls.get(), before + misses);
        assert_eq!(first, cached);
        let cpu = Surface::draw_view(&frame, physical, scale)?;
        assert!(cpu.rgba.iter().any(|byte| *byte != 255));
        assert!(
            first
                .iter()
                .zip(&cpu.rgba)
                .all(|(a, b)| a.abs_diff(*b) <= 2)
        );
    }
    Ok(())
}

fn check_svg_pair(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &mut Renderer,
) -> Result<()> {
    use solor::{SvgAsset, svg};
    let left = SvgAsset::from_bytes(br#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20"><rect width="10" height="20" fill="red"/></svg>"#)?;
    let right = SvgAsset::from_bytes(br#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20"><rect x="10" width="10" height="20" fill="blue"/></svg>"#)?;
    let mut ui = Ui::new();
    let asset = ui.context().signal(left);
    let tint = ui.context().signal(solor::Ink::from(rgb(0x00ff00)));
    let view = ui.mount(component(move |_| {
        solor::layer_pair(
            "fn compose(uv: vec2f, p: vec4f, size: vec2f) -> vec4f {
            return mix(sample_first(uv), sample_second(uv), 0.5);
        }",
            [0.; 4],
            svg(asset).size(px(20.)).text_color(tint),
            svg(asset).size(px(20.)).preserve_colors(),
        )
    }))?;
    let size = Size {
        width: px(20.),
        height: px(20.),
    };
    let scale = RasterScale(1.25);
    let dims = scale.buffer_size(size)?;
    let mut sample = |ui: &mut Ui, x: usize| -> Result<[u8; 4]> {
        ui.flush()?;
        ui.layout(view, size)?;
        let data = pixels(
            device,
            queue,
            renderer,
            &ui.record_frame(view)?,
            dims,
            scale,
        )?;
        let pos = 4 * (10 * dims.width as usize + x);
        Ok(data[pos..pos + 4].try_into()?)
    };
    let yellow = sample(&mut ui, 5)?;
    assert!(yellow[0].abs_diff(128) <= 1 && yellow[1].abs_diff(128) <= 1 && yellow[2] == 0);
    ui.context().set(tint, solor::Ink::from(rgb(0xff0000)))?;
    assert_eq!(sample(&mut ui, 5)?, [255, 0, 0, 255]);
    ui.context().set(asset, right)?;
    assert_eq!(sample(&mut ui, 5)?, [255; 4]);
    let purple = sample(&mut ui, 20)?;
    assert!(purple[0].abs_diff(128) <= 1 && purple[1] == 0 && purple[2].abs_diff(128) <= 1);
    Ok(())
}

fn compare_svg(device: &wgpu::Device, queue: &wgpu::Queue, renderer: &mut Renderer) -> Result<()> {
    use solor::{Ink, SvgAsset, style::ObjectFit, svg};
    let art = SvgAsset::from_bytes(
        br#"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20">
        <defs><linearGradient id="ink"><stop stop-color="gold"/><stop offset="1" stop-color="red"/></linearGradient></defs>
        <path fill="url(#ink)" d="M0 0h17l10 20H0z"/><circle cx="23" cy="8" r="8" fill="blue" opacity=".6"/>
    </svg>"#,
    )?;
    let mut ui = Ui::new();
    let solid = Ink::from(rgba(0x2745adcc));
    let tint = ui.context().signal(solid.clone());
    let fit = ui.context().signal(ObjectFit::Cover);
    let view = ui.mount(component(move |_| {
        div()
            .w_full()
            .h_full()
            .bg(rgb(0x93b3ae))
            .text_color(tint)
            .child(
                svg(art.clone())
                    .absolute()
                    .top(px(1.5))
                    .left(px(-3.25))
                    .w(px(29.))
                    .h(px(23.))
                    .object_fit(fit),
            )
            .child(
                svg(art.clone())
                    .absolute()
                    .top(px(12.25))
                    .left(px(26.5))
                    .w(px(22.))
                    .h(px(18.))
                    .object_fit(fit)
                    .rounded(px(6.)),
            )
            .child(
                svg(art)
                    .preserve_colors()
                    .absolute()
                    .left(px(43.25))
                    .top(px(-1.5))
                    .w(px(27.))
                    .h(px(19.))
                    .object_fit(fit)
                    .rounded(px(5.5)),
            )
    }))?;
    let viewport = Size {
        width: px(67.),
        height: px(32.),
    };
    let gradient = linear_gradient(
        127.,
        [
            color_stop(rgba(0x2730fe5a), 0.),
            color_stop(rgb(0xef5321), 1.),
        ],
    )?;
    let shader = EffectShader::wgsl(
        "fn effect(uv:vec2f, p:f32)->vec4f {return vec4f(uv.x, p, uv.y, 0.8);}",
    )?;
    for (ink, mode) in [
        (solid, ObjectFit::Cover),
        (gradient.into(), ObjectFit::Cover),
        (shader.with_params(0.28).into(), ObjectFit::Contain),
    ] {
        ui.context().set(tint, ink)?;
        ui.context().set(fit, mode)?;
        ui.flush()?;
        ui.layout(view, viewport)?;
        let frame = ui.record_frame(view)?;
        for scale in [1., 1.25, 2.].map(RasterScale) {
            let size = scale.buffer_size(viewport)?;
            let cpu = Surface::draw_view(&frame, size, scale)?;
            let gpu = pixels(device, queue, renderer, &frame, size, scale)?;
            assert!(cpu.rgba.iter().any(|c| *c < 180));
            for (i, (a, b)) in gpu.iter().zip(&cpu.rgba).enumerate() {
                let x = i / 4 % size.width as usize;
                let y = i / 4 / size.width as usize;
                assert!(
                    a.abs_diff(*b) <= 2,
                    "SVG fit={mode:?} scale={} at ({x},{y}) GPU={a}, CPU={b}",
                    scale.0
                );
            }
        }
    }
    Ok(())
}

fn compare_scrolling_svg(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &mut Renderer,
) -> Result<()> {
    let art = solor::SvgAsset::from_bytes(
        br#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20">
          <path fill="red" d="M0 0h20v6H0z"/>
          <path stroke="blue" stroke-width="8" stroke-dasharray="12 2" d="M0 16H20"/>
        </svg>"#,
    )?;
    let mut ui = Ui::new();
    let placement = ui.context().signal((px(0.), px(19.)));
    let preview = ui.context().signal(false);
    let view = ui.mount(component(move |_| {
        div().w_full().h_full().bg(rgb(0xffffff)).paint(move |cx| {
            let (y, side) = *cx.read(placement)?;
            let art = art.clone().with_zoom_preview(*cx.read(preview)?);
            let tile = Size {
                width: side,
                height: side,
            };
            cx.paint_color_svg(Origin { x: px(0.), y }, tile, &art)?;
            cx.paint_svg(Origin { x: px(20.), y }, tile, &art, rgb(0x008800))
        })
    }))?;
    let scale = RasterScale(1.25);
    let logical = Size {
        width: px(40.),
        height: px(128.),
    };
    let size = scale.buffer_size(logical)?;
    ui.layout(view, logical)?;
    let mut warm = None;
    for y in [0., -1.1, -6., -24., -13.] {
        ui.context().set(placement, (px(y), px(19.)))?;
        ui.flush()?;
        let frame = ui.record_frame(view)?;
        let cpu = Surface::draw_view(&frame, size, scale)?;
        let gpu = pixels(device, queue, renderer, &frame, size, scale)?;
        assert!(gpu == cpu.rgba, "SVG crop at {y}");
        if y == -13. {
            let tinted = scale.edge(20.) as usize * 4;
            assert_eq!(&gpu[..4], &[0, 0, 255, 255]);
            assert_eq!(&gpu[tinted..tinted + 4], &[0, 136, 0, 255]);
        }
        let stats = renderer.cache_stats();
        let misses = (stats.images.misses, stats.masks.misses);
        assert_eq!(misses, *warm.get_or_insert(misses), "SVG re-upload at {y}");
    }
    // The blue band crosses the viewport while the cached source stays fixed.
    for (start, offsets) in [(-2400., [1., 2., 4., 7.]), (-4000., [1., 2., 3., 4.])] {
        let mut warm = None;
        for offset in offsets {
            let y = start - offset;
            ui.context().set(placement, (px(y), px(4096.)))?;
            ui.flush()?;
            let frame = ui.record_frame(view)?;
            let gpu = pixels(device, queue, renderer, &frame, size, scale)?;
            assert!(gpu == Surface::draw_view(&frame, size, scale)?.rgba);
            let bottom = scale.edge(f64::from(y) + 4096.) as usize;
            let (blue, white) = if bottom < size.height as usize {
                (bottom - 1, bottom)
            } else {
                let top = bottom - scale.edge(4096.) as usize * 8 / 20;
                (top, top - 1)
            };
            let row = |y: usize| y * size.width as usize * 4;
            assert_eq!(&gpu[row(white)..][..4], &[255; 4]);
            assert_eq!(&gpu[row(blue)..][..4], &[0, 0, 255, 255]);
            assert_eq!(&gpu[row(blue) + 25 * 4..][..4], &[0, 136, 0, 255]);
            let stats = renderer.cache_stats();
            let misses = (stats.images.misses, stats.masks.misses);
            assert_eq!(misses, *warm.get_or_insert(misses), "SVG re-upload at {y}");
        }
    }
    // Pin the blue edge to the middle of the viewport, then release without resizing.
    let mut preview_misses = None;
    let mut last_preview = Vec::new();
    for (side, active) in [(4096., true), (4120., true), (4120., false)] {
        ui.context()
            .set(placement, (px(64. - side * 0.6), px(side)))?;
        ui.context().set(preview, active)?;
        ui.flush()?;
        let frame = ui.record_frame(view)?;
        let gpu = pixels(device, queue, renderer, &frame, size, scale)?;
        let cpu = Surface::draw_view(&frame, size, scale)?;
        assert!(gpu.iter().zip(&cpu.rgba).all(|(a, b)| a.abs_diff(*b) <= 2));
        for (y, expected) in [(76, [255, 255, 255, 255]), (84, [0, 0, 255, 255])] {
            assert_eq!(&gpu[y * size.width as usize * 4..][..4], &expected);
        }
        if active {
            let stats = renderer.cache_stats();
            let misses = (stats.images.misses, stats.masks.misses);
            assert_eq!(misses, *preview_misses.get_or_insert(misses));
            last_preview = gpu;
        } else {
            assert_ne!(gpu, last_preview);
        }
    }
    // Alternate two clipped views of the lower blue band across a zoom level.
    ui.context().set(preview, true)?;
    let mut warm = None;
    for i in 0..6 {
        let (side, bottom, expected) = if i % 2 == 0 {
            (4096., 64., [0, 0, 255, 255])
        } else {
            (5000., 40., [255; 4])
        };
        ui.context().set(placement, (px(bottom - side), px(side)))?;
        ui.flush()?;
        let frame = ui.record_frame(view)?;
        let gpu = pixels(device, queue, renderer, &frame, size, scale)?;
        let offset = 60 * size.width as usize * 4;
        assert_eq!(&gpu[offset..offset + 4], &expected);
        if i >= 3 {
            let misses = renderer.cache_stats().images.misses;
            assert_eq!(misses, *warm.get_or_insert(misses));
        }
    }
    Ok(())
}

fn check_svg_path_preview(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &mut Renderer,
) -> Result<()> {
    let at = |x, y| Origin { x: px(x), y: px(y) };
    let size = |w, h| Size {
        width: px(w),
        height: px(h),
    };
    let logical = size(128., 64.);
    let scale = RasterScale(1.25);
    let buffer = scale.buffer_size(logical)?;
    let gradients = solor::SvgAsset::from_bytes(
        br#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="32">
          <linearGradient id="a" x1=".2" x2=".6" y2=".3" gradientTransform="skewX(28)" spreadMethod="reflect">
            <stop stop-color="red"/><stop offset="1" stop-color="blue" stop-opacity=".2"/>
          </linearGradient>
          <radialGradient id="b" r=".3" spreadMethod="repeat">
            <stop stop-color="blue"/><stop offset=".5" stop-color="lime"/><stop offset="1" stop-color="blue"/>
          </radialGradient>
          <g transform="scale(2 1)">
            <rect width="16" height="32" fill="url(#a)"/>
            <rect x="16" width="16" height="32" fill="url(#b)" fill-opacity=".7"/>
            <rect x="4" y="8" width="8" height="16" fill="lime"
                  stroke="url(#b)" stroke-width="4" paint-order="stroke fill"/>
            <path d="M20 8H28V24H20Z" fill="blue" stroke="red" stroke-opacity=".5" stroke-width="4"/>
          </g>
        </svg>"#,
    )?;
    let mut ui = Ui::new();
    let art = ui.context().signal(gradients.clone());
    let view = ui.mount(component(move |_| {
        solor::svg(art).w_full().h_full().preserve_colors()
    }))?;
    ui.layout(view, logical)?;
    let reference = Surface::draw_view(&ui.record_frame(view)?, buffer, scale)?;
    ui.context().set(art, gradients.with_zoom_preview(true))?;
    ui.flush()?;
    ui.layout(view, logical)?;
    let before = renderer.cache_stats().images.misses;
    let frame = ui.record_frame(view)?;
    let gpu = pixels(device, queue, renderer, &frame, buffer, scale)?;
    assert_eq!(renderer.cache_stats().images.misses, before);
    assert!(
        gpu.iter()
            .zip(&reference.rgba)
            .all(|(a, b)| a.abs_diff(*b) <= 2)
    );

    for offset in [-64, 0] {
        let doc = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="32">
              <rect width="64" height="32" fill="red"/>
              <clipPath id="left"><rect width="16" height="32"/></clipPath>
              <g transform="translate({offset} 0)" opacity=".4" clip-path="url(#left)">
                <rect width="32" height="32" fill="blue"/>
                <rect width="32" height="32" fill="lime"/>
                <rect x="144" width="16" height="32"/>
              </g>
            </svg>"#
        );
        let asset = solor::SvgAsset::from_bytes(doc.as_bytes())?.with_zoom_preview(true);
        ui.context().set(art, asset)?;
        ui.flush()?;
        ui.layout(view, logical)?;
        let before = renderer.cache_stats().images.misses;
        let gpu = pixels(
            device,
            queue,
            renderer,
            &ui.record_frame(view)?,
            buffer,
            scale,
        )?;
        let pixel = |x: usize| &gpu[(40 * buffer.width as usize + x) * 4..][..4];
        assert_eq!(pixel(60), [255, 0, 0, 255]);
        if offset == 0 {
            assert_eq!(pixel(20), [153, 102, 0, 255]);
        } else {
            assert_eq!(pixel(20), [255, 0, 0, 255]);
            assert_eq!(renderer.cache_stats().images.misses, before);
        }
    }

    for (stroke, tint) in [
        ("", None),
        (
            r#"stroke="blue" stroke-width="0.5" stroke-dasharray="2 1""#,
            None,
        ),
        ("", Some(rgb(0x0000ff))),
        ("", Some(rgba(0x0000ff80))),
    ] {
        let doc = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64">
            <g transform="translate(32 32)">
                <path fill="red" fill-opacity=".5" fill-rule="evenodd"
                  d="M-32 -32H32V32H-32Z M-2 0C-2 -3 2 -3 2 0Q0 4 -2 0Z"/>
                <path fill="green" {stroke} d="M4 -2H6V2H4Z"/>
            </g>
        </svg>"#
        );
        let art = solor::SvgAsset::from_bytes(doc.as_bytes())?.with_zoom_preview(true);
        let mut ui = Ui::new();
        let view = ui.mount(component(move |_| {
            div().w_full().h_full().paint(move |cx| {
                cx.with_clip(at(8., 8.), size(112., 48.), |cx| {
                    let origin = at(-191.8, -224.);
                    let extent = size(512., 512.);
                    match tint {
                        Some(c) => cx.paint_svg(origin, extent, &art, c),
                        None => cx.paint_color_svg(origin, extent, &art),
                    }
                })
            })
        }))?;
        ui.layout(view, logical)?;
        let frame = ui.record_frame(view)?;
        let before = renderer.cache_stats();
        let gpu = pixels(device, queue, renderer, &frame, buffer, scale)?;
        let pixel = |x: usize| &gpu[(40 * buffer.width as usize + x) * 4..][..4];
        assert_eq!(pixel(5), [255; 4]);
        assert_eq!(pixel(80), [255; 4]);
        let stats = renderer.cache_stats();
        if let Some(tint) = tint {
            let bg = 255 - tint.alpha;
            assert_eq!(pixel(130), [bg, bg, 255, 255]);
            assert_eq!(stats.masks.misses - before.masks.misses, u64::from(bg != 0));
        } else {
            assert_eq!(pixel(130), [0, 128, 0, 255]);
            if stroke.is_empty() {
                // The green edge starts at x = 120.25 device pixels.
                assert!(pixel(120)[0].abs_diff(64) <= 1);
            }
            // A dashed stroke forces raster fallback. The translucent red must be drawn only once.
            assert!(pixel(40)[1].abs_diff(127) <= 1);
            assert_eq!(
                stats.images.misses - before.images.misses,
                u64::from(!stroke.is_empty())
            );
        }
    }
    Ok(())
}

fn compare_rounded_subtree(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &mut Renderer,
) -> Result<()> {
    let logical = Size {
        width: px(32.),
        height: px(24.),
    };
    let mut ui = Ui::new();
    let radius = ui.context().signal(px(10.));
    let view = ui.mount(component(move |_| {
        div()
            .w_full()
            .h_full()
            .rounded(radius)
            .overflow_hidden()
            .child(div().absolute().inset(px(0.)).bg(rgb(0xff0000)))
            .child(
                div()
                    .absolute()
                    .left(px(8.))
                    .top(px(0.))
                    .size(px(24.))
                    .rounded_tl(px(8.))
                    .overflow_hidden()
                    .child(div().w_full().h_full().bg(rgb(0x0000ff))),
            )
    }))?;
    for r in [10., 0., 10.] {
        ui.context().set(radius, px(r))?;
        ui.flush()?;
        ui.layout(view, logical)?;
        let frame = ui.record_frame(view)?;
        for scale in [1., 1.25, 2.].map(RasterScale) {
            let size = scale.buffer_size(logical)?;
            let cpu = Surface::draw_view(&frame, size, scale)?;
            let gpu = pixels(device, queue, renderer, &frame, size, scale)?;
            for (x, y, expected) in [
                (0., 0., if r > 0. { [255; 3] } else { [255, 0, 0] }),
                (9., 0., [255, 0, 0]),
                (16., 12., [0, 0, 255]),
                (1., 12., [255, 0, 0]),
            ] {
                let i = ((y * scale.0) as usize * size.width as usize + (x * scale.0) as usize) * 4;
                assert_eq!(cpu.rgba[i..i + 3], expected);
                assert_eq!(gpu[i..i + 3], expected);
            }
            assert!(cpu.rgba.iter().zip(&gpu).all(|(c, g)| c.abs_diff(*g) <= 3));
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires a GPU adapter"]
fn unsupported_draws_and_failed_gpu_image_uploads_do_not_hide_other_draws() -> Result<()> {
    use solor::{DisplayImage, ImageAsset, ImageFill, ImageSurface, image};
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
    let view = ui.mount(component(|_| {
        let unreadable = DisplayImage::Surface(Arc::new(Unreadable));
        let unsupported = ImageAsset::from_rgba8(1, 1, vec![255; 4]).expect("one opaque pixel");
        div()
            .flex_row()
            .child(
                div()
                    .size(px(8.))
                    .border(px(2.))
                    .border_fill(ImageFill::from(unsupported)),
            )
            .child(image(ImageFill::from(&unreadable)).size(px(8.)))
            .child(div().size(px(8.)).bg(rgb(0x00ff00)))
    }))?;
    let size = DeviceSize {
        width: 24,
        height: 8,
    };
    let scale = RasterScale::ONE;
    ui.layout(view, size.at_unit_scale())?;
    let frame = ui.record_frame(view)?;

    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
    let mut renderer = Renderer::new(&device, &queue, wgpu::TextureFormat::Rgba8Unorm)?;
    let pixels = pixels(&device, &queue, &mut renderer, &frame, size, scale)?;
    let row = &pixels.as_chunks::<4>().0[..24];
    assert_eq!(row[1], [255; 4]);
    assert_eq!(row[12], [255; 4]);
    assert_eq!(row[20], [0, 255, 0, 255]);
    Ok(())
}

fn red_canvas_pipeline(device: &wgpu::Device, format: wgpu::TextureFormat) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(
            r#"
            @vertex fn vertex(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
                let p = array(vec2f(-1,-1), vec2f(3,-1), vec2f(-1,3));
                return vec4f(p[i], 0, 1);
            }
            @fragment fn fragment() -> @location(0) vec4f { return vec4f(1, 0, 0, 1); }
        "#
            .into(),
        ),
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: None,
        layout: None,
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: None,
            compilation_options: Default::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: None,
            compilation_options: Default::default(),
            targets: &[Some(format.into())],
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}

#[test]
#[ignore = "requires a GPU adapter"]
fn gpu_canvas_composites_local_passes_in_order_across_resizes() -> Result<()> {
    use solor::style::Transform;
    use solor_render_gpu::{GpuPaintExt, gpu_canvas};
    use std::rc::Rc;

    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let mut renderer = Renderer::new(&device, &queue, format)?;
    let pipeline = red_canvas_pipeline(&device, format);
    let mut ui = Ui::new();
    let blue = ui.context().signal(false);
    let view = ui.mount(component(move |_| {
        div()
            .bg(rgb(0))
            .child(
                div()
                    .absolute()
                    .left(px(2.))
                    .top(px(2.))
                    .size(px(20.))
                    .overflow_hidden()
                    .child(
                        gpu_canvas(move |frame| {
                            assert_eq!(frame.size, frame.scale.buffer_size(frame.logical_size)?);
                            assert_eq!(frame.logical_size.width, px(24.));
                            let mut pass =
                                frame
                                    .encoder
                                    .begin_render_pass(&wgpu::RenderPassDescriptor {
                                        color_attachments: &[Some(frame.color_attachment())],
                                        ..Default::default()
                                    });
                            pass.set_pipeline(&pipeline);
                            pass.draw(0..3, 0..1);
                            Ok(())
                        })
                        .absolute()
                        .w(px(24.))
                        .h(px(16.))
                        .rounded(px(6.))
                        .opacity(0.5)
                        .transform(Rc::from([Transform::Translate(
                            px(2.).into(),
                            px(0.).into(),
                        )])),
                    ),
            )
            .child(
                div()
                    .absolute()
                    .left(px(10.))
                    .top(px(6.))
                    .size(px(6.))
                    .paint(move |cx| {
                        let blue = *cx.read(blue)?;
                        cx.paint_gpu(move |frame| {
                            let mut color = frame.color_attachment();
                            color.ops.load = wgpu::LoadOp::Clear(if blue {
                                wgpu::Color::BLUE
                            } else {
                                wgpu::Color::GREEN
                            });
                            frame
                                .encoder
                                .begin_render_pass(&wgpu::RenderPassDescriptor {
                                    color_attachments: &[Some(color)],
                                    ..Default::default()
                                });
                            Ok(())
                        })
                    }),
            )
    }))?;
    let logical = Size {
        width: px(32.),
        height: px(24.),
    };
    for (factor, changed) in [(1., false), (1., true), (1.5, true), (2., false)] {
        ui.context().set(blue, changed)?;
        ui.flush()?;
        ui.layout(view, logical)?;
        let frame = ui.record_frame(view)?;
        let scale = RasterScale(factor);
        let size = scale.buffer_size(logical)?;
        let output = pixels(&device, &queue, &mut renderer, &frame, size, scale)?;
        let at = |x: f64, y: f64| {
            output.as_chunks::<4>().0
                [(scale.edge(y) * i64::from(size.width) + scale.edge(x)) as usize]
        };
        assert_eq!(at(4., 2.), [0, 0, 0, 255]);
        assert_eq!(at(3., 10.), [0, 0, 0, 255]);
        assert_eq!(at(6., 10.), [128, 0, 0, 255]);
        assert_eq!(
            at(12., 8.),
            if changed {
                [0, 0, 255, 255]
            } else {
                [0, 255, 0, 255]
            }
        );
        assert_eq!(at(20., 10.), [128, 0, 0, 255]);
        assert_eq!(at(23., 10.), [0, 0, 0, 255]);
    }
    Ok(())
}

#[test]
#[ignore = "requires a GPU adapter"]
fn cached_canvases_follow_content_and_survive_eviction_and_failed_draws() -> Result<()> {
    use solor_render_gpu::{GpuCanvasFrame, GpuPaintExt, cached_gpu_canvas};
    use std::{cell::Cell, rc::Rc};

    fn clear(frame: GpuCanvasFrame<'_>, color: wgpu::Color) {
        let mut attachment = frame.color_attachment();
        attachment.ops.load = wgpu::LoadOp::Clear(color);
        frame
            .encoder
            .begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(attachment)],
                ..Default::default()
            });
    }

    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
    let mut renderer = Renderer::new(&device, &queue, wgpu::TextureFormat::Rgba8Unorm)?;
    let mut ui = Ui::new();
    let revision = ui.context().signal(0u64);
    let selected = ui.context().signal(false);
    let passes = Rc::new(Cell::new(0));
    let draws = passes.clone();
    let fail = Rc::new(Cell::new(false));
    let fail_once = fail.clone();
    let view = ui.mount(component(move |_| {
        div()
            .bg(rgb(0))
            .child(
                cached_gpu_canvas(revision, move |frame| {
                    draws.set(draws.get() + 1);
                    clear(frame, wgpu::Color::RED);
                    anyhow::ensure!(!fail_once.replace(false), "intentional canvas failure");
                    Ok(())
                })
                .absolute()
                .size(px(8.)),
            )
            .child(div().absolute().left(px(8.)).size(px(8.)).paint(move |cx| {
                let active = *cx.read(selected)?;
                cx.paint_gpu_cached(move |frame| {
                    clear(
                        frame,
                        if active {
                            wgpu::Color::GREEN
                        } else {
                            wgpu::Color::BLUE
                        },
                    );
                    Ok(())
                })
            }))
    }))?;
    let logical = Size {
        width: px(16.),
        height: px(8.),
    };
    let draw = |ui: &mut Ui, renderer: &mut Renderer, scale: RasterScale| -> Result<_> {
        ui.flush()?;
        ui.layout(view, logical)?;
        let size = scale.buffer_size(logical)?;
        let frame = ui.record_frame(view)?;
        let pixels = pixels(&device, &queue, renderer, &frame, size, scale)?;
        let row = pixels.as_chunks::<4>().0;
        Ok((row[2], row[size.width as usize - 3]))
    };
    let red = [255, 0, 0, 255];
    let green = [0, 255, 0, 255];
    let scale = RasterScale::ONE;
    assert_eq!(
        draw(&mut ui, &mut renderer, scale)?,
        (red, [0, 0, 255, 255])
    );
    ui.context().set(selected, true)?;
    assert_eq!(draw(&mut ui, &mut renderer, scale)?, (red, green));
    assert_eq!(passes.get(), 1);
    let stats = renderer.cache_stats().canvases;
    assert_eq!((stats.hits, stats.misses, stats.allocations), (1, 3, 2));
    assert_eq!(stats.hit_rate(), Some(0.25));

    fail.set(true);
    ui.context().set(revision, 1)?;
    assert_eq!(
        draw(&mut ui, &mut renderer, scale)?,
        ([0, 0, 0, 255], green)
    );
    assert_eq!(draw(&mut ui, &mut renderer, scale)?, (red, green));
    assert_eq!(passes.get(), 3);

    // The device extent still rounds to 8x8, but the callback observes a new scale.
    let scale = RasterScale(1.01);
    assert_eq!(draw(&mut ui, &mut renderer, scale)?, (red, green));
    assert_eq!(passes.get(), 4);
    renderer.trim_cache();
    assert_eq!(renderer.cache_stats().canvases.evictions(), 2);
    assert_eq!(draw(&mut ui, &mut renderer, scale)?, (red, green));
    assert_eq!(passes.get(), 5);
    Ok(())
}

#[test]
#[ignore = "requires a GPU adapter"]
fn canvas_damage_clips_draws_and_clears_only_the_invalid_region() -> Result<()> {
    use solor::raster::Clip;
    use solor_render_gpu::cached_gpu_canvas;

    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let mut renderer = Renderer::new(&device, &queue, format)?;
    let pipeline = red_canvas_pipeline(&device, format);
    let mut ui = Ui::new();
    let revision = ui.context().signal(0u64);
    let size = DeviceSize {
        width: 8,
        height: 6,
    };
    let view = ui.mount(component(move |_| {
        cached_gpu_canvas(revision, move |mut frame| {
            let version = frame.revision.unwrap();
            let rect = match version {
                1 => Clip {
                    left: -2,
                    top: 1,
                    right: 6,
                    bottom: 5,
                },
                3 => Clip {
                    left: 9,
                    top: 0,
                    right: 16,
                    bottom: 6,
                },
                _ => Clip {
                    left: 2,
                    top: 2,
                    right: 4,
                    bottom: 4,
                },
            };
            if let Some((_, mut pass)) = frame.begin_update(rect)
                && version != 0
                && version != 2
            {
                pass.set_pipeline(&pipeline);
                pass.draw(0..3, 0..1);
            }
            Ok(())
        })
        .w_full()
        .h_full()
    }))?;
    for version in [0, 1, 2, 3, 5] {
        ui.context().set(revision, version)?;
        ui.flush()?;
        ui.layout(view, size.at_unit_scale())?;
        let frame = ui.record_frame(view)?;
        let output = pixels_with_clear(
            &device,
            &queue,
            &mut renderer,
            &frame,
            size,
            RasterScale::ONE,
            wgpu::Color::TRANSPARENT,
        )?;
        for (i, pixel) in output.as_chunks::<4>().0.iter().enumerate() {
            let (x, y) = (i % 8, i / 8);
            let patch = x < 6 && (1..5).contains(&y);
            let hole = (2..4).contains(&x) && (2..4).contains(&y);
            let red = match version {
                0 => false,
                1 => patch,
                2 | 3 => patch && !hole,
                _ => true,
            };
            assert_eq!(
                *pixel,
                if red { [255, 0, 0, 255] } else { [0; 4] },
                "revision {version} at {x},{y}"
            );
        }
    }
    let stats = renderer.cache_stats().canvases;
    assert_eq!((stats.hits, stats.misses, stats.allocations), (0, 5, 1));
    Ok(())
}
