//! Android USB host discovery, user grants, and device connections.

mod connection;
mod jni_bridge;

use super::{WindowLife, services};
use anyhow::{Context, Result, ensure};
use futures::{
    StreamExt,
    channel::{mpsc, oneshot},
};
use jni::objects::JValue;
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::{Rc, Weak},
    sync::{Arc, Weak as SyncWeak},
};

pub use connection::{ControlSetup, UsbConnection};
pub(super) use jni_bridge::methods;

#[derive(Clone, Debug)]
struct Attachment {
    id: i64,
    window: Weak<WindowLife>,
}

impl Attachment {
    fn window(&self) -> Result<Rc<WindowLife>> {
        self.window
            .upgrade()
            .filter(|window| window.open.get())
            .context("Android USB host is closed")
    }

    fn matches(&self, other: &Self) -> bool {
        self.id == other.id && self.window.ptr_eq(&other.window)
    }
}

/// A USB device attached to the current Android host.
#[derive(Clone, Debug)]
pub struct UsbDevice {
    attachment: Attachment,
    /// The device's USB vendor ID.
    pub vendor_id: u16,
    /// The device's USB product ID.
    pub product_id: u16,
    /// The reported manufacturer, if present.
    pub manufacturer: Option<String>,
    /// The reported product name, if present.
    pub product: Option<String>,
    /// The device's USB class code.
    pub class: u8,
    /// Configurations exposed by the device.
    pub configurations: Vec<UsbConfiguration>,
}

/// A selectable configuration of a USB device.
#[derive(Clone, Debug)]
pub struct UsbConfiguration {
    attachment: Attachment,
    index: i32,
    /// Configuration value from the device descriptor.
    pub id: u8,
    /// Interfaces and alternate settings in this configuration.
    pub interfaces: Vec<UsbInterface>,
}

/// One USB interface and alternate setting.
#[derive(Clone, Debug)]
pub struct UsbInterface {
    attachment: Attachment,
    configuration: i32,
    index: i32,
    id: u8,
    alternate_setting: u8,
    /// Interface class from the descriptor.
    pub class: u8,
    /// Interface subclass from the descriptor.
    pub subclass: u8,
    /// Interface protocol from the descriptor.
    pub protocol: u8,
    /// USB endpoints exposed by this alternate setting.
    pub endpoints: Vec<UsbEndpoint>,
}

impl UsbInterface {
    /// The interface number. Alternate settings share the same number.
    pub fn id(&self) -> u8 {
        self.id
    }

    /// The interface's alternate setting.
    pub fn alternate_setting(&self) -> u8 {
        self.alternate_setting
    }
}

/// The direction of an endpoint transfer, relative to the host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UsbDirection {
    /// Data sent by the device.
    In,
    /// Data sent by the host.
    Out,
}

/// The transport type described by a USB endpoint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UsbTransferType {
    /// Control transfers.
    Control,
    /// Isochronous transfers.
    Isochronous,
    /// Bulk transfers.
    Bulk,
    /// Interrupt transfers.
    Interrupt,
}

/// An endpoint belonging to one interface alternate setting.
#[derive(Clone, Debug)]
pub struct UsbEndpoint {
    attachment: Attachment,
    configuration: i32,
    interface: i32,
    interface_number: u8,
    index: i32,
    /// The endpoint address, including the direction bit.
    pub address: u8,
    direction: UsbDirection,
    transfer_type: UsbTransferType,
    /// Maximum packet size reported by the endpoint.
    pub max_packet_size: u16,
    /// Polling interval as represented by the device descriptor.
    pub interval: u8,
}

impl UsbDevice {
    /// An identifier valid for this attachment in the current window.
    pub fn attachment_id(&self) -> i64 {
        self.attachment.id
    }

    /// Whether Android currently grants access to this attached device.
    pub fn has_permission(&self) -> Result<bool> {
        let window = self.attachment.window()?;
        jni_bridge::with_host(&window, |env, host| {
            Ok(env
                .call_method(
                    host,
                    "hasPermission",
                    "(J)Z",
                    &[JValue::Long(self.attachment.id)],
                )?
                .z()?)
        })
    }

    /// Requests a temporary grant for this device from the system.
    /// Returns false if the user declines the request.
    pub async fn request_permission(&self) -> Result<bool> {
        let window = self.attachment.window()?;
        let token = window
            .usb
            .next_permission
            .get()
            .checked_add(1)
            .context("USB permission identifiers exhausted")?;
        window.usb.next_permission.set(token);
        let (send, receiver) = oneshot::channel();
        window.usb.permissions.borrow_mut().insert(token, send);
        let _request = PermissionRequest {
            window: Rc::downgrade(&window),
            token,
        };
        jni_bridge::with_host(&window, |env, host| {
            env.call_method(
                host,
                "requestPermission",
                "(JI)V",
                &[JValue::Long(self.attachment.id), JValue::Int(token)],
            )?;
            Ok(())
        })?;
        receiver
            .await
            .context("Android USB host closed during the permission request")?
    }

    /// Opens the permitted attachment for USB transfers.
    pub fn open(&self) -> Result<UsbConnection> {
        let window = self.attachment.window()?;
        let connection = jni_bridge::open(&window, self.attachment.clone())?;
        let mut registry = window.usb.connections.borrow_mut();
        let connections = registry.entry(self.attachment.id).or_default();
        connections.retain(|resource| {
            resource
                .upgrade()
                .is_some_and(|resource| resource.is_open())
        });
        connections.push(Arc::downgrade(&connection.resource));
        Ok(connection)
    }
}

impl UsbEndpoint {
    /// The direction relative to the host.
    pub fn direction(&self) -> UsbDirection {
        self.direction
    }

    /// The endpoint's transport type.
    pub fn transfer_type(&self) -> UsbTransferType {
        self.transfer_type
    }
}

struct PermissionRequest {
    window: Weak<WindowLife>,
    token: i32,
}

impl Drop for PermissionRequest {
    fn drop(&mut self) {
        let Some(window) = self.window.upgrade().filter(|window| window.open.get()) else {
            return;
        };
        if window
            .usb
            .permissions
            .borrow_mut()
            .remove(&self.token)
            .is_some()
            && let Err(error) = jni_bridge::with_host(&window, |env, host| {
                env.call_method(host, "cancelPermission", "(I)V", &[JValue::Int(self.token)])?;
                Ok(())
            })
        {
            log::warn!("Unable to cancel the Android USB permission request: {error:#}");
        }
    }
}

/// Lists the USB attachments currently enumerated by Android.
pub fn devices() -> Result<Vec<UsbDevice>> {
    jni_bridge::devices(&services::current_window()?)
}

/// Opens a reader for USB device snapshots and subsequent hotplug changes.
pub fn observe_devices() -> Result<UsbDeviceUpdates> {
    let window = services::current_window()?;
    let initial = jni_bridge::devices(&window)?;
    let (mut sender, updates) = mpsc::channel(0);
    let subscription = window.usb.listeners.observe(Box::new(move |()| {
        let _ = sender.try_send(());
    }));
    Ok(UsbDeviceUpdates {
        window: Rc::downgrade(&window),
        initial: Some(initial),
        updates,
        _subscription: subscription,
    })
}

/// Reads the current USB attachment list. Changes coalesce into the latest snapshot.
pub struct UsbDeviceUpdates {
    window: Weak<WindowLife>,
    initial: Option<Vec<UsbDevice>>,
    updates: mpsc::Receiver<()>,
    _subscription: solor::platform::WindowSubscription,
}

impl UsbDeviceUpdates {
    /// Receives the initial or updated attachment list, or ends when the window closes.
    pub async fn next(&mut self) -> Option<Result<Vec<UsbDevice>>> {
        let initial = self.initial.take();
        if initial.is_none() {
            self.updates.next().await?;
        }
        let window = self.window.upgrade().filter(|window| window.open.get())?;
        Some(initial.map_or_else(|| jni_bridge::devices(&window), Ok))
    }
}

type PermissionReply = oneshot::Sender<Result<bool>>;

#[derive(Default)]
pub(super) struct Session {
    next_permission: Cell<i32>,
    permissions: RefCell<HashMap<i32, PermissionReply>>,
    connections: RefCell<HashMap<i64, Vec<SyncWeak<connection::Resource>>>>,
    listeners: solor::platform::WindowListeners<()>,
}

impl Session {
    fn detach(&self, attachment: i64) {
        let connections = self
            .connections
            .borrow_mut()
            .remove(&attachment)
            .unwrap_or_default();
        for resource in connections
            .into_iter()
            .filter_map(|connection| connection.upgrade())
        {
            resource.close();
        }
    }

    pub(super) fn close(&self) {
        self.listeners.clear();
        self.permissions.borrow_mut().clear();
        for resource in self
            .connections
            .take()
            .into_values()
            .flatten()
            .filter_map(|connection| connection.upgrade())
        {
            resource.close();
        }
    }
}

fn check_attachment(actual: &Attachment, expected: &Attachment) -> Result<()> {
    ensure!(
        actual.matches(expected),
        "USB descriptor belongs to a different attachment"
    );
    Ok(())
}
