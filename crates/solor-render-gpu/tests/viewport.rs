//! Retained image lifetime across depth-tested GPU passes.
#![cfg(not(target_arch = "wasm32"))]
use anyhow::Result;
use solor::raster::DeviceSize;
use solor_render_gpu::GpuViewport;

#[test]
#[ignore = "requires a GPU adapter"]
fn near_geometry_occludes_later_draws_and_snapshots_survive_resize() -> Result<()> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(r#"
            @vertex fn vs(@builtin(vertex_index) i: u32, @builtin(instance_index) n: u32) -> @builtin(position) vec4f {
                let p = array(vec2f(-1,-1), vec2f(3,-1), vec2f(-1,3));
                return vec4f(p[i], 0.25 + f32(n) * 0.5, 1);
            }
            @fragment fn fs(@builtin(position) p: vec4f) -> @location(0) vec4f {
                return select(vec4f(1,0,0,1), vec4f(0,1,0,1), p.z < 0.5);
            }
        "#.into()),
    });
    for mut viewport in [
        GpuViewport::new(&device, &queue),
        GpuViewport::new(&device, &queue).with_msaa(),
    ] {
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: None,
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: None,
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: GpuViewport::DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: viewport.sample_count(),
                ..Default::default()
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: None,
                compilation_options: Default::default(),
                targets: &[Some(GpuViewport::COLOR_FORMAT.into())],
            }),
            multiview_mask: None,
            cache: None,
        });
        let size = DeviceSize {
            width: 7,
            height: 5,
        };
        let near = viewport.render(size, wgpu::Color::BLACK, |pass| {
            pass.set_pipeline(&pipeline);
            pass.draw(0..3, 0..2);
        })?;
        let far = viewport.render(size, wgpu::Color::BLACK, |pass| {
            pass.set_pipeline(&pipeline);
            pass.draw(0..3, 1..2);
        })?;
        for _ in 0..4 {
            viewport.render(size, wgpu::Color::WHITE, |_| {})?;
        }
        let resized = viewport.render(
            DeviceSize { width: 9, ..size },
            wgpu::Color::TRANSPARENT,
            |_| {},
        )?;
        assert_eq!(near.readback()?.pixels(), &[[0, 255, 0, 255]; 35]);
        assert_eq!(far.readback()?.pixels(), &[[255, 0, 0, 255]; 35]);
        assert_eq!(resized.readback()?.pixels(), &[[0, 0, 0, 0]; 45]);
    }
    Ok(())
}
