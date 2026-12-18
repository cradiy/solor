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
use solor_render_gpu::{GpuRenderHooks, Renderer};
use std::{ptr::NonNull, rc::Rc, sync::Arc};
use wayland_client::{Proxy, backend::Backend, protocol::wl_surface::WlSurface};
use wgpu::{
    CurrentSurfaceTexture as Acquisition,
    rwh::{
        DisplayHandle, HandleError, HasDisplayHandle, WaylandDisplayHandle, WaylandWindowHandle,
    },
};

pub(super) struct Native;
impl Presentation for Native {
    type Frame<'a> = Option<(wgpu::Queue, wgpu::SurfaceTexture, bool)>;
}

struct Initialized {
    instance: wgpu::Instance,
    hardware: Rc<Hardware>,
}

/// Requirements shared by all GPU windows in one event loop.
#[derive(Clone, Debug, Default)]
pub struct GpuRequirements {
    /// Device features that must be available before the first window opens.
    pub features: wgpu::Features,
    /// Requested device limits. Start from `wgpu::Limits::default()` for UI rendering.
    pub limits: wgpu::Limits,
}

impl GpuRequirements {
    fn check(&self, features: wgpu::Features, limits: &wgpu::Limits) -> Result<()> {
        let missing = self.features - features;
        anyhow::ensure!(missing.is_empty(), "missing GPU features: {missing:?}");
        anyhow::ensure!(
            (self.features & wgpu::Features::all_experimental_mask()).is_empty(),
            "experimental GPU features require an explicit safety contract"
        );
        let mut failure = None;
        self.limits
            .check_limits_with_fail_fn(limits, true, |name, requested, supported| {
                failure = Some(anyhow::anyhow!(
                    "GPU limit {name}: requested {requested}, supported {supported}"
                ));
            });
        failure.map_or(Ok(()), Err)
    }
}

/// Shared rendering handles and the presentation format of a GPU window.
#[derive(Clone, Debug)]
pub struct WindowGpuContext {
    /// Adapter selected for the application.
    pub adapter: wgpu::Adapter,
    /// Device shared with Solor. Its lifetime is managed by the host.
    pub device: wgpu::Device,
    /// Submit work here before Solor samples its results.
    pub queue: wgpu::Queue,
    /// Presentation format selected for this surface.
    pub format: wgpu::TextureFormat,
}

pub(super) struct GpuContext {
    requirements: GpuRequirements,
    memory_policy: GpuMemoryPolicy,
    initialized: Option<Initialized>,
}
impl GpuContext {
    pub(super) fn new(memory_policy: GpuMemoryPolicy, requirements: GpuRequirements) -> Self {
        Self {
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
        })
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
    fills: Renderer,
    hooks: Rc<GpuRenderHooks>,
    clear: wgpu::Color,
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
    pub(super) fn context(&self) -> WindowGpuContext {
        WindowGpuContext {
            adapter: self.hardware.adapter.clone(),
            device: self.hardware.device.clone(),
            queue: self.hardware.queue.clone(),
            format: self.config.format,
        }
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
        let (instance, surface, hardware) = if let Some(initialized) = &context.initialized {
            let instance = initialized.instance.clone();
            let surface = native_surface(&instance, window, &connection)?;
            (instance, surface, initialized.hardware.clone())
        } else {
            let candidates = probe_order(wgpu::Backends::from_env());
            let mut capability_error = None;
            let (_, (instance, surface, adapter)) = select_backend(&candidates, |backends| {
                let probe = (|| -> Result<_> {
                    let instance = instance_for_backends(backends, &connection);
                    let surface = native_surface(&instance, window, &connection)?;
                    let adapter = pollster::block_on(instance.request_adapter(
                        &wgpu::RequestAdapterOptions {
                            compatible_surface: Some(&surface),
                            ..Default::default()
                        },
                    ))
                    .with_context(|| format!("no compatible GPU adapter for {backends:?}"))?;
                    if let Err(error) = context.requirements.check(adapter.features(), &adapter.limits()) {
                        capability_error.get_or_insert_with(|| format!("{backends:?}: {error}"));
                        return Err(error);
                    }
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
                required_features: context.requirements.features,
                required_limits: context.requirements.limits.clone(),
                memory_hints: match context.memory_policy {
                    GpuMemoryPolicy::Performance => wgpu::MemoryHints::Performance,
                    GpuMemoryPolicy::MemoryUsage => wgpu::MemoryHints::MemoryUsage,
                },
                ..Default::default()
            };
            let hardware = Rc::new(Hardware::new(adapter, descriptor)?);
            context.initialized = Some(Initialized {
                instance: instance.clone(),
                hardware: hardware.clone(),
            });
            (instance, surface, hardware)
        };
        let adapter = &hardware.adapter;
        let caps = surface.get_capabilities(adapter);
        let mut config = surface
            .get_default_config(adapter, 1, 1)
            .context("GPU cannot present to this Wayland surface")?;
        if !matches!(pacing, FramePacing::Vsync | FramePacing::Limit(0))
            && caps.present_modes.contains(&wgpu::PresentMode::Mailbox)
        {
            config.present_mode = wgpu::PresentMode::Mailbox;
        }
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
        let fills = Renderer::new(&hardware.device, &hardware.queue, config.format)?;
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
            clear,
        })
    }
}

impl ViewRenderer for Presenter {
    type Target = Native;
    fn render(
        &mut self,
        frame: ViewFrame,
        size: Size,
        scale: RasterScale,
        _reset: bool,
    ) -> Result<<Native as Presentation>::Frame<'_>> {
        let size = scale.buffer_size(size)?;
        if !self.configured || (self.config.width, self.config.height) != (size.width, size.height)
        {
            self.config.width = size.width;
            self.config.height = size.height;
            self.surface.configure(&self.hardware.device, &self.config);
            self.configured = true;
        }
        let texture = match self.surface.get_current_texture() {
            Acquisition::Success(t) => t,
            Acquisition::Suboptimal(t) => {
                self.configured = false;
                t
            }
            Acquisition::Outdated => {
                self.configured = false;
                return Ok(None);
            }
            Acquisition::Lost => {
                self.surface = native_surface(&self.instance, &self.window, &self.connection)?;
                self.configured = false;
                return Ok(None);
            }
            Acquisition::Timeout | Acquisition::Occluded => return Ok(None),
            Acquisition::Validation => bail!("GPU surface acquisition failed validation"),
        };
        self.hooks.draw(
            &mut self.fills,
            &frame,
            &texture.texture.create_view(&Default::default()),
            size,
            scale,
            self.clear,
        )?;
        Ok(Some((
            self.hardware.queue.clone(),
            texture,
            frame.requests_animation_frame(),
        )))
    }
}

#[cfg(test)]
#[path = "../../tests/unit/gpu.rs"]
mod tests;
