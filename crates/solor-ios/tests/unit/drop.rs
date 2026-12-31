use super::*;

#[test]
fn tracks_drop_hover_target_transitions_without_redundant_events() {
    let mut tracker = DropHoverTracker::<u32>::default();

    assert_eq!(tracker.update(None), [None, None]);
    assert_eq!(tracker.update(Some(1)), [None, Some((1, true))]);
    assert_eq!(tracker.current(), Some(1));
    assert_eq!(tracker.update(Some(1)), [None, None]);
    assert_eq!(tracker.update(Some(2)), [Some((1, false)), Some((2, true))]);
    assert_eq!(tracker.update(None), [Some((2, false)), None]);
    assert_eq!(tracker.current(), None);
}

#[test]
fn stages_dropped_file_with_sanitized_name() {
    assert_eq!(
        sanitize_dropped_filename(Some("../evil/name.txt"), Path::new("/tmp/x")),
        ".._evil_name.txt"
    );
    assert_eq!(
        sanitize_dropped_filename(Some("  "), Path::new("/tmp/photo.png")),
        "photo.png"
    );
    assert_eq!(
        sanitize_dropped_filename(Some(".."), Path::new("/tmp/")),
        "dropped-file"
    );

    let root = std::env::temp_dir().join(format!("solor-ios-drop-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("create test root");
    let src = root.join("source.bin");
    fs::write(&src, b"hello ios drop").expect("write source");

    let staged = stage_dropped_file(&src, Some("clip.mp4"), &root).expect("stage file");
    assert_eq!(
        staged.file_name().and_then(|n| n.to_str()),
        Some("clip.mp4")
    );
    assert_eq!(fs::read(&staged).expect("read staged"), b"hello ios drop");

    let _ = fs::remove_dir_all(&root);
}
