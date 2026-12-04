use crate::{bridge::scoped_jni, services};
use anyhow::{Context, Result, bail, ensure};
use futures::channel::oneshot;
use jni::{
    JNIEnv,
    objects::{JClass, JIntArray, JObject, JString, JValue},
    sys::jint,
};
use std::{cell::RefCell, collections::HashSet};

/// Current status of an Android permission declared by the application.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PermissionStatus {
    /// Access is currently granted.
    Granted,
    /// Access is currently denied.
    Denied {
        /// Android recommends explaining the reason before another request.
        /// A false value also occurs before the first request.
        should_show_rationale: bool,
    },
}

impl PermissionStatus {
    fn decode(value: jint) -> Result<Self> {
        match value {
            0 => Ok(Self::Granted),
            1 | 2 => Ok(Self::Denied {
                should_show_rationale: value == 2,
            }),
            _ => bail!("invalid Android permission status {value}"),
        }
    }
}

type Reply = Result<Option<Vec<PermissionStatus>>>;

struct Pending {
    code: jint,
    count: usize,
    result: oneshot::Sender<Reply>,
}

struct Requests {
    last_code: jint,
    pending: Option<Pending>,
}

thread_local! {
    #[allow(clippy::missing_const_for_thread_local, reason = "Android TLS expansion creates additional non-const initializers")]
    static REQUESTS: RefCell<Requests> = const { RefCell::new(Requests {
        last_code: 0x4000_0000,
        pending: None,
    }) };
}

fn validate_name(permission: &str) -> Result<()> {
    ensure!(
        !permission.trim().is_empty() && !permission.contains('\0'),
        "invalid Android permission name"
    );
    Ok(())
}

/// Checks a declared permission on the Solor UI thread.
pub fn permission_status(permission: &str) -> Result<PermissionStatus> {
    validate_name(permission)?;
    let window = services::current_window()?;
    window
        .wake
        .with_view("checking Android permission", |env, view| {
            let name = env.new_string(permission)?;
            let status = env
                .call_method(
                    view,
                    "permissionStatus",
                    "(Ljava/lang/String;)I",
                    &[JValue::Object(&name)],
                )?
                .i()?;
            ensure!(
                status != -1,
                "Android permission {permission} is not declared in the installed manifest"
            );
            PermissionStatus::decode(status)
        })
}

/// Requests declared runtime permissions together from the foreground Activity.
/// The returned statuses follow the input order. `None` indicates that Android
/// cancelled the prompt. Activity destruction ends the request with an error.
/// Dropping the future discards the reply. The Android request remains pending
/// until its callback or Activity destruction.
pub async fn request_permissions(permissions: &[&str]) -> Result<Option<Vec<PermissionStatus>>> {
    if permissions.is_empty() {
        return Ok(Some(Vec::new()));
    }
    let mut unique = HashSet::new();
    for &name in permissions {
        validate_name(name)?;
        ensure!(unique.insert(name), "duplicate Android permission {name}");
    }

    let window = services::current_window()?;
    let (result, receiver) = oneshot::channel();
    let code = REQUESTS.with_borrow_mut(|requests| {
        ensure!(
            requests.pending.is_none(),
            "another Android permission request is pending"
        );
        let code = requests
            .last_code
            .checked_add(1)
            .context("Android permission request codes exhausted")?;
        requests.last_code = code;
        requests.pending = Some(Pending {
            code,
            count: permissions.len(),
            result,
        });
        Ok::<_, anyhow::Error>(code)
    })?;
    let launched = window
        .wake
        .with_view("requesting Android permissions", |env, view| {
            let names = env.new_object_array(
                i32::try_from(permissions.len())?,
                "java/lang/String",
                JObject::null(),
            )?;
            for (index, name) in permissions.iter().enumerate() {
                let value = env.auto_local(env.new_string(name)?);
                env.set_object_array_element(&names, index as i32, &*value)?;
            }
            env.call_method(
                view,
                "requestPermissions",
                "(I[Ljava/lang/String;)V",
                &[JValue::Int(code), JValue::Object(&names)],
            )?;
            Ok(())
        });
    drop(window);
    if let Err(error) = launched {
        take_pending(code);
        return Err(error);
    }
    receiver
        .await
        .context("Android permission Activity closed")?
}

fn take_pending(code: jint) -> Option<Pending> {
    REQUESTS.with_borrow_mut(|requests| {
        if requests
            .pending
            .as_ref()
            .is_some_and(|pending| pending.code == code)
        {
            requests.pending.take()
        } else {
            None
        }
    })
}

pub(super) extern "system" fn complete(
    mut env: JNIEnv<'_>,
    _: JClass<'_>,
    code: jint,
    statuses: JIntArray<'_>,
    error: JString<'_>,
) {
    let Some(pending) = take_pending(code) else {
        return;
    };
    if pending.result.is_canceled() {
        return;
    }
    let result = scoped_jni(&mut env, "receiving Android permission results", |env| {
        if !error.is_null() {
            bail!("{}", String::from(env.get_string(&error)?));
        }
        if statuses.is_null() {
            return Ok(None);
        }
        ensure!(
            env.get_array_length(&statuses)? as usize == pending.count,
            "unexpected Android permission result count"
        );
        let mut values = vec![0; pending.count];
        env.get_int_array_region(&statuses, 0, &mut values)?;
        values
            .into_iter()
            .map(PermissionStatus::decode)
            .collect::<Result<_>>()
            .map(Some)
    });
    let _ = pending.result.send(result);
}

pub(super) fn close() {
    REQUESTS.with_borrow_mut(|requests| requests.pending.take());
}
