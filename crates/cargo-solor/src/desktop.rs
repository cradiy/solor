mod linux;
mod macos;
mod metadata;
mod windows;

use crate::{Choice, Platform, Project, select};
use anyhow::{Context, Result, ensure};
use cargo_metadata::Package;
use metadata::{App, Backend};
use serde::Deserialize;
use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::Command,
};
use usage_rs::{Args, ValueEnum};

#[derive(Args)]
#[usage(unknown_flags = "error", args_override_self = false)]
pub(super) struct Build {
    #[usage(flatten)]
    project: Project,
    #[usage(flatten)]
    options: Options,
    /// Build with the release profile (default).
    #[usage(long)]
    release: bool,
    /// Use the application's named Cargo profile.
    #[usage(long, conflicts = "--release")]
    profile: Option<String>,
    /// Destination directory for the distribution files.
    #[usage(long, value_name = "PATH")]
    out_dir: Option<PathBuf>,
}

#[derive(Args, Default, PartialEq)]
pub(super) struct Options {
    /// Output formats, separated by commas. Defaults to the selected platform's configuration.
    #[usage(long, value_enum, delimiter = ',')]
    format: Vec<Format>,
    /// Rust target triple for the desktop executable.
    #[usage(long, value_name = "TRIPLE")]
    target: Option<String>,
    /// Override the desktop application identifier.
    #[usage(long)]
    application_id: Option<String>,
    /// Override the displayed application name.
    #[usage(long)]
    app_name: Option<String>,
    /// Override the icon with a file relative to the package directory.
    #[usage(long, value_name = "PATH")]
    icon: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, ValueEnum)]
#[serde(rename_all = "kebab-case")]
enum Format {
    Dir,
    #[usage(name = "tar.gz")]
    #[serde(rename = "tar.gz")]
    TarGz,
    Deb,
    Rpm,
    #[usage(name = "pkg.tar.zst")]
    #[serde(rename = "pkg.tar.zst")]
    PkgTarZst,
    Appimage,
    Zip,
    Setup,
    App,
    Dmg,
    All,
}

impl Format {
    fn name(&self) -> &'static str {
        match self {
            Self::Dir => "dir",
            Self::TarGz => "tar.gz",
            Self::Deb => "deb",
            Self::Rpm => "rpm",
            Self::PkgTarZst => "pkg.tar.zst",
            Self::Appimage => "appimage",
            Self::Zip => "zip",
            Self::Setup => "setup",
            Self::App => "app",
            Self::Dmg => "dmg",
            Self::All => "all",
        }
    }
}

pub(super) fn package_dir(package: &Package) -> Result<&Path> {
    package
        .manifest_path
        .as_std_path()
        .parent()
        .context("Cargo package has no directory")
}

pub(super) fn doctor(
    choice: Choice<'_>,
    options: &Options,
    system: &str,
    offline: bool,
) -> Result<()> {
    let (app, _) = App::resolve(choice, options, system, offline)?;
    println!(
        "  Ready  {system} ({})  {}",
        app.arch,
        app.formats
            .iter()
            .map(|f| f.name())
            .collect::<Vec<_>>()
            .join(", ")
    );
    Ok(())
}

pub(super) fn build(build: Build, system: &str) -> Result<()> {
    let metadata = build
        .project
        .metadata(None)
        .no_deps()
        .exec()
        .context("reading Cargo workspace")?;
    let choice = select(&metadata, &build.project, Some(Platform::Desktop))?;
    let (app, backend) = App::resolve(choice, &build.options, system, build.project.offline)?;
    let output = match build.out_dir {
        Some(path) => env::current_dir()?.join(path),
        None => metadata
            .target_directory
            .as_std_path()
            .join("solor")
            .join(system)
            .join(choice.package.name.as_str())
            .join(if choice.target.is_example() {
                "example"
            } else {
                "bin"
            })
            .join(&choice.target.name),
    };
    fs::create_dir_all(&output).with_context(|| format!("creating {}", output.display()))?;
    let output = output.canonicalize()?;
    for resource in &app.resources {
        ensure!(
            !output.starts_with(app.root.join(resource)),
            "the output directory cannot be inside a packaged resource: {}",
            resource.display()
        );
    }

    let mut cargo = build.project.cargo("build", choice.package);
    if build.release || build.profile.is_none() {
        cargo.arg("--release");
    } else if let Some(profile) = &build.profile {
        cargo.args(["--profile", profile]);
    }
    if let Some(target) = &build.options.target {
        cargo.args(["--target", target]);
    }
    if let Backend::Macos(config) = &backend
        && let Some(version) = &config.minimum_system_version
    {
        cargo.env("MACOSX_DEPLOYMENT_TARGET", version);
    }
    let executable = choice.build_executable(&mut cargo)?;
    let work = tempfile::Builder::new()
        .prefix(".solor-")
        .tempdir_in(&output)?;
    let artifacts = match backend {
        Backend::Linux(config) => linux::package(&app, &config, &executable, work.path()),
        Backend::Windows(config) => windows::package(&app, &config, &executable, work.path()),
        Backend::Macos(config) => macos::package(&app, &config, &executable, work.path()),
    }?;
    publish(artifacts, &output, work.path())
}

fn publish(mut artifacts: Vec<PathBuf>, output: &Path, work: &Path) -> Result<()> {
    use sha2::{Digest, Sha256};

    let mut checksums = Vec::new();
    for artifact in &artifacts {
        if artifact.is_dir() {
            continue;
        }
        let filename = artifact
            .file_name()
            .context("missing artifact name")?
            .to_string_lossy();
        let mut digest = Sha256::new();
        let mut file =
            fs::File::open(artifact).with_context(|| format!("reading {}", artifact.display()))?;
        io::copy(&mut file, &mut digest)?;
        let checksum = work.join(format!("{filename}.sha256"));
        fs::write(&checksum, format!("{:x}  {filename}\n", digest.finalize()))?;
        checksums.push(checksum);
    }
    artifacts.extend(checksums);

    // Check all destinations before replacing any part of a multi-format export.
    for artifact in &artifacts {
        let dest = output.join(artifact.file_name().context("missing artifact name")?);
        if !dest.try_exists()? {
            continue;
        }
        if artifact.is_dir() {
            ensure!(
                !dest.is_symlink()
                    && (dest.join(".solor-dist").is_file()
                        || dest.join("Contents/Resources/.solor-dist").is_file()),
                "refusing to replace an unmanaged directory: {}",
                dest.display()
            );
        } else {
            ensure!(
                dest.symlink_metadata()?.is_file(),
                "expected a regular output file: {}",
                dest.display()
            );
        }
    }
    for artifact in artifacts {
        let name = artifact.file_name().context("missing artifact name")?;
        let destination = output.join(name);
        let backup = work.join("previous").join(name);
        if artifact.is_dir() && destination.try_exists()? {
            fs::create_dir_all(work.join("previous"))?;
            fs::rename(&destination, &backup)?;
        }
        if let Err(err) = fs::rename(&artifact, &destination) {
            if backup.exists() {
                fs::rename(backup, &destination)?;
            }
            return Err(err).with_context(|| format!("publishing {}", destination.display()));
        }
        println!("{}", destination.display());
    }
    Ok(())
}

fn run(command: &mut Command) -> Result<()> {
    let program = command.get_program().to_string_lossy().into_owned();
    let result = command
        .output()
        .with_context(|| format!("starting {program}"))?;
    ensure!(
        result.status.success(),
        "{program} exited with {}\n{}{}",
        result.status,
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    Ok(())
}

// Installed files can be owned by root. Only normalize directories inside the staging tree.
fn stage_dir(path: &Path) -> Result<()> {
    if !path.is_dir() {
        stage_dir(path.parent().context("missing staging directory")?)?;
        fs::create_dir(path)?;
        set_mode(path, 0o755)?;
    }
    Ok(())
}

fn stage_file(path: &Path, bytes: impl AsRef<[u8]>) -> Result<()> {
    stage_dir(path.parent().context("missing destination directory")?)?;
    fs::write(path, bytes)?;
    set_mode(path, 0o644)
}

fn copy(source: &Path, dest: &Path, executable: bool) -> Result<u64> {
    stage_dir(dest.parent().context("missing destination directory")?)?;
    let size = fs::copy(source, dest)
        .with_context(|| format!("copying {} to {}", source.display(), dest.display()))?;
    set_mode(dest, if executable { 0o755 } else { 0o644 })?;
    Ok(size)
}

fn set_mode(path: &Path, mode: u32) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(mode))?;
    }
    #[cfg(not(unix))]
    let _ = (path, mode);
    Ok(())
}
