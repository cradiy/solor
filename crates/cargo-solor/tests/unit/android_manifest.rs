use super::prepare;
use cargo_metadata::MetadataCommand;
use std::{fs, path::Path, process::Command};

fn file(root: &Path, relative: &str, content: &str) {
    let path = root.join(relative);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

#[test]
fn generated_target_preserves_workspace_dependencies_and_companion_library() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    file(
        root,
        "Cargo.toml",
        r#"
[workspace]
members = ["app", "helper"]
resolver = "3"
[workspace.package]
edition = "2024"
[workspace.dependencies]
helper = { path = "helper" }
"#,
    );
    let app_manifest = r#"
[package]
name = "sample"
version = "0.1.0"
edition.workspace = true
[dependencies]
helper.workspace = true
"#;
    file(root, "app/Cargo.toml", app_manifest);
    file(
        root,
        "helper/Cargo.toml",
        r#"
[package]
name = "helper"
version = "0.1.0"
edition.workspace = true
"#,
    );
    file(root, "helper/src/lib.rs", "pub fn value() -> u32 { 7 }");
    file(root, "app/value.txt", "data");
    file(
        root,
        "app/src/lib.rs",
        "pub fn value() -> u32 { helper::value() }",
    );
    file(
        root,
        "app/examples/specimen/main.rs",
        r#"
mod values;
#[unsafe(no_mangle)]
pub extern "C" fn value() -> u32 { values::value() + sample::value() }
const _: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/value.txt"));
"#,
    );
    file(
        root,
        "app/examples/specimen/values.rs",
        "pub fn value() -> u32 { 42 }",
    );
    let metadata = MetadataCommand::new()
        .manifest_path(root.join("Cargo.toml"))
        .no_deps()
        .exec()
        .unwrap();
    let package = metadata
        .packages
        .iter()
        .find(|p| p.name.as_str() == "sample")
        .unwrap();
    let target = package
        .targets
        .iter()
        .find(|t| t.name == "specimen")
        .unwrap();
    let stage = root.join("target/stage");
    prepare(&metadata, package, target, &Default::default(), &stage).unwrap();
    let result = Command::new(env!("CARGO"))
        .current_dir(root)
        .args(["check", "--offline", "--manifest-path"])
        .arg(stage.join("Cargo.toml"))
        .args(["--example", "specimen"])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(
        fs::read_to_string(root.join("app/Cargo.toml")).unwrap(),
        app_manifest
    );
}
