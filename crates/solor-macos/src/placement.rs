//! Display metadata and AppKit-to-Solor window placement conversions.

use crate::wake::MacWake;
use block2::RcBlock;
use dispatch2::MainThreadBound;
use objc2::{MainThreadMarker, msg_send, rc::Retained, runtime::ProtocolObject, sel};
use objc2_app_kit::{NSApplicationDidChangeScreenParametersNotification, NSScreen, NSWindow};
use objc2_foundation::{
    NSNotification, NSNotificationCenter, NSNumber, NSObjectProtocol, NSOperationQueue, NSPoint,
    NSRect, NSSize, NSString,
};
use solor::{
    layout::{Origin, Size},
    platform::{DisplayInfo, WindowListeners, WindowPlacement, WindowSubscription},
    px,
    raster::Clip,
};
use std::{
    cell::{Cell, RefCell},
    io,
    ptr::NonNull,
    rc::Rc,
    sync::Arc,
};

pub(crate) fn screen_number(screen: &NSScreen) -> Option<u32> {
    let key = NSString::from_str("NSScreenNumber");
    let description = screen.deviceDescription();
    let value = description.objectForKey(&key)?;
    let number = value.downcast_ref::<NSNumber>()?;
    Some(number.unsignedIntValue())
}

pub(crate) fn display_info_from_screen(
    screen: &NSScreen,
    primary_height: f64,
    is_primary: bool,
) -> io::Result<DisplayInfo> {
    let number = screen_number(screen).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "NSScreen missing NSScreenNumber metadata",
        )
    })?;
    let raw_name = screen.localizedName().to_string();
    let name = if raw_name.is_empty() {
        format!("Display {number}")
    } else {
        raw_name
    };
    let raw_scale = screen.backingScaleFactor();
    let scale = if raw_scale.is_finite() && raw_scale > 0.0 {
        raw_scale
    } else {
        1.0
    };
    let bounds = rect_to_physical_clip(screen.frame(), primary_height, scale);
    let work_area = rect_to_physical_clip(screen.visibleFrame(), primary_height, scale);
    #[allow(unsafe_code)]
    // SAFETY: Checking `respondsToSelector:` on main thread for macOS 12+ `NSScreen.maximumFramesPerSecond`.
    let has_max_fps: bool =
        unsafe { msg_send![screen, respondsToSelector: sel!(maximumFramesPerSecond)] };
    let refresh_rate_hz = if has_max_fps {
        let fps = screen.maximumFramesPerSecond();
        u32::try_from(fps).ok().filter(|&hz| hz > 1)
    } else {
        None
    };

    Ok(DisplayInfo {
        id: number.to_string(),
        name,
        primary: is_primary,
        bounds,
        work_area,
        scale_factor: scale,
        refresh_rate_hz,
    })
}

pub(crate) fn all_screens(mtm: MainThreadMarker) -> Vec<Retained<NSScreen>> {
    let screens = NSScreen::screens(mtm);
    (0..screens.count())
        .map(|idx| screens.objectAtIndex(idx))
        .collect()
}

pub(crate) fn primary_screen_height(screens: &[Retained<NSScreen>], mtm: MainThreadMarker) -> f64 {
    screens
        .first()
        .map(|s| s.frame().size.height)
        .or_else(|| NSScreen::mainScreen(mtm).map(|s| s.frame().size.height))
        .unwrap_or(0.0)
}

pub(crate) fn display_for_window(
    window: &NSWindow,
) -> io::Result<(DisplayInfo, Retained<NSScreen>)> {
    let mtm = MainThreadMarker::from(window);
    let screens = all_screens(mtm);
    let primary_height = primary_screen_height(&screens, mtm);
    let screen = window
        .screen()
        .or_else(|| NSScreen::mainScreen(mtm))
        .or_else(|| screens.first().cloned())
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no active NSScreen available"))?;
    let target_id = screen_number(&screen);
    let is_primary = screens
        .first()
        .and_then(|first| screen_number(first))
        .is_some_and(|first_id| Some(first_id) == target_id);
    let info = display_info_from_screen(&screen, primary_height, is_primary)?;
    Ok((info, screen))
}

pub(crate) fn find_screen_by_id(
    display_id: &str,
    mtm: MainThreadMarker,
) -> Option<Retained<NSScreen>> {
    all_screens(mtm)
        .into_iter()
        .find(|screen| screen_number(screen).is_some_and(|id| id.to_string() == display_id))
}

pub(crate) fn displays(mtm: MainThreadMarker) -> io::Result<Vec<DisplayInfo>> {
    let screens = all_screens(mtm);
    let primary_height = primary_screen_height(&screens, mtm);
    let mut result = screens
        .iter()
        .enumerate()
        .map(|(index, screen)| display_info_from_screen(screen, primary_height, index == 0))
        .collect::<io::Result<Vec<_>>>()?;
    result.sort_by(|a, b| b.primary.cmp(&a.primary).then_with(|| a.id.cmp(&b.id)));
    Ok(result)
}

pub(crate) struct DisplayWatcher {
    center: Retained<NSNotificationCenter>,
    token: Retained<ProtocolObject<dyn NSObjectProtocol>>,
    dirty: Rc<Cell<bool>>,
    snapshot: RefCell<Vec<DisplayInfo>>,
    listeners: WindowListeners<Vec<DisplayInfo>>,
}

impl DisplayWatcher {
    pub(crate) fn new(mtm: MainThreadMarker, wake: Arc<MacWake>) -> io::Result<Rc<Self>> {
        let initial = displays(mtm)?;
        let dirty = Rc::new(Cell::new(false));
        let bound_dirty = MainThreadBound::new(Rc::downgrade(&dirty), mtm);
        let center = NSNotificationCenter::defaultCenter();
        let callback = RcBlock::new(move |_: NonNull<NSNotification>| {
            if let Some(main) = MainThreadMarker::new()
                && let Some(flag) = bound_dirty.get(main).upgrade()
            {
                flag.set(true);
                wake.schedule_tick();
            }
        });
        #[allow(unsafe_code)]
        // SAFETY: `NSApplicationDidChangeScreenParametersNotification` is a framework constant
        // delivered on the main operation queue; the block only touches a main-thread weak flag
        // and schedules the `Send + Sync` wakeup handle.
        let token = unsafe {
            center.addObserverForName_object_queue_usingBlock(
                Some(NSApplicationDidChangeScreenParametersNotification),
                None,
                Some(&NSOperationQueue::mainQueue()),
                &callback,
            )
        };
        Ok(Rc::new(Self {
            center,
            token,
            dirty,
            snapshot: RefCell::new(initial),
            listeners: WindowListeners::default(),
        }))
    }

    pub(crate) fn observe(&self, listener: Box<dyn FnMut(Vec<DisplayInfo>)>) -> WindowSubscription {
        self.listeners.observe(listener)
    }

    pub(crate) fn dispatch(&self, mtm: MainThreadMarker) {
        if !self.dirty.replace(false) {
            return;
        }
        match displays(mtm) {
            Ok(current) if current != *self.snapshot.borrow() => {
                self.snapshot.replace(current.clone());
                self.listeners.notify(current);
            }
            Err(error) => log::warn!("Failed to refresh macOS displays: {error}"),
            _ => {}
        }
    }
}

impl Drop for DisplayWatcher {
    fn drop(&mut self) {
        #[allow(unsafe_code)]
        // SAFETY: `self.token` was registered on `self.center` and is removed once on drop.
        unsafe {
            self.center.removeObserver((*self.token).as_ref());
        }
    }
}

pub(crate) fn rect_to_physical_clip(rect: NSRect, primary_height: f64, scale: f64) -> Clip {
    let left = (rect.origin.x * scale).round() as i64;
    let right = ((rect.origin.x + rect.size.width) * scale).round() as i64;
    let top_logical = primary_height - (rect.origin.y + rect.size.height);
    let bottom_logical = primary_height - rect.origin.y;
    let top = (top_logical * scale).round() as i64;
    let bottom = (bottom_logical * scale).round() as i64;
    Clip {
        left,
        top,
        right,
        bottom,
    }
}

pub(crate) fn placement_from_bounds(
    display_id: String,
    normal_frame: NSRect,
    content_size: Size,
    visible_frame: NSRect,
    maximized: bool,
    fullscreen: bool,
) -> WindowPlacement {
    let x = normal_frame.origin.x - visible_frame.origin.x;
    let y = (visible_frame.origin.y + visible_frame.size.height)
        - (normal_frame.origin.y + normal_frame.size.height);
    WindowPlacement {
        display_id,
        position: Origin {
            x: px(x as f32),
            y: px(y as f32),
        },
        size: content_size,
        maximized,
        fullscreen,
    }
}

pub(crate) fn clamp_content_size(
    size: Size,
    min_size: Option<Size>,
    max_size: Option<Size>,
) -> io::Result<Size> {
    let w = size.width.get();
    let h = size.height.get();
    if !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "window size must be finite and positive",
        ));
    }
    let min_w = min_size.map_or(1.0_f32, |m| m.width.get().max(1.0));
    let min_h = min_size.map_or(1.0_f32, |m| m.height.get().max(1.0));
    let max_w = max_size.map_or(f32::INFINITY, |m| m.width.get().max(min_w));
    let max_h = max_size.map_or(f32::INFINITY, |m| m.height.get().max(min_h));
    Ok(Size {
        width: px(w.clamp(min_w, max_w)),
        height: px(h.clamp(min_h, max_h)),
    })
}

pub(crate) fn target_appkit_frame(
    visible_frame: NSRect,
    position: Origin,
    outer_size: NSSize,
    clamp_into_work_area: bool,
) -> io::Result<NSRect> {
    let px_x = f64::from(position.x);
    let px_y = f64::from(position.y);
    if !px_x.is_finite() || !px_y.is_finite() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "window position must be finite",
        ));
    }
    let mut x = visible_frame.origin.x + px_x;
    let mut y = (visible_frame.origin.y + visible_frame.size.height) - px_y - outer_size.height;

    let min_x = visible_frame.origin.x;
    let max_x = min_x + (visible_frame.size.width - outer_size.width).max(0.0);
    let min_y = visible_frame.origin.y;
    let max_y = min_y + (visible_frame.size.height - outer_size.height).max(0.0);

    let completely_outside = x + outer_size.width <= min_x
        || x >= visible_frame.origin.x + visible_frame.size.width
        || y + outer_size.height <= min_y
        || y >= visible_frame.origin.y + visible_frame.size.height;

    if clamp_into_work_area || completely_outside {
        x = x.clamp(min_x, max_x);
        y = y.clamp(min_y, max_y);
    }

    Ok(NSRect::new(NSPoint::new(x, y), outer_size))
}

#[cfg(test)]
#[path = "../tests/unit/placement.rs"]
mod tests;
