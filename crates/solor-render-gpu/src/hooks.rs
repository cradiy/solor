use super::{Recording, Renderer};
use anyhow::Result;
use solor::{
    ViewFrame,
    platform::WindowSubscription,
    raster::{DeviceSize, RasterScale},
};
use std::{cell::RefCell, rc::Rc};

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
    redraw: Box<dyn Fn()>,
    before: RefCell<Option<Callback>>,
    after: RefCell<Option<Callback>>,
}

impl GpuRenderHooks {
    /// Creates the hooks for one target. The host schedules a redraw when a stage changes.
    pub fn new(redraw: impl Fn() + 'static) -> Rc<Self> {
        Rc::new(Self {
            redraw: Box::new(redraw),
            before: RefCell::default(),
            after: RefCell::default(),
        })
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
    /// UI backdrop effects sample preceding UI draws only.
    pub fn draw(
        &self,
        renderer: &mut Renderer,
        frame: &ViewFrame,
        target: &wgpu::TextureView,
        size: DeviceSize,
        scale: RasterScale,
        clear: wgpu::Color,
    ) -> Result<()> {
        let before = self.before.borrow().clone();
        let after = self.after.borrow().clone();
        let mut encoder = renderer.device.create_command_encoder(&Default::default());
        let format = renderer.format;
        let mut load = wgpu::LoadOp::Clear(clear);
        if let Some(before) = before {
            before.borrow_mut()(GpuFrame {
                encoder: &mut encoder,
                target,
                format,
                size,
                scale,
                load,
            })?;
            load = wgpu::LoadOp::Load;
        }
        renderer.record(
            Recording::Immediate(&mut encoder),
            frame,
            target,
            size,
            scale,
            load,
        )?;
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
        renderer.queue.submit([encoder.finish()]);
        Ok(())
    }
}
