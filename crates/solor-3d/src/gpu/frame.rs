use super::{
    Frame, GpuInstances, Instance, Instances, Material, Targets, Uniforms, channels,
    instances::{Buffers, Cache, Source, Upload},
};
use crate::Vec3;
use anyhow::{Context, Result, ensure};
use solor::{DisplayImage, PaintContext, Rgba, raster::DeviceSize, style::ObjectFit};
use solor_render_gpu::GpuViewport;
use wgpu::util::DeviceExt;

impl Frame<'_> {
    /// Skips CPU instances outside the camera before upload. Custom shaders remain
    /// visible unless given [bounds](super::Material::with_bounds). WGSL
    /// `instance_index` refers to the compacted draw order.
    pub fn with_frustum_culling(mut self) -> Self {
        self.culling = true;
        self
    }

    /// Background for [Self::render] and [Self::paint]. Defaults to transparent.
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
    pub fn paint<'a>(
        &self,
        cx: &mut PaintContext<'_>,
        instances: impl Into<Instances<'a>>,
    ) -> Result<()> {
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

    /// Returns an immutable GPU image at the specified pixel size. Materials write
    /// depth by default. Submit translucent geometry back-to-front after opaque meshes.
    pub fn render<'a>(
        &self,
        size: DeviceSize,
        instances: impl Into<Instances<'a>>,
    ) -> Result<DisplayImage> {
        ensure!(
            self.view.target.supports_image(),
            "custom 3D target requires Frame::draw with a matching render pass"
        );
        let uniforms = self.uniforms(size)?;
        let (instances, cache) = match instances.into().0 {
            Source::Cpu { items, cache } => (items, cache),
            Source::Gpu(batches) => {
                self.prepare_gpu(batches)?;
                let viewport = &mut self.view.targets.borrow_mut().viewport;
                return self.render_pass(viewport, size, uniforms, |pass| {
                    self.draw_gpu(pass, &self.view.group, batches)
                });
            }
        };
        let mut retained = cache.map(|c| c.borrow_mut());
        let mut scratch = self.view.visible.borrow_mut();
        let (selection, upload) = Cache::select(
            retained.as_deref_mut(),
            self.culling.then_some(uniforms.view_projection),
            instances,
            &mut scratch,
        );
        match selection {
            Some(visible) => self.submit(
                size,
                uniforms,
                visible.iter().map(|&i| &instances[i]),
                upload,
                visible,
            ),
            None => self.submit(size, uniforms, instances.iter(), upload, &[]),
        }
    }

    /// Records meshes into an open application pass without clearing or submitting.
    /// Attachments must match [Viewport::target](super::Viewport::target). Supply
    /// the viewport's pixel size for projection. The caller controls viewport,
    /// scissor, load/store operations and subsequent pipeline state.
    ///
    /// Each call snapshots the camera and CPU instances. Pass an
    /// [InstanceList](super::InstanceList) to reuse unchanged snapshots across passes.
    /// GPU batches are bound directly.
    /// Update shared meshes and material resources in command order. Queue writes
    /// take effect before all draws in the submission.
    pub fn draw<'a>(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        size: DeviceSize,
        instances: impl Into<Instances<'a>>,
    ) -> Result<()> {
        let view = self.view;
        let uniforms = self.uniforms(size)?;
        let (items, cache) = match instances.into().0 {
            Source::Cpu { items, cache } => (items, cache),
            Source::Gpu(batches) => {
                self.prepare_gpu(batches)?;
                self.draw_gpu(pass, &self.camera_group(&uniforms), batches);
                return Ok(());
            }
        };
        let mut retained = cache.map(|c| c.borrow_mut());
        let mut scratch = view.visible.borrow_mut();
        let (visible, upload) = Cache::select(
            retained.as_deref_mut(),
            self.culling.then_some(uniforms.view_projection),
            items,
            &mut scratch,
        );
        let len = visible.map_or(items.len(), <[usize]>::len);
        let selected = (0..len).map(|i| &items[visible.map_or(i, |indices| indices[i])]);
        self.prepare_default(selected.clone().map(|i| i.material.as_ref()))?;
        let mut slot = None;
        let buffer = match upload {
            Some(upload) => {
                upload.stage(view, visible.unwrap_or_default(), selected.clone(), true)?
            }
            None => view.stage_instances(selected.clone(), &mut slot)?,
        };
        let Some(buffer) = buffer else { return Ok(()) };
        self.draw_batches(pass, &self.camera_group(&uniforms), buffer, selected);
        Ok(())
    }

    fn camera_group(&self, uniforms: &Uniforms) -> wgpu::BindGroup {
        let view = self.view;
        let mut cached = view.pass_camera.borrow_mut();
        if let Some((previous, group)) = cached.as_ref()
            && bytemuck::bytes_of(previous) == bytemuck::bytes_of(uniforms)
        {
            return group.clone();
        }
        let uniform = view
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("3D pass camera"),
                contents: bytemuck::bytes_of(uniforms),
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let group = super::Viewport::camera_group(&view.device, &view.bindings, &uniform);
        *cached = Some((*uniforms, group.clone()));
        group
    }

    fn uniforms(&self, size: DeviceSize) -> Result<Uniforms> {
        let (matrix, inverse, eye) = match self.camera {
            super::FrameCamera::Lens(camera) => {
                let matrix = camera.project(
                    size.width as f32 / size.height as f32,
                    self.view.target.reverse_z,
                )?;
                (matrix, matrix.inverse(), camera.eye)
            }
            super::FrameCamera::Fixed(camera) => (
                camera.view_projection(),
                camera.inverse_view_projection(),
                camera.eye(),
            ),
        };
        let light = self
            .light
            .try_normalize()
            .context("invalid light direction")?;
        ensure!(
            (0.0..=1.).contains(&self.ambient) && self.time.is_finite(),
            "invalid frame parameters"
        );
        Ok(Uniforms {
            view_projection: matrix,
            inverse,
            eye_time: eye.extend(self.time).to_array(),
            light_ambient: light.extend(self.ambient).to_array(),
        })
    }

    fn prepare_gpu(&self, batches: &[GpuInstances<'_>]) -> Result<()> {
        for batch in batches {
            batch.validate(self.view)?;
        }
        self.prepare_default(batches.iter().map(|batch| batch.material))
    }

    fn draw_gpu(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        group: &wgpu::BindGroup,
        batches: &[GpuInstances<'_>],
    ) {
        pass.set_bind_group(0, group, &[]);
        for batch in batches {
            self.bind_material(pass, batch.material);
            batch.draw(pass);
        }
    }

    fn prepare_default<'a>(
        &self,
        mut materials: impl Iterator<Item = Option<&'a Material>>,
    ) -> Result<()> {
        let view = self.view;
        if view.default_material.get().is_none() && materials.any(|m| m.is_none()) {
            let material = view.material_builder().lit()?;
            view.default_material.get_or_init(|| material);
        }
        Ok(())
    }

    fn submit<'a>(
        &self,
        size: DeviceSize,
        uniforms: Uniforms,
        instances: impl ExactSizeIterator<Item = &'a Instance> + Clone,
        upload: Option<&mut Upload>,
        visible: &[usize],
    ) -> Result<DisplayImage> {
        let view = self.view;
        self.prepare_default(instances.clone().map(|i| i.material.as_ref()))?;
        let Targets {
            viewport,
            instances: buffer,
        } = &mut *view.targets.borrow_mut();
        let buffer = match upload {
            Some(cache) => cache.stage(view, visible, instances.clone(), false)?,
            None => view.stage_instances(instances.clone(), buffer)?,
        };
        self.render_pass(viewport, size, uniforms, |pass| {
            if let Some(buffer) = buffer {
                self.draw_batches(pass, &view.group, buffer, instances);
            }
        })
    }

    fn render_pass(
        &self,
        viewport: &mut GpuViewport,
        size: DeviceSize,
        uniforms: Uniforms,
        draw: impl FnOnce(&mut wgpu::RenderPass<'_>),
    ) -> Result<DisplayImage> {
        let view = self.view;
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
            draw,
        )
    }

    fn draw_batches<'a>(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        group: &wgpu::BindGroup,
        buffer: &Buffers,
        instances: impl Iterator<Item = &'a Instance>,
    ) {
        pass.set_bind_group(0, group, &[]);
        pass.set_vertex_buffer(1, buffer.data.slice(..));
        if let Some(params) = &buffer.params {
            pass.set_vertex_buffer(2, params.slice(..));
        }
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
            self.bind_material(pass, instance.material.as_ref());
            instance.mesh.draw(pass, range);
        }
    }

    fn bind_material(&self, pass: &mut wgpu::RenderPass<'_>, material: Option<&Material>) {
        let Material(material) = material
            .or_else(|| self.view.default_material.get())
            .expect("prepared 3D material");
        pass.set_pipeline(&material.pipeline.raw);
        if let Some(bindings) = &material.bindings {
            bindings.bind(pass);
        }
    }
}
