//! iOS and iPadOS platform implementation for Solor using UIKit, Core Animation, and optional Metal.

#[cfg(target_os = "ios")]
mod app;
#[cfg(target_os = "ios")]
mod buffer;
#[cfg(target_os = "ios")]
mod clipboard;
#[cfg(target_os = "ios")]
mod display_link;
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
mod events;
#[cfg(target_os = "ios")]
mod font;
#[cfg(all(target_os = "ios", feature = "gpu"))]
mod gpu;
#[cfg(target_os = "ios")]
mod haptics;
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
mod ime;
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
mod insets;
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
mod keyboard;
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
mod life;
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
mod resources;
#[cfg(target_os = "ios")]
mod wake;

#[cfg(all(target_os = "ios", feature = "gpu"))]
pub use app::run_with_gpu_requirements;
#[cfg(target_os = "ios")]
pub use app::{open_url, run_window};
#[cfg(target_os = "ios")]
pub use clipboard::IosClipboard;
#[cfg(target_os = "ios")]
pub use font::system_ui_font;
#[cfg(target_os = "ios")]
pub use resources::{
    app_lifecycle, observe_app_lifecycle, observe_memory_trim, observe_thermal_state, thermal_state,
};
