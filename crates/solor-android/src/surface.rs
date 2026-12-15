#![allow(unsafe_code)]
use anyhow::{Context, Result, ensure};
use jni::{JNIEnv, objects::JObject};
use ndk_sys::{
    ANativeWindow, ANativeWindow_Buffer, ANativeWindow_fromSurface, ANativeWindow_lock,
    ANativeWindow_release, ANativeWindow_unlockAndPost,
};
use solor::raster::RasterFrame;
use std::{
    mem::MaybeUninit,
    ptr::{self, NonNull},
};

const RGBA_8888: i32 = 1;

pub(crate) struct Surface(NonNull<ANativeWindow>);

impl Surface {
    #[cfg(feature = "gpu")]
    pub(crate) fn as_ptr(&self) -> NonNull<ANativeWindow> {
        self.0
    }

    pub(crate) fn new(env: &JNIEnv<'_>, surface: &JObject<'_>) -> Result<Self> {
        // SAFETY: JNI owns both references for this callback and the object is an Android Surface.
        let window = unsafe { ANativeWindow_fromSurface(env.get_raw(), surface.as_raw()) };
        NonNull::new(window)
            .map(Self)
            .context("Android Surface has no native window")
    }

    pub(crate) fn submit(&self, frame: &RasterFrame<'_>) -> Result<bool> {
        frame.validate(frame.size)?;
        let mut buffer = MaybeUninit::<ANativeWindow_Buffer>::uninit();
        // SAFETY: this window is retained on the Looper and buffer is valid output storage.
        let result =
            unsafe { ANativeWindow_lock(self.0.as_ptr(), buffer.as_mut_ptr(), ptr::null_mut()) };
        ensure!(result == 0, "locking Android Surface failed ({result})");
        // SAFETY: a successful lock initializes the buffer and grants exclusive pixel access.
        let buffer = unsafe { buffer.assume_init() };
        let valid_format =
            buffer.format == RGBA_8888 && buffer.stride >= buffer.width && !buffer.bits.is_null();
        let same_size = buffer.width == frame.size.width as i32
            && buffer.height == frame.size.height as i32
            && buffer.width > 0
            && buffer.height > 0;
        if valid_format && same_size {
            let scanline = frame.size.width as usize * 4;
            let stride = buffer.stride as usize * 4;
            for (row, data) in frame.rgba.chunks_exact(scanline).enumerate() {
                // SAFETY: the validated destination has height rows of stride bytes.
                // Each source row fits the visible pixels and does not alias the locked buffer.
                unsafe {
                    ptr::copy_nonoverlapping(
                        data.as_ptr(),
                        buffer.bits.cast::<u8>().add(row * stride),
                        scanline,
                    )
                };
            }
        }
        // SAFETY: exactly one unlock/post is required after a successful lock.
        let result = unsafe { ANativeWindow_unlockAndPost(self.0.as_ptr()) };
        ensure!(
            valid_format,
            "Android returned an incompatible Surface buffer"
        );
        ensure!(result == 0, "posting Android Surface failed ({result})");
        Ok(same_size)
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        // SAFETY: fromSurface acquired one owned native reference.
        unsafe { ANativeWindow_release(self.0.as_ptr()) };
    }
}
