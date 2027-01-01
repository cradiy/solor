//! iOS and iPadOS platform implementation for Solor using UIKit, Core Animation, and optional Metal.

#[cfg(target_os = "ios")]
mod accessibility;
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
mod accessibility_model;
#[cfg(target_os = "ios")]
mod app;
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
mod audio_outputs;
#[cfg(target_os = "ios")]
mod buffer;
#[cfg(target_os = "ios")]
mod clipboard;
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
mod cursor;
#[cfg(target_os = "ios")]
mod display_link;
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
mod drop;
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
mod events;
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
mod file_picker;
#[cfg(target_os = "ios")]
mod font;
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
mod gestures;
#[cfg(all(target_os = "ios", feature = "gpu"))]
mod gpu;
#[cfg(target_os = "ios")]
mod haptics;
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
mod host;
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
mod ime;
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
mod insets;
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
mod keyboard;
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
mod life;
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
mod native_view;
#[cfg_attr(
    not(all(target_os = "ios", feature = "notifications")),
    allow(dead_code)
)]
mod notifications;
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
mod resources;
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
mod saved_state;
#[cfg(target_os = "ios")]
mod sharing;
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
mod url_requests;
#[cfg(target_os = "ios")]
mod wake;

#[cfg(all(target_os = "ios", feature = "gpu"))]
pub use app::run_with_gpu_requirements;
#[cfg(target_os = "ios")]
pub use app::{open_url, run_window};
#[cfg(target_os = "ios")]
pub use audio_outputs::{
    AudioOutputUpdates, authorize_audio_outputs, observe_audio_outputs, request_audio_output,
};
#[cfg(target_os = "ios")]
pub use clipboard::IosClipboard;
#[cfg(target_os = "ios")]
pub use file_picker::{export_file, select_directory, select_files};
#[cfg(target_os = "ios")]
pub use font::system_ui_font;
#[cfg(target_os = "ios")]
pub use native_view::{NativeView, native_view};
#[cfg(all(target_os = "ios", feature = "notifications"))]
pub use notifications::NotificationCenter;
#[cfg(target_os = "ios")]
pub use resources::{
    app_lifecycle, observe_app_lifecycle, observe_memory_trim, observe_thermal_state, thermal_state,
};
pub use saved_state::{on_save_state, take_saved_state};
#[cfg(target_os = "ios")]
pub use sharing::{open_file_with_system, share};
#[cfg(target_os = "ios")]
pub use url_requests::{UrlRequests, open_url_requests};
