mod entry;

use super::{App, Format, copy, run, set_mode, stage_file};
use anyhow::{Context, Result, bail, ensure};
use flate2::{Compression, write::GzEncoder};
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    env, fs,
    io::{BufWriter, Read, Write},
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub(super) struct Settings {
    desktop_file: Option<PathBuf>,
    generic_name: Option<String>,
    comment: Option<String>,
    icon_name: Option<String>,
    categories: Vec<String>,
    keywords: Vec<String>,
    mime_types: Vec<String>,
    url_schemes: Vec<String>,
    args: Vec<String>,
    terminal: bool,
    try_exec: Option<String>,
    working_directory: Option<String>,
    no_display: Option<bool>,
    only_show_in: Vec<String>,
    not_show_in: Vec<String>,
    startup_notify: Option<bool>,
    startup_wm_class: Option<String>,
    dbus_activatable: Option<bool>,
    prefers_non_default_gpu: Option<bool>,
    single_main_window: Option<bool>,
    locales: BTreeMap<String, entry::Locale>,
    actions: Vec<entry::Action>,
    desktop_keys: BTreeMap<String, entry::Extra>,
    release: Option<u32>,
    dependencies: Dependencies,
}

pub(super) struct Config {
    desktop_entry: String,
    icon_path: Option<PathBuf>,
    release: u32,
    dependencies: Dependencies,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Dependencies {
    deb: Vec<String>,
    rpm: Vec<String>,
    arch: Vec<String>,
}

fn appimagetool() -> Command {
    let mut command =
        Command::new(env::var_os("APPIMAGETOOL").unwrap_or_else(|| "appimagetool".into()));
    command.env("APPIMAGE_EXTRACT_AND_RUN", "1");
    command
}

pub(super) fn resolve(app: &App<'_>, settings: Settings, offline: bool) -> Result<Config> {
    let release = settings.release.unwrap_or(1);
    ensure!(release > 0, "Linux package release must be positive");
    let (desktop_entry, icon_name) = entry::resolve(app, &settings)?;
    let deps = &settings.dependencies;
    for dependency in deps.deb.iter().chain(&deps.rpm).chain(&deps.arch) {
        ensure!(
            !dependency.trim().is_empty() && !dependency.contains(char::is_control),
            "invalid package dependency: {dependency:?}"
        );
    }
    let icon_path = app
        .icon
        .as_deref()
        .map(|source| icon_path(source, icon_name.as_deref().unwrap_or(&app.id)))
        .transpose()?;
    for format in &app.formats {
        let mut command = match format {
            Format::Dir | Format::TarGz => continue,
            Format::Deb => Command::new("dpkg-deb"),
            Format::Rpm => Command::new("rpmbuild"),
            Format::PkgTarZst => Command::new("bsdtar"),
            Format::Appimage => {
                ensure!(
                    app.icon.is_some(),
                    "AppImage requires an SVG or PNG icon in package.metadata.solor.icon"
                );
                if let Some(path) = env::var_os("APPIMAGE_RUNTIME_FILE") {
                    check_elf(&PathBuf::from(path), &app.arch)
                        .context("checking APPIMAGE_RUNTIME_FILE")?;
                } else {
                    ensure!(
                        !offline,
                        "set APPIMAGE_RUNTIME_FILE for offline AppImage builds"
                    );
                }
                appimagetool()
            }
            _ => unreachable!("validated Linux format"),
        };
        let version = command.arg("--version").output().with_context(|| {
            format!(
                "checking {} for {format:?}",
                command.get_program().to_string_lossy()
            )
        })?;
        ensure!(
            version.status.success(),
            "{} --version failed: {}",
            command.get_program().to_string_lossy(),
            String::from_utf8_lossy(&version.stderr)
        );
    }
    Ok(Config {
        desktop_entry,
        icon_path,
        release,
        dependencies: settings.dependencies,
    })
}

fn check_elf(path: &Path, arch: &str) -> Result<()> {
    let mut header = [0; 20];
    fs::File::open(path)
        .and_then(|mut file| file.read_exact(&mut header))
        .with_context(|| format!("reading {}", path.display()))?;
    let machine = if arch == "x86_64" { 62 } else { 183 };
    ensure!(
        header.starts_with(b"\x7fELF\x02\x01") && header[18..20] == [machine, 0],
        "{} is not a Linux {arch} executable; check the Cargo build target",
        path.display()
    );
    Ok(())
}

fn icon_path(path: &Path, name: &str) -> Result<PathBuf> {
    let extension = path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default();
    let size = match extension {
        "svg" => {
            ensure!(
                fs::read_to_string(path)?.contains("<svg"),
                "invalid SVG icon: {}",
                path.display()
            );
            "scalable".into()
        }
        "png" => {
            let mut header = [0; 24];
            fs::File::open(path)?.read_exact(&mut header)?;
            let width = u32::from_be_bytes(header[16..20].try_into()?);
            ensure!(
                header.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR")
                    && width > 0
                    && header[16..20] == header[20..24],
                "expected a square PNG icon: {}",
                path.display()
            );
            format!("{width}x{width}")
        }
        _ => bail!("Linux icons must be SVG or PNG: {}", path.display()),
    };
    Ok(PathBuf::from("share/icons/hicolor")
        .join(size)
        .join("apps")
        .join(format!("{name}.{extension}")))
}

struct Payload<'a> {
    usr: PathBuf,
    app: &'a App<'a>,
    config: &'a Config,
    package: String,
    size: u64,
    desktop: PathBuf,
}

impl<'a> Payload<'a> {
    fn stage(app: &'a App<'a>, config: &'a Config, executable: &Path, work: &Path) -> Result<Self> {
        check_elf(executable, &app.arch)?;
        let usr = work.join("root/usr");
        let package = app.binary.to_ascii_lowercase().replace('_', "-");
        let mut size = copy(executable, &usr.join("bin").join(app.binary), true)?;
        size += app.copy_resources(&usr.join("share").join(app.binary))?;
        if let Some(file) = &app.license_file {
            size += copy(
                file,
                &usr.join("share/licenses").join(&package).join("LICENSE"),
                false,
            )?;
        }
        if let (Some(source), Some(path)) = (&app.icon, &config.icon_path) {
            size += copy(source, &usr.join(path), false)?;
        }
        let desktop = PathBuf::from(format!("share/applications/{}.desktop", app.id));
        stage_file(&usr.join(&desktop), &config.desktop_entry)?;
        size += config.desktop_entry.len() as u64;
        Ok(Self {
            usr,
            app,
            config,
            package,
            size,
            desktop,
        })
    }

    fn deb(&self, work: &Path) -> Result<PathBuf> {
        let app = self.app;
        let arch = if app.arch == "x86_64" {
            "amd64"
        } else {
            "arm64"
        };
        let version = app.version.replacen('-', "~", 1);
        let name = &self.package;
        ensure!(
            name.len() >= 2 && !name.starts_with('-'),
            "invalid Debian package name: {name}"
        );
        let root = work.join("root");
        let metadata = root.join("DEBIAN");
        let mut control = format!(
            "Package: {name}\nVersion: {version}-{}\nArchitecture: {arch}\nMaintainer: {}\nInstalled-Size: {}\nDescription: {}\n",
            self.config.release,
            app.maintainer,
            self.size.div_ceil(1024),
            app.summary
        );
        if !self.config.dependencies.deb.is_empty() {
            control.push_str(&format!(
                "Depends: {}\n",
                self.config.dependencies.deb.join(", ")
            ));
        }
        stage_file(&metadata.join("control"), control)?;
        let dest = work.join(format!(
            "{name}_{version}-{}_{arch}.deb",
            self.config.release
        ));
        run(Command::new("dpkg-deb")
            .args(["--root-owner-group", "--build"])
            .arg(&root)
            .arg(&dest))?;
        fs::remove_dir_all(metadata)?;
        Ok(dest)
    }

    fn rpm(&self, work: &Path) -> Result<PathBuf> {
        let app = self.app;
        let name = &self.package;
        let version = app.version.replace('-', "~");
        let arch = &app.arch;
        // rpmbuild can clean its buildroot, and RPM macro paths must not contain spaces.
        let scratch = tempfile::tempdir()?;
        let top = scratch.path();
        let root = top.join("root");
        fs::create_dir(&root)?;
        run(Command::new("cp").arg("-Rp").arg(&self.usr).arg(&root))?;
        let escape = |value: &str| value.replace('%', "%%");
        let mut spec = format!(
            "Name: {name}\nVersion: {version}\nRelease: {}\nSummary: {}\nLicense: {}\nPackager: {}\n",
            self.config.release,
            escape(&app.summary),
            escape(app.license),
            escape(&app.maintainer)
        );
        for dep in &self.config.dependencies.rpm {
            spec.push_str(&format!("Requires: {}\n", escape(dep)));
        }
        spec.push_str(&format!(
            "\n%description\n{}\n\n%files\n%defattr(-,root,root,-)\n/usr/bin/{}\n/usr/{}\n",
            escape(&app.summary),
            app.binary,
            self.desktop.display()
        ));
        if let Some(icon) = &self.config.icon_path {
            spec.push_str(&format!("/usr/{}\n", icon.display()));
        }
        if app.license_file.is_some() {
            spec.push_str(&format!("%license /usr/share/licenses/{name}/LICENSE\n"));
        }
        if !app.resources.is_empty() {
            spec.push_str(&format!("/usr/share/{}\n", app.binary));
        }
        let path = top.join("package.spec");
        fs::write(&path, spec)?;
        run(Command::new("rpmbuild")
            .args(["-bb", "--nodeps", "--target", arch, "--buildroot"])
            .arg(&root)
            .args([
                "--define",
                &format!("_topdir {}", top.display()),
                "--define",
                &format!("_tmppath {}", top.display()),
                "--define",
                "_build_id_links none",
                "--define",
                "debug_package %{nil}",
                "--define",
                "source_date_epoch_from_changelog 0",
                "--define",
                "_rpmfilename package.rpm",
            ])
            .arg(path))?;
        let dest = work.join(format!(
            "{name}-{version}-{}.{arch}.rpm",
            self.config.release
        ));
        fs::copy(top.join("RPMS/package.rpm"), &dest).context("collecting RPM")?;
        Ok(dest)
    }

    fn pacman(&self, work: &Path) -> Result<PathBuf> {
        let app = self.app;
        let arch = &app.arch;
        let name = &self.package;
        let version = app.version.replace('-', ".");
        let date = match env::var("SOURCE_DATE_EPOCH") {
            Ok(value) => value.parse::<i64>().context("invalid SOURCE_DATE_EPOCH")?,
            Err(_) => jiff::Timestamp::now().as_second(),
        };
        let mut info = format!(
            "pkgname = {name}\npkgbase = {name}\nxdata = pkgtype=pkg\npkgver = {version}-{}\npkgdesc = {}\nurl = {}\nbuilddate = {date}\npackager = {}\nsize = {}\narch = {arch}\nlicense = {}\n",
            self.config.release, app.summary, app.url, app.maintainer, self.size, app.license
        );
        for dependency in &self.config.dependencies.arch {
            info.push_str(&format!("depend = {dependency}\n"));
        }
        let root = work.join("root");
        stage_file(&root.join(".PKGINFO"), info)?;
        run(Command::new("bsdtar").current_dir(&root).args([
            "--format=mtree",
            "--options=!all,use-set,type,uid,gid,mode,time,size,sha256,link",
            "--uid",
            "0",
            "--gid",
            "0",
            "-czf",
            ".MTREE",
            ".PKGINFO",
            "usr",
        ]))?;
        set_mode(&root.join(".MTREE"), 0o644)?;
        let dest = work.join(format!(
            "{name}-{version}-{}-{arch}.pkg.tar.zst",
            self.config.release
        ));
        run(Command::new("bsdtar")
            .current_dir(&root)
            .args([
                "--zstd", "--uid", "0", "--gid", "0", "--uname", "root", "--gname", "root", "-cf",
            ])
            .arg(&dest)
            .args([".PKGINFO", ".MTREE", "usr"]))?;
        fs::remove_file(root.join(".PKGINFO"))?;
        fs::remove_file(root.join(".MTREE"))?;
        Ok(dest)
    }

    fn appimage(&self, work: &Path) -> Result<PathBuf> {
        let app = self.app;
        let root = work.join("root");
        let launcher = root.join("AppRun");
        fs::write(
            &launcher,
            format!(
                "#!/bin/sh\nexport SOLOR_APPLICATION_ID={}\nexec \"$(dirname \"$(readlink -f \"$0\")\")/usr/bin/{}\" \"$@\"\n",
                app.id, app.binary
            ),
        )?;
        set_mode(&launcher, 0o755)?;
        let icon = self
            .config
            .icon_path
            .as_ref()
            .context("missing AppImage icon")?;
        for path in [&self.desktop, icon] {
            fs::copy(
                self.usr.join(path),
                root.join(path.file_name().context("missing filename")?),
            )?;
        }
        fs::copy(self.usr.join(icon), root.join(".DirIcon"))?;
        let dest = work.join(format!(
            "{}-{}-{}.AppImage",
            app.binary, app.version, app.arch
        ));
        let mut tool = appimagetool();
        tool.env("ARCH", &app.arch)
            .env("VERSION", &app.version)
            .args(["--no-appstream", "--mksquashfs-opt=-no-xattrs"]);
        if let Some(runtime) = env::var_os("APPIMAGE_RUNTIME_FILE") {
            tool.arg("--runtime-file").arg(runtime);
        }
        run(tool.arg(&root).arg(&dest))?;
        set_mode(&dest, 0o755)?;
        Ok(dest)
    }
}

pub(super) fn package(
    app: &App<'_>,
    config: &Config,
    executable: &Path,
    work: &Path,
) -> Result<Vec<PathBuf>> {
    let payload = Payload::stage(app, config, executable, work)?;
    let mut output = Vec::new();
    let stem = format!("{}-{}-linux-{}", app.binary, app.version, app.arch);
    for format in &app.formats {
        let artifact = match format {
            Format::Deb => payload.deb(work)?,
            Format::Rpm => payload.rpm(work)?,
            Format::PkgTarZst => payload.pacman(work)?,
            Format::TarGz => {
                let dest = work.join(format!("{stem}.tar.gz"));
                let file = BufWriter::new(fs::File::create(&dest)?);
                let mut archive = tar::Builder::new(GzEncoder::new(file, Compression::default()));
                archive.mode(tar::HeaderMode::Deterministic);
                archive.append_dir_all(&stem, &payload.usr)?;
                archive.into_inner()?.finish()?.flush()?;
                dest
            }
            Format::Appimage | Format::Dir => continue,
            _ => unreachable!("validated Linux format"),
        };
        output.push(artifact);
    }
    if app.formats.contains(&Format::Appimage) {
        output.push(payload.appimage(work)?);
    }
    if app.formats.contains(&Format::Dir) {
        let destination = work.join(stem);
        fs::rename(&payload.usr, &destination)?;
        fs::write(destination.join(".solor-dist"), b"")?;
        output.push(destination);
    }
    Ok(output)
}
