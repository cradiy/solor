use solor_io::web::BrowserResource;
use web_sys::VideoFrame;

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
        }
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
