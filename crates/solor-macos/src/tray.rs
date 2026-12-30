//! System menu bar status item (`NSStatusBar` / `NSStatusItem`) for macOS.

use crate::menu::{SolorMenuTarget, build_popup_menu};
use anyhow::{Context as _, Result, ensure};
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained, sel,
};
use objc2_app_kit::{
    NSApplication, NSEventMask, NSEventModifierFlags, NSEventType, NSImage, NSMenu, NSStatusBar,
    NSStatusBarButton, NSStatusItem, NSVariableStatusItemLength,
};
use objc2_foundation::{NSObject, NSObjectProtocol, NSPoint, NSSize, NSString};
use solor::{
    ImageAsset,
    platform::{ApplicationSender, TrayEvent, TrayOptions, WindowBackground},
};
use std::{
    cell::RefCell,
    rc::{Rc, Weak},
};

const TARGET_ICON_POINTS: f64 = 18.0;
const TARGET_ICON_PIXELS: u32 = 36;

/// Select the best icon variant for the macOS menu bar (preferring >= 36px for 2x Retina)
/// and compute its point size in the menu bar.
pub(crate) fn select_tray_icon(icons: &[ImageAsset]) -> Result<(&ImageAsset, NSSize)> {
    let image = icons
        .iter()
        .min_by_key(|image| {
            let dims = image.dimensions();
            let side = dims.width.min(dims.height);
            (side < TARGET_ICON_PIXELS, side.abs_diff(TARGET_ICON_PIXELS))
        })
        .context("missing tray icon")?;
    let dims = image.dimensions();
    let max_side = f64::from(dims.width.max(dims.height)).max(1.0);
    let scale = if max_side <= TARGET_ICON_POINTS {
        1.0
    } else {
        TARGET_ICON_POINTS / max_side
    };
    let size = NSSize::new(
        (f64::from(dims.width) * scale).max(1.0),
        (f64::from(dims.height) * scale).max(1.0),
    );
    Ok((image, size))
}

fn build_tray_image(icons: &[ImageAsset]) -> Result<Retained<NSImage>> {
    let (asset, point_size) = select_tray_icon(icons)?;
    let size = asset.dimensions();
    let mut pixels = Vec::with_capacity(asset.pixels().len() * 4);
    for &[r, g, b, a] in asset.pixels() {
        pixels.extend_from_slice(&[r, g, b, a]);
    }
    let cg_image = crate::buffer::create_cg_image(&pixels, size, WindowBackground::Transparent)?;
    Ok(NSImage::initWithCGImage_size(
        NSImage::alloc(),
        &cg_image,
        point_size,
    ))
}

struct TrayActionIvars {
    on_click: RefCell<Option<Rc<dyn Fn()>>>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = TrayActionIvars]
    struct SolorTrayTarget;

    unsafe impl NSObjectProtocol for SolorTrayTarget {}

    impl SolorTrayTarget {
        #[unsafe(method(onStatusButtonClick:))]
        fn on_status_button_click(&self, _sender: Option<&NSStatusBarButton>) {
            let handler = self.ivars().on_click.borrow().clone();
            if let Some(handler) = handler {
                handler();
            }
        }
    }
);

impl SolorTrayTarget {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let allocated = mtm.alloc::<Self>().set_ivars(TrayActionIvars {
            on_click: RefCell::new(None),
        });
        #[allow(unsafe_code)]
        // SAFETY: `NSObject::init` initializes a freshly allocated `SolorTrayTarget`.
        unsafe {
            msg_send![super(allocated), init]
        }
    }

    fn set_handler(&self, handler: Rc<dyn Fn()>) {
        *self.ivars().on_click.borrow_mut() = Some(handler);
    }

    fn clear_handler(&self) {
        *self.ivars().on_click.borrow_mut() = None;
    }
}

struct TrayContent {
    menu: Retained<NSMenu>,
    actions: Vec<String>,
}

struct Inner {
    mtm: MainThreadMarker,
    status_item: Retained<NSStatusItem>,
    menu_target: Retained<SolorMenuTarget>,
    click_target: Retained<SolorTrayTarget>,
    events: ApplicationSender<TrayEvent>,
    content: RefCell<Option<TrayContent>>,
}

/// A published macOS menu bar status item. Dropping it removes the item from `NSStatusBar`.
pub struct StatusNotifier(Rc<Inner>);

impl StatusNotifier {
    /// Publishes an item in the macOS system status bar on the main UI thread.
    pub fn new(options: TrayOptions, events: ApplicationSender<TrayEvent>) -> Result<Self> {
        let mtm = MainThreadMarker::new().context("system tray must run on the macOS UI thread")?;
        options.menu.validate()?;
        ensure!(
            !options.tooltip.contains('\0'),
            "tray tooltip contains a null byte"
        );

        let image = build_tray_image(options.icons())?;
        let menu_target = SolorMenuTarget::new(mtm);
        let click_target = SolorTrayTarget::new(mtm);
        let (menu, actions) = build_popup_menu(&options.menu, &menu_target, mtm);

        let status_bar = NSStatusBar::systemStatusBar();
        let status_item = status_bar.statusItemWithLength(NSVariableStatusItemLength);
        let button = status_item
            .button(mtm)
            .context("NSStatusItem created without a status bar button")?;

        button.setImage(Some(&image));
        let tooltip = (!options.tooltip.is_empty()).then(|| NSString::from_str(&options.tooltip));
        button.setToolTip(tooltip.as_deref());
        let _ = button.sendActionOn(NSEventMask::LeftMouseUp | NSEventMask::RightMouseUp);
        #[allow(unsafe_code)]
        // SAFETY: `click_target` lives inside `Inner` longer than the status item.
        unsafe {
            button.setTarget(Some(&click_target));
            button.setAction(Some(sel!(onStatusButtonClick:)));
        }

        let inner = Rc::new(Inner {
            mtm,
            status_item,
            menu_target,
            click_target,
            events,
            content: RefCell::new(Some(TrayContent { menu, actions })),
        });

        let weak_for_menu: Weak<Inner> = Rc::downgrade(&inner);
        inner.menu_target.set_handler(Rc::new(move |tag| {
            let Some(inner) = weak_for_menu.upgrade() else {
                return;
            };
            let action = {
                let guard = inner.content.borrow();
                guard.as_ref().and_then(|c| {
                    usize::try_from(tag)
                        .ok()
                        .and_then(|idx| c.actions.get(idx).cloned())
                })
            };
            if let Some(id) = action {
                let _ = inner.events.try_send(TrayEvent::MenuAction(id));
            }
        }));

        let weak_for_click: Weak<Inner> = Rc::downgrade(&inner);
        inner.click_target.set_handler(Rc::new(move || {
            let Some(inner) = weak_for_click.upgrade() else {
                return;
            };
            let event = NSApplication::sharedApplication(inner.mtm).currentEvent();
            let secondary = event.as_ref().is_some_and(|e| {
                e.r#type() == NSEventType::RightMouseUp
                    || e.modifierFlags().contains(NSEventModifierFlags::Control)
            });
            if secondary {
                let _ = inner.events.try_send(TrayEvent::SecondaryActivate);
                let menu = inner
                    .content
                    .borrow()
                    .as_ref()
                    .filter(|c| c.menu.numberOfItems() > 0)
                    .map(|c| c.menu.clone());
                if let Some(menu) = menu
                    && let Some(button) = inner.status_item.button(inner.mtm)
                {
                    let bounds = button.bounds();
                    let _ = menu.popUpMenuPositioningItem_atLocation_inView(
                        None,
                        NSPoint::new(0.0, bounds.size.height + 4.0),
                        Some(&button),
                    );
                }
            } else {
                let _ = inner.events.try_send(TrayEvent::Activate);
            }
        }));

        Ok(Self(inner))
    }

    /// Replaces the icon, tooltip, and menu of the published status item.
    pub fn update(&self, options: TrayOptions) -> Result<()> {
        options.menu.validate()?;
        ensure!(
            !options.tooltip.contains('\0'),
            "tray tooltip contains a null byte"
        );
        let image = build_tray_image(options.icons())?;
        let (menu, actions) = build_popup_menu(&options.menu, &self.0.menu_target, self.0.mtm);

        let button = self
            .0
            .status_item
            .button(self.0.mtm)
            .context("NSStatusItem status bar button unavailable")?;
        button.setImage(Some(&image));
        let tooltip = (!options.tooltip.is_empty()).then(|| NSString::from_str(&options.tooltip));
        button.setToolTip(tooltip.as_deref());
        *self.0.content.borrow_mut() = Some(TrayContent { menu, actions });
        Ok(())
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        self.click_target.clear_handler();
        self.menu_target.clear_handler();
        *self.content.borrow_mut() = None;
        if let Some(button) = self.status_item.button(self.mtm) {
            #[allow(unsafe_code)]
            // SAFETY: Clearing target/action before removing the item from the status bar.
            unsafe {
                button.setTarget(None);
                button.setAction(None);
            }
        }
        NSStatusBar::systemStatusBar().removeStatusItem(&self.status_item);
    }
}

#[cfg(test)]
#[path = "../tests/unit/tray.rs"]
mod tests;
