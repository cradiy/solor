use anyhow::{Context, Result, anyhow, ensure};
use block2::RcBlock;
use bytes::Bytes;
use objc2::{
    Encode, Encoding, RefEncode, msg_send,
    rc::Retained,
    runtime::{AnyObject, Bool},
};
use objc2_core_foundation::{CGFloat, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGColorSpace, CGContext, CGImage, CGImageAlphaInfo,
};
use objc2_foundation::{NSArray, NSDictionary, NSError, NSString, NSURL};
use solor_media_core::{
    MediaSource, VideoFrame,
    frame::{IoSurfaceLease, IoSurfaceVideoFrame},
};
use std::{
    ffi::c_void,
    io::{Error, ErrorKind},
    ptr::NonNull,
    sync::{Arc, Condvar, Mutex},
    time::Duration,
};

pub(crate) const CMTIME_FLAGS_VALID: u32 = 1 << 0;
const CMTIME_FLAGS_POSITIVE_INFINITY: u32 = 1 << 2;
const CMTIME_FLAGS_NEGATIVE_INFINITY: u32 = 1 << 3;
const CMTIME_FLAGS_INDEFINITE: u32 = 1 << 4;
const CMTIME_FLAGS_IMPLIED_MASK: u32 =
    CMTIME_FLAGS_POSITIVE_INFINITY | CMTIME_FLAGS_NEGATIVE_INFINITY | CMTIME_FLAGS_INDEFINITE;

const CMTIME_TIMESCALE: i32 = 600_000;

pub(crate) const K_CV_PIXEL_FORMAT_32_BGRA: u32 = u32::from_be_bytes(*b"BGRA");
const K_CV_PIXEL_BUFFER_LOCK_READ_ONLY: u64 = 1;

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CMTime {
    pub(crate) value: i64,
    pub(crate) timescale: i32,
    pub(crate) flags: u32,
    pub(crate) epoch: i64,
}

impl CMTime {
    pub(crate) const ZERO: Self = Self {
        value: 0,
        timescale: 1,
        flags: CMTIME_FLAGS_VALID,
        epoch: 0,
    };

    pub(crate) fn is_numeric(self) -> bool {
        (self.flags & (CMTIME_FLAGS_VALID | CMTIME_FLAGS_IMPLIED_MASK)) == CMTIME_FLAGS_VALID
    }
}

#[allow(unsafe_code)]
// SAFETY: Matches Apple CoreMedia's `@encode(CMTime)` (`{?=qiIq}`) with identical C layout.
unsafe impl objc2::Encode for CMTime {
    const ENCODING: Encoding = Encoding::Struct(
        "?",
        &[i64::ENCODING, i32::ENCODING, u32::ENCODING, i64::ENCODING],
    );
}

#[allow(unsafe_code)]
// SAFETY: Matches pointer encoding for `CMTime*`.
unsafe impl RefEncode for CMTime {
    const ENCODING_REF: Encoding = Encoding::Pointer(&Self::ENCODING);
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CMTimeRange {
    pub(crate) start: CMTime,
    pub(crate) duration: CMTime,
}

#[allow(unsafe_code)]
// SAFETY: Matches Apple CoreMedia's `@encode(CMTimeRange)` (`{?={?=qiIq}{?=qiIq}}`).
unsafe impl objc2::Encode for CMTimeRange {
    const ENCODING: Encoding = Encoding::Struct("?", &[CMTime::ENCODING, CMTime::ENCODING]);
}

#[repr(C)]
pub(crate) struct CVBuffer {
    _private: [u8; 0],
}

#[allow(unsafe_code)]
// SAFETY: CoreVideo's `CVPixelBufferRef` is a `typedef CVImageBufferRef`, backed by `struct __CVBuffer`
// whose Objective-C encoding is `^{__CVBuffer=}`.
unsafe impl RefEncode for CVBuffer {
    const ENCODING_REF: Encoding = Encoding::Pointer(&Encoding::Struct("__CVBuffer", &[]));
}

pub(crate) type CVPixelBufferRef = *mut CVBuffer;

#[allow(unsafe_code)]
#[link(name = "CoreMedia", kind = "framework")]
unsafe extern "C" {
    pub(crate) static kCMTimeZero: CMTime;
    pub(crate) static kCMTimePositiveInfinity: CMTime;
    pub(crate) fn CMTimeMakeWithSeconds(seconds: f64, preferred_timescale: i32) -> CMTime;
    pub(crate) fn CMTimeGetSeconds(time: CMTime) -> f64;
}

#[allow(unsafe_code)]
#[link(name = "CoreVideo", kind = "framework")]
unsafe extern "C" {
    pub(crate) static kCVPixelBufferPixelFormatTypeKey: &'static NSString;
    pub(crate) static kCVPixelBufferMetalCompatibilityKey: &'static NSString;
    pub(crate) static kCVPixelBufferIOSurfacePropertiesKey: &'static NSString;
    fn CVPixelBufferLockBaseAddress(pixel_buffer: CVPixelBufferRef, lock_flags: u64) -> i32;
    fn CVPixelBufferUnlockBaseAddress(pixel_buffer: CVPixelBufferRef, lock_flags: u64) -> i32;
    fn CVPixelBufferGetBaseAddress(pixel_buffer: CVPixelBufferRef) -> *mut c_void;
    fn CVPixelBufferGetIOSurface(pixel_buffer: CVPixelBufferRef) -> *mut c_void;
    fn CVPixelBufferGetWidth(pixel_buffer: CVPixelBufferRef) -> usize;
    fn CVPixelBufferGetHeight(pixel_buffer: CVPixelBufferRef) -> usize;
    fn CVPixelBufferGetBytesPerRow(pixel_buffer: CVPixelBufferRef) -> usize;
    pub(crate) fn CVPixelBufferRelease(pixel_buffer: CVPixelBufferRef);
}

#[allow(unsafe_code)]
#[link(name = "QuartzCore", kind = "framework")]
unsafe extern "C" {
    pub(crate) fn CACurrentMediaTime() -> f64;
}

#[repr(C)]
struct VImageBuffer {
    data: *mut c_void,
    height: usize,
    width: usize,
    row_bytes: usize,
}

#[allow(unsafe_code)]
#[link(name = "Accelerate", kind = "framework")]
unsafe extern "C" {
    fn vImagePermuteChannels_ARGB8888(
        src: *const VImageBuffer,
        dest: *const VImageBuffer,
        permute_map: *const u8,
        flags: u32,
    ) -> isize;
}

#[allow(unsafe_code)]
#[link(name = "AVFoundation", kind = "framework")]
unsafe extern "C" {
    pub(crate) static AVURLAssetHTTPHeaderFieldsKey: &'static NSString;
    pub(crate) static AVMediaCharacteristicAudible: &'static NSString;
    pub(crate) static AVMediaCharacteristicLegible: &'static NSString;
    pub(crate) static AVMetadataCommonKeyTitle: &'static NSString;
    pub(crate) static AVMetadataCommonKeyAlbumName: &'static NSString;
    pub(crate) static AVMetadataCommonKeyArtist: &'static NSString;
    pub(crate) static AVMetadataCommonKeyArtwork: &'static NSString;
    pub(crate) static AVPlayerItemDidPlayToEndTimeNotification: &'static NSString;
    pub(crate) static AVPlayerItemFailedToPlayToEndTimeNotification: &'static NSString;
}

/// Wrapper for Objective-C AVFoundation objects whose access is externally synchronized or thread-safe.
#[derive(Clone)]
pub(crate) struct SendObject(pub(crate) Retained<AnyObject>);

#[allow(unsafe_code)]
// SAFETY: `SendObject` only wraps thread-safe AVFoundation/Foundation objects or objects
// accessed strictly through mutex-serialized session / extractor entry points.
unsafe impl Send for SendObject {}

#[allow(unsafe_code)]
// SAFETY: Shared references are either immutable Objective-C handles or protected by caller locking.
unsafe impl Sync for SendObject {}

impl SendObject {
    pub(crate) fn as_ref(&self) -> &AnyObject {
        &self.0
    }
}

pub(crate) fn duration_to_cmtime(duration: Duration) -> CMTime {
    #[allow(unsafe_code)]
    // SAFETY: Pure mathematical conversion in CoreMedia.
    unsafe {
        CMTimeMakeWithSeconds(duration.as_secs_f64(), CMTIME_TIMESCALE)
    }
}

pub(crate) fn cmtime_to_duration(time: CMTime) -> Option<Duration> {
    if !time.is_numeric() {
        return None;
    }
    #[allow(unsafe_code)]
    // SAFETY: Pure mathematical read on valid numeric `CMTime`.
    let secs = unsafe { CMTimeGetSeconds(time) };
    if !secs.is_finite() || secs < 0.0 {
        return None;
    }
    Duration::try_from_secs_f64(secs).ok()
}

pub(crate) fn cmtime_range_to_duration_range(
    range: CMTimeRange,
) -> Option<std::ops::Range<Duration>> {
    let start = cmtime_to_duration(range.start)?;
    let duration = cmtime_to_duration(range.duration)?;
    if duration.is_zero() {
        return None;
    }
    Some(start..start.saturating_add(duration))
}

pub(crate) fn bgra_rows_to_rgba(
    src: &[u8],
    width: usize,
    height: usize,
    bytes_per_row: usize,
) -> Result<Bytes> {
    ensure!(width > 0 && height > 0, "video frame has empty dimensions");
    let row_bytes = width
        .checked_mul(4)
        .context("video row byte count overflows")?;
    ensure!(
        bytes_per_row >= row_bytes,
        "video stride ({bytes_per_row}) is smaller than row width ({row_bytes})"
    );
    let min_src_len = (height - 1)
        .checked_mul(bytes_per_row)
        .and_then(|offset| offset.checked_add(row_bytes))
        .context("video source buffer size overflows")?;
    ensure!(
        src.len() >= min_src_len,
        "video pixel buffer is smaller than expected ({} < {min_src_len})",
        src.len()
    );
    let out_len = row_bytes
        .checked_mul(height)
        .context("RGBA pixel buffer size overflows")?;
    let mut out = Vec::<u8>::with_capacity(out_len);
    let src_buf = VImageBuffer {
        data: src.as_ptr().cast_mut().cast(),
        height,
        width,
        row_bytes: bytes_per_row,
    };
    let dst_buf = VImageBuffer {
        data: out.as_mut_ptr().cast(),
        height,
        width,
        row_bytes,
    };
    const PERMUTE_BGRA_TO_RGBA: [u8; 4] = [2, 1, 0, 3];
    #[allow(unsafe_code)]
    // SAFETY: `src_buf` covers `min_src_len` validated bytes and `dst_buf` has `out_len` bytes of
    // uninitialized capacity that `vImagePermuteChannels_ARGB8888` fills before `set_len(out_len)`.
    let status = unsafe {
        vImagePermuteChannels_ARGB8888(&src_buf, &dst_buf, PERMUTE_BGRA_TO_RGBA.as_ptr(), 0)
    };
    if status == 0 {
        #[allow(unsafe_code)]
        // SAFETY: Accelerate `vImagePermuteChannels_ARGB8888` initialized all `out_len` destination bytes.
        unsafe {
            out.set_len(out_len);
        }
        return Ok(Bytes::from(out));
    }
    out.resize(out_len, 0);
    for row in 0..height {
        let src_row = &src[row * bytes_per_row..row * bytes_per_row + row_bytes];
        let dst_row = &mut out[row * row_bytes..(row + 1) * row_bytes];
        for (px_src, px_dst) in src_row
            .as_chunks::<4>()
            .0
            .iter()
            .zip(dst_row.as_chunks_mut::<4>().0.iter_mut())
        {
            px_dst[0] = px_src[2];
            px_dst[1] = px_src[1];
            px_dst[2] = px_src[0];
            px_dst[3] = px_src[3];
        }
    }
    Ok(Bytes::from(out))
}

pub(crate) fn unpremultiply_rgba_in_place(rgba: &mut [u8]) {
    for px in rgba.as_chunks_mut::<4>().0 {
        let a = px[3];
        if a == 0 {
            px[0] = 0;
            px[1] = 0;
            px[2] = 0;
        } else if a < 255 {
            let a16 = u16::from(a);
            px[0] = ((u16::from(px[0]) * 255 + a16 / 2) / a16).min(255) as u8;
            px[1] = ((u16::from(px[1]) * 255 + a16 / 2) / a16).min(255) as u8;
            px[2] = ((u16::from(px[2]) * 255 + a16 / 2) / a16).min(255) as u8;
        }
    }
}

struct PixelBufferGuard {
    pb: CVPixelBufferRef,
    locked: bool,
}

impl Drop for PixelBufferGuard {
    fn drop(&mut self) {
        if self.pb.is_null() {
            return;
        }
        #[allow(unsafe_code)]
        // SAFETY: `self.pb` is a non-null owned `CVPixelBufferRef` from `copyPixelBufferForItemTime:`.
        unsafe {
            if self.locked {
                CVPixelBufferUnlockBaseAddress(self.pb, K_CV_PIXEL_BUFFER_LOCK_READ_ONLY);
            }
            CVPixelBufferRelease(self.pb);
        }
    }
}

struct CvPixelBufferLease {
    pb: CVPixelBufferRef,
    iosurface: NonNull<c_void>,
}

#[allow(unsafe_code)]
// SAFETY: `CVPixelBufferRef` is reference-counted and kept immutable while read on GPU.
unsafe impl Send for CvPixelBufferLease {}
#[allow(unsafe_code)]
// SAFETY: `CVPixelBufferRef` is read-only for the lifetime of this lease.
unsafe impl Sync for CvPixelBufferLease {}

impl Drop for CvPixelBufferLease {
    fn drop(&mut self) {
        #[allow(unsafe_code)]
        // SAFETY: `self.pb` is a valid owned `CVPixelBufferRef` retained until the lease drops.
        unsafe {
            CVPixelBufferRelease(self.pb);
        }
    }
}

impl IoSurfaceLease for CvPixelBufferLease {
    fn iosurface_ptr(&self) -> NonNull<c_void> {
        self.iosurface
    }
}

pub(crate) enum DecodedPixelBuffer {
    IoSurface(IoSurfaceVideoFrame),
    Cpu(VideoFrame),
}

pub(crate) fn pixel_buffer_to_frame(
    pb: CVPixelBufferRef,
    timestamp: Option<Duration>,
    prefer_iosurface: bool,
) -> Result<DecodedPixelBuffer> {
    ensure!(!pb.is_null(), "video output returned null pixel buffer");
    if prefer_iosurface {
        #[allow(unsafe_code)]
        // SAFETY: `pb` is a valid owned `CVPixelBufferRef`.
        let (surface, width, height) = unsafe {
            (
                CVPixelBufferGetIOSurface(pb),
                CVPixelBufferGetWidth(pb),
                CVPixelBufferGetHeight(pb),
            )
        };
        if let Some(iosurface) = NonNull::new(surface)
            && width > 0
            && height > 0
            && let (Ok(width_u32), Ok(height_u32)) = (u32::try_from(width), u32::try_from(height))
        {
            let lease = Arc::new(CvPixelBufferLease { pb, iosurface });
            #[allow(unsafe_code)]
            // SAFETY: `AVPlayerItemVideoOutput` was configured for `BGRA` and `MetalCompatibility`,
            // and `CvPixelBufferLease` keeps `pb` (and its backing `IOSurface`) alive until dropped.
            let frame = unsafe {
                IoSurfaceVideoFrame::from_decoder(lease, [width_u32, height_u32], timestamp)
            };
            return Ok(DecodedPixelBuffer::IoSurface(frame));
        }
    }
    pixel_buffer_to_video_frame(pb, timestamp).map(DecodedPixelBuffer::Cpu)
}

pub(crate) fn pixel_buffer_to_video_frame(
    pb: CVPixelBufferRef,
    timestamp: Option<Duration>,
) -> Result<VideoFrame> {
    ensure!(!pb.is_null(), "video output returned null pixel buffer");
    let mut guard = PixelBufferGuard { pb, locked: false };
    #[allow(unsafe_code)]
    // SAFETY: `guard.pb` is non-null and retained for the duration of this scope.
    let status =
        unsafe { CVPixelBufferLockBaseAddress(guard.pb, K_CV_PIXEL_BUFFER_LOCK_READ_ONLY) };
    ensure!(
        status == 0,
        "failed to lock CVPixelBuffer (status {status})"
    );
    guard.locked = true;

    #[allow(unsafe_code)]
    // SAFETY: Base address is locked read-only and dimensions reflect the locked buffer.
    let (width, height, bytes_per_row, base_ptr) = unsafe {
        (
            CVPixelBufferGetWidth(guard.pb),
            CVPixelBufferGetHeight(guard.pb),
            CVPixelBufferGetBytesPerRow(guard.pb),
            CVPixelBufferGetBaseAddress(guard.pb),
        )
    };
    ensure!(
        !base_ptr.is_null(),
        "locked CVPixelBuffer has null base address"
    );
    let row_bytes = width
        .checked_mul(4)
        .context("video row byte count overflows")?;
    ensure!(width > 0 && height > 0, "video frame has empty dimensions");
    ensure!(
        bytes_per_row >= row_bytes,
        "unexpected CVPixelBuffer stride ({bytes_per_row} < {row_bytes})"
    );
    let slice_len = (height - 1)
        .checked_mul(bytes_per_row)
        .and_then(|n| n.checked_add(row_bytes))
        .context("video pixel slice overflows")?;
    #[allow(unsafe_code)]
    // SAFETY: CoreVideo guarantees at least `bytes_per_row * height` (and thus `slice_len`)
    // readable bytes while the buffer is locked read-only.
    let src = unsafe { std::slice::from_raw_parts(base_ptr.cast::<u8>(), slice_len) };
    let rgba = bgra_rows_to_rgba(src, width, height, bytes_per_row)?;
    let width_u32 = u32::try_from(width).context("video frame width exceeds u32")?;
    let height_u32 = u32::try_from(height).context("video frame height exceeds u32")?;
    Ok(VideoFrame {
        width: width_u32,
        height: height_u32,
        timestamp,
        rgba,
    })
}

pub(crate) fn cg_image_to_video_frame(
    image: &CGImage,
    timestamp: Option<Duration>,
) -> Result<VideoFrame> {
    let width = CGImage::width(Some(image));
    let height = CGImage::height(Some(image));
    ensure!(width > 0 && height > 0, "extracted CGImage is empty");
    let width_u32 = u32::try_from(width).context("extracted image width exceeds u32")?;
    let height_u32 = u32::try_from(height).context("extracted image height exceeds u32")?;
    let bytes_per_row = width
        .checked_mul(4)
        .context("extracted image stride overflows")?;
    let total_bytes = bytes_per_row
        .checked_mul(height)
        .context("extracted image buffer overflows")?;

    let alpha_info = CGImage::alpha_info(Some(image));
    let has_alpha = matches!(
        alpha_info,
        CGImageAlphaInfo::PremultipliedFirst
            | CGImageAlphaInfo::PremultipliedLast
            | CGImageAlphaInfo::First
            | CGImageAlphaInfo::Last
    );
    let target_alpha = if has_alpha {
        CGImageAlphaInfo::PremultipliedLast.0
    } else {
        CGImageAlphaInfo::NoneSkipLast.0
    };

    let color_space =
        CGColorSpace::new_device_rgb().context("failed to create RGB device color space")?;
    let mut pixels = vec![0_u8; total_bytes];
    #[allow(unsafe_code)]
    // SAFETY: `pixels` stays alive and exclusively pinned while `ctx` draws into its backing
    // memory, and `ctx` is dropped before `pixels` is read or moved.
    let ctx = unsafe {
        CGBitmapContextCreate(
            pixels.as_mut_ptr().cast(),
            width,
            height,
            8,
            bytes_per_row,
            Some(&color_space),
            target_alpha,
        )
    }
    .context("failed to create CGBitmapContext for video frame")?;

    let rect = CGRect::new(
        CGPoint::new(0.0, 0.0),
        CGSize::new(width as CGFloat, height as CGFloat),
    );
    CGContext::draw_image(Some(&ctx), rect, Some(image));
    drop(ctx);

    if has_alpha {
        unpremultiply_rgba_in_place(&mut pixels);
    } else {
        for px in pixels.as_chunks_mut::<4>().0 {
            px[3] = 255;
        }
    }

    Ok(VideoFrame {
        width: width_u32,
        height: height_u32,
        timestamp,
        rgba: Bytes::from(pixels),
    })
}

pub(crate) fn build_url_asset(source: &MediaSource) -> Result<Retained<AnyObject>> {
    match source {
        MediaSource::File(path) => {
            let url = NSURL::from_file_path(path).with_context(|| {
                format!("cannot convert video file path {} to NSURL", path.display())
            })?;
            #[allow(unsafe_code)]
            // SAFETY: `AVURLAsset::URLAssetWithURL:options:` accepts a valid file `NSURL`.
            let asset: Option<Retained<AnyObject>> = unsafe {
                msg_send![
                    objc2::class!(AVURLAsset),
                    URLAssetWithURL: &*url,
                    options: Option::<&AnyObject>::None
                ]
            };
            asset.context("AVURLAsset returned nil for file path")
        }
        MediaSource::Handle(handle) => {
            let path = handle.path().ok_or_else(|| {
                Error::new(
                    ErrorKind::Unsupported,
                    "Apple AVFoundation playback requires a local file path",
                )
            })?;
            let url = NSURL::from_file_path(path).with_context(|| {
                format!(
                    "cannot convert file handle path {} to NSURL",
                    path.display()
                )
            })?;
            #[allow(unsafe_code)]
            // SAFETY: `AVURLAsset::URLAssetWithURL:options:` accepts a valid file `NSURL`.
            let asset: Option<Retained<AnyObject>> = unsafe {
                msg_send![
                    objc2::class!(AVURLAsset),
                    URLAssetWithURL: &*url,
                    options: Option::<&AnyObject>::None
                ]
            };
            asset.context("AVURLAsset returned nil for file handle")
        }
        MediaSource::Url(request) => {
            let url_str = NSString::from_str(request.url().as_str());
            let url = NSURL::URLWithString(&url_str)
                .with_context(|| format!("invalid media URL: {}", request.url()))?;
            let options = if request.headers().is_empty() {
                None
            } else {
                let mut h_keys = Vec::with_capacity(request.headers().len());
                let mut h_vals = Vec::with_capacity(request.headers().len());
                for (k, v) in request.headers() {
                    h_keys.push(NSString::from_str(k));
                    h_vals.push(NSString::from_str(v));
                }
                let k_refs: Vec<&NSString> = h_keys.iter().map(|s| &**s).collect();
                let v_refs: Vec<&AnyObject> = h_vals.iter().map(|s| &***s as &AnyObject).collect();
                let headers_dict = NSDictionary::from_slices(&k_refs, &v_refs);
                #[allow(unsafe_code)]
                // SAFETY: `AVURLAssetHTTPHeaderFieldsKey` is an immutable AVFoundation constant.
                let opt_key = unsafe { AVURLAssetHTTPHeaderFieldsKey };
                let opt_val: &AnyObject = &*headers_dict as &AnyObject;
                Some(NSDictionary::from_slices(&[opt_key], &[opt_val]))
            };
            #[allow(unsafe_code)]
            // SAFETY: `AVURLAsset::URLAssetWithURL:options:` accepts a valid `NSURL` and optional
            // dictionary keyed by `AVURLAssetHTTPHeaderFieldsKey`.
            let asset: Option<Retained<AnyObject>> = unsafe {
                msg_send![
                    objc2::class!(AVURLAsset),
                    URLAssetWithURL: &*url,
                    options: options.as_deref()
                ]
            };
            asset.context("AVURLAsset returned nil for URL")
        }
    }
}

pub(crate) fn load_asset_duration(asset: &AnyObject) -> Option<Duration> {
    let key = NSString::from_str("duration");
    let keys = NSArray::from_slice(&[&*key]);
    let state = Arc::new((Mutex::new(false), Condvar::new()));
    let state_cb = state.clone();
    let block = RcBlock::new(move || {
        let (lock, cvar) = &*state_cb;
        if let Ok(mut done) = lock.lock() {
            *done = true;
            cvar.notify_all();
        }
    });
    #[allow(unsafe_code)]
    // SAFETY: `asset` conforms to `AVAsynchronousKeyValueLoading` and `block` takes no arguments.
    unsafe {
        let _: () = msg_send![
            asset,
            loadValuesAsynchronouslyForKeys: &*keys,
            completionHandler: &*block
        ];
    }
    let (lock, cvar) = &*state;
    if let Ok(done) = lock.lock() {
        let _ = cvar.wait_timeout_while(done, Duration::from_secs(10), |d| !*d);
    }
    #[allow(unsafe_code)]
    // SAFETY: `duration` on `AVAsset` returns a `CMTime` struct.
    let dur: CMTime = unsafe { msg_send![asset, duration] };
    cmtime_to_duration(dur)
}

pub(crate) fn nserror_description(err: &NSError) -> String {
    err.localizedDescription().to_string()
}

pub(crate) fn opt_nserror_message(err: Option<&NSError>, fallback: &str) -> anyhow::Error {
    match err {
        Some(e) => anyhow!("{}", nserror_description(e)),
        None => anyhow!("{fallback}"),
    }
}

#[allow(dead_code)]
pub(crate) fn nsbool(value: bool) -> Bool {
    Bool::new(value)
}
