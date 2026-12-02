use super::{
    KEY_PASSWORD, STORE_PASSWORD,
    build::Abi,
    tools::{self, executable, output, probe_deadline},
};
use anyhow::{Context, Result, bail, ensure};
use std::{
    env, fmt, fs,
    path::{Path, PathBuf},
    process::Command,
    str::FromStr,
};

const MINIMUM_GRADLE: (u32, u32, u32) = (9, 4, 1);
const MINIMUM_JAVA: u32 = 17;
// The host compiles against EditorBoundsInfo, introduced in API 33.
const MINIMUM_HOST_COMPILE_API: u32 = 33;
// Compatibility of the Android Gradle plugin in the checked-in host.
const MAXIMUM_COMPILE_SDK: SdkVersion = SdkVersion {
    major: 37,
    minor: 0,
};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) struct SdkVersion {
    pub(super) major: u32,
    pub(super) minor: u32,
}

impl FromStr for SdkVersion {
    type Err = anyhow::Error;

    fn from_str(value: &str) -> Result<Self> {
        let (major, minor) = value.split_once('.').unwrap_or((value, "0"));
        let version = Self {
            major: major.parse().context("invalid SDK API level")?,
            minor: minor.parse().context("invalid SDK minor API level")?,
        };
        ensure!(version.major > 0, "SDK API level must be positive");
        Ok(version)
    }
}

impl fmt::Display for SdkVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.major)?;
        if self.minor > 0 {
            write!(f, ".{}", self.minor)?;
        }
        Ok(())
    }
}

pub(super) fn compile_sdk(
    sdk: &Path,
    target: u32,
    requested: Option<SdkVersion>,
) -> Result<SdkVersion> {
    let minimum = SdkVersion {
        major: target.max(MINIMUM_HOST_COMPILE_API),
        minor: 0,
    };
    ensure!(
        minimum <= MAXIMUM_COMPILE_SDK,
        "target SDK {target} exceeds the Android host's supported API level {MAXIMUM_COMPILE_SDK}"
    );
    if let Some(requested) = requested {
        ensure!(
            (minimum..=MAXIMUM_COMPILE_SDK).contains(&requested),
            "compile SDK {requested} must be between {minimum} and {MAXIMUM_COMPILE_SDK} for this Android host"
        );
    }
    let missing = || {
        format!(
            "Install a compatible Android SDK platform ({minimum} through {MAXIMUM_COMPILE_SDK}) with Android Studio's SDK Manager"
        )
    };
    let platforms = fs::read_dir(sdk.join("platforms")).with_context(missing)?;
    let found = platforms
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            let version: SdkVersion = name.to_str()?.strip_prefix("android-")?.parse().ok()?;
            ((minimum..=MAXIMUM_COMPILE_SDK).contains(&version)
                && requested.is_none_or(|requested| requested == version)
                && entry.path().join("android.jar").is_file())
            .then_some(version)
        })
        .min();
    found.with_context(|| {
        requested.map_or_else(missing, |version| {
            format!(
                "Android SDK platform {version} is not installed in {}",
                sdk.display()
            )
        })
    })
}

pub(super) fn linker(bin: &Path, abi: Abi, min_sdk: u32) -> Option<PathBuf> {
    executable(bin, &format!("{}{min_sdk}-clang", abi.target()))
}

pub(super) fn ndk(sdk: &Path, abis: &[Abi], min_sdk: u32) -> Result<(PathBuf, PathBuf)> {
    let host = match (env::consts::OS, env::consts::ARCH) {
        ("linux", "x86_64") => "linux-x86_64",
        ("linux", "aarch64") => "linux-arm64",
        ("macos", "x86_64" | "aarch64") => "darwin-x86_64",
        ("windows", "x86_64") => "windows-x86_64",
        (os, arch) => bail!("Android NDK tool discovery is unavailable on {os}/{arch}"),
    };
    if let Some(path) = env::var_os("ANDROID_NDK_HOME").map(PathBuf::from) {
        let bin = ndk_bin(&path, host, abis, min_sdk).with_context(|| format!(
            "ANDROID_NDK_HOME ({}) does not contain a complete Android NDK for {host} at API {min_sdk}",
            path.display(),
        ))?;
        return Ok((std::path::absolute(path)?, bin));
    }
    find_ndk(&sdk.join("ndk"), host, abis, min_sdk).with_context(|| format!(
        "No complete Android NDK was found for {host} at API {min_sdk}. Install Android NDK (Side by side) or set ANDROID_NDK_HOME"
    ))
}

fn find_ndk(root: &Path, host: &str, abis: &[Abi], min_sdk: u32) -> Option<(PathBuf, PathBuf)> {
    fs::read_dir(root)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            let version = name
                .to_str()?
                .split('.')
                .map(str::parse::<u32>)
                .collect::<Result<Vec<_>, _>>()
                .ok()?;
            let path = entry.path();
            let bin = ndk_bin(&path, host, abis, min_sdk)?;
            Some((version, path, bin))
        })
        .max()
        .map(|(_, path, bin)| (path, bin))
}

fn ndk_bin(path: &Path, host: &str, abis: &[Abi], min_sdk: u32) -> Option<PathBuf> {
    let properties = fs::read_to_string(path.join("source.properties")).ok()?;
    let has_revision = properties.lines().any(|line| {
        line.split_once('=')
            .is_some_and(|(name, value)| name.trim() == "Pkg.Revision" && !value.trim().is_empty())
    });
    let prebuilt = path.join("toolchains/llvm/prebuilt").join(host);
    let bin = prebuilt.join("bin");
    let libraries = prebuilt.join("sysroot/usr/lib");
    let has_tools = ["clang", "ld.lld", "llvm-nm", "llvm-strip"]
        .into_iter()
        .all(|tool| executable(&bin, tool).is_some());
    (has_revision
        && has_tools
        && abis.iter().all(|&abi| {
            libraries.join(abi.target()).is_dir() && linker(&bin, abi, min_sdk).is_some()
        }))
    .then(|| std::path::absolute(bin).ok())
    .flatten()
}

pub(super) fn jdk() -> Result<PathBuf> {
    let path_jdks = tools::on_paths("javac").filter_map(|javac| {
        let javac = javac.canonicalize().ok()?;
        Some(javac.parent()?.parent()?.to_owned())
    });
    env::var_os("JAVA_HOME")
        .map(PathBuf::from)
        .into_iter()
        .chain(path_jdks)
        .filter_map(|path| std::path::absolute(path).ok())
        .find(|home| {
            let bin = home.join("bin");
            executable(&bin, "java").is_some()
                && executable(&bin, "javac").is_some_and(|javac| {
                    output(probe(&javac).arg("-version"), probe_deadline())
                        .ok()
                        .and_then(|output| java_version(&output))
                        .is_some_and(|major| major >= MINIMUM_JAVA)
                })
        })
        .with_context(|| {
            format!(
                "JDK {MINIMUM_JAVA} or newer was not found. Set JAVA_HOME or add the JDK to PATH"
            )
        })
}

fn java_version(output: &str) -> Option<u32> {
    let version = output
        .lines()
        .find_map(|line| line.trim().strip_prefix("javac "))?;
    let release = version.strip_prefix("1.").unwrap_or(version);
    release.split(['.', '-', '+']).next()?.parse().ok()
}

pub(super) fn gradle(java: &Path) -> Result<PathBuf> {
    let home_gradle = env::var_os("GRADLE_HOME")
        .and_then(|home| executable(&PathBuf::from(home).join("bin"), "gradle"));
    let user_home = env::var_os("GRADLE_USER_HOME")
        .map(PathBuf::from)
        .or_else(|| tools::home().map(|home| home.join(".gradle")));
    let cache = user_home
        .map(|home| cached_gradles(&home.join("wrapper/dists")))
        .unwrap_or_default();
    let (major, minor, patch) = MINIMUM_GRADLE;
    let mut first_failure = None;
    for gradle in home_gradle
        .into_iter()
        .chain(tools::on_paths("gradle"))
        .chain(cache)
    {
        let version = output(
            probe(&gradle)
                .args(["--version", "--no-daemon"])
                .env("JAVA_HOME", java),
            probe_deadline(),
        )
        .and_then(|output| {
            let version = output
                .lines()
                .find_map(|line| line.trim().strip_prefix("Gradle "))
                .context("Gradle did not report a version")?;
            ensure!(
                gradle_version(version).is_some_and(|version| version >= MINIMUM_GRADLE),
                "expected Gradle {major}.{minor}.{patch} or newer, found {version}"
            );
            Ok(())
        });
        match version {
            Ok(()) => return Ok(gradle),
            Err(error) => {
                first_failure.get_or_insert_with(|| {
                    error.context(format!("checking Gradle at {}", gradle.display()))
                });
            }
        }
    }
    match first_failure {
        Some(error) => Err(error),
        None => bail!(
            "Gradle {major}.{minor}.{patch} or newer was not found. Set GRADLE_HOME or add Gradle to PATH"
        ),
    }
}

fn probe(program: &Path) -> Command {
    let mut command = Command::new(program);
    command.env_remove(STORE_PASSWORD).env_remove(KEY_PASSWORD);
    command
}

fn gradle_version(value: &str) -> Option<(u32, u32, u32)> {
    let mut parts = value.split('.');
    let version = (
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
        parts.next().unwrap_or("0").parse().ok()?,
    );
    parts.next().is_none().then_some(version)
}

fn cached_gradles(distributions: &Path) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    for entry in fs::read_dir(distributions).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let Some(install) = name.to_str().and_then(|name| {
            name.strip_suffix("-bin")
                .or_else(|| name.strip_suffix("-all"))
        }) else {
            continue;
        };
        let Some(version) = install
            .strip_prefix("gradle-")
            .and_then(gradle_version)
            .filter(|version| *version >= MINIMUM_GRADLE)
        else {
            continue;
        };
        candidates.extend(
            fs::read_dir(entry.path())
                .into_iter()
                .flatten()
                .flatten()
                .filter_map(|entry| executable(&entry.path().join(install).join("bin"), "gradle"))
                .map(|path| (version, path)),
        );
    }
    candidates.sort_unstable();
    candidates.into_iter().map(|(_, path)| path).collect()
}

#[cfg(test)]
#[path = "../../tests/unit/android_toolchain.rs"]
mod tests;
