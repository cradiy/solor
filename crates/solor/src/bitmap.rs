//! Shared bitmap pixels and placement within a painted box.
#[cfg(any(feature = "gif", feature = "webp"))]
mod animation;
mod custom;
mod surface;
#[cfg(all(feature = "network", target_arch = "wasm32", target_os = "unknown"))]
pub(crate) mod web_decode;
pub use surface::{DisplayImage, ImageSurface};
#[cfg(feature = "network")]
pub(crate) mod remote;
pub use custom::{CustomImage, ImageRegion, ImageRenderer};

use crate::{
    Fill, Pixels, Style,
    layout::{ComputedLength, Origin, Size},
    length::UnitResolver,
    px,
    raster::{Clip, DeviceSize},
    style::ObjectFit,
};
use anyhow::{Result, ensure};
use bytes::Bytes;
use std::{borrow::Cow, fmt, sync::Arc};
#[cfg(feature = "image")]
use std::{collections::VecDeque, path::Path, sync::Weak};

/// Immutable premultiplied RGBA pixels, shared by elements, backgrounds and recorded frames.
#[derive(Clone)]
pub struct ImageAsset(Arc<Bitmap>);

/// A cache reference that does not keep decoded pixels alive.
#[derive(Clone)]
pub struct WeakImageAsset(std::sync::Weak<Bitmap>);

impl WeakImageAsset {
    /// Recovers the original image if it is still in use.
    pub fn upgrade(&self) -> Option<ImageAsset> {
        self.0.upgrade().map(ImageAsset)
    }
}

struct Bitmap {
    dimensions: DeviceSize,
    rgba: PixelStorage,
    opaque: bool,
    #[cfg(any(feature = "gif", feature = "webp"))]
    animation: Option<Box<animation::Animation>>,
}

enum PixelStorage {
    Owned(Vec<u8>),
    Shared(Bytes),
}

impl PixelStorage {
    fn bytes(&self) -> &[u8] {
        match self {
            Self::Owned(bytes) => bytes,
            Self::Shared(bytes) => bytes,
        }
    }

    #[cfg(feature = "image")]
    fn retained_bytes(&self) -> usize {
        match self {
            Self::Owned(bytes) => bytes.capacity(),
            Self::Shared(bytes) => bytes.len(),
        }
    }
}

fn is_opaque_rgba8(bytes: &[u8]) -> bool {
    const ALPHA_MASK: u64 = 0xFF00_0000_FF00_0000;
    let (blocks, rem) = bytes.as_chunks::<32>();
    for block in blocks {
        let w0 = u64::from_le_bytes(block[0..8].try_into().unwrap());
        let w1 = u64::from_le_bytes(block[8..16].try_into().unwrap());
        let w2 = u64::from_le_bytes(block[16..24].try_into().unwrap());
        let w3 = u64::from_le_bytes(block[24..32].try_into().unwrap());
        if (w0 & w1 & w2 & w3) & ALPHA_MASK != ALPHA_MASK {
            return false;
        }
    }
    rem.as_chunks::<4>().0.iter().all(|p| p[3] == 255)
}

#[cfg(feature = "image")]
mod decode;
#[cfg(feature = "image")]
pub use decode::ImageFile;

impl ImageAsset {
    /// Takes ownership of tightly packed, straight-alpha RGBA8 pixels in top-to-bottom row order.
    pub fn from_rgba8(width: u32, height: u32, mut bytes: Vec<u8>) -> Result<Self> {
        Self::check_size(width, height, bytes.len())?;
        let mut opaque = true;
        for [r, g, b, a] in bytes.as_chunks_mut::<4>().0 {
            if *a != 255 {
                opaque = false;
                for channel in [r, g, b] {
                    *channel = ((u16::from(*channel) * u16::from(*a) + 127) / 255) as u8;
                }
            }
        }
        Ok(Self::with_pixels(
            width,
            height,
            PixelStorage::Owned(bytes),
            opaque,
        ))
    }

    /// Takes tightly packed premultiplied RGBA8 pixels in top-to-bottom row order.
    pub fn from_premultiplied_rgba8(width: u32, height: u32, bytes: Vec<u8>) -> Result<Self> {
        Self::check_size(width, height, bytes.len())?;
        let mut opaque = true;
        ensure!(
            bytes.as_chunks::<4>().0.iter().all(|&[r, g, b, a]| {
                opaque &= a == 255;
                r.max(g).max(b) <= a
            }),
            "invalid premultiplied RGBA8 pixels"
        );
        Ok(Self::with_pixels(
            width,
            height,
            PixelStorage::Owned(bytes),
            opaque,
        ))
    }

    /// Shares tightly packed opaque RGBA8 pixels with their producer. Translucent
    /// straight-alpha pixels are premultiplied into owned storage.
    pub fn from_shared_rgba8(width: u32, height: u32, bytes: Bytes) -> Result<Self> {
        Self::check_size(width, height, bytes.len())?;
        if !is_opaque_rgba8(&bytes) {
            return Self::from_rgba8(width, height, bytes.into());
        }
        Ok(Self::with_pixels(
            width,
            height,
            PixelStorage::Shared(bytes),
            true,
        ))
    }

    fn check_size(width: u32, height: u32, byte_count: usize) -> Result<()> {
        let len = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4));
        ensure!(
            width > 0 && height > 0 && len == Some(byte_count),
            "invalid RGBA8 image dimensions or byte count"
        );
        Ok(())
    }

    fn with_pixels(width: u32, height: u32, rgba: PixelStorage, opaque: bool) -> Self {
        Self(Arc::new(Bitmap {
            dimensions: DeviceSize { width, height },
            rgba,
            opaque,
            #[cfg(any(feature = "gif", feature = "webp"))]
            animation: None,
        }))
    }

    /// Returns the source width and height in pixels.
    pub fn dimensions(&self) -> DeviceSize {
        self.0.dimensions
    }

    /// Whether every pixel in this bitmap has full alpha.
    pub fn is_opaque(&self) -> bool {
        self.0.opaque
    }

    /// Tracks this bitmap's identity without retaining its pixels.
    pub fn downgrade(&self) -> WeakImageAsset {
        WeakImageAsset(Arc::downgrade(&self.0))
    }

    /// Selects a nonempty rectangle in source pixels, sharing the bitmap's storage.
    /// The right and bottom edges are exclusive. Sampling stays within the rectangle.
    pub fn region(&self, bounds: Clip) -> Result<ImageFill> {
        ensure!(
            !bounds.empty() && bounds.intersect(Clip::canvas(self.dimensions())) == bounds,
            "image region must be inside the bitmap"
        );
        Ok(ImageFill {
            asset: self.clone().into(),
            origin: [bounds.left as u32, bounds.top as u32],
            size: DeviceSize {
                width: (bounds.right - bounds.left) as u32,
                height: (bounds.bottom - bounds.top) as u32,
            },
            placement: Placement::centered(ObjectFit::Cover),
            sampling: ImageSampling::default(),
            #[cfg(any(
                target_os = "android",
                all(target_arch = "wasm32", target_os = "unknown")
            ))]
            live_presentation: false,
        })
    }

    /// Premultiplied sRGB RGBA8 pixels in top-to-bottom row order.
    pub fn pixels(&self) -> &[[u8; 4]] {
        self.0.rgba.bytes().as_chunks::<4>().0
    }
}

impl fmt::Debug for ImageAsset {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("ImageAsset")
            .field(&self.dimensions())
            .finish()
    }
}
impl PartialEq for ImageAsset {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for ImageAsset {}

impl std::hash::Hash for ImageAsset {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        std::ptr::hash(Arc::as_ptr(&self.0), state);
    }
}

/// How a bitmap is sampled between source pixel centers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ImageSampling {
    /// Interpolate the four neighboring pixels in premultiplied RGBA.
    #[default]
    Linear,
    /// Use the nearest source pixel, preserving sharp texel boundaries.
    Nearest,
}

/// A shared bitmap or source region with its fit and alignment in the painted box.
#[derive(Clone, Debug, PartialEq)]
pub struct ImageFill {
    asset: DisplayImage,
    origin: [u32; 2],
    size: DeviceSize,
    pub(crate) placement: Placement,
    sampling: ImageSampling,
    #[cfg(any(
        target_os = "android",
        all(target_arch = "wasm32", target_os = "unknown")
    ))]
    live_presentation: bool,
}

impl ImageFill {
    pub(crate) fn new(asset: impl Into<DisplayImage>, placement: Placement) -> Self {
        let asset = asset.into();
        Self {
            size: asset.dimensions(),
            origin: [0, 0],
            asset,
            placement,
            sampling: ImageSampling::default(),
            #[cfg(any(
                target_os = "android",
                all(target_arch = "wasm32", target_os = "unknown")
            ))]
            live_presentation: false,
        }
    }
    /// Sets the sampling method for this fill.
    pub fn with_sampling(mut self, sampling: ImageSampling) -> Self {
        self.sampling = sampling;
        self
    }
    /// Returns the sampling method used when drawing this fill.
    pub fn sampling(&self) -> ImageSampling {
        self.sampling
    }
    /// Allows a host to display the live source in place of this snapshot.
    #[cfg(any(
        target_os = "android",
        all(target_arch = "wasm32", target_os = "unknown")
    ))]
    #[doc(hidden)]
    pub fn with_live_presentation(mut self) -> Self {
        self.live_presentation = true;
        self
    }

    /// Whether the recorded draw permits live presentation.
    #[cfg(any(
        target_os = "android",
        all(target_arch = "wasm32", target_os = "unknown")
    ))]
    #[doc(hidden)]
    pub fn allows_live_presentation(&self) -> bool {
        self.live_presentation
    }
    pub(crate) fn batch_bitmap(&self) -> Option<&ImageAsset> {
        #[cfg(any(
            target_os = "android",
            all(target_arch = "wasm32", target_os = "unknown")
        ))]
        if self.live_presentation {
            return None;
        }
        match &self.asset {
            DisplayImage::Bitmap(bitmap) => Some(bitmap),
            DisplayImage::Surface(_) => None,
        }
    }

    /// Returns the shared image backing this fill.
    pub fn asset(&self) -> &DisplayImage {
        &self.asset
    }
    /// Returns the selected half-open rectangle in the original bitmap's pixels.
    pub fn source_bounds(&self) -> Clip {
        let [left, top] = self.origin.map(i64::from);
        Clip {
            left,
            top,
            right: left + i64::from(self.size.width),
            bottom: top + i64::from(self.size.height),
        }
    }
    /// Returns the fitted origin and extent relative to the painted box.
    pub fn bounds(&self, target: Size) -> Result<(Origin, Size)> {
        self.placement.bounds(self.intrinsic_size(), target)
    }
    pub(crate) fn intrinsic_size(&self) -> Size {
        self.size.at_unit_scale()
    }
}

impl From<ImageAsset> for ImageFill {
    fn from(asset: ImageAsset) -> Self {
        Self::new(asset, Placement::centered(ObjectFit::Cover))
    }
}

impl From<&ImageAsset> for ImageFill {
    fn from(asset: &ImageAsset) -> Self {
        asset.clone().into()
    }
}

impl From<&DisplayImage> for ImageFill {
    fn from(asset: &DisplayImage) -> Self {
        Self::new(asset.clone(), Placement::centered(ObjectFit::Cover))
    }
}

impl From<&ImageFill> for ImageFill {
    fn from(image: &ImageFill) -> Self {
        image.clone()
    }
}

impl<'a> From<&'a ImageFill> for Cow<'a, ImageFill> {
    fn from(image: &'a ImageFill) -> Self {
        Self::Borrowed(image)
    }
}

macro_rules! owned_image_fill {
    ($($source:ty),+ $(,)?) => {
        $(
            impl From<$source> for Cow<'_, ImageFill> {
                fn from(source: $source) -> Self {
                    Self::Owned(source.into())
                }
            }
        )+
    };
}
owned_image_fill!(ImageFill, ImageAsset, &ImageAsset, &DisplayImage);

impl From<ImageFill> for Fill {
    fn from(image: ImageFill) -> Self {
        Self::Image(image)
    }
}

impl From<ImageAsset> for Fill {
    fn from(asset: ImageAsset) -> Self {
        Self::Image(asset.into())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Placement {
    fit: ObjectFit,
    // Pixel offset and fraction of the remaining space on each axis.
    position: [(Pixels, f32); 2],
}
impl Placement {
    pub(crate) fn centered(fit: ObjectFit) -> Self {
        Self {
            fit,
            position: [(px(0.0), 0.5); 2],
        }
    }
    pub(crate) fn resolve(style: &Style, units: UnitResolver, default: ObjectFit) -> Result<Self> {
        let Some(a) = style.appearance.as_ref() else {
            return Ok(Self::centered(default));
        };
        let position = |value| -> Result<_> {
            Ok(units
                .offset(value)?
                .unwrap_or(ComputedLength::Fraction(0.5))
                .components())
        };
        Ok(Self {
            fit: a.object_fit.unwrap_or(default),
            position: [
                position(a.object_position_x.unwrap_or_default())?,
                position(a.object_position_y.unwrap_or_default())?,
            ],
        })
    }
    pub(crate) fn bounds(&self, intrinsic: Size, target: Size) -> Result<(Origin, Size)> {
        crate::layout::validate_size(target)?;
        let x = f64::from(target.width) / f64::from(intrinsic.width);
        let y = f64::from(target.height) / f64::from(intrinsic.height);
        let scaled = |factor| Size {
            width: px((f64::from(intrinsic.width) * factor) as f32),
            height: px((f64::from(intrinsic.height) * factor) as f32),
        };
        let size = match self.fit {
            ObjectFit::Fill => target,
            ObjectFit::None => intrinsic,
            ObjectFit::Contain => scaled(x.min(y)),
            ObjectFit::Cover => scaled(x.max(y)),
            ObjectFit::ScaleDown => scaled(x.min(y).min(1.0)),
        };
        crate::layout::validate_size(size)?;
        let [(x, fx), (y, fy)] = self.position;
        let origin = Origin {
            x: x + (target.width - size.width) * fx,
            y: y + (target.height - size.height) * fy,
        };
        ensure!(
            origin.x.get().is_finite() && origin.y.get().is_finite(),
            "invalid image position"
        );
        Ok((origin, size))
    }
}

#[cfg(feature = "image")]
const FILE_IMAGE_CACHE_ENTRIES: usize = 128;

/// Window-owned decoded file images. Each cache retains at most 64 MiB and 128 decoded entries.
#[derive(Default)]
pub struct ImageCache {
    #[cfg(feature = "image")]
    entries: VecDeque<(Arc<Path>, ImageAsset)>,
    #[cfg(feature = "image")]
    failed_sources: VecDeque<Weak<Path>>,
    #[cfg(feature = "image")]
    bytes: usize,
}

impl ImageCache {
    /// Releases cached decoded file images and prunes dropped failure records.
    pub fn clear(&mut self) {
        #[cfg(feature = "image")]
        {
            self.entries.clear();
            self.entries.shrink_to_fit();
            self.bytes = 0;
            self.failed_sources.retain(|path| path.strong_count() != 0);
        }
    }

    /// Returns the number of cached decoded images and their estimated pixel bytes.
    pub fn usage(&self) -> (usize, usize) {
        #[cfg(feature = "image")]
        {
            (self.entries.len(), self.bytes)
        }
        #[cfg(not(feature = "image"))]
        {
            (0, 0)
        }
    }

    /// Resolves file pixels for a visible paint command, keeping its placement.
    pub fn resolve<'a>(&mut self, fill: &'a Fill) -> Result<Cow<'a, Fill>> {
        #[cfg(feature = "image")]
        if let Fill::ImageFile(file) = fill {
            let asset = self.load(file)?;
            return Ok(Cow::Owned(Fill::Image(ImageFill::new(
                asset,
                file.placement,
            ))));
        }
        Ok(Cow::Borrowed(fill))
    }

    /// Resolves a fill for the renderer. Failed local images leave the covered area unpainted.
    ///
    /// The window remembers failures for live image sources. A fresh `ImageFile` can retry
    /// the same path. Use `resolve` when the caller needs the decode error.
    #[doc(hidden)]
    pub fn resolve_for_paint<'a>(&mut self, fill: &'a Fill) -> Option<Cow<'a, Fill>> {
        #[cfg(feature = "image")]
        if let Fill::ImageFile(file) = fill {
            let source = Arc::as_ptr(&file.path);
            if self
                .failed_sources
                .iter()
                .any(|path| std::ptr::eq(path.as_ptr(), source))
            {
                return None;
            }
            return match self.resolve(fill) {
                Ok(fill) => Some(fill),
                Err(error) => {
                    log::warn!("{error:#}");
                    self.failed_sources.retain(|path| path.strong_count() != 0);
                    if self.failed_sources.len() == FILE_IMAGE_CACHE_ENTRIES {
                        self.failed_sources.pop_front();
                    }
                    self.failed_sources.push_back(Arc::downgrade(&file.path));
                    None
                }
            };
        }
        Some(Cow::Borrowed(fill))
    }

    #[cfg(feature = "image")]
    fn load(&mut self, file: &ImageFile) -> Result<ImageAsset> {
        if let Some(i) = self.entries.iter().position(|(path, _)| path == &file.path) {
            let entry = self.entries.remove(i).expect("index found in cache");
            let asset = entry.1.clone();
            self.entries.push_back(entry);
            return Ok(asset);
        }

        const BUDGET: usize = 64 * 1024 * 1024;
        let asset = file.decode()?;
        let bytes = asset.0.rgba.retained_bytes();
        if bytes <= BUDGET {
            while self.bytes + bytes > BUDGET || self.entries.len() >= FILE_IMAGE_CACHE_ENTRIES {
                let (_, oldest) = self.entries.pop_front().expect("nonempty image cache");
                self.bytes -= oldest.0.rgba.retained_bytes();
            }
            self.entries.push_back((file.path.clone(), asset.clone()));
            self.bytes += bytes;
        }
        Ok(asset)
    }
}
