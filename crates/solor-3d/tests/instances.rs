//! Verify depth and per-instance attributes through real GPU readback.
#![cfg(all(feature = "gpu", not(target_arch = "wasm32")))]

use solor::{raster::DeviceSize, rgb};
use solor_3d::{Camera, Mat4, Vec3, Vertex, Viewport, vec3};

#[test]
#[ignore = "requires a GPU adapter"]
fn instanced_indexed_mesh_preserves_tint_depth_and_draw_order() -> anyhow::Result<()> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
    let view = Viewport::new(&device, &queue).with_msaa();
    let quad = view.indexed_mesh(
        &[
            Vertex::new([-0.5, -0.5, 0.]),
            Vertex::new([0.5, -0.5, 0.]),
            Vertex::new([0.5, 0.5, 0.]),
            Vertex::new([-0.5, 0.5, 0.]),
        ],
        &[0, 1, 2, 0, 2, 3],
    )?;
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
