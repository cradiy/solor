use anyhow::Result;
use solor::platform::{MemoryTrimLevel, ThermalState, WindowSubscription};
use std::{env, io, path::PathBuf};

/// Resolves the root of the resource paths declared in the desktop package.
/// `solor run desktop` points this at the Cargo package. Unbundled applications
/// fall back to their working directory.
pub fn resource_dir() -> io::Result<PathBuf> {
    if !cfg!(any(
        target_os = "linux",
        target_os = "windows",
        target_os = "macos"
    )) {
        return Err(io::ErrorKind::Unsupported.into());
    }
    if let Some(path) = env::var_os("SOLOR_RESOURCE_DIR").filter(|p| !p.is_empty()) {
        return Ok(path.into());
    }
    let exe = env::current_exe()?;
    if let Some(dir) = exe.parent() {
        match env::consts::OS {
            "linux" if dir.ends_with("bin") => {
                if let (Some(prefix), Some(binary)) = (dir.parent(), exe.file_name())
                    && let resources = prefix.join("share").join(binary)
                    && resources.is_dir()
                {
                    return Ok(resources);
                }
            }
            "windows" if dir.join("resources").is_dir() => return Ok(dir.join("resources")),
            "macos" if dir.ends_with("Contents/MacOS") => {
                return Ok(dir.with_file_name("Resources"));
            }
            _ => {}
        }
    }
    env::current_dir()
}

/// Receives system memory-reclamation requests on the UI thread, including in the background.
///
/// Supported on Android, iOS and macOS. Each request is advisory.
pub fn observe_memory_trim(
    listener: impl FnMut(MemoryTrimLevel) + 'static,
) -> Result<WindowSubscription> {
    #[cfg(target_os = "android")]
    {
        solor_android::observe_memory_trim(listener)
    }
    #[cfg(target_os = "ios")]
    {
        solor_ios::observe_memory_trim(listener)
    }
    #[cfg(target_os = "macos")]
    {
        solor_macos::observe_memory_trim(listener)
    }
    #[cfg(not(any(target_os = "android", target_os = "ios", target_os = "macos")))]
    {
        drop(listener);
        Err(std::io::Error::from(std::io::ErrorKind::Unsupported).into())
    }
}

/// Reads the latest thermal state on the UI thread.
///
/// Supported on Android (API 29+), iOS and macOS.
pub fn thermal_state() -> Result<ThermalState> {
    #[cfg(target_os = "android")]
    {
        solor_android::thermal_state()
    }
    #[cfg(target_os = "ios")]
    {
        solor_ios::thermal_state()
    }
    #[cfg(target_os = "macos")]
    {
        solor_macos::thermal_state()
    }
    #[cfg(not(any(target_os = "android", target_os = "ios", target_os = "macos")))]
    {
        Err(std::io::Error::from(std::io::ErrorKind::Unsupported).into())
    }
}

/// Receives subsequent changes to thermal state on the UI thread.
///
/// Supported on Android (API 29+), iOS and macOS.
pub fn observe_thermal_state(
    listener: impl FnMut(ThermalState) + 'static,
) -> Result<WindowSubscription> {
    #[cfg(target_os = "android")]
    {
        solor_android::observe_thermal_state(listener)
    }
    #[cfg(target_os = "ios")]
    {
        solor_ios::observe_thermal_state(listener)
    }
    #[cfg(target_os = "macos")]
    {
        solor_macos::observe_thermal_state(listener)
    }
    #[cfg(not(any(target_os = "android", target_os = "ios", target_os = "macos")))]
    {
        drop(listener);
        Err(std::io::Error::from(std::io::ErrorKind::Unsupported).into())
    }
}
