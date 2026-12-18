use super::{InstanceData, Material, Mesh, Viewport};
use anyhow::{Context, Result, ensure};
use wgpu::{
    BufferSlice, BufferUsages,
    util::{DrawIndexedIndirectArgs, DrawIndirectArgs},
};

impl InstanceData {
    /// Optional per-instance parameter stream at vertex slot 2, location 10.
    pub fn params_layout() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: size_of::<[f32; 4]>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![10 => Float32x4],
        }
    }

    /// Vertex slot one, with the model columns at locations 4–7, tint at 8 and unlit at 9.
    pub fn layout() -> wgpu::VertexBufferLayout<'static> {
        const ATTRIBUTES: [wgpu::VertexAttribute; 6] = wgpu::vertex_attr_array![
            4 => Float32x4, 5 => Float32x4, 6 => Float32x4, 7 => Float32x4,
            8 => Unorm8x4, 9 => Uint32
        ];
        wgpu::VertexBufferLayout {
            array_stride: size_of::<Self>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &ATTRIBUTES,
        }
    }
}

/// One mesh and material with application-owned GPU instance data. The producer
/// controls visibility and must finish writing the buffers before the render pass.
#[derive(Clone, Copy)]
#[must_use]
pub struct GpuInstances<'a> {
    mesh: &'a Mesh,
    pub(super) material: Option<&'a Material>,
    data: BufferSlice<'a>,
    params: Option<BufferSlice<'a>>,
    indirect: Option<BufferSlice<'a>>,
}

impl Mesh {
    /// Draws one instance per packed [InstanceData] record in a same-device
    /// `VERTEX` slice. Pass the batch by reference to [Frame::draw](super::Frame::draw),
    /// or collect several with [Instances::gpu](super::Instances::gpu).
    pub fn instances<'a>(&'a self, data: BufferSlice<'a>) -> GpuInstances<'a> {
        GpuInstances {
            mesh: self,
            data,
            material: None,
            params: None,
            indirect: None,
        }
    }
}

impl<'a> GpuInstances<'a> {
    /// Uses this material for every instance in the batch.
    pub fn material(mut self, material: &'a Material) -> Self {
        self.material = Some(material);
        self
    }

    /// Supplies a parallel `VERTEX` slice of `vec4f` values for location 10.
    pub fn params(mut self, params: BufferSlice<'a>) -> Self {
        self.params = Some(params);
        self
    }

    /// Reads a [DrawIndexedIndirectArgs] for indexed meshes or [DrawIndirectArgs]
    /// otherwise, starting at this `INDIRECT` slice's offset. Keep draw ranges
    /// within the supplied buffers and first_instance zero unless enabled on the device.
    pub fn indirect(mut self, args: BufferSlice<'a>) -> Self {
        self.indirect = Some(args);
        self
    }

    fn count(&self) -> u64 {
        self.data.size() / size_of::<InstanceData>() as u64
    }

    pub(super) fn validate(&self, view: &Viewport) -> Result<()> {
        view.validate_batch(self.mesh, self.material)?;
        ensure!(
            self.data.buffer().usage().contains(BufferUsages::VERTEX)
                && self.data.offset().is_multiple_of(wgpu::VERTEX_ALIGNMENT)
                && self
                    .data
                    .size()
                    .is_multiple_of(size_of::<InstanceData>() as u64)
                && (1..=u64::from(u32::MAX)).contains(&self.count()),
            "expected an aligned VERTEX slice of packed InstanceData"
        );
        if self.material.is_some_and(|m| m.0.pipeline.params) {
            let params = self
                .params
                .context("material requires instance parameters at location 10")?;
            ensure!(
                params.buffer().usage().contains(BufferUsages::VERTEX)
                    && params.offset().is_multiple_of(wgpu::VERTEX_ALIGNMENT)
                    && params.size() >= self.count() * size_of::<[f32; 4]>() as u64,
                "expected a VERTEX slice with one vec4f per instance"
            );
        }
        if let Some(args) = self.indirect {
            let size = if self.mesh.0.indices.is_some() {
                size_of::<DrawIndexedIndirectArgs>()
            } else {
                size_of::<DrawIndirectArgs>()
            };
            ensure!(
                args.buffer().usage().contains(BufferUsages::INDIRECT)
                    && args.offset().is_multiple_of(4)
                    && args.size() >= size as u64,
                "expected a four-byte aligned INDIRECT slice with at least {size} bytes"
            );
        }
        Ok(())
    }

    pub(super) fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_vertex_buffer(1, self.data);
        if self.material.is_some_and(|m| m.0.pipeline.params) {
            pass.set_vertex_buffer(2, self.params.expect("validated instance parameters"));
        }
        if let Some(args) = self.indirect {
            self.mesh.bind(pass);
            if self.mesh.0.indices.is_some() {
                pass.draw_indexed_indirect(args.buffer(), args.offset());
            } else {
                pass.draw_indirect(args.buffer(), args.offset());
            }
        } else {
            self.mesh.draw(pass, 0..self.count() as u32);
        }
    }
}
