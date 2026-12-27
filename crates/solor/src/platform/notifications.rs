//! System notifications identified independently of windows and native service IDs.

use std::{
    collections::{BTreeMap, HashSet},
    time::Duration,
};

use anyhow::{Result, ensure};

/// Application identity shared by notifications from one center.
#[derive(Clone, Debug)]
pub struct NotificationOptions {
    /// Linux desktop entry ID without the .desktop extension, or Windows AppUserModelID.
    pub app_id: String,
    /// Application display name. Web includes it in the title, Android uses it for the default channel.
    pub app_name: String,
    /// Overrides the desktop application icon, Android launcher icon or Web favicon.
    pub app_icon: Option<String>,
    /// Android channel ID and visible name. Defaults to the general channel.
    pub android_channel: Option<(String, String)>,
    /// Same-origin script that handles persistent browser notifications.
    pub web_service_worker: Option<String>,
    /// Let an unpackaged Windows app register its notification identity for this session.
    pub windows_register_application: bool,
    /// Also allow Windows to launch this executable for notification activation.
    pub windows_cold_start: bool,
}

impl NotificationOptions {
    /// Identifies the application independently of its windows.
    pub fn new(app_id: impl Into<String>, app_name: impl Into<String>) -> Self {
        Self {
            app_id: app_id.into(),
            app_name: app_name.into(),
            app_icon: None,
            android_channel: None,
            web_service_worker: None,
            windows_register_application: false,
            windows_cold_start: false,
        }
    }

    /// Sets a Linux theme name or file URI, Windows file URI, Android drawable name, or Web image URL.
    pub fn app_icon(mut self, icon: impl Into<String>) -> Self {
        self.app_icon = Some(icon.into());
        self
    }

    /// Use a stable ID to preserve the user’s channel settings across launches.
    pub fn android_channel(mut self, id: impl Into<String>, name: impl Into<String>) -> Self {
        self.android_channel = Some((id.into(), name.into()));
        self
    }

    /// Registers a worker for persistent notifications. The Web build provides
    /// `./solor-notifications.js`, which an existing worker can also import.
    pub fn web_service_worker(mut self, script: impl Into<String>) -> Self {
        self.web_service_worker = Some(script.into());
        self
    }

    /// Registers a per-user Windows notification identity for an unpackaged executable.
    /// The default expects the installer to supply an AppUserModelID and CustomActivator.
    pub fn windows_register_application(mut self) -> Self {
        self.windows_register_application = true;
        self
    }

    /// Registers the current unpackaged executable for this Windows session.
    /// Keep the executable at a stable location and open the same notification
    /// center on startup to receive clicks and replies after the app exits.
    pub fn windows_cold_start(mut self) -> Self {
        self.windows_cold_start = true;
        self
    }

    /// Checks the application identity before opening a platform service.
    pub fn validate(&self) -> Result<()> {
        ensure!(
            !self.app_id.trim().is_empty() && !self.app_name.trim().is_empty(),
            "notification application identity is empty"
        );
        Ok(())
    }
}

/// Current notification authorization for this application or channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotificationPermission {
    /// Delivery is allowed, subject to system policy.
    Granted,
    /// The user or platform has blocked notifications.
    Denied,
    /// The host has no recorded decision yet.
    NotDetermined,
}

/// Features advertised by the connected notification service.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotificationCapabilities {
    /// The host accepts named action buttons.
    pub actions: bool,
    /// A reply button can collect text without opening the application.
    pub inline_reply: bool,
    /// Buttons can submit the values of selection menus.
    pub selection: bool,
    /// The host can snooze or dismiss a reminder without activating the application.
    pub reminder_actions: bool,
    /// The service can display text below the title.
    pub body: bool,
    /// The host can retain notifications after their popup disappears.
    pub persistence: bool,
    /// The host accepts an expiration time for retained notifications.
    pub expiration: bool,
    /// Numeric progress can be passed to the host.
    pub progress: bool,
}

/// A named button attached to a notification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotificationAction {
    /// Application key returned on activation.
    pub id: String,
    /// Visible button text.
    pub label: String,
    /// Input hint for an inline reply. Ordinary buttons use `None`.
    pub reply_placeholder: Option<String>,
}

/// A single-choice menu whose option IDs are independent of the displayed labels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotificationSelection {
    /// Key in the submitted inputs.
    pub id: String,
    /// Optional caption above the menu.
    pub title: Option<String>,
    /// Ordered pairs of option ID and label.
    pub options: Vec<(String, String)>,
    /// Initially selected option ID.
    pub selected: Option<String>,
}

impl NotificationSelection {
    /// Builds a menu from application IDs and visible labels.
    pub fn new(
        id: impl Into<String>,
        options: impl IntoIterator<Item = (impl Into<String>, impl Into<String>)>,
    ) -> Self {
        Self {
            id: id.into(),
            title: None,
            options: options
                .into_iter()
                .map(|(key, label)| (key.into(), label.into()))
                .collect(),
            selected: None,
        }
    }

    /// Adds a caption above the menu.
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Preselects an option by its ID.
    pub fn selected(mut self, id: impl Into<String>) -> Self {
        self.selected = Some(id.into());
        self
    }
}

/// How the host determines the time until a snoozed reminder reappears.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotificationSnooze {
    /// Use the system's default interval.
    System,
    /// Use the selected option ID as a number of minutes.
    Selection(String),
}

/// Presentation hint for Windows. Other hosts use their normal delivery policy.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NotificationScenario {
    /// Standard banner.
    #[default]
    Normal,
    /// Stays visible until acted on. Requires a button on Windows.
    Reminder,
    /// Persistent alarm with looping sound by default. Requires a button on Windows.
    Alarm,
    /// Expanded call prompt with a repeating ringtone by default.
    IncomingCall,
    /// Time-sensitive notification subject to the user's interruption settings.
    Urgent,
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
    /// A Linux theme name or file URI, Windows file URI, Android drawable name, or Web image URL.
    pub icon: Option<String>,
    /// Buttons in presentation order.
    pub actions: Vec<NotificationAction>,
    /// Menus submitted with the notification's actions.
    pub selections: Vec<NotificationSelection>,
    /// A system-managed snooze button after the application actions.
    pub snooze: Option<NotificationSnooze>,
    /// A system-managed dismiss button at the end of the button row.
    pub dismiss_button: bool,
    /// Requested presentation and sound behavior.
    pub scenario: NotificationScenario,
    /// Requests delivery without a sound.
    pub silent: bool,
    /// Lifetime from posting or scheduled delivery. Omit to use the host policy.
    pub expires_after: Option<Duration>,
    /// A percentage from 0 to 100 on hosts that support progress.
    pub progress: Option<u8>,
}

impl Notification {
    /// Uses the host's default icon and sound policy.
    pub fn new(id: impl Into<String>, title: impl Into<String>, body: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            body: body.into(),
            icon: None,
            actions: Vec::new(),
            selections: Vec::new(),
            snooze: None,
            dismiss_button: false,
            scenario: NotificationScenario::Normal,
            silent: false,
            expires_after: None,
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
            reply_placeholder: None,
        });
        self
    }

    /// Adds a text input action that delivers a [NotificationEvent::Replied].
    pub fn reply(
        mut self,
        id: impl Into<String>,
        label: impl Into<String>,
        placeholder: impl Into<String>,
    ) -> Self {
        self.actions.push(NotificationAction {
            id: id.into(),
            label: label.into(),
            reply_placeholder: Some(placeholder.into()),
        });
        self
    }

    /// Adds a menu for an action, reply or snooze button.
    pub fn selection(mut self, menu: NotificationSelection) -> Self {
        self.selections.push(menu);
        self
    }

    /// Adds a localized snooze button. Pass a menu ID whose option IDs are minutes,
    /// or `None` for the system interval. The host handles redelivery.
    pub fn snooze(mut self, menu: Option<&str>) -> Self {
        self.snooze = Some(match menu {
            Some(id) => NotificationSnooze::Selection(id.into()),
            None => NotificationSnooze::System,
        });
        self
    }

    /// Adds a localized dismiss button that closes the notification without opening the app.
    pub fn dismiss_button(mut self) -> Self {
        self.dismiss_button = true;
        self
    }

    /// Chooses the presentation hint independently of the silent flag.
    pub fn scenario(mut self, scenario: NotificationScenario) -> Self {
        self.scenario = scenario;
        self
    }

    /// Requests silent delivery when enabled.
    pub fn silent(mut self, silent: bool) -> Self {
        self.silent = silent;
        self
    }

    /// Requests expiration from notification history after the given lifetime.
    /// This does not set how long the popup stays on screen.
    pub fn expires_after(mut self, lifetime: Duration) -> Self {
        self.expires_after = Some(lifetime);
        self
    }

    /// Sets the progress hint in percent.
    pub fn progress(mut self, percent: u8) -> Self {
        self.progress = Some(percent);
        self
    }

    /// Checks content and requested interactions against the connected host.
    pub fn validate(&self, capabilities: NotificationCapabilities) -> Result<()> {
        ensure!(
            !self.id.trim().is_empty() && !self.title.trim().is_empty(),
            "notifications require an ID and title"
        );
        ensure!(
            self.actions.is_empty() || capabilities.actions,
            "notification service does not support actions"
        );
        if let Some(lifetime) = self.expires_after {
            ensure!(
                capabilities.expiration,
                "notification service does not support expiration"
            );
            ensure!(
                !lifetime.is_zero(),
                "notification lifetime must be positive"
            );
        }
        let mut ids = HashSet::new();
        for action in &self.actions {
            ensure!(
                action.reply_placeholder.is_none() || capabilities.inline_reply,
                "notification service does not support inline replies"
            );
            ensure!(
                !action.id.trim().is_empty()
                    && action.id != "default"
                    && ids.insert(&action.id)
                    && !action.label.trim().is_empty(),
                "notification actions require unique non-default IDs and nonempty labels"
            );
        }
        ensure!(
            capabilities.reminder_actions || (self.snooze.is_none() && !self.dismiss_button),
            "notification service does not support system reminder actions"
        );
        let snooze_menu = if let Some(NotificationSnooze::Selection(id)) = &self.snooze {
            let menu = self
                .selections
                .iter()
                .find(|menu| menu.id == *id)
                .ok_or_else(|| anyhow::anyhow!("unknown snooze menu: {id}"))?;
            ensure!(
                menu.options
                    .iter()
                    .all(|(value, _)| value.bytes().all(|b| b.is_ascii_digit())
                        && value.parse::<u32>().is_ok()),
                "snooze option IDs must be whole minutes"
            );
            Some(id)
        } else {
            None
        };
        if !self.selections.is_empty() {
            ensure!(
                capabilities.selection,
                "notification service does not support selection menus"
            );
            let mut inputs: HashSet<_> = self
                .actions
                .iter()
                .filter(|action| action.reply_placeholder.is_some())
                .map(|action| &action.id)
                .collect();
            for menu in &self.selections {
                ensure!(
                    !self.actions.is_empty() || snooze_menu == Some(&menu.id),
                    "notification selections require a submit action"
                );
                ensure!(
                    !menu.id.trim().is_empty() && inputs.insert(&menu.id),
                    "notification inputs require unique nonempty IDs"
                );
                ensure!(
                    !menu.options.is_empty(),
                    "notification selection requires options"
                );
                let mut options = HashSet::new();
                for (id, label) in &menu.options {
                    ensure!(
                        !id.trim().is_empty() && options.insert(id) && !label.trim().is_empty(),
                        "notification options require unique IDs and nonempty labels"
                    );
                }
                ensure!(
                    menu.selected.as_ref().is_none_or(|id| options.contains(id)),
                    "unknown default notification option"
                );
            }
        }
        if let Some(percent) = self.progress {
            ensure!(percent <= 100, "notification progress exceeds 100");
            ensure!(
                capabilities.progress,
                "notification service does not support progress"
            );
        }
        Ok(())
    }
}

/// Why the host closed a notification.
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

/// System responses keyed by the original group and notification ID.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotificationEvent {
    /// Text submitted directly from a notification.
    Replied {
        /// The application group, or `None` for an ungrouped notification.
        group: Option<String>,
        /// The ID passed to Notification::new.
        id: String,
        /// The reply button's ID.
        action: String,
        /// The submitted text, including whitespace.
        text: String,
        /// Other submitted fields keyed by input ID. Menus return option IDs.
        inputs: BTreeMap<String, String>,
    },
    /// The user opened the item or selected a button.
    Activated {
        /// The application group, or `None` for an ungrouped notification.
        group: Option<String>,
        /// The ID passed to Notification::new.
        id: String,
        /// None for a click on the notification itself.
        action: Option<String>,
        /// A single-use token supplied by desktops that support window activation.
        activation_token: Option<String>,
        /// Submitted fields keyed by input ID. Menus return option IDs.
        inputs: BTreeMap<String, String>,
    },
    /// The host rejected a notification after accepting the request.
    Failed {
        /// The application group, or `None` for an ungrouped notification.
        group: Option<String>,
        /// The ID passed to Notification::new.
        id: String,
        /// Failure reported by the host.
        message: String,
    },
    /// The host closed an active item.
    Closed {
        /// The application group, or `None` for an ungrouped notification.
        group: Option<String>,
        /// The ID passed to Notification::new.
        id: String,
        /// Reason supplied by the desktop.
        reason: NotificationCloseReason,
    },
}
