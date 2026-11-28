//! Color encoding and external memory layouts for decoded video.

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
    ) -> Self {
        Self {
            image,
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
