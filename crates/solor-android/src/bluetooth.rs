//! Scans for Bluetooth LE peripherals and operates their GATT connections.

mod jni_bridge;
mod notifications;

use super::{WindowLife, permissions, services};
use anyhow::{Context, Result, ensure};
use futures::channel::oneshot;
use jni::objects::{GlobalRef, JObject, JValue};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    num::NonZeroUsize,
    rc::{Rc, Weak},
    time::Duration,
};

pub(super) use jni_bridge::methods;
pub use notifications::{BleNotification, BleNotifications};

/// An advertising BLE device reported by Android.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BleAdvertisement {
    /// Address used to connect to this peripheral. A peripheral can rotate it.
    pub address: String,
    /// The advertised name, if present.
    pub name: Option<String>,
    /// Received signal strength in dBm.
    pub rssi: i32,
    /// Advertisement bytes as reported by Android.
    pub data: Vec<u8>,
}

/// A service discovered on a GATT connection.
#[derive(Clone, Debug)]
pub struct BleService {
    /// Service UUID.
    pub uuid: String,
    /// The service's discovered characteristics.
    pub characteristics: Vec<BleCharacteristic>,
}

/// A discovered characteristic owned by a specific connection.
#[derive(Clone, Debug)]
pub struct BleCharacteristic {
    /// Characteristic UUID. Devices may expose multiple instances of a UUID.
    pub uuid: String,
    id: i32,
    properties: i32,
    connection: Weak<ConnectionLife>,
}

impl BleCharacteristic {
    /// Identifies this characteristic within its connection.
    pub fn id(&self) -> i32 {
        self.id
    }

    /// Whether the peripheral advertises read support.
    pub fn can_read(&self) -> bool {
        self.properties & 0x02 != 0
    }

    /// Whether the peripheral advertises support for the chosen write mode.
    pub fn can_write(&self, with_response: bool) -> bool {
        self.properties & (if with_response { 0x08 } else { 0x04 }) != 0
    }

    /// Whether the peripheral advertises notifications or indications.
    pub fn can_notify(&self) -> bool {
        self.properties & 0x30 != 0
    }
}

type Reply = Result<Option<GlobalRef>>;

#[derive(Default)]
pub(super) struct Requests {
    next: Cell<i64>,
    pending: RefCell<HashMap<i64, oneshot::Sender<Reply>>>,
    connections: RefCell<HashMap<i64, Weak<ConnectionLife>>>,
}

impl Requests {
    pub(super) fn close(&self) {
        self.pending.borrow_mut().clear();
        for connection in self
            .connections
            .take()
            .into_values()
            .filter_map(|connection| connection.upgrade())
        {
            connection.close();
        }
    }
}

struct Request {
    token: i64,
    window: Weak<WindowLife>,
    response: oneshot::Receiver<Reply>,
}

impl Request {
    fn new(window: &Rc<WindowLife>) -> Result<Self> {
        let requests = &window.bluetooth;
        let token = requests
            .next
            .get()
            .checked_add(1)
            .context("BLE request identifiers exhausted")?;
        requests.next.set(token);
        let (send, response) = oneshot::channel();
        requests.pending.borrow_mut().insert(token, send);
        Ok(Self {
            token,
            window: Rc::downgrade(window),
            response,
        })
    }

    async fn receive(&mut self) -> Reply {
        (&mut self.response)
            .await
            .context("Android Bluetooth session closed")?
    }
}

impl Drop for Request {
    fn drop(&mut self) {
        if let Some(window) = self.window.upgrade() {
            window.bluetooth.pending.borrow_mut().remove(&self.token);
        }
    }
}

/// Requests the permissions required by the installed application's scan declaration.
/// Call from a user action before scanning.
pub async fn authorize_scan() -> Result<bool> {
    let window = services::current_window()?;
    let needed = jni_bridge::scan_permissions(&window)?;
    let names = needed.iter().map(String::as_str).collect::<Vec<_>>();
    let grants = permissions::request_permissions(&names).await?;
    Ok(grants.is_some_and(|grants| {
        grants
            .iter()
            .all(|grant| *grant == permissions::PermissionStatus::Granted)
    }))
}

struct Scan {
    token: i64,
    window: Weak<WindowLife>,
}

impl Drop for Scan {
    fn drop(&mut self) {
        jni_bridge::release(&self.window, self.token, "stopScan");
    }
}

/// Scans for the caller-specified duration and returns the latest result per address.
/// Pass a service UUID to filter the scan. Dropping the future stops scanning.
pub async fn scan(duration: Duration, service_uuid: Option<&str>) -> Result<Vec<BleAdvertisement>> {
    ensure!(!duration.is_zero(), "BLE scan duration must be positive");
    let milliseconds = i64::try_from(duration.as_millis().max(1))
        .context("BLE scan duration exceeds Android's range")?;
    let window = services::current_window()?;
    let mut request = Request::new(&window)?;
    let _scan = Scan {
        token: request.token,
        window: Rc::downgrade(&window),
    };
    jni_bridge::with_host(&window, |env, host| {
        let uuid = match service_uuid {
            Some(uuid) => JObject::from(env.new_string(uuid)?),
            None => JObject::null(),
        };
        env.call_method(
            host,
            "startScan",
            "(JJLjava/lang/String;)V",
            &[
                JValue::Long(request.token),
                JValue::Long(milliseconds),
                JValue::Object(&uuid),
            ],
        )?;
        Ok(())
    })?;
    let result = request
        .receive()
        .await?
        .context("missing Android BLE scan results")?;
    jni_bridge::advertisements(&window, &result)
}

struct ConnectionLife {
    open: Cell<bool>,
    notifications: RefCell<Weak<notifications::Queue>>,
}

impl ConnectionLife {
    fn close(&self) {
        self.open.set(false);
        if let Some(queue) = self.notifications.take().upgrade() {
            queue.close();
        }
    }
}

/// An open connection with a discovered GATT service database.
/// Dropping it closes the connection and any notification reader.
pub struct BleConnection {
    id: i64,
    window: Weak<WindowLife>,
    life: Rc<ConnectionLife>,
    services: Vec<BleService>,
}

/// Connects to the given BLE address and discovers its GATT services.
/// Dropping the future cancels the connection attempt.
pub async fn connect(address: &str) -> Result<BleConnection> {
    let window = services::current_window()?;
    let mut request = Request::new(&window)?;
    let mut connection = BleConnection {
        id: request.token,
        window: Rc::downgrade(&window),
        life: Rc::new(ConnectionLife {
            open: Cell::new(true),
            notifications: RefCell::default(),
        }),
        services: Vec::new(),
    };
    window
        .bluetooth
        .connections
        .borrow_mut()
        .insert(connection.id, Rc::downgrade(&connection.life));
    jni_bridge::with_host(&window, |env, host| {
        let address = env.new_string(address)?;
        env.call_method(
            host,
            "connect",
            "(JLjava/lang/String;)V",
            &[JValue::Long(connection.id), JValue::Object(&address)],
        )?;
        Ok(())
    })?;
    let services = request
        .receive()
        .await?
        .context("missing Android GATT services")?;
    ensure!(
        connection.is_connected(),
        "BLE peripheral disconnected during discovery"
    );
    connection.services = jni_bridge::services(&window, &services, &connection.life)?;
    Ok(connection)
}

impl BleConnection {
    /// Returns the services discovered by this connection.
    pub fn services(&self) -> &[BleService] {
        &self.services
    }

    /// Whether the connection still accepts GATT operations.
    pub fn is_connected(&self) -> bool {
        self.life.open.get()
            && self
                .window
                .upgrade()
                .is_some_and(|window| window.open.get())
    }

    fn prepare(&self, characteristic: &BleCharacteristic) -> Result<(Rc<WindowLife>, Request)> {
        ensure!(
            characteristic.connection.ptr_eq(&Rc::downgrade(&self.life)),
            "GATT characteristic belongs to a different connection"
        );
        ensure!(self.life.open.get(), "BLE connection is closed");
        let window = self
            .window
            .upgrade()
            .filter(|window| window.open.get())
            .context("Android window closed")?;
        let request = Request::new(&window)?;
        Ok((window, request))
    }

    /// Reads the characteristic's value.
    pub async fn read(&mut self, characteristic: &BleCharacteristic) -> Result<Vec<u8>> {
        ensure!(
            characteristic.can_read(),
            "GATT characteristic does not support reads"
        );
        let (window, mut request) = self.prepare(characteristic)?;
        jni_bridge::with_host(&window, |env, host| {
            env.call_method(
                host,
                "read",
                "(JJI)V",
                &[
                    JValue::Long(self.id),
                    JValue::Long(request.token),
                    JValue::Int(characteristic.id),
                ],
            )?;
            Ok(())
        })?;
        let result = request.receive().await?;
        result
            .as_ref()
            .map(|value| jni_bridge::bytes(&window, value))
            .transpose()
            .map(Option::unwrap_or_default)
    }

    /// Writes the value using the requested GATT write mode.
    pub async fn write(
        &mut self,
        characteristic: &BleCharacteristic,
        value: &[u8],
        with_response: bool,
    ) -> Result<()> {
        ensure!(
            characteristic.can_write(with_response),
            "GATT characteristic does not support that write mode"
        );
        let (window, mut request) = self.prepare(characteristic)?;
        jni_bridge::with_host(&window, |env, host| {
            let value = env.byte_array_from_slice(value)?;
            env.call_method(
                host,
                "write",
                "(JJI[BZ)V",
                &[
                    JValue::Long(self.id),
                    JValue::Long(request.token),
                    JValue::Int(characteristic.id),
                    JValue::Object(&value),
                    JValue::Bool(with_response.into()),
                ],
            )?;
            Ok(())
        })?;
        request.receive().await?;
        Ok(())
    }

    /// Enables or disables notifications or indications on the peripheral.
    pub async fn set_notifications(
        &mut self,
        characteristic: &BleCharacteristic,
        enabled: bool,
    ) -> Result<()> {
        ensure!(
            characteristic.can_notify(),
            "GATT characteristic does not support notifications"
        );
        let (window, mut request) = self.prepare(characteristic)?;
        jni_bridge::with_host(&window, |env, host| {
            env.call_method(
                host,
                "setNotifications",
                "(JJIZ)V",
                &[
                    JValue::Long(self.id),
                    JValue::Long(request.token),
                    JValue::Int(characteristic.id),
                    JValue::Bool(enabled.into()),
                ],
            )?;
            Ok(())
        })?;
        request.receive().await?;
        Ok(())
    }

    /// Opens one local notification reader with the caller's buffer capacity.
    /// Enable the desired characteristics separately with `set_notifications`.
    pub fn notifications(&self, capacity: NonZeroUsize) -> Result<BleNotifications> {
        ensure!(self.is_connected(), "BLE connection is closed");
        let mut slot = self.life.notifications.borrow_mut();
        ensure!(
            !slot.upgrade().is_some_and(|queue| queue.is_open()),
            "a BLE notification reader is already open"
        );
        let queue = Rc::new(notifications::Queue::new(capacity));
        *slot = Rc::downgrade(&queue);
        Ok(BleNotifications(queue))
    }
}

impl Drop for BleConnection {
    fn drop(&mut self) {
        self.life.close();
        if let Some(window) = self.window.upgrade() {
            window.bluetooth.connections.borrow_mut().remove(&self.id);
        }
        jni_bridge::release(&self.window, self.id, "disconnect");
    }
}
