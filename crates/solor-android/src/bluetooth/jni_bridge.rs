use super::{BleAdvertisement, BleCharacteristic, BleNotification, BleService, ConnectionLife};
use crate::{WindowLife, bridge, services as android_services};
use anyhow::{Context, Result};
use jni::{
    JNIEnv, NativeMethod,
    objects::{GlobalRef, JByteArray, JClass, JObject, JObjectArray, JString, JValue},
};
use std::rc::{Rc, Weak};

pub(crate) fn methods() -> [NativeMethod; 3] {
    [
        bridge::method(
            "bleComplete",
            "(JLjava/lang/Object;Ljava/lang/String;)V",
            complete as *mut _,
        ),
        bridge::method("bleDisconnected", "(J)V", disconnected as *mut _),
        bridge::method("bleNotification", "(JI[B)V", notification as *mut _),
    ]
}

pub(super) fn with_host<T>(
    window: &WindowLife,
    action: impl FnOnce(&mut JNIEnv<'_>, &JObject<'_>) -> Result<T>,
) -> Result<T> {
    window
        .wake
        .with_view("calling Android Bluetooth LE", |env, view| {
            let host = env
                .call_method(
                    view,
                    "bluetoothLeHost",
                    "()Ldev/solor/android/BluetoothLe;",
                    &[],
                )?
                .l()?;
            action(env, &host)
        })
}

pub(super) fn release(window: &Weak<WindowLife>, token: i64, method: &str) {
    if let Some(window) = window.upgrade().filter(|window| window.open.get())
        && let Err(error) = with_host(&window, |env, host| {
            env.call_method(host, method, "(J)V", &[JValue::Long(token)])?;
            Ok(())
        })
    {
        log::warn!("Unable to release Android Bluetooth operation: {error:#}");
    }
}

pub(super) fn scan_permissions(window: &WindowLife) -> Result<Vec<String>> {
    with_host(window, |env, host| {
        let result = env
            .call_method(host, "scanPermissions", "()[Ljava/lang/String;", &[])?
            .l()?;
        array(env, &JObjectArray::from(result), |env, value| {
            Ok(env.get_string(<&JString>::from(value))?.into())
        })
    })
}

pub(super) fn advertisements(
    window: &WindowLife,
    result: &GlobalRef,
) -> Result<Vec<BleAdvertisement>> {
    window
        .wake
        .with_view("decoding BLE advertisements", |env, _| {
            array(
                env,
                <&JObjectArray>::from(result.as_obj()),
                |env, advertisement| {
                    let data = env
                        .call_method(advertisement, "getData", "()[B", &[])?
                        .l()?;
                    let data = env.auto_local(JByteArray::from(data));
                    let data: &JByteArray<'_> = data.as_ref();
                    Ok(BleAdvertisement {
                        address: string(env, advertisement, "getAddress")?
                            .context("missing BLE address")?,
                        name: string(env, advertisement, "getName")?,
                        rssi: env.call_method(advertisement, "getRssi", "()I", &[])?.i()?,
                        data: env.convert_byte_array(data)?,
                    })
                },
            )
        })
}

pub(super) fn services(
    window: &WindowLife,
    result: &GlobalRef,
    connection: &Rc<ConnectionLife>,
) -> Result<Vec<BleService>> {
    window
        .wake
        .with_view("decoding Android GATT services", |env, _| {
            array(
                env,
                <&JObjectArray>::from(result.as_obj()),
                |env, service| {
                    let characteristics = env
                        .call_method(
                            service,
                            "getCharacteristics",
                            "()[Ldev/solor/android/BleCharacteristicInfo;",
                            &[],
                        )?
                        .l()?;
                    let characteristics = env.auto_local(JObjectArray::from(characteristics));
                    Ok(BleService {
                        uuid: string(env, service, "getUuid")?
                            .context("missing GATT service UUID")?,
                        characteristics: array(
                            env,
                            characteristics.as_ref(),
                            |env, characteristic| {
                                Ok(BleCharacteristic {
                                    uuid: string(env, characteristic, "getUuid")?
                                        .context("missing GATT characteristic UUID")?,
                                    id: env
                                        .call_method(characteristic, "getId", "()I", &[])?
                                        .i()?,
                                    properties: env
                                        .call_method(characteristic, "getProperties", "()I", &[])?
                                        .i()?,
                                    connection: Rc::downgrade(connection),
                                })
                            },
                        )?,
                    })
                },
            )
        })
}

pub(super) fn bytes(window: &WindowLife, value: &GlobalRef) -> Result<Vec<u8>> {
    window
        .wake
        .with_view("reading Android GATT value", |env, _| {
            Ok(env.convert_byte_array(<&JByteArray>::from(value.as_obj()))?)
        })
}

fn array<'local, T>(
    env: &mut JNIEnv<'local>,
    objects: &JObjectArray<'_>,
    mut decode: impl FnMut(&mut JNIEnv<'local>, &JObject<'local>) -> Result<T>,
) -> Result<Vec<T>> {
    (0..env.get_array_length(objects)?)
        .map(|index| {
            let object = env.get_object_array_element(objects, index)?;
            let object = env.auto_local(object);
            decode(env, object.as_ref())
        })
        .collect()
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

extern "system" fn complete(
    mut env: JNIEnv<'_>,
    _: JClass<'_>,
    token: i64,
    result: JObject<'_>,
    error: JString<'_>,
) {
    bridge::call(&mut env, |env| {
        if let Ok(window) = android_services::current_window() {
            let sender = window.bluetooth.pending.borrow_mut().remove(&token);
            if let Some(sender) = sender {
                let reply = if error.is_null() {
                    (!result.is_null())
                        .then(|| env.new_global_ref(result))
                        .transpose()
                        .map_err(Into::into)
                } else {
                    let error = String::from(env.get_string(&error)?);
                    Err(anyhow::anyhow!("{error}"))
                };
                let _ = sender.send(reply);
            }
        }
        Ok(())
    });
}

extern "system" fn disconnected(mut env: JNIEnv<'_>, _: JClass<'_>, id: i64) {
    bridge::call(&mut env, |_| {
        if let Ok(window) = android_services::current_window()
            && let Some(life) = window
                .bluetooth
                .connections
                .borrow_mut()
                .remove(&id)
                .and_then(|life| life.upgrade())
        {
            life.close();
        }
        Ok(())
    });
}

extern "system" fn notification(
    mut env: JNIEnv<'_>,
    _: JClass<'_>,
    id: i64,
    characteristic: i32,
    value: JByteArray<'_>,
) {
    bridge::call(&mut env, |env| {
        let Ok(window) = android_services::current_window() else {
            return Ok(());
        };
        let Some(life) = window
            .bluetooth
            .connections
            .borrow()
            .get(&id)
            .and_then(Weak::upgrade)
        else {
            return Ok(());
        };
        let queue = life.notifications.borrow().upgrade();
        if let Some(queue) = queue.filter(|queue| queue.is_open()) {
            queue.push(BleNotification {
                characteristic,
                value: env.convert_byte_array(value)?,
            });
        }
        Ok(())
    });
}
