use super::Application;
use anyhow::Result;
pub use solor::platform::{TrayEvent, TrayOptions};
#[cfg(target_os = "linux")]
use std::{
    cell::RefCell,
    rc::{Rc, Weak},
};

/// A UI-thread handle to an application-owned tray item. Clones refer to the same item.
#[derive(Clone)]
pub struct TrayHandle {
    #[cfg(target_os = "linux")]
    item: Weak<RefCell<Option<solor_linux::StatusNotifier>>>,
    #[cfg(not(target_os = "linux"))]
    unavailable: std::convert::Infallible,
}

impl Application {
    /// Publishes a system tray item and dispatches its events on the UI thread.
    /// The application keeps running without windows until the item is removed.
    /// On Linux a desktop with StatusNotifierItem support displays the item.
    /// Other hosts return an unsupported-operation error.
    pub fn create_tray(
        &self,
        options: TrayOptions,
        receive: impl FnMut(&Application, &TrayHandle, TrayEvent) + 'static,
    ) -> Result<TrayHandle> {
        #[cfg(target_os = "linux")]
        {
            let item = Rc::new(RefCell::new(None));
            let handle = TrayHandle {
                item: Rc::downgrade(&item),
            };
            let mut receive = receive;
            let events = self.channel(64, {
                let item = item.clone();
                let handle = handle.clone();
                move |app, event| {
                    // A preceding event in this batch may have removed the item.
                    if item.borrow().is_some() {
                        receive(app, &handle, event);
                    }
                }
            })?;
            item.replace(Some(solor_linux::StatusNotifier::new(options, events)?));
            Ok(handle)
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = (options, receive);
            Err(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "system tray unavailable on this host",
            )
            .into())
        }
    }
}

impl TrayHandle {
    /// Replaces the icon, tooltip and menu while retaining the event handler.
    pub fn update(&self, options: TrayOptions) -> Result<()> {
        #[cfg(target_os = "linux")]
        {
            if let Some(item) = self.item.upgrade()
                && let Some(tray) = item.borrow().as_ref()
            {
                return tray.update(options);
            }
            anyhow::bail!("tray item has been removed")
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = options;
            match self.unavailable {}
        }
    }

    /// Removes this item and stops delivery of pending events. Safe to call repeatedly.
    pub fn remove(&self) {
        #[cfg(target_os = "linux")]
        if let Some(item) = self.item.upgrade() {
            item.take();
        }
        #[cfg(not(target_os = "linux"))]
        match self.unavailable {}
    }
}
