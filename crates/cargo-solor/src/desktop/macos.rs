use super::{App, Format, copy, run, stage_file};
use crate::{
    apple::{validate_bundle_id, xml_escape},
    toolchain,
};
use anyhow::{Result, ensure};
use serde::Deserialize;
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub(super) struct Config {
    pub minimum_system_version: Option<String>,
    pub sign_identity: Option<String>,
}

pub(super) fn check(app: &App<'_>, config: &Config) -> Result<()> {
    validate_bundle_id(&app.id)?;
    ensure!(
        !app.name.contains(['/', ':']) && !app.name.starts_with('.'),
        "invalid macOS bundle name: {:?}",
        app.name
    );
    if let Some(version) = &config.minimum_system_version {
        ensure!(
            (2..=3).contains(&version.split('.').count())
                && version.split('.').all(|s| s.parse::<u16>().is_ok()),
            "macOS minimum-system-version must be a version such as 13.0"
        );
    }
    if let Some(icon) = &app.icon {
        let mut header = [0; 4];
        fs::File::open(icon)?.read_exact(&mut header)?;
        ensure!(
            &header == b"icns",
            "use an .icns file for package.metadata.solor.macos.icon"
        );
    }
    for (tool, required) in [
        ("codesign", true),
        ("ditto", app.formats.contains(&Format::Zip)),
        ("hdiutil", app.formats.contains(&Format::Dmg)),
    ] {
        ensure!(
            !required || toolchain::on_path(tool).is_some(),
            "macOS packaging requires {tool} on a Mac"
        );
    }
    Ok(())
}

pub(super) fn package(
    app: &App<'_>,
    config: &Config,
    executable: &Path,
    work: &Path,
) -> Result<Vec<PathBuf>> {
    let mut header = [0; 8];
    fs::File::open(executable)?.read_exact(&mut header)?;
    let cpu = if app.arch == "x86_64" { 7 } else { 12 };
    ensure!(
        header == [0xcf, 0xfa, 0xed, 0xfe, cpu, 0, 0, 1],
        "expected a macOS {} executable; check the Cargo build target",
        app.arch
    );
    let volume = work.join("volume");
    let bundle = volume.join(format!("{}.app", app.name));
    let contents = bundle.join("Contents");
    let resources = contents.join("Resources");
    copy(executable, &contents.join("MacOS").join(app.binary), true)?;
    app.copy_resources(&resources)?;
    if let Some(file) = &app.license_file {
        copy(file, &resources.join("LICENSE"), false)?;
    }
    if let Some(icon) = &app.icon {
        copy(icon, &resources.join("AppIcon.icns"), false)?;
    }
    stage_file(&resources.join(".solor-dist"), b"")?;
    stage_file(&contents.join("Info.plist"), plist(app, config))?;
    let mut sign = Command::new("codesign");
    let identity = config.sign_identity.as_deref().unwrap_or("-");
    sign.args(["--force", "--sign", identity]);
    if identity == "-" {
        sign.arg("--timestamp=none");
    } else {
        sign.args(["--options", "runtime", "--timestamp"]);
    }
    run(sign.arg(&bundle))?;
    run(Command::new("codesign")
        .args(["--verify", "--strict"])
        .arg(&bundle))?;

    let stem = format!("{}-{}-macos-{}", app.binary, app.version, app.arch);
    let mut outputs = Vec::new();
    if app.formats.contains(&Format::Zip) {
        let path = work.join(format!("{stem}.zip"));
        run(Command::new("ditto")
            .args(["-c", "-k", "--sequesterRsrc", "--keepParent"])
            .arg(&bundle)
            .arg(&path))?;
        outputs.push(path);
    }
    if app.formats.contains(&Format::Dmg) {
        let path = work.join(format!("{stem}.dmg"));
        #[cfg(unix)]
        std::os::unix::fs::symlink("/Applications", volume.join("Applications"))?;
        run(Command::new("hdiutil")
            .args([
                "create",
                "-volname",
                &app.name,
                "-format",
                "UDZO",
                "-srcfolder",
            ])
            .arg(&volume)
            .arg(&path))?;
        run(Command::new("hdiutil").arg("verify").arg(&path))?;
        outputs.push(path);
    }
    if app.formats.contains(&Format::App) || app.formats.contains(&Format::Dir) {
        outputs.push(bundle);
    }
    Ok(outputs)
}

fn plist(app: &App<'_>, config: &Config) -> String {
    let version = app.version.split(['-', '+']).next().unwrap_or_default();
    let mut xml = String::from(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
"#,
    );
    let mut string = |key: &str, value: &str| {
        xml.push_str(&format!(
            "  <key>{key}</key><string>{}</string>\n",
            xml_escape(value)
        ));
    };
    string("CFBundlePackageType", "APPL");
    string("CFBundleInfoDictionaryVersion", "6.0");
    string("CFBundleIdentifier", &app.id);
    string("CFBundleExecutable", app.binary);
    string("CFBundleName", &app.name);
    string("CFBundleDisplayName", &app.name);
    string("CFBundleShortVersionString", version);
    string("CFBundleVersion", version);
    if let Some(minimum) = &config.minimum_system_version {
        string("LSMinimumSystemVersion", minimum);
    }
    if app.icon.is_some() {
        string("CFBundleIconFile", "AppIcon.icns");
    }
    xml.push_str("  <key>NSHighResolutionCapable</key><true/>\n</dict></plist>\n");
    xml
}
