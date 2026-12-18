use crate::{Aabb, Camera, Geometry, Mat4, Vec3, Vertex};
use anyhow::{Result, ensure};
use bytemuck::{Pod, Zeroable};
use solor::{DisplayImage, Rgba, rgb, rgba};
use solor_render_gpu::{GpuViewport, ImageSampler};
use std::{
    cell::{OnceCell, RefCell},
    sync::Arc,
};
use wgpu::util::DeviceExt;

mod bindings;
mod frame;
mod instances;
use bindings::MaterialGroup;
pub use bindings::{MaterialBindings, Uniform};
pub use instances::{InstanceList, Instances};
pub use solor_render_gpu::ImageTexture as Texture;

impl Vertex {
    /// Sets a straight sRGB vertex color.
    pub fn color(mut self, color: Rgba) -> Self {
        self.color = channels(color);
        self
    }
}

impl Geometry {
    /// Uploads this geometry once. The GPU mesh has its own lifetime.
    pub fn upload(&self, viewport: &Viewport) -> Result<Mesh> {
        viewport.upload(self.vertices(), self.indices(), self.bounds())
    }
}

fn channels(c: Rgba) -> [u8; 4] {
    [c.red, c.green, c.blue, c.alpha]
}

/// Immutable triangle geometry shared across frames and viewports on the same device.
#[derive(Clone)]
pub struct Mesh(Arc<MeshData>);

struct MeshData {
    bounds: Aabb,
    device: wgpu::Device,
    vertices: wgpu::Buffer,
    indices: Option<wgpu::Buffer>,
    count: u32,
}

impl Mesh {
    /// Model-space bounds retained after the CPU geometry is dropped.
    pub fn bounds(&self) -> Aabb {
        self.0.bounds
    }

    /// Creates an instance with identity transform and the default lit material.
    pub fn instance(&self) -> Instance {
        Instance {
            mesh: self.clone(),
            material: None,
            transform: Mat4::IDENTITY,
            tint: rgb(0xffffff),
            unlit: false,
        }
    }
}

/// A reusable mesh shader and its bound resources.
#[derive(Clone)]
pub struct Material(Arc<MaterialData>);

#[derive(Clone)]
struct MaterialData {
    culling: CullingBounds,
    pipeline: wgpu::RenderPipeline,
    bindings: Option<MaterialGroup>,
    device: wgpu::Device,
    samples: u32,
}

#[derive(Clone, Copy)]
enum CullingBounds {
    Mesh,
    Custom(Aabb),
    AlwaysVisible,
}

impl Material {
    /// Supplies model-space bounds for frustum culling. Include the full
    /// displacement range of any vertex animation performed by the shader.
    pub fn with_bounds(mut self, bounds: Aabb) -> Self {
        Arc::make_mut(&mut self.0).culling = CullingBounds::Custom(bounds);
        self
    }
}

/// One occurrence of a mesh in a frame. Consecutive instances of the same
/// mesh and material are drawn together, preserving submission order.
pub struct Instance {
    /// Shared triangle geometry.
    pub mesh: Mesh,
    /// Shared material, or the viewport's default lit material.
    pub material: Option<Material>,
    /// Model-to-world matrix.
    pub transform: Mat4,
    /// Straight sRGB multiplier for the vertex color.
    pub tint: Rgba,
    /// Bypass lighting in the built-in material.
    pub unlit: bool,
}

impl Clone for Instance {
    fn clone(&self) -> Self {
        Self {
            mesh: self.mesh.clone(),
            material: self.material.clone(),
            ..*self
        }
    }

    #[inline]
    fn clone_from(&mut self, source: &Self) {
        // Bulk pose updates can reuse both resource handles.
        if self.same_batch(source) {
            self.transform = source.transform;
            self.tint = source.tint;
            self.unlit = source.unlit;
        } else {
            *self = source.clone();
        }
    }
}

impl Instance {
    #[inline]
    fn same_batch(&self, other: &Self) -> bool {
        let key = |material: &Material| Arc::as_ptr(&material.0);
        Arc::ptr_eq(&self.mesh.0, &other.mesh.0)
            && self.material.as_ref().map(key) == other.material.as_ref().map(key)
    }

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

    /// Preserves the tinted base color under any light, for screens and indicators.
    pub fn unlit(mut self) -> Self {
        self.unlit = true;
        self
    }

    /// Uses a [textured](Viewport::textured) or [custom](Viewport::material) material.
    pub fn material(mut self, material: &Material) -> Self {
        self.material = Some(material.clone());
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
    model: [[f32; 4]; 4],
    tint: [u8; 4],
    unlit: u32,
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
    bindings: wgpu::BindGroupLayout,
    textured_pipeline: OnceCell<(ImageSampler, wgpu::RenderPipeline)>,
    uniform: wgpu::Buffer,
    group: wgpu::BindGroup,
    visible: RefCell<Vec<usize>>,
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
            bindings,
            textured_pipeline: OnceCell::new(),
            uniform,
            group,
            targets: RefCell::new(Targets {
                viewport: GpuViewport::new(device, queue),
                instances: None,
            }),
            default_material: OnceCell::new(),
            visible: RefCell::default(),
        }
    }

    /// Enables four samples per pixel. Configure before compiling materials.
    pub fn with_msaa(mut self) -> Self {
        self.targets.get_mut().viewport = GpuViewport::new(&self.device, &self.queue).with_msaa();
        self.default_material.take();
        self.textured_pipeline.take();
        self
    }

    /// Uploads a triangle list. Every three vertices form one triangle.
    pub fn mesh(&self, vertices: &[Vertex]) -> Result<Mesh> {
        let bounds = crate::geometry::mesh_bounds(vertices, None)?;
        self.upload(vertices, None, bounds)
    }

    /// Uploads a triangle list with reusable vertices and zero-based indices.
    pub fn indexed_mesh(&self, vertices: &[Vertex], indices: &[u32]) -> Result<Mesh> {
        let bounds = crate::geometry::mesh_bounds(vertices, Some(indices))?;
        self.upload(vertices, Some(indices), bounds)
    }

    fn upload(&self, vertices: &[Vertex], indices: Option<&[u32]>, bounds: Aabb) -> Result<Mesh> {
        let count = u32::try_from(indices.map_or(vertices.len(), <[u32]>::len))?;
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
        }
        let buffer = |contents, usage| {
            self.device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("3D mesh"),
                    contents,
                    usage,
                })
        };
        Ok(Mesh(Arc::new(MeshData {
            bounds,
            device: self.device.clone(),
            vertices: buffer(bytemuck::cast_slice(vertices), wgpu::BufferUsages::VERTEX),
            indices: indices.map(|i| buffer(bytemuck::cast_slice(i), wgpu::BufferUsages::INDEX)),
            count,
        })))
    }

    /// Uses a bitmap or same-device GPU image as the lit base color. UV (0, 0)
    /// is the top left. Sampling is linear and clamps at the edges. Reuse the
    /// material across frames to share the upload or retain the GPU snapshot.
    pub fn textured(&self, image: impl Into<DisplayImage>) -> Result<Material> {
        let (sampler, pipeline) = match self.textured_pipeline.get() {
            Some(pair) => pair,
            None => {
                let sampler = ImageSampler::new(&self.device, &self.queue, Default::default());
                let pipeline = self.compile(
                    include_str!("lit.wgsl"),
                    Some("fs_textured"),
                    &[Some(&self.bindings), Some(sampler.layout())],
                )?;
                self.textured_pipeline.get_or_init(|| (sampler, pipeline))
            }
        };
        let texture = sampler.prepare(image)?;
        Ok(Material(Arc::new(MaterialData {
            culling: CullingBounds::Mesh,
            pipeline: pipeline.clone(),
            bindings: Some(MaterialGroup::Base(texture)),
            device: self.device.clone(),
            samples: self.targets.borrow().viewport.sample_count(),
        })))
    }

    /// Compiles WGSL with one vertex and one fragment entry point. Locations 0–3
    /// are position, normal, UV and color. Locations 4–7 hold the model columns,
    /// 8 the tint and 9 the unlit flag (0u or 1u). Group 0 binding 0 contains
    /// view-projection, its inverse, eye.xyz and time, then light.xyz and ambient.
    /// Output premultiplied RGBA.
    pub fn material(&self, source: &str) -> Result<Material> {
        self.untextured(source, None)
    }

    fn untextured(&self, source: &str, fragment: Option<&str>) -> Result<Material> {
        Ok(Material(Arc::new(MaterialData {
            culling: CullingBounds::AlwaysVisible,
            pipeline: self.compile(source, fragment, &[Some(&self.bindings)])?,
            bindings: None,
            device: self.device.clone(),
            samples: self.targets.borrow().viewport.sample_count(),
        })))
    }

    fn compile(
        &self,
        source: &str,
        fragment: Option<&str>,
        bind_group_layouts: &[Option<&wgpu::BindGroupLayout>],
    ) -> Result<wgpu::RenderPipeline> {
        let samples = self.targets.borrow().viewport.sample_count();
        let scope = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let layout = self
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                bind_group_layouts,
                ..Default::default()
            });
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
                4 => Float32x4, 5 => Float32x4, 6 => Float32x4, 7 => Float32x4,
                8 => Unorm8x4, 9 => Uint32
            ],
        };
        let pipeline = self
            .device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("3D material"),
                layout: Some(&layout),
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
                    entry_point: fragment,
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
        Ok(pipeline)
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
            culling: false,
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
    culling: bool,
}
