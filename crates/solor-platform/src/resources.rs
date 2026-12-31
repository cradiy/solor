use anyhow::Result;
use solor::platform::{MemoryTrimLevel, ThermalState, WindowSubscription};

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
