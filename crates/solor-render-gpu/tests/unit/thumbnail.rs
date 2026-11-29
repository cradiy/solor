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
    let frame = WindowTexture {
        device,
        queue,
        texture,
        thumbnail_pipeline: Arc::default(),
        pixels: OnceLock::new(),
    };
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
