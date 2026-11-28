use super::{ChromaLocation, Nv12Converter, YuvMatrix, YuvRange};
use anyhow::{Context, Result, ensure};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use solor::{DisplayImage, ImageAsset, ImageSurface, platform::VideoOutput, raster::DeviceSize};
use solor_media_core::frame::DmaBufVideoFrame;
use std::sync::{Arc, Mutex, OnceLock, mpsc};

type ColorEncoding = (YuvMatrix, YuvRange, ChromaLocation);

/// Imports decoder frames on the worker using the window's queue.
pub struct WindowVideoOutput {
    device: wgpu::Device,
    queue: wgpu::Queue,
    modifiers: Arc<[u64]>,
    converters: Mutex<Vec<(ColorEncoding, Arc<Nv12Converter>)>>,
}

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
        }
    }
}

impl VideoOutput for WindowVideoOutput {
    fn modifiers(&self) -> &[u64] {
        &self.modifiers
    }

    #[allow(unsafe_code)]
    fn import(&self, frame: DmaBufVideoFrame) -> Result<DisplayImage> {
        let encoding = (frame.matrix, frame.range, frame.chroma);
        let image = frame.into_image();
        let [width, height] = image.size;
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
            converter.submit_dma_buf(&self.queue, image, &texture)?;
        }
        Ok(DisplayImage::Surface(Arc::new(WindowTexture {
            texture,
            device: self.device.clone(),
            queue: self.queue.clone(),
            pixels: OnceLock::new(),
        })))
    }
}

pub(crate) struct WindowTexture {
    pub(crate) texture: wgpu::Texture,
    pub(crate) device: wgpu::Device,
    queue: wgpu::Queue,
    pixels: OnceLock<Result<ImageAsset, String>>,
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
            .get_or_init(|| self.download().map_err(|e| format!("{e:#}")))
            .as_ref()
            .map_err(|e| anyhow::anyhow!("{e}"))
    }
}

impl WindowTexture {
    fn download(&self) -> Result<ImageAsset> {
        let size = self.texture.size();
        let row = size.width * 4;
        let pitch = row.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let bytes = u64::from(pitch) * u64::from(size.height);
        ensure!(
            bytes <= self.device.limits().max_buffer_size,
            "video readback exceeds the device buffer limit"
        );
        let staging = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Video readback"),
            size: bytes,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            self.texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &staging,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(pitch),
                    rows_per_image: None,
                },
            },
            size,
        );
        let (send, recv) = mpsc::sync_channel(1);
        encoder.map_buffer_on_submit(&staging, wgpu::MapMode::Read, .., move |result| {
            let _ = send.send(result);
        });
        let index = self.queue.submit([encoder.finish()]);
        self.device.poll(wgpu::PollType::Wait {
            submission_index: Some(index),
            timeout: None,
        })?;
        recv.recv().context("video readback interrupted")??;
        let mapped = staging.slice(..).get_mapped_range()?;
        let mut pixels = Vec::with_capacity(row as usize * size.height as usize);
        for line in mapped.chunks_exact(pitch as usize) {
            pixels.extend_from_slice(&line[..row as usize]);
        }
        ImageAsset::from_rgba8(size.width, size.height, pixels)
    }
}
