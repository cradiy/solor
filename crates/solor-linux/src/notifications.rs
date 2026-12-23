//! Desktop notification delivery on the session bus.
use anyhow::{Context, Result, ensure};
use async_lock::Mutex;
use futures_lite::{StreamExt, future};
use solor::platform::{
    Notification, NotificationCapabilities, NotificationCloseReason, NotificationEvent,
    NotificationOptions,
};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::Duration,
};
use zbus::{Message, Proxy, zvariant::Value};

const SERVICE: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";

struct Active {
    native: u32,
    token: Option<String>,
}

type Items = HashMap<String, Active>;

struct Service {
    proxy: Proxy<'static>,
    options: NotificationOptions,
    capabilities: NotificationCapabilities,
    markup: bool,
    items: Arc<Mutex<Items>>,
    events: async_channel::Receiver<NotificationEvent>,
    _listener: zbus::Task<()>,
}

/// Shares one connection and its notification IDs across callers.
#[derive(Clone)]
pub struct NotificationCenter(Arc<Service>);

impl NotificationCenter {
    /// Connects to one instance of the session notification daemon.
    pub async fn new(options: NotificationOptions) -> Result<Self> {
        ensure!(
            !options.app_id.trim().is_empty() && !options.app_name.trim().is_empty(),
            "notification application identity is empty"
        );
        let connection = zbus::connection::Builder::session()?
            .method_timeout(Duration::from_secs(5))
            .build()
            .await?;
        let service = Proxy::new(&connection, SERVICE, PATH, SERVICE).await?;
        let reply = service
            .call_method("GetCapabilities", &())
            .await
            .context("query desktop notification service")?;
        let features: Vec<String> = reply.body().deserialize()?;
        let has = |name: &str| features.iter().any(|feature| feature == name);
        let capabilities = NotificationCapabilities {
            actions: has("actions"),
            body: has("body"),
            persistence: has("persistence"),
        };

        // A restarted daemon may assign the same numeric IDs to other applications.
        let owner = reply
            .header()
            .sender()
            .context("missing notification service owner")?
            .to_string();
        let proxy = Proxy::new_owned(connection, owner.clone(), PATH, SERVICE).await?;
        let mut owners = service.receive_owner_changed().await?;
        let mut signals = proxy.receive_all_signals().await?;
        let bus = zbus::fdo::DBusProxy::new(proxy.connection()).await?;
        ensure!(
            bus.get_name_owner(SERVICE.try_into()?).await?.as_str() == owner,
            "notification service changed during connection"
        );

        let items = Arc::new(Mutex::new(Items::new()));
        let active = items.clone();
        let (send, events) = async_channel::bounded(64);
        let listener = proxy.connection().executor().spawn(
            async move {
                future::race(
                    async {
                        owners.next().await;
                    },
                    async {
                        while let Some(message) = signals.next().await {
                            let event = handle_signal(&mut *active.lock().await, message);
                            if let Some(event) = event
                                && let Err(async_channel::TrySendError::Full(_)) =
                                    send.try_send(event)
                            {
                                log::warn!("notification response queue full");
                            }
                        }
                    },
                )
                .await;
            },
            "solor notifications",
        );
        Ok(Self(Arc::new(Service {
            proxy,
            options,
            capabilities,
            markup: has("body-markup"),
            items,
            events,
            _listener: listener,
        })))
    }

    /// Reports the features advertised at connection time.
    pub fn capabilities(&self) -> NotificationCapabilities {
        self.0.capabilities
    }

    /// Posts or replaces an item with an application-defined ID.
    pub async fn show(&self, notification: Notification) -> Result<()> {
        let service = &self.0;
        let Notification {
            id,
            title,
            mut body,
            icon,
            actions,
            silent,
            progress,
        } = notification;
        ensure!(
            !id.trim().is_empty() && !title.trim().is_empty(),
            "notifications require an ID and title"
        );
        ensure!(
            actions.is_empty() || service.capabilities.actions,
            "desktop notification service does not support actions"
        );
        let mut buttons = Vec::new();
        if service.capabilities.actions {
            buttons.extend(["default".to_owned(), "Open".to_owned()]);
            let mut ids = HashSet::new();
            for action in &actions {
                ensure!(
                    !action.id.trim().is_empty()
                        && action.id != "default"
                        && ids.insert(&action.id)
                        && !action.label.trim().is_empty(),
                    "notification actions require unique non-default IDs and nonempty labels"
                );
            }
            for action in actions {
                buttons.extend([action.id, action.label]);
            }
        }
        let mut hints = HashMap::new();
        hints.insert(
            "desktop-entry",
            Value::from(service.options.app_id.as_str()),
        );
        if silent {
            hints.insert("suppress-sound", Value::from(true));
        }
        if let Some(percent) = progress {
            ensure!(percent <= 100, "notification progress exceeds 100");
            hints.insert("value", Value::from(i32::from(percent)));
        }
        if service.markup {
            body = body
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;");
        }
        let icon = icon.as_deref().unwrap_or(&service.options.app_id);
        // Serialize replacements and keep immediate responses behind the ID assignment.
        let mut items = service.items.lock().await;
        ensure!(
            !service.events.is_closed(),
            "notification service disconnected"
        );
        let replaces = items.get(&id).map_or(0, |item| item.native);
        let native: u32 = service
            .proxy
            .call(
                "Notify",
                &(
                    &service.options.app_name,
                    replaces,
                    icon,
                    title,
                    body,
                    buttons,
                    hints,
                    -1i32,
                ),
            )
            .await?;
        ensure!(native != 0, "invalid notification ID from desktop");
        items.insert(
            id,
            Active {
                native,
                token: None,
            },
        );
        Ok(())
    }

    /// Withdraws the item and forgets its native ID.
    pub async fn remove(&self, id: &str) -> Result<()> {
        let mut items = self.0.items.lock().await;
        if let Some(item) = items.get(id) {
            ensure!(
                !self.0.events.is_closed(),
                "notification service disconnected"
            );
            self.0
                .proxy
                .call::<_, _, ()>("CloseNotification", &(item.native,))
                .await?;
            items.remove(id);
        }
        Ok(())
    }

    /// Returns the next desktop response or None when the daemon disconnects.
    pub async fn next_event(&self) -> Option<NotificationEvent> {
        self.0.events.recv().await.ok()
    }
}

fn handle_signal(items: &mut Items, message: Message) -> Option<NotificationEvent> {
    let body = message.body();
    match message.header().member()?.as_str() {
        "ActivationToken" => {
            let (native, token) = body.deserialize::<(u32, String)>().ok()?;
            items.values_mut().find(|item| item.native == native)?.token = Some(token);
            None
        }
        "ActionInvoked" => {
            let (native, action) = body.deserialize::<(u32, String)>().ok()?;
            let (id, item) = items.iter_mut().find(|(_, item)| item.native == native)?;
            Some(NotificationEvent::Activated {
                id: id.clone(),
                action: (action != "default").then_some(action),
                activation_token: item.token.take(),
            })
        }
        "NotificationClosed" => {
            let (native, reason) = body.deserialize::<(u32, u32)>().ok()?;
            let id = items
                .iter()
                .find(|(_, item)| item.native == native)?
                .0
                .clone();
            items.remove(&id);
            Some(NotificationEvent::Closed {
                id,
                reason: match reason {
                    1 => NotificationCloseReason::Expired,
                    2 => NotificationCloseReason::Dismissed,
                    3 => NotificationCloseReason::Removed,
                    _ => NotificationCloseReason::Unknown,
                },
            })
        }
        _ => None,
    }
}
