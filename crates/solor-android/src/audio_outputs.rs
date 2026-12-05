use super::{WindowLife, bridge, permissions, services};
use anyhow::{Context, Result};
use futures::{StreamExt, channel::mpsc};
use jni::{
    JNIEnv,
    objects::{JClass, JObject, JObjectArray, JString, JValue},
};
use solor::platform::{AudioOutput, AudioOutputKind, AudioOutputState, WindowSubscription};
use std::rc::{Rc, Weak};

/// Watches the latest audio routing state for a Solor window.
pub struct AudioOutputUpdates {
    window: Weak<WindowLife>,
    initial: Option<AudioOutputState>,
    updates: mpsc::Receiver<()>,
    _subscription: WindowSubscription,
}

impl AudioOutputUpdates {
    /// Reads the current routing state after the reader opens or a change arrives.
    pub async fn next(&mut self) -> Option<Result<AudioOutputState>> {
        if let Some(initial) = self.initial.take() {
            return self
                .window
                .upgrade()
                .filter(|window| window.open.get())
                .map(|_| Ok(initial));
        }
        self.updates.next().await?;
        let window = self.window.upgrade().filter(|window| window.open.get())?;
        Some(snapshot(&window))
    }
}

/// Opens a reader for system audio output changes on the UI thread.
pub fn observe_audio_outputs() -> Result<AudioOutputUpdates> {
    let window = services::current_window()?;
    let initial = snapshot(&window)?;
    let (mut sender, updates) = mpsc::channel(0);
    // One queued notification is enough. Each read fetches the latest route snapshot.
    let subscription = window.audio_output_listeners.observe(Box::new(move |()| {
        let _ = sender.try_send(());
    }));
    Ok(AudioOutputUpdates {
        window: Rc::downgrade(&window),
        initial: Some(initial),
        updates,
        _subscription: subscription,
    })
}

/// Requests the Android permissions needed to expose Bluetooth audio outputs.
pub async fn authorize_audio_outputs() -> Result<bool> {
    let window = services::current_window()?;
    if !snapshot(&window)?.bluetooth_permission_required {
        return Ok(true);
    }
    let statuses = permissions::request_permissions(&[
        "android.permission.BLUETOOTH_CONNECT",
        "android.permission.BLUETOOTH_SCAN",
    ])
    .await?;
    if window.open.get() {
        window.audio_output_listeners.notify(());
    }
    Ok(statuses.is_some_and(|statuses| {
        statuses
            .into_iter()
            .all(|status| status == permissions::PermissionStatus::Granted)
    }))
}

/// Asks Android to switch the audio route. The observed state reports the result.
pub fn request_audio_output(id: &str) -> Result<()> {
    let window = services::current_window()?;
    window
        .wake
        .with_view("selecting the Android audio output", |env, view| {
            let id = env.new_string(id)?;
            env.call_method(
                view,
                "selectAudioOutput",
                "(Ljava/lang/String;)V",
                &[JValue::Object(&id)],
            )?;
            Ok(())
        })
}

fn snapshot(window: &WindowLife) -> Result<AudioOutputState> {
    window
        .wake
        .with_view("reading Android audio outputs", |env, view| {
            let snapshot = env
                .call_method(
                    view,
                    "audioOutputSnapshot",
                    "()Ldev/solor/android/AudioOutputSnapshot;",
                    &[],
                )?
                .l()?;
            let outputs = JObjectArray::from(
                env.call_method(
                    &snapshot,
                    "getOutputs",
                    "()[Ldev/solor/android/AudioOutputInfo;",
                    &[],
                )?
                .l()?,
            );
            let mut devices = Vec::new();
            for index in 0..env.get_array_length(&outputs)? {
                let device = env.get_object_array_element(&outputs, index)?;
                let device = env.auto_local(device);
                devices.push(AudioOutput {
                    id: string_property(env, device.as_ref(), "getId")?
                        .context("missing audio output ID")?,
                    name: string_property(env, device.as_ref(), "getName")?
                        .context("missing audio output name")?,
                    kind: match env
                        .call_method(device.as_ref(), "getKind", "()I", &[])?
                        .i()?
                    {
                        1 | 2 => AudioOutputKind::BuiltIn,
                        3 | 4 => AudioOutputKind::Headphones,
                        7 | 8 | 23 | 26 | 27 | 30 => AudioOutputKind::Bluetooth,
                        11 | 12 | 22 => AudioOutputKind::Usb,
                        9 | 10 | 29 => AudioOutputKind::Hdmi,
                        _ => AudioOutputKind::Other,
                    },
                    selected: env
                        .call_method(device.as_ref(), "getSelected", "()Z", &[])?
                        .z()?,
                });
            }
            Ok(AudioOutputState {
                outputs: devices,
                bluetooth_permission_required: env
                    .call_method(&snapshot, "getBluetoothPermissionRequired", "()Z", &[])?
                    .z()?,
                failed_output: string_property(env, &snapshot, "getFailedOutput")?,
            })
        })
}

fn string_property(
    env: &mut JNIEnv<'_>,
    object: &JObject<'_>,
    getter: &str,
) -> Result<Option<String>> {
    let value = JString::from(
        env.call_method(object, getter, "()Ljava/lang/String;", &[])?
            .l()?,
    );
    if value.is_null() {
        return Ok(None);
    }
    let value = env.auto_local(value);
    Ok(Some(env.get_string(value.as_ref())?.into()))
}

pub(super) extern "system" fn changed(mut env: JNIEnv<'_>, _: JClass<'_>) {
    bridge::call(&mut env, |_| {
        if let Ok(window) = services::current_window() {
            window.audio_output_listeners.notify(());
        }
        Ok(())
    });
}
