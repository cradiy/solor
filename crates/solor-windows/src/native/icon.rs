use super::*;
use solor::ImageAsset;

pub(super) struct Icon(pub(super) HICON);
struct Bitmap(HBITMAP);

impl Drop for Icon {
    fn drop(&mut self) {
        // SAFETY: This is the private copy returned by CreateIconIndirect.
        unsafe { DestroyIcon(self.0) };
    }
}

impl Drop for Bitmap {
    fn drop(&mut self) {
        // SAFETY: These bitmaps are owned here and never selected into a DC.
        unsafe { DeleteObject(self.0) };
    }
}

impl Icon {
    pub(super) fn new(image: &ImageAsset) -> io::Result<Self> {
        let size = image.dimensions();
        let width = i32::try_from(size.width).map_err(|_| io::ErrorKind::InvalidInput)?;
        let height = i32::try_from(size.height).map_err(|_| io::ErrorKind::InvalidInput)?;
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        let stride = (width as usize).div_ceil(16) * 2;
        let mut mask = vec![0u8; stride * height as usize];
        let mut bits = null_mut();
        // SAFETY: A top-down 32-bit DIB has exactly one aligned BGRA word per
        // validated image pixel. Its writable storage lives until color drops.
        unsafe {
            let color = Bitmap(CreateDIBSection(
                null_mut(),
                &info,
                DIB_RGB_COLORS,
                &mut bits,
                null_mut(),
                0,
            ));
            if color.0.is_null() || bits.is_null() {
                return Err(io::Error::last_os_error());
            }
            let pixels = bits.cast::<[u8; 4]>();
            for (i, &[r, g, b, a]) in image.pixels().iter().enumerate() {
                pixels.add(i).write([b, g, r, a]);
                if a == 0 {
                    let x = i % width as usize;
                    mask[i / width as usize * stride + x / 8] |= 0x80 >> (x % 8);
                }
            }
            // CreateBitmap copies WORD-aligned monochrome rows. CreateIconIndirect
            // copies both bitmaps, so neither GDI object escapes this scope.
            let mask = Bitmap(CreateBitmap(width, height, 1, 1, mask.as_ptr().cast()));
            if mask.0.is_null() {
                return Err(io::Error::last_os_error());
            }
            let icon = CreateIconIndirect(&ICONINFO {
                fIcon: 1,
                hbmMask: mask.0,
                hbmColor: color.0,
                ..Default::default()
            });
            if icon.is_null() {
                return Err(io::Error::last_os_error());
            }
            Ok(Self(icon))
        }
    }
}
