use super::{Event, Messages, NativeWindow};
use crate::input::{self, Input};
use solor::{
    Instant,
    platform::WindowEvent,
    pointer::{PinchPhase, PointerInput, PointerKind, PointerSample, ScrollDelta},
    px,
};
use std::{
    cell::Cell,
    rc::{Rc, Weak},
    task::Waker,
};
use windows::Win32::{
    Foundation::{HWND, RECT},
    Graphics::DirectManipulation::*,
    System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
};
use windows_core::{ComObject, Ref, Result, implement};
use windows_sys::Win32::{
    Foundation::{HWND as RawWindow, POINT},
    UI::{
        HiDpi::GetDpiForWindow,
        Input::Pointer::GetPointerType,
        WindowsAndMessaging::{GetCursorPos, PT_TOUCHPAD},
    },
};

// The viewport tracks a transform only. It never owns or clips window content.
const EXTENT: i32 = 1000;

pub(super) struct Touchpad {
    manager: IDirectManipulationManager,
    viewport: IDirectManipulationViewport,
    updates: IDirectManipulationUpdateManager,
    handler: ComObject<Handler>,
    cookie: u32,
}

impl Touchpad {
    pub(super) fn new(hwnd: RawWindow, messages: &Rc<Messages>, wake: &Waker) -> Result<Self> {
        let handler = ComObject::new(Handler {
            hwnd,
            messages: Rc::downgrade(messages),
            wake: wake.clone(),
            gesture: Cell::default(),
        });
        // SAFETY: OLE is initialized on this window thread. Passing the HWND to
        // AddEventHandler confines callbacks to the thread owning Messages.
        unsafe {
            let window = HWND(hwnd);
            let manager: IDirectManipulationManager =
                CoCreateInstance(&DirectManipulationManager, None, CLSCTX_INPROC_SERVER)?;
            let updates: IDirectManipulationUpdateManager = manager.GetUpdateManager()?;
            let viewport: IDirectManipulationViewport = manager.CreateViewport(None, window)?;
            viewport.ActivateConfiguration(
                DIRECTMANIPULATION_CONFIGURATION_INTERACTION
                    | DIRECTMANIPULATION_CONFIGURATION_TRANSLATION_X
                    | DIRECTMANIPULATION_CONFIGURATION_TRANSLATION_Y
                    | DIRECTMANIPULATION_CONFIGURATION_TRANSLATION_INERTIA
                    | DIRECTMANIPULATION_CONFIGURATION_RAILS_X
                    | DIRECTMANIPULATION_CONFIGURATION_RAILS_Y
                    | DIRECTMANIPULATION_CONFIGURATION_SCALING,
            )?;
            viewport.SetViewportOptions(
                DIRECTMANIPULATION_VIEWPORT_OPTIONS_DISABLEPIXELSNAPPING
                    | DIRECTMANIPULATION_VIEWPORT_OPTIONS_MANUALUPDATE,
            )?;
            viewport.SetViewportRect(&RECT {
                left: 0,
                top: 0,
                right: EXTENT,
                bottom: EXTENT,
            })?;
            manager.Activate(window)?;
            viewport.Enable()?;
            let cookie = viewport.AddEventHandler(
                Some(window),
                &handler.to_interface::<IDirectManipulationViewportEventHandler>(),
            )?;
            updates.Update(None)?;
            Ok(Self {
                updates,
                manager,
                viewport,
                handler,
                cookie,
            })
        }
    }

    pub(super) fn contact(&self, id: u32) {
        let mut kind = 0;
        // SAFETY: The pointer ID is only used during its DM_POINTERHITTEST.
        unsafe {
            if GetPointerType(id, &mut kind) != 0
                && kind == PT_TOUCHPAD
                && let Err(error) = self.viewport.SetContact(id)
            {
                log::debug!("Touchpad contact rejected: {error}");
            }
        }
    }

    pub(super) fn detach(&self, hwnd: RawWindow) {
        // SAFETY: Called on the owning thread before DestroyWindow, with the
        // registration cookie returned by this viewport.
        unsafe {
            let _ = self.viewport.RemoveEventHandler(self.cookie);
            let _ = self.viewport.Abandon();
            let _ = self.manager.Deactivate(HWND(hwnd));
        }
    }
}

impl NativeWindow {
    pub(crate) fn update_touchpad(&self) -> Option<Instant> {
        let pad = self.messages.touchpad.get()?;
        pad.handler.gesture.get()?;
        let next = Instant::now() + self.refresh_interval();
        // SAFETY: Poll on the HWND thread before dispatching the resulting input.
        if let Err(error) = unsafe { pad.updates.Update(None) } {
            log::warn!("Could not update touchpad: {error}");
            self.messages.cancel_touchpad();
        }
        pad.handler.gesture.get().map(|_| next)
    }
}

impl Messages {
    pub(super) fn cancel_touchpad(&self) {
        if let Some(pad) = self.touchpad.get()
            && pad.handler.finish(PinchPhase::Cancel)
        {
            // SAFETY: The viewport belongs to this window. Ignore any final
            // transform sent synchronously by Stop.
            unsafe {
                let _ = pad.viewport.Stop();
                let _ = reset(&pad.viewport);
            }
        }
    }
}

fn reset(viewport: &IDirectManipulationViewport) -> Result<()> {
    // SAFETY: Restore the original viewport after taking the gesture. The
    // resulting RUNNING -> READY notifications must not start a new gesture.
    unsafe { viewport.ZoomToRect(0., 0., EXTENT as f32, EXTENT as f32, false) }
}

#[derive(Clone, Copy)]
struct Gesture {
    scale: f32,
    x: f32,
    y: f32,
    pinch: Option<PointerSample>,
}

impl Default for Gesture {
    fn default() -> Self {
        Self {
            scale: 1.,
            x: 0.,
            y: 0.,
            pinch: None,
        }
    }
}

impl Gesture {
    fn update(
        &mut self,
        sample: PointerSample,
        dpi_scale: f32,
        [scale, _, _, _, x, y]: [f32; 6],
        mut send: impl FnMut(PointerInput),
    ) {
        let ratio = scale / self.scale;
        if !ratio.is_finite() || ratio <= 0. || !x.is_finite() || !y.is_finite() {
            return;
        }
        // Zoom also translates around its focal point, even when crossing 1x.
        if ratio != 1. {
            if self.pinch.replace(sample).is_none() {
                send(PointerInput::Pinch {
                    sample,
                    scale: 1.,
                    phase: PinchPhase::Start,
                });
            }
            send(PointerInput::Pinch {
                sample,
                scale: ratio,
                phase: PinchPhase::Update,
            });
        } else if self.pinch.is_none() && (self.x != x || self.y != y) {
            send(PointerInput::Scroll(
                sample,
                ScrollDelta {
                    x: px((self.x - x) / dpi_scale),
                    y: px((self.y - y) / dpi_scale),
                },
            ));
        }
        self.scale = scale;
        self.x = x;
        self.y = y;
    }
}

#[implement(
    IDirectManipulationViewportEventHandler,
    IDirectManipulationInteractionEventHandler
)]
struct Handler {
    hwnd: RawWindow,
    messages: Weak<Messages>,
    wake: Waker,
    gesture: Cell<Option<Gesture>>,
}

impl Handler {
    fn send(&self, input: PointerInput) {
        if let Some(messages) = self.messages.upgrade() {
            messages
                .queue
                .borrow_mut()
                .push_back(Event::Input(WindowEvent::Pointer(input)));
        }
    }

    fn finish(&self, phase: PinchPhase) -> bool {
        let Some(gesture) = self.gesture.take() else {
            return false;
        };
        if let Some(sample) = gesture.pinch {
            self.send(PointerInput::Pinch {
                sample,
                scale: 1.,
                phase,
            });
        }
        true
    }
}

impl IDirectManipulationInteractionEventHandler_Impl for Handler_Impl {
    fn OnInteraction(
        &self,
        _: Ref<'_, IDirectManipulationViewport2>,
        interaction: DIRECTMANIPULATION_INTERACTION_TYPE,
    ) -> Result<()> {
        match interaction {
            DIRECTMANIPULATION_INTERACTION_BEGIN if self.gesture.get().is_none() => {
                self.gesture.set(Some(Gesture::default()));
                self.wake.wake_by_ref();
            }
            DIRECTMANIPULATION_INTERACTION_END => {
                self.finish(PinchPhase::End);
            }
            _ => {}
        }
        Ok(())
    }
}

impl IDirectManipulationViewportEventHandler_Impl for Handler_Impl {
    fn OnViewportStatusChanged(
        &self,
        viewport: Ref<'_, IDirectManipulationViewport>,
        current: DIRECTMANIPULATION_STATUS,
        previous: DIRECTMANIPULATION_STATUS,
    ) -> Result<()> {
        match current {
            DIRECTMANIPULATION_READY if self.finish(PinchPhase::End) => reset(viewport.ok()?)?,
            DIRECTMANIPULATION_DISABLED => {
                self.finish(PinchPhase::Cancel);
            }
            DIRECTMANIPULATION_RUNNING if previous == DIRECTMANIPULATION_INERTIA => {
                // A new contact interrupted the previous scroll without a reset.
                if let Some(mut gesture) = self.gesture.get() {
                    self.finish(PinchPhase::End);
                    gesture.pinch = None;
                    self.gesture.set(Some(gesture));
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn OnViewportUpdated(&self, _: Ref<'_, IDirectManipulationViewport>) -> Result<()> {
        Ok(())
    }

    fn OnContentUpdated(
        &self,
        _: Ref<'_, IDirectManipulationViewport>,
        content: Ref<'_, IDirectManipulationContent>,
    ) -> Result<()> {
        let mut transform = [0.; 6];
        let mut at = POINT::default();
        // SAFETY: DM borrows the transform buffer only during the callback.
        // The HWND is alive until the handler is unregistered on this thread.
        let dpi = unsafe {
            content.ok()?.GetContentTransform(&mut transform)?;
            if GetCursorPos(&mut at) == 0 {
                return Ok(());
            }
            GetDpiForWindow(self.hwnd)
        };
        if let Some(position) = Input::logical_position(self.hwnd, at, true)
            && let Some(mut gesture) = self.gesture.get()
        {
            let sample = PointerSample {
                id: input::MOUSE,
                kind: PointerKind::Mouse,
                position,
                modifiers: input::modifiers(None),
            };
            gesture.update(sample, dpi as f32 / 96., transform, |input| {
                self.send(input)
            });
            self.gesture.set(Some(gesture));
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../tests/unit/touchpad.rs"]
mod tests;
