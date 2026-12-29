use super::*;
use solor::{
    layout::Size,
    platform::{PopupOptions, SurfaceRect, popup_geometry::InputRegion},
};

pub(super) struct Popup {
    pub options: PopupOptions,
    pub size: Cell<Size>,
}

impl WindowsApplication {
    /// Opens an owned, anchored Win32 popup with CPU presentation.
    pub fn build_popup(
        &self,
        options: PopupOptions,
        build: impl FnOnce(WindowHandle) -> Result<Box<dyn WindowHandler<Rgba8>>>,
    ) -> Result<WindowHandle> {
        self.open_popup::<Rgba8>(options, |window, _| build(window.handle()))
    }

    pub(super) fn open_popup<T: Target + 'static>(
        &self,
        mut popup: PopupOptions,
        build: impl FnOnce(&Rc<Window>, &Runtime) -> Result<Box<dyn WindowHandler<T>>>,
    ) -> Result<WindowHandle> {
        let runtime = self.0.upgrade().context("application has exited")?;
        let parent = popup
            .parent
            .take()
            .or_else(|| runtime.input_window.borrow().clone())
            .context("a popup needs a parent window or a triggering input event")?;
        let mut options = WindowOptions::new("")
            .parent(&parent)
            .skip_taskbar(true)
            .resizable(false);
        options.size = popup.size;
        options.native_decorations = false;
        options.background = popup.background;
        self.open(
            options,
            Role::Popup(Box::new(Popup {
                size: Cell::new(popup.size),
                options: popup,
            })),
            build,
        )
    }

    fn with_popup(
        &self,
        handle: &WindowHandle,
        f: impl FnOnce(&Window, &Popup) -> Result<()>,
    ) -> Result<()> {
        handle
            .with_platform_window::<Window, _>(|w| {
                ensure!(w.belongs_to(self), "popup belongs to another application");
                f(w, w.popup.as_deref().context("window is not a popup")?)
            })
            .context("popup is not open")?
    }

    /// Repositions the popup using its original anchor and the requested logical size.
    pub fn resize_popup(&self, handle: &WindowHandle, size: Size) -> Result<()> {
        self.with_popup(handle, |w, popup| {
            w.position_popup(popup, size)?;
            popup.size.set(size);
            w.request_redraw();
            Ok(())
        })
    }

    /// Restricts pointer input to popup-local rectangles. An empty slice passes all input through.
    pub fn set_popup_input_region(
        &self,
        handle: &WindowHandle,
        rects: Option<&[SurfaceRect]>,
    ) -> Result<()> {
        self.with_popup(handle, |w, _| {
            w.native.set_popup_region(InputRegion::from_rects(rects)?);
            Ok(())
        })
    }
}

impl Window {
    pub(super) fn position_popup(&self, popup: &Popup, size: Size) -> Result<()> {
        self.parent()
            .and_then(|parent| {
                parent.with_platform_window::<Window, _>(|owner| {
                    ensure!(
                        !owner.blocked(),
                        "popup parent is blocked by a modal window"
                    );
                    let mut options = popup.options.clone();
                    options.size = size;
                    self.native.place_popup(&owner.native, &options)
                })
            })
            .context("popup parent closed")?
    }

    pub(super) fn sync_popup(&self) {
        let Some(popup) = &self.popup else { return };
        if popup.options.grab && self.native.mapped() && !self.native.active_popup_branch() {
            self.close();
        }
    }
}
