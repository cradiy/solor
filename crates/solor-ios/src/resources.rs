//! Application lifecycle, memory-trim, and thermal-state observation on iOS / iPadOS.
use solor::platform::{AppLifecycle, ThermalState};

/// Maps raw `UIApplicationState` integer (`0 = Active`, `1 = Inactive`, `2 = Background`).
pub(crate) fn lifecycle_from_app_state_raw(state: isize) -> AppLifecycle {
    if state == 2 {
        AppLifecycle::Background
    } else {
        AppLifecycle::Foreground
    }
}

/// Maps raw `NSProcessInfoThermalState` integer (`0..=3`) to [`ThermalState`].
pub(crate) fn thermal_from_raw(state: isize) -> ThermalState {
    match state {
        0 => ThermalState::Nominal,
        1 => ThermalState::Fair,
        2 => ThermalState::Serious,
        _ => ThermalState::Critical,
    }
}

#[cfg(target_os = "ios")]
pub use native::{
    app_lifecycle, observe_app_lifecycle, observe_memory_trim, observe_thermal_state, thermal_state,
};

#[cfg(target_os = "ios")]
mod native {
    use super::{lifecycle_from_app_state_raw, thermal_from_raw};
    use anyhow::{Context, Result};
    use block2::RcBlock;
    use dispatch2::MainThreadBound;
    use objc2::{MainThreadMarker, rc::Retained, runtime::ProtocolObject};
    use objc2_foundation::{
        NSNotification, NSNotificationCenter, NSObjectProtocol, NSOperationQueue, NSProcessInfo,
        NSProcessInfoThermalStateDidChangeNotification,
    };
    use objc2_ui_kit::{
        UIApplication, UIApplicationDidBecomeActiveNotification,
        UIApplicationDidEnterBackgroundNotification,
        UIApplicationDidReceiveMemoryWarningNotification,
        UIApplicationWillEnterForegroundNotification,
    };
    use solor::platform::{AppLifecycle, MemoryTrimLevel, ThermalState, WindowSubscription};
    use std::{
        cell::{Cell, RefCell},
        ptr::NonNull,
        rc::Rc,
    };

    /// Reads the application's current foreground or background state on the UI thread.
    pub fn app_lifecycle() -> Result<AppLifecycle> {
        let mtm = MainThreadMarker::new().context("read app lifecycle on the main thread")?;
        let state = UIApplication::sharedApplication(mtm).applicationState();
        Ok(lifecycle_from_app_state_raw(state.0))
    }

    /// Observes application foreground and background transitions on the main UI thread.
    pub fn observe_app_lifecycle(
        listener: impl FnMut(AppLifecycle) + 'static,
    ) -> Result<WindowSubscription> {
        let mtm = MainThreadMarker::new().context("observe app lifecycle on the main thread")?;
        let center = NSNotificationCenter::defaultCenter();
        let initial = lifecycle_from_app_state_raw(
            UIApplication::sharedApplication(mtm).applicationState().0,
        );
        let shared = Rc::new(MainThreadBound::new(
            (
                Cell::new(initial),
                RefCell::new(Box::new(listener) as Box<dyn FnMut(AppLifecycle)>),
            ),
            mtm,
        ));

        #[allow(unsafe_code)]
        // SAFETY: UIKit notification names are immutable static constants.
        let events = unsafe {
            [
                (
                    UIApplicationDidBecomeActiveNotification,
                    AppLifecycle::Foreground,
                ),
                (
                    UIApplicationWillEnterForegroundNotification,
                    AppLifecycle::Foreground,
                ),
                (
                    UIApplicationDidEnterBackgroundNotification,
                    AppLifecycle::Background,
                ),
            ]
        };

        let mut tokens: Vec<Retained<ProtocolObject<dyn NSObjectProtocol>>> =
            Vec::with_capacity(events.len());
        for (name, phase) in events {
            let shared = shared.clone();
            let block = RcBlock::new(move |_: NonNull<NSNotification>| {
                if let Some(main) = MainThreadMarker::new() {
                    let (current, cb) = shared.get(main);
                    if current.replace(phase) != phase {
                        cb.borrow_mut()(phase);
                    }
                }
            });
            #[allow(unsafe_code)]
            // SAFETY: Registered on `NSOperationQueue::mainQueue()` and removed on subscription drop.
            let token = unsafe {
                center.addObserverForName_object_queue_usingBlock(
                    Some(name),
                    None,
                    Some(&NSOperationQueue::mainQueue()),
                    &block,
                )
            };
            tokens.push(token);
        }

        Ok(WindowSubscription::new(move || {
            #[allow(unsafe_code)]
            // SAFETY: Removing tokens registered on `center` above.
            unsafe {
                for token in tokens {
                    center.removeObserver((*token).as_ref());
                }
            }
        }))
    }

    /// Reads the current system thermal state.
    pub fn thermal_state() -> Result<ThermalState> {
        let raw = NSProcessInfo::processInfo().thermalState().0;
        Ok(thermal_from_raw(raw))
    }

    /// Observes system thermal state changes on the main UI thread.
    pub fn observe_thermal_state(
        listener: impl FnMut(ThermalState) + 'static,
    ) -> Result<WindowSubscription> {
        let mtm = MainThreadMarker::new().context("observe thermal state on the main thread")?;
        let center = NSNotificationCenter::defaultCenter();
        let initial = thermal_from_raw(NSProcessInfo::processInfo().thermalState().0);
        let shared = Rc::new(MainThreadBound::new(
            (
                Cell::new(initial),
                RefCell::new(Box::new(listener) as Box<dyn FnMut(ThermalState)>),
            ),
            mtm,
        ));
        let block = RcBlock::new(move |_: NonNull<NSNotification>| {
            if let Some(main) = MainThreadMarker::new() {
                let next = thermal_from_raw(NSProcessInfo::processInfo().thermalState().0);
                let (current, cb) = shared.get(main);
                if current.replace(next) != next {
                    cb.borrow_mut()(next);
                }
            }
        });
        #[allow(unsafe_code)]
        // SAFETY: Notification name is a static Foundation constant; observer is removed on drop.
        let token = unsafe {
            center.addObserverForName_object_queue_usingBlock(
                Some(NSProcessInfoThermalStateDidChangeNotification),
                None,
                Some(&NSOperationQueue::mainQueue()),
                &block,
            )
        };
        Ok(WindowSubscription::new(move || {
            #[allow(unsafe_code)]
            // SAFETY: Removing observer token registered on `center` above.
            unsafe {
                center.removeObserver((*token).as_ref());
            }
        }))
    }

    /// Observes system memory warnings and background UI-hidden trim requests on the main UI thread.
    pub fn observe_memory_trim(
        listener: impl FnMut(MemoryTrimLevel) + 'static,
    ) -> Result<WindowSubscription> {
        let mtm = MainThreadMarker::new().context("observe memory trim on the main thread")?;
        let center = NSNotificationCenter::defaultCenter();
        let shared = Rc::new(MainThreadBound::new(
            RefCell::new(Box::new(listener) as Box<dyn FnMut(MemoryTrimLevel)>),
            mtm,
        ));

        #[allow(unsafe_code)]
        // SAFETY: UIKit notification names are immutable static constants.
        let events = unsafe {
            [
                (
                    UIApplicationDidReceiveMemoryWarningNotification,
                    MemoryTrimLevel::Critical,
                ),
                (
                    UIApplicationDidEnterBackgroundNotification,
                    MemoryTrimLevel::UiHidden,
                ),
            ]
        };

        let mut tokens: Vec<Retained<ProtocolObject<dyn NSObjectProtocol>>> =
            Vec::with_capacity(events.len());
        for (name, level) in events {
            let shared = shared.clone();
            let block = RcBlock::new(move |_: NonNull<NSNotification>| {
                if let Some(main) = MainThreadMarker::new() {
                    shared.get(main).borrow_mut()(level);
                }
            });
            #[allow(unsafe_code)]
            // SAFETY: Registered on `NSOperationQueue::mainQueue()` and removed on drop.
            let token = unsafe {
                center.addObserverForName_object_queue_usingBlock(
                    Some(name),
                    None,
                    Some(&NSOperationQueue::mainQueue()),
                    &block,
                )
            };
            tokens.push(token);
        }

        Ok(WindowSubscription::new(move || {
            #[allow(unsafe_code)]
            // SAFETY: Removing tokens registered on `center` above.
            unsafe {
                for token in tokens {
                    center.removeObserver((*token).as_ref());
                }
            }
        }))
    }
}

#[cfg(test)]
#[path = "../tests/unit/resources.rs"]
mod tests;
