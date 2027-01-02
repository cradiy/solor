use super::{App, Format, copy, run};
use crate::toolchain;
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::{
    env, fs,
    io::{self, BufWriter, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    process::Command,
};
use zip::{ZipWriter, write::SimpleFileOptions};

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub(super) struct Config {
    install_scope: Scope,
    installer_app_id: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Scope {
    #[default]
    User,
    Machine,
}

fn compiler() -> Result<PathBuf> {
    env::var_os("ISCC")
        .map(PathBuf::from)
        .or_else(|| toolchain::on_path("ISCC"))
        .or_else(|| {
            ["ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"]
                .into_iter()
                .filter_map(env::var_os)
                .map(PathBuf::from)
                .flat_map(|base| [base.join("Programs"), base])
                .map(|base| base.join("Inno Setup 6/ISCC.exe"))
                .find(|path| path.is_file())
        })
        .filter(|path| path.is_file())
        .map(std::path::absolute)
        .transpose()?
        .context("Windows setup requires Inno Setup 6.3+; set ISCC to the compiler path")
}

pub(super) fn check(app: &App<'_>, config: &Config) -> Result<()> {
    if app.formats.contains(&Format::Setup) {
        if let Some(id) = &config.installer_app_id {
            ensure!(
                !id.is_empty()
                    && id.trim() == id
                    && !id.contains(char::is_control)
                    && !id.starts_with('"')
                    && !id.contains("{#"),
                "Windows installer-app-id must be a nonempty, single-line literal: {id:?}"
            );
            ensure!(
                id.encode_utf16().count() <= 127,
                "Windows installer-app-id exceeds Inno Setup's 127-character limit"
            );
        }
        compiler()?;
        ensure!(
            !app.name
                .contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|', '{', '}'])
                && !app.name.ends_with(['.', ' ']),
            "invalid Windows shortcut name: {:?}",
            app.name
        );
    }
    if let Some(icon) = &app.icon {
        ensure!(
            icon.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("ico")),
            "use an .ico file for package.metadata.solor.windows.icon"
        );
        let mut header = [0; 6];
        fs::File::open(icon)?.read_exact(&mut header)?;
        ensure!(
            header[..4] == [0, 0, 1, 0] && header[4..] != [0, 0],
            "invalid ICO icon: {}",
            icon.display()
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
    check_executable(executable, &app.arch)?;
    let stem = format!("{}-{}-windows-{}", app.binary, app.version, app.arch);
    let folder = work.join(&stem);
    copy(
        executable,
        &folder.join(format!("{}.exe", app.binary)),
        true,
    )?;
    app.copy_resources(&folder.join("resources"))?;
    if let Some(path) = &app.license_file {
        copy(path, &folder.join("LICENSE"), false)?;
    }
    if let Some(path) = &app.icon {
        copy(path, &folder.join("app.ico"), false)?;
    }
    let mut outputs = Vec::new();
    if app.formats.contains(&Format::Zip) {
        let path = work.join(format!("{stem}.zip"));
        let mut writer = ZipWriter::new(BufWriter::new(fs::File::create(&path)?));
        append(&mut writer, work, &folder)?;
        writer.finish()?.flush()?;
        outputs.push(path);
    }
    if app.formats.contains(&Format::Setup) {
        let script = installer(app, config, &stem);
        fs::write(work.join("setup.iss"), script)?;
        run(Command::new(compiler()?)
            .current_dir(work)
            .args(["/Q", "setup.iss"]))?;
        outputs.push(work.join(format!("{stem}-setup.exe")));
    }
    if app.formats.contains(&Format::Dir) {
        fs::write(folder.join(".solor-dist"), b"")?;
        outputs.push(folder);
    }
    Ok(outputs)
}

fn check_executable(executable: &Path, arch: &str) -> Result<()> {
    let mut file = fs::File::open(executable)?;
    let mut header = [0; 64];
    file.read_exact(&mut header)?;
    ensure!(
        header.starts_with(b"MZ"),
        "expected a Windows PE executable"
    );
    let offset = u32::from_le_bytes(header[60..].try_into()?);
    file.seek(SeekFrom::Start(offset.into()))?;
    let mut signature = [0; 6];
    file.read_exact(&mut signature)?;
    let machine: u16 = if arch == "x86_64" { 0x8664 } else { 0xaa64 };
    ensure!(
        signature.starts_with(b"PE\0\0") && signature[4..] == machine.to_le_bytes(),
        "expected a Windows {arch} executable; check the Cargo build target"
    );
    Ok(())
}

fn append(zip: &mut ZipWriter<BufWriter<fs::File>>, root: &Path, folder: &Path) -> Result<()> {
    let mut entries = fs::read_dir(folder)?.collect::<io::Result<Vec<_>>>()?;
    entries.sort_by_key(fs::DirEntry::file_name);
    for entry in entries {
        let path = entry.path();
        let name = path.strip_prefix(root)?;
        if path.is_dir() {
            zip.add_directory_from_path(name, SimpleFileOptions::default())?;
            append(zip, root, &path)?;
        } else {
            let mut file = fs::File::open(&path)?;
            let options =
                SimpleFileOptions::default().large_file(file.metadata()?.len() >= u32::MAX.into());
            zip.start_file_from_path(name, options)?;
            io::copy(&mut file, zip)?;
        }
    }
    Ok(())
}

fn installer(app: &App<'_>, config: &Config, stem: &str) -> String {
    let privileges = match config.install_scope {
        Scope::User => "lowest",
        Scope::Machine => "admin",
    };
    let arch = if app.arch == "x86_64" {
        "x64compatible"
    } else {
        "arm64"
    };
    let name = &app.name;
    let binary = app.binary;
    let id = config
        .installer_app_id
        .as_deref()
        .unwrap_or(&app.id)
        .replace('{', "{{");
    let version = &app.version;
    let (icon, shortcut) = if app.icon.is_some() {
        (
            format!("SetupIconFile={stem}\\app.ico\n"),
            r#"; IconFilename: "{app}\app.ico""#,
        )
    } else {
        (String::new(), "")
    };
    // Inno Setup 6 reads a UTF-8 script when it has a BOM.
    let bom = '\u{feff}';
    format!(
        r#"{bom}[Setup]
AppId={id}
AppName={name}
AppVersion={version}
DefaultDirName={{autopf}}\{binary}
PrivilegesRequired={privileges}
ArchitecturesAllowed={arch}
ArchitecturesInstallIn64BitMode={arch}
UninstallDisplayIcon={{app}}\{binary}.exe
{icon}OutputDir=.
OutputBaseFilename={stem}-setup
Compression=lzma2
SolidCompression=yes

[Files]
Source: "{stem}\*"; DestDir: "{{app}}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{{autoprograms}}\{name}"; Filename: "{{app}}\{binary}.exe"{shortcut}
"#
    )
}

#[cfg(test)]
#[path = "../../tests/unit/windows.rs"]
mod tests;
