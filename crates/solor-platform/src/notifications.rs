use anyhow::Result;
pub use solor::platform::{
    Notification, NotificationAction, NotificationCapabilities, NotificationCloseReason,
    NotificationEvent, NotificationOptions,
};

/// Clones share active notification IDs and one queue of responses.
#[derive(Clone)]
pub struct NotificationCenter {
    #[cfg(target_os = "linux")]
    inner: solor_linux::NotificationCenter,
    #[cfg(not(target_os = "linux"))]
    unavailable: std::convert::Infallible,
}

impl NotificationCenter {
    /// Connects to the Linux desktop notification service. Other hosts return
    /// `ErrorKind::Unsupported`. Keep the center alive to receive user actions.
    pub async fn new(options: NotificationOptions) -> Result<Self> {
        #[cfg(target_os = "linux")]
        {
            Ok(Self {
                inner: solor_linux::NotificationCenter::new(options).await?,
            })
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = options;
            Err(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "system notifications unavailable on this host",
            )
            .into())
        }
    }

    /// Reports the features advertised when this center connected.
    pub fn capabilities(&self) -> NotificationCapabilities {
        #[cfg(target_os = "linux")]
        return self.inner.capabilities();
        #[cfg(not(target_os = "linux"))]
        match self.unavailable {}
    }

    /// Waits for the service to accept a new notification or a replacement.
    /// Desktop policy determines when it appears.
    pub async fn show(&self, notification: Notification) -> Result<()> {
        #[cfg(target_os = "linux")]
        return self.inner.show(notification).await;
        #[cfg(not(target_os = "linux"))]
        {
            let _ = notification;
            match self.unavailable {}
        }
    }

    /// Withdraws an active notification. Unknown IDs are harmless.
    pub async fn remove(&self, id: &str) -> Result<()> {
        #[cfg(target_os = "linux")]
        return self.inner.remove(id).await;
        #[cfg(not(target_os = "linux"))]
        {
            let _ = id;
            match self.unavailable {}
        }
    }

    /// Receive from one foreground task. Reconnect with a new center if the
    /// desktop service disconnects and this returns None.
    pub async fn next_event(&self) -> Option<NotificationEvent> {
        #[cfg(target_os = "linux")]
        return self.inner.next_event().await;
        #[cfg(not(target_os = "linux"))]
        match self.unavailable {}
    }
}
