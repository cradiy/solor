use super::{CullingBounds, Frame, Instance, InstanceData, Targets, Uniforms, Viewport, channels};
use crate::{Frustum, Vec3};
use anyhow::{Context, Result, ensure};
use solor::{DisplayImage, PaintContext, Rgba, raster::DeviceSize, style::ObjectFit};

impl Instance<'_> {
    fn visible(&self, frustum: &Frustum) -> bool {
        let bounds = match self.material.map(|m| m.culling) {
            None | Some(CullingBounds::Mesh) => self.mesh.bounds,
            Some(CullingBounds::Custom(bounds)) => bounds,
            Some(CullingBounds::AlwaysVisible) => return true,
        };
        self.transform.row(3) != glam::Vec4::W
            || frustum.intersects_aabb(bounds.transformed(self.transform))
    }

    fn same_batch(&self, other: &Self) -> bool {
        std::ptr::eq(self.mesh, other.mesh)
            && self.material.map(std::ptr::from_ref) == other.material.map(std::ptr::from_ref)
    }
}

impl Frame<'_> {
    /// Skips instances outside the camera before upload. Custom shaders remain
    /// visible unless given [bounds](super::Material::with_bounds). WGSL
    /// `instance_index` refers to the compacted draw order.
    pub fn with_frustum_culling(mut self) -> Self {
        self.culling = true;
        self
    }

    /// Background color behind the geometry. Defaults to transparent.
    pub fn clear(mut self, color: Rgba) -> Self {
        self.clear = color;
        self
    }

    /// Sets the simulation time in seconds for custom materials.
    pub fn time(mut self, seconds: f32) -> Self {
        self.time = seconds;
        self
    }

    /// Direction toward the light and fraction of ambient illumination (0–1).
    pub fn light(mut self, direction: impl Into<Vec3>, ambient: f32) -> Self {
        self.light = direction.into();
        self.ambient = ambient;
        self
    }

    /// Draws into the current content area at one render pixel per logical pixel.
    pub fn paint(&self, cx: &mut PaintContext<'_>, instances: &[Instance<'_>]) -> Result<()> {
        let size = DeviceSize {
            width: cx.size.width.get().ceil() as u32,
            height: cx.size.height.get().ceil() as u32,
        };
        if size.width == 0 || size.height == 0 {
            return Ok(());
        }
        let image = self.render(size, instances)?;
        cx.paint_image(Default::default(), cx.size, &image, ObjectFit::Fill)
    }

    /// Returns an immutable GPU image at the specified pixel size. Depth writes
    /// are enabled. Submit translucent geometry back-to-front after opaque meshes.
    pub fn render(&self, size: DeviceSize, instances: &[Instance<'_>]) -> Result<DisplayImage> {
        let matrix = self
            .camera
            .view_projection(size.width as f32 / size.height as f32)?;
        let light = self
            .light
            .try_normalize()
            .context("invalid light direction")?;
        ensure!(
            (0.0..=1.).contains(&self.ambient) && self.time.is_finite(),
            "invalid frame parameters"
        );
        let uniforms = Uniforms {
            view_projection: matrix,
            inverse: matrix.inverse(),
            eye_time: self.camera.eye.extend(self.time).to_array(),
            light_ambient: light.extend(self.ambient).to_array(),
        };
        if self.culling {
            let frustum = Frustum::from_matrix(matrix);
            let mut candidates = instances.iter().enumerate();
            let Some((first, _)) = candidates.find(|(_, instance)| !instance.visible(&frustum))
            else {
                return self.submit(size, uniforms, instances.iter());
            };
            let mut visible = self.view.visible.borrow_mut();
            visible.clear();
            visible.extend(0..first);
            for (i, instance) in candidates {
                if instance.visible(&frustum) {
                    visible.push(i);
                }
            }
            return self.submit(size, uniforms, visible.iter().map(|&i| &instances[i]));
        }
        self.submit(size, uniforms, instances.iter())
    }

    fn submit<'a>(
        &self,
        size: DeviceSize,
        uniforms: Uniforms,
        instances: impl ExactSizeIterator<Item = &'a Instance<'a>> + Clone,
    ) -> Result<DisplayImage> {
        let view = self.view;
        if view.default_material.get().is_none() && instances.clone().any(|i| i.material.is_none())
        {
            let material = view.untextured(include_str!("../lit.wgsl"), Some("fs"))?;
            view.default_material.get_or_init(|| material);
        }
        let Targets {
            viewport,
            instances: buffer,
        } = &mut *view.targets.borrow_mut();
        let buffer = view.stage_instances(instances.clone(), buffer, viewport.sample_count())?;
        view.queue
            .write_buffer(&view.uniform, 0, bytemuck::bytes_of(&uniforms));
        let [r, g, b, a] = channels(self.clear).map(|x| f64::from(x) / 255.);
        viewport.render(
            size,
            wgpu::Color {
                r: r * a,
                g: g * a,
                b: b * a,
                a,
            },
            |pass| {
                let Some(buffer) = buffer else { return };
                pass.set_bind_group(0, &view.group, &[]);
                pass.set_vertex_buffer(1, buffer.slice(..));
                let mut pending = instances.enumerate().peekable();
                while let Some((start, instance)) = pending.next() {
                    let mut end = start + 1;
                    while pending
                        .next_if(|(_, next)| instance.same_batch(next))
                        .is_some()
                    {
                        end += 1;
                    }
                    let range = start as u32..end as u32;
                    let mesh = instance.mesh;
                    let material = instance
                        .material
                        .or_else(|| view.default_material.get())
                        .expect("prepared 3D material");
                    pass.set_pipeline(&material.pipeline);
                    if let Some(texture) = &material.texture {
                        pass.set_bind_group(1, texture.group(), &[]);
                    }
                    pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                    if let Some(index) = &mesh.indices {
                        pass.set_index_buffer(index.slice(..), wgpu::IndexFormat::Uint32);
                        pass.draw_indexed(0..mesh.count, 0, range);
                    } else {
                        pass.draw(0..mesh.count, range);
                    }
                }
            },
        )
    }
}

impl Viewport {
    fn stage_instances<'a, 'b>(
        &self,
        instances: impl ExactSizeIterator<Item = &'b Instance<'b>>,
        slot: &'a mut Option<wgpu::Buffer>,
        samples: u32,
    ) -> Result<Option<&'a wgpu::Buffer>> {
        let count = u32::try_from(instances.len())?;
        let stride = size_of::<InstanceData>();
        let Some(bytes) = wgpu::BufferSize::new(u64::from(count) * stride as u64) else {
            return Ok(None);
        };
        let limit = self.device.limits().max_buffer_size;
        ensure!(bytes.get() <= limit, "instance buffer exceeds device limit");
        slot.take_if(|b| b.size() < bytes.get());
        let buffer = slot.get_or_insert_with(|| {
            self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("3D instances"),
                size: bytes.get().next_power_of_two().min(limit),
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        });
        let mut upload = self
            .queue
            .write_buffer_with(buffer, 0, bytes)
            .context("could not stage 3D instances")?;
        for (i, instance) in instances.enumerate() {
            ensure!(
                instance.mesh.device == self.device,
                "mesh belongs to a different device"
            );
            if let Some(m) = instance.material {
                ensure!(
                    m.device == self.device && m.samples == samples,
                    "incompatible material device or sample count"
                );
            }
            let data = InstanceData {
                model: instance.transform.to_cols_array_2d(),
                tint: channels(instance.tint),
                unlit: u32::from(instance.unlit),
            };
            upload
                .slice(i * stride..(i + 1) * stride)
                .copy_from_slice(bytemuck::bytes_of(&data));
        }
        Ok(Some(buffer))
    }
}
