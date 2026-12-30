use std::{
    cell::{OnceCell, RefCell},
    collections::HashMap,
    rc::Rc,
    task::Waker,
};

use anyhow::{Context, Result, bail, ensure};
use solor::{
    Render, Ui, ViewFrame,
    layout::Size,
    platform::{
        GpuMemoryPolicy, Presentation, UiWindow, ViewRenderer, WindowBackground, WindowHandle,
        WindowOptions,
    },
    raster::{DeviceSize, RasterScale},
};
use solor_render_gpu::{
    GpuDeviceWatch, GpuRenderHooks, GpuRequirements, PresentedFrame, Renderer, SharedPipelines,
    WindowGpuContext,
};
use wgpu::{CurrentSurfaceTexture as Acquisition, rwh::WindowsDisplayHandle};

use super::{Repaint, Submission, SurfaceLimit, Target, Window, WindowsApplication};

impl WindowsApplication {
    /// Configures the device shared by GPU windows. CPU-only sessions do not open a device.
    pub fn run_with_gpu(
        policy: GpuMemoryPolicy,
        requirements: GpuRequirements,
        setup: impl FnOnce(Self) -> Result<()>,
    ) -> Result<()> {
        Self::run_inner(
            Shared {
                policy,
                requirements,
                ..Default::default()
            },
            setup,
        )
    }

    /// Opens a DX12 window in the same event loop as CPU windows.
    pub fn build_gpu_window<R: Render>(
        &self,
        mut options: WindowOptions<'_>,
        ui: Ui,
        root: impl FnOnce(WindowHandle) -> R,
    ) -> Result<WindowHandle> {
        options.cpu_pixel_budget = None;
        self.open::<Presenter>(options, super::Role::Window, gpu_builder(ui, root))
    }

    /// Opens an anchored popup on the application's DX12 device.
    pub fn build_gpu_popup<R: Render>(
        &self,
        options: solor::platform::PopupOptions,
        ui: Ui,
        root: impl FnOnce(WindowHandle) -> R,
    ) -> Result<WindowHandle> {
        self.open_popup::<Presenter>(options, gpu_builder(ui, root))
    }
}

fn gpu_builder<R: Render>(
    mut ui: Ui,
    root: impl FnOnce(WindowHandle) -> R,
) -> impl FnOnce(
    &Rc<Window>,
    &super::Runtime,
) -> Result<Box<dyn solor::platform::WindowHandler<Presenter>>> {
    ui.set_system_font_provider(crate::system_ui_font);
    move |window, runtime| {
        let handle = window.handle();
        handle.attach_text_shaper(ui.text_shaper());
        let hooks = GpuRenderHooks::new(move || handle.request_redraw());
        window.gpu_hooks.get_or_init(|| Rc::downgrade(&hooks));
        let presenter = Presenter::new(window.clone(), runtime.gpu.clone(), hooks)?;
        Ok(Box::new(UiWindow::with_renderer(
            ui,
            root(window.handle()),
            presenter,
        )?))
    }
}

#[derive(Default)]
pub(super) struct Shared {
    policy: GpuMemoryPolicy,
    requirements: GpuRequirements,
    instance: OnceCell<wgpu::Instance>,
    hardware: RefCell<Option<Rc<Hardware>>>,
}

struct Hardware {
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
    watch: GpuDeviceWatch,
    pipelines: RefCell<HashMap<wgpu::TextureFormat, SharedPipelines>>,
}

impl Hardware {
    fn pipelines(&self, format: wgpu::TextureFormat) -> Result<SharedPipelines> {
        let mut cache = self.pipelines.borrow_mut();
        if let Some(existing) = cache.get(&format) {
            return Ok(existing.clone());
        }
        let created = SharedPipelines::new(&self.device, format)?;
        cache.insert(format, created.clone());
        Ok(created)
    }
}

impl Shared {
    fn instance(&self) -> &wgpu::Instance {
        self.instance.get_or_init(|| {
            let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
            descriptor.backends = wgpu::Backends::DX12;
            descriptor.backend_options.dx12.presentation_system =
                wgpu::Dx12SwapchainKind::DxgiFromVisual;
            wgpu::Instance::new(descriptor)
        })
    }

    fn hardware(&self, surface: &wgpu::Surface<'_>, waker: &Waker) -> Result<Rc<Hardware>> {
        let mut slot = self.hardware.borrow_mut();
        if let Some(hardware) = slot.as_ref().filter(|gpu| !gpu.watch.is_lost()) {
            return Ok(hardware.clone());
        }
        let adapter = pollster::block_on(self.requirements.request_adapter(
            self.instance(),
            wgpu::Backends::DX12,
            Some(surface),
        ))
        .context("selecting a DX12 adapter")?;
        let mut descriptor = self.requirements.device_descriptor(&adapter)?;
        descriptor.memory_hints = match self.policy {
            GpuMemoryPolicy::Performance => wgpu::MemoryHints::Performance,
            GpuMemoryPolicy::MemoryUsage => wgpu::MemoryHints::MemoryUsage,
        };
        let (device, queue) = pollster::block_on(adapter.request_device(&descriptor))?;
        let watch = GpuDeviceWatch::new(&device, waker.clone());
        let hardware = Rc::new(Hardware {
            adapter,
            device,
            queue,
            watch,
            pipelines: RefCell::default(),
        });
        *slot = Some(hardware.clone());
        Ok(hardware)
    }
}

struct Presenter {
    surface: wgpu::Surface<'static>,
    window: Rc<Window>,
    shared: Rc<Shared>,
    hardware: Rc<Hardware>,
    hooks: Rc<GpuRenderHooks>,
    renderer: Rc<RefCell<Renderer>>,
    config: wgpu::SurfaceConfiguration,
    configured: bool,
    mailbox: bool,
    presented: PresentedFrame,
}

enum Frame {
    Ready(wgpu::Queue, wgpu::SurfaceTexture, bool),
    Skipped { animate: bool },
    Retry,
    Deferred,
}

impl Presentation for Presenter {
    type Frame<'a> = Frame;
}

impl Target for Presenter {
    const DIRECT_COMPOSITION: bool = true;

    fn submit(_: &Window, frame: Frame, _: DeviceSize, _: Option<Repaint>) -> Result<Submission> {
        Ok(match frame {
            Frame::Ready(queue, texture, animate) => {
                queue.present(texture);
                Submission::Complete {
                    callback: animate,
                    submitted: true,
                }
            }
            Frame::Skipped { animate } => Submission::Complete {
                callback: animate,
                submitted: false,
            },
            Frame::Retry => Submission::Retry,
            Frame::Deferred => Submission::Deferred,
        })
    }
}

impl Presenter {
    #[allow(unsafe_code)]
    fn surface(shared: &Shared, window: &Window) -> Result<wgpu::Surface<'static>> {
        let handle = window
            .native
            .window_handle()
            .context("invalid Win32 window")?;
        // SAFETY: This HWND belongs to the UI thread. Presenter retains its Window
        // and drops the surface before the last reference can destroy the HWND.
        Ok(unsafe {
            shared
                .instance()
                .create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
                    raw_display_handle: Some(WindowsDisplayHandle::new().into()),
                    raw_window_handle: handle.as_raw(),
                })?
        })
    }

    fn new(window: Rc<Window>, shared: Rc<Shared>, hooks: Rc<GpuRenderHooks>) -> Result<Self> {
        let surface = Self::surface(&shared, &window)?;
        let hardware = shared.hardware(&surface, &window.waker)?;
        let adapter = &hardware.adapter;
        let caps = surface.get_capabilities(adapter);
        let mut config = surface
            .get_default_config(adapter, 1, 1)
            .context("DX12 adapter cannot present to this window")?;
        config.format = caps
            .formats
            .into_iter()
            .find(|format| {
                matches!(
                    format,
                    wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Rgba8Unorm
                )
            })
            .context("DX12 surface has no supported color format")?;
        config.alpha_mode = match window.native.background {
            WindowBackground::Opaque => wgpu::CompositeAlphaMode::Opaque,
            WindowBackground::Transparent => wgpu::CompositeAlphaMode::PreMultiplied,
        };
        ensure!(
            caps.alpha_modes.contains(&config.alpha_mode),
            "DX12 surface does not support the requested window transparency"
        );
        let mailbox = caps.present_modes.contains(&wgpu::PresentMode::Mailbox);
        let internal = hardware
            .device
            .push_error_scope(wgpu::ErrorFilter::Internal);
        let validation = hardware
            .device
            .push_error_scope(wgpu::ErrorFilter::Validation);
        let renderer = Renderer::with_pipelines(
            &hardware.device,
            &hardware.queue,
            hardware.pipelines(config.format)?,
        );
        let error = pollster::block_on(validation.pop()).or(pollster::block_on(internal.pop()));
        if let Some(error) = error {
            return Err(error).context("creating Solor DX12 pipelines");
        }
        let renderer = hooks.bind_renderer(renderer);
        window.surface_limit.set(Some(SurfaceLimit::Dimension(
            hardware.device.limits().max_texture_dimension_2d,
        )));
        hooks.attach(
            WindowGpuContext {
                adapter: adapter.clone(),
                device: hardware.device.clone(),
                queue: hardware.queue.clone(),
                format: config.format,
            },
            hardware.watch.clone(),
        );
        Ok(Self {
            surface,
            window,
            shared,
            hardware,
            hooks,
            renderer,
            config,
            configured: false,
            mailbox,
            presented: PresentedFrame::default(),
        })
    }
}

impl ViewRenderer for Presenter {
    type Target = Self;

    fn has_svg_raster(&self, raster: &solor::raster::svg::SvgRaster, mask: bool) -> bool {
        self.renderer
            .try_borrow()
            .is_ok_and(|r| r.has_svg_raster(raster, mask))
    }

    fn render(
        &mut self,
        frame: ViewFrame,
        size: Size,
        scale: RasterScale,
        reset: bool,
    ) -> Result<Frame> {
        if self.hardware.watch.is_lost() {
            self.hooks.detach_lost();
            *self = Self::new(self.window.clone(), self.shared.clone(), self.hooks.clone())?;
            if let Some(output) = self.hooks.video_output() {
                let listeners = self.window.video_listeners.borrow().clone();
                for listener in listeners.into_iter().filter_map(|weak| weak.upgrade()) {
                    listener(output.clone());
                }
            }
        }
        let size = scale.buffer_size(size)?;
        let gpu = &self.hardware;
        let clear = match self.window.native.background {
            WindowBackground::Opaque => wgpu::Color::WHITE,
            WindowBackground::Transparent => wgpu::Color::TRANSPARENT,
        };
        let mode = if self.mailbox && self.window.schedule.get().interval().is_some() {
            wgpu::PresentMode::Mailbox
        } else {
            wgpu::PresentMode::Fifo
        };
        let reconfigure = !self.configured
            || self.config.width != size.width
            || self.config.height != size.height
            || self.config.present_mode != mode;
        if !reconfigure {
            let renderer = self.renderer.try_borrow()?;
            if self.presented.is_unchanged(
                &frame,
                size,
                scale,
                clear,
                reset,
                &self.hooks,
                &renderer,
            ) {
                return Ok(Frame::Skipped {
                    animate: frame.requests_animation_frame(),
                });
            }
        } else {
            // A replacement device may have a lower limit than the lost one.
            if !self.window.fits_surface(size) {
                return Ok(Frame::Deferred);
            }
            self.presented.invalidate();
            self.config.width = size.width;
            self.config.height = size.height;
            self.config.present_mode = mode;
            self.surface.configure(&gpu.device, &self.config);
            self.configured = true;
        }
        let texture = match self.surface.get_current_texture() {
            _ if gpu.watch.is_lost() => {
                self.presented.invalidate();
                return Ok(Frame::Retry);
            }
            Acquisition::Success(texture) => texture,
            Acquisition::Suboptimal(texture) => {
                self.configured = false;
                self.presented.invalidate();
                texture
            }
            Acquisition::Lost => {
                self.surface = Self::surface(&self.shared, &self.window)?;
                self.configured = false;
                self.presented.invalidate();
                return Ok(Frame::Retry);
            }
            Acquisition::Outdated => {
                self.configured = false;
                self.presented.invalidate();
                return Ok(Frame::Retry);
            }
            Acquisition::Timeout => return Ok(Frame::Retry),
            Acquisition::Occluded => return Ok(Frame::Deferred),
            Acquisition::Validation => bail!("DX12 surface acquisition failed validation"),
        };
        let drawn = self.hooks.draw(
            &mut *self.renderer.try_borrow_mut()?,
            &frame,
            &texture.texture.create_view(&Default::default()),
            size,
            scale,
            clear,
        );
        if gpu.watch.is_lost() {
            self.presented.invalidate();
            return Ok(Frame::Retry);
        }
        drawn?;
        let animate = frame.requests_animation_frame();
        if self.configured {
            self.presented
                .record(frame, size, scale, clear, &self.hooks);
        }
        Ok(Frame::Ready(gpu.queue.clone(), texture, animate))
    }

    fn trim_idle(&mut self) {
        if let Ok(mut renderer) = self.renderer.try_borrow_mut() {
            renderer.trim_idle_targets();
        }
    }

    fn trim_hidden(&mut self) {
        self.presented.invalidate();
        if let Ok(mut renderer) = self.renderer.try_borrow_mut() {
            renderer.trim_cache();
        }
    }
}
