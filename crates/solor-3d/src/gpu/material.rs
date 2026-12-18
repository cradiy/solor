use super::{
    CullingBounds, InstanceData, Material, MaterialBindings, MaterialData, MaterialGroup, Viewport,
};
use crate::Vertex;
use anyhow::Result;
use solor::DisplayImage;
use solor_render_gpu::{GpuViewport, ImageSampler};
use std::{borrow::Cow, collections::HashMap, sync::Arc};
use wgpu::naga;

/// How premultiplied shader output combines with the color attachment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Blend {
    /// Composite the fragment over the existing color.
    #[default]
    Alpha,
    /// Replace the destination, including alpha.
    Replace,
    /// Sum premultiplied RGB and alpha, clamping each channel to one.
    Additive,
}

impl Blend {
    fn state(self) -> Option<wgpu::BlendState> {
        match self {
            Self::Alpha => Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
            Self::Replace => None,
            Self::Additive => {
                let add = wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::One,
                    dst_factor: wgpu::BlendFactor::One,
                    operation: wgpu::BlendOperation::Add,
                };
                Some(wgpu::BlendState {
                    color: add,
                    alpha: add,
                })
            }
        }
    }
}

/// Depth testing and writes for one material.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Depth {
    /// Accept nearer or equal fragments and store their depth.
    #[default]
    ReadWrite,
    /// Test against existing depth without occluding subsequent draws.
    ReadOnly,
    /// Ignore existing depth and leave it intact.
    Disabled,
}

/// Triangle faces to discard, with counterclockwise winding facing forward.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Cull {
    /// Draw both sides.
    #[default]
    None,
    /// Discard clockwise triangles.
    Back,
    /// Discard counterclockwise triangles.
    Front,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
pub(super) struct PipelineState {
    blend: Blend,
    depth: Depth,
    cull: Cull,
}

#[derive(Clone)]
pub(super) struct Pipeline {
    pub(super) raw: wgpu::RenderPipeline,
    pub(super) params: bool,
}

pub(super) type Pipelines = HashMap<(PipelineState, bool), Pipeline>;

fn uses_params(module: &naga::Module) -> bool {
    let at_params = |binding: &Option<naga::Binding>| {
        matches!(binding, Some(naga::Binding::Location { location: 10, .. }))
    };
    module
        .entry_points
        .iter()
        .filter(|entry| entry.stage == naga::ShaderStage::Vertex)
        .flat_map(|entry| &entry.function.arguments)
        .any(|arg| match &module.types[arg.ty].inner {
            naga::TypeInner::Struct { members, .. } => {
                members.iter().any(|member| at_params(&member.binding))
            }
            _ => at_params(&arg.binding),
        })
}

/// Configures rasterization before compiling a material on this viewport.
#[must_use]
pub struct MaterialBuilder<'a> {
    view: &'a Viewport,
    state: PipelineState,
}

impl Viewport {
    /// Starts with alpha blending, depth testing and writes, and both faces visible.
    pub fn material_builder(&self) -> MaterialBuilder<'_> {
        MaterialBuilder {
            view: self,
            state: PipelineState::default(),
        }
    }

    /// Uses a bitmap or same-device GPU image as the lit base color. UV (0, 0)
    /// is the top left. Sampling is linear and clamps at the edges. Reuse the
    /// material across frames to share the upload or retain the GPU snapshot.
    pub fn textured(&self, image: impl Into<DisplayImage>) -> Result<Material> {
        self.material_builder().textured(image)
    }

    /// Compiles WGSL with one vertex and one fragment entry point. Locations 0–3
    /// are position, normal, UV and color. Locations 4–7 hold the model columns,
    /// 8 the tint, 9 the unlit flag (0u or 1u) and 10 the optional
    /// [instance parameters](super::Instance::params) as `vec4f`. Group 0 binding 0 contains
    /// view-projection, its inverse, eye.xyz and time, then light.xyz and ambient.
    /// Output premultiplied RGBA.
    pub fn material(&self, source: &str) -> Result<Material> {
        self.material_builder().shader(source)
    }

    /// Compiles a [mesh shader](Self::material) with application resources at WGSL group 1.
    /// Use [Material::with_bindings] to reuse the pipeline with another set of resources.
    pub fn material_with(&self, source: &str, bindings: &MaterialBindings) -> Result<Material> {
        self.material_builder().shader_with(source, bindings)
    }
}

impl MaterialBuilder<'_> {
    /// Sets how fragments combine with the destination.
    pub fn blend(mut self, blend: Blend) -> Self {
        self.state.blend = blend;
        self
    }

    /// Sets whether fragments test and update depth.
    pub fn depth(mut self, depth: Depth) -> Self {
        self.state.depth = depth;
        self
    }

    /// Discards triangles based on their winding after projection.
    pub fn cull(mut self, cull: Cull) -> Self {
        self.state.cull = cull;
        self
    }

    /// Uses the built-in vertex color and lighting shader.
    pub fn lit(self) -> Result<Material> {
        let pipeline = self.built_in(None)?;
        Ok(self.finish(pipeline, CullingBounds::Mesh, None))
    }

    /// Uses the [lit texture shader](Viewport::textured) with this raster state.
    pub fn textured(self, image: impl Into<DisplayImage>) -> Result<Material> {
        let sampler = self.view.sampler.get_or_init(|| {
            ImageSampler::new(&self.view.device, &self.view.queue, Default::default())
        });
        let pipeline = self.built_in(Some(sampler.layout()))?;
        let group = MaterialGroup::Base(sampler.prepare(image)?);
        Ok(self.finish(pipeline, CullingBounds::Mesh, Some(group)))
    }

    /// Compiles a [custom mesh shader](Viewport::material) with this raster state.
    pub fn shader(self, source: &str) -> Result<Material> {
        self.shader_with(source, &MaterialBindings::new())
    }

    /// Binds application resources at group 1 for a [custom shader](Viewport::material).
    pub fn shader_with(self, source: &str, bindings: &MaterialBindings) -> Result<Material> {
        let group = bindings.prepare(&self.view.device)?;
        let layout = match &group {
            Some(MaterialGroup::Custom { layout, .. }) => Some(&layout.group),
            _ => None,
        };
        let pipeline = self.compile(source, None, layout)?;
        Ok(self.finish(pipeline, CullingBounds::AlwaysVisible, group))
    }

    fn finish(
        self,
        pipeline: Pipeline,
        culling: CullingBounds,
        bindings: Option<MaterialGroup>,
    ) -> Material {
        Material(Arc::new(MaterialData {
            pipeline,
            culling,
            bindings,
            device: self.view.device.clone(),
            samples: self.view.targets.borrow().viewport.sample_count(),
        }))
    }

    fn built_in(&self, texture: Option<&wgpu::BindGroupLayout>) -> Result<Pipeline> {
        let key = (self.state, texture.is_some());
        let mut pipelines = self.view.pipelines.borrow_mut();
        if let Some(pipeline) = pipelines.get(&key) {
            return Ok(pipeline.clone());
        }
        let fragment = if texture.is_some() {
            "fs_textured"
        } else {
            "fs"
        };
        let pipeline = self.compile(include_str!("../lit.wgsl"), Some(fragment), texture)?;
        pipelines.insert(key, pipeline.clone());
        Ok(pipeline)
    }

    fn compile(
        &self,
        source: &str,
        fragment: Option<&str>,
        resources: Option<&wgpu::BindGroupLayout>,
    ) -> Result<Pipeline> {
        let view = self.view;
        let samples = view.targets.borrow().viewport.sample_count();
        let module = naga::front::wgsl::parse_str(source)
            .map_err(|error| anyhow::anyhow!(error.emit_to_string(source)))?;
        let params = uses_params(&module);
        let layouts = [Some(&view.bindings), resources];
        let scope = view.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let layout = view
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                bind_group_layouts: &layouts[..if resources.is_some() { 2 } else { 1 }],
                ..Default::default()
            });
        let module = view
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("3D material"),
                source: wgpu::ShaderSource::Naga(Cow::Owned(module)),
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
        let parameters = wgpu::VertexBufferLayout {
            array_stride: size_of::<[f32; 4]>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![10 => Float32x4],
        };
        let buffers = [Some(vertex), Some(instance), Some(parameters)];
        let pipeline = view
            .device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("3D material"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: None,
                    compilation_options: Default::default(),
                    buffers: &buffers[..if params { 3 } else { 2 }],
                },
                primitive: wgpu::PrimitiveState {
                    cull_mode: match self.state.cull {
                        Cull::None => None,
                        Cull::Front => Some(wgpu::Face::Front),
                        Cull::Back => Some(wgpu::Face::Back),
                    },
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: GpuViewport::DEPTH_FORMAT,
                    depth_write_enabled: Some(self.state.depth == Depth::ReadWrite),
                    depth_compare: Some(match self.state.depth {
                        Depth::Disabled => wgpu::CompareFunction::Always,
                        _ => wgpu::CompareFunction::LessEqual,
                    }),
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
                        blend: self.state.blend.state(),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            });
        if let Some(error) = pollster::block_on(scope.pop()) {
            return Err(error.into());
        }
        Ok(Pipeline {
            raw: pipeline,
            params,
        })
    }
}
