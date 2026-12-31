//! Scene state preservation and restoration for iOS / iPadOS via `NSUserActivity`.
use anyhow::{Result, ensure};
use solor::{Context, platform::WindowSubscription};
use std::{cell::RefCell, collections::HashMap, rc::Rc};

type Provider = Rc<dyn Fn(&Context<'_>) -> Result<Vec<u8>>>;

/// In-memory store backing `take_saved_state`, `on_save_state`, and scene restoration snapshots.
#[derive(Default)]
pub(crate) struct SavedStateStore {
    restored: HashMap<String, Vec<u8>>,
    providers: HashMap<Rc<str>, Provider>,
}

impl SavedStateStore {
    /// Replaces restored entries from an incoming `UISceneSession.stateRestorationActivity`.
    pub(crate) fn load_restored(&mut self, entries: HashMap<String, Vec<u8>>) {
        self.restored = entries;
    }

    /// Consumes a previously restored value once.
    pub(crate) fn take(&mut self, key: &str) -> Option<Vec<u8>> {
        self.restored.remove(key)
    }

    /// Registers a live state provider for `key`, rejecting duplicate registrations.
    pub(crate) fn register(&mut self, key: Rc<str>, provider: Provider) -> Result<()> {
        ensure!(
            !self.providers.contains_key(&key),
            "duplicate iOS saved-state key: {key}"
        );
        self.providers.insert(key, provider);
        Ok(())
    }

    /// Removes the registered provider for `key`.
    pub(crate) fn unregister(&mut self, key: &str) {
        self.providers.remove(key);
    }

    /// Collects unclaimed restored entries merged with live provider snapshots.
    pub(crate) fn collect(&self, cx: &Context<'_>) -> HashMap<String, Vec<u8>> {
        let mut out = self.restored.clone();
        let providers: Vec<(Rc<str>, Provider)> = self
            .providers
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        for (key, provider) in providers {
            match provider(cx) {
                Ok(bytes) => {
                    out.insert((*key).to_owned(), bytes);
                }
                Err(error) => {
                    log::warn!("Could not save iOS scene state for {key}: {error:#}");
                }
            }
        }
        out
    }

    /// Clears all providers and restored entries when the scene closes.
    #[cfg_attr(not(target_os = "ios"), allow(dead_code))]
    pub(crate) fn clear(&mut self) {
        self.restored.clear();
        self.providers.clear();
    }
}

thread_local! {
    static STORE: RefCell<SavedStateStore> = RefCell::new(SavedStateStore::default());
}

/// Consumes a previously saved iOS scene value once, including during initial mount.
///
/// Unclaimed values survive another scene suspension/recreation. A fresh launch without a
/// restoration activity has no saved values.
pub fn take_saved_state(key: &str) -> Result<Option<Vec<u8>>> {
    Ok(STORE.with(|store| store.borrow_mut().take(key)))
}

/// Registers one state provider per key until the returned subscription is dropped or bound
/// component unmounts.
///
/// The callback runs synchronously on the iOS main thread when UIKit requests a scene state
/// restoration snapshot (`stateRestorationActivityForScene:`). Keep serialized entries small.
pub fn on_save_state(
    key: &str,
    save: impl Fn(&Context<'_>) -> Result<Vec<u8>> + 'static,
) -> Result<WindowSubscription> {
    let key: Rc<str> = key.into();
    STORE.with(|store| store.borrow_mut().register(key.clone(), Rc::new(save)))?;
    Ok(WindowSubscription::new(move || {
        STORE.with(|store| store.borrow_mut().unregister(&key));
    }))
}

#[cfg(target_os = "ios")]
pub(crate) use native::{build_restoration_activity, clear_store, load_from_restoration_activity};

#[cfg(target_os = "ios")]
mod native {
    use super::STORE;
    use objc2::{msg_send, rc::Retained, runtime::AnyObject};
    use objc2_foundation::{NSBundle, NSData, NSDictionary, NSString, NSUserActivity};
    use solor::Context;
    use std::collections::HashMap;

    const USER_INFO_STATE_KEY: &str = "dev.solor.savedState";

    fn restoration_activity_type() -> String {
        let bundle_id = NSBundle::mainBundle()
            .bundleIdentifier()
            .map(|id| id.to_string())
            .filter(|id| !id.is_empty());
        match bundle_id {
            Some(id) => format!("{id}.stateRestoration"),
            None => "dev.solor.stateRestoration".to_owned(),
        }
    }

    /// Extracts previously persisted key-value byte blobs from `UISceneSession.stateRestorationActivity`.
    pub(crate) fn load_from_restoration_activity(activity: &NSUserActivity) {
        let Some(user_info) = activity.userInfo() else {
            return;
        };
        let state_key = NSString::from_str(USER_INFO_STATE_KEY);
        #[allow(unsafe_code)]
        // SAFETY: Reads `userInfo["dev.solor.savedState"]` and validates dictionary types via `downcast`.
        let entries = unsafe {
            let obj: Option<Retained<AnyObject>> =
                msg_send![&*user_info, objectForKey: &*state_key];
            let Some(dict_obj) = obj else {
                return;
            };
            let Ok(dict) = dict_obj.downcast::<NSDictionary>() else {
                return;
            };
            let keys = dict.allKeys();
            let count = keys.count();
            let mut entries = HashMap::with_capacity(count);
            for idx in 0..count {
                let raw_key = keys.objectAtIndex(idx);
                let Ok(key_str) = raw_key.downcast::<NSString>() else {
                    continue;
                };
                let val_obj: Option<Retained<AnyObject>> =
                    msg_send![&*dict, objectForKey: &*key_str];
                let Some(val_obj) = val_obj else { continue };
                let Ok(data) = val_obj.downcast::<NSData>() else {
                    continue;
                };
                entries.insert(key_str.to_string(), data.to_vec());
            }
            entries
        };
        STORE.with(|store| store.borrow_mut().load_restored(entries));
    }

    /// Collects all registered providers and unclaimed restored values into an `NSUserActivity`
    /// for `-[UISceneDelegate stateRestorationActivityForScene:]`.
    pub(crate) fn build_restoration_activity(cx: &Context<'_>) -> Option<Retained<NSUserActivity>> {
        let collected = STORE.with(|store| store.borrow().collect(cx));
        if collected.is_empty() {
            return None;
        }

        let mut ns_keys = Vec::with_capacity(collected.len());
        let mut ns_vals = Vec::with_capacity(collected.len());
        for (k, v) in collected {
            ns_keys.push(NSString::from_str(&k));
            ns_vals.push(NSData::with_bytes(&v));
        }
        let key_refs: Vec<&NSString> = ns_keys.iter().map(|s| &**s).collect();
        let val_refs: Vec<&AnyObject> = ns_vals.iter().map(|d| &***d as &AnyObject).collect();
        let payload = NSDictionary::from_slices(&key_refs, &val_refs);

        let outer_key = NSString::from_str(USER_INFO_STATE_KEY);
        let payload_obj: &AnyObject = &*payload as &AnyObject;
        let outer_dict = NSDictionary::from_slices(&[&*outer_key], &[payload_obj]);

        let activity_type = NSString::from_str(&restoration_activity_type());
        let activity =
            NSUserActivity::initWithActivityType(objc2::AnyThread::alloc(), &activity_type);
        #[allow(unsafe_code)]
        // SAFETY: `outer_dict` contains only property-list-compatible `NSString`/`NSData`/`NSDictionary`
        // objects, which is required by `NSUserActivity.setUserInfo:`.
        unsafe {
            let untyped: &NSDictionary =
                &*(std::ptr::from_ref(&*outer_dict).cast::<NSDictionary>());
            activity.setUserInfo(Some(untyped));
        }
        Some(activity)
    }

    /// Clears saved-state providers and buffered entries on scene teardown.
    pub(crate) fn clear_store() {
        STORE.with(|store| store.borrow_mut().clear());
    }
}

#[cfg(test)]
#[path = "../tests/unit/saved_state.rs"]
mod tests;
