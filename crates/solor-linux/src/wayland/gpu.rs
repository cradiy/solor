//! Wayland GPU presentation built on `wgpu`.
//!
//! By default, Linux GPU initialization creates a [`wgpu::Backends::VULKAN`]-only
//! instance first and returns immediately once a hardware Vulkan adapter is found,
//! avoiding loading EGL/OpenGL driver libraries unnecessarily. It falls back to a
//! [`wgpu::Backends::GL`] instance only when Vulkan cannot provide a hardware adapter.
//!
//! Callers can override backend selection via `WGPU_BACKEND`. Avoiding software Vulkan
//! ICDs (such as Mesa `lavapipe` / `libLLVM`) is left to the Vulkan Loader environment
//! (for example `VK_LOADER_DRIVERS_DISABLE=*lvp*` on Vulkan Loader 1.3+) rather than
//! hardcoding vendor ICD paths or mutating process-wide environment variables.
use anyhow::{Context, Result, bail};
use smallvec::SmallVec;
use solor::{
    ViewFrame,
    layout::Size,
    platform::{FramePacing, GpuMemoryPolicy, Presentation, ViewRenderer, WindowBackground},
    raster::RasterScale,
};
use solor_render_gpu::{
    GpuDeviceWatch, GpuRenderHooks, GpuRequirements, PresentedFrame, Renderer, SharedPipelines,
    WindowGpuContext,
};
use std::{cell::RefCell, collections::HashMap, ptr::NonNull, rc::Rc, sync::Arc};
use wayland_client::{Proxy, backend::Backend, protocol::wl_surface::WlSurface};
use wgpu::{
    CurrentSurfaceTexture as Acquisition,
    rwh::{
        DisplayHandle, HandleError, HasDisplayHandle, WaylandDisplayHandle, WaylandWindowHandle,
    },
};

pub(super) enum GpuOutput {
    Present(wgpu::Queue, wgpu::SurfaceTexture, bool),
    Skipped { animate: bool },
    Retry,
}

pub(super) struct Native;
impl Presentation for Native {
    type Frame<'a> = GpuOutput;
}

struct Initialized {
    watch: GpuDeviceWatch,
    instance: wgpu::Instance,
    hardware: Rc<Hardware>,
}

pub(super) struct GpuContext {
    wake: std::task::Waker,
    requirements: GpuRequirements,
    memory_policy: GpuMemoryPolicy,
    initialized: Option<Initialized>,
}
impl GpuContext {
    pub(super) fn new(
        memory_policy: GpuMemoryPolicy,
        requirements: GpuRequirements,
        wake: std::task::Waker,
    ) -> Self {
        Self {
            wake,
            requirements,
            memory_policy,
            initialized: None,
        }
    }
}

#[derive(Debug)]
struct WaylandDisplay(Backend);

#[allow(unsafe_code)]
impl HasDisplayHandle for WaylandDisplay {
    fn display_handle(&self) -> std::result::Result<DisplayHandle<'_>, HandleError> {
        let display = NonNull::new(self.0.display_ptr().cast()).ok_or(HandleError::Unavailable)?;
        // SAFETY: `self.0` keeps the Wayland client connection alive for the borrow
        // lifetime `'self` of the returned `DisplayHandle<'_>`.
        Ok(unsafe { DisplayHandle::borrow_raw(WaylandDisplayHandle::new(display).into()) })
    }
}

fn probe_order(env_backends: Option<wgpu::Backends>) -> SmallVec<[wgpu::Backends; 2]> {
    match env_backends {
        Some(backends) if !backends.is_empty() => SmallVec::from_slice(&[backends]),
        _ => SmallVec::from_slice(&[wgpu::Backends::VULKAN, wgpu::Backends::GL]),
    }
}

fn is_hardware_adapter(device_type: wgpu::DeviceType) -> bool {
    !matches!(device_type, wgpu::DeviceType::Cpu)
}

fn select_backend<T, E, F>(
    candidates: &[wgpu::Backends],
    mut probe: F,
) -> std::result::Result<(wgpu::Backends, T), E>
where
    F: FnMut(wgpu::Backends) -> std::result::Result<(T, wgpu::DeviceType), E>,
{
    let mut software_fallback: Option<(wgpu::Backends, T)> = None;
    let mut last_error: Option<E> = None;

    for &backends in candidates {
        match probe(backends) {
            Ok((candidate, device_type)) => {
                if is_hardware_adapter(device_type) {
                    return Ok((backends, candidate));
                }
                if software_fallback.is_none() {
                    software_fallback = Some((backends, candidate));
                }
            }
            Err(error) => {
                last_error = Some(error);
            }
        }
    }

    if let Some(fallback) = software_fallback {
        return Ok(fallback);
    }
    Err(last_error.expect("probe_order always yields at least one backend"))
}

fn instance_for_backends(backends: wgpu::Backends, connection: &Backend) -> wgpu::Instance {
    let mut descriptor = if backends.contains(wgpu::Backends::GL) {
        wgpu::InstanceDescriptor::new_with_display_handle(Box::new(WaylandDisplay(
            connection.clone(),
        )))
    } else {
        wgpu::InstanceDescriptor::new_without_display_handle()
    };
    descriptor.backends = backends;
    wgpu::Instance::new(descriptor)
}

struct Hardware {
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
    nv12_modifiers: Arc<[u64]>,
    pipelines: RefCell<HashMap<wgpu::TextureFormat, SharedPipelines>>,
}

impl Hardware {
    fn new(adapter: wgpu::Adapter, descriptor: wgpu::DeviceDescriptor<'_>) -> Result<Self> {
        match open_for_video(&adapter, &descriptor) {
            Ok(Some(hardware)) => return Ok(hardware),
            Ok(None) => {}
            Err(error) => log::warn!("Could not enable native NV12 import: {error:#}"),
        }
        let (device, queue) = pollster::block_on(adapter.request_device(&descriptor))?;
        Ok(Self {
            adapter,
            device,
            queue,
            nv12_modifiers: Arc::default(),
            pipelines: RefCell::default(),
        })
    }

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

#[allow(unsafe_code)]
fn open_for_video(
    adapter: &wgpu::Adapter,
    descriptor: &wgpu::DeviceDescriptor<'_>,
) -> Result<Option<Hardware>> {
    let modifiers: Arc<[u64]> = solor_render_gpu::dma_buf::nv12_modifiers(adapter)?
        .into_iter()
        .filter(|layout| layout.plane_count == 2)
        .map(|layout| layout.modifier)
        .collect();
    if modifiers.is_empty() {
        return Ok(None);
    }
    let mut descriptor = descriptor.clone();
    descriptor.required_features |=
        wgpu::Features::TEXTURE_FORMAT_NV12 | wgpu::Features::VULKAN_EXTERNAL_MEMORY_DMA_BUF;
    anyhow::ensure!(
        descriptor.required_limits.check_limits(&adapter.limits()),
        "adapter limits do not satisfy the window device requirements"
    );
    // SAFETY: nv12_modifiers checked the features and foreign queue extension
    // on this Vulkan adapter. The same descriptor is used to open and wrap it.
    unsafe {
        let hal = adapter
            .as_hal::<wgpu::hal::api::Vulkan>()
            .context("expected Vulkan adapter")?;
        let opened = hal.open_with_callback(
            descriptor.required_features,
            &descriptor.required_limits,
            &descriptor.memory_hints,
            Some(Box::new(|args| {
                let foreign = c"VK_EXT_queue_family_foreign";
                if !args.extensions.contains(&foreign) {
                    args.extensions.push(foreign);
                }
            })),
        )?;
        drop(hal);
        let (device, queue) =
            adapter.create_device_from_hal::<wgpu::hal::api::Vulkan>(opened, &descriptor)?;
        Ok(Some(Hardware {
            adapter: adapter.clone(),
            device,
            queue,
            nv12_modifiers: modifiers,
            pipelines: RefCell::default(),
        }))
    }
}

pub(super) struct Presenter {
    surface: wgpu::Surface<'static>,
    instance: wgpu::Instance,
    window: WlSurface,
    connection: Backend,
    config: wgpu::SurfaceConfiguration,
    configured: bool,
    hardware: Rc<Hardware>,
    fills: Rc<std::cell::RefCell<Renderer>>,
    pub(super) hooks: Rc<GpuRenderHooks>,
    watch: GpuDeviceWatch,
    pacing: FramePacing,
    mailbox: bool,
    clear: wgpu::Color,
    presented: PresentedFrame,
}

#[allow(unsafe_code)]
fn native_surface(
    instance: &wgpu::Instance,
    window: &WlSurface,
    connection: &Backend,
) -> Result<wgpu::Surface<'static>> {
    let display =
        NonNull::new(connection.display_ptr().cast()).context("Wayland connection closed")?;
    let surface = NonNull::new(window.id().as_ptr().cast()).context("Wayland window closed")?;
    // SAFETY: Both pointers come from this live system-backend proxy. Presenter keeps
    // the connection alive and drops the WSI surface before Window destroys wl_surface.
    Ok(unsafe {
        instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
            raw_display_handle: Some(WaylandDisplayHandle::new(display).into()),
            raw_window_handle: WaylandWindowHandle::new(surface).into(),
        })?
    })
}

impl Presenter {
    fn present_mode(mailbox: bool, pacing: FramePacing) -> wgpu::PresentMode {
        if mailbox && pacing.interval().is_some() {
            wgpu::PresentMode::Mailbox
        } else {
            wgpu::PresentMode::Fifo
        }
    }

    pub(super) fn set_pacing(&mut self, pacing: FramePacing) {
        self.pacing = pacing;
        let mode = Self::present_mode(self.mailbox, pacing);
        if self.config.present_mode != mode {
            self.config.present_mode = mode;
            self.configured = false;
            self.presented.invalidate();
        }
    }

    pub(super) fn invalidate_presented(&mut self) {
        self.presented.invalidate();
    }

    pub(super) fn watch_lost(&self) -> bool {
        self.watch.is_lost()
    }

    pub(super) fn publish(&self) {
        self.hooks.attach(
            WindowGpuContext {
                adapter: self.hardware.adapter.clone(),
                device: self.hardware.device.clone(),
                queue: self.hardware.queue.clone(),
                format: self.config.format,
            },
            self.watch.clone(),
        );
    }

    pub(super) fn rebuild(
        &mut self,
        context: &mut GpuContext,
        background: WindowBackground,
        trace: bool,
    ) -> Result<()> {
        *self = Self::new(
            context,
            &self.window,
            background,
            self.pacing,
            trace,
            self.hooks.clone(),
        )?;
        Ok(())
    }

    #[allow(unsafe_code)]
    pub(super) fn video_output(&self) -> Option<Arc<dyn solor::platform::VideoOutput>> {
        let hw = &self.hardware;
        // SAFETY: open_for_video obtained these layouts and enabled foreign ownership
        // on the adapter used to create this device and queue.
        (!hw.nv12_modifiers.is_empty()).then(|| {
            Arc::new(unsafe {
                solor_render_gpu::video::WindowVideoOutput::new(
                    hw.device.clone(),
                    hw.queue.clone(),
                    hw.nv12_modifiers.clone(),
                )
            }) as Arc<dyn solor::platform::VideoOutput>
        })
    }

    pub(super) fn max_dimension(&self) -> u32 {
        self.hardware.device.limits().max_texture_dimension_2d
    }

    pub(super) fn new(
        context: &mut GpuContext,
        window: &WlSurface,
        background: WindowBackground,
        pacing: FramePacing,
        trace: bool,
        hooks: Rc<GpuRenderHooks>,
    ) -> Result<Self> {
        let connection = window
            .backend()
            .upgrade()
            .context("Wayland connection closed")?;
        context.initialized.take_if(|gpu| gpu.watch.is_lost());
        let (instance, surface, hardware, watch) = if let Some(initialized) = &context.initialized {
            let instance = initialized.instance.clone();
            let surface = native_surface(&instance, window, &connection)?;
            (
                instance,
                surface,
                initialized.hardware.clone(),
                initialized.watch.clone(),
            )
        } else {
            let candidates = probe_order(wgpu::Backends::from_env());
            let mut capability_error = None;
            let (_, (instance, surface, adapter)) = select_backend(&candidates, |backends| {
                let probe = (|| -> Result<_> {
                    let instance = instance_for_backends(backends, &connection);
                    let surface = native_surface(&instance, window, &connection)?;
                    let adapter = pollster::block_on(context.requirements.request_adapter(
                        &instance, backends, Some(&surface),
                    )).inspect_err(|error| {
                        capability_error.get_or_insert_with(|| format!("{backends:?}: {error}"));
                    })?;
                    let device_type = adapter.get_info().device_type;
                    if !is_hardware_adapter(device_type) {
                        log::debug!(
                            "GPU backend {backends:?} returned software adapter {:?}; checking fallbacks",
                            adapter.get_info().name
                        );
                    }
                    Ok(((instance, surface, adapter), device_type))
                })();
                if let Err(ref error) = probe {
                    log::debug!("GPU backend {backends:?} unavailable: {error:#}");
                }
                probe
            })
            .map_err(|error| match capability_error {
                Some(reason) => anyhow::anyhow!("no GPU meets the requested capabilities ({reason})"),
                None => error,
            })?;
            if trace {
                eprintln!("gpu_adapter={:?}", adapter.get_info());
            }
            let descriptor = wgpu::DeviceDescriptor {
                memory_hints: match context.memory_policy {
                    GpuMemoryPolicy::Performance => wgpu::MemoryHints::Performance,
                    GpuMemoryPolicy::MemoryUsage => wgpu::MemoryHints::MemoryUsage,
                },
                ..context.requirements.device_descriptor(&adapter)?
            };
            let hardware = Rc::new(Hardware::new(adapter, descriptor)?);
            let watch = GpuDeviceWatch::new(&hardware.device, context.wake.clone());
            context.initialized = Some(Initialized {
                watch: watch.clone(),
                instance: instance.clone(),
                hardware: hardware.clone(),
            });
            (instance, surface, hardware, watch)
        };
        let adapter = &hardware.adapter;
        let caps = surface.get_capabilities(adapter);
        let mut config = surface
            .get_default_config(adapter, 1, 1)
            .context("GPU cannot present to this Wayland surface")?;
        let mailbox = caps.present_modes.contains(&wgpu::PresentMode::Mailbox);
        config.present_mode = Self::present_mode(mailbox, pacing);
        config.format = caps
            .formats
            .into_iter()
            .find(|f| {
                matches!(
                    f,
                    wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Rgba8Unorm
                )
            })
            .context("surface requires an unsupported color format")?;
        let clear = match background {
            WindowBackground::Transparent => {
                anyhow::ensure!(
                    caps.alpha_modes
                        .contains(&wgpu::CompositeAlphaMode::PreMultiplied),
                    "GPU surface does not support premultiplied alpha"
                );
                config.alpha_mode = wgpu::CompositeAlphaMode::PreMultiplied;
                wgpu::Color::TRANSPARENT
            }
            WindowBackground::Opaque => wgpu::Color::WHITE,
        };
        let fills = hooks.bind_renderer(Renderer::with_pipelines(
            &hardware.device,
            &hardware.queue,
            hardware.pipelines(config.format)?,
        ));
        Ok(Self {
            surface,
            instance,
            window: window.clone(),
            connection,
            config,
            configured: false,
            hardware: hardware.clone(),
            fills,
            hooks,
            watch,
            mailbox,
            pacing,
            clear,
            presented: PresentedFrame::default(),
        })
    }
}

impl ViewRenderer for Presenter {
    type Target = Native;

    fn has_svg_raster(&self, raster: &solor::raster::svg::SvgRaster, mask: bool) -> bool {
        self.fills
            .try_borrow()
            .is_ok_and(|r| r.has_svg_raster(raster, mask))
    }

    fn render(
        &mut self,
        frame: ViewFrame,
        size: Size,
        scale: RasterScale,
        reset: bool,
    ) -> Result<<Native as Presentation>::Frame<'_>> {
        if self.watch.is_lost() {
            self.presented.invalidate();
            return Ok(GpuOutput::Retry);
        }
        let size = scale.buffer_size(size)?;
        let reconfigure = !self.configured
            || (self.config.width, self.config.height) != (size.width, size.height);
        if !reconfigure {
            let renderer = self.fills.try_borrow()?;
            if self.presented.is_unchanged(
                &frame,
                size,
                scale,
                self.clear,
                reset,
                &self.hooks,
                &renderer,
            ) {
                return Ok(GpuOutput::Skipped {
                    animate: frame.requests_animation_frame(),
                });
            }
        } else {
            self.presented.invalidate();
            self.config.width = size.width;
            self.config.height = size.height;
            self.surface.configure(&self.hardware.device, &self.config);
            self.configured = true;
        }
        let texture = match self.surface.get_current_texture() {
            _ if self.watch.is_lost() => {
                self.presented.invalidate();
                return Ok(GpuOutput::Retry);
            }
            Acquisition::Success(t) => t,
            Acquisition::Suboptimal(t) => {
                self.configured = false;
                self.presented.invalidate();
                t
            }
            Acquisition::Outdated => {
                self.configured = false;
                self.presented.invalidate();
                return Ok(GpuOutput::Retry);
            }
            Acquisition::Lost => {
                self.surface = native_surface(&self.instance, &self.window, &self.connection)?;
                self.configured = false;
                self.presented.invalidate();
                return Ok(GpuOutput::Retry);
            }
            Acquisition::Timeout | Acquisition::Occluded => return Ok(GpuOutput::Retry),
            Acquisition::Validation => bail!("GPU surface acquisition failed validation"),
        };
        let drawn = self.hooks.draw(
            &mut *self.fills.try_borrow_mut()?,
            &frame,
            &texture.texture.create_view(&Default::default()),
            size,
            scale,
            self.clear,
        );
        if self.watch.is_lost() {
            self.presented.invalidate();
            return Ok(GpuOutput::Retry);
        }
        drawn?;
        let animate = frame.requests_animation_frame();
        if self.configured {
            self.presented
                .record(frame, size, scale, self.clear, &self.hooks);
        }
        Ok(GpuOutput::Present(
            self.hardware.queue.clone(),
            texture,
            animate,
        ))
    }

    fn trim_idle(&mut self) {
        if let Ok(mut renderer) = self.fills.try_borrow_mut() {
            renderer.trim_idle_targets();
        }
    }

    fn trim_hidden(&mut self) {
        self.presented.invalidate();
        if let Ok(mut renderer) = self.fills.try_borrow_mut() {
            renderer.trim_cache();
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/gpu.rs"]
mod tests;
