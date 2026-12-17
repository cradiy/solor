use super::*;

#[test]
#[ignore = "requires a GPU adapter"]
fn thumbnail_averages_edge_blocks_and_preserves_full_readback() -> Result<()> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
    let size = wgpu::Extent3d {
        width: 19,
        height: 5,
        depth_or_array_layers: 1,
    };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let pixels: Vec<_> = (0..5)
        .flat_map(|y| (0..19).map(move |x| [x * 10, y * 20, 0, 255]))
        .collect();
    queue.write_texture(
        texture.as_image_copy(),
        pixels.as_flattened(),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(19 * 4),
            rows_per_image: None,
        },
        size,
    );
    let frame = GpuTextureSurface::new(&device, &queue, texture)?;
    let preview = frame
        .readback_thumbnail(DeviceSize {
            width: 9,
            height: 2,
        })?
        .unwrap();
    let expected: Vec<_> = [20, 70]
        .into_iter()
        .flat_map(|g| [10, 35, 55, 75, 95, 115, 135, 155, 175].map(|r| [r, g, 0, 255]))
        .collect();
    assert_eq!(preview.pixels(), expected);
    assert!(frame.pixels.get().is_none());
    assert_eq!(frame.readback()?.pixels(), pixels);
    Ok(())
}

#[test]
#[ignore = "requires a GPU adapter"]
fn same_device_draw_samples_translucent_texture_without_readback() -> Result<()> {
    use solor::{Ui, component, div, layout::Size, px, raster::RasterScale, style::ObjectFit};

    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let descriptor = wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d::default(),
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    };
    let texture = device.create_texture(&descriptor);
    let pixel = [96, 48, 16, 128];
    queue.write_texture(
        texture.as_image_copy(),
        &pixel,
        Default::default(),
        texture.size(),
    );
    let surface = Arc::new(GpuTextureSurface::new(&device, &queue, texture)?);
    let image = DisplayImage::Surface(surface.clone());
    let mut ui = Ui::new();
    let view = ui.mount(component(move |_| {
        div().paint(move |cx| cx.paint_image(Default::default(), cx.size, &image, ObjectFit::Fill))
    }))?;
    ui.layout(
        view,
        Size {
            width: px(1.),
            height: px(1.),
        },
    )?;
    let mut renderer = crate::Renderer::new(&device, &queue, format)?;
    let target = device.create_texture(&wgpu::TextureDescriptor {
        usage: descriptor.usage
            | wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::COPY_SRC,
        ..descriptor
    });
    queue.write_texture(
        target.as_image_copy(),
        &[0, 0, 255, 255],
        Default::default(),
        target.size(),
    );
    renderer.draw_over(
        &ui.record_frame(view)?,
        &target.create_view(&Default::default()),
        surface.dimensions(),
        RasterScale::ONE,
    )?;
    let output = GpuTextureSurface::new(&device, &queue, target)?;
    assert_eq!(output.readback()?.pixels(), &[[96, 48, 143, 255]]);
    assert!(surface.pixels.get().is_none());
    assert_eq!(surface.readback()?.pixels(), &[pixel]);
    Ok(())
}
