use super::{Format, Options, copy, linux, macos, package_dir, stage_dir, windows};
use crate::{Choice, toolchain};
use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use serde_json::{Map, Value};
use std::{
    collections::BTreeSet,
    env, fs,
    path::{Component, Path, PathBuf},
    process::Command,
};

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
struct Settings {
    application_id: Option<String>,
    app_name: Option<String>,
    icon: Option<PathBuf>,
    resources: Vec<PathBuf>,
    formats: Vec<Format>,
    maintainer: Option<String>,
}

pub(super) enum Backend {
    Linux(linux::Config),
    Windows(windows::Config),
    Macos(macos::Config),
}

pub(super) struct App<'a> {
    pub binary: &'a str,
    pub name: String,
    pub id: String,
    pub version: String,
    pub summary: String,
    pub maintainer: String,
    pub license: &'a str,
    pub license_file: Option<PathBuf>,
    pub url: &'a str,
    pub arch: String,
    pub root: PathBuf,
    pub icon: Option<PathBuf>,
    pub resources: BTreeSet<PathBuf>,
    pub formats: Vec<Format>,
}

impl<'a> App<'a> {
    pub(super) fn resolve(
        choice: Choice<'a>,
        options: &Options,
        system: &str,
        offline: bool,
    ) -> Result<(Self, Backend)> {
        let cargo_target = env::var("CARGO_BUILD_TARGET").ok();
        let arch = architecture(
            options.target.as_deref().or(cargo_target.as_deref()),
            system,
        )?;
        ensure!(
            matches!(arch.as_str(), "x86_64" | "aarch64"),
            "unsupported desktop architecture: {arch}"
        );
        let package = choice.package;
        let binary = choice.target.name.as_str();
        let root = package_dir(package)?.canonicalize()?;
        let solor = &package.metadata["solor"];
        let mut shared = table(solor, "desktop")?;
        for key in ["application-id", "app-name", "icon"] {
            if let Some(value) = solor.get(key) {
                shared.entry(key).or_insert_with(|| value.clone());
            }
        }
        let mut platform = table(solor, system)?;
        for key in [
            "application-id",
            "app-name",
            "icon",
            "formats",
            "resources",
            "maintainer",
        ] {
            if let Some(value) = platform.remove(key) {
                shared.insert(key.into(), value);
            }
        }
        let settings: Settings = serde_json::from_value(Value::Object(shared))
            .context("reading desktop packaging settings")?;
        let formats = formats(
            system,
            if options.format.is_empty() {
                &settings.formats
            } else {
                &options.format
            },
        )?;
        let id = options
            .application_id
            .clone()
            .or(settings.application_id)
            .unwrap_or_else(|| {
                if system == "macos" {
                    crate::apple::default_bundle_id(package.name.as_str(), binary)
                } else {
                    binary.to_owned()
                }
            });
        for (field, value) in [("application-id", id.as_str()), ("binary name", binary)] {
            ensure!(
                value.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
                    && value
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)),
                "invalid desktop {field}: {value:?}"
            );
        }
        let name = options
            .app_name
            .clone()
            .or(settings.app_name)
            .unwrap_or_else(|| binary.to_owned());
        let maintainer = settings
            .maintainer
            .or_else(|| package.authors.first().cloned())
            .unwrap_or_else(|| format!("{name} maintainers"));
        let summary = package
            .description
            .as_deref()
            .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| name.clone());
        let license = package.license.as_deref().unwrap_or("custom");
        let url = package
            .homepage
            .as_deref()
            .or(package.repository.as_deref())
            .unwrap_or("");
        for value in [&name, &maintainer, &summary, license] {
            ensure!(
                !value.trim().is_empty() && !value.contains(char::is_control),
                "invalid package metadata: {value:?}"
            );
        }
        ensure!(!url.contains(char::is_control), "invalid package URL");
        let icon = options
            .icon
            .clone()
            .or(settings.icon)
            .map(|path| {
                let source = source_path(&root, &path)?;
                ensure!(source.is_file(), "not an icon file: {}", path.display());
                Ok::<_, anyhow::Error>(source)
            })
            .transpose()?;
        let mut resources = BTreeSet::new();
        for path in settings.resources {
            let source = source_path(&root, &path)?;
            collect(&root, &source, &mut resources)?;
        }
        let license_file = package
            .license_file
            .as_ref()
            .map(|path| root.join(path.as_std_path()))
            .or_else(|| {
                ["LICENSE", "LICENSE.md", "LICENSE.txt"]
                    .into_iter()
                    .map(|name| root.join(name))
                    .find(|path| path.is_file() && !path.is_symlink())
            });
        if let Some(path) = &license_file {
            ensure!(path.is_file(), "missing license file: {}", path.display());
        }
        let app = Self {
            binary,
            name,
            id,
            version: package.version.to_string(),
            summary,
            maintainer,
            license,
            license_file,
            url,
            arch,
            root,
            icon,
            resources,
            formats,
        };
        let platform = Value::Object(platform);
        let backend = match system {
            "linux" => {
                let settings = serde_json::from_value(platform)
                    .context("reading [package.metadata.solor.linux]")?;
                Backend::Linux(linux::resolve(&app, settings, offline)?)
            }
            "windows" => {
                let config = serde_json::from_value(platform)
                    .context("reading [package.metadata.solor.windows]")?;
                windows::check(&app, &config)?;
                Backend::Windows(config)
            }
            "macos" => {
                let config = serde_json::from_value(platform)
                    .context("reading [package.metadata.solor.macos]")?;
                macos::check(&app, &config)?;
                Backend::Macos(config)
            }
            _ => bail!("unsupported desktop platform: {system}"),
        };
        Ok((app, backend))
    }

    pub(super) fn copy_resources(&self, destination: &Path) -> Result<u64> {
        let mut size = 0;
        for path in &self.resources {
            let source = self.root.join(path);
            if source.is_dir() {
                stage_dir(&destination.join(path))?;
            } else {
                size += copy(&source, &destination.join(path), false)?;
            }
        }
        Ok(size)
    }
}

fn table(metadata: &Value, key: &str) -> Result<Map<String, Value>> {
    match metadata.get(key) {
        Some(value) => value
            .as_object()
            .cloned()
            .with_context(|| format!("package.metadata.solor.{key} must be a table")),
        None => Ok(Map::new()),
    }
}

fn formats(system: &str, selected: &[Format]) -> Result<Vec<Format>> {
    let available: &[Format] = match system {
        "linux" => &[
            Format::TarGz,
            Format::Deb,
            Format::Rpm,
            Format::PkgTarZst,
            Format::Appimage,
        ],
        "windows" => &[Format::Zip, Format::Setup],
        "macos" => &[Format::App, Format::Dmg, Format::Zip],
        _ => bail!("unsupported desktop platform: {system}"),
    };
    if selected.is_empty() {
        return Ok(vec![available[0]]);
    }
    let mut output = Vec::new();
    for format in selected {
        let formats = if *format == Format::All {
            available
        } else {
            std::slice::from_ref(format)
        };
        for &format in formats {
            ensure!(
                format == Format::Dir || available.contains(&format),
                "{} is not a {system} format; choose dir, all or {}",
                format.name(),
                available
                    .iter()
                    .map(Format::name)
                    .collect::<Vec<_>>()
                    .join(", ")
            );
            if !output.contains(&format) {
                output.push(format);
            }
        }
    }
    Ok(output)
}

fn architecture(target: Option<&str>, system: &str) -> Result<String> {
    let Some(target) = target else {
        ensure!(
            system == env::consts::OS,
            "specify a {system} Rust target with --target when cross-compiling from {}",
            env::consts::OS
        );
        return Ok(env::consts::ARCH.to_owned());
    };
    toolchain::check_rust_target(target)?;
    let cfg = Command::new(env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
        .args(["--print", "cfg", "--target", target])
        .output()
        .context("reading Rust target configuration")?;
    let cfg = std::str::from_utf8(&cfg.stdout)?;
    let value = |name: &str| {
        cfg.lines()
            .filter_map(|line| line.split_once('='))
            .find_map(|(key, value)| (key == name).then(|| value.trim_matches('"')))
    };
    ensure!(
        value("target_os") == Some(system),
        "{target} is not a {system} target"
    );
    Ok(value("target_arch")
        .context("missing Rust target architecture")?
        .to_owned())
}

pub(super) fn source_path(root: &Path, relative: &Path) -> Result<PathBuf> {
    let mut path = root.to_owned();
    for component in relative.components() {
        match component {
            Component::CurDir => continue,
            Component::Normal(part) => path.push(part),
            _ => bail!(
                "desktop resources must be package-relative: {}",
                relative.display()
            ),
        }
        let kind = path
            .symlink_metadata()
            .with_context(|| format!("locating resource {}", path.display()))?
            .file_type();
        ensure!(
            !kind.is_symlink(),
            "unsupported resource: {}",
            path.display()
        );
    }
    ensure!(
        path != root,
        "select a resource inside the package directory"
    );
    Ok(path)
}

fn collect(root: &Path, source: &Path, resources: &mut BTreeSet<PathBuf>) -> Result<()> {
    let kind = source.symlink_metadata()?.file_type();
    ensure!(
        kind.is_file() || kind.is_dir(),
        "unsupported resource: {}",
        source.display()
    );
    if resources.insert(source.strip_prefix(root)?.into()) && kind.is_dir() {
        for entry in fs::read_dir(source)? {
            collect(root, &entry?.path(), resources)?;
        }
    }
    Ok(())
}
