use super::{Recording, Renderer};
use anyhow::{Result, ensure};
use futures_channel::oneshot;
use solor::{
    ImageAsset, ViewFrame,
    raster::{DeviceSize, RasterScale},
};
use std::cell::RefCell;

pub(crate) struct Readback {
    buffer: wgpu::Buffer,
    row: usize,
    pitch: usize,
}

impl Readback {
    pub(crate) fn new(device: &wgpu::Device, size: wgpu::Extent3d) -> Result<Self> {
        let limits = device.limits();
        ensure!(
            (1..=limits.max_texture_dimension_2d).contains(&size.width)
                && (1..=limits.max_texture_dimension_2d).contains(&size.height),
            "readback dimensions outside device texture limits"
        );
        let row = u64::from(size.width) * 4;
        let pitch =
            u32::try_from(row.next_multiple_of(u64::from(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)))?;
        let bytes = u64::from(pitch) * u64::from(size.height);
        ensure!(
            bytes <= limits.max_buffer_size && usize::try_from(bytes).is_ok(),
            "readback exceeds the buffer limit"
        );
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Solor pixel readback"),
            size: bytes,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        Ok(Self {
            buffer,
            row: row as usize,
            pitch: pitch as usize,
        })
    }

    pub(crate) fn copy(
        self,
        encoder: &mut wgpu::CommandEncoder,
        texture: &wgpu::Texture,
        complete: impl FnOnce(Result<Vec<u8>>) + wgpu::WasmNotSend + 'static,
    ) {
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &self.buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.pitch as u32),
                    rows_per_image: None,
                },
            },
            texture.size(),
        );
        let buffer = self.buffer.clone();
        let bgra = texture.format() == wgpu::TextureFormat::Bgra8Unorm;
        encoder.map_buffer_on_submit(&buffer, wgpu::MapMode::Read, .., move |mapped| {
            complete(
                mapped
                    .map_err(anyhow::Error::from)
                    .and_then(|()| self.pixels(bgra)),
            );
        });
    }

    fn pixels(self, bgra: bool) -> Result<Vec<u8>> {
        let mapped = self.buffer.slice(..).get_mapped_range()?;
        let mut pixels = Vec::with_capacity(mapped.len() / self.pitch * self.row);
        for line in mapped.chunks_exact(self.pitch) {
            pixels.extend_from_slice(&line[..self.row]);
        }
        drop(mapped);
        self.buffer.unmap();
        if bgra {
            for pixel in pixels.as_chunks_mut::<4>().0 {
                pixel.swap(0, 2);
            }
        }
        Ok(pixels)
    }
}

impl Renderer {
    fn capture_texture(&self, extent: wgpu::Extent3d, extra: wgpu::TextureUsages) -> wgpu::Texture {
        self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Solor frame capture"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.format,
            usage: wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::RENDER_ATTACHMENT | extra,
            view_formats: &[],
        })
    }

    /// Submits an offscreen frame and delivers tightly packed, top-down premultiplied
    /// sRGB RGBA8 pixels to the callback. Size is in device pixels.
    /// Native hosts drive completion by polling the device; browsers drive it automatically.
    /// A submission error is returned directly, before the callback is registered.
    pub fn capture(
        &mut self,
        frame: &ViewFrame,
        size: DeviceSize,
        scale: RasterScale,
        clear: wgpu::Color,
        complete: impl FnOnce(Result<Vec<u8>>) + wgpu::WasmNotSend + 'static,
    ) -> Result<wgpu::SubmissionIndex> {
        ensure!(scale.0.is_finite() && scale.0 > 0., "invalid raster scale");
        let extent = wgpu::Extent3d {
            width: size.width,
            height: size.height,
            depth_or_array_layers: 1,
        };
        let readback = Readback::new(&self.device, extent)?;
        let texture = self.capture_texture(extent, wgpu::TextureUsages::empty());
        let timer = frame.submission_timer();
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let sample = self.begin_timing(&mut encoder, frame);
        self.record(
            Recording::Immediate(&mut encoder),
            frame,
            &texture.create_view(&Default::default()),
            size,
            scale,
            wgpu::LoadOp::Clear(clear),
        )?;
        readback.copy(&mut encoder, &texture, complete);
        Ok(self.submit(encoder, timer, sample))
    }
}

type Request = oneshot::Sender<Result<ImageAsset>>;

#[derive(Default)]
pub(super) struct WindowCaptures(RefCell<Vec<Request>>);

impl WindowCaptures {
    pub(super) fn request(&self) -> oneshot::Receiver<Result<ImageAsset>> {
        let (send, recv) = oneshot::channel();
        let mut requests = self.0.borrow_mut();
        requests.retain(|r| !r.is_canceled());
        requests.push(send);
        recv
    }

    pub(super) fn reset(&self) {
        drop(self.0.take());
    }

    pub(super) fn has_pending(&self) -> bool {
        let mut requests = self.0.borrow_mut();
        requests.retain(|r| !r.is_canceled());
        !requests.is_empty()
    }

    pub(super) fn begin<'a>(
        &self,
        renderer: &Renderer,
        surface: &'a wgpu::TextureView,
        size: DeviceSize,
    ) -> Option<WindowCapture<'a>> {
        let mut requests = self.0.take();
        requests.retain(|r| !r.is_canceled());
        if requests.is_empty() {
            return None;
        }
        let extent = wgpu::Extent3d {
            width: size.width,
            height: size.height,
            depth_or_array_layers: 1,
        };
        let readback = match Readback::new(&renderer.device, extent) {
            Ok(readback) => readback,
            Err(error) => {
                deliver(requests, Err(error));
                return None;
            }
        };
        let texture = surface.texture();
        let direct =
            texture.usage().contains(wgpu::TextureUsages::COPY_SRC) && texture.size() == extent;
        let intermediate = (!direct).then(|| {
            renderer
                .capture_texture(extent, wgpu::TextureUsages::TEXTURE_BINDING)
                .create_view(&Default::default())
        });
        Some(WindowCapture {
            surface,
            intermediate,
            readback,
            requests,
            size,
        })
    }
}

fn deliver(requests: Vec<Request>, image: Result<ImageAsset>) {
    for request in requests {
        let _ = request.send(
            image
                .as_ref()
                .cloned()
                .map_err(|err| anyhow::anyhow!("{err:#}")),
        );
    }
}

pub(super) struct WindowCapture<'a> {
    surface: &'a wgpu::TextureView,
    intermediate: Option<wgpu::TextureView>,
    readback: Readback,
    requests: Vec<Request>,
    size: DeviceSize,
}

impl WindowCapture<'_> {
    pub(super) fn target(&self) -> &wgpu::TextureView {
        self.intermediate.as_ref().unwrap_or(self.surface)
    }

    pub(super) fn finish(
        self,
        renderer: &Renderer,
        mut encoder: wgpu::CommandEncoder,
        timer: solor::platform::SubmissionTimer<'_>,
    ) {
        let Self {
            surface,
            intermediate,
            readback,
            requests,
            size,
        } = self;
        let target = if let Some(view) = &intermediate {
            renderer
                .capture_blit
                .get_or_init(|| wgpu::util::TextureBlitter::new(&renderer.device, renderer.format))
                .copy(&renderer.device, &mut encoder, view, surface);
            view
        } else {
            surface
        };
        let complete = move |pixels: Result<Vec<u8>>| {
            deliver(
                requests,
                pixels.and_then(|rgba| {
                    ImageAsset::from_premultiplied_rgba8(size.width, size.height, rgba)
                }),
            );
        };
        #[cfg(target_arch = "wasm32")]
        {
            readback.copy(&mut encoder, target.texture(), complete);
            renderer.submit(encoder, timer, None);
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            // Another submission can run the map callback before our poll returns.
            // Release the worker's device reference before waking the window owner.
            let (send, recv) = std::sync::mpsc::sync_channel(1);
            readback.copy(&mut encoder, target.texture(), move |pixels| {
                let _ = send.send(pixels);
            });
            let submission = renderer.submit(encoder, timer, None);
            let device = renderer.device.clone();
            solor_io::IoExecutor::default().dispatch(move || {
                let result = device.poll(wgpu::PollType::Wait {
                    submission_index: Some(submission),
                    timeout: None,
                });
                drop(device);
                complete(
                    result
                        .map_err(anyhow::Error::from)
                        .and_then(|_| recv.recv()?),
                );
            });
        }
    }
}
