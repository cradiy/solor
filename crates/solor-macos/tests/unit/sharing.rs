use super::*;
use std::io::ErrorKind;

fn io_kind(err: &anyhow::Error) -> Option<ErrorKind> {
    err.downcast_ref::<std::io::Error>().map(|e| e.kind())
}

#[test]
fn validate_share_payload_rejects_empty_and_relative_paths() {
    let empty =
        validate_share_payload(None, None, Vec::new()).expect_err("empty payload should fail");
    assert_eq!(io_kind(&empty), Some(ErrorKind::InvalidInput));

    let blank_text = validate_share_payload(Some("Title".into()), Some(String::new()), Vec::new())
        .expect_err("blank text without files should fail");
    assert_eq!(io_kind(&blank_text), Some(ErrorKind::InvalidInput));

    let relative = validate_share_payload(None, None, vec![PathBuf::from("relative/file.txt")])
        .expect_err("relative path should fail");
    assert_eq!(io_kind(&relative), Some(ErrorKind::InvalidInput));
}

#[test]
fn validate_share_payload_accepts_text_files_and_filters_empty_title() {
    let text_only = validate_share_payload(Some(String::new()), Some("hello".into()), Vec::new())
        .expect("text payload should pass");
    assert_eq!(text_only.title, None);
    assert_eq!(text_only.text.as_deref(), Some("hello"));
    assert!(text_only.files.is_empty());

    let file_only = validate_share_payload(None, None, vec![PathBuf::from("/tmp/solor-test.png")])
        .expect("file payload should pass");
    assert_eq!(file_only.text, None);
    assert_eq!(file_only.files, vec![PathBuf::from("/tmp/solor-test.png")]);

    let full = validate_share_payload(
        Some("Subject".into()),
        Some("Body".into()),
        vec![PathBuf::from("/tmp/a.txt")],
    )
    .expect("full payload should pass");
    assert_eq!(full.title.as_deref(), Some("Subject"));
    assert_eq!(full.text.as_deref(), Some("Body"));
    assert_eq!(full.files.len(), 1);
}

#[test]
fn share_anchor_rect_uses_valid_cursor_or_falls_back_to_center() {
    let bounds = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(400.0, 300.0));

    let inside = share_anchor_rect(Some(NSPoint::new(120.0, 80.0)), bounds);
    assert_eq!(inside.origin, NSPoint::new(120.0, 80.0));
    assert_eq!(inside.size, NSSize::new(1.0, 1.0));

    let outside = share_anchor_rect(Some(NSPoint::new(-10.0, 500.0)), bounds);
    assert_eq!(outside.origin, NSPoint::new(200.0, 150.0));
    assert_eq!(outside.size, NSSize::new(1.0, 1.0));

    let none_pt = share_anchor_rect(None, bounds);
    assert_eq!(none_pt.origin, NSPoint::new(200.0, 150.0));

    let nan_pt = share_anchor_rect(Some(NSPoint::new(f64::NAN, 10.0)), bounds);
    assert_eq!(nan_pt.origin, NSPoint::new(200.0, 150.0));
}
