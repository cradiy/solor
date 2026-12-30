use crate::presentation::Frame;
use anyhow::{Context, Result, bail, ensure};
use solor::{ViewFrame, layout::Size, platform::WindowBackground, raster::RasterScale};
use solor_render_gpu::{GpuRenderHooks, Renderer, WindowGpuContext};
use std::rc::Rc;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use web_sys::HtmlCanvasElement;
use wgpu::CurrentSurfaceTexture as Acquisition;

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8Unorm;

pub(super) struct Startup {
    adapter: wgpu::Adapter,
    instance: wgpu::Instance,
    device: wgpu::Device,
    queue: wgpu::Queue,
    renderer: Renderer,
}

impl Startup {
    pub(super) async fn new(requirements: &solor_render_gpu::GpuRequirements) -> Result<Self> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::BROWSER_WEBGPU,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await
            .context("browser WebGPU adapter unavailable")?;
        ensure!(
            adapter.get_info().device_type != wgpu::DeviceType::Cpu,
            "browser WebGPU adapter is software-only"
        );
        let (device, queue) = adapter
            .request_device(&requirements.device_descriptor(&adapter)?)
            .await
            .context("could not initialize the browser WebGPU device")?;

        // Validate the renderer before acquiring a context on the visible canvas.
        let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let renderer = Renderer::new(&device, &queue, FORMAT);
        if let Some(error) = validation.pop().await {
            bail!("could not initialize WebGPU pipelines: {error}");
        }
        Ok(Self {
            adapter,
            instance,
            device,
            queue,
            renderer: renderer?,
        })
    }

    pub(super) fn attach(
        self,
        canvas: HtmlCanvasElement,
        background: WindowBackground,
        hooks: Rc<GpuRenderHooks>,
        wake: std::task::Waker,
    ) -> Result<Presenter> {
        let surface = self
            .instance
            .create_surface(wgpu::SurfaceTarget::Canvas(canvas))?;
        let (alpha_mode, clear) = match background {
            WindowBackground::Opaque => (wgpu::CompositeAlphaMode::Opaque, wgpu::Color::WHITE),
            WindowBackground::Transparent => (
                wgpu::CompositeAlphaMode::PreMultiplied,
                wgpu::Color::TRANSPARENT,
            ),
        };
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format: FORMAT,
            color_space: wgpu::SurfaceColorSpace::Srgb,
            width: 1,
            height: 1,
            present_mode: wgpu::PresentMode::Fifo,
            desired_maximum_frame_latency: 2,
            alpha_mode,
            view_formats: Vec::new(),
        };
        let failed = Arc::new(AtomicBool::new(false));
        let watch = solor_render_gpu::GpuDeviceWatch::new(&self.device, wake);
        let device_error = failed.clone();
        self.device.on_uncaptured_error(Arc::new(move |error| {
            device_error.store(true, Ordering::Relaxed);
            log::error!("WebGPU rendering failed: {error}");
        }));
        let renderer = hooks.bind_renderer(self.renderer);
        hooks.attach(
            WindowGpuContext {
                adapter: self.adapter,
                device: self.device.clone(),
                queue: self.queue.clone(),
                format: FORMAT,
            },
            watch.clone(),
        );
        Ok(Presenter {
            watch,
            hooks,
            surface,
            config,
            configured: false,
            device: self.device,
            queue: self.queue,
            renderer,
            clear,
            failed,
        })
    }
}

pub(super) struct Presenter {
    pub(super) watch: solor_render_gpu::GpuDeviceWatch,
    hooks: Rc<GpuRenderHooks>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    configured: bool,
    device: wgpu::Device,
    queue: wgpu::Queue,
    pub(super) renderer: Rc<std::cell::RefCell<Renderer>>,
    clear: wgpu::Color,
    failed: Arc<AtomicBool>,
}

impl Presenter {
    pub(super) fn render(
        &mut self,
        frame: ViewFrame,
        size: Size,
        scale: RasterScale,
    ) -> Result<Frame> {
        if self.watch.is_lost() {
            return Ok(Frame::Retry);
        }
        ensure!(
            !self.failed.load(Ordering::Relaxed),
            "WebGPU device is unavailable"
        );
        let max_size = f64::from(self.device.limits().max_texture_dimension_2d);
        let logical_extent = f64::from(size.width).max(f64::from(size.height));
        let scale = RasterScale(scale.0.min(max_size / logical_extent));
        let size = scale.buffer_size(size)?;
        if !self.configured || (self.config.width, self.config.height) != (size.width, size.height)
        {
            self.config.width = size.width;
            self.config.height = size.height;
            self.surface.configure(&self.device, &self.config);
            self.configured = true;
        }
        let texture = match self.surface.get_current_texture() {
            _ if self.watch.is_lost() => return Ok(Frame::Retry),
            Acquisition::Success(texture) => texture,
            Acquisition::Suboptimal(texture) => {
                self.configured = false;
                texture
            }
            Acquisition::Outdated => {
                self.configured = false;
                return Ok(Frame::Retry);
            }
            Acquisition::Timeout | Acquisition::Occluded => return Ok(Frame::Retry),
            Acquisition::Lost => bail!("the WebGPU canvas surface was lost"),
            Acquisition::Validation => bail!("could not acquire the WebGPU canvas texture"),
        };
        let drawn = self.hooks.draw(
            &mut *self.renderer.try_borrow_mut()?,
            &frame,
            &texture.texture.create_view(&Default::default()),
            size,
            scale,
            self.clear,
        );
        if self.watch.is_lost() {
            return Ok(Frame::Retry);
        }
        drawn?;
        self.queue.present(texture);
        Ok(Frame::Presented {
            animate: frame.requests_animation_frame(),
        })
    }
}
