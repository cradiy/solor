use crate::{Aabb, Camera, CameraMatrices, Geometry, Mat4, Vec3, Vertex};
use anyhow::{Context, Result, ensure};
use bytemuck::{Pod, Zeroable};
use solor::{Rgba, rgb, rgba};
use solor_render_gpu::{GpuViewport, ImageSampler};
use std::{
    cell::{OnceCell, RefCell},
    ops::{Bound, Range, RangeBounds},
    sync::{Arc, Mutex},
};
use wgpu::util::DeviceExt;

mod bindings;
mod frame;
mod gpu_instances;
mod instances;
mod material;
mod skin;
use bindings::MaterialGroup;
pub use bindings::{MaterialBindings, Uniform};
pub use gpu_instances::GpuInstances;
pub use instances::{InstanceList, Instances};
pub use material::{Blend, Cull, Depth, MaterialBuilder};
pub use skin::{SkinWeights, SkinnedMesh};
pub use solor_render_gpu::ImageTexture as Texture;

impl Vertex {
    /// Vertex slot zero for [Mesh::draw]. Locations 0–3 hold position, normal,
    /// UV and normalized vertex color.
    pub fn layout() -> wgpu::VertexBufferLayout<'static> {
        const ATTRIBUTES: [wgpu::VertexAttribute; 4] = wgpu::vertex_attr_array![
            0 => Float32x3, 1 => Float32x3, 2 => Float32x2, 3 => Unorm8x4
        ];
        wgpu::VertexBufferLayout {
            array_stride: size_of::<Vertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &ATTRIBUTES,
        }
    }

    /// Sets a straight sRGB vertex color.
    pub fn color(mut self, color: Rgba) -> Self {
        self.color = channels(color);
        self
    }
}

impl Geometry {
    /// Uploads this geometry once. The GPU mesh has its own lifetime.
    pub fn upload(&self, viewport: &Viewport) -> Result<Mesh> {
        viewport.upload(
            self.vertices(),
            self.indices(),
            self.bounds(),
            VertexMode::Static,
        )
    }

    /// Retains the CPU geometry for vertex edits and picking. All instances
    /// created from this mesh share the same GPU buffers.
    pub fn into_dynamic(self, viewport: &Viewport) -> Result<DynamicMesh> {
        let mesh = viewport.upload(
            self.vertices(),
            self.indices(),
            self.bounds(),
            VertexMode::Dynamic,
        )?;
        Ok(DynamicMesh {
            mesh,
            queue: viewport.queue.clone(),
            vertices: crate::geometry::Deformation::new(self),
        })
    }
}

fn checked_range(range: impl RangeBounds<usize>, len: usize) -> Result<Range<usize>> {
    let next = |i: &usize| i.checked_add(1).context("range overflow");
    let start = match range.start_bound() {
        Bound::Included(&i) => i,
        Bound::Excluded(i) => next(i)?,
        Bound::Unbounded => 0,
    };
    let end = match range.end_bound() {
        Bound::Included(i) => next(i)?,
        Bound::Excluded(&i) => i,
        Bound::Unbounded => len,
    };
    ensure!(
        start <= end && end <= len,
        "invalid range {start}..{end} for length {len}"
    );
    Ok(start..end)
}

/// The sole editor of a mesh with fixed triangle topology.
pub struct DynamicMesh {
    mesh: Mesh,
    queue: wgpu::Queue,
    vertices: crate::geometry::Deformation,
}

impl DynamicMesh {
    /// Shared render handle. Instances retain the last upload after the editor is dropped.
    pub fn mesh(&self) -> &Mesh {
        &self.mesh
    }

    /// Current CPU vertices, indices and picking data.
    pub fn geometry(&self) -> &Geometry {
        &self.vertices.geometry
    }

    /// Edits a contiguous range in place before the next render. The callback
    /// receives the absolute vertex index. Normals are controlled by the caller.
    pub fn update_vertices(
        &mut self,
        range: impl RangeBounds<usize>,
        update: impl FnMut(usize, &mut Vertex),
    ) -> Result<()> {
        let range = checked_range(range, self.geometry().vertices().len())?;
        if range.is_empty() {
            return Ok(());
        }
        let before = self.geometry().bounds();
        self.vertices.update(range.clone(), update);
        let after = self.geometry().bounds();
        if before != after {
            self.mesh.set_bounds(after);
        }
        self.queue.write_buffer(
            &self.mesh.0.vertices.buffer,
            (range.start * size_of::<Vertex>()) as u64,
            bytemuck::cast_slice(&self.geometry().vertices()[range]),
        );
        Ok(())
    }
}

fn channels(c: Rgba) -> [u8; 4] {
    [c.red, c.green, c.blue, c.alpha]
}

/// Triangle geometry shared across frames and viewports on the same device.
#[derive(Clone)]
pub struct Mesh(Arc<MeshData>);

enum VertexMode {
    Static,
    Dynamic,
    Skinned,
}

enum MeshBounds {
    Static(Aabb),
    Dynamic(Mutex<Aabb>),
}

struct MeshData {
    bounds: MeshBounds,
    device: wgpu::Device,
    vertices: BufferRegion,
    indices: Option<(BufferRegion, wgpu::IndexFormat)>,
    count: u32,
}

struct BufferRegion {
    buffer: wgpu::Buffer,
    bytes: Range<u64>,
}

impl BufferRegion {
    fn whole(buffer: wgpu::Buffer) -> Self {
        Self {
            bytes: 0..buffer.size(),
            buffer,
        }
    }

    fn retain(slice: wgpu::BufferSlice<'_>) -> Self {
        Self {
            buffer: slice.buffer().clone(),
            bytes: slice.offset()..slice.offset() + slice.size(),
        }
    }

    fn slice(&self) -> wgpu::BufferSlice<'_> {
        self.buffer.slice(self.bytes.clone())
    }
}

impl Mesh {
    fn set_bounds(&self, updated: Aabb) {
        if let MeshBounds::Dynamic(bounds) = &self.0.bounds {
            *bounds.lock().unwrap_or_else(|e| e.into_inner()) = updated;
        }
    }

    /// Conservative model-space bounds of the rendered triangles.
    pub fn bounds(&self) -> Aabb {
        match &self.0.bounds {
            MeshBounds::Static(bounds) => *bounds,
            MeshBounds::Dynamic(bounds) => *bounds.lock().unwrap_or_else(|e| e.into_inner()),
        }
    }

    /// Packed [vertex data](Vertex::layout) for this mesh, including its byte offset.
    pub fn vertex_buffer(&self) -> wgpu::BufferSlice<'_> {
        self.0.vertices.slice()
    }

    /// Index data relative to the start of [Self::vertex_buffer].
    pub fn index_buffer(&self) -> Option<(wgpu::BufferSlice<'_>, wgpu::IndexFormat)> {
        self.0
            .indices
            .as_ref()
            .map(|(region, format)| (region.slice(), *format))
    }

    /// Binds vertex slot zero and the optional index buffer for custom or indirect draws.
    pub fn bind(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_vertex_buffer(0, self.vertex_buffer());
        if let Some((index, format)) = self.index_buffer() {
            pass.set_index_buffer(index, format);
        }
    }

    /// Draws the current geometry using the application's pipeline and bindings.
    /// The caller supplies any per-instance buffers and the instance range.
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, instances: Range<u32>) {
        self.bind(pass);
        if self.0.indices.is_some() {
            pass.draw_indexed(0..self.0.count, 0, instances);
        } else {
            pass.draw(0..self.0.count, instances);
        }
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
    target: Arc<Target>,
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

/// Packed instance input for [Mesh::instances]. For a WGSL storage array,
/// use `array<f32, 16>`, a packed RGBA word and a u32 flag (72 bytes total).
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct InstanceData {
    /// Model-to-world matrix in column-major order.
    pub model: [[f32; 4]; 4],
    /// Straight sRGB tint, in RGBA byte order.
    pub tint: [u8; 4],
    /// Set to one to bypass lighting in the built-in shader.
    pub unlit: u32,
}

struct Targets {
    viewport: GpuViewport,
    instances: Option<instances::Buffers>,
}

/// Pipeline attachment formats for an application-owned [render pass](Frame::draw).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TargetFormat {
    /// Color formats in WGSL location order. Leave empty for a depth-only pass.
    pub colors: Vec<wgpu::TextureFormat>,
    /// Depth attachment format, or `None` for a pass without depth testing.
    pub depth: Option<wgpu::TextureFormat>,
    /// Sample count of the attachments before resolving.
    pub samples: u32,
}

impl Default for TargetFormat {
    fn default() -> Self {
        Self {
            colors: vec![GpuViewport::COLOR_FORMAT],
            depth: Some(GpuViewport::DEPTH_FORMAT),
            samples: 1,
        }
    }
}

#[derive(Clone, Default, PartialEq, Eq)]
struct Target {
    format: TargetFormat,
    reverse_z: bool,
}

impl Target {
    fn supports_image(&self) -> bool {
        self.format.colors == [GpuViewport::COLOR_FORMAT]
            && self.format.depth
                == Some(if self.reverse_z {
                    GpuViewport::REVERSE_DEPTH_FORMAT
                } else {
                    GpuViewport::DEPTH_FORMAT
                })
            && matches!(self.format.samples, 1 | 4)
    }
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
    target: Arc<Target>,
    targets: RefCell<Targets>,
    bindings: wgpu::BindGroupLayout,
    sampler: OnceCell<ImageSampler>,
    pipelines: RefCell<material::Pipelines>,
    skinning: OnceCell<wgpu::ComputePipeline>,
    uniform: wgpu::Buffer,
    group: wgpu::BindGroup,
    pass_camera: RefCell<Option<(Uniforms, wgpu::BindGroup)>>,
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
        let group = Self::camera_group(device, &bindings, &uniform);
        Self {
            device: device.clone(),
            queue: queue.clone(),
            bindings,
            sampler: OnceCell::new(),
            pipelines: RefCell::default(),
            skinning: OnceCell::new(),
            uniform,
            group,
            target: Arc::default(),
            targets: RefCell::new(Targets {
                viewport: GpuViewport::new(device, queue),
                instances: None,
            }),
            default_material: OnceCell::new(),
            pass_camera: RefCell::default(),
            visible: RefCell::default(),
        }
    }

    fn camera_group(
        device: &wgpu::Device,
        bindings: &wgpu::BindGroupLayout,
        uniform: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: bindings,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        })
    }

    /// Shared device for creating compatible application resources and encoders.
    pub fn device(&self) -> &wgpu::Device {
        &self.device
    }

    /// Queue used for uploads and built-in frame submission.
    pub fn queue(&self) -> &wgpu::Queue {
        &self.queue
    }

    /// Attachment requirements of materials compiled on this viewport.
    pub fn target(&self) -> &TargetFormat {
        &self.target.format
    }

    /// Enables four samples per pixel. Configure before compiling materials.
    pub fn with_msaa(mut self) -> Self {
        Arc::make_mut(&mut self.target).format.samples = 4;
        self.reset_target()
    }

    /// Reverses built-in camera depth and uses greater-equal depth tests.
    /// The default depth target becomes 32-bit float, cleared to zero.
    /// When using [Self::frame_with_matrices], supply a reversed projection.
    pub fn with_reverse_z(mut self) -> Self {
        let target = Arc::make_mut(&mut self.target);
        target.reverse_z = true;
        if target.format.depth == Some(GpuViewport::DEPTH_FORMAT) {
            target.format.depth = Some(GpuViewport::REVERSE_DEPTH_FORMAT);
        }
        self.reset_target()
    }

    /// Initial depth for an application-owned [Frame::draw] pass.
    pub fn depth_clear(&self) -> f32 {
        if self.target.reverse_z { 0. } else { 1. }
    }

    /// Configures materials for [Frame::draw]. Use the default formats with
    /// one or four samples for [Frame::render] and [Frame::paint].
    pub fn with_target(mut self, target: TargetFormat) -> Self {
        Arc::make_mut(&mut self.target).format = target;
        self.reset_target()
    }

    fn reset_target(mut self) -> Self {
        let viewport = GpuViewport::new(&self.device, &self.queue);
        let viewport = if self.target.reverse_z {
            viewport.with_reverse_z()
        } else {
            viewport
        };
        self.targets.get_mut().viewport = if self.target.format.samples == 4 {
            viewport.with_msaa()
        } else {
            viewport
        };
        self.default_material.take();
        self.pipelines.get_mut().clear();
        self
    }

    /// Uploads a triangle list. Every three vertices form one triangle.
    pub fn mesh(&self, vertices: &[Vertex]) -> Result<Mesh> {
        let bounds = crate::geometry::mesh_bounds(vertices, None)?;
        self.upload(vertices, None, bounds, VertexMode::Static)
    }

    /// Uploads a triangle list with reusable vertices and zero-based indices.
    pub fn indexed_mesh(&self, vertices: &[Vertex], indices: &[u32]) -> Result<Mesh> {
        let bounds = crate::geometry::mesh_bounds(vertices, Some(indices))?;
        self.upload(vertices, Some(indices), bounds, VertexMode::Static)
    }

    /// Shares same-device GPU buffer ranges without copying or reading back their contents.
    /// Supply packed [vertices](Vertex::layout) and optional zero-based indices relative
    /// to that slice. Pass the exact triangle data ranges, excluding allocation padding.
    ///
    /// The producer must keep indices in range and all generated positions inside
    /// the model-space `bounds` used for culling. Record GPU writes before drawing.
    pub fn mesh_from_buffers(
        &self,
        vertices: wgpu::BufferSlice<'_>,
        indices: Option<(wgpu::BufferSlice<'_>, wgpu::IndexFormat)>,
        bounds: Aabb,
    ) -> Result<Mesh> {
        ensure!(bounds.is_valid(), "invalid mesh bounds");
        let stride = size_of::<Vertex>() as u64;
        ensure!(
            vertices
                .buffer()
                .usage()
                .contains(wgpu::BufferUsages::VERTEX)
                && vertices.offset().is_multiple_of(wgpu::VERTEX_ALIGNMENT)
                && vertices.size() > 0
                && vertices.size().is_multiple_of(stride),
            "expected an aligned VERTEX slice of packed 3D vertices"
        );
        let count = if let Some((slice, format)) = indices {
            let width = u64::from(format.byte_size());
            ensure!(
                slice.buffer().usage().contains(wgpu::BufferUsages::INDEX)
                    && slice.offset().is_multiple_of(width)
                    && slice.size().is_multiple_of(width),
                "expected an aligned INDEX slice of {format:?} indices"
            );
            slice.size() / width
        } else {
            vertices.size() / stride
        };
        ensure!(
            count > 0 && count.is_multiple_of(3),
            "expected complete triangles"
        );
        Ok(self.make_mesh(
            BufferRegion::retain(vertices),
            indices.map(|(slice, format)| (BufferRegion::retain(slice), format)),
            MeshBounds::Static(bounds),
            u32::try_from(count)?,
        ))
    }

    fn make_mesh(
        &self,
        vertices: BufferRegion,
        indices: Option<(BufferRegion, wgpu::IndexFormat)>,
        bounds: MeshBounds,
        count: u32,
    ) -> Mesh {
        Mesh(Arc::new(MeshData {
            bounds,
            device: self.device.clone(),
            vertices,
            indices,
            count,
        }))
    }

    fn upload(
        &self,
        vertices: &[Vertex],
        indices: Option<&[u32]>,
        bounds: Aabb,
        mode: VertexMode,
    ) -> Result<Mesh> {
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
        let usage = wgpu::BufferUsages::VERTEX
            | match mode {
                VertexMode::Static => wgpu::BufferUsages::empty(),
                VertexMode::Dynamic => wgpu::BufferUsages::COPY_DST,
                VertexMode::Skinned => wgpu::BufferUsages::STORAGE,
            };
        let bounds = match mode {
            VertexMode::Static => MeshBounds::Static(bounds),
            _ => MeshBounds::Dynamic(Mutex::new(bounds)),
        };
        let vertices = buffer(bytemuck::cast_slice(vertices), usage);
        let indices = indices.map(|i| buffer(bytemuck::cast_slice(i), wgpu::BufferUsages::INDEX));
        Ok(self.make_mesh(
            BufferRegion::whole(vertices),
            indices.map(|i| (BufferRegion::whole(i), wgpu::IndexFormat::Uint32)),
            bounds,
            count,
        ))
    }

    /// Begins a transparent frame with a directional light and ambient fill.
    pub fn frame(&self, camera: Camera) -> Frame<'_> {
        self.begin_frame(FrameCamera::Lens(camera))
    }

    /// Uses the supplied projection as-is, including its aspect ratio.
    pub fn frame_with_matrices<'a>(&'a self, camera: &'a CameraMatrices) -> Frame<'a> {
        self.begin_frame(FrameCamera::Fixed(camera))
    }

    fn begin_frame<'a>(&'a self, camera: FrameCamera<'a>) -> Frame<'a> {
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

enum FrameCamera<'a> {
    Lens(Camera),
    Fixed(&'a CameraMatrices),
}

/// Settings for a single camera view.
#[must_use]
pub struct Frame<'a> {
    view: &'a Viewport,
    camera: FrameCamera<'a>,
    clear: Rgba,
    time: f32,
    light: Vec3,
    ambient: f32,
    culling: bool,
}
