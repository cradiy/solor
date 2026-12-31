//! Color encoding and external memory layouts for decoded video.

/// Maps the decoded pixel grid to display coordinates, swapping axes before reflections.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VideoOrientation {
    /// Exchange horizontal and vertical coordinates.
    pub transpose: bool,
    /// Reverse the display's horizontal axis.
    pub flip_x: bool,
    /// Reverse the display's vertical axis.
    pub flip_y: bool,
}

impl VideoOrientation {
    /// Size of the upright image for a decoded width and height.
    pub fn display_size(self, [width, height]: [u32; 2]) -> [u32; 2] {
        if self.transpose {
            [height, width]
        } else {
            [width, height]
        }
    }
}

/// Matrix coefficients signalled by the video source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum YuvMatrix {
    /// ITU-R BT.601.
    Bt601,
    /// ITU-R BT.709.
    Bt709,
}

/// Quantization range of 8-bit luma and chroma samples.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum YuvRange {
    /// Luma uses 16–235 and chroma uses 16–240.
    Limited,
    /// Samples use the full byte range.
    Full,
}

/// Position of each chroma sample within its 2 × 2 block of luma samples.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChromaLocation {
    /// Centered in both directions.
    Center,
    /// Horizontally aligned with the left pixel and vertically centered.
    Left,
    /// Aligned with the top-left pixel.
    TopLeft,
}

/// One DRM memory plane within the exported allocation.
#[derive(Clone, Copy, Debug)]
pub struct DmaBufPlane {
    /// Byte offset from the start of the DMA-BUF.
    pub offset: u64,
    /// Row pitch in bytes.
    pub stride: u32,
}

/// A decoder lease exporting both NV12 planes in one DMA-BUF.
#[derive(Clone)]
pub struct Nv12DmaBuf<B> {
    /// Holds the producer's frame until the conversion submission completes.
    pub buffer: B,
    /// Decoded extent in pixels.
    pub size: [u32; 2],
    /// Negotiated DRM format modifier.
    pub modifier: u64,
    /// Y and interleaved UV plane layouts, in order.
    pub planes: [DmaBufPlane; 2],
}

/// A decoder allocation borrowed through its owned pool lease.
#[cfg(target_os = "linux")]
pub trait DmaBufLease: std::os::fd::AsFd + Send + Sync {}
#[cfg(target_os = "linux")]
impl<T: std::os::fd::AsFd + Send + Sync> DmaBufLease for T {}

/// An exclusively exported, implicitly synchronized SDR frame.
#[cfg(target_os = "linux")]
pub struct DmaBufVideoFrame {
    image: Nv12DmaBuf<std::sync::Arc<dyn DmaBufLease>>,
    /// Presentation timestamp in the source timeline.
    pub timestamp: Option<std::time::Duration>,
    /// Transform from decoder coordinates to the upright image.
    pub orientation: VideoOrientation,
    /// Luma and chroma conversion matrix.
    pub matrix: YuvMatrix,
    /// Quantization of the source samples.
    pub range: YuvRange,
    /// Location of chroma relative to luma.
    pub chroma: ChromaLocation,
}

#[cfg(target_os = "linux")]
impl DmaBufVideoFrame {
    /// Adopts an allocation exported by a native decoder.
    ///
    /// # Safety
    ///
    /// The descriptor must describe both planes of this allocation exactly. The
    /// producer must hand off exclusive access in the foreign queue family in
    /// GENERAL layout, publish writes via implicit synchronization, and prevent
    /// reuse while the lease is held.
    #[allow(unsafe_code)]
    pub unsafe fn from_decoder(
        image: Nv12DmaBuf<std::sync::Arc<dyn DmaBufLease>>,
        timestamp: Option<std::time::Duration>,
        matrix: YuvMatrix,
        range: YuvRange,
        chroma: ChromaLocation,
        orientation: VideoOrientation,
    ) -> Self {
        Self {
            image,
            orientation,
            timestamp,
            matrix,
            range,
            chroma,
        }
    }
    /// Transfers ownership of the validated layout and its producer lease.
    pub fn into_image(self) -> Nv12DmaBuf<std::sync::Arc<dyn DmaBufLease>> {
        self.image
    }
}

/// A decoder allocation holding a retained Apple `IOSurfaceRef` for zero-copy GPU import.
#[cfg(any(target_os = "macos", target_os = "ios"))]
pub trait IoSurfaceLease: Send + Sync {
    /// Returns the retained `IOSurfaceRef` pointer, valid while this lease is alive.
    fn iosurface_ptr(&self) -> std::ptr::NonNull<std::ffi::c_void>;
}

/// An Apple `IOSurface`-backed BGRA8 frame exported by AVFoundation / VideoToolbox.
#[cfg(any(target_os = "macos", target_os = "ios"))]
pub struct IoSurfaceVideoFrame {
    lease: std::sync::Arc<dyn IoSurfaceLease>,
    /// Decoded extent in pixels (`[width, height]`).
    pub size: [u32; 2],
    /// Presentation timestamp in the source timeline.
    pub timestamp: Option<std::time::Duration>,
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
impl IoSurfaceVideoFrame {
    /// Adopts an `IOSurface`-backed BGRA8 allocation exported by a native decoder.
    ///
    /// # Safety
    ///
    /// `lease.iosurface_ptr()` must point to a valid `IOSurfaceRef` backed by plane-0 `BGRA8`
    /// pixels matching `size` that remains immutable and pinned for the lifetime of `lease`.
    #[allow(unsafe_code)]
    pub unsafe fn from_decoder(
        lease: std::sync::Arc<dyn IoSurfaceLease>,
        size: [u32; 2],
        timestamp: Option<std::time::Duration>,
    ) -> Self {
        Self {
            lease,
            size,
            timestamp,
        }
    }

    /// Transfers ownership of the underlying `IOSurface` lease.
    pub fn into_lease(self) -> std::sync::Arc<dyn IoSurfaceLease> {
        self.lease
    }
}

/// Direct3D objects borrowed by the playback worker.
///
/// # Safety
/// Both pointers must stay valid and unchanged for the lifetime of this object.
/// The direct queue must belong to this device and order all sampling of its frames.
#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
pub unsafe trait Dx12VideoDevice: Send + Sync {
    /// Borrowed `ID3D12Device`.
    fn device_ptr(&self) -> *mut std::ffi::c_void;
    /// Borrowed `ID3D12CommandQueue`.
    fn queue_ptr(&self) -> *mut std::ffi::c_void;
}

/// Clones keep a decoder texture reserved until its readers have submitted
/// their work to the shared queue.
#[cfg(target_os = "windows")]
#[derive(Clone, Default)]
pub struct Dx12VideoLease(std::sync::Arc<std::sync::atomic::AtomicBool>);

#[cfg(target_os = "windows")]
impl Dx12VideoLease {
    /// Permanently exclude textures whose raw views can escape Solor's submission tracking.
    pub fn pin(&self) {
        self.0.store(true, std::sync::atomic::Ordering::Relaxed);
    }

    /// Only the sole owner can begin a new write.
    pub fn reusable(&mut self) -> bool {
        std::sync::Arc::get_mut(&mut self.0).is_some_and(|pinned| !*pinned.get_mut())
    }
}

/// An immutable, fully initialized Direct3D video texture.
///
/// # Safety
/// The resource must be a live, single-sample, single-mip, single-layer BGRA8
/// UNORM 2D texture on the given device. The producer must have submitted its
/// transition to both shader-resource states on the given queue and may only
/// write again once the same lease is reusable. Importers must retain both a
/// COM reference and a clone of the lease through submission of the last read.
#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
pub unsafe trait Dx12VideoFrame {
    /// Device and queue used for the transfer.
    fn device(&self) -> &dyn Dx12VideoDevice;
    /// Reservation for the contents of this frame.
    fn lease(&self) -> &Dx12VideoLease;
    /// Borrowed `ID3D12Resource`.
    fn resource_ptr(&self) -> *mut std::ffi::c_void;
}

/// Called synchronously on the decoder thread with the frame's presentation time.
#[cfg(all(target_os = "windows", feature = "video"))]
pub type Dx12Presenter = std::sync::Arc<
    dyn Fn(&dyn Dx12VideoFrame, Option<std::time::Duration>) -> anyhow::Result<()> + Send + Sync,
>;
