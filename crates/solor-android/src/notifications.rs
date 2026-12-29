//! Android notification channels tied to the current Activity.
use super::{WindowLife, bridge, request_permissions, services};
use anyhow::{Context, Result, ensure};
use jni::{
    JNIEnv,
    objects::{JClass, JObject, JString, JValue},
    sys::jboolean,
};
use solor::platform::{
    Notification, NotificationCapabilities, NotificationCloseReason, NotificationEvent,
    NotificationOptions, NotificationPermission,
};
use std::{
    cell::RefCell,
    collections::HashMap,
    rc::{Rc, Weak},
};

const EVENT_CAPACITY: usize = 64;

#[derive(Default)]
pub(super) struct Channels {
    listeners: RefCell<HashMap<String, async_channel::Sender<NotificationEvent>>>,
    pending: RefCell<Vec<(String, NotificationEvent)>>,
}

impl Channels {
    pub(super) fn close(&self) {
        self.listeners.borrow_mut().clear();
        self.pending.borrow_mut().clear();
    }

    fn dispatch(&self, channel: String, event: NotificationEvent) {
        if let Some(listener) = self.listeners.borrow().get(&channel) {
            if listener.len() >= EVENT_CAPACITY || listener.try_send(event).is_err() {
                log::warn!("notification response queue full");
            }
        } else if matches!(event, NotificationEvent::Activated { .. }) {
            // A launch intent can arrive before the first component opens its channel.
            let mut pending = self.pending.borrow_mut();
            if pending.len() < EVENT_CAPACITY {
                pending.push((channel, event));
            }
        }
    }
}

pub(super) extern "system" fn event(
    mut env: JNIEnv<'_>,
    _: JClass<'_>,
    channel: JString<'_>,
    id: JString<'_>,
    action: JString<'_>,
    dismissed: jboolean,
) {
    bridge::call(&mut env, |env| {
        let Ok(window) = services::current_window() else {
            return Ok(());
        };
        let id = env.get_string(&id)?.into();
        let event = if dismissed != 0 {
            NotificationEvent::Closed {
                group: None,
                id,
                reason: NotificationCloseReason::Dismissed,
            }
        } else {
            let action = if action.is_null() {
                None
            } else {
                Some(env.get_string(&action)?.into())
            };
            NotificationEvent::Activated {
                group: None,
                id,
                action,
                activation_token: None,
                inputs: Default::default(),
            }
        };
        window
            .notifications
            .dispatch(env.get_string(&channel)?.into(), event);
        Ok(())
    });
}

pub(super) extern "system" fn reply(
    mut env: JNIEnv<'_>,
    _: JClass<'_>,
    channel: JString<'_>,
    id: JString<'_>,
    action: JString<'_>,
    text: JString<'_>,
) -> jboolean {
    bridge::call(&mut env, |env| {
        let Ok(window) = services::current_window() else {
            return Ok(0);
        };
        let channel: String = env.get_string(&channel)?.into();
        let listeners = window.notifications.listeners.borrow();
        let Some(listener) = listeners.get(&channel) else {
            return Ok(0);
        };
        let event = NotificationEvent::Replied {
            group: None,
            id: env.get_string(&id)?.into(),
            action: env.get_string(&action)?.into(),
            text: env.get_string(&text)?.into(),
            inputs: Default::default(),
        };
        Ok(listener.try_send(event).is_ok().into())
    })
}

struct Channel {
    window: Weak<WindowLife>,
    id: String,
    app_icon: Option<String>,
    events: async_channel::Receiver<NotificationEvent>,
}

impl Drop for Channel {
    fn drop(&mut self) {
        if let Some(window) = self.window.upgrade() {
            window.notifications.listeners.borrow_mut().remove(&self.id);
        }
    }
}

/// Clones share an Android notification channel and a single response queue.
#[derive(Clone)]
pub struct NotificationCenter(Rc<Channel>);

impl NotificationCenter {
    /// Open one center per channel on the Activity UI thread.
    pub async fn new(options: NotificationOptions) -> Result<Self> {
        options.validate()?;
        let (id, name) = options
            .android_channel
            .unwrap_or_else(|| ("general".into(), options.app_name));
        ensure!(
            !id.trim().is_empty() && !name.trim().is_empty(),
            "empty notification channel ID or name"
        );
        let window = services::current_window()?;
        let channels = &window.notifications;
        ensure!(
            !channels.listeners.borrow().contains_key(&id),
            "notification channel already open"
        );
        // Reserve one slot for the single unacknowledged reply on this channel.
        let (send, events) = async_channel::bounded(EVENT_CAPACITY + 1);
        let center = Self(Rc::new(Channel {
            window: Rc::downgrade(&window),
            id: id.clone(),
            app_icon: options.app_icon,
            events,
        }));
        center.with_host(|env, host, channel| {
            let name = env.new_string(name)?;
            env.call_method(
                host,
                "open",
                "(Ljava/lang/String;Ljava/lang/String;)V",
                &[channel.into(), (&name).into()],
            )?;
            Ok(())
        })?;
        channels
            .pending
            .borrow_mut()
            .retain(|(key, event)| key != &id || send.try_send(event.clone()).is_err());
        channels.listeners.borrow_mut().insert(id, send);
        Ok(center)
    }

    fn with_host<T>(
        &self,
        call: impl FnOnce(&mut JNIEnv<'_>, &JObject<'_>, &JString<'_>) -> Result<T>,
    ) -> Result<T> {
        let window = self
            .0
            .window
            .upgrade()
            .filter(|w| w.open.get())
            .context("notification Activity closed")?;
        window.wake.with_view("Android notifications", |env, view| {
            let host = env
                .call_method(
                    view,
                    "systemNotifications",
                    "()Ldev/solor/android/SystemNotifications;",
                    &[],
                )?
                .l()?;
            let channel = env.new_string(&self.0.id)?;
            call(env, &host, &channel)
        })
    }

    /// Reports the Android notification features available on this channel.
    pub fn capabilities(&self) -> NotificationCapabilities {
        NotificationCapabilities {
            actions: true,
            inline_reply: true,
            selection: false,
            reminder_actions: false,
            expiration: false,
            body: true,
            persistence: true,
            progress: true,
        }
    }

    fn permission_state(&self) -> Result<i32> {
        self.with_host(|env, host, channel| {
            Ok(env
                .call_method(
                    host,
                    "permission",
                    "(Ljava/lang/String;)I",
                    &[channel.into()],
                )?
                .i()?)
        })
    }

    /// Checks both the app permission and the user's channel settings.
    pub fn permission(&self) -> Result<NotificationPermission> {
        Ok(match self.permission_state()? {
            0 => NotificationPermission::Granted,
            2 => NotificationPermission::NotDetermined,
            _ => NotificationPermission::Denied,
        })
    }

    /// Requests Android's runtime permission when needed. A blocked channel stays blocked.
    pub fn request_permission(
        &self,
    ) -> impl Future<Output = Result<NotificationPermission>> + 'static {
        let center = self.clone();
        async move {
            if matches!(center.permission_state()?, 2 | 3)
                && request_permissions(&["android.permission.POST_NOTIFICATIONS"])
                    .await?
                    .is_some()
            {
                center.with_host(|env, host, _| {
                    env.call_method(host, "permissionRequested", "()V", &[])?;
                    Ok(())
                })?;
            }
            center.permission()
        }
    }

    /// Posts or replaces a notification. Android supports up to three action buttons.
    pub async fn show(&self, note: Notification) -> Result<()> {
        note.validate(self.capabilities())?;
        ensure!(
            note.actions.len() <= 3,
            "Android supports at most three notification actions"
        );
        self.with_host(|env, host, channel| {
            let id = env.new_string(note.id)?;
            let title = env.new_string(note.title)?;
            let body = env.new_string(note.body)?;
            let icon = env.new_string(
                note.icon
                    .as_deref()
                    .or(self.0.app_icon.as_deref())
                    .unwrap_or_default(),
            )?;
            let actions = env.new_object_array(
                (note.actions.len() * 3) as i32,
                "java/lang/String",
                JObject::null(),
            )?;
            for (i, action) in note.actions.into_iter().enumerate() {
                let fields = [
                    Some(action.id),
                    Some(action.label),
                    action.reply_placeholder,
                ];
                for (j, field) in fields.into_iter().enumerate() {
                    if let Some(text) = field {
                        let value = env.auto_local(env.new_string(text)?);
                        env.set_object_array_element(&actions, (3 * i + j) as i32, &*value)?;
                    }
                }
            }
            env.call_method(
                host,
                "show",
                concat!(
                    "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;",
                    "Ljava/lang/String;Ljava/lang/String;[Ljava/lang/String;ZI)V"
                ),
                &[
                    channel.into(),
                    (&id).into(),
                    (&title).into(),
                    (&body).into(),
                    (&icon).into(),
                    (&actions).into(),
                    JValue::Bool(note.silent.into()),
                    JValue::Int(note.progress.map_or(-1, i32::from)),
                ],
            )?;
            Ok(())
        })
    }

    /// Withdraws the item with this ID from the channel.
    pub async fn remove(&self, id: &str) -> Result<()> {
        self.with_host(|env, host, channel| {
            let id = env.new_string(id)?;
            env.call_method(
                host,
                "remove",
                "(Ljava/lang/String;Ljava/lang/String;)V",
                &[channel.into(), (&id).into()],
            )?;
            Ok(())
        })
    }

    /// Pending replies survive Activity recreation until received on the same channel.
    pub async fn next_event(&self) -> Option<NotificationEvent> {
        let event = self.0.events.recv().await.ok()?;
        if matches!(event, NotificationEvent::Replied { .. })
            && let Err(error) = self.with_host(|env, host, channel| {
                env.call_method(
                    host,
                    "replyReceived",
                    "(Ljava/lang/String;)V",
                    &[channel.into()],
                )?;
                Ok(())
            })
        {
            log::warn!("advancing notification replies: {error:#}");
        }
        Some(event)
    }
}
