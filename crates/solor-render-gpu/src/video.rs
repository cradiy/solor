//! GPU conversion of decoded SDR video frames.
use anyhow::{Result, ensure};
use wgpu::{TextureFormat, util::DeviceExt};

pub use solor_media_core::frame::{ChromaLocation, VideoOrientation, YuvMatrix, YuvRange};

/// Converts NV12 to opaque, nonlinear RGBA8 on the rendering device.
/// Reuse the converter for frames with the same color encoding.
pub struct Nv12Converter {
    pub(crate) device: wgpu::Device,
    pipeline: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    encoding: wgpu::Buffer,
    encoding_stride: u64,
}

impl Nv12Converter {
    /// Creates a converter for the source's color matrix, range and chroma location.
    pub fn new(
        device: &wgpu::Device,
        matrix: YuvMatrix,
        range: YuvRange,
        chroma: ChromaLocation,
    ) -> Self {
        let (kr, kb): (f32, f32) = match matrix {
            YuvMatrix::Bt601 => (0.299, 0.114),
            YuvMatrix::Bt709 => (0.2126, 0.0722),
        };
        let kg = 1.0 - kr - kb;
        let (black, luma_scale, chroma_scale) = match range {
            YuvRange::Limited => (16.0 / 255.0, 255.0 / 219.0, 255.0 / 224.0),
            YuvRange::Full => (0.0, 1.0, 1.0),
        };
        let row = |u: f32, v: f32| {
            let cb = u * chroma_scale;
            let cr = v * chroma_scale;
            [
                luma_scale,
                cb,
                cr,
                -luma_scale * black - (cb + cr) * (128.0 / 255.0),
            ]
        };
        let offset = match chroma {
            ChromaLocation::Center => [0.5, 0.5, 0.0, 0.0],
            ChromaLocation::Left => [1.0, 0.5, 0.0, 0.0],
            ChromaLocation::TopLeft => [1.0, 1.0, 0.0, 0.0],
        };
        let mut rows = [
            row(0.0, 2.0 * (1.0 - kr)),
            row(-2.0 * kb * (1.0 - kb) / kg, -2.0 * kr * (1.0 - kr) / kg),
            row(2.0 * (1.0 - kb), 0.0),
            offset,
        ];
        let size = size_of_val(&rows);
        let stride =
            size.next_multiple_of(device.limits().min_uniform_buffer_offset_alignment as usize);
        let mut encodings = vec![0; 7 * stride + size];
        for flags in 0..8 {
            rows[3][2] = flags as f32;
            encodings[flags * stride..flags * stride + size]
                .copy_from_slice(bytemuck::bytes_of(&rows));
        }
        let encoding = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("NV12 color encoding"),
            contents: &encodings,
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let module = device.create_shader_module(wgpu::include_wgsl!("video/nv12.wgsl"));
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("NV12 to RGBA8"),
            layout: None,
            module: &module,
            entry_point: Some("convert"),
            compilation_options: Default::default(),
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self {
            device: device.clone(),
            layout: pipeline.get_bind_group_layout(0),
            pipeline,
            sampler,
            encoding,
            encoding_stride: stride as u64,
        }
    }

    /// Converts into an upright RGBA8 texture on the same device. The NV12 source
    /// needs texture binding usage and the destination needs storage binding usage.
    /// Acquire imported frames before submission.
    pub fn encode(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        source: &wgpu::Texture,
        destination: &wgpu::Texture,
        orientation: VideoOrientation,
    ) -> Result<()> {
        ensure!(
            source.format() == TextureFormat::NV12
                && source
                    .usage()
                    .contains(wgpu::TextureUsages::TEXTURE_BINDING),
            "expected a sampleable NV12 source"
        );
        ensure!(
            destination.format() == TextureFormat::Rgba8Unorm
                && destination
                    .usage()
                    .contains(wgpu::TextureUsages::STORAGE_BINDING),
            "expected a writable RGBA8 destination"
        );
        ensure!(
            orientation.display_size([source.width(), source.height()])
                == [destination.width(), destination.height()]
                && destination.depth_or_array_layers() == 1
                && destination.dimension() == wgpu::TextureDimension::D2
                && source.depth_or_array_layers() == 1
                && destination.sample_count() == 1,
            "expected matching two-dimensional video textures"
        );
        let plane = |aspect, format| {
            source.create_view(&wgpu::TextureViewDescriptor {
                format: Some(format),
                aspect,
                mip_level_count: Some(1),
                usage: Some(wgpu::TextureUsages::TEXTURE_BINDING),
                ..Default::default()
            })
        };
        let luma = plane(wgpu::TextureAspect::Plane0, TextureFormat::R8Unorm);
        let chroma = plane(wgpu::TextureAspect::Plane1, TextureFormat::Rg8Unorm);
        let target = destination.create_view(&wgpu::TextureViewDescriptor {
            mip_level_count: Some(1),
            usage: Some(wgpu::TextureUsages::STORAGE_BINDING),
            ..Default::default()
        });
        let flags = u64::from(orientation.flip_x)
            | (u64::from(orientation.flip_y) << 1)
            | (u64::from(orientation.transpose) << 2);
        let entries = [
            (0, wgpu::BindingResource::TextureView(&luma)),
            (1, wgpu::BindingResource::TextureView(&chroma)),
            (2, wgpu::BindingResource::Sampler(&self.sampler)),
            (
                3,
                wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &self.encoding,
                    offset: flags * self.encoding_stride,
                    size: wgpu::BufferSize::new(size_of::<[[f32; 4]; 4]>() as u64),
                }),
            ),
            (4, wgpu::BindingResource::TextureView(&target)),
        ]
        .map(|(binding, resource)| wgpu::BindGroupEntry { binding, resource });
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("NV12 frame"),
            layout: &self.layout,
            entries: &entries,
        });
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(source.width().div_ceil(8), source.height().div_ceil(8), 1);
        Ok(())
    }
}

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "ios"))]
mod window;
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "ios"))]
pub use window::WindowVideoOutput;

#[cfg(target_os = "windows")]
mod dx12;
#[cfg(target_os = "windows")]
pub use dx12::WindowVideoOutput;
