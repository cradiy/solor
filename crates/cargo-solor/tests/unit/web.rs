use super::{
    BUILD_MARKER, BUILD_MARKER_CONTENTS, config::WebConfig, ensure_export_destination, page,
};
use serde_json::json;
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

#[test]
fn web_icon_metadata_packages_assets_and_injects_html_links() -> anyhow::Result<()> {
    let temporary = tempfile::tempdir()?;
    let root = temporary.path().join("pkg");
    let site = temporary.path().join("site");
    fs::create_dir_all(root.join("assets"))?;
    fs::create_dir_all(&site)?;

    let svg = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 16 16\"/>";
    let png = b"\x89PNG\r\n\x1a\nfake-png-body";
    let ico = [0x00u8, 0x00, 0x01, 0x00, 0x01, 0x00];
    fs::write(root.join("assets/logo.svg"), svg)?;
    fs::write(root.join("assets/touch.png"), png)?;
    fs::write(root.join("assets/app.ico"), ico)?;

    // SVG favicon + PNG apple-touch-icon
    let config = WebConfig::read_from_metadata(
        &root,
        &json!({
            "solor": {
                "web": {
                    "icon": "assets/logo.svg",
                    "apple-touch-icon": "assets/touch.png"
                }
            }
        }),
    )?;
    config.write_assets(&site)?;
    assert_eq!(fs::read(site.join("favicon.svg"))?, svg);
    assert_eq!(fs::read(site.join("apple-touch-icon.png"))?, png);
    let html = page("demo", "solor_app.js", None, None, &config);
    assert!(html.contains(r#"<link rel="icon" type="image/svg+xml" href="./favicon.svg">"#));
    assert!(html.contains(r#"<link rel="apple-touch-icon" href="./apple-touch-icon.png">"#));

    // ICO favicon
    let ico_config = WebConfig::read_from_metadata(
        &root,
        &json!({ "solor": { "web": { "icon": "assets/app.ico" } } }),
    )?;
    ico_config.write_assets(&site)?;
    assert_eq!(fs::read(site.join("favicon.ico"))?, ico);
    let ico_html = page("demo", "solor_app.js", None, None, &ico_config);
    assert!(ico_html.contains(r#"<link rel="icon" type="image/x-icon" href="./favicon.ico">"#));
    assert!(!ico_html.contains("apple-touch-icon"));

    // PNG favicon
    let png_config = WebConfig::read_from_metadata(
        &root,
        &json!({ "solor": { "web": { "icon": "assets/touch.png" } } }),
    )?;
    let png_html = page("demo", "solor_app.js", None, None, &png_config);
    assert!(png_html.contains(r#"<link rel="icon" type="image/png" href="./favicon.png">"#));

    // Unconfigured metadata leaves HTML without icon links
    let empty = WebConfig::read_from_metadata(&root, &json!({}))?;
    let empty_html = page("demo", "solor_app.js", None, None, &empty);
    assert!(!empty_html.contains("rel=\"icon\""));
    Ok(())
}

#[test]
fn web_icon_metadata_rejects_invalid_keys_extensions_and_headers() -> anyhow::Result<()> {
    let temporary = tempfile::tempdir()?;
    let root = temporary.path();
    fs::write(root.join("bad.png"), b"not a png")?;
    fs::write(root.join("bad.svg"), b"<html>not svg</html>")?;
    fs::write(root.join("bad.ico"), b"not ico")?;
    fs::write(root.join("bad.jpg"), b"jpeg")?;

    for metadata in [
        json!({ "solor": { "web": "not-a-table" } }),
        json!({ "solor": { "web": { "unknown": "x" } } }),
        json!({ "solor": { "web": { "icon": "" } } }),
        json!({ "solor": { "web": { "icon": "missing.svg" } } }),
        json!({ "solor": { "web": { "icon": "bad.jpg" } } }),
        json!({ "solor": { "web": { "icon": "bad.png" } } }),
        json!({ "solor": { "web": { "icon": "bad.svg" } } }),
        json!({ "solor": { "web": { "icon": "bad.ico" } } }),
        json!({ "solor": { "web": { "apple-touch-icon": "bad.png" } } }),
    ] {
        assert!(
            WebConfig::read_from_metadata(root, &metadata).is_err(),
            "expected error for {metadata}"
        );
    }
    Ok(())
}
