//! Local file handle behavior from an executor without a UI.

use pollster::block_on;
use solor_io::FileHandle;
use std::{fs, io::ErrorKind};

#[test]
fn limited_reads_accept_exact_length_and_reject_overflow() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("sample");
    fs::write(&path, b"hello")?;
    let file = FileHandle::from_path(&path);

    assert_eq!(file.name(), "sample");
    assert_eq!(file.path(), Some(path.as_path()));
    assert_eq!(block_on(file.metadata())?.byte_len, Some(5));
    assert_eq!(block_on(file.read_limited(5))?, b"hello");
    assert_eq!(block_on(file.read_limited(usize::MAX))?, b"hello");
    for limit in [0, 4] {
        assert_eq!(
            block_on(file.read_limited(limit))
                .unwrap_err()
                .downcast_ref::<std::io::Error>()
                .unwrap()
                .kind(),
            ErrorKind::FileTooLarge
        );
    }

    fs::write(&path, [])?;
    assert_eq!(block_on(file.metadata())?.byte_len, Some(0));
    assert!(block_on(file.read_limited(0))?.is_empty());
    Ok(())
}

#[test]
fn lookup_errors_are_reported_at_access_time() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("later");
    let file = FileHandle::from_path(&path);
    assert_eq!(
        block_on(file.metadata())
            .unwrap_err()
            .downcast_ref::<std::io::Error>()
            .unwrap()
            .kind(),
        ErrorKind::NotFound
    );
    assert_eq!(
        block_on(file.read_limited(32))
            .unwrap_err()
            .downcast_ref::<std::io::Error>()
            .unwrap()
            .kind(),
        ErrorKind::NotFound
    );

    fs::create_dir(&path)?;
    assert_eq!(
        block_on(file.read_limited(32))
            .unwrap_err()
            .downcast_ref::<std::io::Error>()
            .unwrap()
            .kind(),
        ErrorKind::InvalidInput
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn native_names_and_symlinks_are_preserved() -> anyhow::Result<()> {
    use std::{
        ffi::OsStr,
        os::unix::{ffi::OsStrExt, fs::symlink},
    };

    let dir = tempfile::tempdir()?;
    let name = OsStr::from_bytes(b"link-\xff");
    let link = dir.path().join(name);
    let target = dir.path().join("target");
    fs::write(&target, b"data")?;
    symlink(target, &link)?;

    let file = FileHandle::from_path(&link);
    assert_eq!(file.name(), name);
    assert_eq!(file.path(), Some(link.as_path()));
    assert_eq!(block_on(file.metadata())?.byte_len, Some(4));
    assert_eq!(block_on(file.read_limited(4))?, b"data");
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn a_fifo_is_rejected_without_waiting_for_a_writer() -> anyhow::Result<()> {
    use rustix::fs::{CWD, Mode, mkfifoat};
    use std::{sync::mpsc, thread, time::Duration};

    let dir = tempfile::tempdir()?;
    let path = dir.path().join("pipe");
    mkfifoat(CWD, &path, Mode::RUSR | Mode::WUSR)?;
    let file = FileHandle::from_path(path);
    let (done, result) = mpsc::channel();
    thread::spawn(move || {
        let _ = done.send(block_on(file.read_limited(32)));
    });
    assert_eq!(
        result
            .recv_timeout(Duration::from_secs(5))?
            .unwrap_err()
            .downcast_ref::<std::io::Error>()
            .unwrap()
            .kind(),
        ErrorKind::InvalidInput
    );
    Ok(())
}
