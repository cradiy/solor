//! Verify depth and per-instance attributes through real GPU readback.
#![cfg(all(feature = "gpu", not(target_arch = "wasm32")))]

use solor::{ImageAsset, raster::DeviceSize, rgb, rgba};
use solor_3d::{Camera, Geometry, Mat4, Vec3, Viewport, vec3, wgpu};

fn device() -> anyhow::Result<(wgpu::Device, wgpu::Queue)> {
    static INSTANCE: std::sync::LazyLock<wgpu::Instance> = std::sync::LazyLock::new(|| {
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle())
    });
    let adapter = pollster::block_on(INSTANCE.request_adapter(&Default::default()))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
    Ok((device, queue))
}

#[test]
#[ignore = "requires a GPU adapter"]
fn reverse_depth_preserves_distant_occlusion_with_finite_and_infinite_lenses() -> anyhow::Result<()>
{
    use glam::camera::rh::proj::directx;
    use solor_3d::{CameraMatrices, InstanceList};

    let (device, queue) = device()?;
    let view = Viewport::new(&device, &queue).with_reverse_z().with_msaa();
    let quad = Geometry::plane([100_000., 100_000.])?.upload(&view)?;
    let mut list = InstanceList::new(vec![
        quad.instance()
            .unlit()
            .tint(rgb(0xff0000))
            .transform(Mat4::from_translation(-Vec3::Z * 100_000.)),
        quad.instance()
            .unlit()
            .tint(rgb(0x00ff00))
            .transform(Mat4::from_translation(-Vec3::Z * 100_001.)),
    ]);
    let camera = Camera::look_at(Vec3::ZERO, -Vec3::Z);
    let infinite = CameraMatrices::new(
        Mat4::IDENTITY,
        directx::perspective_infinite_reverse(1., 1., 0.1),
    )?;
    let size = DeviceSize {
        width: 32,
        height: 32,
    };
    for frame in [
        view.frame(camera.perspective(1., 0.1, 1_000_000.)),
        view.frame(camera.orthographic(120_000., 0., 200_000.)),
        view.frame_with_matrices(&infinite),
    ] {
        let image = frame.with_frustum_culling().render(size, &list)?;
        assert_eq!(image.readback()?.pixels()[16 * 32 + 16], [255, 0, 0, 255]);
        list.edit().reverse();
    }
    Ok(())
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

    let shifted = solor_3d::CameraMatrices::new(
        Mat4::from_translation(-camera.eye),
        glam::camera::rh::proj::directx::orthographic(-1., 3., -1., 1., 0.1, 10.),
    )?;
    let shifted = view
        .frame_with_matrices(&shifted)
        .with_frustum_culling()
        .light(Vec3::Z, 0.)
        .render(size, &blocks)?;
    let shifted = shifted.readback()?;
    assert_eq!(shifted.pixels()[16 * 64 + 32], [0, 255, 0, 255]);
    assert_eq!(shifted.pixels()[16 * 64 + 48], [0; 4]);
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
    let panel = quad
        .instance()
        .material(&view.textured(bitmap)?)
        .tint(rgba(0xff80ff80));
    let snapshot = view.textured(frame.render(size, std::slice::from_ref(&panel))?)?;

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

#[test]
#[ignore = "requires a GPU adapter"]
fn mesh_hit_updates_an_embedded_ui_without_recoloring_its_previous_frame() -> anyhow::Result<()> {
    use solor::{
        Styled, Ui, component, div,
        layout::{Origin, Size},
        platform::{UiWindow, WindowEvent, WindowHandler},
        pointer::{PointerButton, PointerId, PointerInput, PointerKind, PointerSample},
        px,
        raster::RasterScale,
    };
    use solor_render_gpu::Renderer;

    let (device, queue) = device()?;
    let renderer = Renderer::new(&device, &queue, wgpu::TextureFormat::Bgra8Unorm)?;
    let root = component(|cx| {
        let color = cx.signal(rgb(0xff4400));
        div().w_full().h_full().child(
            div()
                .w(px(16.))
                .h(px(16.))
                .bg(color)
                .on_click(move |cx| cx.set(color, rgb(0x00cc88))),
        )
    });
    let mut panel = UiWindow::with_renderer(Ui::new(), root, renderer)?;
    let logical = Size {
        width: px(32.),
        height: px(32.),
    };
    let scale = RasterScale(1.5);
    let view = Viewport::new(&device, &queue).with_msaa();
    let geometry = Geometry::plane([2., 2.])?;
    let quad = geometry.upload(&view)?;
    let camera = Camera::look_at([0., 0., 3.], Vec3::ZERO).orthographic(2., 0.1, 10.);
    let frame = view.frame(camera).light(-Vec3::Z, 0.);
    let size = DeviceSize {
        width: 144,
        height: 48,
    };
    let left = Mat4::from_translation(-Vec3::X * 2.);
    let first = view.textured(panel.frame(logical, scale)?)?;
    let screen = quad.instance().material(&first).transform(left).unlit();
    let front = Mat4::from_translation(Vec3::new(-3., 0., 0.5));
    let mut screens = [screen.clone(), screen.transform(front)];
    let displayed = frame.render(size, &screens)?;
    panel.frame_submitted()?;

    // The transparent right half of the front screen overlaps the rear button.
    assert_eq!(
        displayed.readback()?.pixels()[12 * 144 + 12],
        [255, 68, 0, 255]
    );
    let ray = camera.screen_ray([12., 12.], [144., 48.])?;
    let targets = [("rear", &geometry, left), ("front", &geometry, front)];
    assert_eq!(ray.nearest(targets).unwrap().0, "front");
    let (target, hit) = ray
        .nearest_where(targets, |_, hit| hit.uv.max_element() < 0.5)
        .unwrap();
    assert_eq!(target, "rear");
    let pointer = PointerSample {
        id: PointerId(1),
        kind: PointerKind::Mouse,
        position: Origin {
            x: logical.width * hit.uv.x,
            y: logical.height * hit.uv.y,
        },
        modifiers: Default::default(),
    };
    for input in [PointerInput::Down, PointerInput::Up] {
        panel.event(WindowEvent::Pointer(input(pointer, PointerButton::Primary)))?;
    }

    let updated = quad
        .instance()
        .material(&view.textured(panel.frame(logical, scale)?)?);
    screens[1].clone_from(&updated);
    let [rear, center] = screens;
    let right = updated
        .unlit()
        .transform(Mat4::from_translation(Vec3::X * 2.));
    let result = frame.render(size, &[rear, center, right])?;
    panel.frame_submitted()?;
    let pixels = result.readback()?.pixels();
    assert_eq!(pixels[12 * 144 + 12], [255, 68, 0, 255]);
    assert_eq!(pixels[12 * 144 + 60], [0, 0, 0, 255]);
    assert_eq!(pixels[12 * 144 + 108], [0, 204, 136, 255]);
    assert_eq!(pixels[36 * 144 + 108], [0; 4]);
    Ok(())
}

#[test]
#[ignore = "requires a GPU adapter"]
fn culling_preserves_draw_order_and_shader_displaced_geometry() -> anyhow::Result<()> {
    let (device, queue) = device()?;
    let view = Viewport::new(&device, &queue);
    let size = DeviceSize {
        width: 64,
        height: 32,
    };
    let camera = Camera::look_at([0., 0., 3.], Vec3::ZERO).orthographic(2., 0.1, 10.);
    let quad = Geometry::plane([1., 1.])?.upload(&view)?;
    let shader = view.material(
        r#"
        @vertex fn vs(@location(0) p: vec3f) -> @builtin(position) vec4f {
            return vec4f(p.xy * 0.5 + vec2f(0.5, 0.), 0.1, 1.);
        }
        @fragment fn fs() -> @location(0) vec4f {
            return vec4f(0., 1., 0., 1.);
        }
    "#,
    )?;
    let panel = |x| {
        quad.instance()
            .unlit()
            .transform(Mat4::from_translation(Vec3::X * x))
    };

    let blocks = [
        panel(-1.).tint(rgb(0xff0000)),
        panel(10.),
        panel(-1.).tint(rgb(0x0000ff)),
        panel(10.).material(&shader),
        panel(-2.).tint(rgb(0xffff00)),
        panel(10.),
    ];
    let reference = view.frame(camera).render(size, &blocks)?;
    let frame = view.frame(camera).with_frustum_culling();
    let filtered = frame.render(size, &blocks)?;
    let pixels = filtered.readback()?;
    assert_eq!(pixels.pixels(), reference.readback()?.pixels());
    assert_eq!(pixels.pixels()[16 * 64 + 16], [0, 0, 255, 255]);
    assert_eq!(pixels.pixels()[16 * 64 + 48], [0, 255, 0, 255]);
    let displaced = quad
        .bounds()
        .transformed(Mat4::from_translation(-9. * Vec3::X));
    let hidden = shader.clone().with_bounds(quad.bounds());
    let displaced_shader = shader.with_bounds(displaced);
    let hidden_frame = frame.render(size, &[panel(10.).material(&hidden)])?;
    assert!(
        hidden_frame
            .readback()?
            .pixels()
            .iter()
            .all(|p| *p == [0; 4])
    );
    let shifted = frame.render(size, &[panel(10.).material(&displaced_shader)])?;
    assert_eq!(shifted.readback()?.pixels()[16 * 64 + 48], [0, 255, 0, 255]);
    assert_eq!(
        frame.render(size, &blocks)?.readback()?.pixels(),
        pixels.pixels()
    );
    Ok(())
}

#[test]
#[ignore = "requires a GPU adapter"]
fn retained_edits_follow_visible_slots_across_frames_and_resizes() -> anyhow::Result<()> {
    use solor_3d::InstanceList;

    let (device, queue) = device()?;
    let view = Viewport::new(&device, &queue);
    let size = DeviceSize {
        width: 80,
        height: 16,
    };
    let camera = Camera::look_at([0., 0., 3.], Vec3::ZERO).orthographic(1., 0.1, 10.);
    let frame = view.frame(camera).with_frustum_culling();
    let quad = Geometry::plane([0.9, 0.9])?.upload(&view)?;
    let panel = |x| {
        quad.instance()
            .transform(Mat4::from_translation(Vec3::X * x))
            .unlit()
    };
    let mut list = InstanceList::new(vec![
        panel(-2.),
        panel(10.),
        panel(0.),
        panel(1.),
        panel(2.),
    ]);
    let compare = |list: &InstanceList, camera| -> anyhow::Result<()> {
        let image = view
            .frame(camera)
            .with_frustum_culling()
            .render(size, list)?;
        let reference = view.frame(camera).render(size, &list[..])?;
        assert_eq!(image.readback()?.pixels(), reference.readback()?.pixels());
        Ok(())
    };

    let first = frame.render(size, &list)?;
    list[4].tint = rgb(0xff0044);
    list[2].tint = rgb(0x112233);
    list[3].tint = rgb(0x0044ff);
    compare(&list, camera)?;
    assert_eq!(first.readback()?.pixels()[8 * 80 + 40], [255; 4]);
    list[1].clone_from(&panel(-1.).tint(rgb(0x118844)));
    list[2] = panel(-10.);
    compare(&list, camera)?;
    list.edit()
        .extend([panel(0.), panel(1.).tint(rgb(0x884411))]);
    compare(&list, camera)?;
    list.edit().truncate(1);
    compare(&list, camera)?;

    list[0] = panel(10.);
    compare(&list, camera)?;
    let moved = Camera::look_at([10., 0., 3.], [10., 0., 0.]).orthographic(1., 0.1, 10.);
    compare(&list, moved)?;
    compare(&list, camera)?;
    list[0] = panel(0.).tint(rgb(0x44aaff));
    compare(&list, camera)?;
    Ok(())
}

#[test]
#[ignore = "requires a GPU adapter"]
fn moving_camera_preserves_compacted_shader_indices_after_edits() -> anyhow::Result<()> {
    use solor_3d::InstanceList;

    let (device, queue) = device()?;
    let view = Viewport::new(&device, &queue);
    let size = DeviceSize {
        width: 32,
        height: 32,
    };
    let quad = Geometry::plane([1., 1.])?.upload(&view)?;
    // An unbounded final instance exposes the number of preceding visible instances.
    let counter = view.material(
        r#"
        struct Output {
            @builtin(position) clip: vec4f,
            @location(0) count: f32,
        }
        @vertex fn vs(@location(0) p: vec3f, @builtin(instance_index) i: u32) -> Output {
            return Output(vec4f(p.xy, 0., 1.), f32(i) / 255.);
        }
        @fragment fn fs(in: Output) -> @location(0) vec4f {
            return vec4f(in.count, 0., 0., 1.);
        }
        "#,
    )?;
    let panel = |x| {
        quad.instance()
            .transform(Mat4::from_translation(Vec3::X * x))
    };
    let mut items = vec![panel(-8.); 64];
    items.extend(std::iter::repeat_n(panel(0.), 64));
    items.extend(std::iter::repeat_n(panel(8.), 73));
    items.push(panel(8.).material(&counter));
    drop(counter);
    drop(quad);
    let mut list = InstanceList::new(items);
    let compare = |list: &InstanceList, x: f32, count: u8| -> anyhow::Result<()> {
        let camera = Camera::look_at([x, 0., 3.], [x, 0., 0.]).orthographic(2., 0.1, 10.);
        let frame = view.frame(camera).with_frustum_culling();
        let reference = frame.render(size, &list[..])?;
        let retained = frame.render(size, list)?;
        let pixels = retained.readback()?;
        assert_eq!(pixels.pixels()[16 * 32 + 16], [count, 0, 0, 255]);
        assert_eq!(pixels.pixels(), reference.readback()?.pixels());
        Ok(())
    };
    compare(&list, -8., 64)?;
    compare(&list, 0., 64)?;
    list[4].transform = Mat4::from_translation(Vec3::X * 8.);
    list[70].transform = Mat4::from_translation(Vec3::X * 1.5);
    compare(&list, 8., 74)?;
    compare(&list, 0., 64)?;
    compare(&list, -8., 63)?;
    list.edit()[..128].rotate_left(32);
    compare(&list, 0., 64)?;
    compare(&list, 8., 74)?;
    Ok(())
}

#[test]
#[ignore = "requires a GPU adapter"]
fn retained_materials_share_uniform_updates_but_keep_distinct_textures() -> anyhow::Result<()> {
    use solor::ImageSampling;
    use solor_3d::{InstanceList, MaterialBindings};

    let (device, queue) = device()?;
    let view = Viewport::new(&device, &queue);
    let quad = Geometry::plane([1., 1.])?.upload(&view)?;
    let camera = Camera::look_at([0., 0., 3.], Vec3::ZERO);
    let size = DeviceSize {
        width: 16,
        height: 8,
    };
    let weight = view.uniform(0.0_f32)?;
    let bitmap = view.texture(ImageAsset::from_rgba8(
        2,
        1,
        vec![255, 0, 0, 255, 0, 0, 255, 255],
    )?)?;
    let bindings = MaterialBindings::new()
        .uniform(0, &weight)
        .texture(1, &bitmap)
        .texture(
            2,
            &view.texture(view.frame(camera).clear(rgb(0x00ff00)).render(size, &[])?)?,
        )
        .sampler(3, ImageSampling::Nearest)
        .sampler(4, ImageSampling::Linear);
    let material = view.material_with(
        r#"
        @group(1) @binding(0) var<uniform> weight: f32;
        @group(1) @binding(1) var a: texture_2d<f32>;
        @group(1) @binding(2) var b: texture_2d<f32>;
        @group(1) @binding(3) var point: sampler;
        @group(1) @binding(4) var bilinear: sampler;

        @vertex fn vs(@location(0) p: vec3f, @location(7) origin: vec4f) -> @builtin(position) vec4f {
            return vec4f(p.xy + origin.xy, 0., 1.);
        }

        @fragment fn fs() -> @location(0) vec4f {
            let uv = vec2f(0.375, 0.5);
            return mix(textureSample(a, point, uv), textureSample(b, bilinear, uv), weight);
        }
        "#, &bindings)?;
    assert!(material.with_bindings(&MaterialBindings::new()).is_err());
    let other = material.with_bindings(&bindings.texture(2, &bitmap))?;
    let panels = InstanceList::new(vec![
        quad.instance()
            .material(&material)
            .transform(Mat4::from_translation(-Vec3::X * 0.5)),
        quad.instance()
            .material(&other)
            .transform(Mat4::from_translation(Vec3::X * 0.5)),
    ]);
    let frame = view.frame(camera);
    let before = frame.render(size, &panels)?;
    weight.write(1.);
    let after = frame.render(size, &panels)?;
    let left = 4 * 16 + 4;
    let right = 4 * 16 + 12;
    let pixels = before.readback()?.pixels();
    assert_eq!(pixels[left], [255, 0, 0, 255]);
    assert_eq!(pixels[right], pixels[left]);
    let pixels = after.readback()?.pixels();
    assert_eq!(pixels[left], [0, 255, 0, 255]);
    let [r, g, b, a] = pixels[right];
    assert!(r.abs_diff(191) <= 1 && b.abs_diff(64) <= 1);
    assert_eq!([g, a], [0, 255]);
    Ok(())
}

#[test]
#[ignore = "requires a GPU adapter"]
fn translucent_meshes_respect_depth_blending_and_projected_winding() -> anyhow::Result<()> {
    use solor_3d::{Blend, Cull, Depth};

    let (device, queue) = device()?;
    let view = Viewport::new(&device, &queue).with_msaa();
    let camera = Camera::look_at([0., 0., 3.], Vec3::ZERO).orthographic(1., 0.1, 10.);
    let quad = Geometry::plane([1., 1.])?.upload(&view)?;
    let glow = view
        .material_builder()
        .blend(Blend::Additive)
        .depth(Depth::ReadOnly)
        .lit()?;
    let overlay = view
        .material_builder()
        .blend(Blend::Replace)
        .depth(Depth::Disabled)
        .textured(ImageAsset::from_rgba8(1, 1, vec![255, 0, 0, 128])?)?;
    let front = view.material_builder().cull(Cull::Back).lit()?;
    let back = view.material_builder().cull(Cull::Front).lit()?;
    let panel = |x, z| {
        quad.instance()
            .unlit()
            .transform(Mat4::from_translation(vec3(x, 0., z)))
    };
    let mirrored = Mat4::from_translation(vec3(1.5, 0., 1.)) * Mat4::from_scale(vec3(-1., 1., 1.));
    let size = DeviceSize {
        width: 64,
        height: 16,
    };
    let image = view.frame(camera).clear(rgb(0x000020)).render(
        size,
        &[
            // Both translucent draws contribute even when the nearer one comes first.
            panel(-1.5, 1.).material(&glow).tint(rgba(0xff000080)),
            panel(-1.5, 0.).material(&glow).tint(rgba(0x00ff0040)),
            // An opaque surface still occludes the glow.
            panel(-0.5, 1.).tint(rgb(0x0000ff)),
            panel(-0.5, 0.).material(&glow),
            // An overlay ignores depth and replaces destination alpha.
            panel(0.5, 1.),
            panel(0.5, 0.).material(&overlay),
            // Mirroring reverses the winding of the same mesh.
            quad.instance()
                .unlit()
                .transform(mirrored)
                .material(&back)
                .tint(rgb(0x00ff00)),
            quad.instance().unlit().transform(mirrored).material(&front),
            panel(1.5, 1.).material(&back),
        ],
    )?;
    let row = &image.readback()?.pixels()[8 * 64..];
    assert_eq!(row[8], [128, 64, 32, 255]);
    assert_eq!(row[24], [0, 0, 255, 255]);
    assert_eq!(row[40], [128, 0, 0, 128]);
    assert_eq!(row[56], [0, 255, 0, 255]);
    Ok(())
}

#[test]
#[ignore = "requires a GPU adapter"]
fn instance_params_follow_visible_slots_across_material_and_visibility_changes()
-> anyhow::Result<()> {
    use solor_3d::InstanceList;

    let (device, queue) = device()?;
    let view = Viewport::new(&device, &queue);
    let camera = Camera::look_at([0., 0., 3.], Vec3::ZERO).orthographic(2., 0.1, 10.);
    let frame = view.frame(camera).with_frustum_culling();
    let size = DeviceSize {
        width: 32,
        height: 16,
    };
    let quad = Geometry::plane([1., 1.])?.upload(&view)?;
    let paint = view
        .material(
            r#"
        struct Input {
            @location(0) position: vec3f,
            @location(7) origin: vec4f,
            @location(10) params: vec4f,
        }
        struct Output {
            @builtin(position) clip: vec4f,
            @location(0) color: vec4f,
        }
        @vertex fn vs(in: Input) -> Output {
            let xy = (in.position.xy + in.origin.xy) * vec2f(0.5, 1.);
            return Output(vec4f(xy, 0., 1.), in.params);
        }
        @fragment fn fs(in: Output) -> @location(0) vec4f { return in.color; }
    "#,
        )?
        .with_bounds(quad.bounds());

    let panel = |x| {
        quad.instance()
            .unlit()
            .transform(Mat4::from_translation(Vec3::X * x))
    };
    let red = [1., 0., 0., 1.];
    let green = [0., 1., 0., 1.];
    let blue = [0., 0., 1., 1.];
    let mut list = InstanceList::new(vec![panel(10.), panel(-1.), panel(1.)]);
    let sample = |list: &InstanceList| -> anyhow::Result<_> {
        let image = frame.render(size, list)?;
        let row = &image.readback()?.pixels()[8 * 32..];
        Ok([row[8], row[16], row[24]])
    };
    let white = [255; 4];
    let clear = [0; 4];
    assert_eq!(sample(&list)?, [white, clear, white]);
    list[2] = panel(1.).material(&paint).params(green);
    assert_eq!(sample(&list)?, [white, clear, [0, 255, 0, 255]]);
    list[1] = panel(-1.).material(&paint).params(red);
    assert_eq!(sample(&list)?, [[255, 0, 0, 255], clear, [0, 255, 0, 255]]);
    *list.params_mut(2) = blue;
    assert_eq!(sample(&list)?, [[255, 0, 0, 255], clear, [0, 0, 255, 255]]);

    list[0] = panel(10.).material(&paint).params(red);
    *list.params_mut(1) = green;
    assert_eq!(sample(&list)?, [[0, 255, 0, 255], clear, [0, 0, 255, 255]]);
    list.update_params(.., |i, params| *params = [green, blue, blue][i])?;
    list.update_params(1..=2, |i, params| *params = [blue, green, red][i])?;
    assert_eq!(sample(&list)?, [[0, 255, 0, 255], clear, [255, 0, 0, 255]]);

    list[0].transform = Mat4::IDENTITY;
    list[1].clone_from(&panel(-1.).material(&paint).params(blue));
    let image = frame.render(size, &list)?;
    let pixels = image.readback()?.pixels();
    assert_eq!(pixels[8 * 32 + 8], [0, 0, 255, 255]);
    assert_eq!(pixels[8 * 32 + 16], [0, 255, 0, 255]);
    assert_eq!(pixels, frame.render(size, &list[..])?.readback()?.pixels());

    // A batch can span pending edits on both sides.
    *list.params_mut(0) = red;
    *list.params_mut(2) = green;
    list.update_params(1..2, |_, p| *p = red)?;
    assert!(list.update_params(1..4, |_, p| *p = blue).is_err());
    assert_eq!(
        sample(&list)?,
        [[255, 0, 0, 255], [255, 0, 0, 255], [0, 255, 0, 255]]
    );
    Ok(())
}

#[test]
#[ignore = "requires a GPU adapter"]
fn shared_vertex_edits_refresh_retained_visibility_and_picking() -> anyhow::Result<()> {
    use solor_3d::{InstanceList, Ray, Vertex};

    let (device, queue) = device()?;
    let view = Viewport::new(&device, &queue);
    let camera = Camera::look_at([0., 0., 3.], Vec3::ZERO).orthographic(2., 0.1, 10.);
    let frame = view.frame(camera).with_frustum_culling();
    let size = DeviceSize {
        width: 32,
        height: 16,
    };
    let plane = Geometry::plane([1., 1.])?;
    let mut vertices = vec![Vertex::new([100., 100., 100.]); 512];
    let mut indices = Vec::new();
    for (x, start) in [(10., 126)]
        .into_iter()
        .chain((0..9).map(|i| (12. + i as f32, 300 + 4 * i)))
    {
        for (i, v) in plane.vertices().iter().enumerate() {
            vertices[start + i] = *v;
            vertices[start + i].position.x += x;
        }
        indices.extend(plane.indices().unwrap().iter().map(|&i| i + start as u32));
    }
    let geometry = Geometry::indexed(vertices, indices)?;
    geometry.prepare_picking();
    let mut panel = geometry.into_dynamic(&view)?;
    let panels = InstanceList::new(vec![panel.mesh().instance().unlit(); 64]);
    let ray = Ray::new([0., 0., 3.], -Vec3::Z)?;
    let hit = |p: &solor_3d::DynamicMesh| ray.cast(p.geometry(), Mat4::IDENTITY);
    let sample = |image: &solor::DisplayImage| image.readback().map(|p| p.pixels()[8 * 32 + 16]);
    // Warm the list's block bounds before deforming it under a stationary camera.
    let distant = Camera::look_at([-5., 0., 3.], [-5., 0., 0.]).orthographic(2., 0.1, 10.);
    view.frame(distant)
        .with_frustum_culling()
        .render(size, &panels)?;
    assert_eq!(sample(&frame.render(size, &panels)?)?, [0; 4]);
    assert!(hit(&panel).is_none());

    panel.update_vertices(126..=129, |i, v| {
        *v = plane.vertices()[i - 126].color(rgb(0xff0000));
    })?;
    assert_eq!(panels[0].mesh.bounds().min.x, -0.5);
    assert_eq!(panels[0].mesh.bounds().max.x, 20.5);
    assert!(hit(&panel).is_some());
    let snapshot = frame.render(size, &panels)?;
    panel.update_vertices(126..130, |_, v| {
        v.uv = [0.25, 0.75].into();
        *v = v.color(rgb(0x00ff00));
    })?;
    assert_eq!(hit(&panel).unwrap().uv.to_array(), [0.25, 0.75]);
    assert_eq!(sample(&frame.render(size, &panels)?)?, [0, 255, 0, 255]);

    view.frame(camera).render(size, &panels)?;
    panel.update_vertices(126..130, |_, v| v.position.x += 10.)?;
    assert_eq!(panel.geometry().bounds().min.x, 9.5);
    assert!(hit(&panel).is_none());
    assert_eq!(sample(&frame.render(size, &panels)?)?, [0; 4]);
    panel.update_vertices(126..130, |_, v| v.position.x -= 10.)?;
    assert_eq!(sample(&frame.render(size, &panels)?)?, [0, 255, 0, 255]);
    assert_eq!(sample(&snapshot)?, [255, 0, 0, 255]);
    Ok(())
}

#[test]
#[ignore = "requires a GPU adapter"]
fn shared_skin_matches_cpu_positions_normals_and_texture_after_pose_changes() -> anyhow::Result<()>
{
    use solor_3d::{InstanceList, SkinWeights};

    let (device, queue) = device()?;
    let view = Viewport::new(&device, &queue);
    let size = DeviceSize {
        width: 96,
        height: 48,
    };
    let camera = Camera::look_at([0., 0., 3.], Vec3::ZERO).orthographic(2., 0.1, 10.);
    let frame = view.frame(camera).light(Vec3::Z, 0.).with_frustum_culling();
    let material = view.textured(ImageAsset::from_rgba8(
        2,
        1,
        vec![255, 128, 0, 255, 0, 128, 255, 255],
    )?)?;
    let plane = Geometry::plane([1., 1.])?;
    let vertices: Vec<_> = plane
        .vertices()
        .iter()
        .map(|v| v.normal(vec3(1., 0., 1.).normalize()).color(rgb(0x80ffff)))
        .collect();
    let indices = plane.indices().unwrap();
    let geometry = Geometry::indexed(vertices.clone(), indices.to_vec())?;
    let weights = [
        SkinWeights::rigid(0),
        SkinWeights::rigid(0),
        SkinWeights {
            joints: [0, 1, 2, 3],
            weights: [1., 2., 1., 4.],
        },
        SkinWeights {
            joints: [u16::MAX, 1, 2, 3],
            weights: [0., 0., 1., 1.],
        },
    ];
    let far = [Mat4::from_translation(Vec3::X * 10.); 4];
    let mut skin = geometry.upload_skinned(&view, &weights, &far)?;
    let panels = |mesh: &solor_3d::Mesh| {
        InstanceList::new(
            [-1., 1.]
                .map(|x| {
                    mesh.instance()
                        .material(&material)
                        .transform(Mat4::from_translation(Vec3::X * x))
                })
                .to_vec(),
        )
    };
    let list = panels(skin.mesh());
    let blank = frame.render(size, &list)?;
    assert!(blank.readback()?.pixels().iter().all(|p| *p == [0; 4]));

    let pose = [
        Mat4::IDENTITY,
        Mat4::from_scale(vec3(1.5, 0.75, 0.5)),
        Mat4::from_translation(Vec3::Y * 0.25),
        Mat4::from_scale(vec3(0.5, 1., 2.)),
    ];
    let mut posed = vertices;
    for (v, influence) in posed.iter_mut().zip(weights) {
        let mut m = Mat4::ZERO;
        for (j, w) in influence.joints.into_iter().zip(influence.weights) {
            if w > 0. {
                m += pose[j as usize] * w;
            }
        }
        m *= 1. / influence.weights.iter().sum::<f32>();
        v.position = m.transform_point3(v.position);
        v.normal = m
            .inverse()
            .transpose()
            .transform_vector3(v.normal)
            .normalize();
    }
    let expected = frame.render(size, &panels(&view.indexed_mesh(&posed, indices)?))?;
    assert!(expected.readback()?.pixels().iter().any(|p| p[3] == 255));
    skin.set_pose(&pose)?;
    assert!(skin.set_pose(&far[..3]).is_err());
    let actual = frame.render(size, &list)?;
    skin.set_pose(&far)?;
    assert_eq!(
        frame.render(size, &list)?.readback()?.pixels(),
        blank.readback()?.pixels()
    );
    for (a, b) in actual
        .readback()?
        .pixels()
        .iter()
        .zip(expected.readback()?.pixels())
    {
        assert!(
            a.iter().zip(b).all(|(&x, &y)| x.abs_diff(y) <= 1),
            "{a:?} vs {b:?}"
        );
    }
    Ok(())
}

#[test]
#[ignore = "requires a GPU adapter"]
fn blended_child_pose_moves_a_retained_mesh_back_into_view() -> anyhow::Result<()> {
    use solor_3d::{InstanceList, Joint, JointTrack, JointTransform, Skeleton, SkinWeights};
    let (device, queue) = device()?;
    let view = Viewport::new(&device, &queue);
    let camera = Camera::look_at([0., 0., 3.], Vec3::ZERO).orthographic(2., 0.1, 10.);
    let frame = view.frame(camera).with_frustum_culling();
    let size = DeviceSize {
        width: 64,
        height: 32,
    };
    let rig = Skeleton::new([
        Joint::default(),
        Joint {
            parent: Some(0),
            bind: JointTransform {
                translation: Vec3::X,
                ..Default::default()
            },
        },
    ])?;
    let slide = rig.clip([JointTrack {
        translations: vec![(0., 4. * Vec3::X), (1., Vec3::ZERO)],
        ..Default::default()
    }])?;
    let idle = rig.clip([])?;
    let mut pose = rig.pose();
    pose.sample(&slide, 0.)?;
    let mut skin = Geometry::plane([0.5, 0.5])?.upload_skinned(
        &view,
        &[SkinWeights::rigid(1); 4],
        pose.skin_matrices(),
    )?;
    let list = InstanceList::new(vec![skin.mesh().instance().unlit()]);
    assert!(
        frame
            .render(size, &list)?
            .readback()?
            .pixels()
            .iter()
            .all(|p| *p == [0; 4])
    );
    pose.sample(&slide, 0.5)?;
    pose.blend(&idle, 0., 0.5)?;
    skin.set_pose(pose.skin_matrices())?;
    let image = frame.render(size, &list)?;
    let pixels = image.readback()?.pixels();
    assert_eq!(pixels[16 * 64 + 48], [255; 4]);
    assert_eq!(pixels[16 * 64 + 32], [0; 4]);
    Ok(())
}

fn color_target(view: &Viewport, size: DeviceSize) -> wgpu::Texture {
    attachment_texture(
        view.device(),
        size,
        view.target().colors[0],
        wgpu::TextureUsages::COPY_SRC,
    )
}

fn attachment_texture(
    device: &wgpu::Device,
    size: DeviceSize,
    format: wgpu::TextureFormat,
    extra: wgpu::TextureUsages,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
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
            | wgpu::TextureUsages::TEXTURE_BINDING
            | extra,
        view_formats: &[],
    })
}

fn color_pass<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    color: &wgpu::TextureView,
    load: wgpu::LoadOp<wgpu::Color>,
) -> wgpu::RenderPass<'a> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: color,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load,
                store: wgpu::StoreOp::Store,
            },
        })],
        ..Default::default()
    })
}

#[test]
#[ignore = "requires a GPU adapter"]
fn application_pass_interleaves_two_cameras_and_a_custom_hdr_pipeline() -> anyhow::Result<()> {
    use solor_3d::{InstanceList, TargetFormat, Vertex};

    let (device, queue) = device()?;
    let view = Viewport::new(&device, &queue).with_target(TargetFormat {
        colors: vec![wgpu::TextureFormat::Rgba16Float],
        depth: None,
        samples: 1,
    });
    let size = DeviceSize {
        width: 96,
        height: 32,
    };
    let target = color_target(&view, size);
    let color = target.create_view(&Default::default());
    let quad = Geometry::plane([1., 1.])?.upload(&view)?;
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(
            "
            @vertex fn vs(@location(0) p: vec3f) -> @builtin(position) vec4f {
                return vec4f(p.x / 3., p.y, 0., 1.);
            }
            @fragment fn fs() -> @location(0) vec4f {
                return vec4f(0., 0., 2., 1.);
            }"
            .into(),
        ),
    });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: None,
        layout: None,
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: None,
            compilation_options: Default::default(),
            buffers: &[Some(Vertex::layout())],
        },
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: None,
            compilation_options: Default::default(),
            targets: &[Some(view.target().colors[0].into())],
        }),
        multiview_mask: None,
        cache: None,
    });
    let camera = |x| Camera::look_at([x, 0., 3.], [x, 0., 0.]).orthographic(2., 0.1, 10.);
    let mut list = InstanceList::new(vec![quad.instance().unlit().tint(rgb(0xff0000))]);
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = color_pass(
            &mut encoder,
            &color,
            wgpu::LoadOp::Clear(wgpu::Color::WHITE),
        );
        view.frame(camera(2.))
            .with_frustum_culling()
            .draw(&mut pass, size, &list)?;
        pass.set_pipeline(&pipeline);
        quad.draw(&mut pass, 0..1);
        list[0].tint = rgb(0x00ff00);
        view.frame(camera(-2.))
            .with_frustum_culling()
            .draw(&mut pass, size, &list)?;
    }
    let row = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(size.width) * 8,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut source = target.as_image_copy();
    source.origin.y = size.height / 2;
    encoder.copy_texture_to_buffer(
        source,
        wgpu::TexelCopyBufferInfo {
            buffer: &row,
            layout: Default::default(),
        },
        wgpu::Extent3d {
            height: 1,
            ..target.size()
        },
    );
    let (send, recv) = std::sync::mpsc::channel();
    encoder.map_buffer_on_submit(&row, wgpu::MapMode::Read, .., move |result| {
        send.send(result).unwrap()
    });
    let index = view.queue().submit([encoder.finish()]);
    device.poll(wgpu::PollType::Wait {
        submission_index: Some(index),
        timeout: None,
    })?;
    recv.recv()??;
    let mapped = row.slice(..).get_mapped_range()?;
    let pixels: &[[u16; 4]] = bytemuck::cast_slice(&mapped);
    let (one, two) = (0x3c00, 0x4000); // IEEE 754 binary16
    assert_eq!(pixels[0], [one; 4]);
    assert_eq!(pixels[16], [one, 0, 0, one]);
    assert_eq!(pixels[48], [0, 0, two, one]);
    assert_eq!(pixels[80], [0, one, 0, one]);
    Ok(())
}

fn compute_pipeline(device: &wgpu::Device, source: &str) -> wgpu::ComputePipeline {
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: None,
        module: &module,
        entry_point: None,
        compilation_options: Default::default(),
        cache: None,
    })
}

#[test]
#[ignore = "requires a GPU adapter"]
fn application_compute_and_material_share_ordered_skin_poses() -> anyhow::Result<()> {
    use solor_3d::{SkinWeights, TargetFormat};
    use solor_render_gpu::GpuTextureSurface;

    let (device, queue) = device()?;
    let view = Viewport::new(&device, &queue).with_target(TargetFormat {
        depth: None,
        ..Default::default()
    });
    let plane = Geometry::plane([1., 1.])?;
    let shift = |x| Mat4::from_translation(Vec3::X * x);
    let mut skin = plane.upload_skinned(&view, &[SkinWeights::rigid(0); 4], &[shift(10.)])?;
    let compute = compute_pipeline(
        &device,
        "
            @group(0) @binding(0) var<storage, read_write> pose: array<mat4x4f>;
            @compute @workgroup_size(1) fn step() { pose[0][3].x += 4.; }
        ",
    );
    let bind = |layout: &wgpu::BindGroupLayout| {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: skin.pose_buffer().as_entire_binding(),
            }],
        })
    };
    let write = bind(&compute.get_bind_group_layout(0));
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: None,
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        }],
    });
    let material = view.material_builder().shader_with_group(
        "
        @group(1) @binding(0) var<storage, read> pose: array<mat4x4f>;
        @vertex fn vs(@location(0) p: vec3f) -> @builtin(position) vec4f {
            return vec4f(p.x / 3., p.y, 0., 1.);
        }
        @fragment fn fs() -> @location(0) vec4f {
            let x = pose[0][3].x / 2.;
            return vec4f(max(-x, 0.), max(x, 0.), 1. - abs(x), 1.);
        }
    ",
        &layout,
        &bind(&layout),
    )?;
    let items = [skin.mesh().instance().material(&material)];
    let camera = Camera::look_at([0., 0., 3.], Vec3::ZERO).orthographic(2., 0.1, 10.);
    let size = DeviceSize {
        width: 96,
        height: 32,
    };
    let target = color_target(&view, size);
    let color = target.create_view(&Default::default());
    let draw = |encoder: &mut wgpu::CommandEncoder, load| {
        let mut pass = color_pass(encoder, &color, load);
        view.frame(camera).draw(&mut pass, size, &items)
    };
    let mut encoder = device.create_command_encoder(&Default::default());
    skin.encode_pose(&mut encoder, &[shift(-2.)])?;
    draw(&mut encoder, wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT))?;
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&compute);
        pass.set_bind_group(0, &write, &[]);
        pass.dispatch_workgroups(1, 1, 1);
        skin.dispatch_skinning(&mut pass, plane.bounds().transformed(shift(2.)))?;
    }
    draw(&mut encoder, wgpu::LoadOp::Load)?;
    skin.encode_pose(&mut encoder, &[Mat4::IDENTITY])?;
    draw(&mut encoder, wgpu::LoadOp::Load)?;
    queue.submit([encoder.finish()]);

    let image = solor::DisplayImage::from(GpuTextureSurface::new(&device, &queue, target)?);
    let pixels = image.readback()?.pixels();
    assert_eq!(pixels[16 * 96 + 16], [255, 0, 0, 255]);
    assert_eq!(pixels[16 * 96 + 80], [0, 255, 0, 255]);
    assert_eq!(pixels[16 * 96 + 48], [0, 0, 255, 255]);
    Ok(())
}

#[test]
#[ignore = "requires a GPU adapter"]
fn compute_generated_meshes_share_vertex_and_index_ranges() -> anyhow::Result<()> {
    use solor_3d::{Aabb, TargetFormat};
    use solor_render_gpu::GpuTextureSurface;
    use wgpu::{BufferUsages, IndexFormat};

    let (device, queue) = device()?;
    let view = Viewport::new(&device, &queue).with_target(TargetFormat {
        depth: None,
        ..Default::default()
    });
    let arena = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 132,
        usage: BufferUsages::STORAGE | BufferUsages::VERTEX | BufferUsages::INDEX,
        mapped_at_creation: false,
    });
    let bounds = Aabb {
        min: vec3(-0.8, -0.8, 0.),
        max: vec3(0.8, 0.8, 0.),
    };
    let vertices = arena.slice(4..112);
    let direct = view.mesh_from_buffers(vertices, None, bounds)?;
    let indexed = |range, format| {
        view.mesh_from_buffers(vertices, Some((arena.slice(range), format)), bounds)
    };
    let short = indexed(114..120, IndexFormat::Uint16)?;
    let long = indexed(120..132, IndexFormat::Uint32)?;
    let items = [
        (&direct, -2., 0xff0000),
        (&short, 0., 0x00ff00),
        (&long, 2., 0x0000ff),
    ]
    .map(|(mesh, x, color)| {
        mesh.instance()
            .unlit()
            .tint(rgb(color))
            .transform(Mat4::from_translation(Vec3::X * x))
    });

    let compute = compute_pipeline(
        &device,
        "
            @group(0) @binding(0) var<storage, read_write> arena: array<u32>;
            @compute @workgroup_size(3) fn generate(@builtin(local_invocation_index) i: u32) {
                let p = array(vec2f(-0.8, -0.8), vec2f(0.8, -0.8), vec2f(0., 0.8))[i];
                let base = 1u + i * 9u;
                arena[base] = bitcast<u32>(p.x);
                arena[base + 1u] = bitcast<u32>(p.y);
                arena[base + 8u] = 0xffffffffu;
                if i == 0u {
                    // Two bytes of padding followed by three u16 indices.
                    arena[28] = 0xffffu;
                    arena[29] = 0x00020001u;
                }
                arena[30u + i] = i;
            }
        ",
    );
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &compute.get_bind_group_layout(0),
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: arena.as_entire_binding(),
        }],
    });
    let size = DeviceSize {
        width: 96,
        height: 32,
    };
    let target = color_target(&view, size);
    let color = target.create_view(&Default::default());
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&compute);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(1, 1, 1);
    }
    {
        let mut pass = color_pass(
            &mut encoder,
            &color,
            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
        );
        let camera = Camera::look_at([0., 0., 3.], Vec3::ZERO).orthographic(2., 0.1, 10.);
        view.frame(camera)
            .with_frustum_culling()
            .draw(&mut pass, size, &items)?;
    }
    queue.submit([encoder.finish()]);
    let image = solor::DisplayImage::from(GpuTextureSurface::new(&device, &queue, target)?);
    let pixels = image.readback()?.pixels();
    assert_eq!(pixels[16 * 96 + 16], [255, 0, 0, 255]);
    assert_eq!(pixels[16 * 96 + 48], [0, 255, 0, 255]);
    assert_eq!(pixels[16 * 96 + 80], [0, 0, 255, 255]);
    Ok(())
}

#[test]
#[ignore = "requires a GPU adapter"]
fn indirect_batches_draw_only_gpu_selected_instances() -> anyhow::Result<()> {
    use solor_3d::{InstanceData, Instances, TargetFormat, Vertex};
    use solor_render_gpu::GpuTextureSurface;
    use wgpu::BufferUsages;

    let (device, queue) = device()?;
    let view = Viewport::new(&device, &queue).with_target(TargetFormat {
        depth: None,
        ..Default::default()
    });
    let quad = Geometry::plane([0.6, 0.6])?.upload(&view)?;
    let triangle = view.mesh(&[
        Vertex::new([-0.2, -0.2, 0.]),
        Vertex::new([0.2, -0.2, 0.]),
        Vertex::new([0., 0.2, 0.]),
    ])?;
    let marker = view.material("
        @vertex fn vs(@location(0) p: vec3f, @location(10) offset: vec4f) -> @builtin(position) vec4f {
            return vec4f(p.xy + offset.xy, 0., 1.);
        }
        @fragment fn fs() -> @location(0) vec4f { return vec4f(0., 0., 1., 1.); }
    ")?;
    let compute = compute_pipeline(
        &device,
        "
        struct Item { model: array<f32, 16>, tint: u32, unlit: u32 }
        struct Output {
            args: array<u32, 16>,
            items: array<Item, 3>,
            marker: vec4f,
        }
        @group(0) @binding(0) var<storage, read_write> out: Output;
        fn place(i: u32, x: f32, tint: u32) {
            out.items[i].model = array<f32, 16>(
                1.,0.,0.,0., 0.,1.,0.,0., 0.,0.,1.,0., x,0.,0.,1.);
            out.items[i].tint = tint;
            out.items[i].unlit = 1u;
        }
        @compute @workgroup_size(1) fn select_visible() {
            var count = 0u;
            for (var i = 0u; i < 3u; i++) {
                let x = array(-2., 8., 2.)[i];
                if abs(x) > 3. { continue; }
                place(count, x, select(0xff0000ffu, 0xff00ff00u, x > 0.));
                count++;
            }
            place(2u, 0., 0xffff0000u);
            out.marker = vec4f(0., 0.625, 0., 0.);
            out.args = array<u32, 16>(
                0u, 6u,count,0u,0u,0u, 3u,1u,0u,0u, 6u,0u,0u,0u,0u, 0u);
        }
    ",
    );
    let stride = size_of::<InstanceData>() as u64;
    let end = 64 + 3 * stride;
    let params = end.next_multiple_of(16);
    let output = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: params + 16,
        usage: BufferUsages::STORAGE | BufferUsages::VERTEX | BufferUsages::INDIRECT,
        mapped_at_creation: false,
    });
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &compute.get_bind_group_layout(0),
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: output.as_entire_binding(),
        }],
    });
    let last = output.slice(end - stride..end);
    let batches = [
        quad.instances(output.slice(64..end))
            .indirect(output.slice(4..24)),
        triangle
            .instances(last)
            .material(&marker)
            .params(output.slice(params..))
            .indirect(output.slice(24..40)),
        quad.instances(last).indirect(output.slice(40..60)),
    ];
    let size = DeviceSize {
        width: 96,
        height: 32,
    };
    let camera = Camera::look_at([0., 0., 3.], Vec3::ZERO).orthographic(2., 0.1, 10.);
    let target = color_target(&view, size);
    let color = target.create_view(&Default::default());
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&compute);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(1, 1, 1);
    }
    {
        let mut pass = color_pass(
            &mut encoder,
            &color,
            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
        );
        view.frame(camera)
            .draw(&mut pass, size, Instances::gpu(&batches))?;
    }
    queue.submit([encoder.finish()]);
    let image = solor::DisplayImage::from(GpuTextureSurface::new(&device, &queue, target)?);
    let pixels = image.readback()?.pixels();
    assert_eq!(pixels[16 * 96 + 16], [255, 0, 0, 255]);
    assert_eq!(pixels[16 * 96 + 80], [0, 255, 0, 255]);
    assert_eq!(pixels[6 * 96 + 48], [0, 0, 255, 255]);
    assert_eq!(pixels[16 * 96 + 48], [0; 4]);

    let display = Viewport::new(&device, &queue);
    let direct = display.frame(camera).render(size, &quad.instances(last))?;
    assert_eq!(direct.readback()?.pixels()[16 * 96 + 48], [0, 0, 255, 255]);
    Ok(())
}

#[test]
#[ignore = "requires a GPU adapter"]
fn depth_prepass_occludes_multiple_outputs_sampled_in_one_submission() -> anyhow::Result<()> {
    use solor_3d::{MaterialBindings, TargetFormat};
    use solor_render_gpu::GpuTextureSurface;
    use wgpu::{ColorWrites, LoadOp, StoreOp, TextureFormat::*};

    let (device, queue) = device()?;
    let size = DeviceSize {
        width: 32,
        height: 32,
    };
    let camera = Camera::look_at([0., 0., 3.], Vec3::ZERO).orthographic(2., 1., 5.);
    let viewport = |colors, depth| {
        Viewport::new(&device, &queue).with_target(TargetFormat {
            colors,
            depth,
            samples: 1,
        })
    };
    let prepass = viewport(vec![], Some(Depth32Float));
    let scene = viewport(vec![Rgba8Unorm, R32Uint], Some(Depth32Float));
    let composite = viewport(vec![Rgba8Unorm], None);
    let attachment = |format| {
        attachment_texture(&device, size, format, wgpu::TextureUsages::empty())
            .create_view(&Default::default())
    };
    let depth = attachment(Depth32Float);
    let color = attachment(Rgba8Unorm);
    let ids = attachment(R32Uint);
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        compare: Some(wgpu::CompareFunction::Less),
        ..Default::default()
    });
    let occluder = Geometry::plane([1., 1.])?.upload(&prepass)?;
    let quad = Geometry::plane([2., 2.])?.upload(&scene)?;
    let write = scene
        .material_builder()
        .color_output(0, None, ColorWrites::RED)
        .color_output(1, None, ColorWrites::ALL)
        .shader(
            "
            struct Output { @location(0) color: vec4f, @location(1) id: u32 }
            @vertex fn vs(@location(0) p: vec3f) -> @builtin(position) vec4f {
                return vec4f(p.xy, 0.5, 1.);
            }
            @fragment fn fs() -> Output { return Output(vec4f(1.), 117u); }
        ",
        )?;
    let read = composite.material_with(
        "
        @group(1) @binding(0) var color: texture_2d<f32>;
        @group(1) @binding(1) var ids: texture_2d<u32>;
        @group(1) @binding(2) var depth: texture_depth_2d;
        @group(1) @binding(3) var shadow: sampler_comparison;
        @vertex fn vs(@location(0) p: vec3f) -> @builtin(position) vec4f {
            return vec4f(p.xy, 0., 1.);
        }
        @fragment fn fs(@builtin(position) p: vec4f) -> @location(0) vec4f {
            let pos = vec2i(p.xy);
            let c = textureLoad(color, pos, 0);
            let id = textureLoad(ids, pos, 0).r;
            let uv = p.xy / vec2f(textureDimensions(depth));
            let visible = textureSampleCompareLevel(depth, shadow, uv, 0.375);
            return vec4f(c.r - c.g, f32(id) / 255., visible, 1.);
        }
    ",
        &MaterialBindings::new()
            .texture_view(0, &color)
            .texture_view(1, &ids)
            .texture_view(2, &depth)
            .comparison_sampler(3, &sampler),
    )?;

    let depth_attachment = |load| {
        Some(wgpu::RenderPassDepthStencilAttachment {
            view: &depth,
            depth_ops: Some(wgpu::Operations {
                load,
                store: StoreOp::Store,
            }),
            stencil_ops: None,
        })
    };
    let target = color_target(&composite, size);
    let output = target.create_view(&Default::default());
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            depth_stencil_attachment: depth_attachment(LoadOp::Clear(1.)),
            ..Default::default()
        });
        prepass.frame(camera).draw(
            &mut pass,
            size,
            &[occluder
                .instance()
                .transform(Mat4::from_translation(Vec3::Z))],
        )?;
    }
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[&color, &ids].map(|view| {
                Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: StoreOp::Store,
                    },
                })
            }),
            depth_stencil_attachment: depth_attachment(LoadOp::Load),
            ..Default::default()
        });
        scene
            .frame(camera)
            .draw(&mut pass, size, &[quad.instance().material(&write)])?;
    }
    {
        let mut pass = color_pass(
            &mut encoder,
            &output,
            LoadOp::Clear(wgpu::Color::TRANSPARENT),
        );
        composite
            .frame(camera)
            .draw(&mut pass, size, &[quad.instance().material(&read)])?;
    }
    queue.submit([encoder.finish()]);
    let image = solor::DisplayImage::from(GpuTextureSurface::new(&device, &queue, target)?);
    let pixels = image.readback()?.pixels();
    assert_eq!(pixels[16 * 32 + 16], [0, 0, 0, 255]);
    assert_eq!(pixels[2 * 32 + 2], [255, 117, 255, 255]);
    Ok(())
}

#[test]
#[ignore = "requires a GPU adapter"]
fn native_pipeline_combines_frame_instances_and_dynamic_material_groups() -> anyhow::Result<()> {
    use solor_3d::{InstanceData, Vertex};
    let (device, queue) = device()?;
    let view = Viewport::new(&device, &queue);
    let quad = Geometry::plane([1., 1.])?.upload(&view)?;
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: None,
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: true,
                min_binding_size: wgpu::BufferSize::new(16),
            },
            count: None,
        }],
    });
    let stride = device.limits().min_uniform_buffer_offset_alignment.max(16);
    let colors = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(stride) + 16,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    for (offset, value) in [(0, [1f32, 0., 0., 0.]), (stride, [0., 1., 0., 0.])] {
        queue.write_buffer(&colors, offset.into(), bytemuck::bytes_of(&value));
    }
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                buffer: &colors,
                offset: 0,
                size: wgpu::BufferSize::new(16),
            }),
        }],
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        bind_group_layouts: &[Some(view.camera_layout()), Some(&layout), Some(&layout)],
        ..Default::default()
    });
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl("
            @group(0) @binding(0) var<uniform> vp: mat4x4f;
            @group(1) @binding(0) var<uniform> a: vec4f;
            @group(2) @binding(0) var<uniform> b: vec4f;
            struct Out { @builtin(position) pos: vec4f, @location(0) color: vec4f }
            @vertex fn vs(@location(0) p: vec3f, @location(7) offset: vec4f, @location(10) params: vec4f) -> Out {
                return Out(vp * (vec4f(p, 0.) + offset), params);
            }
            @fragment fn fs(i: Out) -> @location(0) vec4f {
                return vec4f(a.r, b.g, i.color.z, 1.);
            }".into()),
    });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: None,
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: None,
            compilation_options: Default::default(),
            buffers: &[
                Some(Vertex::layout()),
                Some(InstanceData::layout()),
                Some(InstanceData::params_layout()),
            ],
        },
        primitive: Default::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: view.target().depth.unwrap(),
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: None,
            compilation_options: Default::default(),
            targets: &[Some(view.target().colors[0].into())],
        }),
        multiview_mask: None,
        cache: None,
    });
    let material = view
        .material_from_pipeline(&pipeline)
        .with_instance_params();
    let item = |x, a, b| -> anyhow::Result<_> {
        Ok(quad
            .instance()
            .transform(Mat4::from_translation(vec3(x, 0., 0.)))
            .params([0., 0., 1., 0.])
            .material(&material.with_bind_groups(&[(&group, &[a]), (&group, &[b])])?))
    };
    let camera = Camera::look_at([0., 0., 3.], Vec3::ZERO).orthographic(2., 0.1, 10.);
    let result = view.frame(camera).render(
        DeviceSize {
            width: 32,
            height: 16,
        },
        &[item(-1., 0, stride)?, item(1., stride, 0)?],
    )?;
    let pixels = result.readback()?.pixels();
    assert_eq!(pixels[8 * 32 + 8], [255; 4]);
    assert_eq!(pixels[8 * 32 + 16], [0; 4]);
    assert_eq!(pixels[8 * 32 + 24], [0, 0, 255, 255]);
    Ok(())
}
