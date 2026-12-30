use super::{SESSION, bridge, services};
use anyhow::{Result, ensure};
use jni::{
    JNIEnv,
    objects::{JByteArray, JClass, JObject, JValue},
};
use solor::{Context, platform::WindowSubscription};
use std::{cell::RefCell, collections::HashMap, rc::Rc};

type Provider = Rc<dyn Fn(&Context<'_>) -> Result<Vec<u8>>>;
pub(super) type Providers = RefCell<HashMap<Rc<str>, Provider>>;

/// Consumes a previously saved Activity value once, including during initial mount.
/// Unclaimed values survive another recreation. A fresh Activity has no saved values.
pub fn take_saved_state(key: &str) -> Result<Option<Vec<u8>>> {
    services::with_activity(|env, activity| {
        let key = env.new_string(key)?;
        let value = env
            .call_method(
                activity,
                "takeSavedState",
                "(Ljava/lang/String;)[B",
                &[JValue::Object(&key)],
            )?
            .l()?;
        if value.is_null() {
            return Ok(None);
        }
        Ok(Some(env.convert_byte_array(JByteArray::from(value))?))
    })
}

/// Registers one provider per key until the subscription is dropped or its owner unmounts.
/// The callback reads current UI state synchronously on the main thread. Keep the result
/// small (e.g. a route or selection) because all entries share Android's saved-state budget.
pub fn on_save_state(
    key: &str,
    save: impl Fn(&Context<'_>) -> Result<Vec<u8>> + 'static,
) -> Result<WindowSubscription> {
    let window = services::current_window()?;
    let key: Rc<str> = key.into();
    let mut providers = window.saved_state.borrow_mut();
    ensure!(
        !providers.contains_key(&key),
        "duplicate Activity state key: {key}"
    );
    providers.insert(key.clone(), Rc::new(save));
    let weak = Rc::downgrade(&window);
    Ok(WindowSubscription::new(move || {
        if let Some(window) = weak.upgrade() {
            window.saved_state.borrow_mut().remove(&key);
        }
    }))
}

pub(super) extern "system" fn save(mut env: JNIEnv<'_>, _: JClass<'_>, state: JObject<'_>) {
    bridge::call(&mut env, |env| {
        SESSION.with_borrow_mut(|session| {
            let Some(session) = session.as_mut() else {
                return Ok(());
            };
            let Some(ui) = session.ui.as_mut() else {
                return Ok(());
            };
            let cx = ui.context();
            let providers = session.life.saved_state.borrow().clone();
            for (key, provider) in providers {
                let result = bridge::scoped_jni(env, "saving Activity state", |env| {
                    let bytes = provider(&cx)?;
                    let key = env.new_string(&*key)?;
                    let data = env.byte_array_from_slice(&bytes)?;
                    env.call_method(
                        &state,
                        "putByteArray",
                        "(Ljava/lang/String;[B)V",
                        &[JValue::Object(&key), JValue::Object(&data)],
                    )?;
                    Ok(())
                });
                if let Err(error) = result {
                    log::warn!("Could not save Activity state for {key}: {error:#}");
                }
            }
            Ok(())
        })
    });
}
