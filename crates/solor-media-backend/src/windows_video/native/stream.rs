use crate::network::HttpReader;
use anyhow::{Context, ensure};
use solor_media_core::MediaRequest;
use std::{
    ffi::c_void,
    io::{Read, Seek, SeekFrom},
    sync::Mutex,
};
use windows::{
    Win32::{
        Foundation::{
            S_FALSE, S_OK, STG_E_ACCESSDENIED, STG_E_INVALIDFUNCTION, STG_E_INVALIDPOINTER,
            STG_E_READFAULT, STG_E_SEEKERROR,
        },
        Media::MediaFoundation::{IMFByteStream, MFCreateMFByteStreamOnStream},
        System::Com::*,
    },
    core::{HRESULT, Ref, Result, implement},
};

pub(super) fn open(request: &MediaRequest) -> anyhow::Result<Option<IMFByteStream>> {
    let reader = HttpReader::open_request(request)?;
    if !reader.is_seekable() {
        ensure!(
            request.headers().is_empty(),
            "Windows video with request headers requires HTTP byte ranges"
        );
        return Ok(None);
    }
    let length = reader.byte_len().context("missing video length")?;
    let stream: IStream = HttpStream {
        length,
        cursor: Mutex::new(Cursor {
            reader,
            data: vec![0; length.min(128 * 1024) as usize].into_boxed_slice(),
            start: 0,
            used: 0,
            position: 0,
        }),
    }
    .into();
    // SAFETY: Media Foundation retains the COM stream. Its callbacks serialize
    // access to the underlying reader without borrowing the playback thread.
    Ok(Some(unsafe { MFCreateMFByteStreamOnStream(&stream)? }))
}

#[implement(IStream)]
struct HttpStream {
    length: u64,
    cursor: Mutex<Cursor>,
}

struct Cursor {
    reader: HttpReader,
    data: Box<[u8]>,
    start: u64,
    used: usize,
    position: u64,
}

impl Cursor {
    fn chunk(&mut self) -> std::io::Result<&[u8]> {
        let end = self.start + self.used as u64;
        if self.position < self.start
            || self.position > end
            || (self.position == end && self.used == self.data.len())
        {
            self.reader.seek(SeekFrom::Start(self.position))?;
            self.start = self.position;
            self.used = 0;
        }
        let offset = (self.position - self.start) as usize;
        if offset == self.used {
            self.used += self.reader.read(&mut self.data[self.used..])?;
        }
        Ok(&self.data[offset..self.used])
    }
}

impl ISequentialStream_Impl for HttpStream_Impl {
    fn Read(&self, dst: *mut c_void, size: u32, read: *mut u32) -> HRESULT {
        if !read.is_null() {
            // SAFETY: COM provides a writable byte count when requested.
            unsafe { read.write(0) };
        }
        if size == 0 {
            return S_OK;
        }
        if dst.is_null() {
            return STG_E_INVALIDPOINTER;
        }
        let Ok(mut cursor) = self.cursor.lock() else {
            return STG_E_READFAULT;
        };
        let mut copied = 0;
        while copied < size as usize && cursor.position < self.length {
            let Ok(bytes) = cursor.chunk() else {
                return STG_E_READFAULT;
            };
            if bytes.is_empty() {
                break;
            }
            let n = bytes.len().min(size as usize - copied);
            // SAFETY: ISequentialStream::Read supplies size writable bytes outside
            // our private buffer. Never treat uninitialized COM memory as a slice.
            unsafe {
                dst.cast::<u8>()
                    .add(copied)
                    .copy_from_nonoverlapping(bytes.as_ptr(), n)
            };
            copied += n;
            cursor.position += n as u64;
        }
        if !read.is_null() {
            // SAFETY: copied never exceeds the requested u32 byte count.
            unsafe { read.write(copied as u32) };
        }
        if copied == size as usize {
            S_OK
        } else {
            S_FALSE
        }
    }

    fn Write(&self, _: *const c_void, _: u32, _: *mut u32) -> HRESULT {
        STG_E_ACCESSDENIED
    }
}

impl IStream_Impl for HttpStream_Impl {
    fn Seek(&self, offset: i64, origin: STREAM_SEEK, result: *mut u64) -> Result<()> {
        let mut cursor = self.cursor.lock().map_err(|_| STG_E_SEEKERROR)?;
        let base = match origin {
            STREAM_SEEK_SET => 0,
            STREAM_SEEK_CUR => cursor.position,
            STREAM_SEEK_END => self.length,
            _ => return Err(STG_E_INVALIDFUNCTION.into()),
        };
        cursor.position = base.checked_add_signed(offset).ok_or(STG_E_SEEKERROR)?;
        if !result.is_null() {
            // SAFETY: The caller optionally provides one writable u64.
            unsafe { result.write(cursor.position) };
        }
        Ok(())
    }

    fn Stat(&self, out: *mut STATSTG, _: &STATFLAG) -> Result<()> {
        if out.is_null() {
            return Err(STG_E_INVALIDPOINTER.into());
        }
        // SAFETY: Stat supplies one writable structure. No name is allocated.
        unsafe {
            out.write(STATSTG {
                r#type: STGTY_STREAM.0 as u32,
                cbSize: self.length,
                ..Default::default()
            });
        }
        Ok(())
    }

    fn SetSize(&self, _: u64) -> Result<()> {
        Err(STG_E_ACCESSDENIED.into())
    }
    fn CopyTo(&self, _: Ref<'_, IStream>, _: u64, _: *mut u64, _: *mut u64) -> Result<()> {
        Err(STG_E_INVALIDFUNCTION.into())
    }
    fn Commit(&self, _: &STGC) -> Result<()> {
        Ok(())
    }
    fn Revert(&self) -> Result<()> {
        Err(STG_E_INVALIDFUNCTION.into())
    }
    fn LockRegion(&self, _: u64, _: u64, _: &LOCKTYPE) -> Result<()> {
        Err(STG_E_INVALIDFUNCTION.into())
    }
    fn UnlockRegion(&self, _: u64, _: u64, _: u32) -> Result<()> {
        Err(STG_E_INVALIDFUNCTION.into())
    }
    fn Clone(&self) -> Result<IStream> {
        Err(STG_E_INVALIDFUNCTION.into())
    }
}
