use super::{
    Attachment, UsbConfiguration, UsbConnection, UsbDevice, UsbDirection, UsbEndpoint,
    UsbInterface, UsbTransferType,
};
use crate::{WindowLife, bridge, java_resource::JavaResource, services};
use anyhow::{Context, Result, bail};
use jni::{
    JNIEnv, NativeMethod,
    objects::{JClass, JObject, JObjectArray, JString, JValue},
    sys::{JNI_FALSE, jboolean},
};
use std::{rc::Rc, sync::Arc};

pub(crate) fn methods() -> [NativeMethod; 3] {
    [
        bridge::method("usbDevicesChanged", "()V", devices_changed as *mut _),
        bridge::method("usbDetached", "(J)V", detached as *mut _),
        bridge::method(
            "usbPermissionResult",
            "(IZLjava/lang/String;)V",
            permission_result as *mut _,
        ),
    ]
}

pub(super) fn with_host<T>(
    window: &WindowLife,
    action: impl FnOnce(&mut JNIEnv<'_>, &JObject<'_>) -> Result<T>,
) -> Result<T> {
    window
        .wake
        .with_view("calling Android USB host", |env, view| {
            let host = env
                .call_method(view, "usbHost", "()Ldev/solor/android/UsbHost;", &[])?
                .l()?;
            action(env, &host)
        })
}

pub(super) fn devices(window: &Rc<WindowLife>) -> Result<Vec<UsbDevice>> {
    with_host(window, |env, host| {
        let attachments = env
            .call_method(host, "devices", "()[Ldev/solor/android/UsbAttachment;", &[])?
            .l()?;
        let attachments = JObjectArray::from(attachments);
        (0..env.get_array_length(&attachments)?)
            .map(|index| {
                let entry = env.get_object_array_element(&attachments, index)?;
                let entry = env.auto_local(entry);
                let id = env.call_method(entry.as_ref(), "getId", "()J", &[])?.j()?;
                let device = env
                    .call_method(
                        entry.as_ref(),
                        "getDevice",
                        "()Landroid/hardware/usb/UsbDevice;",
                        &[],
                    )?
                    .l()?;
                let device = env.auto_local(device);
                describe_device(
                    env,
                    device.as_ref(),
                    Attachment {
                        id,
                        window: Rc::downgrade(window),
                    },
                )
            })
            .collect()
    })
}

fn describe_device(
    env: &mut JNIEnv<'_>,
    device: &JObject<'_>,
    attachment: Attachment,
) -> Result<UsbDevice> {
    Ok(UsbDevice {
        vendor_id: u16::try_from(number(env, device, "getVendorId")?)?,
        product_id: u16::try_from(number(env, device, "getProductId")?)?,
        manufacturer: string(env, device, "getManufacturerName")?,
        product: string(env, device, "getProductName")?,
        class: u8::try_from(number(env, device, "getDeviceClass")?)?,
        configurations: children(
            env,
            device,
            "getConfigurationCount",
            "getConfiguration",
            "(I)Landroid/hardware/usb/UsbConfiguration;",
            |env, index, configuration| {
                Ok(UsbConfiguration {
                    attachment: attachment.clone(),
                    index,
                    id: u8::try_from(number(env, configuration, "getId")?)?,
                    interfaces: children(
                        env,
                        configuration,
                        "getInterfaceCount",
                        "getInterface",
                        "(I)Landroid/hardware/usb/UsbInterface;",
                        |env, interface, value| {
                            describe_interface(env, value, &attachment, index, interface)
                        },
                    )?,
                })
            },
        )?,
        attachment,
    })
}

fn describe_interface(
    env: &mut JNIEnv<'_>,
    interface: &JObject<'_>,
    attachment: &Attachment,
    configuration: i32,
    index: i32,
) -> Result<UsbInterface> {
    let id = u8::try_from(number(env, interface, "getId")?)?;
    Ok(UsbInterface {
        attachment: attachment.clone(),
        configuration,
        index,
        id,
        alternate_setting: u8::try_from(number(env, interface, "getAlternateSetting")?)?,
        class: u8::try_from(number(env, interface, "getInterfaceClass")?)?,
        subclass: u8::try_from(number(env, interface, "getInterfaceSubclass")?)?,
        protocol: u8::try_from(number(env, interface, "getInterfaceProtocol")?)?,
        endpoints: children(
            env,
            interface,
            "getEndpointCount",
            "getEndpoint",
            "(I)Landroid/hardware/usb/UsbEndpoint;",
            |env, endpoint, value| {
                let direction = match number(env, value, "getDirection")? {
                    0 => UsbDirection::Out,
                    0x80 => UsbDirection::In,
                    direction => bail!("invalid Android endpoint direction {direction}"),
                };
                let transfer_type = match number(env, value, "getType")? {
                    0 => UsbTransferType::Control,
                    1 => UsbTransferType::Isochronous,
                    2 => UsbTransferType::Bulk,
                    3 => UsbTransferType::Interrupt,
                    kind => bail!("invalid Android endpoint transfer type {kind}"),
                };
                Ok(UsbEndpoint {
                    attachment: attachment.clone(),
                    configuration,
                    interface: index,
                    interface_number: id,
                    index: endpoint,
                    address: u8::try_from(number(env, value, "getAddress")?)?,
                    direction,
                    transfer_type,
                    max_packet_size: u16::try_from(number(env, value, "getMaxPacketSize")?)?,
                    interval: u8::try_from(number(env, value, "getInterval")?)?,
                })
            },
        )?,
    })
}

fn children<'local, T>(
    env: &mut JNIEnv<'local>,
    object: &JObject<'_>,
    count: &str,
    item: &str,
    signature: &str,
    mut decode: impl FnMut(&mut JNIEnv<'local>, i32, &JObject<'local>) -> Result<T>,
) -> Result<Vec<T>> {
    (0..number(env, object, count)?)
        .map(|index| {
            let value = env
                .call_method(object, item, signature, &[JValue::Int(index)])?
                .l()?;
            let value = env.auto_local(value);
            decode(env, index, value.as_ref())
        })
        .collect()
}

fn number(env: &mut JNIEnv<'_>, object: &JObject<'_>, method: &str) -> Result<i32> {
    Ok(env.call_method(object, method, "()I", &[])?.i()?)
}

fn string(env: &mut JNIEnv<'_>, object: &JObject<'_>, method: &str) -> Result<Option<String>> {
    let value = JString::from(
        env.call_method(object, method, "()Ljava/lang/String;", &[])?
            .l()?,
    );
    if value.is_null() {
        return Ok(None);
    }
    let value = env.auto_local(value);
    Ok(Some(env.get_string(value.as_ref())?.into()))
}

pub(super) fn open(window: &WindowLife, attachment: Attachment) -> Result<UsbConnection> {
    with_host(window, |env, host| {
        let vm = Arc::new(env.get_java_vm()?);
        let opened = env
            .call_method(
                host,
                "open",
                "(J)Ldev/solor/android/OpenUsbDevice;",
                &[JValue::Long(attachment.id)],
            )?
            .l()?;
        let connection = env
            .call_method(
                &opened,
                "getConnection",
                "()Landroid/hardware/usb/UsbDeviceConnection;",
                &[],
            )?
            .l()?;
        let resources = (|| -> Result<_> {
            let device = env
                .call_method(
                    &opened,
                    "getDevice",
                    "()Landroid/hardware/usb/UsbDevice;",
                    &[],
                )?
                .l()?;
            let device = env
                .new_global_ref(device)
                .context("retaining the USB device")?;
            let object = env
                .new_global_ref(&connection)
                .context("retaining the USB connection")?;
            Ok((device, object))
        })();
        match resources {
            Ok((device, object)) => Ok(UsbConnection::new(
                attachment,
                JavaResource { vm, object },
                device,
            )),
            Err(error) => {
                if env.exception_check()? {
                    env.exception_clear()?;
                }
                let _ = env.call_method(connection, "close", "()V", &[]);
                Err(error)
            }
        }
    })
}

extern "system" fn devices_changed(mut env: JNIEnv<'_>, _: JClass<'_>) {
    bridge::call(&mut env, |_| {
        if let Ok(window) = services::current_window() {
            window.usb.listeners.notify(());
        }
        Ok(())
    });
}

extern "system" fn detached(mut env: JNIEnv<'_>, _: JClass<'_>, attachment: i64) {
    bridge::call(&mut env, |_| {
        if let Ok(window) = services::current_window() {
            window.usb.detach(attachment);
        }
        Ok(())
    });
}

extern "system" fn permission_result(
    mut env: JNIEnv<'_>,
    _: JClass<'_>,
    token: i32,
    granted: jboolean,
    error: JString<'_>,
) {
    bridge::call(&mut env, |env| {
        if let Ok(window) = services::current_window() {
            let request = window.usb.permissions.borrow_mut().remove(&token);
            if let Some(reply) = request {
                let result = if error.is_null() {
                    Ok(granted != JNI_FALSE)
                } else {
                    let error = String::from(env.get_string(&error)?);
                    Err(anyhow::anyhow!("{error}"))
                };
                let _ = reply.send(result);
            }
        }
        Ok(())
    });
}
