//! iOS and iPadOS Simulator discovery, doctor checks, `.app` bundle assembly, and launching.
use crate::{Choice, Run, cargo_target_args};
use anyhow::{Context, Result, bail, ensure};
use cargo_metadata::{Metadata, Package, Target};
use clap::Subcommand;
use serde_json::Value;
use std::{
    fmt::Write as _,
    fs,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

const DEFAULT_DEPLOYMENT_TARGET: &str = "16.0";
const DEFAULT_SCENE_CONFIG_NAME: &str = "SolorDefaultConfiguration";
const DEFAULT_SCENE_DELEGATE_CLASS: &str = "SolorSceneDelegate";
const DEVICE_TARGET: &str = "aarch64-apple-ios";

const DEFAULT_ORIENTATIONS: [&str; 4] = [
    "UIInterfaceOrientationPortrait",
    "UIInterfaceOrientationLandscapeLeft",
    "UIInterfaceOrientationLandscapeRight",
    "UIInterfaceOrientationPortraitUpsideDown",
];

#[derive(Subcommand)]
pub(crate) enum Action {
    /// List installed iOS Simulator runtimes and available iPhone / iPad simulators.
    Devices,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct IosRuntimeInfo {
    pub(crate) name: String,
    pub(crate) identifier: String,
    pub(crate) version: String,
    pub(crate) is_available: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct SimulatorDevice {
    pub(crate) udid: String,
    pub(crate) name: String,
    pub(crate) state: String,
    pub(crate) runtime: String,
    pub(crate) is_available: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct IosAppConfig {
    pub(crate) bundle_id: String,
    pub(crate) app_name: String,
    pub(crate) executable: String,
    pub(crate) version: String,
    pub(crate) deployment_target: String,
    pub(crate) device_families: Vec<u8>,
    pub(crate) orientations: Vec<String>,
    pub(crate) background_modes: Vec<String>,
    pub(crate) url_schemes: Vec<String>,
}

pub(crate) fn simulator_target() -> &'static str {
    if cfg!(target_arch = "x86_64") {
        "x86_64-apple-ios"
    } else {
        "aarch64-apple-ios-sim"
    }
}

pub(crate) fn run(action: Action) -> Result<()> {
    ensure_macos_host()?;
    match action {
        Action::Devices => {
            let runtimes = list_runtimes()?;
            let devices = list_simulators()?;
            println!("iOS Simulator runtimes");
            if runtimes.is_empty() {
                println!("  None installed. Install one with: xcodebuild -downloadPlatform iOS");
            } else {
                for runtime in &runtimes {
                    println!("  {} | {}", runtime.name, runtime.identifier);
                }
            }
            println!("iOS Simulators");
            if devices.is_empty() {
                println!("  None available");
            } else {
                for device in &devices {
                    println!(
                        "  {} | {} | {} | {}",
                        device.udid, device.name, device.runtime, device.state
                    );
                }
            }
            Ok(())
        }
    }
}

pub(crate) fn doctor() -> Result<()> {
    println!("iOS / iPadOS (Xcode & Simulator)");
    if !cfg!(target_os = "macos") {
        println!("  Unavailable  iOS builds and Simulator require a macOS host with Xcode");
        bail!("iOS development requires macOS");
    }

    let mut ready = true;
    ready &= report_check("Xcode", check_xcode());
    ready &= report_check("xcrun simctl", check_simctl());

    let sim_target = simulator_target();
    ready &= report_check(
        "Rust simulator target",
        crate::toolchain::check_rust_target(sim_target).map(|()| sim_target),
    );
    report_check(
        "Rust device target (optional for simulator)",
        crate::toolchain::check_rust_target(DEVICE_TARGET).map(|()| DEVICE_TARGET),
    );

    match list_runtimes() {
        Ok(runtimes) if !runtimes.is_empty() => {
            let names = runtimes
                .iter()
                .map(|runtime| runtime.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            println!("  Ready  iOS Simulator runtimes ({names})");
        }
        Ok(_) => {
            println!(
                "  Unavailable  iOS Simulator runtime: none installed. Run `xcodebuild -downloadPlatform iOS` or install it in Xcode Settings > Components."
            );
            ready = false;
        }
        Err(error) => {
            println!("  Unavailable  iOS Simulator runtimes: {error:#}");
            ready = false;
        }
    }

    ensure!(ready, "some iOS development tools are unavailable");
    Ok(())
}

pub(crate) fn run_app(options: &Run, choice: Choice<'_>, metadata: &Metadata) -> Result<()> {
    ensure_macos_host()?;
    let sim_target = simulator_target();
    crate::toolchain::check_rust_target(sim_target)?;

    let config = resolve_app_config(choice.package, choice.target, options.bundle_id.as_deref())?;
    let binary = build_simulator_binary(options, choice, sim_target, &config.deployment_target)?;

    let kind = if choice.target.is_example() {
        "example"
    } else {
        "bin"
    };
    let bundle_dir = metadata
        .target_directory
        .as_std_path()
        .join("solor/ios")
        .join(choice.package.name.as_str())
        .join(kind)
        .join(&choice.target.name)
        .join(format!("{}.app", sanitize_filename(&config.app_name)));

    write_app_bundle(&bundle_dir, &binary, &config)?;

    let devices = list_simulators()?;
    let simulator = select_simulator(&devices, options.sim.as_deref())?;
    println!(
        "Launching {} ({}) on {} ({})",
        config.app_name, config.bundle_id, simulator.name, simulator.udid
    );

    if simulator.state != "Booted" {
        boot_simulator(&simulator.udid)?;
    }
    open_simulator_app();

    let install_status = Command::new("xcrun")
        .args(["simctl", "install", &simulator.udid])
        .arg(&bundle_dir)
        .status()
        .context("installing iOS app bundle into Simulator")?;
    ensure!(
        install_status.success(),
        "xcrun simctl install failed with {install_status}"
    );

    let mut launch = Command::new("xcrun");
    launch.args(["simctl", "launch"]);
    if options.log {
        launch.arg("--console-pty");
    }
    launch.args([&simulator.udid, &config.bundle_id]);
    let launch_status = launch
        .status()
        .context("launching iOS application in Simulator")?;
    ensure!(
        launch_status.success(),
        "xcrun simctl launch failed with {launch_status}"
    );
    Ok(())
}

fn ensure_macos_host() -> Result<()> {
    ensure!(
        cfg!(target_os = "macos"),
        "iOS Simulator commands require a macOS host with Xcode"
    );
    Ok(())
}

fn report_check(label: &str, result: Result<impl std::fmt::Display>) -> bool {
    match result {
        Ok(value) => {
            println!("  Ready  {label} ({value})");
            true
        }
        Err(error) => {
            println!("  Unavailable  {label}: {error:#}");
            false
        }
    }
}

fn check_xcode() -> Result<String> {
    let output = Command::new("xcodebuild")
        .arg("-version")
        .output()
        .context("running xcodebuild -version")?;
    ensure!(
        output.status.success(),
        "xcodebuild failed: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    let summary = String::from_utf8_lossy(&output.stdout)
        .lines()
        .take(2)
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(", ");
    ensure!(!summary.is_empty(), "xcodebuild produced no version output");
    Ok(summary)
}

fn check_simctl() -> Result<String> {
    let output = Command::new("xcrun")
        .args(["simctl", "help"])
        .output()
        .context("running xcrun simctl help")?;
    ensure!(
        output.status.success(),
        "xcrun simctl failed: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok("available".into())
}

fn list_runtimes() -> Result<Vec<IosRuntimeInfo>> {
    let output = Command::new("xcrun")
        .args(["simctl", "list", "runtimes", "--json"])
        .output()
        .context("listing iOS Simulator runtimes via xcrun simctl")?;
    ensure!(
        output.status.success(),
        "xcrun simctl list runtimes failed: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    parse_runtimes(&output.stdout)
}

fn list_simulators() -> Result<Vec<SimulatorDevice>> {
    let output = Command::new("xcrun")
        .args(["simctl", "list", "devices", "available", "--json"])
        .output()
        .context("listing iOS Simulators via xcrun simctl")?;
    ensure!(
        output.status.success(),
        "xcrun simctl list devices failed: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    parse_simulators(&output.stdout)
}

fn open_simulator_app() {
    if let Ok(output) = Command::new("xcode-select").arg("-p").output()
        && output.status.success()
    {
        let dev_dir = PathBuf::from(String::from_utf8_lossy(&output.stdout).trim());
        let candidates = [
            dev_dir.join("Applications/Simulator.app"),
            dev_dir.join("../Applications/DeviceHub.app"),
            dev_dir.join("../Applications/Simulator.app"),
        ];
        for app_path in candidates {
            if app_path.exists() {
                let _ = Command::new("open").arg(app_path).status();
                return;
            }
        }
    }
    let _ = Command::new("open")
        .args(["-a", "Simulator"])
        .stderr(Stdio::null())
        .status();
}

fn boot_simulator(udid: &str) -> Result<()> {
    let boot = Command::new("xcrun")
        .args(["simctl", "boot", udid])
        .output()
        .context("booting iOS Simulator")?;
    if !boot.status.success() {
        let stderr = String::from_utf8_lossy(&boot.stderr);
        if !stderr.contains("Unable to boot device in current state: Booted") {
            bail!("xcrun simctl boot failed: {}", stderr.trim());
        }
    }
    let status = Command::new("xcrun")
        .args(["simctl", "bootstatus", udid, "-b"])
        .status()
        .context("waiting for iOS Simulator boot")?;
    ensure!(
        status.success(),
        "xcrun simctl bootstatus failed with {status}"
    );
    Ok(())
}

fn build_simulator_binary(
    options: &Run,
    choice: Choice<'_>,
    sim_target: &str,
    deployment_target: &str,
) -> Result<PathBuf> {
    let mut cargo = options.build.cargo("build", choice.package);
    cargo
        .args(["--target", sim_target])
        .args(cargo_target_args(choice.target))
        .arg("--message-format=json-render-diagnostics")
        .env("IPHONEOS_DEPLOYMENT_TARGET", deployment_target)
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit());

    let mut child = cargo
        .spawn()
        .with_context(|| format!("building iOS simulator target {sim_target}"))?;
    let stdout = child
        .stdout
        .take()
        .context("capturing Cargo JSON artifact stream")?;

    let mut executable: Option<PathBuf> = None;
    for line in BufReader::new(stdout).lines() {
        let line = line.context("reading Cargo JSON message")?;
        if let Ok(message) = serde_json::from_str::<Value>(&line)
            && message.get("reason").and_then(Value::as_str) == Some("compiler-artifact")
            && message
                .pointer("/target/name")
                .and_then(Value::as_str)
                .is_some_and(|name| name == choice.target.name)
            && let Some(path) = message.get("executable").and_then(Value::as_str)
        {
            executable = Some(PathBuf::from(path));
        }
    }

    let status = child.wait().context("waiting for Cargo iOS build")?;
    ensure!(status.success(), "Cargo iOS build exited with {status}");
    executable.with_context(|| {
        format!(
            "Cargo did not emit an executable artifact for target `{}`",
            choice.target.name
        )
    })
}

pub(crate) fn parse_runtimes(json_bytes: &[u8]) -> Result<Vec<IosRuntimeInfo>> {
    let root: Value = serde_json::from_slice(json_bytes).context("parsing simctl runtimes JSON")?;
    let runtimes = root
        .get("runtimes")
        .and_then(Value::as_array)
        .context("simctl runtimes JSON missing `runtimes` array")?;
    let mut result = Vec::new();
    for entry in runtimes {
        let is_available = entry
            .get("isAvailable")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if !is_available {
            continue;
        }
        let identifier = entry
            .get("identifier")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let platform = entry
            .get("platform")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if platform != "iOS" && !identifier.contains("SimRuntime.iOS-") {
            continue;
        }
        let name = entry
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or(identifier)
            .to_owned();
        let version = entry
            .get("version")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        result.push(IosRuntimeInfo {
            name,
            identifier: identifier.to_owned(),
            version,
            is_available,
        });
    }
    Ok(result)
}

pub(crate) fn parse_simulators(json_bytes: &[u8]) -> Result<Vec<SimulatorDevice>> {
    let root: Value = serde_json::from_slice(json_bytes).context("parsing simctl devices JSON")?;
    let devices_map = root
        .get("devices")
        .and_then(Value::as_object)
        .context("simctl devices JSON missing `devices` object")?;

    let mut devices = Vec::new();
    for (runtime_key, entries) in devices_map {
        if !runtime_key.contains("SimRuntime.iOS-") {
            continue;
        }
        let runtime_label = format_runtime_label(runtime_key);
        let Some(entries) = entries.as_array() else {
            continue;
        };
        for entry in entries {
            let is_available = entry
                .get("isAvailable")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if !is_available {
                continue;
            }
            let Some(udid) = entry.get("udid").and_then(Value::as_str) else {
                continue;
            };
            let Some(name) = entry.get("name").and_then(Value::as_str) else {
                continue;
            };
            let state = entry
                .get("state")
                .and_then(Value::as_str)
                .unwrap_or("Shutdown")
                .to_owned();
            devices.push(SimulatorDevice {
                udid: udid.to_owned(),
                name: name.to_owned(),
                state,
                runtime: runtime_label.clone(),
                is_available,
            });
        }
    }
    devices.sort_by(|a, b| {
        (b.state == "Booted")
            .cmp(&(a.state == "Booted"))
            .then_with(|| b.runtime.cmp(&a.runtime))
            .then_with(|| a.name.cmp(&b.name))
    });
    Ok(devices)
}

pub(crate) fn select_simulator<'a>(
    devices: &'a [SimulatorDevice],
    requested: Option<&str>,
) -> Result<&'a SimulatorDevice> {
    ensure!(
        !devices.is_empty(),
        "no available iOS Simulators found. Install an iOS Simulator runtime with `xcodebuild -downloadPlatform iOS`."
    );
    if let Some(query) = requested {
        let trimmed = query.trim();
        if let Some(exact_udid) = devices
            .iter()
            .find(|device| device.udid.eq_ignore_ascii_case(trimmed))
        {
            return Ok(exact_udid);
        }
        let lower = trimmed.to_ascii_lowercase();
        if let Some(exact_name) = devices
            .iter()
            .find(|device| device.name.to_ascii_lowercase() == lower)
        {
            return Ok(exact_name);
        }
        let partial: Vec<_> = devices
            .iter()
            .filter(|device| device.name.to_ascii_lowercase().contains(&lower))
            .collect();
        match partial.as_slice() {
            [single] => return Ok(*single),
            [] => {
                let available = devices
                    .iter()
                    .map(|device| format!("{} ({})", device.name, device.udid))
                    .collect::<Vec<_>>()
                    .join(", ");
                bail!("no iOS Simulator matched `{query}`. Available: {available}");
            }
            many => {
                let matches = many
                    .iter()
                    .map(|device| format!("{} ({})", device.name, device.udid))
                    .collect::<Vec<_>>()
                    .join(", ");
                bail!("multiple iOS Simulators matched `{query}`: {matches}");
            }
        }
    }

    if let Some(booted) = devices.iter().find(|device| device.state == "Booted") {
        return Ok(booted);
    }
    if let Some(iphone) = devices
        .iter()
        .find(|device| device.name.starts_with("iPhone"))
    {
        return Ok(iphone);
    }
    Ok(&devices[0])
}

pub(crate) fn resolve_app_config(
    package: &Package,
    target: &Target,
    bundle_id_override: Option<&str>,
) -> Result<IosAppConfig> {
    resolve_app_config_from_metadata(
        &package.metadata,
        package.name.as_str(),
        &target.name,
        &package.version.to_string(),
        bundle_id_override,
    )
}

pub(crate) fn resolve_app_config_from_metadata(
    metadata: &Value,
    package_name: &str,
    target_name: &str,
    version: &str,
    bundle_id_override: Option<&str>,
) -> Result<IosAppConfig> {
    let ios_table = metadata.pointer("/solor/ios");
    let configured_bundle_id = ios_table
        .and_then(|table| table.get("bundle-id"))
        .map(|value| {
            value
                .as_str()
                .context("bundle-id under [package.metadata.solor.ios] must be a string")
        })
        .transpose()?;

    let bundle_id = match bundle_id_override.or(configured_bundle_id) {
        Some(id) => {
            validate_bundle_id(id)?;
            id.to_owned()
        }
        None => default_bundle_id(package_name, target_name),
    };

    let app_name = ios_table
        .and_then(|table| table.get("app-name"))
        .map(|value| {
            let s = value
                .as_str()
                .context("app-name under [package.metadata.solor.ios] must be a string")?;
            ensure!(!s.trim().is_empty(), "iOS app-name must not be empty");
            Ok::<_, anyhow::Error>(s.to_owned())
        })
        .transpose()?
        .unwrap_or_else(|| target_name.to_owned());

    let deployment_target = ios_table
        .and_then(|table| table.get("deployment-target"))
        .map(|value| {
            let s = value
                .as_str()
                .context("deployment-target under [package.metadata.solor.ios] must be a string")?;
            ensure!(
                !s.trim().is_empty() && s.chars().all(|c| c.is_ascii_digit() || c == '.'),
                "iOS deployment-target must look like e.g. `16.0`"
            );
            Ok::<_, anyhow::Error>(s.to_owned())
        })
        .transpose()?
        .unwrap_or_else(|| DEFAULT_DEPLOYMENT_TARGET.to_owned());

    let device_families = match ios_table.and_then(|table| table.get("device-family")) {
        Some(value) => parse_device_families(value)?,
        None => vec![1, 2],
    };

    let orientations = match ios_table.and_then(|table| table.get("orientations")) {
        Some(value) => parse_orientations(value)?,
        None => DEFAULT_ORIENTATIONS
            .iter()
            .map(|entry| (*entry).to_owned())
            .collect(),
    };

    let background_modes = match ios_table.and_then(|table| table.get("background-modes")) {
        Some(value) => parse_background_modes(value)?,
        None => Vec::new(),
    };

    let url_schemes = match ios_table.and_then(|table| table.get("url-schemes")) {
        Some(value) => parse_url_schemes(value)?,
        None => Vec::new(),
    };

    Ok(IosAppConfig {
        bundle_id,
        app_name,
        executable: target_name.to_owned(),
        version: version.to_owned(),
        deployment_target,
        device_families,
        orientations,
        background_modes,
        url_schemes,
    })
}

fn parse_device_families(value: &Value) -> Result<Vec<u8>> {
    let items = value
        .as_array()
        .context("device-family under [package.metadata.solor.ios] must be an array")?;
    ensure!(!items.is_empty(), "iOS device-family must not be empty");
    let mut families = Vec::new();
    for item in items {
        let code = if let Some(number) = item.as_u64() {
            match number {
                1 | 2 => number as u8,
                _ => bail!("iOS device-family supports 1 (iPhone) and 2 (iPad)"),
            }
        } else if let Some(label) = item.as_str() {
            match label.to_ascii_lowercase().as_str() {
                "iphone" => 1,
                "ipad" => 2,
                other => bail!("unsupported iOS device-family `{other}`; expected iphone or ipad"),
            }
        } else {
            bail!("iOS device-family entries must be `iphone`, `ipad`, 1, or 2");
        };
        if !families.contains(&code) {
            families.push(code);
        }
    }
    Ok(families)
}

fn parse_orientations(value: &Value) -> Result<Vec<String>> {
    let items = value
        .as_array()
        .context("orientations under [package.metadata.solor.ios] must be an array")?;
    ensure!(!items.is_empty(), "iOS orientations must not be empty");
    let mut result = Vec::with_capacity(items.len());
    for item in items {
        let name = item
            .as_str()
            .context("iOS orientations entries must be strings")?;
        ensure!(
            name.starts_with("UIInterfaceOrientation"),
            "iOS orientation `{name}` must be a UIInterfaceOrientation* constant"
        );
        result.push(name.to_owned());
    }
    Ok(result)
}

fn parse_background_modes(value: &Value) -> Result<Vec<String>> {
    let items = value
        .as_array()
        .context("background-modes under [package.metadata.solor.ios] must be an array")?;
    let mut result = Vec::with_capacity(items.len());
    for item in items {
        let mode = item
            .as_str()
            .context("iOS background-modes entries must be strings")?;
        ensure!(
            !mode.is_empty()
                && mode
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'),
            "invalid iOS UIBackgroundModes value `{mode}`; expected lowercase ASCII tokens such as `audio` or `remote-notification`"
        );
        if !result.iter().any(|existing| existing == mode) {
            result.push(mode.to_owned());
        }
    }
    Ok(result)
}

fn parse_url_schemes(value: &Value) -> Result<Vec<String>> {
    let items = value
        .as_array()
        .context("url-schemes under [package.metadata.solor.ios] must be an array")?;
    let mut result = Vec::with_capacity(items.len());
    for item in items {
        let scheme = item
            .as_str()
            .context("iOS url-schemes entries must be strings")?;
        let mut chars = scheme.chars();
        let valid = chars
            .next()
            .is_some_and(|first| first.is_ascii_alphabetic())
            && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
        ensure!(
            valid,
            "invalid iOS URL scheme `{scheme}`; expected RFC 3986 scheme such as `myapp`"
        );
        let lower = scheme.to_ascii_lowercase();
        if !result.contains(&lower) {
            result.push(lower);
        }
    }
    Ok(result)
}

fn validate_bundle_id(id: &str) -> Result<()> {
    ensure!(
        !id.is_empty()
            && id.contains('.')
            && id.split('.').all(|segment| {
                !segment.is_empty()
                    && segment
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '-')
            }),
        "invalid iOS bundle-id `{id}`; expected reverse-DNS identifier using ASCII letters, digits, hyphens, and dots"
    );
    Ok(())
}

fn default_bundle_id(package_name: &str, target_name: &str) -> String {
    let pkg = sanitize_bundle_segment(package_name);
    let tgt = sanitize_bundle_segment(target_name);
    if pkg == tgt {
        format!("dev.solor.{pkg}")
    } else {
        format!("dev.solor.{pkg}.{tgt}")
    }
}

fn sanitize_bundle_segment(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' {
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push('-');
        }
    }
    let trimmed = out.trim_matches('-');
    if trimmed.is_empty() {
        "app".to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn sanitize_filename(raw: &str) -> String {
    let sanitized: String = raw
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '\0' => '-',
            other => other,
        })
        .collect();
    if sanitized.trim().is_empty() {
        "SolorApp".to_owned()
    } else {
        sanitized
    }
}

fn format_runtime_label(runtime_key: &str) -> String {
    let suffix = runtime_key
        .rsplit("SimRuntime.")
        .next()
        .unwrap_or(runtime_key);
    let mut parts = suffix.split('-');
    let Some(os) = parts.next() else {
        return runtime_key.to_owned();
    };
    let rest: Vec<&str> = parts.collect();
    if rest.is_empty() {
        os.to_owned()
    } else {
        format!("{os} {}", rest.join("."))
    }
}

fn xml_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            other => out.push(other),
        }
    }
    out
}

pub(crate) fn render_info_plist(config: &IosAppConfig) -> String {
    let mut plist = String::new();
    let _ = writeln!(plist, r#"<?xml version="1.0" encoding="UTF-8"?>"#);
    let _ = writeln!(
        plist,
        r#"<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">"#
    );
    let _ = writeln!(plist, r#"<plist version="1.0">"#);
    let _ = writeln!(plist, "<dict>");
    let _ = writeln!(plist, "  <key>CFBundleDevelopmentRegion</key>");
    let _ = writeln!(plist, "  <string>en</string>");
    let _ = writeln!(plist, "  <key>CFBundleDisplayName</key>");
    let _ = writeln!(plist, "  <string>{}</string>", xml_escape(&config.app_name));
    let _ = writeln!(plist, "  <key>CFBundleExecutable</key>");
    let _ = writeln!(
        plist,
        "  <string>{}</string>",
        xml_escape(&config.executable)
    );
    let _ = writeln!(plist, "  <key>CFBundleIdentifier</key>");
    let _ = writeln!(
        plist,
        "  <string>{}</string>",
        xml_escape(&config.bundle_id)
    );
    let _ = writeln!(plist, "  <key>CFBundleInfoDictionaryVersion</key>");
    let _ = writeln!(plist, "  <string>6.0</string>");
    let _ = writeln!(plist, "  <key>CFBundleName</key>");
    let _ = writeln!(plist, "  <string>{}</string>", xml_escape(&config.app_name));
    let _ = writeln!(plist, "  <key>CFBundlePackageType</key>");
    let _ = writeln!(plist, "  <string>APPL</string>");
    let _ = writeln!(plist, "  <key>CFBundleShortVersionString</key>");
    let _ = writeln!(plist, "  <string>{}</string>", xml_escape(&config.version));
    let _ = writeln!(plist, "  <key>CFBundleVersion</key>");
    let _ = writeln!(plist, "  <string>1</string>");
    let _ = writeln!(plist, "  <key>LSRequiresIPhoneOS</key>");
    let _ = writeln!(plist, "  <true/>");
    let _ = writeln!(plist, "  <key>MinimumOSVersion</key>");
    let _ = writeln!(
        plist,
        "  <string>{}</string>",
        xml_escape(&config.deployment_target)
    );
    let _ = writeln!(plist, "  <key>UIDeviceFamily</key>");
    let _ = writeln!(plist, "  <array>");
    for family in &config.device_families {
        let _ = writeln!(plist, "    <integer>{family}</integer>");
    }
    let _ = writeln!(plist, "  </array>");
    let _ = writeln!(plist, "  <key>UILaunchScreen</key>");
    let _ = writeln!(plist, "  <dict/>");
    for key in [
        "UISupportedInterfaceOrientations",
        "UISupportedInterfaceOrientations~ipad",
    ] {
        let _ = writeln!(plist, "  <key>{key}</key>");
        let _ = writeln!(plist, "  <array>");
        for orientation in &config.orientations {
            let _ = writeln!(plist, "    <string>{}</string>", xml_escape(orientation));
        }
        let _ = writeln!(plist, "  </array>");
    }
    if !config.background_modes.is_empty() {
        let _ = writeln!(plist, "  <key>UIBackgroundModes</key>");
        let _ = writeln!(plist, "  <array>");
        for mode in &config.background_modes {
            let _ = writeln!(plist, "    <string>{}</string>", xml_escape(mode));
        }
        let _ = writeln!(plist, "  </array>");
    }
    if !config.url_schemes.is_empty() {
        let _ = writeln!(plist, "  <key>CFBundleURLTypes</key>");
        let _ = writeln!(plist, "  <array>");
        let _ = writeln!(plist, "    <dict>");
        let _ = writeln!(plist, "      <key>CFBundleTypeRole</key>");
        let _ = writeln!(plist, "      <string>Editor</string>");
        let _ = writeln!(plist, "      <key>CFBundleURLName</key>");
        let _ = writeln!(
            plist,
            "      <string>{}</string>",
            xml_escape(&config.bundle_id)
        );
        let _ = writeln!(plist, "      <key>CFBundleURLSchemes</key>");
        let _ = writeln!(plist, "      <array>");
        for scheme in &config.url_schemes {
            let _ = writeln!(plist, "        <string>{}</string>", xml_escape(scheme));
        }
        let _ = writeln!(plist, "      </array>");
        let _ = writeln!(plist, "    </dict>");
        let _ = writeln!(plist, "  </array>");
    }
    let _ = writeln!(plist, "  <key>UIApplicationSceneManifest</key>");
    let _ = writeln!(plist, "  <dict>");
    let _ = writeln!(plist, "    <key>UIApplicationSupportsMultipleScenes</key>");
    let _ = writeln!(plist, "    <false/>");
    let _ = writeln!(plist, "    <key>UISceneConfigurations</key>");
    let _ = writeln!(plist, "    <dict>");
    let _ = writeln!(
        plist,
        "      <key>UIWindowSceneSessionRoleApplication</key>"
    );
    let _ = writeln!(plist, "      <array>");
    let _ = writeln!(plist, "        <dict>");
    let _ = writeln!(plist, "          <key>UISceneConfigurationName</key>");
    let _ = writeln!(
        plist,
        "          <string>{DEFAULT_SCENE_CONFIG_NAME}</string>"
    );
    let _ = writeln!(plist, "          <key>UISceneDelegateClassName</key>");
    let _ = writeln!(
        plist,
        "          <string>{DEFAULT_SCENE_DELEGATE_CLASS}</string>"
    );
    let _ = writeln!(plist, "        </dict>");
    let _ = writeln!(plist, "      </array>");
    let _ = writeln!(plist, "    </dict>");
    let _ = writeln!(plist, "  </dict>");
    let _ = writeln!(plist, "</dict>");
    let _ = writeln!(plist, "</plist>");
    plist
}

pub(crate) fn write_app_bundle(
    bundle_dir: &Path,
    executable_src: &Path,
    config: &IosAppConfig,
) -> Result<()> {
    fs::create_dir_all(bundle_dir)
        .with_context(|| format!("creating iOS app bundle directory {}", bundle_dir.display()))?;
    let plist_path = bundle_dir.join("Info.plist");
    fs::write(&plist_path, render_info_plist(config))
        .with_context(|| format!("writing {}", plist_path.display()))?;
    let pkginfo_path = bundle_dir.join("PkgInfo");
    fs::write(&pkginfo_path, b"APPL????")
        .with_context(|| format!("writing {}", pkginfo_path.display()))?;
    let executable_dst = bundle_dir.join(&config.executable);
    fs::copy(executable_src, &executable_dst).with_context(|| {
        format!(
            "copying iOS executable from {} to {}",
            executable_src.display(),
            executable_dst.display()
        )
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = fs::metadata(&executable_dst)?.permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&executable_dst, perms)?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "../tests/unit/ios.rs"]
mod tests;
