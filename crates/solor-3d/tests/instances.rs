//! Verify depth and per-instance attributes through real GPU readback.
#![cfg(all(feature = "gpu", not(target_arch = "wasm32")))]

use solor::{ImageAsset, raster::DeviceSize, rgb, rgba};
use solor_3d::{Camera, Geometry, Mat4, Vec3, Viewport, vec3};

fn device() -> anyhow::Result<(wgpu::Device, wgpu::Queue)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
    Ok((device, queue))
}

#[test]
#[ignore = "requires a GPU adapter"]
fn instanced_indexed_mesh_preserves_tint_depth_and_draw_order() -> anyhow::Result<()> {
    let (device, queue) = device()?;
    let view = Viewport::new(&device, &queue).with_msaa();
    let quad = Geometry::plane([1., 1.])?.upload(&view)?;
    let camera = Camera::look_at([0., 0., 3.], Vec3::ZERO).orthographic(2., 0.1, 10.);
    let frame = view.frame(camera).light(Vec3::Z, 0.);
    let size = DeviceSize {
        width: 64,
        height: 32,
    };
    let blocks = [
        quad.instance()
            .transform(Mat4::from_translation(vec3(-1., 0., 0.)))
            .tint(rgb(0xff0000)),
        quad.instance()
            .transform(Mat4::from_translation(vec3(1., 0., 0.)))
            .tint(rgb(0x00ff00)),
        quad.instance()
            .transform(Mat4::from_translation(vec3(1., 0., -1.)))
            .tint(rgb(0x0000ff)),
    ];
    let before = frame.render(size, &blocks[..1])?;
    let after = frame.render(size, &blocks)?;
    let sample = |x: usize| after.readback().map(|image| image.pixels()[16 * 64 + x]);
    assert_eq!(sample(16)?, [255, 0, 0, 255]);
    assert_eq!(sample(32)?, [0; 4]);
    assert_eq!(sample(48)?, [0, 255, 0, 255]);
    assert_eq!(before.readback()?.pixels()[16 * 64 + 48], [0; 4]);
    Ok(())
}

#[test]
#[ignore = "requires a GPU adapter"]
fn textured_mesh_preserves_uv_alpha_and_snapshot_when_rendering_again() -> anyhow::Result<()> {
    let (device, queue) = device()?;
    let view = Viewport::new(&device, &queue);
    let quad = Geometry::plane([2., 2.])?.upload(&view)?;
    let camera = Camera::look_at([0., 0., 3.], Vec3::ZERO).orthographic(2., 0.1, 10.);
    let frame = view.frame(camera).light(Vec3::Z, 0.);
    let size = DeviceSize {
        width: 16,
        height: 16,
    };
    let bitmap = ImageAsset::from_rgba8(
        2,
        2,
        vec![255, 0, 0, 255, 0, 255, 0, 128, 0, 0, 255, 255, 0, 0, 0, 0],
    )?;
    let paint = view.textured(bitmap)?;
    let panel = quad.instance().material(&paint).tint(rgba(0xff80ff80));
    let snapshot = view.textured(frame.render(size, &[panel])?)?;

    // Render into the same viewport again before sampling the retained frame.
    let behind = quad.instance().transform(Mat4::from_translation(-Vec3::Z));
    let image = frame.render(size, &[panel, behind])?;
    let pixels = image.readback()?.pixels();
    assert_eq!(pixels[2 * 16 + 2], [128, 0, 0, 128]);
    assert_eq!(pixels[13 * 16 + 13], [255; 4]);

    let copy = frame.render(size, &[quad.instance().material(&snapshot)])?;
    let pixels = copy.readback()?.pixels();
    assert_eq!(pixels[2 * 16 + 2], [128, 0, 0, 128]);
    assert_eq!(pixels[2 * 16 + 13], [0, 32, 0, 64]);
    assert_eq!(pixels[13 * 16 + 2], [0, 0, 128, 128]);
    assert_eq!(pixels[13 * 16 + 13], [0; 4]);
    Ok(())
}
