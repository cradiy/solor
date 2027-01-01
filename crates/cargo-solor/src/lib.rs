//! Command-line tools for Solor applications.

mod android;
mod ios;
mod server;
mod skills;
mod toolchain;
mod web;

use anyhow::{Context, Result, bail, ensure};
use cargo_metadata::{CrateType, DependencyKind, Metadata, MetadataCommand, Package, Target};
use clap::{Args, Parser, Subcommand, ValueEnum};
use std::{
    env,
    io::{self, IsTerminal, Write},
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Parser)]
#[command(name = "solor", version, about)]
struct Cli {
    #[command(subcommand)]
    command: Action,
}

#[derive(Subcommand)]
enum Action {
    /// Discover and run a Solor Cargo application.
    Run(Run),
    /// Build a Solor application for distribution.
    Build(Build),
    /// Diagnose the tools required by an application (defaults to Web).
    Doctor(Doctor),
    /// List Android devices or start an Android Virtual Device.
    Android(Android),
    /// List iOS Simulator runtimes and devices.
    Ios(Ios),
    /// List or install embedded Solor agent skills.
    Skills(Skills),
}

#[derive(Args)]
struct Skills {
    #[command(subcommand)]
    action: skills::Action,
}

#[derive(Args)]
struct Android {
    #[command(subcommand)]
    action: android::Action,
}

#[derive(Args)]
struct Ios {
    #[command(subcommand)]
    action: ios::Action,
}

#[derive(Args)]
struct Run {
    #[arg(value_enum)]
    platform: Option<Platform>,
    #[command(flatten)]
    build: BuildOptions,
    #[command(flatten)]
    android: AndroidAppOptions,
    /// Preferred Web port (default 8000). Uses a free port if occupied.
    #[arg(long, value_name = "PORT")]
    port: Option<u16>,
    /// Serve the Web application without opening the default browser.
    #[arg(long)]
    no_open: bool,
    /// Use this connected Android device (ADB serial) or iOS device (UDID/name).
    #[arg(long, conflicts_with_all = ["avd", "sim"])]
    device: Option<String>,
    /// Start or reuse this Android Virtual Device.
    #[arg(long)]
    avd: Option<String>,
    /// Start an Android Virtual Device without a window.
    #[arg(long, conflicts_with = "device")]
    headless: bool,
    /// Follow application logs (Android logcat or iOS console).
    #[arg(long)]
    log: bool,
    /// Select an iOS / iPadOS Simulator by name or UDID.
    #[arg(long, value_name = "NAME_OR_UDID")]
    sim: Option<String>,
    /// Override the iOS CFBundleIdentifier declared in Cargo.toml.
    #[arg(long, value_name = "ID")]
    bundle_id: Option<String>,
    /// Code signing identity for physical iOS device deployment (e.g. "Apple Development: ...").
    #[arg(long, value_name = "IDENTITY")]
    sign_identity: Option<String>,
    /// Path to a `.mobileprovision` profile embedded for physical iOS device deployment.
    #[arg(long, value_name = "PATH")]
    provisioning_profile: Option<PathBuf>,
    /// Optional `.entitlements` plist merged over profile-derived entitlements for iOS signing.
    #[arg(long, value_name = "PATH")]
    entitlements: Option<PathBuf>,
}

#[derive(Args)]
struct Build {
    #[command(subcommand)]
    platform: BuildPlatform,
}

#[derive(Subcommand)]
enum BuildPlatform {
    /// Export a static Web site using the release profile by default.
    Web(WebBuild),
    /// Build an Android APK or App Bundle without connecting a device.
    Android(AndroidBuild),
    /// Build an iOS / iPadOS `.app` bundle or signed `.ipa` archive.
    Ios(IosBuild),
}

#[derive(Args)]
struct IosBuild {
    #[command(flatten)]
    options: BuildOptions,
    /// Output format (`.app` bundle or signed `.ipa` archive for physical devices).
    #[arg(long, value_enum, default_value = "app")]
    format: ios::Format,
    /// Target destination (defaults to `device` for `.ipa` or signed builds, otherwise `simulator`).
    #[arg(long, value_enum)]
    destination: Option<ios::Destination>,
    /// Override the iOS CFBundleIdentifier declared in Cargo.toml.
    #[arg(long, value_name = "ID")]
    bundle_id: Option<String>,
    /// Code signing identity passed to `codesign` (required for `.ipa`).
    #[arg(long, value_name = "IDENTITY")]
    sign_identity: Option<String>,
    /// Path to a `.mobileprovision` profile copied into the `.app` bundle (required for `.ipa`).
    #[arg(long, value_name = "PATH")]
    provisioning_profile: Option<PathBuf>,
    /// Optional `.entitlements` plist merged over profile-derived entitlements during `codesign`.
    #[arg(long, value_name = "PATH")]
    entitlements: Option<PathBuf>,
    /// Destination directory for the built `.app` or `.ipa`.
    #[arg(long, value_name = "PATH")]
    out_dir: Option<PathBuf>,
}

#[derive(Args)]
struct AndroidBuild {
    #[command(flatten)]
    options: BuildOptions,
    /// Android ABIs to package (defaults to the host ABI for debug, both for release).
    #[arg(long, value_enum, value_delimiter = ',')]
    abi: Vec<android::Abi>,
    /// Output format. App Bundles require --release.
    #[arg(long, value_enum, default_value = "apk")]
    format: android::Format,
    #[command(flatten)]
    app: AndroidAppOptions,
    /// Keystore for signing a release artifact.
    #[arg(long, value_name = "PATH", requires_all = ["key_alias", "release"])]
    keystore: Option<PathBuf>,
    /// Signing key alias in the release keystore.
    #[arg(long, requires = "keystore")]
    key_alias: Option<String>,
    /// Destination directory for the built artifact.
    #[arg(long, value_name = "PATH")]
    out_dir: Option<PathBuf>,
}

#[derive(Args)]
struct AndroidAppOptions {
    /// Override the Android application ID declared in the selected package's Cargo.toml.
    #[arg(long)]
    application_id: Option<String>,
    /// Android version code (defaults to 1).
    #[arg(long, value_parser = clap::value_parser!(i32).range(1..))]
    version_code: Option<i32>,
    /// Android launcher label (defaults to the Cargo target name).
    #[arg(long)]
    app_name: Option<String>,
    /// Minimum Android API level (defaults to 26).
    #[arg(long, value_parser = clap::value_parser!(u32).range(1..))]
    min_sdk: Option<u32>,
    /// Target Android API level (defaults to 36).
    #[arg(long, value_parser = clap::value_parser!(u32).range(1..))]
    target_sdk: Option<u32>,
    /// Compile SDK, for example 36.1 (defaults to a compatible installed SDK).
    #[arg(long)]
    compile_sdk: Option<android::SdkVersion>,
}

impl AndroidAppOptions {
    fn is_specified(&self) -> bool {
        self.application_id.is_some()
            || self.version_code.is_some()
            || self.app_name.is_some()
            || self.min_sdk.is_some()
            || self.target_sdk.is_some()
            || self.compile_sdk.is_some()
    }
}

#[derive(Args)]
struct WebBuild {
    #[command(flatten)]
    options: BuildOptions,
    /// Destination directory for the generated static site.
    #[arg(long, value_name = "PATH")]
    out_dir: Option<PathBuf>,
}

#[derive(Args, Clone)]
struct BuildOptions {
    #[command(flatten)]
    project: Project,
    /// Build with the Cargo release profile.
    #[arg(long)]
    release: bool,
    /// Use a specific Cargo build profile with the project's settings.
    #[arg(long, value_name = "PROFILE", conflicts_with = "release")]
    profile: Option<String>,
    /// Select the Web renderer at startup. GPU requests fall back to CPU if unavailable.
    #[arg(long, value_enum)]
    renderer: Option<WebRenderer>,
    /// Path to the matching wasm-bindgen executable.
    #[arg(long, value_name = "PATH")]
    wasm_bindgen: Option<PathBuf>,
    /// Emit annotated pages as WebAssembly modules loaded on first use.
    #[arg(long)]
    split_pages: bool,
}

#[derive(Clone, Copy, ValueEnum)]
enum WebRenderer {
    Cpu,
    Gpu,
}

#[derive(Args)]
struct Doctor {
    #[arg(value_enum, default_value = "web")]
    platform: DoctorPlatform,
    #[command(flatten)]
    project: Project,
    /// Path to the wasm-bindgen executable to check.
    #[arg(long, value_name = "PATH")]
    wasm_bindgen: Option<PathBuf>,
    /// Android ABIs to check (defaults to the host ABI).
    #[arg(long, value_enum, value_delimiter = ',')]
    abi: Vec<android::Abi>,
}

#[derive(Clone, Copy, ValueEnum)]
enum DoctorPlatform {
    Web,
    Desktop,
    Android,
    Ios,
}

#[derive(Args, Clone)]
struct Project {
    /// Select a workspace package.
    #[arg(short, long)]
    package: Option<String>,
    /// Select a Cargo binary target.
    #[arg(long, conflicts_with = "example")]
    bin: Option<String>,
    /// Select a Cargo example target.
    #[arg(long)]
    example: Option<String>,
    /// Path to the project's Cargo manifest.
    #[arg(long, value_name = "PATH")]
    manifest_path: Option<PathBuf>,
    /// Enable Cargo features for the selected package.
    #[arg(short = 'F', long, value_name = "FEATURES")]
    features: Vec<String>,
    /// Use Cargo's offline mode.
    #[arg(long)]
    offline: bool,
    /// Require the project lockfile to stay unchanged.
    #[arg(long)]
    locked: bool,
}

impl Project {
    fn metadata(&self, target: Option<&str>) -> MetadataCommand {
        let mut command = MetadataCommand::new();
        if let Some(path) = &self.manifest_path {
            command.manifest_path(path);
        }
        let mut flags = Vec::new();
        if self.locked {
            flags.push("--locked".into());
        }
        if self.offline {
            flags.push("--offline".into());
        }
        if let Some(target) = target {
            flags.extend(["--filter-platform".into(), target.into()]);
            for features in &self.features {
                flags.extend(["--features".into(), features.clone()]);
            }
        }
        command.other_options(flags);
        command
    }
}

impl BuildOptions {
    fn cargo(&self, command: &str, package: &Package) -> Command {
        let mut cargo = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
        cargo
            .arg(command)
            .arg("--manifest-path")
            .arg(&package.manifest_path);
        if self.project.locked {
            cargo.arg("--locked");
        }
        if let Some(profile) = &self.profile {
            cargo.args(["--profile", profile]);
        } else if self.release {
            cargo.arg("--release");
        }
        if self.project.offline {
            cargo.arg("--offline");
        }
        for features in &self.project.features {
            cargo.args(["--features", features]);
        }
        cargo
    }
}

#[derive(Clone, Copy, Eq, PartialEq, ValueEnum)]
enum Platform {
    Web,
    Desktop,
    Android,
    Ios,
}

impl Platform {
    fn label(self) -> &'static str {
        match self {
            Self::Web => "Web",
            Self::Desktop => "Desktop",
            Self::Android => "Android",
            Self::Ios => "iOS",
        }
    }
}

#[derive(Clone, Copy)]
struct Choice<'a> {
    package: &'a Package,
    target: &'a Target,
    platform: Platform,
}

/// Runs the Solor command line in standalone or Cargo subcommand mode.
pub fn run_cli() -> Result<()> {
    use clap::{CommandFactory, FromArgMatches};

    let mut args: Vec<_> = env::args_os().collect();
    let mut command = Cli::command();
    if args
        .first()
        .and_then(|arg| Path::new(arg).file_stem())
        .is_some_and(|name| name == "cargo-solor")
    {
        command = command.name("cargo solor").bin_name("cargo solor");
        // Cargo passes its external subcommand name as the first argument.
        if args.get(1).is_some_and(|arg| arg == "solor") {
            args.remove(1);
        }
    }
    let cli =
        Cli::from_arg_matches(&command.get_matches_from(args)).unwrap_or_else(|error| error.exit());
    match cli.command {
        Action::Run(options) => run(options),
        Action::Build(Build {
            platform: BuildPlatform::Web(options),
        }) => build_web(options),
        Action::Build(Build {
            platform: BuildPlatform::Android(options),
        }) => build_android(options),
        Action::Build(Build {
            platform: BuildPlatform::Ios(options),
        }) => build_ios(options),
        Action::Doctor(options) => doctor(options),
        Action::Android(options) => android::run(options.action),
        Action::Ios(options) => ios::run(options.action),
        Action::Skills(options) => skills::run(options.action),
    }
}

fn run(options: Run) -> Result<()> {
    let ios_flags = options.sim.is_some()
        || options.bundle_id.is_some()
        || options.sign_identity.is_some()
        || options.provisioning_profile.is_some()
        || options.entitlements.is_some();
    let android_only_flags =
        options.avd.is_some() || options.headless || options.android.is_specified();
    let is_ios_target = options.platform == Some(Platform::Ios) || ios_flags;
    let android_flags = android_only_flags
        || (options.device.is_some() && !is_ios_target)
        || (options.log && !is_ios_target);
    let web_flags = options.build.renderer.is_some()
        || options.build.split_pages
        || options.port.is_some()
        || options.no_open
        || options.build.wasm_bindgen.is_some();
    ensure!(
        !(android_flags && web_flags),
        "Android flags cannot be combined with Web flags"
    );
    ensure!(
        !(ios_flags && (android_only_flags || web_flags)),
        "iOS flags cannot be combined with Android or Web flags"
    );
    let implied = if ios_flags {
        Some(Platform::Ios)
    } else if android_flags {
        Some(Platform::Android)
    } else if web_flags {
        Some(Platform::Web)
    } else {
        None
    };
    ensure!(
        !matches!((implied, options.platform), (Some(implied), Some(platform)) if implied != platform),
        "the chosen platform does not support the specified platform options"
    );
    let platform = options.platform.or(implied);
    let metadata = options
        .build
        .project
        .metadata(None)
        .no_deps()
        .exec()
        .context("reading Cargo workspace")?;
    let choice = select(&metadata, &options.build.project, platform)?;
    match choice.platform {
        Platform::Web => web::run(
            &options,
            choice.package,
            choice.target,
            metadata.target_directory.as_std_path(),
        ),
        Platform::Android => android::run_app(&options, choice, &metadata),
        Platform::Ios => ios::run_app(&options, choice, &metadata),
        Platform::Desktop => {
            let mut command = options.build.cargo("run", choice.package);
            if let Some(id) = configured_application_id(choice.package)? {
                command.env("SOLOR_APPLICATION_ID", id);
            } else {
                command.env_remove("SOLOR_APPLICATION_ID");
            }
            let status = command
                .args(cargo_target_args(choice.target))
                .status()
                .context("running desktop application")?;
            ensure!(status.success(), "desktop application exited with {status}");
            Ok(())
        }
    }
}

fn configured_application_id(package: &Package) -> Result<Option<&str>> {
    package
        .metadata
        .pointer("/solor/application-id")
        .map(|value| {
            let id = value
                .as_str()
                .context("application-id under [package.metadata.solor] must be a string")?;
            ensure!(
                !id.trim().is_empty() && !id.contains('\0'),
                "application-id under [package.metadata.solor] must be nonempty and contain no null bytes"
            );
            Ok(id)
        })
        .transpose()
}

fn build_web(mut options: WebBuild) -> Result<()> {
    options.options.release = options.options.profile.is_none();
    let metadata = options
        .options
        .project
        .metadata(None)
        .no_deps()
        .exec()
        .context("reading Cargo workspace")?;
    let choice = select(&metadata, &options.options.project, Some(Platform::Web))?;
    let output = options.out_dir.unwrap_or_else(|| {
        let kind = if choice.target.is_example() {
            "example"
        } else {
            "bin"
        };
        metadata
            .target_directory
            .as_std_path()
            .join("solor/dist")
            .join(choice.package.name.as_str())
            .join(kind)
            .join(&choice.target.name)
    });
    let output = env::current_dir()?.join(output);
    web::export(&options.options, choice.package, choice.target, &output)?;
    println!("Web site built at {}", output.display());
    Ok(())
}

fn build_android(options: AndroidBuild) -> Result<()> {
    anyhow::ensure!(
        options.options.renderer.is_none()
            && options.options.wasm_bindgen.is_none()
            && !options.options.split_pages,
        "Android builds do not accept Web options"
    );
    ensure!(
        options.format != android::Format::Aab || options.options.release,
        "Android App Bundles require --release"
    );
    let metadata = options
        .options
        .project
        .metadata(None)
        .env_remove(android::STORE_PASSWORD)
        .env_remove(android::KEY_PASSWORD)
        .no_deps()
        .exec()
        .context("reading Cargo workspace")?;
    let choice = select(&metadata, &options.options.project, Some(Platform::Android))?;
    android::export_app(&options, choice, &metadata)
}

fn build_ios(options: IosBuild) -> Result<()> {
    anyhow::ensure!(
        options.options.renderer.is_none()
            && options.options.wasm_bindgen.is_none()
            && !options.options.split_pages,
        "iOS builds do not accept Web options"
    );
    ios::validate_build_options(&options)?;
    let metadata = options
        .options
        .project
        .metadata(None)
        .no_deps()
        .exec()
        .context("reading Cargo workspace")?;
    let choice = select(&metadata, &options.options.project, Some(Platform::Ios))?;
    let artifact = ios::build_app(&options, choice, &metadata)?;
    println!("iOS artifact built at {}", artifact.display());
    Ok(())
}

fn select<'a>(
    metadata: &'a Metadata,
    project: &Project,
    platform: Option<Platform>,
) -> Result<Choice<'a>> {
    let choices = discover(metadata, project, platform);
    match choices.as_slice() {
        [] => bail!("no runnable Solor binary or example matches this project and platform"),
        [choice] if platform.is_some() || !io::stdin().is_terminal() => Ok(*choice),
        _ if !io::stdin().is_terminal() => {
            bail!(
                "multiple Solor targets are available; specify a platform, --package, --bin, or --example"
            )
        }
        _ => choose(&choices),
    }
}

fn doctor(options: Doctor) -> Result<()> {
    let platform = match options.platform {
        DoctorPlatform::Web => Platform::Web,
        DoctorPlatform::Desktop => Platform::Desktop,
        DoctorPlatform::Android => return android::doctor(&options.abi),
        DoctorPlatform::Ios => {
            ensure!(options.abi.is_empty(), "--abi requires doctor android");
            return ios::doctor();
        }
    };
    ensure!(options.abi.is_empty(), "--abi requires doctor android");
    let metadata = options
        .project
        .metadata(None)
        .no_deps()
        .exec()
        .context("reading Cargo workspace")?;
    let choices = discover(&metadata, &options.project, Some(platform));
    ensure!(
        !choices.is_empty(),
        "no {} Solor target for this project and host",
        platform.label()
    );
    let mut checked = std::collections::HashSet::new();
    let mut ready = true;
    for choice in choices {
        if !checked.insert(&choice.package.id) {
            continue;
        }
        println!("{} ({})", choice.platform.label(), choice.package.name);
        if choice.platform == Platform::Web {
            let dependencies = web::dependencies(&options.project, choice.package, choice.target)?;
            ready &= toolchain::WebTools::inspect(
                &dependencies.bindgen_version,
                options.wasm_bindgen.as_deref(),
            )
            .report();
        } else {
            println!("  Ready: native desktop host");
        }
    }
    ensure!(
        ready,
        "some Solor development tools are missing or incompatible"
    );
    Ok(())
}

fn discover<'a>(
    metadata: &'a Metadata,
    project: &Project,
    selected: Option<Platform>,
) -> Vec<Choice<'a>> {
    let desktop = desktop_available();
    let mut choices = Vec::new();
    let packages = if project.package.is_some() {
        metadata.workspace_packages()
    } else {
        metadata.workspace_default_packages()
    };
    for package in packages {
        if project
            .package
            .as_ref()
            .is_some_and(|name| name != package.name.as_str())
        {
            continue;
        }
        for target in &package.targets {
            if !target.crate_types.contains(&CrateType::Bin)
                || !selects_target(project, package, target)
                || !has_required_features(package, target, &project.features)
            {
                continue;
            }
            let dependencies = package.dependencies.iter().filter(|dependency| {
                dependency.kind == DependencyKind::Normal
                    || (target.is_example() && dependency.kind == DependencyKind::Development)
            });
            let web = dependencies.clone().any(|dependency| {
                matches!(
                    dependency.name.as_str(),
                    "solor" | "solor-platform" | "solor-web"
                )
            });
            let desktop = desktop
                && dependencies.clone().any(|dependency| {
                    matches!(
                        dependency.name.as_str(),
                        "solor"
                            | "solor-platform"
                            | "solor-linux"
                            | "solor-macos"
                            | "solor-windows"
                    )
                });
            let android = (target.is_example() && package.name.as_str() == "solor-platform")
                || dependencies
                    .clone()
                    .any(|dependency| dependency.name.as_str() == "solor-platform");
            let ios = (cfg!(target_os = "macos") || selected == Some(Platform::Ios))
                && ((target.is_example() && package.name.as_str() == "solor-platform")
                    || dependencies.clone().any(|dependency| {
                        matches!(dependency.name.as_str(), "solor-platform" | "solor-ios")
                    }));
            for (platform, available) in [
                (Platform::Web, web),
                (Platform::Desktop, desktop),
                (Platform::Android, android),
                (Platform::Ios, ios),
            ] {
                if available && selected.is_none_or(|selected| selected == platform) {
                    choices.push(Choice {
                        package,
                        target,
                        platform,
                    });
                }
            }
        }
    }
    choices.sort_by_key(|choice| {
        (
            choice.package.name.as_str(),
            choice.platform as u8,
            &choice.target.name,
        )
    });
    choices
}

fn selects_target(project: &Project, package: &Package, target: &Target) -> bool {
    if let Some(example) = &project.example {
        return target.is_example() && &target.name == example;
    }
    target.is_bin()
        && project
            .bin
            .as_ref()
            .or(package.default_run.as_ref())
            .is_none_or(|bin| bin == &target.name)
}

fn has_required_features(package: &Package, target: &Target, requested: &[String]) -> bool {
    if target.required_features.is_empty() {
        return true;
    }
    let mut features = vec!["default"];
    features.extend(requested.iter().flat_map(|value| {
        value
            .split(|c: char| c == ',' || c.is_ascii_whitespace())
            .filter(|name| !name.is_empty())
            .map(|name| match name.split_once('/') {
                Some((qualifier, feature)) if qualifier == package.name.as_str() => feature,
                _ => name,
            })
    }));
    let mut enabled = std::collections::HashSet::new();
    while let Some(feature) = features.pop() {
        if enabled.insert(feature)
            && let Some(dependencies) = package.features.get(feature)
        {
            features.extend(dependencies.iter().map(String::as_str));
        }
    }
    target
        .required_features
        .iter()
        .all(|feature| enabled.contains(feature.as_str()))
}

fn cargo_target_args(target: &Target) -> [&str; 2] {
    let flag = if target.is_example() {
        "--example"
    } else {
        "--bin"
    };
    [flag, &target.name]
}

fn choose<'a>(choices: &[Choice<'a>]) -> Result<Choice<'a>> {
    eprintln!("Select a Solor target");
    for (index, choice) in choices.iter().enumerate() {
        let number = index + 1;
        let label = choice.platform.label();
        let count = choices
            .iter()
            .filter(|candidate| candidate.platform == choice.platform)
            .count();
        if count > 1 {
            eprintln!(
                "  {number}. {label} ({} / {})",
                choice.package.name, choice.target.name
            );
        } else {
            eprintln!("  {number}. {label}");
        }
    }
    loop {
        eprint!("Platform [1-{}]: ", choices.len());
        io::stderr().flush()?;
        let mut input = String::new();
        if io::stdin().read_line(&mut input)? == 0 {
            bail!("platform selection cancelled");
        }
        let index = input
            .trim()
            .parse::<usize>()
            .ok()
            .and_then(|n| n.checked_sub(1));
        if let Some(choice) = index.and_then(|index| choices.get(index)) {
            return Ok(*choice);
        }
        eprintln!("Enter a number from the list.");
    }
}

fn desktop_available() -> bool {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::FileTypeExt;
        if env::var_os("WAYLAND_SOCKET").is_some() {
            return true;
        }
        let display =
            PathBuf::from(env::var_os("WAYLAND_DISPLAY").unwrap_or_else(|| "wayland-0".into()));
        let socket = if display.is_absolute() {
            display
        } else {
            let Some(runtime) = env::var_os("XDG_RUNTIME_DIR") else {
                return false;
            };
            PathBuf::from(runtime).join(display)
        };
        socket
            .metadata()
            .is_ok_and(|metadata| metadata.file_type().is_socket())
    }
    #[cfg(not(target_os = "linux"))]
    {
        cfg!(any(target_os = "macos", target_os = "windows"))
    }
}
