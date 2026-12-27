use anyhow::{Result, anyhow, bail, ensure};
use js_sys::{Array, Function, Promise};
use solor::platform::{
    Notification, NotificationCapabilities, NotificationCloseReason, NotificationEvent,
    NotificationOptions, NotificationPermission,
};
use std::rc::Rc;
use wasm_bindgen::{JsCast, JsValue, prelude::*};
use wasm_bindgen_futures::JsFuture;

#[wasm_bindgen(module = "/src/notifications.js")]
extern "C" {
    #[wasm_bindgen(catch)]
    fn connect_notifications(
        app: &str,
        name: &str,
        icon: Option<&str>,
        worker: Option<&str>,
    ) -> Result<Promise, JsValue>;
    #[wasm_bindgen(catch)]
    fn listen_notifications(center: &JsValue, callback: &Function) -> Result<usize, JsValue>;
    fn disconnect_notifications(center: &JsValue);
    fn notification_permission() -> String;
    #[wasm_bindgen(catch)]
    fn ask_notifications() -> Result<Promise, JsValue>;
    #[wasm_bindgen(catch)]
    fn post_notification(
        center: &JsValue,
        id: &str,
        title: &str,
        body: &str,
        icon: Option<&str>,
        buttons: &Array,
        silent: bool,
    ) -> Result<Promise, JsValue>;
    #[wasm_bindgen(catch)]
    fn withdraw_notification(center: &JsValue, id: &str) -> Result<Promise, JsValue>;
}

fn error(value: JsValue) -> anyhow::Error {
    anyhow!("browser notifications: {value:?}")
}

fn permission(value: &str) -> Result<NotificationPermission> {
    match value {
        "granted" => Ok(NotificationPermission::Granted),
        "denied" => Ok(NotificationPermission::Denied),
        "default" => Ok(NotificationPermission::NotDetermined),
        _ => bail!("unexpected browser permission {value}"),
    }
}

struct Service {
    host: JsValue,
    max_actions: usize,
    worker: bool,
    events: async_channel::Receiver<NotificationEvent>,
    _callback: Closure<dyn FnMut(String, String, String)>,
}

impl Drop for Service {
    fn drop(&mut self) {
        disconnect_notifications(&self.host);
    }
}

/// Browser notifications scoped by application ID and origin.
#[derive(Clone)]
pub struct NotificationCenter(Rc<Service>);

impl NotificationCenter {
    /// Uses page notifications unless a same-origin service worker is configured.
    pub async fn new(options: NotificationOptions) -> Result<Self> {
        options.validate()?;
        let worker = options.web_service_worker.as_deref();
        let host = connect_notifications(
            &options.app_id,
            &options.app_name,
            options.app_icon.as_deref(),
            worker,
        )
        .map_err(error)?;
        let host = JsFuture::from(host).await.map_err(error)?;
        let (tx, events) = async_channel::bounded(64);
        let callback = Closure::new(move |kind: String, id: String, value: String| {
            let event = match kind.as_str() {
                "activated" => NotificationEvent::Activated {
                    group: None,
                    id,
                    action: (!value.is_empty()).then_some(value),
                    activation_token: None,
                    inputs: Default::default(),
                },
                "closed" => NotificationEvent::Closed {
                    group: None,
                    id,
                    reason: if value == "dismissed" {
                        NotificationCloseReason::Dismissed
                    } else {
                        NotificationCloseReason::Unknown
                    },
                },
                "failed" => NotificationEvent::Failed {
                    group: None,
                    id,
                    message: value,
                },
                _ => return,
            };
            if tx.try_send(event).is_err() {
                log::warn!("notification response queue full");
            }
        });
        let max_actions =
            listen_notifications(&host, callback.as_ref().unchecked_ref()).map_err(error)?;
        Ok(Self(Rc::new(Service {
            host,
            max_actions,
            worker: worker.is_some(),
            events,
            _callback: callback,
        })))
    }

    /// Buttons require both a registered worker and browser action support.
    pub fn capabilities(&self) -> NotificationCapabilities {
        NotificationCapabilities {
            actions: self.0.max_actions > 0,
            inline_reply: false,
            selection: false,
            reminder_actions: false,
            expiration: false,
            body: true,
            persistence: self.0.worker,
            progress: false,
        }
    }

    /// Reads the current origin's permission without prompting.
    pub fn permission(&self) -> Result<NotificationPermission> {
        permission(&notification_permission())
    }

    /// Call during a user gesture, then await the returned future in a foreground task.
    pub fn request_permission(
        &self,
    ) -> impl Future<Output = Result<NotificationPermission>> + 'static {
        let request = ask_notifications().map(JsFuture::from).map_err(error);
        async move {
            let result = request?.await.map_err(error)?;
            permission(&result.as_string().unwrap_or_default())
        }
    }

    /// Posts or replaces the item with the same application ID and notification ID.
    pub async fn show(&self, note: Notification) -> Result<()> {
        note.validate(self.capabilities())?;
        ensure!(
            note.actions.len() <= self.0.max_actions,
            "browser supports at most {} notification actions",
            self.0.max_actions
        );
        let buttons = Array::new();
        for action in note.actions {
            buttons.push(&JsValue::from_str(&action.id));
            buttons.push(&JsValue::from_str(&action.label));
        }
        JsFuture::from(
            post_notification(
                &self.0.host,
                &note.id,
                &note.title,
                &note.body,
                note.icon.as_deref(),
                &buttons,
                note.silent,
            )
            .map_err(error)?,
        )
        .await
        .map_err(error)?;
        Ok(())
    }

    /// Closes notifications with this application's tag.
    pub async fn remove(&self, id: &str) -> Result<()> {
        JsFuture::from(withdraw_notification(&self.0.host, id).map_err(error)?)
            .await
            .map_err(error)?;
        Ok(())
    }

    /// Receives the next activation, dismissal or asynchronous browser failure.
    pub async fn next_event(&self) -> Option<NotificationEvent> {
        self.0.events.recv().await.ok()
    }
}
