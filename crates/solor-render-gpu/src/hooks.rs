use super::{GpuCacheBudget, GpuCacheStats, Recording, Renderer, readback::WindowCaptures};
use anyhow::{Context, Result};
use solor::{
    ViewFrame,
    platform::{WindowHandle, WindowListeners, WindowSubscription},
    raster::{DeviceSize, RasterScale},
};
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    task::Waker,
};

/// Device-wide loss signal shared by presenters on the same event loop.
#[derive(Clone)]
pub struct GpuDeviceWatch(Arc<DeviceState>);

struct DeviceState {
    lost: AtomicBool,
    wake: Waker,
}

impl GpuDeviceWatch {
    /// Installs the device's sole loss callback and wakes the host on loss.
    pub fn new(device: &wgpu::Device, wake: Waker) -> Self {
        let lost = Arc::new(DeviceState {
            lost: AtomicBool::new(false),
            wake,
        });
        let flag = Arc::downgrade(&lost);
        device.set_device_lost_callback(move |reason, message| {
            if let Some(flag) = flag.upgrade()
                && !flag.lost.swap(true, Ordering::Release)
            {
                log::error!("GPU device lost ({reason:?}): {message}");
                flag.wake.wake_by_ref();
            }
        });
        Self(lost)
    }

    /// Whether this device can no longer accept work.
    pub fn is_lost(&self) -> bool {
        self.0.lost.load(Ordering::Acquire)
    }
}

/// Shared rendering handles and the presentation format of a GPU window.
#[derive(Clone, Debug)]
pub struct WindowGpuContext {
    /// Adapter selected for the application.
    pub adapter: wgpu::Adapter,
    /// Device shared with Solor. The host owns its lifetime and loss callback.
    /// Use [GpuWindowExt::observe_gpu_context] to track replacements.
    pub device: wgpu::Device,
    /// Submit work here before Solor samples its results.
    pub queue: wgpu::Queue,
    /// Presentation format selected for this surface.
    pub format: wgpu::TextureFormat,
}

/// Application rendering on the GPU device used by a window.
pub trait GpuWindowExt {
    /// Shared handles once the GPU presenter is ready. WebGPU starts asynchronously.
    fn gpu_context(&self) -> Option<WindowGpuContext>;

    /// Returns None when the renderer is unavailable or currently encoding.
    fn gpu_cache_stats(&self) -> Option<GpuCacheStats>;

    /// Sets retention limits for this window, including replacement renderers.
    fn set_gpu_cache_budget(&self, budget: GpuCacheBudget) -> Result<()>;

    /// Releases retained textures and draw buffers without requesting a frame.
    /// Call between draws, outside GPU callbacks.
    fn trim_gpu_cache(&self) -> Result<()>;

    /// Receives the current device when ready, then `None` on loss and a new
    /// context after recovery. Rebuild device-owned resources before the next draw.
    /// The listener runs on the UI thread and remains active across replacements.
    fn observe_gpu_context(
        &self,
        listener: impl FnMut(Option<WindowGpuContext>) + 'static,
    ) -> Result<WindowSubscription>;

    /// Requests and times one frame, including both application stages and the UI.
    /// Enable `TIMESTAMP_QUERY` at device creation. Await the result outside the draw callback.
    fn measure_gpu_frame(&self) -> impl Future<Output = Result<crate::GpuTiming>> + 'static;

    /// Captures the next GPU frame including both application stages, in device pixels.
    /// Requests issued before the same frame share its readback. Dropping the future
    /// before drawing cancels the request.
    fn capture_gpu_frame(&self) -> impl Future<Output = Result<solor::ImageAsset>> + 'static;

    /// Installs one callback per stage until the subscription is dropped.
    /// The before-UI pass initializes the target. Call [`WindowHandle::request_redraw`]
    /// from a callback to render another frame.
    fn on_gpu_render(
        &self,
        stage: GpuStage,
        render: impl FnMut(GpuFrame<'_>) -> Result<()> + 'static,
    ) -> Result<WindowSubscription>;
}

impl GpuWindowExt for WindowHandle {
    fn gpu_context(&self) -> Option<WindowGpuContext> {
        self.renderer_context::<GpuRenderHooks>()?.current()
    }

    fn gpu_cache_stats(&self) -> Option<GpuCacheStats> {
        let hooks = self.renderer_context::<GpuRenderHooks>()?;
        let renderer = hooks.renderer.borrow().upgrade()?;
        Some(renderer.try_borrow().ok()?.cache_stats())
    }

    fn set_gpu_cache_budget(&self, budget: GpuCacheBudget) -> Result<()> {
        let hooks = self
            .renderer_context::<GpuRenderHooks>()
            .context("cache budgets require a GPU window")?;
        if let Some(renderer) = hooks.renderer.borrow().upgrade() {
            renderer.try_borrow_mut()?.set_cache_budget(budget);
        }
        hooks.cache_budget.set(budget);
        Ok(())
    }

    fn trim_gpu_cache(&self) -> Result<()> {
        let hooks = self
            .renderer_context::<GpuRenderHooks>()
            .context("cache trimming requires a GPU window")?;
        if let Some(renderer) = hooks.renderer.borrow().upgrade() {
            renderer.try_borrow_mut()?.trim_cache();
        }
        Ok(())
    }

    fn observe_gpu_context(
        &self,
        mut listener: impl FnMut(Option<WindowGpuContext>) + 'static,
    ) -> Result<WindowSubscription> {
        let hooks = self
            .renderer_context::<GpuRenderHooks>()
            .context("GPU context observation requires a GPU window")?;
        if let Some(context) = hooks.current() {
            listener(Some(context));
        }
        Ok(hooks.listeners.observe(Box::new(listener)))
    }

    fn measure_gpu_frame(&self) -> impl Future<Output = Result<crate::GpuTiming>> + 'static {
        let request = (|| {
            let hooks = self
                .renderer_context::<GpuRenderHooks>()
                .context("GPU timing requires a GPU window")?;
            let renderer = hooks
                .renderer
                .borrow()
                .upgrade()
                .context("GPU renderer is not ready")?;
            let request = renderer.try_borrow_mut()?.request_timing()?;
            (hooks.redraw)();
            Ok(request)
        })();
        crate::timing::receive(request)
    }

    fn capture_gpu_frame(&self) -> impl Future<Output = Result<solor::ImageAsset>> + 'static {
        let pending = self.renderer_context::<GpuRenderHooks>().map(|hooks| {
            let request = hooks.captures.request();
            (hooks.redraw)();
            request
        });
        async move {
            pending
                .context("capture requires an open GPU window")?
                .await
                .context("GPU frame capture interrupted")?
        }
    }

    fn on_gpu_render(
        &self,
        stage: GpuStage,
        render: impl FnMut(GpuFrame<'_>) -> Result<()> + 'static,
    ) -> Result<WindowSubscription> {
        let hooks = self
            .renderer_context::<GpuRenderHooks>()
            .context("render hooks require an open GPU window")?;
        Ok(hooks.register(stage, render))
    }
}

/// Position of an application pass in a GPU window frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GpuStage {
    /// Initialize the target before Solor composites the UI over it.
    BeforeUi,
    /// Draw over the composed frame before presentation.
    AfterUi,
}

/// A borrowed window target. Record commands on this encoder and leave
/// submission and presentation to the host. Keep the target within the callback.
pub struct GpuFrame<'a> {
    /// Encoder shared by the application passes and UI.
    pub encoder: &'a mut wgpu::CommandEncoder,
    /// Single-sampled presentation view with render attachment usage.
    pub target: &'a wgpu::TextureView,
    /// Color format for application render pipelines.
    pub format: wgpu::TextureFormat,
    /// Physical dimensions of the target.
    pub size: DeviceSize,
    /// Device pixels per logical pixel.
    pub scale: RasterScale,
    /// Initial load operation for this stage's first pass.
    pub load: wgpu::LoadOp<wgpu::Color>,
}

impl<'a> GpuFrame<'a> {
    /// Color attachment for the first pass, clearing before UI and loading after UI.
    pub fn color_attachment(&self) -> wgpu::RenderPassColorAttachment<'a> {
        wgpu::RenderPassColorAttachment {
            view: self.target,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: self.load,
                store: wgpu::StoreOp::Store,
            },
        }
    }
}

type Callback = Rc<RefCell<dyn FnMut(GpuFrame<'_>) -> Result<()>>>;

/// Per-window application passes. Registration changes take effect on the next draw.
pub struct GpuRenderHooks {
    renderer: RefCell<Weak<RefCell<Renderer>>>,
    cache_budget: Cell<GpuCacheBudget>,
    context: RefCell<Option<(WindowGpuContext, GpuDeviceWatch)>>,
    listeners: WindowListeners<Option<WindowGpuContext>>,
    captures: WindowCaptures,
    redraw: Box<dyn Fn()>,
    before: RefCell<Option<Callback>>,
    after: RefCell<Option<Callback>>,
}

impl GpuRenderHooks {
    /// Creates the hooks for one target. The host schedules a redraw when a stage changes.
    pub fn new(redraw: impl Fn() + 'static) -> Rc<Self> {
        Rc::new(Self {
            renderer: Default::default(),
            cache_budget: Default::default(),
            context: Default::default(),
            listeners: Default::default(),
            captures: Default::default(),
            redraw: Box::new(redraw),
            before: RefCell::default(),
            after: RefCell::default(),
        })
    }

    pub(crate) fn current(&self) -> Option<WindowGpuContext> {
        self.context
            .borrow()
            .as_ref()
            .filter(|(_, watch)| !watch.is_lost())
            .map(|(context, _)| context.clone())
    }

    #[cfg(target_os = "windows")]
    pub(crate) fn device_watch(&self) -> Option<GpuDeviceWatch> {
        self.context
            .borrow()
            .as_ref()
            .map(|(_, watch)| watch.clone())
    }

    /// Connects a presenter-owned renderer to this window's cache controls.
    pub fn bind_renderer(&self, mut renderer: Renderer) -> Rc<RefCell<Renderer>> {
        renderer.set_cache_budget(self.cache_budget.get());
        let renderer = Rc::new(RefCell::new(renderer));
        self.renderer.replace(Rc::downgrade(&renderer));
        renderer
    }

    /// Publishes the device after its presenter and surface are ready.
    pub fn attach(&self, context: WindowGpuContext, watch: GpuDeviceWatch) {
        self.context.replace(Some((context.clone(), watch)));
        self.listeners.notify(Some(context));
    }

    /// Invalidates the current context on the UI thread once per lost device.
    pub fn detach_lost(&self) -> bool {
        let lost = self
            .context
            .borrow_mut()
            .take_if(|(_, watch)| watch.is_lost());
        if lost.is_some() {
            self.renderer.replace(Weak::new());
            self.captures.reset();
            self.listeners.notify(None);
        }
        lost.is_some()
    }

    fn slot(&self, stage: GpuStage) -> &RefCell<Option<Callback>> {
        match stage {
            GpuStage::BeforeUi => &self.before,
            GpuStage::AfterUi => &self.after,
        }
    }

    /// Replaces the callback at this stage until its subscription is dropped.
    pub fn register(
        self: &Rc<Self>,
        stage: GpuStage,
        render: impl FnMut(GpuFrame<'_>) -> Result<()> + 'static,
    ) -> WindowSubscription {
        let callback: Callback = Rc::new(RefCell::new(render));
        let active = Rc::downgrade(&callback);
        self.slot(stage).replace(Some(callback));
        (self.redraw)();
        let hooks = Rc::downgrade(self);
        WindowSubscription::new(move || {
            if let Some(hooks) = hooks.upgrade() {
                let slot = hooks.slot(stage);
                let remove = slot
                    .borrow()
                    .as_ref()
                    .is_some_and(|current| std::ptr::eq(Rc::as_ptr(current), active.as_ptr()));
                if remove {
                    slot.take();
                    (hooks.redraw)();
                }
            }
        })
    }

    /// Records both application stages and the UI in one submission.
    /// Root backdrop effects sample the before-UI scene and preceding UI draws.
    pub fn draw(
        &self,
        renderer: &mut Renderer,
        frame: &ViewFrame,
        target: &wgpu::TextureView,
        size: DeviceSize,
        scale: RasterScale,
        clear: wgpu::Color,
    ) -> Result<()> {
        let capture = self.captures.begin(renderer, target, size);
        let target = capture.as_ref().map_or(target, |c| c.target());
        let before = self.before.borrow().clone();
        let after = self.after.borrow().clone();
        let timer = frame.submission_timer();
        let mut encoder = renderer.device.create_command_encoder(&Default::default());
        let sample = renderer.begin_timing(&mut encoder, frame);
        let format = renderer.format;
        let clear = wgpu::LoadOp::Clear(clear);
        let mut scene;
        let (recording, load) = if let Some(before) = before {
            scene = move |encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView| {
                before.borrow_mut()(GpuFrame {
                    encoder,
                    target,
                    format,
                    size,
                    scale,
                    load: clear,
                })
            };
            (
                Recording::Window(&mut encoder, &mut scene),
                wgpu::LoadOp::Load,
            )
        } else {
            (Recording::Immediate(&mut encoder), clear)
        };
        renderer.record(recording, frame, target, size, scale, load)?;
        if let Some(after) = after
            && let Err(error) = after.borrow_mut()(GpuFrame {
                encoder: &mut encoder,
                target,
                format,
                size,
                scale,
                load: wgpu::LoadOp::Load,
            })
        {
            renderer.clear_captures();
            return Err(error);
        }
        if let Some(capture) = capture {
            renderer.finish_timing(&mut encoder, sample);
            capture.finish(renderer, encoder, timer);
        } else {
            renderer.submit(encoder, timer, sample);
        }
        Ok(())
    }
}
