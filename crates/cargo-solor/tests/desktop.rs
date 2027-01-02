//! Exercise the Cargo artifact stream and native package layout without a display server.
#![cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]

use anyhow::Result;
use std::{fs, path::Path, process::Command};

fn project(root: &Path) -> Result<()> {
    fs::create_dir_all(root.join("framework/src"))?;
    fs::create_dir_all(root.join("examples"))?;
    fs::create_dir_all(root.join("assets/fonts"))?;
    fs::write(
        root.join("framework/Cargo.toml"),
        "[package]\nname = 'solor'\nversion = '0.1.0'\nedition = '2024'\n",
    )?;
    fs::write(root.join("framework/src/lib.rs"), "")?;
    fs::write(root.join("examples/notes.rs"), "fn main() {}")?;
    fs::write(root.join("assets/fonts/normal face"), b"fixture")?;
    fs::write(
        root.join("Cargo.toml"),
        r#"[package]
name = "desktop-fixture"
version = "1.2.3"
edition = "2024"

[dev-dependencies]
solor = { path = "framework" }

[[example]]
name = "notes"
required-features = ["canvas", "extra"]

[features]
canvas = []
extra = []

[profile.dist]
inherits = "release"

[package.metadata.solor]
application-id = "dev.example.Notes"
app-name = "Notes"

[package.metadata.solor.desktop]
resources = ["assets/fonts"]
formats = ["dir"]
"#,
    )?;
    Ok(())
}

fn cli(root: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cargo-solor"));
    cmd.current_dir(root)
        .env_remove("WAYLAND_SOCKET")
        .env_remove("WAYLAND_DISPLAY")
        .env("XDG_RUNTIME_DIR", root)
        .env("CARGO_TARGET_DIR", root.join("target"))
        .arg("solor");
    cmd
}

#[test]
fn desktop_export_uses_the_selected_example_and_preserves_resource_paths() -> Result<()> {
    let dir = tempfile::Builder::new()
        .prefix("desktop project ")
        .tempdir()?;
    let root = dir.path();
    project(root)?;
    let format = match std::env::consts::OS {
        "windows" => "zip",
        "macos" => "app",
        _ => "tar.gz",
    };
    let output = cli(root)
        .args([
            "build",
            "desktop",
            "--example",
            "notes",
            "-F",
            "canvas",
            "-F",
            "extra",
            "--profile",
            "dist",
            "--offline",
            "--format",
            format,
            "--out-dir",
            "dist",
        ])
        .output()?;
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let dist = root.join("dist");
    let built = root
        .join("target/dist/examples")
        .join(format!("notes{}", std::env::consts::EXE_SUFFIX));
    #[cfg(target_os = "macos")]
    {
        let contents = dist.join("Notes.app/Contents");
        assert!(contents.join("MacOS/notes").is_file());
        assert!(built.is_file());
        assert_eq!(
            fs::read(contents.join("Resources/assets/fonts/normal face"))?,
            b"fixture"
        );
    }
    #[cfg(not(target_os = "macos"))]
    {
        use sha2::{Digest, Sha256};
        let stem = format!(
            "notes-1.2.3-{}-{}",
            std::env::consts::OS,
            std::env::consts::ARCH
        );
        let file = format!("{stem}.{format}");
        let archive = dist.join(&file);
        let digest = Sha256::digest(fs::read(&archive)?);
        assert_eq!(
            fs::read_to_string(dist.join(format!("{file}.sha256")))?,
            format!("{digest:x}  {file}\n")
        );
        let payload = root.join("unpacked").join(stem);
        let input = fs::File::open(archive)?;
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::fs::PermissionsExt;
            tar::Archive::new(flate2::read::GzDecoder::new(input)).unpack(root.join("unpacked"))?;
            let exe = payload.join("bin/notes");
            assert_eq!(fs::metadata(&exe)?.permissions().mode() & 0o111, 0o111);
            assert_eq!(fs::read(exe)?, fs::read(built)?);
            assert_eq!(
                fs::read(payload.join("share/notes/assets/fonts/normal face"))?,
                b"fixture"
            );
            let desktop =
                fs::read_to_string(payload.join("share/applications/dev.example.Notes.desktop"))?;
            assert!(desktop.contains("Exec=env SOLOR_APPLICATION_ID=dev.example.Notes notes\n"));
        }
        #[cfg(target_os = "windows")]
        {
            zip::ZipArchive::new(input)?.extract(root.join("unpacked"))?;
            assert_eq!(fs::read(payload.join("notes.exe"))?, fs::read(built)?);
            assert_eq!(
                fs::read(payload.join("resources/assets/fonts/normal face"))?,
                b"fixture"
            );
        }
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn linux_export(root: &Path, settings: &str) -> Result<std::path::PathBuf> {
    use std::io::Write;
    let mut manifest = fs::OpenOptions::new()
        .append(true)
        .open(root.join("Cargo.toml"))?;
    writeln!(manifest, "[package.metadata.solor.linux]\n{settings}")?;
    let output = cli(root)
        .args([
            "build",
            "linux",
            "--example",
            "notes",
            "-F",
            "canvas,extra",
            "--offline",
            "--out-dir",
            "dist",
        ])
        .output()?;
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(root.join(format!("dist/notes-1.2.3-linux-{}", std::env::consts::ARCH)))
}

#[cfg(target_os = "linux")]
#[test]
fn linux_generates_localized_launchers_with_independent_actions() -> Result<()> {
    let dir = tempfile::tempdir()?;
    project(dir.path())?;
    let dist = linux_export(
        dir.path(),
        r#"
args = ["--open", 'Draft "A" 50%', "%U"]
mime-types = ["text/plain", "x-scheme-handler/notes"]
url-schemes = ["Notes", "notes-dev"]
keywords = ["memo", "text"]
[package.metadata.solor.linux.locales.fr]
name = "Carnet"
keywords = ["texte", "écrire"]
[[package.metadata.solor.linux.actions]]
id = "New"
name = "New note"
localized-names = { fr = "Nouvelle note" }
args = ["--new"]
"#,
    )?;
    let entry = fs::read_to_string(dist.join("share/applications/dev.example.Notes.desktop"))?;
    let (launcher, action) = entry.split_once("\n[Desktop Action New]\n").unwrap();
    assert!(launcher.contains(
        r#"Exec=env SOLOR_APPLICATION_ID=dev.example.Notes notes --open "Draft \\"A\\" 50%%" %U"#
    ));
    assert!(
        launcher
            .contains("MimeType=text/plain;x-scheme-handler/notes;x-scheme-handler/notes-dev;\n")
    );
    assert!(launcher.contains("Name[fr]=Carnet\n"));
    assert!(launcher.contains("Keywords[fr]=texte;écrire;\n"));
    assert!(launcher.contains("Actions=New;\n"));
    assert!(action.contains("Name[fr]=Nouvelle note\n"));
    assert!(action.contains("Exec=env SOLOR_APPLICATION_ID=dev.example.Notes notes --new\n"));
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn linux_preserves_custom_desktop_actions_and_file_associations() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    project(root)?;
    let icon = r#"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32"/>"#;
    fs::write(root.join("assets/logo.svg"), icon)?;
    let entry = r#"[Desktop Entry]
Type=Application
Name=Field Notes
Name[fr]=Carnet de terrain
Exec=notes --open %F
Icon=field-notes
MimeType=text/plain;
Actions=New;

[Desktop Action New]
Name=New note
Exec=notes --new
Icon=document-new
"#;
    fs::write(root.join("assets/notes.desktop"), entry)?;
    let dist = linux_export(
        root,
        "desktop-file = 'assets/notes.desktop'\nicon = 'assets/logo.svg'",
    )?;
    assert_eq!(
        fs::read_to_string(dist.join("share/applications/dev.example.Notes.desktop"))?,
        entry
    );
    assert_eq!(
        fs::read_to_string(dist.join("share/icons/hicolor/scalable/apps/field-notes.svg"))?,
        icon
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn doctor_rejects_symlinks_in_resource_directories() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    project(root)?;
    std::os::unix::fs::symlink(
        root.join("Cargo.toml"),
        root.join("assets/fonts/unexpected"),
    )?;
    let output = cli(root)
        .args([
            "doctor",
            "desktop",
            "--example",
            "notes",
            "-F",
            "canvas,extra",
            "--offline",
        ])
        .output()?;
    assert!(!output.status.success());
    let diagnostic = String::from_utf8_lossy(&output.stderr);
    assert!(
        diagnostic.contains("assets/fonts/unexpected"),
        "{diagnostic}"
    );
    Ok(())
}
