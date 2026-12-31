#[cfg(target_os = "linux")]
use super::{ChromaLocation, Nv12Converter, YuvMatrix, YuvRange};
#[cfg(any(target_os = "macos", target_os = "ios"))]
use anyhow::Context;
use anyhow::{Result, ensure};
#[cfg(any(target_os = "macos", target_os = "ios"))]
use objc2_io_surface::IOSurfaceRef;
#[cfg(any(target_os = "macos", target_os = "ios"))]
use objc2_metal::{
    MTLDevice, MTLPixelFormat, MTLTextureDescriptor, MTLTextureType, MTLTextureUsage,
};
#[cfg(target_os = "linux")]
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use solor::{DisplayImage, platform::VideoOutput};
#[cfg(target_os = "linux")]
use solor_media_core::frame::DmaBufVideoFrame;
#[cfg(any(target_os = "macos", target_os = "ios"))]
use solor_media_core::frame::IoSurfaceVideoFrame;
#[cfg(target_os = "linux")]
use std::sync::Mutex;
use std::sync::{Arc, OnceLock};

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
        Ok(crate::GpuTextureSurface::with_pipeline(
            &self.device,
            &self.queue,
            texture,
            self.thumbnail_pipeline.clone(),
        )
        .into())
    }
}

/// Imports Apple `IOSurface` video frames onto the window's Metal device without CPU copies.
#[cfg(any(target_os = "macos", target_os = "ios"))]
pub struct WindowVideoOutput {
    device: wgpu::Device,
    queue: wgpu::Queue,
    thumbnail_pipeline: Arc<OnceLock<wgpu::ComputePipeline>>,
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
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

#[cfg(any(target_os = "macos", target_os = "ios"))]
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
                .context("Apple video output requires a Metal wgpu device")?;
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
                        label: Some("Apple IOSurface video frame"),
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
        Ok(crate::GpuTextureSurface::with_pipeline(
            &self.device,
            &self.queue,
            texture,
            self.thumbnail_pipeline.clone(),
        )
        .into())
    }
}
