use super::{Mesh, VertexMode, Viewport};
use crate::{Aabb, Geometry, Mat4, Vec3};
use anyhow::{Result, ensure};
use bytemuck::{Pod, Zeroable};
use wgpu::{BufferUsages, util::DeviceExt};

/// Up to four joint influences for one vertex, in mesh vertex order.
#[derive(Clone, Copy, Debug)]
pub struct SkinWeights {
    /// Indices into the pose matrix slice. Zero-weight slots are ignored.
    pub joints: [u16; 4],
    /// Nonnegative contributions, normalized at upload. At least one must be positive.
    pub weights: [f32; 4],
}

impl SkinWeights {
    /// Attaches a vertex to a single joint.
    pub fn rigid(joint: u16) -> Self {
        Self {
            joints: [joint, 0, 0, 0],
            weights: [1., 0., 0., 0.],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct BindVertex {
    position: Vec3,
    joints01: u32,
    normal: Vec3,
    joints23: u32,
    weights: [f32; 4],
}

/// A shared GPU mesh driven by one pose. Separate poses require separate meshes.
pub struct SkinnedMesh {
    mesh: Mesh,
    queue: wgpu::Queue,
    pipeline: wgpu::ComputePipeline,
    group: wgpu::BindGroup,
    matrices: wgpu::Buffer,
    joint_bounds: Vec<Aabb>,
    groups: [u32; 2],
}

impl Geometry {
    /// Uploads a bind pose with one set of influences per vertex. The initial
    /// [pose](SkinnedMesh::set_pose) fixes the joint count. The CPU geometry stays
    /// in bind space, including for ray casts.
    pub fn upload_skinned(
        &self,
        view: &Viewport,
        influences: &[SkinWeights],
        pose: &[Mat4],
    ) -> Result<SkinnedMesh> {
        ensure!(
            influences.len() == self.vertices().len(),
            "expected one set of skin weights per vertex"
        );
        ensure!(
            !pose.is_empty() && pose.len() <= usize::from(u16::MAX) + 1,
            "invalid skin joint count"
        );
        let device = &view.device;
        let limits = device.limits();
        let limit = limits
            .max_buffer_size
            .min(limits.max_storage_buffer_binding_size);
        let count = u32::try_from(influences.len())?;
        let size = u64::from(count) * size_of::<BindVertex>() as u64;
        ensure!(
            size <= limit && size_of_val(pose) as u64 <= limit,
            "skin exceeds storage buffer limit"
        );
        let max = limits.max_compute_workgroups_per_dimension;
        ensure!(
            max > 0
                && limits.max_compute_workgroup_size_x >= 64
                && limits.max_compute_invocations_per_workgroup >= 64
                && limits.max_storage_buffers_per_shader_stage >= 3,
            "device lacks compute skinning support"
        );
        let groups = count.div_ceil(64);
        let x = groups.min(max);
        let y = groups.div_ceil(x);
        ensure!(y <= max, "skin exceeds compute dispatch limit");

        let bind = self.bind_vertices(device, influences, pose.len(), size)?;
        let joint_bounds = self.joint_bounds(influences, pose.len());
        let bounds = pose_bounds(&joint_bounds, pose)?;
        let mesh = view.upload(self.vertices(), self.indices(), bounds, VertexMode::Skinned)?;
        let matrices = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("3D skin matrices"),
            size: size_of_val(pose) as u64,
            usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let pipeline = view.skinning.get_or_init(|| {
            let module = device.create_shader_module(wgpu::include_wgsl!("skin.wgsl"));
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("3D linear blend skinning"),
                layout: None,
                module: &module,
                entry_point: Some("skin"),
                compilation_options: Default::default(),
                cache: None,
            })
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("3D skin"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[(0, &bind), (1, &matrices), (2, &mesh.0.vertices)].map(
                |(binding, buffer)| wgpu::BindGroupEntry {
                    binding,
                    resource: buffer.as_entire_binding(),
                },
            ),
        });
        let skin = SkinnedMesh {
            mesh,
            queue: view.queue.clone(),
            pipeline: pipeline.clone(),
            group,
            matrices,
            joint_bounds,
            groups: [x, y],
        };
        skin.submit_pose(pose);
        Ok(skin)
    }

    fn bind_vertices(
        &self,
        device: &wgpu::Device,
        influences: &[SkinWeights],
        joint_count: usize,
        size: u64,
    ) -> Result<wgpu::Buffer> {
        let bind = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("3D bind pose"),
            size,
            usage: BufferUsages::STORAGE,
            mapped_at_creation: true,
        });
        {
            let mut mapped = bind.slice(..).get_mapped_range_mut()?;
            let stride = size_of::<BindVertex>();
            for (i, (vertex, influence)) in self.vertices().iter().zip(influences).enumerate() {
                let SkinWeights {
                    mut joints,
                    weights,
                } = *influence;
                let sum = weights.iter().sum::<f32>();
                ensure!(
                    sum.is_finite() && sum > 0. && weights.iter().all(|&w| w >= 0.),
                    "invalid skin weights at vertex {i}"
                );
                for (joint, weight) in joints.iter_mut().zip(weights) {
                    if weight == 0. {
                        *joint = 0;
                    } else {
                        ensure!(
                            usize::from(*joint) < joint_count,
                            "joint {joint} outside pose at vertex {i}"
                        );
                    }
                }
                let [a, b, c, d] = joints.map(u32::from);
                let packed = BindVertex {
                    position: vertex.position,
                    joints01: a | b << 16,
                    normal: vertex.normal,
                    joints23: c | d << 16,
                    weights: weights.map(|w| w / sum),
                };
                mapped
                    .slice(i * stride..(i + 1) * stride)
                    .copy_from_slice(bytemuck::bytes_of(&packed));
            }
        }
        bind.unmap();
        Ok(bind)
    }

    fn joint_bounds(&self, influences: &[SkinWeights], count: usize) -> Vec<Aabb> {
        let mut bounds = vec![Aabb::EMPTY; count];
        let mut include = |i: usize| {
            let influence = influences[i];
            for (joint, weight) in influence.joints.into_iter().zip(influence.weights) {
                if weight > 0. {
                    bounds[usize::from(joint)].include(self.vertices()[i].position);
                }
            }
        };
        if let Some(indices) = self.indices() {
            for &index in indices {
                include(index as usize);
            }
        } else {
            (0..influences.len()).for_each(include);
        }
        bounds
    }
}

// Each blended position lies inside the union's AABB because weights are normalized and nonnegative.
fn pose_bounds(joints: &[Aabb], pose: &[Mat4]) -> Result<Aabb> {
    ensure!(
        pose.len() == joints.len(),
        "expected {} skin matrices",
        joints.len()
    );
    let mut bounds = Aabb::EMPTY;
    for (i, (&joint, &matrix)) in joints.iter().zip(pose).enumerate() {
        ensure!(
            matrix.is_finite() && matrix.row(3) == glam::Vec4::W,
            "invalid affine skin matrix at joint {i}"
        );
        if joint != Aabb::EMPTY {
            let b = joint.transformed(matrix);
            bounds.include(b.min);
            bounds.include(b.max);
        }
    }
    Ok(bounds)
}

impl SkinnedMesh {
    /// Render handle shared by all instances of this pose.
    pub fn mesh(&self) -> &Mesh {
        &self.mesh
    }

    /// Updates positions and normals on the GPU. Each matrix maps model-space
    /// bind positions to posed model space, typically joint transform times inverse bind.
    /// Supply the same number of finite affine matrices as at upload.
    pub fn set_pose(&mut self, pose: &[Mat4]) -> Result<()> {
        let bounds = pose_bounds(&self.joint_bounds, pose)?;
        self.submit_pose(pose);
        self.mesh.set_bounds(bounds);
        Ok(())
    }

    /// Records a snapshot of the matrices and the skinning dispatch in order.
    /// Draw the mesh after this call. Bounds change at record time, so submit
    /// encoders in order or set a fresh pose if a recording is discarded.
    pub fn encode_pose(&mut self, encoder: &mut wgpu::CommandEncoder, pose: &[Mat4]) -> Result<()> {
        let bounds = pose_bounds(&self.joint_bounds, pose)?;
        // Queue writes would all run before the first dispatch in this submission.
        let snapshot = self
            .mesh
            .0
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("3D pose snapshot"),
                contents: bytemuck::cast_slice(pose),
                usage: BufferUsages::COPY_SRC,
            });
        encoder.copy_buffer_to_buffer(&snapshot, 0, &self.matrices, 0, self.matrices.size());
        self.dispatch(&mut encoder.begin_compute_pass(&Default::default()));
        self.mesh.set_bounds(bounds);
        Ok(())
    }

    /// Shared storage for application-generated poses, laid out as one WGSL
    /// `mat4x4f` per joint. After writing, call [Self::dispatch_skinning].
    pub fn pose_buffer(&self) -> &wgpu::Buffer {
        &self.matrices
    }

    /// Skins the mesh using the current [pose buffer](Self::pose_buffer) in an
    /// open compute pass. Supply conservative model-space bounds for culling.
    /// Bounds update immediately, as in [Self::encode_pose].
    pub fn dispatch_skinning(
        &mut self,
        pass: &mut wgpu::ComputePass<'_>,
        bounds: Aabb,
    ) -> Result<()> {
        ensure!(
            bounds.min.is_finite() && bounds.max.is_finite() && bounds.min.cmple(bounds.max).all(),
            "invalid skinned mesh bounds"
        );
        self.dispatch(pass);
        self.mesh.set_bounds(bounds);
        Ok(())
    }

    fn dispatch(&self, pass: &mut wgpu::ComputePass<'_>) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.group, &[]);
        pass.dispatch_workgroups(self.groups[0], self.groups[1], 1);
    }

    fn submit_pose(&self, pose: &[Mat4]) {
        self.queue
            .write_buffer(&self.matrices, 0, bytemuck::cast_slice(pose));
        let mut encoder = self
            .mesh
            .0
            .device
            .create_command_encoder(&Default::default());
        self.dispatch(&mut encoder.begin_compute_pass(&Default::default()));
        self.queue.submit([encoder.finish()]);
    }
}
