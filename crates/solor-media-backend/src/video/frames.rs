use anyhow::{Context, Result, ensure};
use bytes::Bytes;
use gst::prelude::*;
use gst_video::{VideoFrameExt, video_frame::Readable};
use solor_media_core::frame::VideoOrientation;
use solor_media_core::{PlaybackState, VideoEvent, VideoFrame, VideoObserver};
use std::sync::{
    Arc, Mutex, OnceLock, Weak,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

#[cfg(test)]
#[path = "../../tests/unit/video_crop.rs"]
mod tests;

// Allow the current frame, its replacement, and a retained draw to overlap.
pub(super) const MAX_LEASES: usize = 3;

pub(super) struct FrameOutput {
    notify: VideoObserver,
    pub(super) rgba: Arc<RgbaOutput>,
    present: Option<super::dma_buf::Presenter>,
    rejected: OnceLock<Option<gst::ClockTime>>,
    suppress: AtomicBool,
    rgba_only: AtomicBool,
    transport: Weak<Mutex<super::Transport>>,
}

#[derive(Default)]
pub(super) struct RgbaOutput {
    orientation: Mutex<VideoOrientation>,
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
            rgba: Arc::default(),
            rejected: OnceLock::new(),
            suppress: AtomicBool::new(false),
            rgba_only: AtomicBool::new(present.is_none()),
            present,
            transport,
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
                    && let Err(e) = transport.lock().unwrap().use_rgba(&output, None)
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
            let orientation = *self.rgba.orientation.lock().unwrap();
            if let Err(error) = super::dma_buf::decode(sample, caps, &self.rgba.leases, orientation)
                .and_then(|frame| frame.map_or(Ok(()), &**present))
            {
                let position = super::stream_interval(sample).map(|(start, _)| start);
                self.request_rgba(sink, position, &error);
            }
        } else if !self.suppress.load(Ordering::Acquire) {
            (self.notify)(VideoEvent::Frame(self.rgba.frame(sample)?));
        }
        Ok(())
    }
}

impl RgbaOutput {
    pub fn watch_orientation(self: &Arc<Self>, pad: &gst::Pad) {
        let output = self.clone();
        pad.add_probe(gst::PadProbeType::EVENT_DOWNSTREAM, move |_, info| {
            use gst_video::VideoOrientationMethod as Method;
            let direction = match info.event().map(|event| event.view()) {
                Some(gst::EventView::StreamStart(_)) => Some(Method::Identity),
                Some(gst::EventView::Tag(event)) => Method::from_tag(event.tag()),
                _ => None,
            };
            if let Some(direction) = direction {
                *output.orientation.lock().unwrap() = VideoOrientation {
                    transpose: matches!(
                        direction,
                        Method::_90r | Method::_90l | Method::UlLr | Method::UrLl
                    ),
                    flip_x: matches!(
                        direction,
                        Method::Horiz | Method::_180 | Method::_90r | Method::UrLl
                    ),
                    flip_y: matches!(
                        direction,
                        Method::Vert | Method::_180 | Method::_90l | Method::UrLl
                    ),
                };
            }
            gst::PadProbeReturn::Ok
        });
    }

    pub(super) fn frame(&self, sample: &gst::Sample) -> Result<VideoFrame> {
        let info = gst_video::VideoInfo::from_caps(sample.caps().context("missing video caps")?)?;
        let buffer = sample.buffer_owned().context("missing video buffer")?;
        let timestamp = super::stream_interval(sample).map(|(start, _)| start.into());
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
        let orientation = *self.orientation.lock().unwrap();
        let [display_width, display_height] = orientation.display_size([width, height]);
        let rgba = if orientation != VideoOrientation::default() {
            let start = x as usize * 4;
            orient_rgba(
                &data[start..],
                stride,
                width as usize,
                height as usize,
                orientation,
            )
        } else if stride != row {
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
            width: display_width,
            height: display_height,
            timestamp,
            rgba,
        })
    }
}

fn orient_rgba(
    data: &[u8],
    stride: usize,
    width: usize,
    height: usize,
    orientation: VideoOrientation,
) -> Bytes {
    let (columns, rows, x_step, y_step) = if orientation.transpose {
        (height, width, stride, 4)
    } else {
        (width, height, 4, stride)
    };
    let mut pixels = Vec::with_capacity(columns * rows * 4);
    for y in 0..rows {
        let base = (if orientation.flip_y { rows - 1 - y } else { y }) * y_step;
        if x_step == 4 && !orientation.flip_x {
            pixels.extend_from_slice(&data[base..base + columns * 4]);
        } else {
            for x in 0..columns {
                let offset = base
                    + (if orientation.flip_x {
                        columns - 1 - x
                    } else {
                        x
                    }) * x_step;
                pixels.extend_from_slice(&data[offset..offset + 4]);
            }
        }
    }
    pixels.into()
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
