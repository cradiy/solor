use crate::{Camera, Mat4, Vec2, Vec3};
use anyhow::{Result, ensure};
use bytemuck::{Pod, Zeroable};
use solor::{Rgba, rgb, rgba};
use solor_render_gpu::GpuViewport;
use std::cell::{OnceCell, RefCell};
use wgpu::util::DeviceExt;

mod frame;

/// A mesh vertex. A zero normal selects flat shading in the built-in material.
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
#[repr(C)]
pub struct Vertex {
    /// Position in model space.
    pub position: Vec3,
    /// Model-space shading normal.
    pub normal: Vec3,
    /// Texture coordinates or application-defined vertex data.
    pub uv: Vec2,
    color: [u8; 4],
}

impl Vertex {
    /// White vertex at the specified position.
    pub fn new(position: impl Into<Vec3>) -> Self {
        Self {
            position: position.into(),
            normal: Vec3::ZERO,
            uv: Vec2::ZERO,
            color: [255; 4],
        }
    }

    /// Sets a straight sRGB vertex color.
    pub fn color(mut self, color: Rgba) -> Self {
        self.color = channels(color);
        self
    }

    /// Sets the texture coordinates.
    pub fn uv(mut self, uv: impl Into<Vec2>) -> Self {
        self.uv = uv.into();
        self
    }

    /// Sets a model-space normal for smooth shading.
    pub fn normal(mut self, normal: impl Into<Vec3>) -> Self {
        self.normal = normal.into();
        self
    }
}

fn channels(c: Rgba) -> [u8; 4] {
    [c.red, c.green, c.blue, c.alpha]
}

/// Immutable triangle geometry shared across frames and viewports on the same device.
pub struct Mesh {
    device: wgpu::Device,
    vertices: wgpu::Buffer,
    indices: Option<wgpu::Buffer>,
    count: u32,
}

impl Mesh {
    /// Borrows this geometry with identity transform and the default lit material.
    pub fn instance(&self) -> Instance<'_> {
        Instance {
            mesh: self,
            material: None,
            transform: Mat4::IDENTITY,
            tint: rgb(0xffffff),
        }
    }
}

/// A compiled pair of WGSL vertex and fragment stages.
pub struct Material {
    pipeline: wgpu::RenderPipeline,
    device: wgpu::Device,
    samples: u32,
}

/// One occurrence of a mesh in a frame. Consecutive instances of the same
/// mesh and material are drawn together, preserving submission order.
#[derive(Clone, Copy)]
pub struct Instance<'a> {
    mesh: &'a Mesh,
    material: Option<&'a Material>,
    transform: Mat4,
    tint: Rgba,
}

impl<'a> Instance<'a> {
    /// Sets the model-to-world matrix.
    pub fn transform(mut self, transform: Mat4) -> Self {
        self.transform = transform;
        self
    }

    /// Multiplies the vertex color by a straight sRGB tint.
    pub fn tint(mut self, tint: Rgba) -> Self {
        self.tint = tint;
        self
    }

    /// Uses a custom shader from [Viewport::material].
    pub fn material(mut self, material: &'a Material) -> Self {
        self.material = Some(material);
        self
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Uniforms {
    view_projection: Mat4,
    inverse: Mat4,
    eye_time: [f32; 4],
    light_ambient: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct InstanceData {
    model: Mat4,
    tint: [f32; 4],
}

struct Targets {
    viewport: GpuViewport,
    instances: Option<wgpu::Buffer>,
}

/// Persistent resources for a 3D view. Create once on the window's GPU.
///
/// ```no_run
/// # use solor_3d::{Camera, Vertex, Viewport};
/// # use solor::{div, px, rgb, Styled};
/// # fn panel(device: &wgpu::Device, queue: &wgpu::Queue) -> anyhow::Result<solor::Div> {
/// let view = Viewport::new(device, queue).with_msaa();
/// let mesh = view.mesh(&[
///     Vertex::new([-1., -1., 0.]),
///     Vertex::new([1., -1., 0.]),
///     Vertex::new([0., 1., 0.]),
/// ])?;
/// let camera = Camera::look_at([0., 0., 3.], [0., 0., 0.]);
/// Ok(div().w_full().h(px(240.)).paint(move |cx| {
///     view.frame(camera).paint(cx, &[mesh.instance().tint(rgb(0x34bbaf))])
/// }))
/// # }
/// ```
pub struct Viewport {
    device: wgpu::Device,
    queue: wgpu::Queue,
    targets: RefCell<Targets>,
    layout: wgpu::PipelineLayout,
    uniform: wgpu::Buffer,
    group: wgpu::BindGroup,
    default_material: OnceCell<Material>,
}

impl Viewport {
    /// Creates a single-sample viewport on a matching device and queue.
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let size = size_of::<Uniforms>() as u64;
        let bindings = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("3D frame"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(size),
                },
                count: None,
            }],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            bind_group_layouts: &[Some(&bindings)],
            ..Default::default()
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("3D camera"),
            size,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &bindings,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });
        Self {
            device: device.clone(),
            queue: queue.clone(),
            layout,
            uniform,
            group,
            targets: RefCell::new(Targets {
                viewport: GpuViewport::new(device, queue),
                instances: None,
            }),
            default_material: OnceCell::new(),
        }
    }

    /// Enables four samples per pixel. Configure before compiling materials.
    pub fn with_msaa(mut self) -> Self {
        self.targets.get_mut().viewport = GpuViewport::new(&self.device, &self.queue).with_msaa();
        self.default_material.take();
        self
    }

    /// Uploads a triangle list. Every three vertices form one triangle.
    pub fn mesh(&self, vertices: &[Vertex]) -> Result<Mesh> {
        self.upload(vertices, None)
    }

    /// Uploads a triangle list with reusable vertices and zero-based indices.
    pub fn indexed_mesh(&self, vertices: &[Vertex], indices: &[u32]) -> Result<Mesh> {
        self.upload(vertices, Some(indices))
    }

    fn upload(&self, vertices: &[Vertex], indices: Option<&[u32]>) -> Result<Mesh> {
        let count = u32::try_from(indices.map_or(vertices.len(), <[u32]>::len))?;
        ensure!(
            count > 0 && count.is_multiple_of(3),
            "expected complete triangles"
        );
        let limit = self.device.limits().max_buffer_size;
        ensure!(
            size_of_val(vertices) as u64 <= limit,
            "vertex buffer exceeds device limit"
        );
        if let Some(indices) = indices {
            ensure!(
                size_of_val(indices) as u64 <= limit,
                "index buffer exceeds device limit"
            );
            ensure!(
                indices.iter().all(|&i| (i as usize) < vertices.len()),
                "mesh index outside vertex buffer"
            );
        }
        let buffer = |contents, usage| {
            self.device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("3D mesh"),
                    contents,
                    usage,
                })
        };
        Ok(Mesh {
            device: self.device.clone(),
            vertices: buffer(bytemuck::cast_slice(vertices), wgpu::BufferUsages::VERTEX),
            indices: indices.map(|i| buffer(bytemuck::cast_slice(i), wgpu::BufferUsages::INDEX)),
            count,
        })
    }

    /// Compiles WGSL with one vertex and one fragment entry point. Locations 0–3
    /// are position, normal, UV and color. Locations 4–7 hold the model columns
    /// and 8 the tint. Group 0 binding 0 contains view-projection, its inverse,
    /// eye.xyz and time, then light.xyz and ambient. Output premultiplied RGBA.
    pub fn material(&self, source: &str) -> Result<Material> {
        let samples = self.targets.borrow().viewport.sample_count();
        let scope = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let module = self
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("3D material"),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            });
        let vertex = wgpu::VertexBufferLayout {
            array_stride: size_of::<Vertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![
                0 => Float32x3, 1 => Float32x3, 2 => Float32x2, 3 => Unorm8x4
            ],
        };
        let instance = wgpu::VertexBufferLayout {
            array_stride: size_of::<InstanceData>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![
                4 => Float32x4, 5 => Float32x4, 6 => Float32x4, 7 => Float32x4, 8 => Float32x4
            ],
        };
        let pipeline = self
            .device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("3D material"),
                layout: Some(&self.layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: None,
                    compilation_options: Default::default(),
                    buffers: &[Some(vertex), Some(instance)],
                },
                primitive: Default::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: GpuViewport::DEPTH_FORMAT,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState {
                    count: samples,
                    ..Default::default()
                },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: None,
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: GpuViewport::COLOR_FORMAT,
                        blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            });
        if let Some(error) = pollster::block_on(scope.pop()) {
            return Err(error.into());
        }
        Ok(Material {
            pipeline,
            device: self.device.clone(),
            samples,
        })
    }

    /// Begins a transparent frame with a directional light and ambient fill.
    pub fn frame(&self, camera: Camera) -> Frame<'_> {
        Frame {
            view: self,
            camera,
            clear: rgba(0),
            time: 0.,
            light: Vec3::new(-0.4, 0.7, 0.6),
            ambient: 0.25,
        }
    }
}

/// Settings for a single camera view.
#[must_use]
pub struct Frame<'a> {
    view: &'a Viewport,
    camera: Camera,
    clear: Rgba,
    time: f32,
    light: Vec3,
    ambient: f32,
}
