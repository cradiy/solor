use solor_io::web::BrowserResource;
use web_sys::{HtmlVideoElement, VideoFrame, VideoPixelFormat};

struct OwnedFrame(VideoFrame);

impl Drop for OwnedFrame {
    fn drop(&mut self) {
        self.0.close();
    }
}

/// An immutable video frame whose decoder allocation stays on its browser thread.
#[derive(Clone, Debug)]
pub struct BrowserVideoFrame {
    resource: BrowserResource<OwnedFrame>,
    element: Option<BrowserResource<HtmlVideoElement>>,
    width: u32,
    height: u32,
}

impl BrowserVideoFrame {
    /// Takes ownership of a browser frame and closes it when all handles release it.
    pub fn new(frame: VideoFrame) -> Self {
        Self {
            width: frame.display_width(),
            height: frame.display_height(),
            resource: BrowserResource::new(OwnedFrame(frame)),
            element: None,
        }
    }

    /// Associates this snapshot with the element that advances the same video.
    pub fn with_element(mut self, element: BrowserResource<HtmlVideoElement>) -> Self {
        self.element = Some(element);
        self
    }

    /// Returns the live element for an opaque frame on the owning browser thread.
    pub fn opaque_element(&self) -> Option<HtmlVideoElement> {
        use VideoPixelFormat::*;
        let opaque = self.with(|frame| {
            matches!(
                frame.format(),
                Some(
                    I420 | I420p10
                        | I420p12
                        | I422
                        | I422p10
                        | I422p12
                        | I444
                        | I444p10
                        | I444p12
                        | Nv12
                        | Rgbx
                        | Bgrx
                )
            )
        })?;
        if !opaque {
            return None;
        }
        self.element.as_ref()?.with(Clone::clone)
    }

    /// Returns its display width and height in pixels.
    pub fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Borrows the decoder frame on its owner thread.
    pub fn with<R>(&self, f: impl FnOnce(&VideoFrame) -> R) -> Option<R> {
        self.resource.with(|frame| f(&frame.0))
    }
}
