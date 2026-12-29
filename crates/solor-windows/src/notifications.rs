//! WinRT toasts with activation delivered to the running application's UI thread.
mod activation;
mod schedule;

pub use activation::WindowsNotificationRegistration;

use std::{
    collections::HashMap,
    rc::Rc,
    sync::{Arc, Mutex},
};

use anyhow::{Context, Result, ensure};
use async_channel::{Receiver, Sender};
use solor::platform::{
    Notification, NotificationCapabilities, NotificationCloseReason, NotificationEvent,
    NotificationOptions, NotificationPermission, NotificationScenario, NotificationSnooze,
};
use uuid::Uuid;
use windows::{
    Data::Xml::Dom::{XmlDocument, XmlElement, XmlLoadSettings},
    Foundation::TypedEventHandler,
    UI::Notifications::{
        NotificationData, NotificationSetting, NotificationUpdateResult, ToastDismissalReason,
        ToastDismissedEventArgs, ToastFailedEventArgs, ToastNotification, ToastNotificationManager,
        ToastNotifier,
    },
    core::{GUID, HSTRING, Interface, Ref, h},
};

/// A Windows notification identity shared by all clones on the UI thread.
#[derive(Clone)]
pub struct NotificationCenter {
    service: Rc<Service>,
    group: Option<Arc<str>>,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct Key {
    group: Option<Arc<str>>,
    id: String,
}

impl Key {
    fn closed(&self, reason: NotificationCloseReason) -> NotificationEvent {
        NotificationEvent::Closed {
            group: self.group.as_deref().map(String::from),
            id: self.id.clone(),
            reason,
        }
    }
}

struct Service {
    registration: WindowsNotificationRegistration,
    app_id: HSTRING,
    icon: Option<String>,
    responses: Arc<Responses>,
    events: Receiver<NotificationEvent>,
}

struct Responses {
    active: Mutex<HashMap<Key, Entry>>,
    send: Sender<NotificationEvent>,
}

impl Responses {
    fn replace(&self, key: Key, entry: Entry) -> Option<Entry> {
        self.active
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key, entry)
    }

    // Release WinRT subscriptions outside the lock. A late callback for an older
    // toast must never detach its replacement.
    fn take(&self, key: &Key, instance: Option<Uuid>) -> Option<Entry> {
        let mut active = self.active.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(instance) = instance
            && active.get(key)?.instance != instance
        {
            return None;
        }
        active.remove(key)
    }

    fn send(&self, event: NotificationEvent) {
        if let Err(async_channel::TrySendError::Full(_)) = self.send.try_send(event) {
            log::warn!("Notification response queue full");
        }
    }
}

impl NotificationCenter {
    /// Connect on the running Windows UI thread and retain one center per application ID.
    pub async fn new(options: NotificationOptions) -> Result<Self> {
        let (send, events) = async_channel::bounded(64);
        let responses = Arc::new(Responses {
            send,
            active: Mutex::default(),
        });
        let registration = WindowsNotificationRegistration::register(&options, {
            let responses = responses.clone();
            move |args, fields| activation::dispatch(&responses, args, fields)
        })?;
        let app_id = HSTRING::from(options.app_id);
        Ok(Self {
            service: Rc::new(Service {
                registration,
                app_id,
                icon: options.app_icon,
                responses,
                events,
            }),
            group: None,
        })
    }

    /// Scopes notification IDs to a named group. Clones and groups share the
    /// application's registration and event queue. Group names are absolute.
    pub fn group(&self, name: &str) -> Self {
        Self {
            service: self.service.clone(),
            group: Some(name.into()),
        }
    }

    fn key(&self, id: &str) -> Key {
        Key {
            group: self.group.clone(),
            id: id.into(),
        }
    }

    fn named_group(&self) -> Result<&str> {
        self.group
            .as_deref()
            .context("select a notification group before bulk removal")
    }

    fn identity(&self, id: &str) -> (HSTRING, HSTRING) {
        let key = Uuid::new_v5(&Uuid::NAMESPACE_URL, id.as_bytes())
            .simple()
            .to_string();
        let group = match self.group.as_deref() {
            Some(name) => native_group(name),
            None => HSTRING::from(&key[16..]),
        };
        (HSTRING::from(&key[..16]), group)
    }

    /// Windows allows up to five buttons, including replies.
    pub fn capabilities(&self) -> NotificationCapabilities {
        NotificationCapabilities {
            actions: true,
            inline_reply: true,
            selection: true,
            reminder_actions: true,
            expiration: true,
            body: true,
            persistence: true,
            progress: true,
        }
    }

    fn setting(&self) -> Result<Option<NotificationSetting>> {
        match self.windows_notifier().Setting() {
            Ok(setting) => Ok(Some(setting)),
            // A new desktop identity can post before it has a Settings entry.
            Err(error)
                if error.code() == windows::Win32::Foundation::ERROR_NOT_FOUND.to_hresult() =>
            {
                Ok(None)
            }
            Err(error) => Err(error).context("read notification settings"),
        }
    }

    /// Reads the current Windows notification settings for this application.
    pub fn permission(&self) -> Result<NotificationPermission> {
        Ok(match self.setting()? {
            None | Some(NotificationSetting::Enabled) => NotificationPermission::Granted,
            Some(_) => NotificationPermission::Denied,
        })
    }

    /// Windows manages authorization in Settings.
    pub fn request_permission(
        &self,
    ) -> impl Future<Output = Result<NotificationPermission>> + 'static {
        std::future::ready(self.permission())
    }

    fn validate(&self, note: &Notification) -> Result<()> {
        note.validate(self.capabilities())?;
        let buttons = note.actions.len()
            + usize::from(note.snooze.is_some())
            + usize::from(note.dismiss_button);
        ensure!(
            buttons <= 5,
            "Windows notifications support at most five buttons"
        );
        let replies = note
            .actions
            .iter()
            .filter(|a| a.reply_placeholder.is_some())
            .count();
        ensure!(
            note.selections.len() + replies <= 5,
            "Windows notifications support at most five inputs"
        );
        ensure!(
            note.selections.iter().all(|menu| menu.options.len() <= 5),
            "Windows notification menus support at most five options each"
        );
        ensure!(
            !matches!(
                note.scenario,
                NotificationScenario::Reminder | NotificationScenario::Alarm
            ) || buttons > 0,
            "Windows reminders and alarms require at least one button"
        );
        Ok(())
    }

    /// Posts or replaces the notification with this ID.
    pub async fn show(&self, note: Notification) -> Result<()> {
        self.validate(&note)?;
        let content = xml(&note, self.service.icon.as_deref(), true);
        self.show_xml_with(&note.id, &content, |toast| {
            if let Some(lifetime) = note.expires_after {
                toast
                    .SetExpirationTime(&schedule::expiration(jiff::Timestamp::now(), lifetime)?)?;
            }
            if let Some(percent) = note.progress {
                toast.SetData(&progress_data(percent, &note.body)?)?;
            }
            Ok(())
        })
        .await
    }

    /// Updates a notification posted with `Notification::progress` without sending
    /// another banner. Returns false if the item has left Notification Center.
    pub async fn update_progress(&self, id: &str, percent: u8, status: &str) -> Result<bool> {
        ensure!(percent <= 100, "notification progress exceeds 100");
        self.update_data(id, &progress_data(percent, status)?).await
    }

    /// Updates bound fields in a toast using its Solor ID. Windows reports whether
    /// the item exists, even if its XML does not reference the supplied keys.
    pub async fn update_data(&self, id: &str, data: &NotificationData) -> Result<bool> {
        let (tag, group) = self.identity(id);
        match self
            .windows_notifier()
            .UpdateWithTagAndGroup(data, &tag, &group)?
        {
            NotificationUpdateResult::Succeeded => Ok(true),
            NotificationUpdateResult::NotificationNotFound => Ok(false),
            result => anyhow::bail!("Windows notification update failed: {result:?}"),
        }
    }

    /// Access the WinRT notifier for this application, e.g. to manage scheduled toasts.
    /// Direct submissions bypass Solor tracking and action routing.
    pub fn windows_notifier(&self) -> &ToastNotifier {
        self.service.registration.notifier()
    }

    /// Posts Windows toast XML under the same ID namespace as [Self::show].
    /// App launch and button arguments become action IDs. An empty launch is the
    /// default activation. A button's `hint-inputId` selects the reply field.
    pub async fn show_xml(&self, id: &str, xml: &str) -> Result<()> {
        self.show_xml_with(id, xml, |_| Ok(())).await
    }

    /// Configures a native toast before posting. Solor owns its tag, group and
    /// app activation arguments. System and protocol actions pass through unchanged.
    pub async fn show_xml_with(
        &self,
        id: &str,
        xml: &str,
        configure: impl FnOnce(&ToastNotification) -> Result<()>,
    ) -> Result<()> {
        let (document, instance) = self.document(id, xml)?;
        let toast = ToastNotification::CreateToastNotification(&document)?;
        configure(&toast)?;
        let (tag, group) = self.identity(id);
        toast.SetTag(&tag)?;
        toast.SetGroup(&group)?;
        let responses = &self.service.responses;
        let key = self.key(id);
        let entry = Entry::new(toast.clone(), &key, instance, responses)?;
        let previous = responses.replace(key.clone(), entry);
        if let Err(error) = self.windows_notifier().Show(&toast) {
            responses.take(&key, Some(instance));
            if let Some(previous) = previous {
                responses.replace(key, previous);
            }
            return Err(error).context("show Windows notification");
        }
        Ok(())
    }

    fn document(&self, id: &str, xml: &str) -> Result<(XmlDocument, Uuid)> {
        ensure!(
            !id.trim().is_empty() && !id.contains('\0'),
            "invalid Windows notification ID"
        );
        ensure!(
            self.permission()? == NotificationPermission::Granted,
            "notifications are disabled in Windows settings"
        );
        let instance = Uuid::from_u128(GUID::new()?.to_u128());
        let document = XmlDocument::new()?;
        let settings = XmlLoadSettings::new()?;
        settings.SetProhibitDtd(true)?;
        settings.SetResolveExternals(false)?;
        document
            .LoadXmlWithSettings(&HSTRING::from(xml), &settings)
            .context("parse notification content")?;
        route_actions(&document, instance, self.group.as_deref(), id)?;
        Ok((document, instance))
    }

    /// Checks whether Windows still lists this ID in Notification Center.
    /// This is independent of banner visibility and pending delivery.
    pub async fn is_in_history(&self, id: &str) -> Result<bool> {
        let (tag, group) = self.identity(id);
        let history =
            ToastNotificationManager::History()?.GetHistoryWithId(&self.service.app_id)?;
        for index in 0..history.Size()? {
            let toast = history.GetAt(index)?;
            if toast.Tag()? == tag && toast.Group()? == group {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Removes the popup and its entry in Notification Center.
    pub async fn remove(&self, id: &str) -> Result<()> {
        let (tag, group) = self.identity(id);
        ToastNotificationManager::History()?.RemoveGroupedTagWithId(
            &tag,
            &group,
            &self.service.app_id,
        )?;
        let key = self.key(id);
        if self.service.responses.take(&key, None).is_some() {
            self.service
                .responses
                .send(key.closed(NotificationCloseReason::Removed));
        }
        Ok(())
    }

    /// Withdraws delivered notifications in this named group, leaving scheduled deliveries intact.
    pub async fn remove_all(&self) -> Result<()> {
        let name = self.named_group()?;
        ToastNotificationManager::History()?
            .RemoveGroupWithId(&native_group(name), &self.service.app_id)?;
        let responses = &self.service.responses;
        let removed: Vec<_> = responses
            .active
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .extract_if(|key, _| key.group.as_deref() == Some(name))
            .collect();
        for (key, _entry) in removed {
            responses.send(key.closed(NotificationCloseReason::Removed));
        }
        Ok(())
    }

    /// Receives responses for all groups. Consume once per application and route by group and ID.
    pub async fn next_event(&self) -> Option<NotificationEvent> {
        self.service.events.recv().await.ok()
    }
}

fn native_group(name: &str) -> HSTRING {
    // The non-hex prefix keeps bulk removal separate from all ungrouped IDs.
    let key = Uuid::new_v5(&Uuid::NAMESPACE_URL, name.as_bytes())
        .simple()
        .to_string();
    HSTRING::from(format!("g{}", &key[..15]))
}

struct Entry {
    toast: ToastNotification,
    dismissed: i64,
    failed: Option<i64>,
    instance: Uuid,
}

impl Entry {
    fn new(
        toast: ToastNotification,
        key: &Key,
        instance: Uuid,
        responses: &Arc<Responses>,
    ) -> Result<Self> {
        let listen = || {
            let responses = Arc::downgrade(responses);
            move |key: &Key, event: NotificationEvent| {
                if let Some(responses) = responses.upgrade()
                    && responses.take(key, Some(instance)).is_some()
                {
                    responses.send(event);
                }
            }
        };
        let dismissed = toast.Dismissed(&TypedEventHandler::new({
            let (key, emit) = (key.clone(), listen());
            move |_, args: Ref<'_, ToastDismissedEventArgs>| {
                let reason = match args.ok()?.Reason()? {
                    ToastDismissalReason::UserCanceled => NotificationCloseReason::Dismissed,
                    ToastDismissalReason::TimedOut => NotificationCloseReason::Expired,
                    ToastDismissalReason::ApplicationHidden => NotificationCloseReason::Removed,
                    _ => NotificationCloseReason::Unknown,
                };
                emit(&key, key.closed(reason));
                Ok(())
            }
        }))?;
        let mut entry = Self {
            toast,
            dismissed,
            failed: None,
            instance,
        };
        entry.failed = Some(entry.toast.Failed(&TypedEventHandler::new({
            let (key, emit) = (key.clone(), listen());
            move |_, args: Ref<'_, ToastFailedEventArgs>| {
                let message = args.ok()?.ErrorCode()?.message();
                emit(
                    &key,
                    NotificationEvent::Failed {
                        group: key.group.as_deref().map(String::from),
                        id: key.id.clone(),
                        message,
                    },
                );
                Ok(())
            }
        }))?);
        Ok(entry)
    }
}

impl Drop for Entry {
    fn drop(&mut self) {
        let _ = self.toast.RemoveDismissed(self.dismissed);
        if let Some(token) = self.failed {
            let _ = self.toast.RemoveFailed(token);
        }
    }
}

fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\r', "&#13;")
        .replace('\n', "&#10;")
        .replace('\t', "&#9;")
}

fn route_actions(
    document: &XmlDocument,
    instance: Uuid,
    group: Option<&str>,
    id: &str,
) -> Result<()> {
    let root = document.DocumentElement()?;
    ensure!(root.TagName()? == "toast", "expected a toast root element");
    let inputs = root.GetElementsByTagName(h!("input"))?;
    let mut text_inputs = Vec::new();
    for index in 0..inputs.Length()? {
        let input = inputs.Item(index)?.cast::<XmlElement>()?;
        if input.GetAttribute(h!("type"))? == "text" {
            text_inputs.push(input.GetAttribute(h!("id"))?);
        }
    }
    let prefix = match group {
        Some(name) => {
            ensure!(!name.contains('\0'), "notification group contains NUL");
            format!("g{}:{name}{instance}", name.len())
        }
        None => instance.to_string(),
    };
    let route = |element: &XmlElement, attribute: &HSTRING| -> Result<()> {
        let kind = element.GetAttribute(h!("activationType"))?;
        if kind == "protocol" || kind == "system" {
            return Ok(());
        }
        let action = element.GetAttribute(attribute)?;
        let hint = element.GetAttribute(h!("hint-inputId"))?;
        let input = if text_inputs.contains(&hint) {
            hint.to_string()
        } else {
            String::new()
        };
        // Lengths in UTF-8 bytes let each field contain arbitrary delimiters.
        let args = format!("{prefix}:{}:{}:{id}{input}{action}", id.len(), input.len());
        element.SetAttribute(attribute, &HSTRING::from(args))?;
        Ok(())
    };
    route(&root, h!("launch"))?;
    for tag in [h!("action"), h!("header")] {
        let elements = root.GetElementsByTagName(tag)?;
        for index in 0..elements.Length()? {
            route(&elements.Item(index)?.cast()?, h!("arguments"))?;
        }
    }
    Ok(())
}

fn progress_data(percent: u8, status: &str) -> Result<NotificationData> {
    let data = NotificationData::new()?;
    let values = data.Values()?;
    values.Insert(
        h!("value"),
        &HSTRING::from((f64::from(percent) / 100.).to_string()),
    )?;
    values.Insert(h!("label"), &HSTRING::from(format!("{percent}%")))?;
    values.Insert(h!("status"), &HSTRING::from(status))?;
    Ok(data)
}

fn xml(note: &Notification, icon: Option<&str>, bind_progress: bool) -> String {
    let scenario = match note.scenario {
        NotificationScenario::Normal => "",
        NotificationScenario::Reminder => r#" scenario="reminder""#,
        NotificationScenario::Alarm => r#" scenario="alarm""#,
        NotificationScenario::IncomingCall => r#" scenario="incomingCall""#,
        NotificationScenario::Urgent => r#" scenario="urgent""#,
    };
    let mut xml = format!(
        r#"<toast{scenario}><visual><binding template="ToastGeneric"><text>{}</text>"#,
        escape(&note.title)
    );
    if note.progress.is_none() && !note.body.is_empty() {
        xml.push_str(&format!("<text>{}</text>", escape(&note.body)));
    }
    if let Some(icon) = note.icon.as_deref().or(icon) {
        xml.push_str(&format!(
            r#"<image placement="appLogoOverride" src="{}"/>"#,
            escape(icon)
        ));
    }
    if let Some(percent) = note.progress {
        if bind_progress {
            xml.push_str(
                r#"<progress value="{value}" valueStringOverride="{label}" status="{status}"/>"#,
            );
        } else {
            xml.push_str(&format!(
                r#"<progress value="{}" valueStringOverride="{percent}%" status="{}"/>"#,
                f64::from(percent) / 100.,
                escape(&note.body)
            ));
        }
    }
    xml.push_str("</binding></visual>");
    if !note.actions.is_empty() || note.snooze.is_some() || note.dismiss_button {
        xml.push_str("<actions>");
        for menu in &note.selections {
            xml.push_str(&format!(
                r#"<input type="selection" id="{}""#,
                escape(&menu.id)
            ));
            if let Some(title) = &menu.title {
                xml.push_str(&format!(r#" title="{}""#, escape(title)));
            }
            if let Some(selected) = &menu.selected {
                xml.push_str(&format!(r#" defaultInput="{}""#, escape(selected)));
            }
            xml.push('>');
            for (id, label) in &menu.options {
                xml.push_str(&format!(
                    r#"<selection id="{}" content="{}"/>"#,
                    escape(id),
                    escape(label)
                ));
            }
            xml.push_str("</input>");
        }
        for action in &note.actions {
            if let Some(hint) = &action.reply_placeholder {
                xml.push_str(&format!(
                    r#"<input id="{}" type="text" placeHolderContent="{}"/>"#,
                    escape(&action.id),
                    escape(hint)
                ));
            }
        }
        for action in &note.actions {
            let id = escape(&action.id);
            let input = if action.reply_placeholder.is_some() {
                format!(r#" hint-inputId="{id}""#)
            } else {
                String::new()
            };
            let label = escape(&action.label);
            xml.push_str(&format!(
                r#"<action content="{label}" arguments="{id}" activationType="foreground"{input}/>"#
            ));
        }
        if let Some(snooze) = &note.snooze {
            xml.push_str(r#"<action activationType="system" arguments="snooze" content="""#);
            if let NotificationSnooze::Selection(id) = snooze {
                xml.push_str(&format!(r#" hint-inputId="{}""#, escape(id)));
            }
            xml.push_str("/>");
        }
        if note.dismiss_button {
            xml.push_str(r#"<action activationType="system" arguments="dismiss" content=""/>"#);
        }
        xml.push_str("</actions>");
    }
    if note.silent {
        xml.push_str(r#"<audio silent="true"/>"#);
    }
    xml.push_str("</toast>");
    xml
}
