//! CPU RGBA8 frame upload into Core Animation layers via reusable IOSurface rings or Core Graphics images.
use anyhow::{Context as _, Result};
use objc2::runtime::AnyObject;
use objc2_core_foundation::{CFData, CFDictionary, CFNumber, CFPropertyList, CFRetained, CFType};
use objc2_core_graphics::{
    CGBitmapInfo, CGColorRenderingIntent, CGColorSpace, CGDataProvider, CGImage, CGImageAlphaInfo,
    CGImageByteOrderInfo, kCGColorSpaceSRGB,
};
use objc2_io_surface::{
    IOSurfaceLockOptions, IOSurfaceRef, kIOSurfaceAllocSize, kIOSurfaceBytesPerElement,
    kIOSurfaceBytesPerRow, kIOSurfaceColorSpace, kIOSurfaceHeight, kIOSurfacePixelFormat,
    kIOSurfaceWidth,
};
use objc2_quartz_core::{CALayer, CATransaction};
use solor::{
    platform::WindowBackground,
    raster::{DeviceSize, RasterFrame, RasterScale},
};
use std::ffi::c_void;

const IOSURFACE_RING_SLOTS: usize = 3;
const PIXEL_FORMAT_BGRA: i32 = u32::from_be_bytes(*b"BGRA") as i32;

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

/// Uploads retained CPU RGBA8 frames into a view's backing `CALayer`.
pub struct CpuLayerPresenter {
    color_space: CFRetained<CGColorSpace>,
    color_space_plist: Option<CFRetained<CFPropertyList>>,
    surface_size: Option<DeviceSize>,
    surfaces: Vec<CFRetained<IOSurfaceRef>>,
    iosurface_available: bool,
}

impl CpuLayerPresenter {
    /// Initializes the presenter with an sRGB color space.
    pub fn new() -> Result<Self> {
        #[allow(unsafe_code)]
        // SAFETY: `kCGColorSpaceSRGB` is a static Core Graphics constant.
        let srgb = unsafe { kCGColorSpaceSRGB };
        let color_space =
            CGColorSpace::with_name(Some(srgb)).context("failed to create sRGB CGColorSpace")?;
        let color_space_plist = color_space.property_list();
        Ok(Self {
            color_space,
            color_space_plist,
            surface_size: None,
            surfaces: Vec::new(),
            iosurface_available: true,
        })
    }

    /// Drops spare IOSurface ring entries not currently held by Core Animation.
    pub(crate) fn trim_unused_surfaces(&mut self) {
        self.surfaces.retain(|surface| surface.is_in_use());
        self.surfaces.shrink_to_fit();
    }

    fn acquire_surface(&mut self, size: DeviceSize) -> Option<CFRetained<IOSurfaceRef>> {
        if !self.iosurface_available || size.width == 0 || size.height == 0 {
            return None;
        }
        if self.surface_size != Some(size) {
            self.surfaces.clear();
            self.surface_size = Some(size);
        }
        if let Some(surface) = self.surfaces.iter().find(|surface| !surface.is_in_use()) {
            return Some(surface.clone());
        }
        if self.surfaces.len() >= IOSURFACE_RING_SLOTS {
            return None;
        }
        let width = i32::try_from(size.width).ok()?;
        let height = i32::try_from(size.height).ok()?;
        let bytes_per_row = width.checked_mul(4)?.checked_add(63)? & !63;
        let alloc_size = bytes_per_row.checked_mul(height)?;

        let cf_width = CFNumber::new_i32(width);
        let cf_height = CFNumber::new_i32(height);
        let cf_bpe = CFNumber::new_i32(4);
        let cf_fmt = CFNumber::new_i32(PIXEL_FORMAT_BGRA);
        let cf_bpr = CFNumber::new_i32(bytes_per_row);
        let cf_alloc = CFNumber::new_i32(alloc_size);

        #[allow(unsafe_code)]
        // SAFETY: Static CoreFoundation keys paired with valid `CFNumber` values.
        let props = unsafe {
            let keys = [
                kIOSurfaceWidth,
                kIOSurfaceHeight,
                kIOSurfaceBytesPerElement,
                kIOSurfacePixelFormat,
                kIOSurfaceBytesPerRow,
                kIOSurfaceAllocSize,
            ];
            let values: [&CFNumber; 6] =
                [&cf_width, &cf_height, &cf_bpe, &cf_fmt, &cf_bpr, &cf_alloc];
            CFDictionary::from_slices(&keys, &values)
        };

        #[allow(unsafe_code)]
        // SAFETY: `props` is a valid CoreFoundation dictionary of IOSurface integer properties.
        let surface = unsafe { IOSurfaceRef::new(props.as_opaque()) };
        let Some(surface) = surface else {
            self.iosurface_available = false;
            return None;
        };
        if let Some(plist) = &self.color_space_plist {
            #[allow(unsafe_code)]
            // SAFETY: `kIOSurfaceColorSpace` expects the `CFPropertyList` returned by `CGColorSpace::property_list()`, which is a `CFType`.
            unsafe {
                let cf_value = &*((&**plist as *const CFPropertyList).cast::<CFType>());
                surface.set_value(kIOSurfaceColorSpace, cf_value);
            }
        }
        self.surfaces.push(surface.clone());
        Some(surface)
    }

    fn present_via_iosurface(
        &mut self,
        layer: &CALayer,
        rgba: &[u8],
        expected: DeviceSize,
        scale: RasterScale,
        background: WindowBackground,
    ) -> bool {
        let Some(surface) = self.acquire_surface(expected) else {
            return false;
        };
        let lock_opts = IOSurfaceLockOptions::empty();
        #[allow(unsafe_code)]
        // SAFETY: Passing null seed pointer is valid per `IOSurfaceLock` contract.
        let lock_status = unsafe { surface.lock(lock_opts, std::ptr::null_mut()) };
        if lock_status != 0 {
            return false;
        }
        let dst_bytes_per_row = surface.bytes_per_row();
        let width = expected.width as usize;
        let height = expected.height as usize;
        let min_bytes = width.saturating_mul(4);
        let copied = if dst_bytes_per_row >= min_bytes
            && surface.alloc_size() >= height.saturating_mul(dst_bytes_per_row)
            && rgba.len() == height.saturating_mul(min_bytes)
        {
            let dst_ptr = surface.base_address().as_ptr().cast::<u8>();
            #[allow(unsafe_code)]
            // SAFETY: `dst_ptr` points to a locked writable IOSurface allocation with at least
            // `height * dst_bytes_per_row` bytes, and `rgba` has `height * width * 4` bytes.
            unsafe {
                rgba_to_bgra_strided(rgba, dst_ptr, width, height, dst_bytes_per_row);
            }
            true
        } else {
            false
        };
        #[allow(unsafe_code)]
        // SAFETY: Matches the prior `surface.lock(lock_opts, null)` call.
        unsafe {
            let _ = surface.unlock(lock_opts, std::ptr::null_mut());
        }
        if !copied {
            return false;
        }

        CATransaction::begin();
        CATransaction::setDisableActions(true);
        layer.setContentsScale(scale.0);
        layer.setOpaque(background == WindowBackground::Opaque);
        #[allow(unsafe_code)]
        // SAFETY: `IOSurfaceRef` is valid as `CALayer.contents` per Core Animation docs.
        unsafe {
            let contents = (&*surface as *const IOSurfaceRef).cast::<AnyObject>();
            layer.setContents(Some(&*contents));
        }
        CATransaction::commit();
        true
    }

    /// Presents `frame` onto `layer` when damaged or forced.
    pub fn present(
        &mut self,
        layer: &CALayer,
        frame: &RasterFrame<'_>,
        expected: DeviceSize,
        scale: RasterScale,
        background: WindowBackground,
        force_upload: bool,
    ) -> Result<()> {
        frame.validate(expected)?;
        if !force_upload && frame.damage.is_empty() {
            return Ok(());
        }
        if self.present_via_iosurface(layer, frame.rgba, expected, scale, background) {
            return Ok(());
        }
        let image =
            create_cg_image_with_space(frame.rgba, expected, background, &self.color_space)?;
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        layer.setContentsScale(scale.0);
        layer.setOpaque(background == WindowBackground::Opaque);
        #[allow(unsafe_code)]
        // SAFETY: `CGImage` is toll-free bridged / valid as `CALayer.contents` per Core Animation docs.
        unsafe {
            let contents = (&*image as *const CGImage).cast::<AnyObject>();
            layer.setContents(Some(&*contents));
        }
        CATransaction::commit();
        Ok(())
    }
}

/// Converts tightly packed RGBA8 pixels into a strided BGRA8 buffer via Accelerate `vImage`.
///
/// # Safety
///
/// `dst` must point to writable memory of at least `(height - 1) * dst_bytes_per_row + width * 4`
/// bytes when `width > 0 && height > 0`, non-overlapping with `src`, and `src.len() >= width * height * 4`.
#[allow(unsafe_code)]
pub(crate) unsafe fn rgba_to_bgra_strided(
    src: &[u8],
    dst: *mut u8,
    width: usize,
    height: usize,
    dst_bytes_per_row: usize,
) -> bool {
    if width == 0 || height == 0 {
        return true;
    }
    let src_row_bytes = width * 4;
    let src_buf = VImageBuffer {
        data: src.as_ptr().cast_mut().cast(),
        height,
        width,
        row_bytes: src_row_bytes,
    };
    let dst_buf = VImageBuffer {
        data: dst.cast(),
        height,
        width,
        row_bytes: dst_bytes_per_row,
    };
    const PERMUTE_RGBA_TO_BGRA: [u8; 4] = [2, 1, 0, 3];
    // SAFETY: Source and destination buffers satisfy `vImagePermuteChannels_ARGB8888` geometry.
    let status = unsafe {
        vImagePermuteChannels_ARGB8888(&src_buf, &dst_buf, PERMUTE_RGBA_TO_BGRA.as_ptr(), 0)
    };
    if status == 0 {
        return true;
    }
    for row in 0..height {
        let src_row = &src[row * src_row_bytes..(row + 1) * src_row_bytes];
        // SAFETY: Caller guarantees `dst` covers `height` rows of stride `dst_bytes_per_row`.
        let dst_row = unsafe {
            std::slice::from_raw_parts_mut(dst.add(row * dst_bytes_per_row), src_row_bytes)
        };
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
    false
}

/// Builds an immutable Core Graphics image wrapping tightly packed RGBA8 pixel bytes.
pub(crate) fn create_cg_image(
    rgba: &[u8],
    size: DeviceSize,
    background: WindowBackground,
) -> Result<CFRetained<CGImage>> {
    #[allow(unsafe_code)]
    // SAFETY: `kCGColorSpaceSRGB` is a static Core Graphics constant.
    let srgb = unsafe { kCGColorSpaceSRGB };
    let color_space =
        CGColorSpace::with_name(Some(srgb)).context("failed to create sRGB CGColorSpace")?;
    create_cg_image_with_space(rgba, size, background, &color_space)
}

fn create_cg_image_with_space(
    rgba: &[u8],
    size: DeviceSize,
    background: WindowBackground,
    color_space: &CGColorSpace,
) -> Result<CFRetained<CGImage>> {
    let bytes_per_row = usize::try_from(size.width)
        .ok()
        .and_then(|w| w.checked_mul(4))
        .context("image width overflows byte stride")?;
    let expected_len = bytes_per_row
        .checked_mul(usize::try_from(size.height).context("image height out of range")?)
        .context("image byte count overflows usize")?;
    anyhow::ensure!(
        size.width > 0 && size.height > 0 && rgba.len() == expected_len,
        "invalid RGBA8 buffer size: got {} bytes, expected {expected_len}",
        rgba.len()
    );

    let data = CFData::from_bytes(rgba);
    let provider =
        CGDataProvider::with_cf_data(Some(&data)).context("failed to create CGDataProvider")?;

    let alpha_info = match background {
        WindowBackground::Opaque => CGImageAlphaInfo::NoneSkipLast,
        WindowBackground::Transparent => CGImageAlphaInfo::PremultipliedLast,
    };
    let bitmap_info = CGBitmapInfo(CGImageByteOrderInfo::OrderDefault.0 | alpha_info.0);

    #[allow(unsafe_code)]
    // SAFETY: `decode` is null; `provider` owns a retained `CFData` copy of `rgba` with `expected_len` bytes.
    let image = unsafe {
        CGImage::new(
            size.width as usize,
            size.height as usize,
            8,
            32,
            bytes_per_row,
            Some(color_space),
            bitmap_info,
            Some(&provider),
            std::ptr::null(),
            false,
            CGColorRenderingIntent::RenderingIntentDefault,
        )
    }
    .context("failed to create CGImage")?;
    Ok(image)
}

#[cfg(test)]
#[path = "../tests/unit/buffer.rs"]
mod tests;
