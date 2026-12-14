use anyhow::{Context, Result, bail, ensure};
use solor_base::Instant;
use std::{
    env,
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::Duration,
};

const PROBE_TIMEOUT: Duration = Duration::from_secs(10);

pub(super) struct Tools {
    sdk: Option<PathBuf>,
    adb: Option<PathBuf>,
    cli: Option<PathBuf>,
    emulator: Option<PathBuf>,
}

impl Tools {
    pub(super) fn discover() -> Self {
        let path_adb = on_path("adb");
        let sdk = ["ANDROID_HOME", "ANDROID_SDK_ROOT"]
            .into_iter()
            .filter_map(env::var_os)
            .filter_map(|path| std::path::absolute(path).ok())
            .find(|path| path.is_dir())
            .or_else(|| path_adb.as_deref().and_then(sdk_for_adb))
            .or_else(default_sdk);
        let adb = sdk_tool(sdk.as_deref(), "platform-tools", "adb").or(path_adb);
        let emulator =
            sdk_tool(sdk.as_deref(), "emulator", "emulator").or_else(|| on_path("emulator"));
        let user_home = env::var_os("ANDROID_USER_HOME")
            .map(PathBuf::from)
            .or_else(|| home().map(|home| home.join(".android")));
        // The SDK's `android` launcher can bootstrap the CLI on its first use.
        let cli =
            sdk_tool(user_home.as_deref(), "bin", "android-cli").or_else(|| on_path("android-cli"));
        Self {
            sdk,
            adb,
            cli,
            emulator,
        }
    }

    pub(super) fn sdk(&self) -> Result<&Path> {
        self.sdk
            .as_deref()
            .context("set ANDROID_HOME to an Android SDK installation")
    }

    pub(super) fn adb(&self) -> Result<&Path> {
        self.adb.as_deref().context(
            "adb was not found. Install Android SDK Platform-Tools and set ANDROID_HOME or add adb to PATH",
        )
    }

    pub(super) fn inventory(&self) -> Result<(Backend<'_>, Vec<Avd>)> {
        let mut cli_error = None;
        let custom_avd_home = [
            "ANDROID_AVD_HOME",
            "ANDROID_EMULATOR_HOME",
            "ANDROID_SDK_HOME",
        ]
        .into_iter()
        .any(|name| env::var_os(name).is_some_and(|value| !value.is_empty()));
        if let Some(cli) = &self.cli
            && !custom_avd_home
        {
            let backend = Backend::Cli {
                binary: cli,
                sdk: self.sdk.as_deref(),
            };
            match backend.list(probe_deadline()) {
                Ok(avds) => return Ok((backend, avds)),
                Err(error) => cli_error = Some(error),
            }
        }
        if let Some(emulator) = &self.emulator {
            let backend = Backend::Emulator(emulator);
            let avds = backend.list(probe_deadline())?;
            return Ok((backend, avds));
        }
        match cli_error {
            Some(error) => Err(error.context("the installed Android CLI cannot list AVDs")),
            None => bail!(
                "Android Emulator was not found. Install it with Android Studio's SDK Manager and set ANDROID_HOME"
            ),
        }
    }
}

pub(super) fn home() -> Option<PathBuf> {
    env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}

fn default_sdk() -> Option<PathBuf> {
    let sdk = if cfg!(windows) {
        PathBuf::from(env::var_os("LOCALAPPDATA")?).join("Android/Sdk")
    } else if cfg!(target_os = "macos") {
        home()?.join("Library/Android/sdk")
    } else {
        home()?.join("Android/Sdk")
    };
    sdk.is_dir().then_some(sdk)
}

fn sdk_for_adb(adb: &Path) -> Option<PathBuf> {
    let parent_sdk = |adb: &Path| {
        let tools = adb
            .parent()
            .filter(|path| path.ends_with("platform-tools"))?;
        tools.parent().map(Path::to_owned)
    };
    parent_sdk(adb).or_else(|| parent_sdk(&adb.canonicalize().ok()?))
}

pub(super) fn executable(directory: &Path, name: &str) -> Option<PathBuf> {
    let suffixes: &[&str] = if cfg!(windows) {
        &[".exe", ".cmd", ".bat"]
    } else {
        &[""]
    };
    suffixes
        .iter()
        .map(|suffix| directory.join(format!("{name}{suffix}")))
        .find(|path| path.is_file())
        .and_then(|path| std::path::absolute(path).ok())
}

pub(super) fn build_tool(sdk: &Path, name: &str) -> Result<PathBuf> {
    std::fs::read_dir(sdk.join("build-tools"))
        .with_context(|| format!("locating Android SDK Build-Tools for {name}"))?
        .flatten()
        .filter_map(|entry| {
            let version = entry
                .file_name()
                .to_str()?
                .split('.')
                .map(str::parse::<u32>)
                .collect::<Result<Vec<_>, _>>()
                .ok()?;
            Some((version, executable(&entry.path(), name)?))
        })
        .max()
        .map(|(_, path)| path)
        .with_context(|| format!("{name} is missing; install Android SDK Build-Tools"))
}

fn sdk_tool(root: Option<&Path>, directory: &str, name: &str) -> Option<PathBuf> {
    executable(&root?.join(directory), name)
}

pub(super) fn on_path(name: &str) -> Option<PathBuf> {
    on_paths(name).next()
}

pub(super) fn on_paths(name: &str) -> impl Iterator<Item = PathBuf> {
    let entries = env::var_os("PATH")
        .map(|path| env::split_paths(&path).collect::<Vec<_>>())
        .unwrap_or_default();
    entries
        .into_iter()
        .filter_map(move |dir| executable(&dir, name))
}

#[derive(Clone, Copy)]
pub(super) enum Backend<'a> {
    Cli {
        binary: &'a Path,
        sdk: Option<&'a Path>,
    },
    Emulator(&'a Path),
}

impl Backend<'_> {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Cli { .. } => "Android CLI",
            Self::Emulator(_) => "Android Emulator",
        }
    }

    pub(super) fn binary(&self) -> &Path {
        match self {
            Self::Cli { binary, .. } | Self::Emulator(binary) => binary,
        }
    }

    pub(super) fn command(self) -> Command {
        let mut command = Command::new(self.binary());
        if let Self::Cli { sdk, .. } = self {
            command.arg("--no-metrics");
            if let Some(sdk) = sdk {
                let mut argument = std::ffi::OsString::from("--sdk=");
                argument.push(sdk);
                command.arg(argument);
            }
            command.arg("emulator");
        }
        command
    }

    pub(super) fn list(self, deadline: Instant) -> Result<Vec<Avd>> {
        let mut command = self.command();
        match self {
            Self::Cli { .. } => parse_avds(&output(command.args(["list", "--long"]), deadline)?),
            Self::Emulator(_) => Ok(output(command.arg("-list-avds"), deadline)?
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .map(|id| Avd {
                    id: id.into(),
                    serial: None,
                })
                .collect()),
        }
    }
}
pub(super) struct Avd {
    pub(super) id: String,
    pub(super) serial: Option<String>,
}

fn parse_avds(text: &str) -> Result<Vec<Avd>> {
    let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    while let Some(line) = lines.next() {
        if line.starts_with("AVD ID") && line.ends_with("Serial") {
            return lines
                .map(|row| {
                    let mut fields = row.split_whitespace();
                    let id = fields
                        .next()
                        .context("Android CLI returned a row without an AVD ID")?;
                    let serial = fields.next_back().filter(|value| emulator_serial(value));
                    Ok(Avd {
                        id: id.into(),
                        serial: serial.map(str::to_owned),
                    })
                })
                .collect();
        }
        if line == "No AVDs found." || line == "No Android Virtual Devices found." {
            return Ok(Vec::new());
        }
    }
    bail!("unrecognized output from Android CLI emulator list --long")
}

pub(super) fn emulator_serial(serial: &str) -> bool {
    serial
        .strip_prefix("emulator-")
        .is_some_and(|port| port.parse::<u16>().is_ok())
}

pub(super) fn probe_deadline() -> Instant {
    Instant::now() + PROBE_TIMEOUT
}

pub(super) fn output(command: &mut Command, deadline: Instant) -> Result<String> {
    let program = command.get_program().to_os_string();
    let mut stdout = tempfile::tempfile()?;
    let mut stderr = tempfile::tempfile()?;
    let mut child = command
        .stdin(Stdio::null())
        .stdout(stdout.try_clone()?)
        .stderr(stderr.try_clone()?)
        .spawn()
        .with_context(|| format!("starting {}", Path::new(&program).display()))?;
    loop {
        if let Some(status) = child.try_wait()? {
            let result = read_output(&mut stdout)?;
            ensure!(
                status.success(),
                "{} failed ({status}): {}",
                Path::new(&program).display(),
                read_output(&mut stderr)
                    .ok()
                    .filter(|error| !error.is_empty())
                    .as_deref()
                    .unwrap_or(&result),
            );
            return Ok(result);
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            bail!("{} timed out", Path::new(&program).display());
        }
        thread::sleep(Duration::from_millis(25));
    }
}

fn read_output(file: &mut File) -> Result<String> {
    file.seek(SeekFrom::Start(0))?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok(String::from_utf8_lossy(&bytes).trim().to_owned())
}
