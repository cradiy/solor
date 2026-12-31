use crate::{BRUSH, backdrop, effect, layers, module_pipeline, pair, pipeline};
use anyhow::{Result, ensure};
use std::{
    cell::{OnceCell, RefCell},
    rc::Rc,
    sync::Arc,
};
use wgpu::{ShaderStages, TextureFormat};

const MAX_SHARED_PAIR_PIPELINES: usize = 16;

struct CachedPairPipeline {
    source: Arc<str>,
    backdrop: bool,
    pipeline: wgpu::RenderPipeline,
    last_used: u64,
}

#[derive(Default)]
struct PairPipelineCache {
    clock: u64,
    entries: Vec<CachedPairPipeline>,
}

/// Immutable render pipelines, samplers, and layouts shared across renderers on one
/// `(wgpu::Device, wgpu::TextureFormat)`.
#[derive(Clone)]
pub struct SharedPipelines(Rc<SharedPipelinesInner>);

struct SharedPipelinesInner {
    format: TextureFormat,
    bindings: wgpu::BindGroupLayout,
    image_bindings: wgpu::BindGroupLayout,
    image_sampler: wgpu::Sampler,
    layout: wgpu::PipelineLayout,
    texture_layout: wgpu::PipelineLayout,
    pair_layout: OnceCell<wgpu::PipelineLayout>,
    brush: wgpu::RenderPipeline,
    image_pipeline: wgpu::RenderPipeline,
    mask_pipeline: wgpu::RenderPipeline,
    color_mask_pipeline: OnceCell<wgpu::RenderPipeline>,
    border: [OnceCell<wgpu::RenderPipeline>; 2],
    shadow: OnceCell<wgpu::RenderPipeline>,
    path: OnceCell<wgpu::RenderPipeline>,
    #[cfg(not(target_arch = "wasm32"))]
    path_task: RefCell<Option<std::thread::JoinHandle<wgpu::RenderPipeline>>>,
    image_path: OnceCell<wgpu::RenderPipeline>,
    underline: OnceCell<wgpu::RenderPipeline>,
    composite: [OnceCell<wgpu::RenderPipeline>; layers::Composite::DestinationOut as usize + 1],
    canvas_clear: OnceCell<wgpu::RenderPipeline>,
    backdrop: OnceCell<backdrop::FilterPipelines>,
    pairs: RefCell<PairPipelineCache>,
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for SharedPipelinesInner {
    fn drop(&mut self) {
        // The driver must finish using the device before the host tears it down.
        if let Some(worker) = self.path_task.get_mut().take() {
            let _ = worker.join();
        }
    }
}

impl SharedPipelines {
    /// Creates the shared immutable pipeline set for an RGBA8 or BGRA8 unorm target.
    pub fn new(device: &wgpu::Device, format: TextureFormat) -> Result<Self> {
        ensure!(
            matches!(
                format,
                TextureFormat::Rgba8Unorm | TextureFormat::Bgra8Unorm
            ),
            "unsupported Solor render target {format:?}"
        );
        let entry = |binding, visibility| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let bindings = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Solor fills"),
            entries: &[
                entry(0, ShaderStages::VERTEX_FRAGMENT),
                entry(1, ShaderStages::VERTEX_FRAGMENT),
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            bind_group_layouts: &[Some(&bindings)],
            ..Default::default()
        });
        let brush = pipeline(device, &layout, format, BRUSH, effect::Target::Fill);
        let (image_bindings, image_sampler) =
            crate::images::ImageSampler::create_parts(device, solor::ImageSampling::Linear);
        let texture_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            bind_group_layouts: &[Some(&bindings), Some(&image_bindings)],
            ..Default::default()
        });
        let image_pipeline = pipeline(
            device,
            &texture_layout,
            format,
            concat!(
                include_str!("image_sample.wgsl"),
                include_str!("image.wgsl")
            ),
            effect::Target::Fill,
        );
        let mask_pipeline = pipeline(
            device,
            &texture_layout,
            format,
            concat!(
                include_str!("gradient.wgsl"),
                "fn solor_foreground(local: vec2f, size: vec2f, q: solor_Quad, ramp: vec4f) -> vec4f {
                    return gradient_color(local, size, q.params, ramp, q.viewport.w != 0.);
                }",
                include_str!("mask.wgsl")
            ),
            effect::Target::Mask,
        );
        Ok(Self(Rc::new(SharedPipelinesInner {
            format,
            bindings,
            image_bindings,
            image_sampler,
            layout,
            texture_layout,
            pair_layout: OnceCell::new(),
            brush,
            image_pipeline,
            mask_pipeline,
            color_mask_pipeline: OnceCell::new(),
            border: Default::default(),
            shadow: OnceCell::new(),
            path: OnceCell::new(),
            #[cfg(not(target_arch = "wasm32"))]
            path_task: Default::default(),
            image_path: OnceCell::new(),
            underline: OnceCell::new(),
            composite: Default::default(),
            canvas_clear: OnceCell::new(),
            backdrop: OnceCell::new(),
            pairs: RefCell::default(),
        })))
    }

    /// Render-target format these pipelines were compiled for.
    pub fn format(&self) -> TextureFormat {
        self.0.format
    }

    /// Returns whether two handles reference the same shared pipeline set.
    pub fn shares_with(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    pub(super) fn bindings(&self) -> &wgpu::BindGroupLayout {
        &self.0.bindings
    }

    pub(super) fn layout(&self) -> &wgpu::PipelineLayout {
        &self.0.layout
    }

    pub(super) fn texture_layout(&self) -> &wgpu::PipelineLayout {
        &self.0.texture_layout
    }

    pub(super) fn image_parts(&self) -> (wgpu::BindGroupLayout, wgpu::Sampler) {
        (self.0.image_bindings.clone(), self.0.image_sampler.clone())
    }

    pub(super) fn brush(&self) -> &wgpu::RenderPipeline {
        &self.0.brush
    }

    pub(super) fn image_pipeline(&self) -> &wgpu::RenderPipeline {
        &self.0.image_pipeline
    }

    pub(super) fn mask_pipeline(&self) -> &wgpu::RenderPipeline {
        &self.0.mask_pipeline
    }

    pub(super) fn color_mask(&self, device: &wgpu::Device) -> &wgpu::RenderPipeline {
        self.0.color_mask_pipeline.get_or_init(|| {
            pipeline(
                device,
                &self.0.texture_layout,
                self.0.format,
                include_str!("color_mask.wgsl"),
                effect::Target::Fill,
            )
        })
    }

    pub(super) fn canvas_clear(&self) -> &OnceCell<wgpu::RenderPipeline> {
        &self.0.canvas_clear
    }

    pub(super) fn border(&self, device: &wgpu::Device, patterned: bool) -> &wgpu::RenderPipeline {
        self.0.border[usize::from(patterned)].get_or_init(|| {
            let coverage = if patterned {
                include_str!("border_pattern.wgsl")
            } else {
                include_str!("border_solid.wgsl")
            };
            module_pipeline(
                device,
                &self.0.layout,
                self.0.format,
                [
                    include_str!("vertex.wgsl"),
                    include_str!("coverage.wgsl"),
                    include_str!("gradient.wgsl"),
                    coverage,
                    include_str!("border.wgsl"),
                ]
                .join("\n"),
                "solor_",
                wgpu::BlendState::ALPHA_BLENDING,
            )
        })
    }

    pub(super) fn shadow(&self, device: &wgpu::Device) -> &wgpu::RenderPipeline {
        self.0.shadow.get_or_init(|| {
            module_pipeline(
                device,
                &self.0.layout,
                self.0.format,
                concat!(
                    include_str!("vertex.wgsl"),
                    include_str!("coverage.wgsl"),
                    include_str!("shadow.wgsl")
                )
                .to_owned(),
                "solor_",
                wgpu::BlendState::ALPHA_BLENDING,
            )
        })
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn preparing_path(&self) -> bool {
        self.0
            .path_task
            .borrow()
            .as_ref()
            .is_some_and(|worker| !worker.is_finished())
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn prepare_path(&self, device: &wgpu::Device) -> bool {
        if self.0.path.get().is_some() {
            return true;
        }
        let mut task = self.0.path_task.borrow_mut();
        if let Some(worker) = task.as_ref() {
            return worker.is_finished();
        }
        let device = device.clone();
        let layout = self.0.layout.clone();
        let format = self.0.format;
        match std::thread::Builder::new()
            .name("solor-path".into())
            .spawn(move || Self::build_path(&device, &layout, format))
        {
            Ok(worker) => {
                *task = Some(worker);
                return false;
            }
            Err(error) => {
                log::warn!("failed to prepare GPU path pipeline in background: {error}")
            }
        }
        true
    }

    pub(super) fn path(&self, device: &wgpu::Device) -> &wgpu::RenderPipeline {
        self.0.path.get_or_init(|| {
            #[cfg(not(target_arch = "wasm32"))]
            if let Some(worker) = self.0.path_task.take() {
                if let Ok(pipeline) = worker.join() {
                    return pipeline;
                }
                log::warn!("GPU path compilation worker failed");
            }
            Self::build_path(device, &self.0.layout, self.0.format)
        })
    }

    fn build_path(
        device: &wgpu::Device,
        layout: &wgpu::PipelineLayout,
        format: TextureFormat,
    ) -> wgpu::RenderPipeline {
        module_pipeline(
            device,
            layout,
            format,
            concat!(
                include_str!("vertex.wgsl"),
                include_str!("coverage.wgsl"),
                "\n",
                include_str!("gradient.wgsl"),
                "\n",
                include_str!("brush.wgsl"),
                "\n",
                include_str!("path_brush.wgsl"),
                "\n",
                include_str!("path.wgsl")
            )
            .to_owned(),
            "solor_",
            wgpu::BlendState::ALPHA_BLENDING,
        )
    }

    pub(super) fn image_path(&self, device: &wgpu::Device) -> &wgpu::RenderPipeline {
        self.0.image_path.get_or_init(|| {
            pipeline(
                device,
                &self.0.texture_layout,
                self.0.format,
                concat!(
                    include_str!("image_sample.wgsl"),
                    include_str!("path_image.wgsl")
                ),
                effect::Target::Path,
            )
        })
    }

    pub(super) fn underline(&self, device: &wgpu::Device) -> &wgpu::RenderPipeline {
        self.0.underline.get_or_init(|| {
            pipeline(
                device,
                &self.0.layout,
                self.0.format,
                BRUSH,
                effect::Target::Underline,
            )
        })
    }

    pub(super) fn composite(
        &self,
        device: &wgpu::Device,
        op: layers::Composite,
    ) -> &wgpu::RenderPipeline {
        self.0.composite[op as usize].get_or_init(|| {
            op.pipeline(
                device,
                &self.0.bindings,
                &self.0.texture_layout,
                &self.0.image_bindings,
                self.0.format,
            )
        })
    }

    pub(super) fn backdrop(&self, device: &wgpu::Device) -> backdrop::FilterPipelines {
        self.0
            .backdrop
            .get_or_init(|| {
                backdrop::FilterPipelines::new(
                    device,
                    &self.0.bindings,
                    &self.0.texture_layout,
                    self.0.format,
                )
            })
            .clone()
    }

    pub(super) fn composition_pipeline(
        &self,
        device: &wgpu::Device,
        source: &Arc<str>,
        backdrop: bool,
    ) -> Result<wgpu::RenderPipeline> {
        {
            let mut cache = self.0.pairs.borrow_mut();
            cache.clock = cache.clock.wrapping_add(1);
            let now = cache.clock;
            if let Some(entry) = cache.entries.iter_mut().find(|p| {
                p.backdrop == backdrop && (Arc::ptr_eq(&p.source, source) || p.source == *source)
            }) {
                entry.last_used = now;
                return Ok(entry.pipeline.clone());
            }
        }
        let code = pair::validate_composition_source(source, backdrop)?;
        let layout = self.0.pair_layout.get_or_init(|| {
            let layouts = [
                Some(&self.0.bindings),
                Some(&self.0.image_bindings),
                Some(&self.0.image_bindings),
            ];
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                bind_group_layouts: &layouts,
                ..Default::default()
            })
        });
        let compiled = module_pipeline(
            device,
            layout,
            self.0.format,
            code,
            "solor_",
            if backdrop {
                wgpu::BlendState::REPLACE
            } else {
                wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING
            },
        );
        let mut cache = self.0.pairs.borrow_mut();
        cache.clock = cache.clock.wrapping_add(1);
        let now = cache.clock;
        if cache.entries.len() >= MAX_SHARED_PAIR_PIPELINES
            && let Some((oldest, _)) = cache
                .entries
                .iter()
                .enumerate()
                .min_by_key(|(_, p)| p.last_used)
        {
            cache.entries.swap_remove(oldest);
        }
        cache.entries.push(CachedPairPipeline {
            source: source.clone(),
            backdrop,
            pipeline: compiled.clone(),
            last_used: now,
        });
        Ok(compiled)
    }
}
