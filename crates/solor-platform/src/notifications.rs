pub use solor::platform::{
    Notification, NotificationAction, NotificationCapabilities, NotificationCloseReason,
    NotificationEvent, NotificationOptions, NotificationPermission, NotificationScenario,
    NotificationSelection, NotificationSnooze,
};

#[cfg(target_os = "android")]
pub use solor_android::NotificationCenter;
#[cfg(target_os = "ios")]
pub use solor_ios::NotificationCenter;
#[cfg(target_os = "linux")]
pub use solor_linux::NotificationCenter;
#[cfg(target_os = "macos")]
pub use solor_macos::NotificationCenter;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub use solor_web::NotificationCenter;
#[cfg(target_os = "windows")]
pub use solor_windows::NotificationCenter;

#[cfg(not(any(
    target_os = "linux",
    target_os = "macos",
    target_os = "ios",
    target_os = "windows",
    target_os = "android",
    all(target_arch = "wasm32", target_os = "unknown")
)))]
mod unsupported {
    use super::*;
    use anyhow::Result;

    /// Unavailable on this platform.
    #[derive(Clone)]
    pub enum NotificationCenter {}

    impl NotificationCenter {
        /// Reports unsupported hosts when connecting.
        pub async fn new(_: NotificationOptions) -> Result<Self> {
            Err(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "system notifications unavailable on this host",
            )
            .into())
        }

        /// Returns the connected host's features.
        pub fn capabilities(&self) -> NotificationCapabilities {
            match *self {}
        }
        /// Reads the current authorization.
        pub fn permission(&self) -> Result<NotificationPermission> {
            match *self {}
        }
        /// Requests authorization from a user gesture.
        pub fn request_permission(
            &self,
        ) -> impl Future<Output = Result<NotificationPermission>> + 'static {
            std::future::ready(self.permission())
        }
        /// Posts or replaces a notification.
        pub async fn show(&self, _: Notification) -> Result<()> {
            match *self {}
        }
        /// Withdraws an active notification.
        pub async fn remove(&self, _: &str) -> Result<()> {
            match *self {}
        }
        /// Receives the next response.
        pub async fn next_event(&self) -> Option<NotificationEvent> {
            match *self {}
        }
    }
}
#[cfg(not(any(
    target_os = "linux",
    target_os = "macos",
    target_os = "ios",
    target_os = "windows",
    target_os = "android",
    all(target_arch = "wasm32", target_os = "unknown")
)))]
pub use unsupported::NotificationCenter;
