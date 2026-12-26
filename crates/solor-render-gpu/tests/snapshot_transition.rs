//! GPU snapshot transition correctness, cache-invalidation, and frame-cost regression tests.
use anyhow::Result;
use solor::{
    Instant, IntoElement, Length, Signal, SnapshotTransition, Styled, Ui, ViewFrame, component,
    div,
    layout::Size,
    px,
    raster::{DeviceSize, RasterScale},
    rgb, rgba, snapshot_transition,
};
use solor_effects::{GlassLight, LiquidGlass, WaveReveal};
use solor_render_gpu::Renderer;
use std::time::Duration;

fn build_glass_grid_scene(
    dark: Signal<bool>,
    thumb_left: Signal<Length>,
    overlay_glass: Signal<bool>,
    transition: SnapshotTransition,
) -> impl IntoElement {
    let frosted_shader = LiquidGlass::regular().into_shader();
    let clear_shader = LiquidGlass::clear().frost(0.0).into_shader();
    let thumb_shader = clear_shader.clone();
    let overlay_shader = frosted_shader.clone();

    let cards = (0..24).map(move |i| {
        let col = (i % 4) as f32;
        let row = (i / 4) as f32;
        let x = 24.0 + col * 264.0;
        let y = 72.0 + row * 116.0;
        let shader = if i % 3 == 0 {
            clear_shader.clone()
        } else {
            frosted_shader.clone()
        };
        div()
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(248.0))
            .h(px(100.0))
            .rounded(px(20.0))
            .paint(move |cx| {
                let is_dark = *cx.read(dark)?;
                let glass = if i % 3 == 0 {
                    LiquidGlass::clear()
                        .dark(is_dark)
                        .frost(0.0)
                        .radius(px(20.0))
                        .refraction(px(12.0))
                        .rim_light(0.0)
                } else {
                    LiquidGlass::regular()
                        .dark(is_dark)
                        .frost(0.56)
                        .radius(px(20.0))
                        .refraction(px(9.0))
                        .rim_light(0.0)
                };
                cx.backdrop_effect(shader.clone(), glass.params(GlassLight::studio()));
                Ok(())
            })
            .border(px(1.0))
            .border_color(rgba(0xffffff33))
    });

    let moving_thumb = div()
        .absolute()
        .top(px(16.0))
        .left(thumb_left)
        .w(px(72.0))
        .h(px(32.0))
        .rounded(px(16.0))
        .paint(move |cx| {
            let is_dark = *cx.read(dark)?;
            let glass = LiquidGlass::clear()
                .dark(is_dark)
                .frost(0.0)
                .pill()
                .refraction(px(14.0))
                .rim_light(0.0);
            cx.backdrop_effect(thumb_shader.clone(), glass.params(GlassLight::studio()));
            Ok(())
        });

    let host = snapshot_transition(
        transition,
        div()
            .w_full()
            .h_full()
            .paint(move |cx| {
                cx.fill(
                    cx.size,
                    if *cx.read(dark)? {
                        rgb(0x0b1224)
                    } else {
                        rgb(0xf2e8ff)
                    },
                );
                Ok(())
            })
            .children(cards)
            .child(moving_thumb),
    );

    div().w_full().h_full().relative().child(host).child(
        div()
            .absolute()
            .left(px(40.0))
            .top(px(14.0))
            .w(px(120.0))
            .h(px(36.0))
            .paint(move |cx| {
                if !*cx.read(overlay_glass)? {
                    return Ok(());
                }
                let glass = LiquidGlass::regular()
                    .dark(*cx.read(dark)?)
                    .frost(0.5)
                    .radius(px(18.0))
                    .refraction(px(8.0))
                    .rim_light(0.0);
                cx.backdrop_effect(overlay_shader.clone(), glass.params(GlassLight::studio()));
                Ok(())
            }),
    )
}

fn render_sync(
    device: &wgpu::Device,
    renderer: &mut Renderer,
    target: &wgpu::TextureView,
    frame: &ViewFrame,
    size: DeviceSize,
    scale: RasterScale,
) -> Result<(Duration, Duration)> {
    let t0 = Instant::now();
    renderer.draw(frame, target, size, scale, wgpu::Color::BLACK)?;
    let encode_submit = t0.elapsed();
    let t1 = Instant::now();
    device.poll(wgpu::PollType::Wait {
        submission_index: None,
        timeout: None,
    })?;
    let gpu_wait = t1.elapsed();
    Ok((encode_submit, gpu_wait))
}

fn capture_pixels(
    device: &wgpu::Device,
    renderer: &mut Renderer,
    frame: &ViewFrame,
    size: DeviceSize,
    scale: RasterScale,
) -> Result<Vec<u8>> {
    let (send, recv) = std::sync::mpsc::channel();
    let index = renderer.capture(frame, size, scale, wgpu::Color::BLACK, move |result| {
        let _ = send.send(result);
    })?;
    device.poll(wgpu::PollType::Wait {
        submission_index: Some(index),
        timeout: None,
    })?;
    recv.recv()?
}

#[test]
#[ignore = "requires a GPU adapter"]
fn fullscreen_backdrop_snapshot_cache_matches_uncached_across_invalidations() -> Result<()> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let mut cached_renderer = Renderer::new(&device, &queue, format)?;

    let mut ui = Ui::new();
    let dark = ui.context().signal(false);
    let thumb_left = ui.context().signal(Length::from(px(420.0)));
    let overlay_glass = ui.context().signal(false);
    let transition = SnapshotTransition::new(&mut ui.context());
    let spec = WaveReveal::new()
        .origin(0.85, 0.1)
        .amplitude(10.0)
        .duration(Duration::from_millis(500))
        .into_spec();
    transition.prewarm(spec.shader.clone());
    let transition_for_view = transition.clone();
    let view = ui.mount(component(move |_| {
        build_glass_grid_scene(dark, thumb_left, overlay_glass, transition_for_view.clone())
    }))?;

    let mut logical = Size {
        width: px(600.0),
        height: px(420.0),
    };
    let scale = RasterScale(1.0);
    ui.flush()?;
    ui.layout(view, logical)?;
    let idle_frame = ui.record_frame(view)?;
    assert_eq!(idle_frame.warm_layer_shaders().len(), 1);
    let physical = scale.buffer_size(logical)?;
    let _ = capture_pixels(&device, &mut cached_renderer, &idle_frame, physical, scale)?;

    let assert_matches_fresh =
        |label: &str, cached: &mut Renderer, frame: &ViewFrame, size: DeviceSize| -> Result<()> {
            let mut fresh = Renderer::new(&device, &queue, format)?;
            let got = capture_pixels(&device, cached, frame, size, scale)?;
            let expected = capture_pixels(&device, &mut fresh, frame, size, scale)?;
            let max_diff = got
                .iter()
                .zip(&expected)
                .map(|(a, b)| a.abs_diff(*b))
                .max()
                .unwrap_or(0);
            assert_eq!(
                max_diff, 0,
                "{label}: cached GPU output diverged from uncached render (max_diff={max_diff})"
            );
            Ok(())
        };

    // Frame 1: fresh Light -> Dark transition capture (populates Snapshot + Draws caches).
    {
        let mut cx = ui.context();
        transition.start_interactive(&mut cx, spec.clone(), move |cx| cx.set(dark, true))?;
    }
    ui.flush()?;
    ui.layout(view, logical)?;
    let f1 = ui.record_frame(view)?;
    assert_matches_fresh("f1_initial", &mut cached_renderer, &f1, physical)?;

    let initial = cached_renderer.cache_stats().layers;
    // Frame 2 & 3: static inputs[1] (both inputs[0] Snapshot and inputs[1] Draws hit cache).
    for (label, p) in [("f2_static_hit", 0.35_f32), ("f3_static_hit", 0.65_f32)] {
        {
            let mut cx = ui.context();
            transition.set_progress(&mut cx, p)?;
        }
        ui.flush()?;
        ui.layout(view, logical)?;
        let frame = ui.record_frame(view)?;
        assert_matches_fresh(label, &mut cached_renderer, &frame, physical)?;
    }

    let reused = cached_renderer.cache_stats().layers;
    assert_eq!(reused.hits - initial.hits, 4);
    assert_eq!(reused.misses, initial.misses);

    // Frame 4: dynamic inputs[1] (thumb moves -> inputs[1] must invalidate while inputs[0] hits).
    {
        let mut cx = ui.context();
        cx.set(thumb_left, Length::from(px(480.0)))?;
        transition.set_progress(&mut cx, 0.72)?;
    }
    ui.flush()?;
    ui.layout(view, logical)?;
    let f4 = ui.record_frame(view)?;
    assert_matches_fresh("f4_dynamic_input1", &mut cached_renderer, &f4, physical)?;

    // Frame 5: top-level sibling BackdropEffect appears (base_depth switches 0 -> 1; must not
    // alias cached depth-1 layer!).
    {
        let mut cx = ui.context();
        cx.set(overlay_glass, true)?;
        transition.set_progress(&mut cx, 0.78)?;
    }
    ui.flush()?;
    ui.layout(view, logical)?;
    let f5 = ui.record_frame(view)?;
    assert_matches_fresh(
        "f5_root_backdrop_overlay",
        &mut cached_renderer,
        &f5,
        physical,
    )?;

    // Frame 6: canvas resize mid-transition (must invalidate cached canvas size).
    logical = Size {
        width: px(520.0),
        height: px(360.0),
    };
    let resized = scale.buffer_size(logical)?;
    {
        let mut cx = ui.context();
        cx.set(overlay_glass, false)?;
        transition.set_progress(&mut cx, 0.85)?;
    }
    ui.flush()?;
    ui.layout(view, logical)?;
    let f6 = ui.record_frame(view)?;
    assert_matches_fresh("f6_resized", &mut cached_renderer, &f6, resized)?;

    // Frame 7: new transition key Dark -> Light (must invalidate old Snapshot(key)).
    {
        let mut cx = ui.context();
        transition.cancel(&mut cx)?;
    }
    ui.flush()?;
    ui.layout(view, logical)?;
    {
        let mut cx = ui.context();
        transition.start_interactive(&mut cx, spec, move |cx| cx.set(dark, false))?;
    }
    ui.flush()?;
    ui.layout(view, logical)?;
    let f7 = ui.record_frame(view)?;
    assert_matches_fresh("f7_reverse_key", &mut cached_renderer, &f7, resized)?;
    Ok(())
}

#[test]
#[ignore = "requires a GPU adapter"]
fn benchmark_fullscreen_wave_reveal_over_liquid_glass() -> Result<()> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
    let info = adapter.get_info();
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let mut renderer = Renderer::new(&device, &queue, format)?;

    let logical = Size {
        width: px(1100.0),
        height: px(820.0),
    };
    let scale = RasterScale(1.5);
    let physical = scale.buffer_size(logical)?;
    let target_tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("benchmark target"),
        size: wgpu::Extent3d {
            width: physical.width,
            height: physical.height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let target = target_tex.create_view(&Default::default());

    let mut ui = Ui::new();
    let dark = ui.context().signal(false);
    let thumb_left = ui.context().signal(Length::from(px(920.0)));
    let overlay_glass = ui.context().signal(false);
    let transition = SnapshotTransition::new(&mut ui.context());
    let spec = WaveReveal::new()
        .origin(0.92, 0.05)
        .amplitude(10.0)
        .duration(Duration::from_millis(500))
        .into_spec();
    transition.prewarm(spec.shader.clone());
    let transition_for_view = transition.clone();
    let view = ui.mount(component(move |_| {
        build_glass_grid_scene(dark, thumb_left, overlay_glass, transition_for_view.clone())
    }))?;
    ui.flush()?;
    ui.layout(view, logical)?;

    // Warm up idle frames (compiles LiquidGlass + prewarmed WaveReveal pipelines & allocates idle layers).
    for _ in 0..3 {
        let frame = ui.record_frame(view)?;
        render_sync(&device, &mut renderer, &target, &frame, physical, scale)?;
    }

    let mut idle_cpu = Vec::new();
    let mut idle_gpu = Vec::new();
    for _ in 0..8 {
        let t0 = Instant::now();
        ui.flush()?;
        ui.layout(view, logical)?;
        let frame = ui.record_frame(view)?;
        idle_cpu.push(t0.elapsed());
        let (enc, wait) = render_sync(&device, &mut renderer, &target, &frame, physical, scale)?;
        idle_gpu.push(enc + wait);
    }

    // Toggle 1 (prewarmed WaveReveal pipeline).
    let t_f1_cpu_0 = Instant::now();
    {
        let mut cx = ui.context();
        transition.start_interactive(&mut cx, spec.clone(), move |cx| cx.set(dark, true))?;
    }
    ui.flush()?;
    ui.layout(view, logical)?;
    let frame1 = ui.record_frame(view)?;
    let f1_cold_cpu = t_f1_cpu_0.elapsed();
    let (f1_cold_enc, f1_cold_wait) =
        render_sync(&device, &mut renderer, &target, &frame1, physical, scale)?;

    // Frames 2..12: static inputs[1]
    let mut static_cpu = Vec::new();
    let mut static_enc = Vec::new();
    let mut static_wait = Vec::new();
    for step in 1..=10 {
        let t0 = Instant::now();
        {
            let mut cx = ui.context();
            transition.set_progress(&mut cx, step as f32 / 24.0)?;
        }
        ui.flush()?;
        ui.layout(view, logical)?;
        let frame = ui.record_frame(view)?;
        static_cpu.push(t0.elapsed());
        let (enc, wait) = render_sync(&device, &mut renderer, &target, &frame, physical, scale)?;
        static_enc.push(enc);
        static_wait.push(wait);
    }

    // Frames 13..22: dynamic inputs[1] (1 moving glass thumb, simulating Segmented spring)
    let mut dynamic_cpu = Vec::new();
    let mut dynamic_enc = Vec::new();
    let mut dynamic_wait = Vec::new();
    for step in 11..=20 {
        let t0 = Instant::now();
        {
            let mut cx = ui.context();
            cx.set(
                thumb_left,
                Length::from(px(920.0 + (step - 10) as f32 * 7.0)),
            )?;
            transition.set_progress(&mut cx, step as f32 / 24.0)?;
        }
        ui.flush()?;
        ui.layout(view, logical)?;
        let frame = ui.record_frame(view)?;
        dynamic_cpu.push(t0.elapsed());
        let (enc, wait) = render_sync(&device, &mut renderer, &target, &frame, physical, scale)?;
        dynamic_enc.push(enc);
        dynamic_wait.push(wait);
    }

    // Finish Toggle 1, render 2 idle frames (verifies hysteresis keeps layers warm).
    {
        let mut cx = ui.context();
        transition.cancel(&mut cx)?;
    }
    for _ in 0..2 {
        ui.flush()?;
        ui.layout(view, logical)?;
        let frame = ui.record_frame(view)?;
        render_sync(&device, &mut renderer, &target, &frame, physical, scale)?;
    }

    // Toggle 2 (warm WaveReveal pipeline + retained layer pool).
    let t_f2_cpu_0 = Instant::now();
    {
        let mut cx = ui.context();
        transition.start_interactive(&mut cx, spec, move |cx| cx.set(dark, false))?;
    }
    ui.flush()?;
    ui.layout(view, logical)?;
    let frame2 = ui.record_frame(view)?;
    let f1_warm_cpu = t_f2_cpu_0.elapsed();
    let (f1_warm_enc, f1_warm_wait) =
        render_sync(&device, &mut renderer, &target, &frame2, physical, scale)?;

    let avg_ms = |v: &[Duration]| -> f64 {
        v.iter().map(|d| d.as_secs_f64() * 1000.0).sum::<f64>() / v.len().max(1) as f64
    };
    eprintln!(
        "Adapter: {} ({:?}) | {}x{} @ {}x | 24 LiquidGlass + 1 thumb (prewarmed)",
        info.name, info.backend, physical.width, physical.height, scale.0
    );
    eprintln!(
        "Idle (8f avg):            cpu={:.2}ms  gpu={:.2}ms",
        avg_ms(&idle_cpu),
        avg_ms(&idle_gpu)
    );
    eprintln!(
        "Toggle 1 F1 (prewarmed):  cpu={:.2}ms  enc={:.2}ms  wait={:.2}ms  total={:.2}ms",
        f1_cold_cpu.as_secs_f64() * 1000.0,
        f1_cold_enc.as_secs_f64() * 1000.0,
        f1_cold_wait.as_secs_f64() * 1000.0,
        (f1_cold_cpu + f1_cold_enc + f1_cold_wait).as_secs_f64() * 1000.0,
    );
    eprintln!(
        "Toggle 2 F1 (warm pool):  cpu={:.2}ms  enc={:.2}ms  wait={:.2}ms  total={:.2}ms",
        f1_warm_cpu.as_secs_f64() * 1000.0,
        f1_warm_enc.as_secs_f64() * 1000.0,
        f1_warm_wait.as_secs_f64() * 1000.0,
        (f1_warm_cpu + f1_warm_enc + f1_warm_wait).as_secs_f64() * 1000.0,
    );
    eprintln!(
        "Steady static (10f avg):  cpu={:.2}ms  enc={:.2}ms  wait={:.2}ms  total={:.2}ms",
        avg_ms(&static_cpu),
        avg_ms(&static_enc),
        avg_ms(&static_wait),
        avg_ms(&static_cpu) + avg_ms(&static_enc) + avg_ms(&static_wait),
    );
    eprintln!(
        "Steady dynamic (10f avg): cpu={:.2}ms  enc={:.2}ms  wait={:.2}ms  total={:.2}ms",
        avg_ms(&dynamic_cpu),
        avg_ms(&dynamic_enc),
        avg_ms(&dynamic_wait),
        avg_ms(&dynamic_cpu) + avg_ms(&dynamic_enc) + avg_ms(&dynamic_wait),
    );
    Ok(())
}
