#![allow(unsafe_code)]

use std::{ffi::c_void, marker::PhantomData, rc::Rc};

use super::{Key as NotificationKey, Responses};
use anyhow::{Context, Result, ensure};
use solor::platform::{NotificationEvent, NotificationOptions};
use uuid::Uuid;
use windows::{
    UI::Notifications::{ToastNotificationManager, ToastNotifier},
    Win32::{
        Foundation::{CLASS_E_NOAGGREGATION, E_INVALIDARG, E_POINTER},
        System::Com::{
            CLSCTX_LOCAL_SERVER, CoRegisterClassObject, CoRevokeClassObject, IClassFactory,
            IClassFactory_Impl, REGCLS_MULTIPLEUSE,
        },
        UI::Notifications::{
            INotificationActivationCallback, INotificationActivationCallback_Impl,
            NOTIFICATION_USER_INPUT_DATA,
        },
    },
    core::{BOOL, GUID, HSTRING, IUnknown, Interface, PCWSTR, Ref, implement},
};
use windows_registry::{CLASSES_ROOT, CURRENT_USER, Key};

const ACTIVATION_ARGUMENT: &str = "-ToastActivated";

fn session_key(path: &str) -> Result<Key> {
    Ok(CURRENT_USER
        .options()
        .create()
        .read()
        .write()
        .volatile()
        .open(format!(r"Software\Classes\{path}"))?)
}

fn register_server(class: &str, id: &str) -> Result<()> {
    let exe = std::env::current_exe()?;
    let exe = exe.to_str().context("invalid Windows executable path")?;
    let server = session_key(&format!(r"CLSID\{class}\LocalServer32"))?;
    if server.values()?.next().is_some() {
        ensure!(
            server.get_string("SolorAppId").as_deref() == Ok(id),
            "notification COM server already registered by another application"
        );
    }
    server.set_string("SolorAppId", id)?;
    server.set_string("ServerExecutable", exe)?;
    server.set_string("", format!(r#""{exe}" {ACTIVATION_ARGUMENT}"#))?;
    Ok(())
}

/// Standalone WinRT registration for apps that own their toast XML and activation format.
/// Keep it on the UI thread instead of opening a `NotificationCenter` for the same ID.
pub struct WindowsNotificationRegistration {
    cookie: u32,
    notifier: ToastNotifier,
    _apartment: PhantomData<Rc<()>>,
}

impl WindowsNotificationRegistration {
    /// Detects a toast launch before normal command-line parsing. The requested
    /// action arrives through COM after registration.
    pub fn is_activation_launch() -> bool {
        std::env::args_os()
            .nth(1)
            .is_some_and(|arg| arg == ACTIVATION_ARGUMENT)
    }

    /// Registers the running process. The callback receives the original arguments
    /// and all input key/value pairs synchronously from COM.
    pub fn register(
        options: &NotificationOptions,
        activate: impl Fn(&str, &[(String, String)]) + Send + Sync + 'static,
    ) -> Result<Self> {
        options.validate()?;
        let id = &options.app_id;
        ensure!(
            !id.contains(['\\', '/', '\0'])
                && !id.contains(char::is_whitespace)
                && id.encode_utf16().count() <= 128
                && !options.app_name.contains('\0'),
            "invalid Windows notification identity"
        );
        let path = format!(r"AppUserModelId\{id}");
        let class = if options.windows_register_application || options.windows_cold_start {
            let uuid = Uuid::new_v5(
                &Uuid::NAMESPACE_URL,
                format!("solor:notifications:{id}").as_bytes(),
            );
            let key = session_key(&path)?;
            let value = uuid.braced().to_string();
            if key.values()?.next().is_some() {
                let existing = key.get_string("CustomActivator")?;
                ensure!(
                    existing.eq_ignore_ascii_case(&value),
                    "notification ID already has a different activator"
                );
            }
            if options.windows_cold_start {
                register_server(&value, id)?;
            }
            key.set_string("DisplayName", &options.app_name)?;
            key.set_string("CustomActivator", value)?;
            uuid
        } else {
            let value = CLASSES_ROOT
                .open(path)
                .and_then(|key| key.get_string("CustomActivator"))
                .context("missing Windows notification registration")?;
            Uuid::parse_str(&value)?
        };
        let notifier = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(id))?;
        let callback: INotificationActivationCallback = Callback {
            app_id: id.clone(),
            activate: Box::new(activate),
        }
        .into();
        let factory: IClassFactory = Factory { callback }.into();
        // SAFETY: The UI thread has an OLE apartment. COM retains the factory until
        // the registration revokes this cookie on the same thread.
        let cookie = unsafe {
            CoRegisterClassObject(
                &GUID::from_u128(class.as_u128()),
                &factory,
                CLSCTX_LOCAL_SERVER,
                REGCLS_MULTIPLEUSE,
            )?
        };
        Ok(Self {
            cookie,
            notifier,
            _apartment: PhantomData,
        })
    }

    /// Sends native notifications under the registered AppUserModelID.
    pub fn notifier(&self) -> &ToastNotifier {
        &self.notifier
    }
}

impl Drop for WindowsNotificationRegistration {
    fn drop(&mut self) {
        // SAFETY: Each successful registration owns one cookie on this apartment.
        if let Err(error) = unsafe { CoRevokeClassObject(self.cookie) } {
            log::warn!("Failed to revoke notification activator: {error}");
        }
    }
}

#[implement(IClassFactory)]
struct Factory {
    callback: INotificationActivationCallback,
}

#[allow(non_snake_case)]
impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(
        &self,
        outer: Ref<'_, IUnknown>,
        iid: *const GUID,
        out: *mut *mut c_void,
    ) -> windows::core::Result<()> {
        if out.is_null() || iid.is_null() {
            return Err(E_POINTER.into());
        }
        // SAFETY: COM supplies a writable interface slot and a valid IID. QueryInterface
        // transfers a reference to the caller only on success.
        unsafe {
            *out = std::ptr::null_mut();
            if outer.is_some() {
                return Err(CLASS_E_NOAGGREGATION.into());
            }
            self.callback.query(iid, out).ok()
        }
    }

    fn LockServer(&self, _: BOOL) -> windows::core::Result<()> {
        Ok(())
    }
}

type Activate = dyn Fn(&str, &[(String, String)]) + Send + Sync;

#[implement(INotificationActivationCallback)]
struct Callback {
    app_id: String,
    activate: Box<Activate>,
}

#[allow(non_snake_case)]
impl INotificationActivationCallback_Impl for Callback_Impl {
    fn Activate(
        &self,
        app: &PCWSTR,
        args: &PCWSTR,
        input: *const NOTIFICATION_USER_INPUT_DATA,
        count: u32,
    ) -> windows::core::Result<()> {
        if app.is_null() || args.is_null() || (input.is_null() && count != 0) {
            return Err(E_POINTER.into());
        }
        // SAFETY: COM borrows terminated strings and count input records for this
        // callback only. No pointer crosses the application event queue.
        let (app, args) = unsafe { (app.to_string()?, args.to_string()?) };
        if app != self.app_id {
            return Err(E_INVALIDARG.into());
        }
        let mut fields = Vec::new();
        if count > 0 {
            // SAFETY: The array is non-null and all strings are copied during Activate.
            for field in unsafe { std::slice::from_raw_parts(input, count as usize) } {
                if !field.Key.is_null() && !field.Value.is_null() {
                    fields.push(unsafe { (field.Key.to_string()?, field.Value.to_string()?) });
                }
            }
        }
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            (self.activate)(&args, &fields)
        }))
        .map_err(|_| windows::Win32::Foundation::E_FAIL)?;
        Ok(())
    }
}

pub(super) fn dispatch(responses: &Responses, args: &str, fields: &[(String, String)]) {
    let (group, args) = if let Some(grouped) = args.strip_prefix('g') {
        let Some((len, payload)) = grouped.split_once(':') else {
            return;
        };
        let Some((group, args)) = len
            .parse()
            .ok()
            .and_then(|len| payload.split_at_checked(len))
        else {
            return;
        };
        (Some(group), args)
    } else {
        (None, args)
    };
    let mut parts = args.splitn(4, ':');
    let (Some(instance), Some(id_len), Some(input_len), Some(payload)) = (
        parts.next().and_then(|s| s.parse().ok()),
        parts.next().and_then(|s| s.parse().ok()),
        parts.next().and_then(|s| s.parse().ok()),
        parts.next(),
    ) else {
        return;
    };
    let Some((id, rest)) = payload.split_at_checked(id_len) else {
        return;
    };
    let Some((input, action)) = rest.split_at_checked(input_len) else {
        return;
    };
    // A notification can still be activated from history after its banner expires.
    let key = NotificationKey {
        group: group.map(Into::into),
        id: id.into(),
    };
    responses.take(&key, Some(instance));
    let mut inputs: std::collections::BTreeMap<_, _> = fields.iter().cloned().collect();
    if !input.is_empty()
        && let Some(text) = inputs.remove(input)
    {
        responses.send(NotificationEvent::Replied {
            group: group.map(String::from),
            id: key.id,
            action: action.into(),
            text,
            inputs,
        });
    } else {
        responses.send(NotificationEvent::Activated {
            group: group.map(String::from),
            id: key.id,
            action: (!action.is_empty()).then(|| action.into()),
            activation_token: None,
            inputs,
        });
    }
}
