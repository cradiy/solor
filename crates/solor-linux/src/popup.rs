//! Wayland popup positioning and controls for externally assigned roles.
use crate::surface_control::{BackdropRequest, Control, InputRegion};
use solor::platform::{BackdropCapabilities, BackdropRegion};
use solor::{layout::Size, px};
use std::io;

pub use solor::platform::SurfaceRect;
pub use wayland_client::{Connection, protocol::wl_surface::WlSurface};

/// Controls one popup from the panel or input-method thread.
#[derive(Clone, Debug)]
pub struct PopupHandle(pub(crate) Control);

impl PopupHandle {
    /// Creates an initially hidden popup handle.
    pub fn new() -> io::Result<Self> {
        Ok(Self(Control::new(false)?))
    }

    /// Shows or updates the popup at its measured logical size. The size rounds
    /// outward. Rectangles accept input in surface coordinates; `None` accepts
    /// the entire surface and an empty slice passes all input through.
    pub fn show(&self, size: Size, input: Option<&[SurfaceRect]>) -> io::Result<()> {
        let size = Size {
            width: px(size.width.get().ceil()),
            height: px(size.height.get().ceil()),
        };
        let valid_dimension =
            |px: solor::Pixels| (1.0..=f64::from(i32::MAX)).contains(&f64::from(px));
        if !valid_dimension(size.width) || !valid_dimension(size.height) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "popup size must fit positive Wayland surface coordinates",
            ));
        }
        let region = InputRegion::from_rects(input)?;
        self.0.update(|state| {
            state.size = Some(size);
            state.region = Some(region);
            state.visible = Some(true);
            true
        })
    }

    /// Returns the most recently advertised desktop backdrop capabilities.
    pub fn backdrop_capabilities(&self) -> BackdropCapabilities {
        self.0.backdrop_capabilities()
    }

    /// Replaces the surface backdrop, including ordinary blur. An empty slice clears it.
    pub fn set_backdrop_regions(&self, regions: &[BackdropRegion]) -> io::Result<()> {
        self.0.set_backdrop(BackdropRequest::optical(regions)?)
    }

    /// Requests compositor blur behind these popup-local rectangles. An empty slice clears it.
    pub fn set_background_blur_region(&self, rects: &[SurfaceRect]) -> io::Result<()> {
        self.0.set_backdrop(BackdropRequest::blur(rects)?)
    }

    /// Unmaps the popup while retaining its role and mounted UI.
    pub fn hide(&self) -> io::Result<()> {
        self.0.set_visible(false)
    }

    /// Closes the popup and wakes the panel thread.
    pub fn close(&self) -> io::Result<()> {
        self.0.close()
    }
}
