mod extract;
mod ffi;
mod session;

use anyhow::Result;
use solor_media_core::{
    MediaSource, VideoBackend, VideoFrameExtractor, VideoObserver, VideoOpenCancellation,
    VideoSession,
};
use std::sync::Arc;

impl VideoBackend for crate::SystemVideoBackend {
    fn open_frame_extractor(
        &mut self,
        source: &MediaSource,
    ) -> Result<Box<dyn VideoFrameExtractor>> {
        Ok(Box::new(extract::MacFrameExtractor::open(source)?))
    }

    fn open(
        &mut self,
        source: &MediaSource,
        notify: VideoObserver,
        cancel: &VideoOpenCancellation,
    ) -> Result<Box<dyn VideoSession>> {
        Ok(Box::new(session::MacVideoSession::open(
            source,
            notify,
            cancel,
            self.subtitle_cues,
            None,
        )?))
    }

    fn open_with_iosurface(
        &mut self,
        source: &MediaSource,
        notify: VideoObserver,
        cancel: &VideoOpenCancellation,
        present: Arc<
            dyn Fn(solor_media_core::frame::IoSurfaceVideoFrame) -> Result<()> + Send + Sync,
        >,
    ) -> Result<Box<dyn VideoSession>> {
        Ok(Box::new(session::MacVideoSession::open(
            source,
            notify,
            cancel,
            self.subtitle_cues,
            Some(present),
        )?))
    }
}

#[cfg(test)]
#[path = "../../tests/unit/macos_video.rs"]
mod tests;
