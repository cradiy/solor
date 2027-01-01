use super::{ScopedLeaseRing, stage_picked_item};
use std::{fs, path::PathBuf};

#[test]
fn stages_picked_files_and_package_bundles_preserving_filenames() {
    let base = std::env::temp_dir().join(format!(
        "solor-ios-picker-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("unix epoch")
            .as_nanos()
    ));
    let src_dir = base.join("provider");
    let stage_root = base.join("staging");
    fs::create_dir_all(&src_dir).expect("create src dir");
    fs::create_dir_all(&stage_root).expect("create stage root");

    let img = src_dir.join("SolorPickerVerify.png");
    fs::write(&img, b"png-payload-69").expect("write source file");

    let first = stage_picked_item(&img, &stage_root).expect("stage first pick");
    let second = stage_picked_item(&img, &stage_root).expect("stage second pick");
    assert_ne!(
        first, second,
        "each pick must occupy an isolated staging slot"
    );
    assert_eq!(
        first.file_name().and_then(|s| s.to_str()),
        Some("SolorPickerVerify.png")
    );
    assert_eq!(
        second.file_name().and_then(|s| s.to_str()),
        Some("SolorPickerVerify.png")
    );
    assert_eq!(fs::read(&first).expect("read first"), b"png-payload-69");
    assert_eq!(fs::read(&second).expect("read second"), b"png-payload-69");

    // Verify package bundle directory copy
    let pkg = src_dir.join("Note.rtfd");
    fs::create_dir_all(pkg.join("Attachments")).expect("create package bundle");
    fs::write(pkg.join("TXT.rtf"), b"{\\rtf1 hello}").expect("write rtf");
    fs::write(pkg.join("Attachments/diagram.png"), b"img").expect("write attachment");

    let staged_pkg = stage_picked_item(&pkg, &stage_root).expect("stage package directory");
    assert_eq!(
        staged_pkg.file_name().and_then(|s| s.to_str()),
        Some("Note.rtfd")
    );
    assert_eq!(
        fs::read(staged_pkg.join("TXT.rtf")).expect("read staged rtf"),
        b"{\\rtf1 hello}"
    );
    assert_eq!(
        fs::read(staged_pkg.join("Attachments/diagram.png")).expect("read staged attachment"),
        b"img"
    );

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn scoped_lease_ring_deduplicates_and_evicts_oldest_within_capacity() {
    let mut ring = ScopedLeaseRing::with_capacity(2);
    let mut released = Vec::new();

    assert!(ring.retain(PathBuf::from("/docs/a.txt"), 10_u32, |id| {
        released.push(id)
    }));
    assert!(ring.retain(PathBuf::from("/docs/b.txt"), 20_u32, |id| {
        released.push(id)
    }));
    assert!(released.is_empty());

    // Re-picking `/docs/a.txt` refreshes its recency and immediately releases duplicate handle 11.
    assert!(!ring.retain(PathBuf::from("/docs/a.txt"), 11_u32, |id| {
        released.push(id)
    }));
    assert_eq!(released, vec![11]);

    // Inserting `/docs/c.txt` must evict `/docs/b.txt` (handle 20), keeping refreshed `/docs/a.txt`.
    assert!(ring.retain(PathBuf::from("/docs/c.txt"), 30_u32, |id| {
        released.push(id)
    }));
    assert_eq!(released, vec![11, 20]);
}
