use crate::{FileBookmark, unsupported};
use anyhow::Result;
use std::{
    ffi::OsString,
    io,
    path::{Path, PathBuf},
};

#[cfg(unix)]
use std::os::unix::ffi::{OsStrExt, OsStringExt};
#[cfg(windows)]
use std::os::windows::ffi::{OsStrExt, OsStringExt};

#[cfg(unix)]
const PROVIDER: &str = "unix-file-path";
#[cfg(windows)]
const PROVIDER: &str = "windows-file-path";

pub(super) fn persist(path: &Path, writable: bool) -> Result<FileBookmark> {
    let path = std::path::absolute(path)?;
    super::require_regular_file(std::fs::metadata(&path)?)?;
    let mut data = vec![u8::from(writable)];
    #[cfg(unix)]
    data.extend_from_slice(path.as_os_str().as_bytes());
    #[cfg(windows)]
    data.extend(path.as_os_str().encode_wide().flat_map(u16::to_le_bytes));
    Ok(FileBookmark::new(PROVIDER, data))
}

pub(crate) fn path(bookmark: &FileBookmark) -> Result<(PathBuf, bool)> {
    if bookmark.provider() != PROVIDER {
        return Err(unsupported("unsupported file bookmark provider"));
    }
    let bad_path = || io::Error::new(io::ErrorKind::InvalidData, "invalid native file bookmark");
    let (writable, data) = bookmark.data().split_first().ok_or_else(bad_path)?;
    #[cfg(unix)]
    let name = OsString::from_vec(data.to_vec());
    #[cfg(windows)]
    let name = {
        let (units, rest) = data.as_chunks::<2>();
        if !rest.is_empty() {
            return Err(bad_path().into());
        }
        let units: Vec<_> = units.iter().map(|unit| u16::from_le_bytes(*unit)).collect();
        OsString::from_wide(&units)
    };
    let path = PathBuf::from(name);
    if !path.is_absolute() || path.as_os_str().as_encoded_bytes().contains(&0) || *writable > 1 {
        return Err(bad_path().into());
    }
    Ok((path, *writable == 1))
}
