use anyhow::{Context, Result, ensure};
use bytes::Bytes;
use gst::prelude::*;
use gst_video::{VideoFrameExt, video_frame::Readable};
use solor_media_core::{PlaybackState, VideoEvent, VideoFrame, VideoObserver};
use std::{
    sync::{
        Arc, Mutex, OnceLock, Weak,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

#[cfg(test)]
#[path = "../../tests/unit/video_crop.rs"]
mod tests;

// Allow the current frame, its replacement, and a retained draw to overlap.
pub(super) const MAX_LEASES: usize = 3;

pub(super) struct FrameOutput {
    notify: VideoObserver,
    present: Option<super::dma_buf::Presenter>,
    rejected: OnceLock<Option<gst::ClockTime>>,
    suppress: AtomicBool,
    rgba_only: AtomicBool,
    transport: Weak<Mutex<super::Transport>>,
    leases: Arc<AtomicUsize>,
}

impl FrameOutput {
    pub fn new(
        notify: VideoObserver,
        present: Option<super::dma_buf::Presenter>,
        transport: Weak<Mutex<super::Transport>>,
    ) -> Self {
        Self {
            notify,
            rejected: OnceLock::new(),
            suppress: AtomicBool::new(false),
            rgba_only: AtomicBool::new(present.is_none()),
            present,
            transport,
            leases: Arc::default(),
        }
    }

    pub fn rejected(&self) -> bool {
        self.rejected.get().is_some()
    }

    pub fn rejected_position(&self) -> Option<gst::ClockTime> {
        self.rejected.get().copied().flatten()
    }

    pub fn suppress_frames(&self, suppress: bool) {
        self.suppress.store(suppress, Ordering::Release);
    }

    pub fn using_rgba(&self) {
        self.rgba_only.store(true, Ordering::Release);
    }

    pub fn request_rgba(
        self: &Arc<Self>,
        sink: &gst_app::AppSink,
        position: Option<gst::ClockTime>,
        error: &dyn std::fmt::Display,
    ) -> bool {
        if self.rgba_only.load(Ordering::Acquire) {
            return false;
        }
        if self.rejected.set(position).is_ok() {
            gst::warning!(
                gst::CAT_RUST,
                obj = sink,
                "Switching video output to RGBA: {error:#}"
            );
            let output = self.clone();
            // State changes must run outside the streaming thread and serialize with seeks.
            sink.call_async(move |_| {
                if let Some(transport) = output.transport.upgrade()
                    && let Err(e) = transport.lock().unwrap().use_rgba(&output, false)
                {
                    (output.notify)(VideoEvent::State(PlaybackState::Failed(format!(
                        "switching to RGBA: {e:#}"
                    ))));
                }
            });
        }
        true
    }

    pub fn deliver(
        self: &Arc<Self>,
        sink: &gst_app::AppSink,
        sample: Result<gst::Sample, gst::glib::BoolError>,
    ) -> Result<gst::FlowSuccess, gst::FlowError> {
        let sample = sample.map_err(|_| gst::FlowError::Flushing)?;
        if let Err(error) = self.publish(sink, &sample) {
            (self.notify)(VideoEvent::State(PlaybackState::Failed(error.to_string())));
            return Err(gst::FlowError::Error);
        }
        Ok(gst::FlowSuccess::Ok)
    }

    fn publish(self: &Arc<Self>, sink: &gst_app::AppSink, sample: &gst::Sample) -> Result<()> {
        let caps = sample.caps().context("missing video caps")?;
        if gst_video::is_dma_drm_caps(caps) {
            let present = self.present.as_ref().context("unexpected DMA-BUF frame")?;
            if self.rejected() {
                return Ok(());
            }
            if let Err(error) = super::dma_buf::decode(sample, caps, &self.leases)
                .and_then(|frame| frame.map_or(Ok(()), &**present))
            {
                let position = sample
                    .segment()
                    .and_then(|s| s.downcast_ref::<gst::ClockTime>())
                    .and_then(|segment| segment.to_stream_time(sample.buffer()?.pts()?));
                self.request_rgba(sink, position, &error);
            }
        } else if !self.suppress.load(Ordering::Acquire) {
            (self.notify)(VideoEvent::Frame(self.frame(sample)?));
        }
        Ok(())
    }

    fn frame(&self, sample: &gst::Sample) -> Result<VideoFrame> {
        let info = gst_video::VideoInfo::from_caps(sample.caps().context("missing video caps")?)?;
        let buffer = sample.buffer_owned().context("missing video buffer")?;
        let timestamp = buffer.pts().map(|pts| Duration::from_nanos(pts.nseconds()));
        let frame = gst_video::VideoFrame::from_buffer_readable(buffer, &info)
            .map_err(|_| anyhow::anyhow!("failed to map video pixels"))?;
        let (x, y, width, height) = frame
            .buffer()
            .meta::<gst_video::VideoCropMeta>()
            .map_or((0, 0, frame.width(), frame.height()), |meta| meta.rect());
        ensure!(
            width > 0
                && height > 0
                && x.checked_add(width).is_some_and(|end| end <= frame.width())
                && y.checked_add(height)
                    .is_some_and(|end| end <= frame.height()),
            "invalid visible video region"
        );
        let coded_row = (frame.width() as usize)
            .checked_mul(4)
            .context("invalid video width")?;
        let stride = usize::try_from(frame.plane_stride()[0])?;
        ensure!(stride >= coded_row, "invalid RGBA video stride");
        let end = stride
            .checked_mul((y + height) as usize)
            .context("invalid video height")?;
        let rows = y as usize * stride..end;
        let data = frame
            .plane_data(0)?
            .get(rows.clone())
            .context("incomplete RGBA video frame")?;
        let row = width as usize * 4;
        let rgba = if stride != row {
            let start = x as usize * 4;
            let mut pixels = Vec::with_capacity(row * height as usize);
            for line in data.chunks_exact(stride) {
                pixels.extend_from_slice(&line[start..start + row]);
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
            .slice(rows)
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
