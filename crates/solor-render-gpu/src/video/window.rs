#[cfg(target_os = "linux")]
use super::{ChromaLocation, Nv12Converter, YuvMatrix, YuvRange};
use anyhow::{Context, Result, ensure};
#[cfg(target_os = "macos")]
use objc2_io_surface::IOSurfaceRef;
#[cfg(target_os = "macos")]
use objc2_metal::{
    MTLDevice, MTLPixelFormat, MTLTextureDescriptor, MTLTextureType, MTLTextureUsage,
};
#[cfg(target_os = "linux")]
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use solor::{DisplayImage, ImageAsset, ImageSurface, platform::VideoOutput, raster::DeviceSize};
#[cfg(target_os = "linux")]
use solor_media_core::frame::DmaBufVideoFrame;
#[cfg(target_os = "macos")]
use solor_media_core::frame::IoSurfaceVideoFrame;
#[cfg(target_os = "linux")]
use std::sync::Mutex;
use std::sync::{Arc, OnceLock, mpsc};

#[cfg(target_os = "linux")]
type ColorEncoding = (YuvMatrix, YuvRange, ChromaLocation);

/// Imports decoder frames on the worker using the window's queue.
#[cfg(target_os = "linux")]
pub struct WindowVideoOutput {
    device: wgpu::Device,
    queue: wgpu::Queue,
    modifiers: Arc<[u64]>,
    thumbnail_pipeline: Arc<OnceLock<wgpu::ComputePipeline>>,
    converters: Mutex<Vec<(ColorEncoding, Arc<Nv12Converter>)>>,
}

#[cfg(target_os = "linux")]
impl WindowVideoOutput {
    /// Creates an output for a Vulkan device configured for native NV12 import.
    ///
    /// # Safety
    ///
    /// The modifiers must be importable two-plane layouts on this device, with
    /// foreign queue ownership transfers enabled. The queue must belong to the device.
    #[allow(unsafe_code)]
    pub unsafe fn new(device: wgpu::Device, queue: wgpu::Queue, modifiers: Arc<[u64]>) -> Self {
        Self {
            device,
            queue,
            modifiers,
            converters: Mutex::default(),
            thumbnail_pipeline: Arc::default(),
        }
    }
}

#[cfg(target_os = "linux")]
impl VideoOutput for WindowVideoOutput {
    fn modifiers(&self) -> &[u64] {
        &self.modifiers
    }

    #[allow(unsafe_code)]
    fn import(&self, frame: DmaBufVideoFrame) -> Result<DisplayImage> {
        let encoding = (frame.matrix, frame.range, frame.chroma);
        let orientation = frame.orientation;
        let image = frame.into_image();
        let [width, height] = orientation.display_size(image.size);
        ensure!(
            self.modifiers.contains(&image.modifier),
            "frame uses an unnegotiated modifier"
        );
        ensure!(
            width.max(height) <= self.device.limits().max_texture_dimension_2d,
            "video exceeds the device texture limit"
        );
        let mut fds = [PollFd::new(&image.buffer, PollFlags::IN)];
        ensure!(
            poll(
                &mut fds,
                Some(&Timespec {
                    tv_sec: 2,
                    tv_nsec: 0
                })
            )? > 0
                && fds[0].revents() == PollFlags::IN,
            "decoder frame did not become readable"
        );
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Video presentation frame"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::STORAGE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let converter = {
            let mut cached = self.converters.lock().unwrap();
            if let Some((_, converter)) = cached.iter().find(|(key, _)| *key == encoding) {
                converter.clone()
            } else {
                let converter = Arc::new(Nv12Converter::new(
                    &self.device,
                    encoding.0,
                    encoding.1,
                    encoding.2,
                ));
                cached.push((encoding, converter.clone()));
                converter
            }
        };
        // SAFETY: DmaBufVideoFrame owns an exclusive decoder lease. The modifier
        // belongs to this device, the new destination and queue share the device,
        // and submit_dma_buf retains the lease until the foreign ownership release.
        unsafe {
            converter.submit_dma_buf(&self.queue, image, &texture, orientation)?;
        }
        Ok(DisplayImage::Surface(Arc::new(WindowTexture {
            texture,
            device: self.device.clone(),
            queue: self.queue.clone(),
            thumbnail_pipeline: self.thumbnail_pipeline.clone(),
            pixels: OnceLock::new(),
        })))
    }
}

/// Imports macOS `IOSurface` video frames onto the window's Metal device without CPU copies.
#[cfg(target_os = "macos")]
pub struct WindowVideoOutput {
    device: wgpu::Device,
    queue: wgpu::Queue,
    thumbnail_pipeline: Arc<OnceLock<wgpu::ComputePipeline>>,
}

#[cfg(target_os = "macos")]
impl WindowVideoOutput {
    /// Creates an output bound to the Metal rendering device and queue.
    pub fn new(device: wgpu::Device, queue: wgpu::Queue) -> Self {
        Self {
            device,
            queue,
            thumbnail_pipeline: Arc::default(),
        }
    }
}

#[cfg(target_os = "macos")]
impl VideoOutput for WindowVideoOutput {
    #[allow(unsafe_code)]
    fn import(&self, frame: IoSurfaceVideoFrame) -> Result<DisplayImage> {
        let [width, height] = frame.size;
        let max_dim = self.device.limits().max_texture_dimension_2d;
        ensure!(
            width > 0 && height > 0 && width.max(height) <= max_dim,
            "video extent {}x{} exceeds device texture limit {max_dim}",
            width,
            height
        );
        let lease = frame.into_lease();
        let mtl_texture = {
            // SAFETY: Borrowing the Metal HAL device only to create a Metal texture backed by
            // `lease`'s pinned `IOSurface`; the HAL guard is dropped before `create_texture_from_hal`.
            let hal_device = unsafe { self.device.as_hal::<wgpu::hal::api::Metal>() }
                .context("macOS video output requires a Metal wgpu device")?;
            let mtl_device = hal_device.raw_device();
            // SAFETY: Valid non-zero 2D dimensions and `BGRA8Unorm` pixel format.
            let descriptor = unsafe {
                MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
                    MTLPixelFormat::BGRA8Unorm,
                    width as usize,
                    height as usize,
                    false,
                )
            };
            descriptor.setUsage(MTLTextureUsage::ShaderRead);
            // SAFETY: `lease.iosurface_ptr()` is a live `IOSurfaceRef` valid until `lease` drops.
            let iosurface = unsafe { &*lease.iosurface_ptr().as_ptr().cast::<IOSurfaceRef>() };
            mtl_device
                .newTextureWithDescriptor_iosurface_plane(&descriptor, iosurface, 0)
                .context("Metal failed to wrap IOSurface video plane")?
        };
        // SAFETY: `mtl_texture` is a newly created 2D `BGRA8Unorm` Metal texture backed by `lease`,
        // which stays alive inside the `DropCallback` until Metal/wgpu releases the HAL texture.
        let hal_texture = unsafe {
            wgpu::hal::metal::Device::texture_from_raw(
                mtl_texture,
                wgpu::TextureFormat::Bgra8Unorm,
                MTLTextureType::Type2D,
                1,
                1,
                wgpu::hal::CopyExtent {
                    width,
                    height,
                    depth: 1,
                },
                Some(Box::new(move || drop(lease))),
            )
        };
        // SAFETY: `hal_texture` matches the descriptor dimensions, format, and `TEXTURE_BINDING` usage.
        let texture = unsafe {
            self.device
                .create_texture_from_hal::<wgpu::hal::api::Metal>(
                    hal_texture,
                    &wgpu::TextureDescriptor {
                        label: Some("macOS IOSurface video frame"),
                        size: wgpu::Extent3d {
                            width,
                            height,
                            depth_or_array_layers: 1,
                        },
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: wgpu::TextureFormat::Bgra8Unorm,
                        usage: wgpu::TextureUsages::TEXTURE_BINDING,
                        view_formats: &[],
                    },
                    wgpu::TextureUses::RESOURCE,
                )
        };
        Ok(DisplayImage::Surface(Arc::new(WindowTexture {
            texture,
            device: self.device.clone(),
            queue: self.queue.clone(),
            thumbnail_pipeline: self.thumbnail_pipeline.clone(),
            pixels: OnceLock::new(),
        })))
    }
}

pub(crate) struct WindowTexture {
    pub(crate) texture: wgpu::Texture,
    pub(crate) device: wgpu::Device,
    queue: wgpu::Queue,
    pixels: OnceLock<Result<ImageAsset, String>>,
    thumbnail_pipeline: Arc<OnceLock<wgpu::ComputePipeline>>,
}

impl ImageSurface for WindowTexture {
    fn dimensions(&self) -> DeviceSize {
        DeviceSize {
            width: self.texture.width(),
            height: self.texture.height(),
        }
    }
    fn readback(&self) -> Result<&ImageAsset> {
        self.pixels
            .get_or_init(|| {
                self.download(self.dimensions())
                    .map_err(|e| format!("{e:#}"))
            })
            .as_ref()
            .map_err(|e| anyhow::anyhow!("{e}"))
    }

    fn readback_thumbnail(&self, size: DeviceSize) -> Result<Option<ImageAsset>> {
        ensure!(
            size.width > 0
                && size.height > 0
                && size.width <= self.texture.width()
                && size.height <= self.texture.height(),
            "invalid video thumbnail size"
        );
        self.download(size).map(Some)
    }
}

impl WindowTexture {
    fn thumbnail(&self, encoder: &mut wgpu::CommandEncoder, size: wgpu::Extent3d) -> wgpu::Texture {
        let pipeline = self.thumbnail_pipeline.get_or_init(|| {
            let module = self
                .device
                .create_shader_module(wgpu::include_wgsl!("thumbnail.wgsl"));
            self.device
                .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some("Video thumbnail"),
                    layout: None,
                    module: &module,
                    entry_point: Some("thumbnail"),
                    compilation_options: Default::default(),
                    cache: None,
                })
        });
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Video thumbnail"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let source = self.texture.create_view(&Default::default());
        let target = texture.create_view(&Default::default());
        let entries = [(0, &source), (1, &target)].map(|(binding, view)| wgpu::BindGroupEntry {
            binding,
            resource: wgpu::BindingResource::TextureView(view),
        });
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Video thumbnail"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &entries,
        });
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(size.width.div_ceil(8), size.height, 1);
        texture
    }

    fn download(&self, target: DeviceSize) -> Result<ImageAsset> {
        let size = wgpu::Extent3d {
            width: target.width,
            height: target.height,
            depth_or_array_layers: 1,
        };
        let readback = crate::readback::Readback::new(&self.device, size)?;
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let needs_convert = target != self.dimensions()
            || self.texture.format() != wgpu::TextureFormat::Rgba8Unorm
            || !self.texture.usage().contains(wgpu::TextureUsages::COPY_SRC);
        let converted = needs_convert.then(|| self.thumbnail(&mut encoder, size));
        let (send, recv) = mpsc::sync_channel(1);
        readback.copy(
            &mut encoder,
            converted.as_ref().unwrap_or(&self.texture),
            move |pixels| {
                let _ = send.send(pixels);
            },
        );
        let index = self.queue.submit([encoder.finish()]);
        self.device.poll(wgpu::PollType::Wait {
            submission_index: Some(index),
            timeout: None,
        })?;
        let pixels = recv.recv().context("video readback interrupted")??;
        ImageAsset::from_rgba8(size.width, size.height, pixels)
    }
}

#[cfg(test)]
#[path = "../../tests/unit/thumbnail.rs"]
mod tests;
