use anyhow::{Context, Result, ensure};
use bytes::Bytes;
use gst::prelude::*;
use gst_video::{VideoFrameExt, video_frame::Readable};
use solor_media_core::{PlaybackState, VideoEvent, VideoFrame, VideoObserver};
use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

// Allow the current frame, its replacement, and a retained draw to overlap.
const MAX_LEASES: usize = 3;

#[derive(Clone)]
pub(super) struct FrameOutput {
    notify: VideoObserver,
    leases: Arc<AtomicUsize>,
}

impl FrameOutput {
    pub fn new(notify: VideoObserver) -> Self {
        Self {
            notify,
            leases: Arc::default(),
        }
    }

    pub fn deliver(
        &self,
        sample: Result<gst::Sample, gst::glib::BoolError>,
    ) -> Result<gst::FlowSuccess, gst::FlowError> {
        let sample = sample.map_err(|_| gst::FlowError::Eos)?;
        match self.frame(&sample) {
            Ok(frame) => {
                (self.notify)(VideoEvent::Frame(frame));
                Ok(gst::FlowSuccess::Ok)
            }
            Err(error) => {
                (self.notify)(VideoEvent::State(PlaybackState::Failed(error.to_string())));
                Err(gst::FlowError::Error)
            }
        }
    }

    fn frame(&self, sample: &gst::Sample) -> Result<VideoFrame> {
        let info = gst_video::VideoInfo::from_caps(sample.caps().context("missing video caps")?)?;
        let buffer = sample.buffer_owned().context("missing video buffer")?;
        let timestamp = buffer.pts().map(|pts| Duration::from_nanos(pts.nseconds()));
        let frame = gst_video::VideoFrame::from_buffer_readable(buffer, &info)
            .map_err(|_| anyhow::anyhow!("failed to map video pixels"))?;
        let (width, height) = (frame.width(), frame.height());
        let row = (width as usize)
            .checked_mul(4)
            .context("invalid video width")?;
        let stride = usize::try_from(frame.plane_stride()[0])?;
        ensure!(
            row > 0 && height > 0 && stride >= row,
            "invalid RGBA video stride"
        );
        let len = stride
            .checked_mul(height as usize)
            .context("invalid video height")?;
        let data = frame
            .plane_data(0)?
            .get(..len)
            .context("incomplete RGBA video frame")?;
        let rgba = if stride != row {
            let mut pixels = Vec::with_capacity(row * height as usize);
            for line in data.chunks_exact(stride) {
                pixels.extend_from_slice(&line[..row]);
            }
            pixels.into()
        } else if can_hold(frame.buffer())
            && self
                .leases
                .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                    (n < MAX_LEASES).then_some(n + 1)
                })
                .is_ok()
        {
            Bytes::from_owner(FrameLease {
                frame,
                leases: self.leases.clone(),
            })
            .slice(..len)
        } else {
            Bytes::copy_from_slice(data)
        };
        Ok(VideoFrame {
            width,
            height,
            timestamp,
            rgba,
        })
    }
}

// A limited decoder pool may need every buffer back before it can emit another frame.
fn can_hold(buffer: &gst::BufferRef) -> bool {
    if buffer.n_memory() != 1
        || !buffer.peek_memory(0).is_type("SystemMemory")
        || buffer.meta::<gst::ParentBufferMeta>().is_some()
    {
        return false;
    }
    // SAFETY: GstBuffer.pool is a public field with no safe accessor. The buffer
    // reference keeps it acquired; it can only return to the pool after this borrow.
    #[allow(unsafe_code)]
    let pool = unsafe {
        let ptr = (*buffer.as_ptr()).pool;
        if ptr.is_null() {
            return true;
        }
        gst::glib::translate::from_glib_borrow::<_, gst::BufferPool>(ptr)
    };
    (pool.type_() == gst_video::VideoBufferPool::static_type()
        || pool.type_() == gst::BufferPool::static_type())
        && pool
            .config()
            .params()
            .is_some_and(|(_, _, _, max)| max == 0)
}

struct FrameLease {
    frame: gst_video::VideoFrame<Readable>,
    leases: Arc<AtomicUsize>,
}

impl AsRef<[u8]> for FrameLease {
    fn as_ref(&self) -> &[u8] {
        self.frame.plane_data(0).expect("validated RGBA plane")
    }
}

impl Drop for FrameLease {
    fn drop(&mut self) {
        self.leases.fetch_sub(1, Ordering::Relaxed);
    }
}
