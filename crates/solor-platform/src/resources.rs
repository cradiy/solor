use anyhow::Result;
use solor::platform::{MemoryTrimLevel, ThermalState, WindowSubscription};

/// Receives system memory-reclamation requests on the UI thread, including in the background.
///
/// Supported on Android. Each request is advisory.
pub fn observe_memory_trim(
    listener: impl FnMut(MemoryTrimLevel) + 'static,
) -> Result<WindowSubscription> {
    #[cfg(target_os = "android")]
    {
        solor_android::observe_memory_trim(listener)
    }
    #[cfg(not(target_os = "android"))]
    {
        drop(listener);
        Err(std::io::Error::from(std::io::ErrorKind::Unsupported).into())
    }
}

/// Reads the latest thermal state on the UI thread.
///
/// Supported when Android's thermal status service is available on API 29 or newer.
pub fn thermal_state() -> Result<ThermalState> {
    #[cfg(target_os = "android")]
    {
        solor_android::thermal_state()
    }
    #[cfg(not(target_os = "android"))]
    {
        Err(std::io::Error::from(std::io::ErrorKind::Unsupported).into())
    }
}

/// Receives subsequent changes to thermal state on the UI thread.
///
/// Supported when Android's thermal status service is available on API 29 or newer.
pub fn observe_thermal_state(
    listener: impl FnMut(ThermalState) + 'static,
) -> Result<WindowSubscription> {
    #[cfg(target_os = "android")]
    {
        solor_android::observe_thermal_state(listener)
    }
    #[cfg(not(target_os = "android"))]
    {
        drop(listener);
        Err(std::io::Error::from(std::io::ErrorKind::Unsupported).into())
    }
}
