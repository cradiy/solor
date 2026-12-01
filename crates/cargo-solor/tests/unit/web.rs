use super::{BUILD_MARKER, BUILD_MARKER_CONTENTS, ensure_export_destination};
use std::fs;

#[test]
fn exports_only_replace_empty_directories_and_previous_builds() -> anyhow::Result<()> {
    let temporary = tempfile::tempdir()?;
    let destination = temporary.path().join("site");
    assert!(!ensure_export_destination(&destination)?);

    fs::create_dir(&destination)?;
    assert!(ensure_export_destination(&destination)?);

    fs::write(destination.join("index.html"), "Existing content")?;
    assert!(ensure_export_destination(&destination).is_err());
    fs::write(destination.join(BUILD_MARKER), "Unknown marker")?;
    assert!(ensure_export_destination(&destination).is_err());
    fs::write(destination.join(BUILD_MARKER), BUILD_MARKER_CONTENTS)?;
    assert!(ensure_export_destination(&destination)?);

    assert!(ensure_export_destination(&destination.join("index.html")).is_err());
    Ok(())
}
