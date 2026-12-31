//! Native iOS / iPadOS local notifications via `UNUserNotificationCenter`.
use solor::platform::{NotificationCloseReason, NotificationEvent};
use std::collections::BTreeMap;

pub(crate) fn classify_notification_response(
    id: String,
    action_id: &str,
    default_action_id: &str,
    dismiss_action_id: &str,
    reply_text: Option<String>,
) -> NotificationEvent {
    if action_id == dismiss_action_id {
        return NotificationEvent::Closed {
            group: None,
            id,
            reason: NotificationCloseReason::Dismissed,
        };
    }
    if let Some(text) = reply_text {
        return NotificationEvent::Replied {
            group: None,
            id,
            action: action_id.to_owned(),
            text,
            inputs: BTreeMap::new(),
        };
    }
    NotificationEvent::Activated {
        group: None,
        id,
        action: (action_id != default_action_id).then(|| action_id.to_owned()),
        activation_token: None,
        inputs: BTreeMap::new(),
    }
}

pub(crate) fn category_identifier_for(id: &str) -> String {
    format!("solor.notification.{id}")
}

#[cfg(all(target_os = "ios", feature = "notifications"))]
pub use native::NotificationCenter;

#[cfg(all(target_os = "ios", feature = "notifications"))]
mod native {
    use super::{category_identifier_for, classify_notification_response};
    use anyhow::{Context as _, Result, anyhow};
    use async_channel::{Receiver, Sender};
    use block2::{DynBlock, RcBlock};
    use futures_channel::oneshot;
    use objc2::{
        AnyThread, DefinedClass, define_class, msg_send,
        rc::Retained,
        runtime::{Bool, ProtocolObject},
    };
    use objc2_foundation::{
        NSArray, NSBundle, NSError, NSObject, NSObjectProtocol, NSSet, NSString,
    };
    use objc2_user_notifications::{
        UNAuthorizationOptions, UNAuthorizationStatus, UNMutableNotificationContent,
        UNNotification, UNNotificationAction, UNNotificationActionOptions, UNNotificationCategory,
        UNNotificationCategoryOptions, UNNotificationDefaultActionIdentifier,
        UNNotificationDismissActionIdentifier, UNNotificationPresentationOptions,
        UNNotificationRequest, UNNotificationResponse, UNNotificationSettings, UNNotificationSound,
        UNTextInputNotificationAction, UNTextInputNotificationResponse, UNUserNotificationCenter,
        UNUserNotificationCenterDelegate,
    };
    use solor::platform::{
        Notification, NotificationCapabilities, NotificationEvent, NotificationOptions,
        NotificationPermission,
    };
    use std::{
        cell::RefCell,
        collections::HashMap,
        future::Future,
        io,
        ptr::NonNull,
        rc::Rc,
        sync::{
            Arc, Mutex,
            atomic::{AtomicU8, Ordering},
        },
    };

    const PERM_NOT_DETERMINED: u8 = 0;
    const PERM_GRANTED: u8 = 1;
    const PERM_DENIED: u8 = 2;

    const CAPABILITIES: NotificationCapabilities = NotificationCapabilities {
        actions: true,
        inline_reply: true,
        selection: false,
        reminder_actions: false,
        body: true,
        persistence: true,
        expiration: false,
        progress: false,
    };

    fn permission_to_u8(perm: NotificationPermission) -> u8 {
        match perm {
            NotificationPermission::NotDetermined => PERM_NOT_DETERMINED,
            NotificationPermission::Granted => PERM_GRANTED,
            NotificationPermission::Denied => PERM_DENIED,
        }
    }

    fn u8_to_permission(raw: u8) -> NotificationPermission {
        match raw {
            PERM_GRANTED => NotificationPermission::Granted,
            PERM_DENIED => NotificationPermission::Denied,
            _ => NotificationPermission::NotDetermined,
        }
    }

    fn map_authorization_status(status: UNAuthorizationStatus) -> NotificationPermission {
        match status {
            UNAuthorizationStatus::Authorized
            | UNAuthorizationStatus::Provisional
            | UNAuthorizationStatus::Ephemeral => NotificationPermission::Granted,
            UNAuthorizationStatus::Denied => NotificationPermission::Denied,
            _ => NotificationPermission::NotDetermined,
        }
    }

    fn check_app_bundle_identity() -> Result<()> {
        let bundle = NSBundle::mainBundle();
        let has_id = bundle
            .bundleIdentifier()
            .is_some_and(|id| !id.to_string().trim().is_empty());
        if !has_id {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "iOS system notifications require a packaged .app bundle with CFBundleIdentifier",
            )
            .into());
        }
        Ok(())
    }

    struct DelegateIvars {
        send: Sender<NotificationEvent>,
    }

    define_class!(
        #[unsafe(super(NSObject))]
        #[thread_kind = AnyThread]
        #[ivars = DelegateIvars]
        struct SolorNotificationDelegate;

        unsafe impl NSObjectProtocol for SolorNotificationDelegate {}

        unsafe impl UNUserNotificationCenterDelegate for SolorNotificationDelegate {
            #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
            fn will_present_notification(
                &self,
                _center: &UNUserNotificationCenter,
                notification: &UNNotification,
                completion_handler: &DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
            ) {
                let mut options = UNNotificationPresentationOptions::Banner
                    | UNNotificationPresentationOptions::List;
                if notification.request().content().sound().is_some() {
                    options |= UNNotificationPresentationOptions::Sound;
                }
                completion_handler.call((options,));
            }

            #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
            fn did_receive_notification_response(
                &self,
                _center: &UNUserNotificationCenter,
                response: &UNNotificationResponse,
                completion_handler: &DynBlock<dyn Fn()>,
            ) {
                let id = response.notification().request().identifier().to_string();
                let action_id = response.actionIdentifier().to_string();
                #[allow(unsafe_code)]
                // SAFETY: Framework string constants for default and dismiss notification actions.
                let (default_id, dismiss_id) = unsafe {
                    (
                        UNNotificationDefaultActionIdentifier.to_string(),
                        UNNotificationDismissActionIdentifier.to_string(),
                    )
                };
                let reply_text = response
                    .downcast_ref::<UNTextInputNotificationResponse>()
                    .map(|text_response| text_response.userText().to_string());

                let event = classify_notification_response(
                    id,
                    &action_id,
                    &default_id,
                    &dismiss_id,
                    reply_text,
                );
                if let Err(async_channel::TrySendError::Full(_)) = self.ivars().send.try_send(event)
                {
                    log::warn!("iOS notification response queue full");
                }
                completion_handler.call(());
            }
        }
    );

    impl SolorNotificationDelegate {
        fn new(send: Sender<NotificationEvent>) -> Retained<Self> {
            let allocated = Self::alloc().set_ivars(DelegateIvars { send });
            #[allow(unsafe_code)]
            // SAFETY: `NSObject::init` initializes a freshly allocated `SolorNotificationDelegate`.
            unsafe {
                msg_send![super(allocated), init]
            }
        }
    }

    struct Service {
        center: Retained<UNUserNotificationCenter>,
        _delegate: Retained<SolorNotificationDelegate>,
        permission: Arc<AtomicU8>,
        categories: RefCell<HashMap<String, Retained<UNNotificationCategory>>>,
        events: Receiver<NotificationEvent>,
    }

    impl Drop for Service {
        fn drop(&mut self) {
            self.center.setDelegate(None);
        }
    }

    /// An iOS `UNUserNotificationCenter` client shared across clones on the UI thread.
    #[derive(Clone)]
    pub struct NotificationCenter(Rc<Service>);

    impl NotificationCenter {
        /// Connects to `UNUserNotificationCenter` for the packaged iOS `.app` bundle.
        pub async fn new(options: NotificationOptions) -> Result<Self> {
            options.validate()?;
            check_app_bundle_identity()?;

            let (send, events) = async_channel::bounded(64);
            let delegate = SolorNotificationDelegate::new(send);
            let center = UNUserNotificationCenter::currentNotificationCenter();
            let delegate_proto: &ProtocolObject<dyn UNUserNotificationCenterDelegate> =
                ProtocolObject::from_ref(&*delegate);
            center.setDelegate(Some(delegate_proto));

            let initial_perm = query_authorization_status(&center).await;
            let permission = Arc::new(AtomicU8::new(permission_to_u8(initial_perm)));

            Ok(Self(Rc::new(Service {
                center,
                _delegate: delegate,
                permission,
                categories: RefCell::new(HashMap::new()),
                events,
            })))
        }

        /// Reports the features supported by the iOS notification center.
        pub fn capabilities(&self) -> NotificationCapabilities {
            CAPABILITIES
        }

        /// Reads the last known notification authorization status.
        pub fn permission(&self) -> Result<NotificationPermission> {
            Ok(u8_to_permission(self.0.permission.load(Ordering::Acquire)))
        }

        /// Requests alert, sound, and badge notification authorization from iOS.
        pub fn request_permission(
            &self,
        ) -> impl Future<Output = Result<NotificationPermission>> + 'static {
            let center = self.0.center.clone();
            let permission = self.0.permission.clone();
            let (tx, rx) = oneshot::channel::<Result<NotificationPermission>>();
            let sender = Arc::new(Mutex::new(Some(tx)));
            let perm_for_block = permission.clone();
            let block = RcBlock::new(move |granted: Bool, error: *mut NSError| {
                let outcome = if !error.is_null() {
                    #[allow(unsafe_code)]
                    // SAFETY: Non-null `NSError` pointer passed by UserNotifications completion handler.
                    let desc = unsafe { (&*error).localizedDescription().to_string() };
                    Err(anyhow!("notification permission request failed: {desc}"))
                } else {
                    let state = if granted.as_bool() {
                        NotificationPermission::Granted
                    } else {
                        NotificationPermission::Denied
                    };
                    perm_for_block.store(permission_to_u8(state), Ordering::Release);
                    Ok(state)
                };
                if let Some(tx) = sender.lock().unwrap_or_else(|e| e.into_inner()).take() {
                    let _ = tx.send(outcome);
                }
            });
            let options = UNAuthorizationOptions::Alert
                | UNAuthorizationOptions::Sound
                | UNAuthorizationOptions::Badge;
            center.requestAuthorizationWithOptions_completionHandler(options, &block);

            async move {
                rx.await
                    .context("notification authorization callback dropped")?
            }
        }

        /// Posts or replaces a notification with an application-defined identifier.
        pub async fn show(&self, notification: Notification) -> Result<()> {
            notification.validate(CAPABILITIES)?;
            let content = UNMutableNotificationContent::new();
            content.setTitle(&NSString::from_str(&notification.title));
            if !notification.body.is_empty() {
                content.setBody(&NSString::from_str(&notification.body));
            }
            if !notification.silent {
                content.setSound(Some(&UNNotificationSound::defaultSound()));
            }

            if !notification.actions.is_empty() {
                let cat_id = category_identifier_for(&notification.id);
                let mut action_objs = Vec::with_capacity(notification.actions.len());
                for action in &notification.actions {
                    let ns_id = NSString::from_str(&action.id);
                    let ns_title = NSString::from_str(&action.label);
                    let obj: Retained<UNNotificationAction> = match &action.reply_placeholder {
                        Some(placeholder) => {
                            let text_action = UNTextInputNotificationAction::actionWithIdentifier_title_options_textInputButtonTitle_textInputPlaceholder(
                                &ns_id,
                                &ns_title,
                                UNNotificationActionOptions::empty(),
                                &NSString::from_str("Send"),
                                &NSString::from_str(placeholder),
                            );
                            Retained::into_super(text_action)
                        }
                        None => UNNotificationAction::actionWithIdentifier_title_options(
                            &ns_id,
                            &ns_title,
                            UNNotificationActionOptions::Foreground,
                        ),
                    };
                    action_objs.push(obj);
                }
                let action_refs: Vec<&UNNotificationAction> =
                    action_objs.iter().map(|a| &**a).collect();
                let actions_array = NSArray::from_slice(&action_refs);
                let intents: Retained<NSArray<NSString>> = NSArray::new();
                let category =
                    UNNotificationCategory::categoryWithIdentifier_actions_intentIdentifiers_options(
                        &NSString::from_str(&cat_id),
                        &actions_array,
                        &intents,
                        UNNotificationCategoryOptions::CustomDismissAction,
                    );
                {
                    let mut cats = self.0.categories.borrow_mut();
                    cats.insert(cat_id.clone(), category);
                    let cat_refs: Vec<&UNNotificationCategory> =
                        cats.values().map(|c| &**c).collect();
                    let set = NSSet::from_slice(&cat_refs);
                    self.0.center.setNotificationCategories(&set);
                }
                content.setCategoryIdentifier(&NSString::from_str(&cat_id));
            }

            let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
                &NSString::from_str(&notification.id),
                &content,
                None,
            );

            let (tx, rx) = oneshot::channel::<Result<()>>();
            let sender = Arc::new(Mutex::new(Some(tx)));
            let block = RcBlock::new(move |error: *mut NSError| {
                let outcome = if !error.is_null() {
                    #[allow(unsafe_code)]
                    // SAFETY: Non-null `NSError` pointer passed by UserNotifications completion handler.
                    let desc = unsafe { (&*error).localizedDescription().to_string() };
                    Err(anyhow!("could not schedule iOS notification: {desc}"))
                } else {
                    Ok(())
                };
                if let Some(tx) = sender.lock().unwrap_or_else(|e| e.into_inner()).take() {
                    let _ = tx.send(outcome);
                }
            });
            self.0
                .center
                .addNotificationRequest_withCompletionHandler(&request, Some(&block));

            rx.await.context("notification delivery callback dropped")?
        }

        /// Withdraws a pending or delivered notification with the given identifier.
        pub async fn remove(&self, id: &str) -> Result<()> {
            let ns_id = NSString::from_str(id);
            let ids = NSArray::from_slice(&[&*ns_id]);
            self.0
                .center
                .removePendingNotificationRequestsWithIdentifiers(&ids);
            self.0
                .center
                .removeDeliveredNotificationsWithIdentifiers(&ids);

            let cat_id = category_identifier_for(id);
            let mut cats = self.0.categories.borrow_mut();
            if cats.remove(&cat_id).is_some() {
                let cat_refs: Vec<&UNNotificationCategory> = cats.values().map(|c| &**c).collect();
                let set = NSSet::from_slice(&cat_refs);
                self.0.center.setNotificationCategories(&set);
            }
            Ok(())
        }

        /// Receives the next user response for notifications delivered by this center.
        pub async fn next_event(&self) -> Option<NotificationEvent> {
            self.0.events.recv().await.ok()
        }
    }

    async fn query_authorization_status(
        center: &UNUserNotificationCenter,
    ) -> NotificationPermission {
        let (tx, rx) = oneshot::channel::<NotificationPermission>();
        let sender = Arc::new(Mutex::new(Some(tx)));
        let block = RcBlock::new(move |settings: NonNull<UNNotificationSettings>| {
            #[allow(unsafe_code)]
            // SAFETY: UserNotifications passes a valid `UNNotificationSettings` object for this callback.
            let status = unsafe { settings.as_ref().authorizationStatus() };
            let perm = map_authorization_status(status);
            if let Some(tx) = sender.lock().unwrap_or_else(|e| e.into_inner()).take() {
                let _ = tx.send(perm);
            }
        });
        center.getNotificationSettingsWithCompletionHandler(&block);
        rx.await.unwrap_or(NotificationPermission::NotDetermined)
    }
}

#[cfg(test)]
#[path = "../tests/unit/notifications.rs"]
mod tests;
