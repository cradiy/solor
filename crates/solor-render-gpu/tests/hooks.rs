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
    GpuFrame, GpuRenderHooks, GpuStage, GpuTextureSurface, GpuWindowExt, Renderer, WindowGpuContext,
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
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let mut ui_renderer = Renderer::new(&device, &queue, format)?;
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
    let mut render = || -> Result<Vec<[u8; 4]>> {
        hooks.draw(
            &mut ui_renderer,
            &ui_frame,
            &target,
            size,
            RasterScale(1.),
            wgpu::Color::WHITE,
        )?;
        let image = DisplayImage::from(GpuTextureSurface::new(&device, &queue, texture.clone())?);
        Ok(image.readback()?.pixels().to_vec())
    };
    let pixels = render()?;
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
