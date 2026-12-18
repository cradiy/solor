use crate::{Aabb, Camera, Geometry, Mat4, Vec3, Vertex};
use anyhow::{Result, ensure};
use bytemuck::{Pod, Zeroable};
use solor::{Rgba, rgb, rgba};
use solor_render_gpu::{GpuViewport, ImageSampler};
use std::{
    cell::{OnceCell, RefCell},
    sync::Arc,
};
use wgpu::util::DeviceExt;

mod bindings;
mod frame;
mod instances;
mod material;
use bindings::MaterialGroup;
pub use bindings::{MaterialBindings, Uniform};
pub use instances::{InstanceList, Instances};
pub use material::{Blend, Cull, Depth, MaterialBuilder};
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
            params: [0.; 4],
        }
    }
}

/// A reusable mesh shader and its bound resources.
#[derive(Clone)]
pub struct Material(Arc<MaterialData>);

#[derive(Clone)]
struct MaterialData {
    culling: CullingBounds,
    pipeline: material::Pipeline,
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
    /// Custom vertex input at WGSL location 10, initially all zeros.
    pub params: [f32; 4],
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
            self.params = source.params;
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

    /// Sets the four floats read by a custom vertex shader at `@location(10)`.
    /// Different values can share a single instanced draw.
    pub fn params(mut self, params: [f32; 4]) -> Self {
        self.params = params;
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
    instances: Option<instances::Buffers>,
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
    sampler: OnceCell<ImageSampler>,
    pipelines: RefCell<material::Pipelines>,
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
            sampler: OnceCell::new(),
            pipelines: RefCell::default(),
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
        self.pipelines.get_mut().clear();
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
