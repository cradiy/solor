use super::{
    Attachment, UsbConfiguration, UsbDirection, UsbEndpoint, UsbInterface, UsbTransferType,
    check_attachment,
};
use crate::java_resource::JavaResource;
use anyhow::{Context, Result, ensure};
use jni::{
    JNIEnv,
    objects::{GlobalRef, JByteArray, JObject, JValue},
};
use solor_io::IoExecutor;
use std::{
    collections::HashMap,
    io,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

#[derive(Default)]
struct Claimed {
    configuration: Option<i32>,
    interfaces: HashMap<u8, (i32, i32, bool)>,
}

pub(super) struct Resource {
    java: JavaResource,
    device: GlobalRef,
    closed: AtomicBool,
    busy: AtomicBool,
    state: Mutex<Claimed>,
}

impl Resource {
    pub(super) fn is_open(&self) -> bool {
        !self.closed.load(Ordering::Acquire)
    }

    fn ensure_open(&self) -> Result<()> {
        if !self.is_open() {
            return Err(
                io::Error::new(io::ErrorKind::NotConnected, "USB device is disconnected").into(),
            );
        }
        Ok(())
    }

    pub(super) fn close(self: &Arc<Self>) {
        if self.closed.swap(true, Ordering::AcqRel) {
            return;
        }
        let resource = self.clone();
        IoExecutor::default().dispatch(move || {
            let _exclusive = resource
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Err(error) =
                resource
                    .java
                    .call("closing Android USB connection", |env, connection| {
                        env.call_method(connection, "close", "()V", &[])?;
                        Ok(())
                    })
            {
                log::warn!("Unable to close Android USB connection: {error:#}");
            }
        });
    }

    async fn run<T: Send + 'static>(
        self: &Arc<Self>,
        operation: &'static str,
        action: impl FnOnce(&mut JNIEnv<'_>, &JObject<'_>, &JObject<'_>, &mut Claimed) -> Result<T>
        + Send
        + 'static,
    ) -> Result<T> {
        self.ensure_open()?;
        if self.busy.swap(true, Ordering::AcqRel) {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "a USB operation is still finishing",
            )
            .into());
        }
        let permit = Operation(self.clone());
        IoExecutor::default()
            .run(move || {
                let permit = permit;
                let resource = &permit.0;
                let mut claimed = resource
                    .state
                    .lock()
                    .map_err(|_| io::Error::other("USB connection state is unavailable"))?;
                resource.ensure_open()?;
                let result = resource.java.call(operation, |env, connection| {
                    action(env, connection, resource.device.as_obj(), &mut claimed)
                });
                resource.ensure_open()?;
                result
            })
            .await
    }
}

struct Operation(Arc<Resource>);

impl Drop for Operation {
    fn drop(&mut self) {
        self.0.busy.store(false, Ordering::Release);
    }
}

/// A setup packet for a USB control transfer on endpoint zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ControlSetup {
    /// The bmRequestType field, including direction.
    pub request_type: u8,
    /// The bRequest field.
    pub request: u8,
    /// The wValue field.
    pub value: u16,
    /// The wIndex field.
    pub index: u16,
}

/// An open USB device connection. Dropping it releases its Android handle.
pub struct UsbConnection {
    attachment: Attachment,
    pub(super) resource: Arc<Resource>,
}

impl UsbConnection {
    pub(super) fn new(attachment: Attachment, java: JavaResource, device: GlobalRef) -> Self {
        Self {
            attachment,
            resource: Arc::new(Resource {
                java,
                device,
                closed: AtomicBool::new(false),
                busy: AtomicBool::new(false),
                state: Mutex::default(),
            }),
        }
    }

    /// Whether this connection is still open.
    pub fn is_open(&self) -> bool {
        self.resource.is_open()
    }

    /// Selects a USB configuration after releasing all claimed interfaces.
    pub async fn set_configuration(&mut self, configuration: &UsbConfiguration) -> Result<()> {
        check_attachment(&self.attachment, &configuration.attachment)?;
        let index = configuration.index;
        self.resource
            .run(
                "setting USB configuration",
                move |env, connection, device, claimed| {
                    ensure!(
                        claimed.interfaces.is_empty(),
                        "release claimed USB interfaces before selecting a configuration"
                    );
                    let configuration = configuration_at(env, device, index)?;
                    ensure!(
                        env.call_method(
                            connection,
                            "setConfiguration",
                            "(Landroid/hardware/usb/UsbConfiguration;)Z",
                            &[JValue::Object(&configuration)]
                        )?
                        .z()?,
                        "Android could not select the USB configuration"
                    );
                    claimed.configuration = Some(index);
                    Ok(())
                },
            )
            .await
    }

    /// Claims the interface and selects its alternate setting. Set `force` to
    /// allow Android to detach a kernel driver already using that interface.
    pub async fn claim_interface(&mut self, interface: &UsbInterface, force: bool) -> Result<()> {
        check_attachment(&self.attachment, &interface.attachment)?;
        let configuration = interface.configuration;
        let index = interface.index;
        let number = interface.id;
        let alternate = interface.alternate_setting;
        self.resource
            .run(
                "claiming USB interface",
                move |env, connection, device, claimed| {
                    ensure!(
                        claimed
                            .configuration
                            .is_none_or(|active| active == configuration),
                        "select the USB configuration first"
                    );
                    let previous = claimed.interfaces.get(&number).copied();
                    if previous == Some((configuration, index, true)) {
                        return Ok(());
                    }
                    ensure!(
                        previous.is_none_or(|(active, _, _)| active == configuration),
                        "release the interface in the previous configuration"
                    );
                    let interface = interface_at(env, device, configuration, index)?;
                    if previous.is_none() {
                        ensure!(
                            env.call_method(
                                connection,
                                "claimInterface",
                                "(Landroid/hardware/usb/UsbInterface;Z)Z",
                                &[JValue::Object(&interface), JValue::Bool(force.into())]
                            )?
                            .z()?,
                            "Android could not claim the USB interface"
                        );
                        claimed
                            .interfaces
                            .insert(number, (configuration, index, false));
                    }
                    if alternate != 0 || previous.is_some() {
                        let selected = env
                            .call_method(
                                connection,
                                "setInterface",
                                "(Landroid/hardware/usb/UsbInterface;)Z",
                                &[JValue::Object(&interface)],
                            )?
                            .z()?;
                        if !selected {
                            if previous.is_none() && release(env, connection, &interface)? {
                                claimed.interfaces.remove(&number);
                            }
                            anyhow::bail!("Android could not select the USB alternate setting");
                        }
                    }
                    claimed
                        .interfaces
                        .insert(number, (configuration, index, true));
                    Ok(())
                },
            )
            .await
    }

    /// Releases a claimed interface.
    pub async fn release_interface(&mut self, interface: &UsbInterface) -> Result<()> {
        check_attachment(&self.attachment, &interface.attachment)?;
        let configuration = interface.configuration;
        let number = interface.id;
        self.resource
            .run(
                "releasing USB interface",
                move |env, connection, device, claimed| {
                    let Some((active, index, _)) = claimed.interfaces.get(&number).copied() else {
                        return Ok(());
                    };
                    ensure!(
                        active == configuration,
                        "USB interface belongs to a different configuration"
                    );
                    let interface = interface_at(env, device, active, index)?;
                    ensure!(
                        release(env, connection, &interface)?,
                        "Android could not release the USB interface"
                    );
                    claimed.interfaces.remove(&number);
                    Ok(())
                },
            )
            .await
    }

    /// Reads up to `length` bytes from a claimed bulk IN endpoint.
    pub async fn read_bulk(
        &mut self,
        endpoint: &UsbEndpoint,
        length: usize,
        timeout: Duration,
    ) -> Result<Vec<u8>> {
        let length =
            i32::try_from(length).context("USB bulk read length exceeds Android's range")?;
        let buffer = self.bulk(endpoint, None, length, timeout).await?;
        Ok(buffer.1)
    }

    /// Writes to a claimed bulk OUT endpoint and returns the bytes transferred.
    pub async fn write_bulk(
        &mut self,
        endpoint: &UsbEndpoint,
        value: &[u8],
        timeout: Duration,
    ) -> Result<usize> {
        let length =
            i32::try_from(value.len()).context("USB bulk write length exceeds Android's range")?;
        let buffer = self
            .bulk(endpoint, Some(value.to_vec()), length, timeout)
            .await?;
        Ok(buffer.0)
    }

    async fn bulk(
        &mut self,
        endpoint: &UsbEndpoint,
        output: Option<Vec<u8>>,
        length: i32,
        timeout: Duration,
    ) -> Result<(usize, Vec<u8>)> {
        check_attachment(&self.attachment, &endpoint.attachment)?;
        let direction = if output.is_some() {
            UsbDirection::Out
        } else {
            UsbDirection::In
        };
        ensure!(
            endpoint.transfer_type == UsbTransferType::Bulk && endpoint.direction == direction,
            "USB endpoint has the wrong transfer type or direction"
        );
        let timeout = timeout_millis(timeout)?;
        let configuration = endpoint.configuration;
        let interface = endpoint.interface;
        let number = endpoint.interface_number;
        let index = endpoint.index;
        self.resource
            .run(
                "transferring USB bulk data",
                move |env, connection, device, claimed| {
                    ensure!(
                        claimed.interfaces.get(&number) == Some(&(configuration, interface, true)),
                        "claim the USB interface before transferring data"
                    );
                    let interface = interface_at(env, device, configuration, interface)?;
                    let endpoint = env
                        .call_method(
                            &interface,
                            "getEndpoint",
                            "(I)Landroid/hardware/usb/UsbEndpoint;",
                            &[JValue::Int(index)],
                        )?
                        .l()?;
                    transfer(env, output.as_deref(), length, |env, data| {
                        Ok(env
                            .call_method(
                                connection,
                                "bulkTransfer",
                                "(Landroid/hardware/usb/UsbEndpoint;[BII)I",
                                &[
                                    JValue::Object(&endpoint),
                                    JValue::Object(data),
                                    JValue::Int(length),
                                    JValue::Int(timeout),
                                ],
                            )?
                            .i()?)
                    })
                },
            )
            .await
    }

    /// Reads from endpoint zero using an IN setup packet.
    pub async fn read_control(
        &mut self,
        setup: ControlSetup,
        length: u16,
        timeout: Duration,
    ) -> Result<Vec<u8>> {
        let buffer = self
            .control(setup, None, i32::from(length), timeout)
            .await?;
        Ok(buffer.1)
    }

    /// Writes to endpoint zero using an OUT setup packet.
    pub async fn write_control(
        &mut self,
        setup: ControlSetup,
        value: &[u8],
        timeout: Duration,
    ) -> Result<usize> {
        let length = u16::try_from(value.len())
            .context("USB control write exceeds the setup packet's length field")?;
        let buffer = self
            .control(setup, Some(value.to_vec()), i32::from(length), timeout)
            .await?;
        Ok(buffer.0)
    }

    async fn control(
        &mut self,
        setup: ControlSetup,
        output: Option<Vec<u8>>,
        length: i32,
        timeout: Duration,
    ) -> Result<(usize, Vec<u8>)> {
        ensure!(
            (setup.request_type & 0x80 == 0) == output.is_some(),
            "USB control setup has the wrong direction"
        );
        let timeout = timeout_millis(timeout)?;
        self.resource
            .run(
                "transferring USB control data",
                move |env, connection, _, _| {
                    transfer(env, output.as_deref(), length, |env, data| {
                        Ok(env
                            .call_method(
                                connection,
                                "controlTransfer",
                                "(IIII[BII)I",
                                &[
                                    JValue::Int(setup.request_type.into()),
                                    JValue::Int(setup.request.into()),
                                    JValue::Int(setup.value.into()),
                                    JValue::Int(setup.index.into()),
                                    JValue::Object(data),
                                    JValue::Int(length),
                                    JValue::Int(timeout),
                                ],
                            )?
                            .i()?)
                    })
                },
            )
            .await
    }
}

impl Drop for UsbConnection {
    fn drop(&mut self) {
        self.resource.close();
    }
}

fn configuration_at<'local>(
    env: &mut JNIEnv<'local>,
    device: &JObject<'_>,
    index: i32,
) -> Result<JObject<'local>> {
    Ok(env
        .call_method(
            device,
            "getConfiguration",
            "(I)Landroid/hardware/usb/UsbConfiguration;",
            &[JValue::Int(index)],
        )?
        .l()?)
}

fn interface_at<'local>(
    env: &mut JNIEnv<'local>,
    device: &JObject<'_>,
    configuration: i32,
    index: i32,
) -> Result<JObject<'local>> {
    let configuration = configuration_at(env, device, configuration)?;
    Ok(env
        .call_method(
            configuration,
            "getInterface",
            "(I)Landroid/hardware/usb/UsbInterface;",
            &[JValue::Int(index)],
        )?
        .l()?)
}

fn release(
    env: &mut JNIEnv<'_>,
    connection: &JObject<'_>,
    interface: &JObject<'_>,
) -> Result<bool> {
    Ok(env
        .call_method(
            connection,
            "releaseInterface",
            "(Landroid/hardware/usb/UsbInterface;)Z",
            &[JValue::Object(interface)],
        )?
        .z()?)
}

fn timeout_millis(timeout: Duration) -> Result<i32> {
    ensure!(
        !timeout.is_zero(),
        "USB transfers require a finite, positive timeout"
    );
    i32::try_from(timeout.as_millis().max(1)).context("USB timeout exceeds Android's range")
}

fn transfer<'local>(
    env: &mut JNIEnv<'local>,
    output: Option<&[u8]>,
    length: i32,
    perform: impl FnOnce(&mut JNIEnv<'local>, &JByteArray<'local>) -> Result<i32>,
) -> Result<(usize, Vec<u8>)> {
    let data = match output {
        Some(value) => env.byte_array_from_slice(value)?,
        None => env.new_byte_array(length)?,
    };
    let count = perform(env, &data)?;
    ensure!(count >= 0, "Android reported a failed USB transfer");
    ensure!(
        count <= length,
        "Android reported an invalid USB transfer length"
    );
    let count = count as usize;
    let mut input = Vec::new();
    if output.is_none() && count > 0 {
        let mut received = vec![0i8; count];
        env.get_byte_array_region(&data, 0, &mut received)?;
        input = received.into_iter().map(i8::cast_unsigned).collect();
    }
    Ok((count, input))
}
