//! Composite two application passes around a UI frame on one GPU target.
#![cfg(not(target_arch = "wasm32"))]

use anyhow::Result;
use solor::platform::{PlatformWindow, WindowHandle};
use solor::{
    DisplayImage, ImageAsset, Styled, Ui, ViewFrame, component, div, image, px,
    raster::{DeviceSize, RasterScale},
    rgb,
};
use solor_render_gpu::{
    GpuFrame, GpuRenderHooks, GpuRequirements, GpuStage, GpuTextureSurface, GpuWindowExt, Renderer,
    WindowGpuContext,
};
use std::{cell::RefCell, rc::Rc};

struct Host(Rc<GpuRenderHooks>);
impl PlatformWindow for Host {
    fn is_open(&self) -> bool {
        true
    }
    fn close(&self) {}
    fn set_close_guard(&self, _: Rc<dyn Fn() -> bool>) {}
    fn renderer_context(&self) -> Option<Rc<dyn std::any::Any>> {
        Some(self.0.clone())
    }
}

#[test]
#[ignore = "requires a GPU adapter"]
fn window_passes_share_one_encoder_without_overwriting_images_or_geometry() -> Result<()> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
    let requirements = GpuRequirements {
        optional_features: wgpu::Features::TIMESTAMP_QUERY
            | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS,
        ..Default::default()
    };
    let descriptor = requirements.device_descriptor(&adapter)?;
    let (device, queue) = pollster::block_on(adapter.request_device(&descriptor))?;
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let ui_renderer = Renderer::new(&device, &queue, format)?;
    let overlay = Rc::new(RefCell::new(Renderer::new(&device, &queue, format)?));
    let size = DeviceSize {
        width: 32,
        height: 8,
    };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: size.width,
            height: size.height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let target = texture.create_view(&Default::default());
    let tile = |x, color: [u8; 4]| -> Result<ViewFrame> {
        let asset = ImageAsset::from_rgba8(1, 1, color.to_vec())?;
        let mut ui = Ui::new();
        let view = ui.mount(component(move |_| {
            div().w_full().h_full().child(
                image(asset.clone())
                    .absolute()
                    .left(px(x))
                    .w(px(8.))
                    .h(px(8.)),
            )
        }))?;
        ui.layout(view, size.at_unit_scale())?;
        ui.record_frame(view)
    };
    let mut ui = Ui::new();
    let view = ui.mount(component(|_| {
        div().w_full().h_full().child(
            div()
                .absolute()
                .left(px(6.))
                .w(px(12.))
                .h_full()
                .bg(rgb(0x00ff00)),
        )
    }))?;
    ui.layout(view, size.at_unit_scale())?;
    let ui_frame = ui.record_frame(view)?;
    let hooks = GpuRenderHooks::new(|| {});
    let host: Rc<dyn PlatformWindow> = Rc::new(Host(hooks.clone()));
    let window = WindowHandle::new(Rc::downgrade(&host));
    let install = |stage, content: ViewFrame| {
        let renderer = overlay.clone();
        window.on_gpu_render(stage, move |frame: GpuFrame<'_>| {
            renderer.borrow_mut().encode(
                frame.encoder,
                &content,
                frame.target,
                frame.size,
                frame.scale,
                frame.load,
            )
        })
    };
    let old = install(GpuStage::BeforeUi, tile(0., [0; 4])?)?;
    let _scene = install(GpuStage::BeforeUi, tile(0., [255, 0, 0, 255])?)?;
    drop(old);
    let after = install(GpuStage::AfterUi, tile(16., [0, 0, 255, 255])?)?;
    hooks.attach(
        WindowGpuContext {
            adapter,
            device: device.clone(),
            queue: queue.clone(),
            format,
        },
        solor_render_gpu::GpuDeviceWatch::new(&device, std::task::Waker::noop().clone()),
    );
    assert_eq!(window.gpu_context().unwrap().device, device);
    let ui_renderer = hooks.bind_renderer(ui_renderer);
    let render = || -> Result<Vec<[u8; 4]>> {
        hooks.draw(
            &mut ui_renderer.borrow_mut(),
            &ui_frame,
            &target,
            size,
            RasterScale(1.),
            wgpu::Color::WHITE,
        )?;
        let image = DisplayImage::from(GpuTextureSurface::new(&device, &queue, texture.clone())?);
        Ok(image.readback()?.pixels().to_vec())
    };
    let screenshot = window.capture_gpu_frame();
    let measurement = window.measure_gpu_frame();
    let pixels = render()?;
    let result = pollster::block_on(measurement);
    if device.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
        assert_eq!(result?.sequence, None);
    } else {
        assert!(result.is_err());
    }
    assert_eq!(pollster::block_on(screenshot)?.pixels(), pixels);
    assert_eq!(pixels[3], [255, 0, 0, 255]);
    assert_eq!(pixels[7], [0, 255, 0, 255]);
    assert_eq!(pixels[17], [0, 0, 255, 255]);
    assert_eq!(pixels[26], [255; 4]);
    drop(after);
    assert_eq!(render()?[17], [0, 255, 0, 255]);
    Ok(())
}

#[test]
#[ignore = "requires a GPU adapter"]
fn device_loss_invalidates_shared_contexts_before_replacement() -> Result<()> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let create = || -> Result<_> {
        let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
        let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
        let watch =
            solor_render_gpu::GpuDeviceWatch::new(&device, std::task::Waker::noop().clone());
        Ok((
            WindowGpuContext {
                adapter,
                device,
                queue,
                format: wgpu::TextureFormat::Rgba8Unorm,
            },
            watch,
        ))
    };
    let (first, watch) = create()?;
    let hooks = GpuRenderHooks::new(|| {});
    let peer = GpuRenderHooks::new(|| {});
    let host: Rc<dyn PlatformWindow> = Rc::new(Host(hooks.clone()));
    let window = WindowHandle::new(Rc::downgrade(&host));
    hooks.attach(first.clone(), watch.clone());
    peer.attach(first.clone(), watch);
    let events = Rc::new(RefCell::new(Vec::new()));
    let observed = events.clone();
    let _subscription = window
        .observe_gpu_context(move |ctx| observed.borrow_mut().push(ctx.map(|ctx| ctx.device)))?;
    first.device.destroy();
    let _ = first.device.poll(wgpu::PollType::Poll);
    assert!(window.gpu_context().is_none());
    assert!(hooks.detach_lost());
    assert!(peer.detach_lost());
    let (second, watch) = create()?;
    hooks.attach(second.clone(), watch);
    assert_eq!(
        *events.borrow(),
        [Some(first.device), None, Some(second.device)]
    );
    Ok(())
}

#[test]
#[ignore = "requires a GPU adapter"]
fn capture_matches_presented_backdrop_without_surface_copy_support() -> Result<()> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
    let format = wgpu::TextureFormat::Bgra8Unorm;
    let size = DeviceSize {
        width: 35,
        height: 16,
    };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: size.width,
            height: size.height,
            depth_or_array_layers: 1,
        },
        dimension: wgpu::TextureDimension::D2,
        format,
        mip_level_count: 1,
        sample_count: 1,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let target = texture.create_view(&Default::default());
    let hooks = GpuRenderHooks::new(|| {});
    let host: Rc<dyn PlatformWindow> = Rc::new(Host(hooks.clone()));
    let window = WindowHandle::new(Rc::downgrade(&host));
    let renderer = hooks.bind_renderer(Renderer::new(&device, &queue, format)?);
    let mut scene = Renderer::new(&device, &queue, format)?;
    let mut ui = Ui::new();
    let view = ui.mount(component(|_| {
        div().w_full().h_full().bg(rgb(0xff0000)).child(
            div()
                .absolute()
                .left(px(16.))
                .w(px(19.))
                .h_full()
                .bg(rgb(0x0000ff)),
        )
    }))?;
    ui.layout(view, size.at_unit_scale())?;
    let scene_frame = ui.record_frame(view)?;
    let _scene = window.on_gpu_render(GpuStage::BeforeUi, move |f| {
        scene.encode(f.encoder, &scene_frame, f.target, f.size, f.scale, f.load)
    })?;
    let view = ui.mount(component(|_| {
        div()
            .w_full()
            .h_full()
            .child(div().absolute().w_full().h_full().backdrop_blur(px(2.)))
            .child(div().absolute().left(px(21.)).size(px(10.)).paint(|cx| {
                solor_effects::LiquidGlass::clear()
                    .radius(px(3.))
                    .paint(cx, solor_effects::GlassLight::studio());
                Ok(())
            }))
            .child(div().absolute().size(px(8.)).paint(|cx| {
                cx.backdrop_effect(
                    "fn compose(uv: vec2f, p: vec4f, size: vec2f) -> vec4f {
                return sample_backdrop_linear(uv).brga;
            }",
                    [0.; 4],
                );
                Ok(())
            }))
    }))?;
    ui.layout(view, size.at_unit_scale())?;
    let frame = ui.record_frame(view)?;
    let capture = window.capture_gpu_frame();
    let other = window.capture_gpu_frame();
    let draw = || {
        hooks.draw(
            &mut renderer.borrow_mut(),
            &frame,
            &target,
            size,
            RasterScale(1.),
            wgpu::Color::WHITE,
        )
    };
    draw()?;
    let shot = pollster::block_on(capture)?;
    assert_eq!(shot.pixels(), pollster::block_on(other)?.pixels());
    let displayed = DisplayImage::from(GpuTextureSurface::new(&device, &queue, texture)?);
    assert_eq!(shot.pixels(), displayed.readback()?.pixels());
    assert_eq!(shot.pixels()[3 * 35 + 3], [0, 255, 0, 255]);
    let [r, g, b, a] = shot.pixels()[8 * 35 + 16];
    assert!(r > 0 && b > 0 && g == 0 && a == 255, "{r} {g} {b} {a}");
    let [r, g, b, _] = shot.pixels()[5 * 35 + 26];
    assert!(b > r && b > g, "glass over the blue scene: {r} {g} {b}");
    assert_eq!(shot.pixels()[8 * 35 + 32], [0, 0, 255, 255]);

    let stats = window.gpu_cache_stats().unwrap();
    assert!(stats.backdrop.bytes > 0 && stats.buffer_bytes > 0);
    window.trim_gpu_cache()?;
    assert_eq!(window.gpu_cache_stats().unwrap().total_bytes(), 0);
    window.set_gpu_cache_budget(solor_render_gpu::GpuCacheBudget {
        target_bytes: Some(0),
        ..Default::default()
    })?;
    let capture = window.capture_gpu_frame();
    draw()?;
    assert_eq!(shot.pixels(), pollster::block_on(capture)?.pixels());
    let stats = window.gpu_cache_stats().unwrap();
    assert_eq!(stats.total_bytes(), stats.buffer_bytes);
    assert!(stats.buffer_bytes > 0);
    Ok(())
}

#[test]
#[ignore = "requires a GPU adapter"]
fn offscreen_images_outlive_renderer_cache_eviction() -> Result<()> {
    use solor::platform::ViewRenderer;
    use solor_render_gpu::GpuCacheBudget;

    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
    let mut renderer = Renderer::new(&device, &queue, wgpu::TextureFormat::Rgba8Unorm)?;
    let size = DeviceSize {
        width: 64,
        height: 32,
    }
    .at_unit_scale();
    let mut ui = Ui::with_font(
        include_bytes!("../../../fixtures/fonts/NotoSansCJKsc-fixture.otf").to_vec(),
    )?;
    let asset = ImageAsset::from_rgba8(2, 2, vec![255; 16])?;
    let view = ui.mount(component(move |_| {
        div()
            .w_full()
            .h_full()
            .child(image(asset).size(px(8.)))
            .child(solor::text("Ag"))
    }))?;
    ui.layout(view, size)?;
    let frame = ui.record_frame(view)?;
    let first = renderer.render(frame, size, RasterScale(1.), false)?;
    let stats = renderer.cache_stats();
    assert_eq!(stats.images.bytes, 16);
    assert_eq!(stats.outputs.bytes, 64 * 32 * 4);
    assert!(stats.glyph_entries > 0 && stats.masks.bytes > 0);
    drop(renderer.render(ui.record_frame(view)?, size, RasterScale(1.), false)?);
    let warm = renderer.cache_stats();
    assert!(warm.masks.hits > stats.masks.hits);
    assert_eq!(warm.masks.misses, stats.masks.misses);
    assert_eq!(warm.outputs.hit_rate(), None);
    renderer.set_cache_budget(GpuCacheBudget {
        image_bytes: Some(16),
        mask_bytes: Some(0),
        target_bytes: Some(0),
        buffer_bytes: Some(0),
    });
    assert_eq!(renderer.cache_stats().total_bytes(), 16);
    let second = renderer.render(ui.record_frame(view)?, size, RasterScale(1.), false)?;
    assert_eq!(renderer.cache_stats().total_bytes(), 16);
    renderer.trim_cache();
    let trimmed = renderer.cache_stats();
    assert_eq!(trimmed.total_bytes(), 0);
    assert_eq!((trimmed.images.hits, trimmed.images.misses), (2, 1));
    assert_eq!(trimmed.images.evictions(), 1);
    assert!(trimmed.masks.misses > warm.masks.misses);
    assert_eq!(trimmed.masks.evictions(), warm.masks.allocations * 2);
    assert_eq!(first.readback()?.pixels(), second.readback()?.pixels());
    verify_bitmap_rotation(&mut renderer)?;
    Ok(())
}

fn verify_bitmap_rotation(renderer: &mut Renderer) -> Result<()> {
    use solor::platform::ViewRenderer;
    use solor_render_gpu::GpuCacheBudget;

    let red = ImageAsset::from_rgba8(1, 1, vec![255, 0, 0, 255])?;
    let blue = ImageAsset::from_rgba8(1, 1, vec![0, 0, 255, 255])?;
    let mut ui = Ui::new();
    let current = ui.context().signal(red.clone());
    let size = red.dimensions().at_unit_scale();
    let view = ui.mount(component(|_| image(current)))?;
    renderer.set_cache_budget(GpuCacheBudget {
        image_bytes: Some(8),
        ..Default::default()
    });
    let before = renderer.cache_stats().images;
    for bitmap in [&red, &blue, &red] {
        ui.context().set(current, bitmap.clone())?;
        ui.flush()?;
        ui.layout(view, size)?;
        let result = renderer.render(ui.record_frame(view)?, size, RasterScale::ONE, false)?;
        assert_eq!(result.readback()?.pixels(), bitmap.pixels());
    }
    let warm = renderer.cache_stats().images;
    assert_eq!(warm.misses - before.misses, 2);
    assert_eq!(warm.bytes, 8);
    let hidden = blue.downgrade();
    drop((ui, blue));
    assert!(hidden.upgrade().is_none());
    renderer.trim_idle_targets();
    assert_eq!(renderer.cache_stats().images.bytes, 4);
    Ok(())
}

#[test]
#[ignore = "requires a GPU adapter"]
fn offscreen_frame_reports_its_own_queue_submission() -> Result<()> {
    use solor::platform::{UiWindow, WindowHandler};
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
    let requirements = GpuRequirements {
        optional_features: wgpu::Features::TIMESTAMP_QUERY,
        ..Default::default()
    };
    let descriptor = requirements.device_descriptor(&adapter)?;
    let (device, queue) = pollster::block_on(adapter.request_device(&descriptor))?;
    let renderer = Renderer::new(&device, &queue, wgpu::TextureFormat::Rgba8Unorm)?;
    let mut window =
        UiWindow::with_renderer(Ui::new(), component(|_| div().bg(rgb(0xff0000))), renderer)?;
    let latest = Rc::new(std::cell::Cell::new(None));
    let sink = latest.clone();
    let _subscription = window
        .context()
        .observe_frame_timing(move |timing| sink.set(Some(timing)));
    let size = DeviceSize {
        width: 4,
        height: 4,
    }
    .at_unit_scale();
    drop(window.renderer_mut().measure_gpu_frame());
    let gpu = window.renderer_mut().measure_gpu_frame();
    assert!(pollster::block_on(window.renderer_mut().measure_gpu_frame()).is_err());
    let output = window.frame(size, RasterScale::ONE)?;
    let timing = latest.take().unwrap();
    if device.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
        assert_eq!(pollster::block_on(gpu)?.sequence, Some(timing.sequence));
        let second = window.renderer_mut().measure_gpu_frame();
        let (_, token) = window.prepare_frame(size, RasterScale::ONE)?;
        assert_eq!(pollster::block_on(second)?.sequence, Some(token.sequence()));
    } else {
        assert!(pollster::block_on(gpu).is_err());
    }
    let submission = timing.submission.unwrap();
    assert!(timing.render >= submission.encode + submission.submit);
    assert_eq!(output.readback()?.pixels(), &[[255, 0, 0, 255]; 16]);
    Ok(())
}
