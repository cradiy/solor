use anyhow::{Context, Result, bail};
use solor::{
    ViewFrame,
    layout::Size,
    platform::{GpuMemoryPolicy, Presentation, ViewRenderer, WindowBackground},
    raster::RasterScale,
};
use solor_render_gpu::Renderer;
use std::{cell::OnceCell, ptr::NonNull, rc::Rc, sync::Arc};
use wayland_client::{Proxy, backend::Backend, protocol::wl_surface::WlSurface};
use wgpu::{
    CurrentSurfaceTexture as Acquisition,
    rwh::{WaylandDisplayHandle, WaylandWindowHandle},
};

pub(super) struct Native;
impl Presentation for Native {
    type Frame<'a> = Option<(wgpu::Queue, wgpu::SurfaceTexture)>;
}

pub(super) struct GpuContext {
    memory_policy: GpuMemoryPolicy,
    instance: OnceCell<wgpu::Instance>,
    hardware: Option<Rc<Hardware>>,
}
impl GpuContext {
    pub(super) fn new(memory_policy: GpuMemoryPolicy) -> Self {
        Self {
            memory_policy,
            instance: OnceCell::new(),
            hardware: None,
        }
    }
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
        trace: bool,
    ) -> Result<Self> {
        let connection = window
            .backend()
            .upgrade()
            .context("Wayland connection closed")?;
        let instance = context
            .instance
            .get_or_init(|| {
                wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle())
            })
            .clone();
        let surface = native_surface(&instance, window, &connection)?;
        if context.hardware.is_none() {
            let adapter =
                pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                    compatible_surface: Some(&surface),
                    ..Default::default()
                }))?;
            if trace {
                eprintln!("gpu_adapter={:?}", adapter.get_info());
            }
            let descriptor = wgpu::DeviceDescriptor {
                memory_hints: match context.memory_policy {
                    GpuMemoryPolicy::Performance => wgpu::MemoryHints::Performance,
                    GpuMemoryPolicy::MemoryUsage => wgpu::MemoryHints::MemoryUsage,
                },
                ..Default::default()
            };
            context.hardware = Some(Rc::new(Hardware::new(adapter, descriptor)?));
        }
        let hardware = context.hardware.as_ref().unwrap();
        let adapter = &hardware.adapter;
        let caps = surface.get_capabilities(adapter);
        let mut config = surface
            .get_default_config(adapter, 1, 1)
            .context("GPU cannot present to this Wayland surface")?;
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
        self.fills.draw(
            &frame,
            &texture.texture.create_view(&Default::default()),
            size,
            scale,
            self.clear,
        )?;
        Ok(Some((self.hardware.queue.clone(), texture)))
    }
}
