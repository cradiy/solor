//! Vulkan GPU presentation on Android `ANativeWindow` surfaces via `wgpu`.
use crate::{AndroidFrame, surface};
use anyhow::{Context, Result, bail};
use solor::{
    ViewFrame,
    layout::Size,
    platform::{GpuMemoryPolicy, WindowBackground},
    raster::{DeviceSize, RasterScale},
};
use solor_render_gpu::{
    GpuRenderHooks, GpuRequirements, PresentedFrame, Renderer, WindowGpuContext,
};
use std::rc::Rc;
use wgpu::{
    CurrentSurfaceTexture as Acquisition,
    rwh::{AndroidDisplayHandle, AndroidNdkWindowHandle},
};

struct ActiveSurface {
    // SAFETY: `surface` must drop before `native` so `wgpu` destroys the `VkSurfaceKHR`
    // while the underlying `ANativeWindow` reference is still retained.
    surface: wgpu::Surface<'static>,
    native: surface::Surface,
    config: wgpu::SurfaceConfiguration,
    configured: bool,
    presented: PresentedFrame,
}

impl ActiveSurface {
    fn new(
        surface: wgpu::Surface<'static>,
        native: surface::Surface,
        config: wgpu::SurfaceConfiguration,
    ) -> Self {
        Self {
            surface,
            native,
            config,
            configured: false,
            presented: PresentedFrame::default(),
        }
    }
}

#[allow(unsafe_code)]
fn native_surface(
    instance: &wgpu::Instance,
    native: &surface::Surface,
) -> Result<wgpu::Surface<'static>> {
    // SAFETY: `native` holds a retained `ANativeWindow` reference for the full lifetime of `ActiveSurface`,
    // and `ActiveSurface` drops `surface` before `native`.
    Ok(unsafe {
        instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
            raw_display_handle: Some(AndroidDisplayHandle::new().into()),
            raw_window_handle: AndroidNdkWindowHandle::new(native.as_ptr().cast()).into(),
        })?
    })
}

fn select_surface_format(formats: &[wgpu::TextureFormat]) -> Option<wgpu::TextureFormat> {
    formats.iter().copied().find(|format| {
        matches!(
            format,
            wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Bgra8Unorm
        )
    })
}

fn select_alpha_mode(
    background: WindowBackground,
    prefer_transparent: bool,
    modes: &[wgpu::CompositeAlphaMode],
) -> Result<(wgpu::CompositeAlphaMode, wgpu::Color)> {
    match background {
        WindowBackground::Transparent => {
            let mode = [
                wgpu::CompositeAlphaMode::PreMultiplied,
                wgpu::CompositeAlphaMode::Inherit,
                wgpu::CompositeAlphaMode::PostMultiplied,
            ]
            .into_iter()
            .find(|candidate| modes.contains(candidate))
            .context("Android GPU surface does not support transparent composition")?;
            Ok((mode, wgpu::Color::TRANSPARENT))
        }
        WindowBackground::Opaque => {
            let candidates = if prefer_transparent {
                [
                    wgpu::CompositeAlphaMode::PreMultiplied,
                    wgpu::CompositeAlphaMode::Inherit,
                    wgpu::CompositeAlphaMode::PostMultiplied,
                    wgpu::CompositeAlphaMode::Opaque,
                ]
                .as_slice()
            } else {
                [
                    wgpu::CompositeAlphaMode::Opaque,
                    wgpu::CompositeAlphaMode::Inherit,
                ]
                .as_slice()
            };
            let mode = candidates
                .iter()
                .copied()
                .find(|candidate| modes.contains(candidate))
                .or_else(|| modes.first().copied())
                .context("Android GPU surface exposes no composite alpha modes")?;
            Ok((mode, wgpu::Color::WHITE))
        }
    }
}

fn select_present_mode(
    modes: &[wgpu::PresentMode],
    fallback: wgpu::PresentMode,
) -> wgpu::PresentMode {
    if modes.contains(&wgpu::PresentMode::Fifo) {
        wgpu::PresentMode::Fifo
    } else {
        fallback
    }
}

fn configure_surface_config(
    surface: &wgpu::Surface<'_>,
    adapter: &wgpu::Adapter,
    format: wgpu::TextureFormat,
    background: WindowBackground,
    prefer_transparent: bool,
) -> Result<(wgpu::SurfaceConfiguration, wgpu::Color)> {
    let caps = surface.get_capabilities(adapter);
    anyhow::ensure!(
        caps.formats.contains(&format),
        "Android surface does not support {format:?}"
    );
    let mut config = surface
        .get_default_config(adapter, 1, 1)
        .context("GPU cannot present to this Android surface")?;
    config.format = format;
    let (alpha_mode, clear) = select_alpha_mode(background, prefer_transparent, &caps.alpha_modes)?;
    config.alpha_mode = alpha_mode;
    config.present_mode = select_present_mode(&caps.present_modes, config.present_mode);
    Ok((config, clear))
}

fn budgeted_gpu_target(
    size: Size,
    preferred: RasterScale,
    max_dimension: u32,
) -> Result<(RasterScale, DeviceSize)> {
    let physical = preferred.buffer_size(size)?;
    if physical.width <= max_dimension && physical.height <= max_dimension {
        return Ok((preferred, physical));
    }
    let max_logical = f64::from(size.width).max(f64::from(size.height)).max(1.0);
    let mut factor = (f64::from(max_dimension) / max_logical)
        .min(preferred.0)
        .max(f64::EPSILON);
    for _ in 0..16 {
        let candidate = RasterScale(factor);
        let candidate_size = candidate.buffer_size(size)?;
        if candidate_size.width <= max_dimension && candidate_size.height <= max_dimension {
            return Ok((candidate, candidate_size));
        }
        factor *= 0.98;
    }
    let fallback = RasterScale(factor);
    Ok((fallback, fallback.buffer_size(size)?))
}

fn is_gfxstream_adapter(info: &wgpu::AdapterInfo) -> bool {
    info.name.contains("Goldfish") || info.name.contains("GFXStream")
}

#[allow(unsafe_code)]
fn probe_adapter_without_timeline_semaphores(
    native: &surface::Surface,
    flags: wgpu::InstanceFlags,
) -> Result<(wgpu::Instance, wgpu::Surface<'static>, wgpu::Adapter)> {
    let hal_desc = wgpu::hal::InstanceDescriptor {
        name: "solor-android",
        flags,
        memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
        backend_options: wgpu::BackendOptions::default(),
        telemetry: None,
        display: None,
    };
    // SAFETY: The callback only filters out `VK_KHR_get_physical_device_properties2`, keeping only
    // instance extensions already selected by `wgpu-hal`. Without `get_physical_device_properties2`,
    // `wgpu-hal` leaves `timeline_semaphores = false` and uses `FencePool` instead of timeline
    // semaphores, avoiding `gfxstream`'s null dereference in `on_vkQueueSubmit`.
    let hal_instance = unsafe {
        wgpu::hal::vulkan::Instance::init_with_callback(
            &hal_desc,
            Some(Box::new(|args| {
                args.extensions
                    .retain(|&ext| ext != c"VK_KHR_get_physical_device_properties2");
            })),
        )
    }?;
    // SAFETY: `hal_instance` was just initialized cleanly above and ownership transfers to `wgpu`.
    let instance = unsafe { wgpu::Instance::from_hal::<wgpu::hal::api::Vulkan>(hal_instance) };
    let surface = native_surface(&instance, native)?;
    match pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        compatible_surface: Some(&surface),
        ..Default::default()
    })) {
        Ok(adapter) => Ok((instance, surface, adapter)),
        Err(error) => {
            // Disconnect the `ANativeWindow` producer before retrying or falling back to CPU.
            drop(surface);
            drop(instance);
            Err(error.into())
        }
    }
}

#[allow(unsafe_code)]
fn open_device_without_memory_budget(
    adapter: &wgpu::Adapter,
    descriptor: &wgpu::DeviceDescriptor<'_>,
) -> Result<(wgpu::Device, wgpu::Queue)> {
    // SAFETY: `adapter` uses the Vulkan HAL backend, and the callback only strips the optional
    // `VK_EXT_memory_budget` extension so `wgpu-hal` will not invoke `get_physical_device_properties2`.
    // The same `descriptor` is passed to both `open_with_callback` and `create_device_from_hal`.
    unsafe {
        let hal = adapter
            .as_hal::<wgpu::hal::api::Vulkan>()
            .context("expected Vulkan adapter")?;
        let opened = hal.open_with_callback(
            descriptor.required_features,
            &descriptor.required_limits,
            &descriptor.memory_hints,
            Some(Box::new(|args| {
                args.extensions
                    .retain(|&ext| ext != c"VK_EXT_memory_budget");
            })),
        )?;
        drop(hal);
        Ok(adapter.create_device_from_hal::<wgpu::hal::api::Vulkan>(opened, descriptor)?)
    }
}

fn default_instance_flags() -> wgpu::InstanceFlags {
    // Exclude `DEBUG` on Android: debug builds enable `VK_EXT_debug_utils`, and some Android
    // Vulkan drivers crash in `vk_common_SetDebugUtilsObjectNameEXT` regardless of log filtering.
    wgpu::InstanceFlags::default() - wgpu::InstanceFlags::DEBUG
}

fn probe_adapter(
    native: &surface::Surface,
    flags: wgpu::InstanceFlags,
) -> Result<(wgpu::Instance, wgpu::Surface<'static>, wgpu::Adapter)> {
    let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    descriptor.backends = wgpu::Backends::VULKAN;
    descriptor.flags = flags;
    let instance = wgpu::Instance::new(descriptor);
    let surface = native_surface(&instance, native)?;
    match pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        compatible_surface: Some(&surface),
        ..Default::default()
    })) {
        Ok(adapter) => Ok((instance, surface, adapter)),
        Err(error) => {
            // Disconnect the `ANativeWindow` producer before retrying with another `VkInstance`.
            drop(surface);
            drop(instance);
            Err(error.into())
        }
    }
}

pub(crate) struct GpuPresenter {
    wake: std::task::Waker,
    watch: solor_render_gpu::GpuDeviceWatch,
    memory_policy: GpuMemoryPolicy,
    requirements: Option<GpuRequirements>,
    active: Option<ActiveSurface>,
    instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
    hooks: Rc<GpuRenderHooks>,
    pub(super) fills: Rc<std::cell::RefCell<Renderer>>,
    format: wgpu::TextureFormat,
    background: WindowBackground,
    prefer_transparent: bool,
    clear: wgpu::Color,
}

impl GpuPresenter {
    pub(crate) fn new(
        wake: std::task::Waker,
        hooks: Rc<GpuRenderHooks>,
        native: surface::Surface,
        background: WindowBackground,
        prefer_transparent: bool,
        memory_policy: GpuMemoryPolicy,
        requirements: Option<GpuRequirements>,
    ) -> std::result::Result<Self, (anyhow::Error, surface::Surface)> {
        let default_flags = default_instance_flags();
        let (mut probe_flags, (mut instance, mut surface, mut adapter)) = match probe_adapter(
            &native,
            default_flags,
        ) {
            Ok(found) => (default_flags, found),
            Err(first_error) => {
                log::debug!(
                    "Compliant Android Vulkan adapter unavailable ({first_error:#}); retrying with non-compliant adapters allowed"
                );
                let relaxed =
                    default_flags | wgpu::InstanceFlags::ALLOW_UNDERLYING_NONCOMPLIANT_ADAPTER;
                match probe_adapter(&native, relaxed) {
                    Ok(found) => (relaxed, found),
                    Err(error) => return Err((error, native)),
                }
            }
        };
        let mut adapter_info = adapter.get_info();
        let mut disable_memory_budget = false;
        if is_gfxstream_adapter(&adapter_info) {
            log::info!(
                "Detected Android emulator gfxstream Vulkan driver ({}); disabling timeline semaphores to avoid vkQueueSubmit crash",
                adapter_info.name
            );
            // Disconnect the `ANativeWindow` producer before re-creating the Vulkan instance.
            drop(adapter);
            drop(surface);
            drop(instance);
            probe_flags |= wgpu::InstanceFlags::ALLOW_UNDERLYING_NONCOMPLIANT_ADAPTER;
            match probe_adapter_without_timeline_semaphores(&native, probe_flags) {
                Ok((reprobed_instance, reprobed_surface, reprobed_adapter)) => {
                    instance = reprobed_instance;
                    surface = reprobed_surface;
                    adapter = reprobed_adapter;
                    adapter_info = adapter.get_info();
                    disable_memory_budget = true;
                }
                Err(error) => return Err((error, native)),
            }
        }
        // Optional features alone must not raise the Android baseline or shrink the surface limit.
        let mut request = requirements.clone().unwrap_or_default();
        if request.limits == wgpu::Limits::default() && request.preferred_limits.is_none() {
            let limits = adapter.limits();
            request.limits = wgpu::Limits::downlevel_defaults()
                .using_resolution(limits.clone())
                .using_alignment(limits);
        }
        let mut device_desc = match request.device_descriptor(&adapter) {
            Ok(desc) => desc,
            Err(error) => return Err((error, native)),
        };
        device_desc.memory_hints = match memory_policy {
            GpuMemoryPolicy::Performance => wgpu::MemoryHints::Performance,
            GpuMemoryPolicy::MemoryUsage => wgpu::MemoryHints::MemoryUsage,
        };
        let device_result = if disable_memory_budget {
            open_device_without_memory_budget(&adapter, &device_desc)
        } else {
            pollster::block_on(adapter.request_device(&device_desc)).map_err(Into::into)
        };
        let (device, queue) = match device_result {
            Ok(pair) => pair,
            Err(error) => {
                drop(surface);
                return Err((error, native));
            }
        };

        let caps = surface.get_capabilities(&adapter);
        let Some(format) = select_surface_format(&caps.formats) else {
            drop(surface);
            return Err((
                anyhow::anyhow!("Android surface requires an unsupported color format"),
                native,
            ));
        };
        let (config, clear) = match configure_surface_config(
            &surface,
            &adapter,
            format,
            background,
            prefer_transparent,
        ) {
            Ok(configured) => configured,
            Err(error) => {
                drop(surface);
                return Err((error, native));
            }
        };
        log::info!(
            "Android GPU initialized: adapter={:?}, format={:?}, alpha={:?}, present={:?}",
            adapter_info,
            config.format,
            config.alpha_mode,
            config.present_mode
        );

        let fills = match Renderer::new(&device, &queue, format) {
            Ok(fills) => fills.with_half_pixel_text(),
            Err(error) => {
                drop(surface);
                return Err((error, native));
            }
        };

        let watch = solor_render_gpu::GpuDeviceWatch::new(&device, wake.clone());
        let fills = hooks.bind_renderer(fills);
        hooks.attach(
            WindowGpuContext {
                adapter: adapter.clone(),
                device: device.clone(),
                queue: queue.clone(),
                format,
            },
            watch.clone(),
        );
        Ok(Self {
            wake,
            watch,
            memory_policy,
            requirements,
            hooks,
            active: Some(ActiveSurface::new(surface, native, config)),
            instance,
            adapter,
            device,
            queue,
            fills,
            format,
            background,
            prefer_transparent,
            clear,
        })
    }

    pub(crate) fn recover(&mut self) -> Result<bool> {
        if self.watch.is_lost() {
            self.hooks.detach_lost();
            if let Some(ActiveSurface {
                surface, native, ..
            }) = self.active.take()
            {
                drop(surface);
                self.attach_surface(native)?;
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn wait_idle(&self) {
        if self.watch.is_lost() {
            return;
        }
        let _ = self.device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        });
    }

    pub(crate) fn attach_surface(&mut self, native: surface::Surface) -> Result<()> {
        if self.watch.is_lost() {
            self.hooks.detach_lost();
            self.active = None;
            *self = Self::new(
                self.wake.clone(),
                self.hooks.clone(),
                native,
                self.background,
                self.prefer_transparent,
                self.memory_policy,
                self.requirements.clone(),
            )
            .map_err(|(error, _)| error)?;
            return Ok(());
        }
        if let Some(active) = &mut self.active
            && active.native.as_ptr() == native.as_ptr()
        {
            // Android `surfaceChanged` can reuse the same `ANativeWindow` across resizes;
            // keep the live `VkSurfaceKHR` and only mark the swapchain for reconfiguration.
            active.configured = false;
            return Ok(());
        }
        // Drain submitted GPU commands and drop the previous `VkSurfaceKHR` before
        // releasing or replacing its underlying `ANativeWindow`.
        if self.active.is_some() {
            self.wait_idle();
            self.active = None;
        }
        let surface = native_surface(&self.instance, &native)?;
        let (config, clear) = configure_surface_config(
            &surface,
            &self.adapter,
            self.format,
            self.background,
            self.prefer_transparent,
        )?;
        self.clear = clear;
        self.active = Some(ActiveSurface::new(surface, native, config));
        Ok(())
    }

    pub(crate) fn detach_surface(&mut self) {
        if self.active.is_some() {
            self.wait_idle();
            self.active = None;
        }
    }

    pub(crate) fn has_surface(&self) -> bool {
        self.active.is_some()
    }

    pub(crate) fn trim_idle(&mut self) {
        if let Ok(mut renderer) = self.fills.try_borrow_mut() {
            renderer.trim_idle_targets();
        }
    }

    pub(crate) fn trim_hidden(&mut self) {
        if let Some(active) = &mut self.active {
            active.presented.invalidate();
        }
        if let Ok(mut renderer) = self.fills.try_borrow_mut() {
            renderer.trim_cache();
        }
    }

    #[cfg(feature = "video")]
    pub(crate) fn supports_underlay_cutout(&self) -> bool {
        self.active
            .as_ref()
            .is_some_and(|active| active.config.alpha_mode != wgpu::CompositeAlphaMode::Opaque)
    }

    pub(crate) fn render(
        &mut self,
        frame: ViewFrame,
        size: Size,
        scale: RasterScale,
        reset: bool,
    ) -> Result<AndroidFrame> {
        if self.watch.is_lost() {
            return Ok(AndroidFrame::Retry);
        }
        let animate = frame.requests_animation_frame();
        let Some(active_ref) = &self.active else {
            return Ok(AndroidFrame::Skipped { animate });
        };
        let (effective_scale, physical) =
            budgeted_gpu_target(size, scale, self.device.limits().max_texture_dimension_2d)?;
        let needs_configure = !active_ref.configured
            || (active_ref.config.width, active_ref.config.height)
                != (physical.width, physical.height);
        if !needs_configure {
            let renderer = self.fills.try_borrow()?;
            if active_ref.presented.is_unchanged(
                &frame,
                physical,
                effective_scale,
                self.clear,
                reset,
                &self.hooks,
                &renderer,
            ) {
                return Ok(AndroidFrame::Ready {
                    animate,
                    submitted: false,
                });
            }
        } else if active_ref.configured {
            // Wait for queued frames against the old swapchain before reconfiguring on Android.
            self.wait_idle();
        }
        let active = self.active.as_mut().expect("checked active surface");
        if needs_configure {
            active.presented.invalidate();
            active.config.width = physical.width;
            active.config.height = physical.height;
            active.surface.configure(&self.device, &active.config);
            active.configured = true;
        }
        let texture = match active.surface.get_current_texture() {
            _ if self.watch.is_lost() => return Ok(AndroidFrame::Retry),
            // Android frequently reports `Suboptimal` on rotated surfaces when SurfaceFlinger
            // performs composition transform; presenting directly avoids per-frame swapchain churn.
            Acquisition::Success(t) | Acquisition::Suboptimal(t) => t,
            Acquisition::Outdated => {
                active.configured = false;
                return Ok(AndroidFrame::Retry);
            }
            Acquisition::Lost => {
                // Drop `VkSurfaceKHR` while idle before creating a replacement for the same `ANativeWindow`.
                let old = self.active.take().expect("checked active surface");
                self.wait_idle();
                let ActiveSurface {
                    surface, native, ..
                } = old;
                drop(surface);
                let surface = native_surface(&self.instance, &native)?;
                let (config, clear) = configure_surface_config(
                    &surface,
                    &self.adapter,
                    self.format,
                    self.background,
                    self.prefer_transparent,
                )?;
                self.clear = clear;
                self.active = Some(ActiveSurface::new(surface, native, config));
                return Ok(AndroidFrame::Retry);
            }
            Acquisition::Timeout => return Ok(AndroidFrame::Retry),
            Acquisition::Occluded => return Ok(AndroidFrame::Skipped { animate }),
            Acquisition::Validation => bail!("Android GPU surface acquisition failed validation"),
        };
        let view = texture.texture.create_view(&Default::default());
        let drawn = self.hooks.draw(
            &mut *self.fills.try_borrow_mut()?,
            &frame,
            &view,
            physical,
            effective_scale,
            self.clear,
        );
        if self.watch.is_lost() {
            return Ok(AndroidFrame::Retry);
        }
        drawn?;
        self.queue.present(texture);
        active
            .presented
            .record(frame, physical, effective_scale, self.clear, &self.hooks);
        Ok(AndroidFrame::Ready {
            animate,
            submitted: true,
        })
    }
}

impl Drop for GpuPresenter {
    fn drop(&mut self) {
        if self.active.is_some() {
            self.wait_idle();
            self.active = None;
        }
    }
}
