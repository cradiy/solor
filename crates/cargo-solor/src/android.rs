mod app_config;
mod app_project;
mod build;
mod logs;
mod manifest;
mod signing;
mod toolchain;
mod tools;

pub(crate) use build::{Abi, Format};
pub(crate) use signing::{KEY_PASSWORD, STORE_PASSWORD};
pub(crate) use toolchain::SdkVersion;

use crate::AndroidAppOptions;
use anyhow::{Context, Result, bail, ensure};
use solor_base::Instant;
use std::{
    io::{self, BufRead, IsTerminal, Write},
    path::Path,
    process::{Child, Command, Stdio},
    thread,
    time::Duration,
};
use usage_rs::Subcommands;

use tools::{Avd, Backend, Tools, emulator_serial, output, probe_deadline};
const BOOT_TIMEOUT: Duration = Duration::from_secs(180);

#[derive(Subcommands)]
pub(crate) enum Action {
    /// List attached devices and configured Android Virtual Devices.
    Devices,
    /// Start or reuse an Android Virtual Device and wait for Android to boot.
    Start(Start),
}

#[derive(usage_rs::Args)]
#[usage(unknown_flags = "error", args_override_self = false)]
pub(crate) struct Start {
    #[usage(value_name = "AVD")]
    avd: Option<String>,
    /// Start the emulator without a graphical window.
    #[usage(long)]
    headless: bool,
}

pub(crate) fn run(action: Action) -> Result<()> {
    let tools = Tools::discover();
    let adb = tools.adb()?;
    match action {
        Action::Devices => {
            let devices = attached(adb, probe_deadline())?;
            println!("Connected Android devices");
            for device in &devices {
                let abi = if device.state == "device" {
                    device.abis(adb, probe_deadline()).unwrap_or_default()
                } else {
                    String::new()
                };
                let model = device.model.as_deref().unwrap_or("unknown model");
                let abi = if abi.is_empty() { "unknown ABI" } else { &abi };
                println!(
                    "  {} | {model} | {abi} | {}",
                    device.serial,
                    device.status()
                );
            }
            if devices.is_empty() {
                println!("  None");
            }
            println!("Android Virtual Devices");
            match tools.inventory() {
                Ok((_, avds)) => {
                    if avds.is_empty() {
                        println!("  None configured");
                    }
                    for avd in avds {
                        let serial = attached_serial(adb, &devices, &avd, probe_deadline());
                        let status = serial.as_deref().unwrap_or("stopped");
                        println!("  {} | {status}", avd.id);
                    }
                }
                Err(error) => println!("  Unavailable: {error:#}"),
            }
            Ok(())
        }
        Action::Start(Start { avd, headless }) => {
            let (id, serial, abis) = start(&tools, adb, avd.as_deref(), headless)?;
            println!("{id} | {serial} | {abis}");
            Ok(())
        }
    }
}

pub(crate) fn doctor(abis: &[Abi]) -> Result<()> {
    let default = [Abi::default_for_host()];
    let abis = if abis.is_empty() { &default } else { abis };
    let tools = Tools::discover();
    println!("Android (Solor-managed build)");
    let mut ready = true;
    match tools.sdk() {
        Ok(sdk) => {
            println!("  Ready  Android SDK ({})", sdk.display());
            ready &= report_check(
                "Compile SDK",
                toolchain::compile_sdk(sdk, build::DEFAULT_TARGET_SDK, None),
            );
            let abi_names = abis.iter().map(|abi| abi.name()).collect::<Vec<_>>();
            ready &= report_check(
                &format!(
                    "NDK for {} at API {}",
                    abi_names.join(", "),
                    build::DEFAULT_MIN_SDK
                ),
                toolchain::ndk(sdk, abis, build::DEFAULT_MIN_SDK)
                    .map(|(ndk, _)| ndk.display().to_string()),
            );
        }
        Err(error) => {
            println!("  Unavailable  Android SDK: {error:#}");
            ready = false;
        }
    }
    match toolchain::jdk() {
        Ok(java) => {
            println!("  Ready  JDK ({})", java.display());
            ready &= report_check(
                "Gradle",
                toolchain::gradle(&java).map(|path| path.display().to_string()),
            );
        }
        Err(error) => {
            println!("  Unavailable  JDK: {error:#}");
            ready = false;
        }
    }
    for abi in abis {
        ready &= report_check(
            "Rust target",
            crate::toolchain::check_rust_target(abi.target()).map(|()| abi.target()),
        );
    }
    println!("Android device tools (optional for builds)");
    report_check(
        "adb",
        tools.adb().and_then(|adb| {
            output(Command::new(adb).arg("version"), probe_deadline())
                .map(|_| adb.display().to_string())
        }),
    );
    match tools.inventory() {
        Ok((backend, avds)) => {
            println!(
                "  Ready  {} ({})",
                backend.label(),
                backend.binary().display()
            );
            if avds.is_empty() {
                println!("  No AVDs configured. Create one in Android Studio's Device Manager.");
            } else {
                println!(
                    "  AVDs  {}",
                    avds.iter()
                        .map(|avd| avd.id.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                );
            }
        }
        Err(error) => println!("  Unavailable  {error:#}"),
    }
    ensure!(ready, "some Android build requirements are unavailable");
    Ok(())
}

fn report_check(label: &str, result: Result<impl std::fmt::Display>) -> bool {
    match result {
        Ok(value) => {
            println!("  Ready  {label} {value}");
            true
        }
        Err(error) => {
            println!("  Unavailable  {label}: {error:#}");
            false
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Device {
    serial: String,
    state: String,
    model: Option<String>,
    usb: bool,
}

impl Device {
    fn is_emulator(&self) -> bool {
        emulator_serial(&self.serial)
    }

    fn transport_label(&self) -> &'static str {
        if self.is_emulator() {
            "emulator"
        } else if self.usb {
            "USB"
        } else {
            "network"
        }
    }

    fn sort_key(&self) -> (u8, &str) {
        let rank = if self.is_emulator() {
            2
        } else if self.usb {
            0
        } else {
            1
        };
        (rank, self.serial.as_str())
    }

    fn summary(&self) -> String {
        let model = self.model.as_deref().unwrap_or("unknown model");
        format!("{} ({model}, {})", self.serial, self.transport_label())
    }

    fn status(&self) -> &str {
        match self.state.as_str() {
            "device" => "connected",
            "unauthorized" => "unauthorized (allow debugging on the device)",
            "offline" => "offline",
            "no permissions" => "no permissions (check USB access)",
            other => other,
        }
    }

    fn abis(&self, adb: &Path, deadline: Instant) -> Result<String> {
        let abis = getprop(adb, &self.serial, "ro.product.cpu.abilist", deadline)?;
        if abis.is_empty() {
            getprop(adb, &self.serial, "ro.product.cpu.abi", deadline)
        } else {
            Ok(abis)
        }
    }
}

fn attached(adb: &Path, deadline: Instant) -> Result<Vec<Device>> {
    let devices = output(Command::new(adb).args(["devices", "-l"]), deadline)?;
    parse_attached(&devices)
}

fn parse_attached(devices: &str) -> Result<Vec<Device>> {
    let (_, rows) = devices
        .split_once("List of devices attached")
        .context("unrecognized output from adb devices -l")?;
    Ok(rows
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let serial = fields.next()?;
            let state = fields.next()?;
            let state = if state == "no" && fields.next() == Some("permissions") {
                "no permissions"
            } else {
                state
            };
            let mut model = None;
            let mut usb = false;
            for field in fields {
                if let Some(value) = field.strip_prefix("model:") {
                    model = Some(value.replace('_', " "));
                } else if field.starts_with("usb:") {
                    usb = true;
                }
            }
            Some(Device {
                serial: serial.into(),
                state: state.into(),
                model,
                usb,
            })
        })
        .collect())
}

fn deduplicate_ready_devices<'a>(
    adb: &Path,
    ready: Vec<&'a Device>,
    deadline: Instant,
) -> Vec<&'a Device> {
    deduplicate_devices_with(ready, |serial| {
        getprop(adb, serial, "ro.serialno", deadline)
            .ok()
            .filter(|value| !value.is_empty())
    })
}

fn deduplicate_devices_with(
    mut ready: Vec<&Device>,
    mut hardware_serial: impl FnMut(&str) -> Option<String>,
) -> Vec<&Device> {
    ready.sort_by_key(|device| device.sort_key());
    if ready.len() <= 1 {
        return ready;
    }
    let mut seen_hardware = std::collections::HashSet::new();
    let mut usb_serials = std::collections::HashSet::new();
    let mut unique = Vec::with_capacity(ready.len());
    for device in ready {
        if !device.is_emulator() {
            // Collapse wireless mDNS/TCP transports for a physical device already connected via USB.
            if !device.usb
                && let Some(rest) = device.serial.strip_prefix("adb-")
                && usb_serials
                    .iter()
                    .any(|usb: &String| rest.starts_with(usb) && rest[usb.len()..].starts_with('-'))
            {
                continue;
            }
            if let Some(hw) = hardware_serial(&device.serial)
                && !seen_hardware.insert(hw)
            {
                continue;
            }
            if device.usb {
                usb_serials.insert(device.serial.clone());
            }
        }
        unique.push(device);
    }
    unique
}

fn choose_device<'a>(devices: &[&'a Device]) -> Result<&'a Device> {
    if let [device] = devices {
        return Ok(device);
    }
    let summary = devices
        .iter()
        .map(|device| device.summary())
        .collect::<Vec<_>>()
        .join(", ");
    ensure!(
        io::stdin().is_terminal(),
        "multiple Android devices are connected ({summary}); pass --device SERIAL or --avd NAME"
    );
    let mut stdin = io::stdin().lock();
    let mut stderr = io::stderr().lock();
    choose_device_from(devices, &mut stdin, &mut stderr)
}

fn choose_device_from<'a>(
    devices: &[&'a Device],
    input: &mut impl BufRead,
    output: &mut impl Write,
) -> Result<&'a Device> {
    writeln!(output, "Select an Android device")?;
    for (index, device) in devices.iter().enumerate() {
        writeln!(output, "  {}. {}", index + 1, device.summary())?;
    }
    loop {
        write!(output, "Device [1-{}, default 1]: ", devices.len())?;
        output.flush()?;
        let mut line = String::new();
        ensure!(
            input.read_line(&mut line)? != 0,
            "Android device selection cancelled"
        );
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return Ok(devices[0]);
        }
        if let Some(device) = trimmed
            .parse::<usize>()
            .ok()
            .and_then(|number| number.checked_sub(1))
            .and_then(|index| devices.get(index))
        {
            return Ok(device);
        }
        writeln!(output, "Enter a number from the list.")?;
    }
}

fn getprop(adb: &Path, serial: &str, property: &str, deadline: Instant) -> Result<String> {
    output(
        Command::new(adb).args(["-s", serial, "shell", "getprop", property]),
        deadline,
    )
}

fn start(
    tools: &Tools,
    adb: &Path,
    requested: Option<&str>,
    headless: bool,
) -> Result<(String, String, String)> {
    let (backend, avds) = tools.inventory()?;
    let avd = choose_avd(&avds, requested)?;
    let devices = attached(adb, probe_deadline())?;
    let mut serial = attached_serial(adb, &devices, avd, probe_deadline());
    let mut launcher = None;
    let deadline = Instant::now() + BOOT_TIMEOUT;
    if let Some(serial) = &serial {
        eprintln!("Reusing {} ({serial})", avd.id);
    } else {
        eprintln!("Starting {}", avd.id);
        let mut command = backend.command();
        launcher = match backend {
            Backend::Cli { .. } => {
                command.arg("start");
                if headless {
                    command.arg("--headless");
                }
                let result = output(command.arg(&avd.id), deadline);
                if let Err(error) = result {
                    // Another invocation may have started this AVD while we were launching it.
                    serial = find_serial(
                        backend,
                        adb,
                        &attached(adb, probe_deadline())?,
                        &avd.id,
                        probe_deadline(),
                    );
                    if serial.is_none() {
                        return Err(
                            error.context(format!("starting Android virtual device {}", avd.id))
                        );
                    }
                }
                None
            }
            Backend::Emulator(_) => Some(launch_emulator(command, &avd.id, headless)?),
        };
    }

    loop {
        ensure!(
            Instant::now() < deadline,
            "timed out waiting for {} to finish booting",
            avd.id
        );
        let probe = probe_deadline().min(deadline);
        let devices = attached(adb, probe)?;
        if !devices
            .iter()
            .any(|device| Some(&device.serial) == serial.as_ref())
        {
            serial = find_serial(backend, adb, &devices, &avd.id, probe);
        }
        if let Some(device) = devices
            .iter()
            .find(|device| Some(&device.serial) == serial.as_ref())
        {
            match device.state.as_str() {
                "unauthorized" | "no permissions" => {
                    bail!("{}: {}", device.serial, device.status())
                }
                "device"
                    if getprop(adb, &device.serial, "sys.boot_completed", probe)
                        .is_ok_and(|boot| boot == "1") =>
                {
                    if avd_name(adb, &device.serial, probe).is_some_and(|name| name != avd.id) {
                        serial = find_serial(backend, adb, &devices, &avd.id, probe);
                        continue;
                    }
                    let abis = device
                        .abis(adb, probe)
                        .context("reading the emulator ABI")?;
                    ensure!(
                        !abis.is_empty(),
                        "emulator {} reported no Android ABI",
                        device.serial
                    );
                    return Ok((avd.id.clone(), device.serial.clone(), abis));
                }
                _ => {}
            }
        }
        if let Some(child) = &mut launcher
            && let Some(status) = child.try_wait().context("checking emulator process")?
        {
            ensure!(
                serial.is_some(),
                "emulator exited with {status} before {} connected",
                avd.id
            );
            launcher = None;
        }
        thread::sleep(Duration::from_millis(250));
    }
}

fn find_serial(
    backend: Backend<'_>,
    adb: &Path,
    devices: &[Device],
    id: &str,
    deadline: Instant,
) -> Option<String> {
    if let Some(serial) = avd_serial(adb, devices, id, deadline) {
        return Some(serial);
    }
    if matches!(backend, Backend::Cli { .. })
        && let Ok(avds) = backend.list(deadline)
        && let Some(avd) = avds.into_iter().find(|avd| avd.id == id)
        && avd.serial.is_some()
    {
        return avd.serial;
    }
    None
}

fn choose_avd<'a>(avds: &'a [Avd], requested: Option<&str>) -> Result<&'a Avd> {
    ensure!(
        !avds.is_empty(),
        "no Android virtual devices configured; create one in Android Studio's Device Manager"
    );
    if let Some(id) = requested {
        return avds.iter().find(|avd| avd.id == id).with_context(|| {
            format!("unknown AVD {id:?}; use `solor android devices` to list configured AVDs")
        });
    }
    if let [avd] = avds {
        return Ok(avd);
    }
    ensure!(
        io::stdin().is_terminal(),
        "multiple AVDs configured; pass the AVD name (see `solor android devices`)"
    );
    eprintln!("Select an Android Virtual Device");
    for (index, avd) in avds.iter().enumerate() {
        eprintln!("  {}. {}", index + 1, avd.id);
    }
    loop {
        eprint!("AVD [1-{}]: ", avds.len());
        io::stderr().flush()?;
        let mut input = String::new();
        ensure!(
            io::stdin().read_line(&mut input)? != 0,
            "AVD selection cancelled"
        );
        if let Some(avd) = input
            .trim()
            .parse::<usize>()
            .ok()
            .and_then(|number| number.checked_sub(1))
            .and_then(|index| avds.get(index))
        {
            return Ok(avd);
        }
        eprintln!("Enter a number from the list.");
    }
}

fn launch_emulator(mut command: Command, id: &str, headless: bool) -> Result<Child> {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    command.args(["-avd", id]);
    if headless {
        command.arg("-no-window");
    }
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn()
        .with_context(|| format!("starting Android virtual device {id}"))
}

fn attached_serial(adb: &Path, devices: &[Device], avd: &Avd, deadline: Instant) -> Option<String> {
    avd.serial
        .clone()
        .or_else(|| avd_serial(adb, devices, &avd.id, deadline))
}

fn avd_serial(adb: &Path, devices: &[Device], id: &str, deadline: Instant) -> Option<String> {
    devices
        .iter()
        .filter(|device| emulator_serial(&device.serial))
        .find(|device| avd_name(adb, &device.serial, deadline).as_deref() == Some(id))
        .map(|device| device.serial.clone())
}

fn avd_name(adb: &Path, serial: &str, deadline: Instant) -> Option<String> {
    let result = output(
        Command::new(adb).args(["-s", serial, "emu", "avd", "name"]),
        deadline,
    )
    .ok()?;
    let (name, ack) = result.trim().split_once('\n')?;
    (ack.trim() == "OK" && !name.trim().is_empty()).then(|| name.trim().to_owned())
}

fn validate_app<'a>(
    options: &'a AndroidAppOptions,
    config: &'a app_config::AppConfig,
) -> Result<Option<&'a str>> {
    if config.gradle.is_some() {
        ensure!(
            options.application_id.is_none()
                && options.app_name.is_none()
                && options.version_code.is_none()
                && options.target_sdk.is_none()
                && options.compile_sdk.is_none(),
            "set application ID, label, version, target SDK and compile SDK in the app-owned Gradle project"
        );
        return Ok(None);
    }
    let configured_id = config.application_id.as_deref().context(
        "set application-id under [package.metadata.solor] in the selected package's Cargo.toml",
    )?;
    let application_id = options.application_id.as_deref().unwrap_or(configured_id);
    app_config::validate_application_id(application_id)?;
    let (min_sdk, target_sdk) = build::sdk_levels(options);
    ensure!(
        min_sdk <= target_sdk,
        "min SDK {min_sdk} exceeds target SDK {target_sdk}"
    );
    ensure!(
        options
            .app_name
            .as_ref()
            .is_none_or(|name| !name.trim().is_empty()),
        "Android app name cannot be empty"
    );
    Ok(Some(application_id))
}

pub(crate) fn export_app(
    options: &crate::AndroidBuild,
    choice: crate::Choice<'_>,
    metadata: &cargo_metadata::Metadata,
) -> Result<()> {
    let app_config = app_config::AppConfig::read(choice.package)?;
    let application_id = validate_app(&options.app, &app_config)?;
    ensure!(
        app_config.gradle.is_none() || options.keystore.is_none(),
        "configure signing in the app-owned Gradle project"
    );
    let tools = Tools::discover();
    let mut abis = options.abi.clone();
    if abis.is_empty() {
        if options.options.release {
            abis.extend([Abi::Arm64, Abi::X86_64]);
        } else {
            abis.push(Abi::default_for_host());
        }
    }
    abis.sort_unstable();
    abis.dedup();
    let signing = options
        .keystore
        .as_deref()
        .zip(options.key_alias.as_deref())
        .map(|(keystore, alias)| signing::Signing::read(keystore, alias))
        .transpose()?;
    let packaging = build::Packaging {
        abis: &abis,
        format: options.format,
        app: &options.app,
        application_id,
        signing: signing.as_ref(),
    };
    let artifact = build::build(
        &tools,
        &options.options,
        choice,
        packaging,
        metadata,
        &app_config,
    )?;
    let output = if let Some(dir) = &options.out_dir {
        std::fs::create_dir_all(dir)?;
        let file = dir.join(&artifact.file_name);
        let mut staged = tempfile::NamedTempFile::new_in(dir)?;
        io::copy(&mut std::fs::File::open(&artifact.path)?, &mut staged)?;
        staged.persist(&file)?;
        file
    } else {
        artifact.path.clone()
    };
    let unsigned = if artifact.unsigned { "unsigned " } else { "" };
    println!(
        "Android {unsigned}{} built at {}",
        options.format.extension().to_ascii_uppercase(),
        output.display()
    );
    Ok(())
}

pub(crate) fn run_app(
    options: &crate::Run,
    choice: crate::Choice<'_>,
    metadata: &cargo_metadata::Metadata,
) -> Result<()> {
    let app_config = app_config::AppConfig::read(choice.package)?;
    anyhow::ensure!(
        app_config.gradle.is_some() || !options.build.release,
        "Solor-managed Android run uses debug APKs; omit --release"
    );
    let application_id = validate_app(&options.android, &app_config)?;
    let tools = Tools::discover();
    let adb = tools.adb()?;
    let devices = attached(adb, probe_deadline())?;
    let (serial, abis) = if let Some(serial) = &options.device {
        let device = devices
            .iter()
            .find(|device| &device.serial == serial)
            .with_context(|| format!("Android device {serial} is not connected"))?;
        ensure!(device.state == "device", "{serial}: {}", device.status());
        (serial.clone(), device.abis(adb, probe_deadline())?)
    } else if options.avd.is_some() || options.headless {
        let (_, serial, abis) = start(&tools, adb, options.avd.as_deref(), options.headless)?;
        (serial, abis)
    } else {
        let ready: Vec<_> = devices
            .iter()
            .filter(|device| device.state == "device")
            .collect();
        let ready = deduplicate_ready_devices(adb, ready, probe_deadline());
        match ready.as_slice() {
            [] => {
                let (_, serial, abis) = start(&tools, adb, None, false)?;
                (serial, abis)
            }
            devices => {
                let device = choose_device(devices)?;
                (device.serial.clone(), device.abis(adb, probe_deadline())?)
            }
        }
    };
    let abi = Abi::from_device(&abis)?;
    eprintln!("Using Android device {serial}");
    let packaging = build::Packaging {
        abis: &[abi],
        format: Format::Apk,
        app: &options.android,
        application_id,
        signing: None,
    };
    let apk = build::build(
        &tools,
        &options.build,
        choice,
        packaging,
        metadata,
        &app_config,
    )?;
    let launcher = apk.launcher(&tools)?;
    let mut install = Command::new(adb);
    install
        .args(["-s", &serial, "install", "-r"])
        .arg(&apk.path);
    let status = install.status().context("installing the Android APK")?;
    ensure!(
        status.success(),
        "Android APK installation failed ({status})"
    );
    let component = shell_quote(&format!(
        "{}/{}",
        launcher.application_id, launcher.activity
    ));
    let log_start = options.log.then(|| {
        let process = logs::resolve_activity(adb, &serial, &component, &launcher.application_id);
        (process, logs::device_time(adb, &serial))
    });
    let launched = output(
        Command::new(adb).args([
            "-s", &serial, "shell", "am", "start", "-W", "-n", &component,
        ]),
        Instant::now() + Duration::from_secs(30),
    )
    .and_then(|reply| {
        ensure!(
            reply.lines().any(|line| line.trim() == "Status: ok"),
            "Android activity did not start:\n{reply}"
        );
        Ok(reply)
    });
    let reply = match launched {
        Ok(reply) => reply,
        Err(error) => {
            if let Some((process, start)) = &log_start {
                logs::report_crashes(
                    adb,
                    &serial,
                    &launcher.application_id,
                    process.as_ref().ok(),
                    start,
                );
            }
            return Err(error);
        }
    };
    drop(apk);
    println!("{reply}");
    if let Some((process, start)) = log_start {
        logs::follow(adb, &serial, &launcher.application_id, &process?, &start)?;
    }
    Ok(())
}

struct Launcher {
    application_id: String,
    activity: String,
}

fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn deduplicates_usb_and_wireless_transports_for_same_physical_device() {
        let parsed = parse_attached(concat!(
            "List of devices attached\n",
            "emulator-5554 device product:sdk model:Pixel_Tablet transport_id:1\n",
            "adb-R5CT123-xyz._adb-tls-connect._tcp device product:dm1q model:SM_S9110 transport_id:2\n",
            "R5CT123 device usb:1-2 product:dm1q model:SM_S9110 transport_id:3\n",
        ))
        .unwrap();
        let refs: Vec<_> = parsed.iter().collect();
        let deduped = deduplicate_devices_with(refs, |serial| match serial {
            "R5CT123" | "adb-R5CT123-xyz._adb-tls-connect._tcp" => Some("R5CT123".into()),
            _ => None,
        });
        assert_eq!(deduped.len(), 2);
        // Physical USB device sorts before emulator, and duplicate wireless transport is dropped.
        assert_eq!(deduped[0].serial, "R5CT123");
        assert_eq!(deduped[0].transport_label(), "USB");
        assert_eq!(deduped[1].serial, "emulator-5554");
        assert_eq!(deduped[1].transport_label(), "emulator");
    }

    #[test]
    fn collapses_single_physical_phone_with_both_usb_and_wifi_adb() {
        let parsed = parse_attached(concat!(
            "List of devices attached\n",
            "192.168.1.20:5555 device product:husky model:Pixel_8_Pro transport_id:1\n",
            "ABC987654 device usb:2-1 product:husky model:Pixel_8_Pro transport_id:2\n",
        ))
        .unwrap();
        let refs: Vec<_> = parsed.iter().collect();
        let deduped = deduplicate_devices_with(refs, |_| Some("ABC987654".into()));
        assert_eq!(deduped.len(), 1);
        assert_eq!(deduped[0].serial, "ABC987654");
        assert!(deduped[0].usb);
    }

    #[test]
    fn interactive_device_selection_defaults_to_first_and_accepts_choice() {
        let parsed = parse_attached(concat!(
            "List of devices attached\n",
            "emulator-5554 device model:Tablet\n",
            "ABC987654 device usb:2-1 model:Pixel_8_Pro\n",
        ))
        .unwrap();
        let refs: Vec<_> = parsed.iter().collect();
        let ordered = deduplicate_devices_with(refs, |_| None);

        let mut out = Vec::new();
        let chosen = choose_device_from(&ordered, &mut Cursor::new(b"\n"), &mut out).unwrap();
        assert_eq!(chosen.serial, "ABC987654");

        let mut out = Vec::new();
        let chosen = choose_device_from(&ordered, &mut Cursor::new(b"bad\n2\n"), &mut out).unwrap();
        assert_eq!(chosen.serial, "emulator-5554");
        let prompt = String::from_utf8(out).unwrap();
        assert!(prompt.contains("1. ABC987654 (Pixel 8 Pro, USB)"));
        assert!(prompt.contains("2. emulator-5554 (Tablet, emulator)"));
    }
}
