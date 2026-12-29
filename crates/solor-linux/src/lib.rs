//! Linux window systems for Solor.
#![cfg(target_os = "linux")]

mod desktop_font;
mod file_uri;
#[cfg(feature = "notifications")]
mod notifications;
#[cfg(feature = "notifications")]
pub use notifications::NotificationCenter;
pub mod layer_shell;
pub mod popup;
mod portal;
mod surface_control;
mod wayland;
pub use desktop_font::system_ui_font;
pub use portal::{
    open_file_with_system, open_url, reveal_path, select_directories, select_files,
    select_save_path,
};
#[cfg(feature = "gpu")]
pub use solor_render_gpu::{
    GpuAdapter, GpuFrame, GpuRequirements, GpuStage, GpuWindowExt, WindowGpuContext,
};
#[cfg(feature = "tray")]
pub use wayland::tray::StatusNotifier;
pub use wayland::{
    ApplicationSender, Wayland, WaylandApplication, WaylandExtension, WaylandSurface,
    WaylandWindowExt, session_lock,
};

#[cfg(feature = "wayland-clipboard")]
mod wayland_clipboard;
#[cfg(feature = "wayland-clipboard")]
pub use wayland_clipboard::WaylandClipboard;
