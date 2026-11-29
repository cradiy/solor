use anyhow::{Context, Result, bail, ensure};
use solor_media_core::frame::{
    ChromaLocation, DmaBufPlane, DmaBufVideoFrame, Nv12DmaBuf, VideoOrientation, YuvMatrix,
    YuvRange,
};
use std::{
    os::fd::{AsFd, BorrowedFd, RawFd},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

use super::frames::MAX_LEASES;

const DRM_FORMAT_MOD_INVALID: u64 = 0x00ff_ffff_ffff_ffff;
const NV12: u32 = u32::from_le_bytes(*b"NV12");

pub(super) type Presenter = Arc<dyn Fn(DmaBufVideoFrame) -> Result<()> + Send + Sync>;

/// Keeps the decoder's allocation out of its pool until the consumer releases it.
struct DecoderBuffer {
    _buffer: gst::Buffer,
    fd: RawFd,
    leases: Arc<AtomicUsize>,
}

impl AsFd for DecoderBuffer {
    #[allow(unsafe_code)]
    fn as_fd(&self) -> BorrowedFd<'_> {
        // SAFETY: The retained GstBuffer owns the DMA-BUF memory containing this fd.
        unsafe { BorrowedFd::borrow_raw(self.fd) }
    }
}

impl Drop for DecoderBuffer {
    fn drop(&mut self) {
        self.leases.fetch_sub(1, Ordering::Relaxed);
    }
}

pub(super) fn output_caps(modifiers: &[u64]) -> gst::Caps {
    let rgba = gst::Caps::builder("video/x-raw")
        .field("format", "RGBA")
        .field("pixel-aspect-ratio", gst::Fraction::new(1, 1))
        .build();
    let formats = modifiers
        .iter()
        .copied()
        .filter(|&modifier| modifier != DRM_FORMAT_MOD_INVALID)
        .map(|modifier| gst_video::dma_drm_fourcc_to_string(NV12, modifier).to_string());
    let formats = gst::List::new(formats);
    if formats.is_empty() {
        return rgba;
    }
    let even = gst::IntRange::<i32>::with_step(2, i32::MAX - 1, 2);
    let mut caps = gst::Caps::builder("video/x-raw")
        .features(["memory:DMABuf"])
        .field("format", "DMA_DRM")
        .field("drm-format", formats)
        .field("width", even)
        .field("height", even)
        .field("interlace-mode", "progressive")
        .field("pixel-aspect-ratio", gst::Fraction::new(1, 1))
        .build();
    caps.make_mut().append(rgba);
    caps
}

pub(super) fn decode(
    sample: &gst::Sample,
    caps: &gst::CapsRef,
    leases: &Arc<AtomicUsize>,
    orientation: VideoOrientation,
) -> Result<Option<DmaBufVideoFrame>> {
    let info = gst_video::VideoInfoDmaDrm::from_caps(caps)?;
    ensure!(info.fourcc() == NV12, "expected a negotiated NV12 frame");
    let buffer = sample.buffer_owned().context("missing decoder buffer")?;
    let size = [info.width(), info.height()];
    let meta = buffer
        .meta::<gst_video::VideoMeta>()
        .context("missing DMA-BUF plane metadata")?;
    ensure!(
        buffer.n_memory() == 1 && meta.n_planes() == 2,
        "expected both NV12 planes in one DMA-BUF"
    );
    ensure!(
        [meta.width(), meta.height()] == size,
        "DMA-BUF extent differs from the video extent"
    );
    ensure!(
        buffer
            .meta::<gst_video::VideoCropMeta>()
            .is_none_or(|crop| crop.rect() == (0, 0, size[0], size[1])),
        "cropped DMA-BUF frames require RGBA conversion"
    );
    let memory = buffer
        .peek_memory(0)
        .downcast_memory_ref::<gst_allocators::DmaBufMemory>()
        .context("missing DMA-BUF memory")?;
    let fd = memory.fd();
    ensure!(fd >= 0, "invalid decoder DMA-BUF descriptor");
    let plane = |index: usize| -> Result<DmaBufPlane> {
        let relative = meta.offset()[index];
        let stride = u32::try_from(meta.stride()[index])?;
        ensure!(
            relative < memory.size() && stride >= size[0],
            "invalid NV12 plane layout"
        );
        Ok(DmaBufPlane {
            offset: memory
                .offset()
                .checked_add(relative)
                .context("DMA-BUF offset overflow")? as u64,
            stride,
        })
    };
    let planes = [plane(0)?, plane(1)?];
    let color = info.colorimetry();
    ensure!(
        !matches!(
            color.transfer(),
            gst_video::VideoTransferFunction::Smpte2084
                | gst_video::VideoTransferFunction::AribStdB67
        ),
        "HDR video requires color conversion"
    );
    let matrix = match color.matrix() {
        gst_video::VideoColorMatrix::Bt601 => YuvMatrix::Bt601,
        gst_video::VideoColorMatrix::Bt709 => YuvMatrix::Bt709,
        matrix => bail!("unsupported NV12 color matrix {matrix:?}"),
    };
    let range = match color.range() {
        gst_video::VideoColorRange::Range0_255 => YuvRange::Full,
        gst_video::VideoColorRange::Range16_235 => YuvRange::Limited,
        range => bail!("unsupported NV12 sample range {range:?}"),
    };
    let chroma = match caps
        .structure(0)
        .and_then(|s| s.get::<&str>("chroma-site").ok())
    {
        Some("jpeg") => ChromaLocation::Center,
        Some("mpeg2") | None => ChromaLocation::Left,
        Some("cosited") => ChromaLocation::TopLeft,
        Some(site) => bail!("unsupported NV12 chroma site {site}"),
    };
    let timestamp = super::stream_interval(sample).map(|(start, _)| start.into());
    if leases
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
            (n < MAX_LEASES).then_some(n + 1)
        })
        .is_err()
    {
        return Ok(None);
    }
    let image = Nv12DmaBuf {
        buffer: Arc::new(DecoderBuffer {
            _buffer: buffer,
            fd,
            leases: leases.clone(),
        }) as Arc<dyn solor_media_core::frame::DmaBufLease>,
        size,
        modifier: info.modifier(),
        planes,
    };
    // SAFETY: The negotiated decoder exports an implicitly synchronized DMA-BUF.
    // The retained GstBuffer prevents pool reuse; both layouts were read from its VideoMeta.
    #[allow(unsafe_code)]
    Ok(Some(unsafe {
        DmaBufVideoFrame::from_decoder(image, timestamp, matrix, range, chroma, orientation)
    }))
}
