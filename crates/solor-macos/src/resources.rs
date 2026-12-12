use std::{
    cell::{Cell, RefCell},
    ffi::c_void,
    ptr::NonNull,
    rc::Rc,
};

use anyhow::{Context, Result};
use block2::RcBlock;
use dispatch2::{
    _dispatch_source_type_memorypressure, DispatchObject, DispatchQueue, DispatchRetained,
    DispatchSource, MainThreadBound, dispatch_source_memorypressure_flags_t,
    dispatch_source_type_t,
};
use objc2::{MainThreadMarker, rc::Retained, runtime::ProtocolObject};
use objc2_app_kit::{
    NSApplication, NSApplicationDidBecomeActiveNotification,
    NSApplicationDidChangeOcclusionStateNotification, NSApplicationDidHideNotification,
    NSApplicationDidResignActiveNotification, NSApplicationDidUnhideNotification,
    NSApplicationOcclusionState,
};
use objc2_foundation::{
    NSNotification, NSNotificationCenter, NSObjectProtocol, NSOperationQueue, NSProcessInfo,
    NSProcessInfoThermalState, NSProcessInfoThermalStateDidChangeNotification,
};
use solor::platform::{AppLifecycle, MemoryTrimLevel, ThermalState, WindowSubscription};

pub(crate) fn map_thermal_state(state: NSProcessInfoThermalState) -> ThermalState {
    match state {
        NSProcessInfoThermalState::Nominal => ThermalState::Nominal,
        NSProcessInfoThermalState::Fair => ThermalState::Fair,
        NSProcessInfoThermalState::Serious => ThermalState::Serious,
        NSProcessInfoThermalState::Critical => ThermalState::Critical,
        _ => ThermalState::Critical,
    }
}

pub(crate) fn lifecycle_from_flags(
    active: bool,
    hidden: bool,
    occluded_visible: bool,
) -> AppLifecycle {
    if !hidden && (active || occluded_visible) {
        AppLifecycle::Foreground
    } else {
        AppLifecycle::Background
    }
}

pub(crate) fn memory_trim_from_pressure_flags(flags: usize) -> Option<MemoryTrimLevel> {
    if (flags & dispatch_source_memorypressure_flags_t::DISPATCH_MEMORYPRESSURE_CRITICAL.0 as usize)
        != 0
    {
        Some(MemoryTrimLevel::Critical)
    } else if (flags
        & dispatch_source_memorypressure_flags_t::DISPATCH_MEMORYPRESSURE_WARN.0 as usize)
        != 0
    {
        Some(MemoryTrimLevel::Moderate)
    } else {
        None
    }
}

/// Reads the application's current foreground or background state on the UI thread.
pub fn app_lifecycle() -> Result<AppLifecycle> {
    let mtm = MainThreadMarker::new().context("read app lifecycle on the main thread")?;
    Ok(current_lifecycle(mtm))
}

fn current_lifecycle(mtm: MainThreadMarker) -> AppLifecycle {
    let app = NSApplication::sharedApplication(mtm);
    let active = app.isActive();
    let hidden = app.isHidden();
    let visible = app
        .occlusionState()
        .contains(NSApplicationOcclusionState::Visible);
    lifecycle_from_flags(active, hidden, visible)
}

/// Observes application foreground and background transitions on the main UI thread.
pub fn observe_app_lifecycle(
    listener: impl FnMut(AppLifecycle) + 'static,
) -> Result<WindowSubscription> {
    let mtm = MainThreadMarker::new().context("observe app lifecycle on the main thread")?;
    let center = NSNotificationCenter::defaultCenter();
    let initial = current_lifecycle(mtm);
    let state = Rc::new((
        Cell::new(initial),
        RefCell::new(Box::new(listener) as Box<dyn FnMut(AppLifecycle)>),
    ));
    let bound = ArcOrRcMain(Rc::new(MainThreadBound::new(state, mtm)));

    #[allow(unsafe_code)]
    // SAFETY: All `NSApplicationDid*Notification` statics are immutable AppKit constants.
    let names = unsafe {
        [
            NSApplicationDidBecomeActiveNotification,
            NSApplicationDidResignActiveNotification,
            NSApplicationDidHideNotification,
            NSApplicationDidUnhideNotification,
            NSApplicationDidChangeOcclusionStateNotification,
        ]
    };

    let mut tokens: Vec<Retained<ProtocolObject<dyn NSObjectProtocol>>> =
        Vec::with_capacity(names.len());
    for name in names {
        let bound = bound.clone();
        let callback = RcBlock::new(move |_: NonNull<NSNotification>| {
            if let Some(main) = MainThreadMarker::new() {
                let next = current_lifecycle(main);
                let cell_and_cb = bound.0.get(main);
                if cell_and_cb.0.replace(next) != next {
                    cell_and_cb.1.borrow_mut()(next);
                }
            }
        });
        #[allow(unsafe_code)]
        // SAFETY: `name` is an immutable AppKit notification constant and callbacks run on
        // `NSOperationQueue::mainQueue()`.
        let token = unsafe {
            center.addObserverForName_object_queue_usingBlock(
                Some(name),
                None,
                Some(&NSOperationQueue::mainQueue()),
                &callback,
            )
        };
        tokens.push(token);
    }

    Ok(WindowSubscription::new(move || {
        #[allow(unsafe_code)]
        // SAFETY: Each token was registered on `center` above and is removed once on drop.
        unsafe {
            for token in tokens {
                center.removeObserver((*token).as_ref());
            }
        }
    }))
}

/// Reads the current system thermal state.
pub fn thermal_state() -> Result<ThermalState> {
    let state = NSProcessInfo::processInfo().thermalState();
    Ok(map_thermal_state(state))
}

/// Observes system thermal state changes on the main UI thread.
pub fn observe_thermal_state(
    listener: impl FnMut(ThermalState) + 'static,
) -> Result<WindowSubscription> {
    let mtm = MainThreadMarker::new().context("observe thermal state on the main thread")?;
    let center = NSNotificationCenter::defaultCenter();
    let initial = map_thermal_state(NSProcessInfo::processInfo().thermalState());
    let state = Rc::new((
        Cell::new(initial),
        RefCell::new(Box::new(listener) as Box<dyn FnMut(ThermalState)>),
    ));
    let bound = ArcOrRcMain(Rc::new(MainThreadBound::new(state, mtm)));
    let callback = RcBlock::new(move |_: NonNull<NSNotification>| {
        if let Some(main) = MainThreadMarker::new() {
            let next = map_thermal_state(NSProcessInfo::processInfo().thermalState());
            let cell_and_cb = bound.0.get(main);
            if cell_and_cb.0.replace(next) != next {
                cell_and_cb.1.borrow_mut()(next);
            }
        }
    });
    #[allow(unsafe_code)]
    // SAFETY: `NSProcessInfoThermalStateDidChangeNotification` is an immutable Foundation
    // constant and callbacks run on `NSOperationQueue::mainQueue()`.
    let token = unsafe {
        center.addObserverForName_object_queue_usingBlock(
            Some(NSProcessInfoThermalStateDidChangeNotification),
            None,
            Some(&NSOperationQueue::mainQueue()),
            &callback,
        )
    };
    Ok(WindowSubscription::new(move || {
        #[allow(unsafe_code)]
        // SAFETY: Token was registered on `center` above.
        unsafe {
            center.removeObserver((*token).as_ref());
        }
    }))
}

type MemoryTrimCallback = Rc<RefCell<Box<dyn FnMut(MemoryTrimLevel)>>>;

struct MemoryPressureContext {
    source: NonNull<DispatchSource>,
    listener: MainThreadBound<MemoryTrimCallback>,
}

/// Observes macOS memory-pressure events and application-hidden transitions on the main UI thread.
pub fn observe_memory_trim(
    listener: impl FnMut(MemoryTrimLevel) + 'static,
) -> Result<WindowSubscription> {
    let mtm = MainThreadMarker::new().context("observe memory trim on the main thread")?;
    let shared_cb: MemoryTrimCallback = Rc::new(RefCell::new(Box::new(listener)));
    let center = NSNotificationCenter::defaultCenter();

    let hide_bound = ArcOrRcMain(Rc::new(MainThreadBound::new(shared_cb.clone(), mtm)));
    let hide_callback = RcBlock::new(move |_: NonNull<NSNotification>| {
        if let Some(main) = MainThreadMarker::new() {
            hide_bound.0.get(main).borrow_mut()(MemoryTrimLevel::UiHidden);
        }
    });
    #[allow(unsafe_code)]
    // SAFETY: `NSApplicationDidHideNotification` is an immutable AppKit constant and callbacks
    // execute on the main queue.
    let hide_token = unsafe {
        center.addObserverForName_object_queue_usingBlock(
            Some(NSApplicationDidHideNotification),
            None,
            Some(&NSOperationQueue::mainQueue()),
            &hide_callback,
        )
    };

    let mask = (dispatch_source_memorypressure_flags_t::DISPATCH_MEMORYPRESSURE_WARN.0
        | dispatch_source_memorypressure_flags_t::DISPATCH_MEMORYPRESSURE_CRITICAL.0)
        as usize;
    #[allow(unsafe_code)]
    // SAFETY: Creates a memory-pressure dispatch source targeting `DispatchQueue::main()`, attaches
    // a boxed `MemoryPressureContext` freed in `memory_pressure_cancel`, and activates the source.
    let source: DispatchRetained<DispatchSource> = unsafe {
        let source = DispatchSource::new(
            (&raw const _dispatch_source_type_memorypressure) as dispatch_source_type_t,
            0,
            mask,
            Some(DispatchQueue::main()),
        );
        let ctx = Box::into_raw(Box::new(MemoryPressureContext {
            source: NonNull::from(&*source),
            listener: MainThreadBound::new(shared_cb, mtm),
        }));
        source.set_context(ctx.cast());
        source.set_event_handler_f(memory_pressure_event);
        source.set_cancel_handler_f(memory_pressure_cancel);
        source.activate();
        source
    };

    Ok(WindowSubscription::new(move || {
        source.cancel();
        #[allow(unsafe_code)]
        // SAFETY: `hide_token` was registered on `center` above.
        unsafe {
            center.removeObserver((*hide_token).as_ref());
        }
    }))
}

#[derive(Clone)]
struct ArcOrRcMain<T: 'static>(Rc<MainThreadBound<T>>);

#[allow(unsafe_code)]
// SAFETY: Inner `MainThreadBound<T>` enforces main-thread access before touching `!Send` `T`,
// and AppKit delivers notifications registered on `NSOperationQueue::mainQueue()` exclusively on
// the main thread.
unsafe impl<T: 'static> Send for ArcOrRcMain<T> {}

#[allow(unsafe_code)]
// SAFETY: Same main-thread guarantee as `Send` above.
unsafe impl<T: 'static> Sync for ArcOrRcMain<T> {}

extern "C" fn memory_pressure_event(ctx: *mut c_void) {
    let Some(ctx_ptr) = NonNull::new(ctx.cast::<MemoryPressureContext>()) else {
        return;
    };
    #[allow(unsafe_code)]
    // SAFETY: Registered via `dispatch_source_set_event_handler_f` on `DispatchQueue::main()`.
    // `ctx` and `ctx_ref.source` remain valid until `memory_pressure_cancel` runs after all
    // pending event handlers finish.
    let (ctx_ref, flags) = unsafe {
        let ctx_ref = ctx_ptr.as_ref();
        let flags = ctx_ref.source.as_ref().data();
        (ctx_ref, flags)
    };
    if let Some(level) = memory_trim_from_pressure_flags(flags)
        && let Some(main) = MainThreadMarker::new()
    {
        ctx_ref.listener.get(main).borrow_mut()(level);
    }
}

extern "C" fn memory_pressure_cancel(ctx: *mut c_void) {
    if !ctx.is_null() {
        #[allow(unsafe_code)]
        // SAFETY: Invoked once by libdispatch after the source is cancelled and no further event
        // handlers will run, freeing the `Box<MemoryPressureContext>` allocated in `observe_memory_trim`.
        unsafe {
            drop(Box::from_raw(ctx.cast::<MemoryPressureContext>()));
        }
    }
}

#[cfg(test)]
#[path = "../tests/unit/resources.rs"]
mod tests;
