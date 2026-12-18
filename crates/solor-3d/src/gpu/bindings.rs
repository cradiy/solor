use super::{CullingBounds, Material, MaterialData, Texture, Viewport};
use anyhow::{Result, ensure};
use bytemuck::NoUninit;
use solor::{DisplayImage, ImageSampling};
use solor_render_gpu::SampledImage;
use std::{
    collections::BTreeMap,
    marker::PhantomData,
    sync::{Arc, OnceLock},
};
use wgpu::util::DeviceExt;

/// A typed uniform buffer shared by all materials bound to this handle.
#[derive(Clone)]
pub struct Uniform<T> {
    buffer: wgpu::Buffer,
    queue: wgpu::Queue,
    marker: PhantomData<T>,
}

impl<T: NoUninit> Uniform<T> {
    /// Updates the value for the next submission, including retained instances.
    pub fn write(&self, value: T) {
        self.queue
            .write_buffer(&self.buffer, 0, bytemuck::bytes_of(&value));
    }
}

impl Viewport {
    /// Creates a uniform whose size and field padding must match the WGSL layout.
    pub fn uniform<T: NoUninit>(&self, value: T) -> Result<Uniform<T>> {
        let size = size_of::<T>() as u64;
        let limits = self.device.limits();
        ensure!(
            size > 0
                && size.is_multiple_of(wgpu::COPY_BUFFER_ALIGNMENT)
                && size
                    <= limits
                        .max_uniform_buffer_binding_size
                        .min(limits.max_buffer_size),
            "invalid 3D uniform size of {size} bytes"
        );
        let buffer = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("3D material uniform"),
                contents: bytemuck::bytes_of(&value),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            });
        Ok(Uniform {
            buffer,
            queue: self.queue.clone(),
            marker: PhantomData,
        })
    }

    /// Uploads a bitmap or retains a same-device GPU snapshot for reuse across materials.
    pub fn texture(&self, image: impl Into<DisplayImage>) -> Result<Texture> {
        Texture::new(&self.device, &self.queue, image)
    }

    /// Compiles a [mesh shader](Self::material) with application resources at WGSL group 1.
    /// Use [Material::with_bindings] to reuse the pipeline with another set of resources.
    pub fn material_with(&self, source: &str, bindings: &MaterialBindings) -> Result<Material> {
        if bindings.entries.is_empty() {
            return self.material(source);
        }
        let layout = bindings.layout(&self.device)?;
        let group = bindings.bind(&self.device, &layout)?;
        let pipeline = self.compile(source, None, &[Some(&self.bindings), Some(&layout.group)])?;
        Ok(Material(Arc::new(MaterialData {
            culling: CullingBounds::AlwaysVisible,
            pipeline,
            bindings: Some(group),
            device: self.device.clone(),
            samples: self.targets.borrow().viewport.sample_count(),
        })))
    }
}

impl Material {
    /// Creates a material sharing this pipeline and bounds. Bindings must match
    /// the layout supplied to [Viewport::material_with].
    pub fn with_bindings(&self, bindings: &MaterialBindings) -> Result<Self> {
        let Some(MaterialGroup::Custom { layout, .. }) = &self.0.bindings else {
            anyhow::bail!("material has no custom binding layout");
        };
        Ok(Self(Arc::new(MaterialData {
            bindings: Some(bindings.bind(&self.0.device, layout)?),
            pipeline: self.0.pipeline.clone(),
            culling: self.0.culling,
            device: self.0.device.clone(),
            samples: self.0.samples,
        })))
    }
}

#[derive(Clone)]
pub(super) enum MaterialGroup {
    Base(SampledImage),
    Custom {
        group: wgpu::BindGroup,
        layout: Arc<MaterialLayout>,
        _textures: Arc<[Texture]>,
    },
}

impl MaterialGroup {
    pub(super) fn group(&self) -> &wgpu::BindGroup {
        match self {
            Self::Base(image) => image.group(),
            Self::Custom { group, .. } => group,
        }
    }
}

pub(super) struct MaterialLayout {
    group: wgpu::BindGroupLayout,
    nearest: OnceLock<wgpu::Sampler>,
    linear: OnceLock<wgpu::Sampler>,
}

impl MaterialLayout {
    fn sampler(&self, device: &wgpu::Device, sampling: ImageSampling) -> &wgpu::Sampler {
        let (slot, filter) = match sampling {
            ImageSampling::Nearest => (&self.nearest, wgpu::FilterMode::Nearest),
            ImageSampling::Linear => (&self.linear, wgpu::FilterMode::Linear),
        };
        slot.get_or_init(|| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                mag_filter: filter,
                min_filter: filter,
                ..Default::default()
            })
        })
    }
}

#[derive(Clone)]
enum Resource {
    Uniform(wgpu::Buffer),
    Texture(Texture),
    Sampler(ImageSampling),
}

/// Resources indexed by WGSL binding number in group 1. Setting a binding replaces its value.
#[derive(Clone, Default)]
pub struct MaterialBindings {
    entries: BTreeMap<u32, Resource>,
}

impl MaterialBindings {
    /// Starts an empty set of material resources.
    pub fn new() -> Self {
        Self::default()
    }

    /// Binds a shared uniform to both shader stages.
    pub fn uniform<T>(mut self, binding: u32, uniform: &Uniform<T>) -> Self {
        self.entries
            .insert(binding, Resource::Uniform(uniform.buffer.clone()));
        self
    }

    /// Binds a filterable WGSL `texture_2d<f32>`.
    pub fn texture(mut self, binding: u32, texture: &Texture) -> Self {
        self.entries
            .insert(binding, Resource::Texture(texture.clone()));
        self
    }

    /// Binds a clamped sampler that can be used with any texture in the shader.
    pub fn sampler(mut self, binding: u32, sampling: ImageSampling) -> Self {
        self.entries.insert(binding, Resource::Sampler(sampling));
        self
    }

    fn layout(&self, device: &wgpu::Device) -> Result<Arc<MaterialLayout>> {
        let entries: Vec<_> = self
            .entries
            .iter()
            .map(|(&binding, resource)| {
                let ty = match resource {
                    Resource::Uniform(buffer) => wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(buffer.size()),
                    },
                    Resource::Texture(_) => wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    Resource::Sampler(_) => {
                        wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)
                    }
                };
                wgpu::BindGroupLayoutEntry {
                    binding,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty,
                    count: None,
                }
            })
            .collect();
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("3D material"),
            entries: &entries,
        });
        if let Some(error) = pollster::block_on(scope.pop()) {
            return Err(error.into());
        }
        Ok(Arc::new(MaterialLayout {
            group: layout,
            nearest: OnceLock::new(),
            linear: OnceLock::new(),
        }))
    }

    fn bind(&self, device: &wgpu::Device, layout: &Arc<MaterialLayout>) -> Result<MaterialGroup> {
        let mut textures = Vec::new();
        let entries: Vec<_> = self
            .entries
            .iter()
            .map(|(&binding, resource)| {
                let resource = match resource {
                    Resource::Uniform(buffer) => buffer.as_entire_binding(),
                    Resource::Texture(texture) => {
                        textures.push(texture.clone());
                        wgpu::BindingResource::TextureView(texture.view())
                    }
                    Resource::Sampler(sampling) => {
                        wgpu::BindingResource::Sampler(layout.sampler(device, *sampling))
                    }
                };
                wgpu::BindGroupEntry { binding, resource }
            })
            .collect();
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("3D material"),
            layout: &layout.group,
            entries: &entries,
        });
        if let Some(error) = pollster::block_on(scope.pop()) {
            return Err(error.into());
        }
        Ok(MaterialGroup::Custom {
            group,
            layout: layout.clone(),
            _textures: textures.into(),
        })
    }
}
