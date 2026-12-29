#![allow(unsafe_code)]

mod bitmap;
mod html;

use std::{
    future::ready,
    io,
    os::windows::ffi::OsStrExt,
    rc::{Rc, Weak},
};

use anyhow::{Context, Result, ensure};
use solor::{
    clipboard::{
        ClipboardData, ClipboardDataRead, ClipboardRead, ClipboardText, ClipboardWrite,
        PlatformClipboard, STYLED_TEXT_MIME, StyledClipboardRead,
    },
    platform::PlatformWindow,
    text::StyledText,
};
use url::Url;
use windows::Win32::UI::Shell::{DROPFILES, HDROP};
use windows_sys::Win32::{
    Foundation::{GlobalFree, HGLOBAL},
    System::{
        DataExchange::*,
        Memory::*,
        Ole::{CF_DIB, CF_HDROP, CF_UNICODETEXT},
    },
};

use crate::Window;

pub(super) struct WindowClipboard(pub(super) Weak<Window>);

fn format_id(mime: &str) -> Result<u32> {
    ensure!(!mime.contains('\0'), "invalid clipboard format");
    let name = match mime {
        "text/plain" => return Ok(CF_UNICODETEXT.into()),
        "image/bmp" => return Ok(CF_DIB.into()),
        "text/html" => "HTML Format",
        "image/png" => "PNG",
        "image/jpeg" => "JFIF",
        "image/gif" => "GIF",
        _ => &format!("Solor.v1.{mime}"),
    };
    let name: Vec<_> = name.encode_utf16().chain([0]).collect();
    // SAFETY: The terminated name lives through registration.
    let id = unsafe { RegisterClipboardFormatW(name.as_ptr()) };
    if id == 0 {
        return Err(io::Error::last_os_error().into());
    }
    Ok(id)
}

// A URI list can include comments and non-file URLs. Only advertise a Shell copy
// when the entire selection can be represented as Windows paths.
fn file_list(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut block = vec![0; size_of::<DROPFILES>()];
    block[..4].copy_from_slice(&(size_of::<DROPFILES>() as u32).to_le_bytes());
    block[std::mem::offset_of!(DROPFILES, fWide)] = 1;
    for line in std::str::from_utf8(bytes).ok()?.lines() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let url = Url::parse(line).ok()?;
        if url.scheme() != "file"
            || url.query().is_some()
            || url.fragment().is_some()
            || (url.host().is_none() && !url.path().trim_start_matches('/').contains('/'))
            || (url.host().is_some() && url.path().len() <= 1)
        {
            return None;
        }
        let path = url.to_file_path().ok()?;
        if !path.is_absolute() || path.as_os_str().as_encoded_bytes().contains(&0) {
            return None;
        }
        for unit in path.as_os_str().encode_wide().chain([0]) {
            block.extend_from_slice(&unit.to_le_bytes());
        }
    }
    if block.len() == size_of::<DROPFILES>() {
        return None;
    }
    block.extend_from_slice(&[0, 0]);
    Some(block)
}

struct Block(HGLOBAL);

impl Drop for Block {
    fn drop(&mut self) {
        // SAFETY: Only unpublished, unlocked allocations reach Drop.
        unsafe {
            GlobalFree(self.0);
        }
    }
}

impl Block {
    fn prepare(data: &ClipboardData) -> Result<Self> {
        match data.mime.as_str() {
            "text/html" => Self::copy(&[], html::encode(&data.bytes)?.as_bytes()),
            "image/bmp" => Self::copy(&[], bitmap::dib(&data.bytes)?),
            "image/png" | "image/jpeg" | "image/gif" => Self::copy(&[], &data.bytes),
            "text/plain" => {
                let text = std::str::from_utf8(&data.bytes)?;
                ensure!(!text.contains('\0'), "clipboard text contains NUL");
                let mut bytes = Vec::with_capacity(2 * (text.len() + 1));
                let mut cr = false;
                for unit in text.encode_utf16() {
                    if unit == u16::from(b'\n') && !cr {
                        bytes.extend_from_slice(&[b'\r', 0]);
                    }
                    bytes.extend_from_slice(&unit.to_le_bytes());
                    cr = unit == u16::from(b'\r');
                }
                bytes.extend_from_slice(&[0, 0]);
                Self::copy(&[], &bytes)
            }
            _ => Self::copy(&(data.bytes.len() as u64).to_le_bytes(), &data.bytes),
        }
    }

    fn copy(prefix: &[u8], bytes: &[u8]) -> Result<Self> {
        let len = prefix
            .len()
            .checked_add(bytes.len())
            .context("clipboard item too large")?;
        // SAFETY: The new movable block is locked for these two disjoint writes only.
        unsafe {
            let handle = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, len);
            if handle.is_null() {
                return Err(io::Error::last_os_error().into());
            }
            let block = Self(handle);
            let ptr = GlobalLock(handle).cast::<u8>();
            if ptr.is_null() {
                return Err(io::Error::last_os_error().into());
            }
            ptr.copy_from_nonoverlapping(prefix.as_ptr(), prefix.len());
            ptr.add(prefix.len())
                .copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
            GlobalUnlock(handle);
            Ok(block)
        }
    }
}

struct Session {
    _owner: Rc<Window>,
}

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: Each session owns one successful open on this thread.
        unsafe {
            CloseClipboard();
        }
    }
}

impl WindowClipboard {
    fn open(&self) -> Result<Session> {
        let window = self
            .0
            .upgrade()
            .filter(|w| w.is_open())
            .context("clipboard window closed")?;
        // SAFETY: Session retains the owner HWND through CloseClipboard on the UI thread.
        if unsafe { OpenClipboard(window.native.hwnd) } == 0 {
            return Err(io::Error::last_os_error()).context("opening Windows clipboard");
        }
        Ok(Session { _owner: window })
    }

    fn offer(&self, item: &[ClipboardData]) -> Result<()> {
        ensure!(!item.is_empty(), "empty clipboard item");
        let mut blocks = Vec::with_capacity(item.len());
        for data in item {
            let id = format_id(&data.mime)?;
            ensure!(
                !blocks.iter().any(|(other, _)| *other == id),
                "duplicate Windows clipboard format"
            );
            blocks.push((id, Block::prepare(data)?));
            if data.mime == "text/uri-list"
                && let Some(files) = file_list(&data.bytes)
            {
                blocks.push((u32::from(CF_HDROP), Block::copy(&[], &files)?));
            }
        }
        let _session = self.open()?;
        // SAFETY: The clipboard is open. Ownership transfers only on successful publication.
        unsafe {
            if EmptyClipboard() == 0 {
                return Err(io::Error::last_os_error().into());
            }
            for (id, block) in blocks {
                if SetClipboardData(id, block.0).is_null() {
                    return Err(io::Error::last_os_error().into());
                }
                std::mem::forget(block);
            }
        }
        Ok(())
    }

    fn receive(&self, formats: &[&str], limit: Option<usize>) -> Result<Option<ClipboardData>> {
        let _session = self.open()?;
        for &mime in formats {
            let mut id = format_id(mime)?;
            // SAFETY: These formats are HGLOBALs. The clipboard stays open until
            // decoding has copied the requested data and released the lock.
            unsafe {
                if IsClipboardFormatAvailable(id) == 0 {
                    if mime != "text/uri-list" || IsClipboardFormatAvailable(CF_HDROP.into()) == 0 {
                        continue;
                    }
                    id = CF_HDROP.into();
                }
                let handle = GetClipboardData(id);
                if handle.is_null() {
                    return Err(io::Error::last_os_error().into());
                }
                if id == u32::from(CF_HDROP) {
                    let limit = limit.unwrap_or(usize::MAX);
                    let mut list = String::new();
                    crate::file_drop::visit_files(HDROP(handle), limit, |path| {
                        let url = Url::from_file_path(path)
                            .ok()
                            .context("invalid clipboard file path")?;
                        ensure!(
                            url.as_str().len() + 2 <= limit - list.len(),
                            "clipboard file list exceeds the byte limit"
                        );
                        list.push_str(url.as_str());
                        list.push_str("\r\n");
                        Ok(())
                    })?;
                    return Ok(Some(ClipboardData::new(mime, list)));
                }
                let len = GlobalSize(handle);
                ensure!(len <= isize::MAX as usize, "clipboard block too large");
                let ptr = GlobalLock(handle);
                if ptr.is_null() {
                    return Err(io::Error::last_os_error().into());
                }
                let result = decode(mime, std::slice::from_raw_parts(ptr.cast(), len), limit);
                GlobalUnlock(handle);
                return result.map(Some);
            }
        }
        Ok(None)
    }
}

fn decode(mime: &str, bytes: &[u8], limit: Option<usize>) -> Result<ClipboardData> {
    let limit = limit.unwrap_or(usize::MAX);
    if mime == "text/plain" {
        let units = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .copied()
            .map(u16::from_le_bytes);
        let mut text = String::new();
        for ch in char::decode_utf16(units) {
            let ch = ch.unwrap_or(char::REPLACEMENT_CHARACTER);
            if ch == '\0' {
                return Ok(ClipboardData::text(text));
            }
            if ch == '\n' && text.ends_with('\r') {
                text.pop();
            }
            ensure!(
                text.len() + ch.len_utf8() <= limit,
                "clipboard text exceeds the byte limit"
            );
            text.push(ch);
        }
        anyhow::bail!("unterminated Windows clipboard text");
    }
    // GlobalSize includes allocator padding. Native formats delimit their own
    // payloads, while application-defined representations carry a length prefix.
    let payload = match mime {
        "text/html" => html::fragment(bytes)?,
        "image/bmp" => return Ok(ClipboardData::new(mime, bitmap::bmp(bytes, limit)?)),
        "image/png" => image_bytes(bytes, b"\x89PNG\r\n\x1a\n", b"IEND\xae\x42\x60\x82")?,
        "image/jpeg" => image_bytes(bytes, b"\xff\xd8", b"\xff\xd9")?,
        "image/gif" => image_bytes(bytes, b"GIF8", b";")?,
        _ => {
            let (header, payload) = bytes
                .split_first_chunk()
                .context("missing clipboard length")?;
            let len = usize::try_from(u64::from_le_bytes(*header))?;
            payload.get(..len).context("truncated clipboard data")?
        }
    };
    ensure!(
        payload.len() <= limit,
        "clipboard representation exceeds the byte limit"
    );
    Ok(ClipboardData::new(mime, payload.to_vec()))
}

fn image_bytes<'a>(bytes: &'a [u8], signature: &[u8], marker: &[u8]) -> Result<&'a [u8]> {
    ensure!(
        bytes.starts_with(signature),
        "incorrect clipboard image signature"
    );
    let index = bytes
        .windows(marker.len())
        .rposition(|part| part == marker)
        .context("missing clipboard image terminator")?;
    Ok(&bytes[..index + marker.len()])
}

impl PlatformClipboard for WindowClipboard {
    fn write_text(&self, text: String) -> Result<()> {
        self.offer(&[ClipboardData::text(text)])
    }

    fn write_data(&self, item: Vec<ClipboardData>) -> Result<ClipboardWrite> {
        self.offer(&item)?;
        Ok(Box::pin(ready(Ok(()))))
    }

    fn write_styled(&self, text: StyledText, limit: Option<usize>) -> Result<ClipboardWrite> {
        let styled = text.encode_clipboard()?;
        ensure!(
            limit.is_none_or(|n| styled.len() <= n),
            "styled clipboard offer exceeds the byte limit"
        );
        self.write_data(vec![
            ClipboardData::text(text.text()),
            ClipboardData::new(STYLED_TEXT_MIME, styled),
        ])
    }

    fn read_data(&self, formats: &[&str], limit: Option<usize>) -> Result<ClipboardDataRead> {
        Ok(Box::pin(ready(self.receive(formats, limit))))
    }

    fn read_text(&self, limit: Option<usize>) -> Result<ClipboardRead> {
        let text = self
            .receive(&["text/plain"], limit)?
            .map(|d| String::from_utf8(d.bytes.into()))
            .transpose()?;
        Ok(Box::pin(ready(Ok(text))))
    }

    fn read_styled(&self, limit: Option<usize>) -> Result<StyledClipboardRead> {
        let text = self
            .receive(&[STYLED_TEXT_MIME, "text/plain"], limit)?
            .map(|d| {
                if d.mime == STYLED_TEXT_MIME {
                    StyledText::decode_clipboard(std::str::from_utf8(&d.bytes)?)
                        .map(ClipboardText::Styled)
                } else {
                    Ok(ClipboardText::Plain(String::from_utf8(d.bytes.into())?))
                }
            })
            .transpose()?;
        Ok(Box::pin(ready(Ok(text))))
    }
}

#[cfg(test)]
#[path = "../tests/unit/clipboard.rs"]
mod tests;
