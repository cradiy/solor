use super::*;
use solor::ImageAsset;
#[cfg(target_pointer_width = "32")]
use windows_sys::Win32::UI::WindowsAndMessaging::GetClassLongW as GetClassLongPtrW;
use windows_sys::{Win32::System::LibraryLoader::EnumResourceNamesW, core::PCWSTR};

pub(super) fn class_icon(instance: HINSTANCE) -> HICON {
    unsafe extern "system" fn load(module: HMODULE, _: PCWSTR, name: PCWSTR, output: isize) -> i32 {
        // SAFETY: The resource name is valid during this callback. LR_SHARED
        // keeps the loaded class icon alive without transferring ownership.
        unsafe {
            let icon = LoadImageW(module, name, IMAGE_ICON, 0, 0, LR_DEFAULTSIZE | LR_SHARED);
            *(output as *mut HICON) = icon;
            i32::from(icon.is_null())
        }
    }

    let mut icon: HICON = null_mut();
    // SAFETY: Enumeration is synchronous. Only the callback writes this slot.
    // The stock icon, like the embedded resource, is shared with the system.
    unsafe {
        EnumResourceNamesW(instance, RT_GROUP_ICON, Some(load), &raw mut icon as isize);
        if icon.is_null() {
            icon = LoadIconW(null_mut(), IDI_APPLICATION);
        }
    }
    icon
}

impl NativeWindow {
    pub(crate) fn set_icon(&self, image: Option<&ImageAsset>) -> io::Result<()> {
        let icon = image.map(Icon::new).transpose()?;
        // SAFETY: The HWND borrows the icon. Keep both icons alive until both
        // synchronous updates finish, then retain the new one through DestroyWindow.
        unsafe {
            // A null WM_SETICON restores the caption but can leave Explorer
            // showing the previous taskbar icon.
            let handle = match &icon {
                Some(icon) => icon.0,
                None => GetClassLongPtrW(self.hwnd, GCLP_HICON) as HICON,
            };
            for size in [ICON_BIG, ICON_SMALL] {
                SendMessageW(self.hwnd, WM_SETICON, size as WPARAM, handle as LPARAM);
            }
        }
        self.icon.set(icon);
        Ok(())
    }
}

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
