//! Optional Metal GPU presentation via `wgpu` and `CAMetalLayer`.
use anyhow::{Context, Result, bail};
use objc2::rc::Retained;
use objc2_quartz_core::CAMetalLayer;
use solor::{
    ViewFrame,
    layout::Size,
    platform::{FramePacing, GpuMemoryPolicy, Presentation, ViewRenderer, WindowBackground},
    raster::{DeviceSize, RasterScale},
};
use solor_render_gpu::{
    GpuDeviceWatch, GpuRenderHooks, GpuRequirements, PresentedFrame, Renderer, SharedPipelines,
    WindowGpuContext,
};
use std::cell::OnceCell;
use std::collections::HashMap;
use std::rc::Rc;
use wgpu::CurrentSurfaceTexture as Acquisition;

pub(crate) struct Native;

pub(crate) struct GpuFrame {
    pub(crate) queue: wgpu::Queue,
    pub(crate) texture: wgpu::SurfaceTexture,
    pub(crate) request_callback: bool,
}

pub(crate) enum GpuOutput {
    Present(GpuFrame),
    Skipped { request_callback: bool },
    Retry,
}

impl Presentation for Native {
    type Frame<'a> = GpuOutput;
}

pub(crate) struct GpuContext {
    requirements: GpuRequirements,
    memory_policy: GpuMemoryPolicy,
    instance: OnceCell<wgpu::Instance>,
    wake: std::task::Waker,
    hardware: Option<(wgpu::Adapter, wgpu::Device, wgpu::Queue, GpuDeviceWatch)>,
    pipelines: HashMap<wgpu::TextureFormat, SharedPipelines>,
}

impl GpuContext {
    pub(crate) fn new(
        memory_policy: GpuMemoryPolicy,
        requirements: GpuRequirements,
        wake: std::task::Waker,
    ) -> Self {
        Self {
            wake,
            requirements,
            memory_policy,
            instance: OnceCell::new(),
            hardware: None,
            pipelines: HashMap::new(),
        }
    }
}

pub(crate) struct Presenter {
    // Drop `surface` before `metal_layer` so Core Animation layer remains valid for teardown.
    surface: wgpu::Surface<'static>,
    instance: wgpu::Instance,
    metal_layer: Retained<CAMetalLayer>,
    config: wgpu::SurfaceConfiguration,
    configured: bool,
    mailbox: bool,
    immediate: bool,
    device: wgpu::Device,
    queue: wgpu::Queue,
    hooks: Rc<GpuRenderHooks>,
    shared: Rc<std::cell::RefCell<GpuContext>>,
    background: WindowBackground,
    trace: bool,
    adapter: wgpu::Adapter,
    pub(crate) watch: GpuDeviceWatch,
    fills: Rc<std::cell::RefCell<Renderer>>,
    clear: wgpu::Color,
    presented: PresentedFrame,
}

#[allow(unsafe_code)]
fn native_surface(
    instance: &wgpu::Instance,
    layer: &CAMetalLayer,
) -> Result<wgpu::Surface<'static>> {
    let raw_layer = (layer as *const CAMetalLayer).cast_mut().cast();
    // SAFETY: `layer` is a live `CAMetalLayer` retained by `Presenter` for longer than `surface`.
    Ok(unsafe {
        instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::CoreAnimationLayer(raw_layer))?
    })
}

fn select_present_mode(mailbox: bool, immediate: bool, pacing: FramePacing) -> wgpu::PresentMode {
    if pacing.interval().is_some() {
        if mailbox {
            wgpu::PresentMode::Mailbox
        } else if immediate {
            wgpu::PresentMode::Immediate
        } else {
            wgpu::PresentMode::Fifo
        }
    } else {
        wgpu::PresentMode::Fifo
    }
}

fn select_surface_format(formats: &[wgpu::TextureFormat]) -> Option<wgpu::TextureFormat> {
    formats.iter().copied().find(|format| {
        matches!(
            format,
            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Rgba8Unorm
        )
    })
}

fn select_alpha_mode(
    background: WindowBackground,
    modes: &[wgpu::CompositeAlphaMode],
) -> Result<(wgpu::CompositeAlphaMode, wgpu::Color)> {
    match background {
        WindowBackground::Opaque => {
            let mode = if modes.contains(&wgpu::CompositeAlphaMode::Opaque) {
                wgpu::CompositeAlphaMode::Opaque
            } else {
                modes
                    .first()
                    .copied()
                    .context("GPU surface exposes no composite alpha modes")?
            };
            Ok((mode, wgpu::Color::WHITE))
        }
        WindowBackground::Transparent => {
            let mode = if modes.contains(&wgpu::CompositeAlphaMode::PreMultiplied) {
                wgpu::CompositeAlphaMode::PreMultiplied
            } else if modes.contains(&wgpu::CompositeAlphaMode::PostMultiplied) {
                // Metal surfaces expose `PostMultiplied` to disable layer opacity (`setOpaque(false)`).
                wgpu::CompositeAlphaMode::PostMultiplied
            } else {
                bail!("GPU surface does not support transparent composition")
            };
            Ok((mode, wgpu::Color::TRANSPARENT))
        }
    }
}

pub(crate) fn budgeted_gpu_target(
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

impl Presenter {
    pub(crate) fn publish(&self) {
        self.hooks.attach(
            WindowGpuContext {
                adapter: self.adapter.clone(),
                device: self.device.clone(),
                queue: self.queue.clone(),
                format: self.config.format,
            },
            self.watch.clone(),
        );
    }
    pub(crate) fn set_pacing(&mut self, pacing: FramePacing) {
        let mode = select_present_mode(self.mailbox, self.immediate, pacing);
        if self.config.present_mode != mode {
            self.config.present_mode = mode;
            self.configured = false;
            self.presented.invalidate();
        }
    }

    pub(crate) fn recover(&mut self) -> Result<()> {
        self.hooks.detach_lost();
        let pacing = if self.config.present_mode == wgpu::PresentMode::Fifo {
            FramePacing::Vsync
        } else {
            FramePacing::Uncapped
        };
        *self = Self::new(
            self.hooks.clone(),
            &self.shared,
            self.metal_layer.clone(),
            self.background,
            pacing,
            self.trace,
        )?;
        Ok(())
    }

    pub(crate) fn max_dimension(&self) -> u32 {
        self.device.limits().max_texture_dimension_2d
    }

    pub(crate) fn invalidate_presented(&mut self) {
        self.presented.invalidate();
    }

    pub(crate) fn video_output(&self) -> std::sync::Arc<dyn solor::platform::VideoOutput> {
        std::sync::Arc::new(solor_render_gpu::video::WindowVideoOutput::new(
            self.device.clone(),
            self.queue.clone(),
        ))
    }

    pub(crate) fn new(
        hooks: Rc<GpuRenderHooks>,
        shared: &Rc<std::cell::RefCell<GpuContext>>,
        metal_layer: Retained<CAMetalLayer>,
        background: WindowBackground,
        pacing: FramePacing,
        trace: bool,
    ) -> Result<Self> {
        let mut context = shared.borrow_mut();
        let instance = context
            .instance
            .get_or_init(|| {
                wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle())
            })
            .clone();
        let surface = native_surface(&instance, &metal_layer)?;
        if context
            .hardware
            .take_if(|(_, _, _, watch)| watch.is_lost())
            .is_some()
        {
            context.pipelines.clear();
        }
        if context.hardware.is_none() {
            let adapter = pollster::block_on(context.requirements.request_adapter(
                &instance,
                wgpu::Backends::METAL,
                Some(&surface),
            ))?;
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
            let (device, queue) = pollster::block_on(adapter.request_device(&descriptor))?;
            let watch = GpuDeviceWatch::new(&device, context.wake.clone());
            context.hardware = Some((adapter, device, queue, watch));
        }
        let (adapter, device, queue, watch) = context
            .hardware
            .as_ref()
            .expect("initialized GPU hardware")
            .clone();
        let caps = surface.get_capabilities(&adapter);
        let mut config = surface
            .get_default_config(&adapter, 1, 1)
            .context("GPU cannot present to this Metal surface")?;
        config.format = select_surface_format(&caps.formats)
            .context("surface requires an unsupported color format")?;
        let (alpha_mode, clear) = select_alpha_mode(background, &caps.alpha_modes)?;
        config.alpha_mode = alpha_mode;
        let mailbox = caps.present_modes.contains(&wgpu::PresentMode::Mailbox);
        let immediate = caps.present_modes.contains(&wgpu::PresentMode::Immediate);
        config.present_mode = select_present_mode(mailbox, immediate, pacing);
        let pipelines = match context.pipelines.get(&config.format) {
            Some(existing) => existing.clone(),
            None => {
                let created = SharedPipelines::new(&device, config.format)?;
                context.pipelines.insert(config.format, created.clone());
                created
            }
        };
        let fills = hooks.bind_renderer(Renderer::with_pipelines(&device, &queue, pipelines));
        Ok(Self {
            shared: shared.clone(),
            background,
            trace,
            adapter,
            watch,
            hooks,
            surface,
            instance,
            metal_layer,
            config,
            configured: false,
            mailbox,
            immediate,
            device,
            queue,
            fills,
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
        let request_callback = frame.requests_animation_frame();
        let size = scale.buffer_size(size)?;
        self.metal_layer.setContentsScale(scale.0);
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
                return Ok(GpuOutput::Skipped { request_callback });
            }
        } else {
            self.presented.invalidate();
            self.config.width = size.width;
            self.config.height = size.height;
            self.surface.configure(&self.device, &self.config);
            self.configured = true;
        }
        let texture = match self.surface.get_current_texture() {
            _ if self.watch.is_lost() => {
                self.presented.invalidate();
                return Ok(GpuOutput::Retry);
            }
            Acquisition::Success(texture) => texture,
            Acquisition::Suboptimal(texture) => {
                self.configured = false;
                self.presented.invalidate();
                texture
            }
            Acquisition::Outdated => {
                self.configured = false;
                self.presented.invalidate();
                return Ok(GpuOutput::Retry);
            }
            Acquisition::Lost => {
                self.surface = native_surface(&self.instance, &self.metal_layer)?;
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
        if self.configured {
            self.presented
                .record(frame, size, scale, self.clear, &self.hooks);
        }
        Ok(GpuOutput::Present(GpuFrame {
            queue: self.queue.clone(),
            texture,
            request_callback,
        }))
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
#[path = "../tests/unit/gpu.rs"]
mod tests;
