//! System notifications identified independently of windows and native service IDs.

/// Application identity shared by notifications from one center.
#[derive(Clone, Debug)]
pub struct NotificationOptions {
    /// On Linux, the desktop entry ID without the .desktop extension.
    pub app_id: String,
    /// Display name shown by the desktop.
    pub app_name: String,
}

impl NotificationOptions {
    /// Identifies the application independently of its windows.
    pub fn new(app_id: impl Into<String>, app_name: impl Into<String>) -> Self {
        Self {
            app_id: app_id.into(),
            app_name: app_name.into(),
        }
    }
}

/// Features advertised by the connected notification service.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotificationCapabilities {
    /// The service accepts action buttons and default activation.
    pub actions: bool,
    /// The service can display text below the title.
    pub body: bool,
    /// The desktop can retain notifications after their popup disappears.
    pub persistence: bool,
}

/// A named button attached to a notification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotificationAction {
    /// Application key returned on activation.
    pub id: String,
    /// Visible button text.
    pub label: String,
}

/// Plain-text notification. Showing the same ID again replaces the active item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notification {
    /// Application key shared across replacements.
    pub id: String,
    /// Short summary shown in the popup.
    pub title: String,
    /// Plain text shown below the title.
    pub body: String,
    /// An icon theme name or a local file URI on Linux.
    pub icon: Option<String>,
    /// Buttons in presentation order.
    pub actions: Vec<NotificationAction>,
    /// Requests delivery without a sound.
    pub silent: bool,
    /// A percentage from 0 to 100, where supported by the desktop.
    pub progress: Option<u8>,
}

impl Notification {
    /// Uses the application icon and desktop sound policy by default.
    pub fn new(id: impl Into<String>, title: impl Into<String>, body: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            body: body.into(),
            icon: None,
            actions: Vec::new(),
            silent: false,
            progress: None,
        }
    }

    /// Overrides the application icon for this notification.
    pub fn icon(mut self, icon: impl Into<String>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Adds a button. IDs must be unique within this notification. The default
    /// activation belongs to the notification itself and uses the reserved ID "default".
    pub fn action(mut self, id: impl Into<String>, label: impl Into<String>) -> Self {
        self.actions.push(NotificationAction {
            id: id.into(),
            label: label.into(),
        });
        self
    }

    /// Requests silent delivery when enabled.
    pub fn silent(mut self, silent: bool) -> Self {
        self.silent = silent;
        self
    }

    /// Sets the progress hint in percent.
    pub fn progress(mut self, percent: u8) -> Self {
        self.progress = Some(percent);
        self
    }
}

/// Why the desktop closed a notification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotificationCloseReason {
    /// The display timeout elapsed.
    Expired,
    /// The user dismissed the item.
    Dismissed,
    /// An application requested closure.
    Removed,
    /// The desktop supplied no recognized reason.
    Unknown,
}

/// Desktop responses keyed by the original application ID.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotificationEvent {
    /// The user opened the item or selected a button.
    Activated {
        /// The ID passed to Notification::new.
        id: String,
        /// None for a click on the notification itself.
        action: Option<String>,
        /// A single-use token supplied by desktops that support window activation.
        activation_token: Option<String>,
    },
    /// The desktop closed an active item.
    Closed {
        /// The ID passed to Notification::new.
        id: String,
        /// Reason supplied by the desktop.
        reason: NotificationCloseReason,
    },
}
