use std::{
    ffi::c_void,
    future::poll_fn,
    io::{Error, ErrorKind},
    mem::{offset_of, size_of},
    pin::Pin,
    ptr::NonNull,
    sync::Mutex,
};

use anyhow::Result;
use futures_channel::mpsc;
use futures_core::Stream;
use objc2_core_audio::{
    AudioObjectAddPropertyListener, AudioObjectGetPropertyData, AudioObjectGetPropertyDataSize,
    AudioObjectID, AudioObjectPropertyAddress, AudioObjectPropertyScope,
    AudioObjectPropertySelector, AudioObjectRemovePropertyListener, AudioObjectSetPropertyData,
    kAudioDevicePropertyDataSource, kAudioDevicePropertyDeviceUID,
    kAudioDevicePropertyStreamConfiguration, kAudioDevicePropertyTransportType,
    kAudioDeviceTransportTypeBluetooth, kAudioDeviceTransportTypeBluetoothLE,
    kAudioDeviceTransportTypeBuiltIn, kAudioDeviceTransportTypeDisplayPort,
    kAudioDeviceTransportTypeHDMI, kAudioDeviceTransportTypeUSB, kAudioHardwareNoError,
    kAudioHardwarePropertyDefaultOutputDevice, kAudioHardwarePropertyDevices,
    kAudioObjectPropertyElementMain, kAudioObjectPropertyName, kAudioObjectPropertyScopeGlobal,
    kAudioObjectPropertyScopeOutput, kAudioObjectSystemObject, kAudioObjectUnknown,
};
use objc2_core_audio_types::{AudioBuffer, AudioBufferList};
use objc2_core_foundation::{CFRetained, CFString};
use solor::platform::{AudioOutput, AudioOutputKind, AudioOutputState};

const DATA_SOURCE_HEADPHONES: u32 = u32::from_be_bytes(*b"hdpn");

struct ListenerContext {
    sender: Mutex<mpsc::Sender<()>>,
}

/// Watches CoreAudio device and default output route changes on macOS.
pub struct AudioOutputUpdates {
    initial: Option<AudioOutputState>,
    updates: mpsc::Receiver<()>,
    listener_ctx: *mut ListenerContext,
    devices_addr: AudioObjectPropertyAddress,
    default_addr: AudioObjectPropertyAddress,
}

impl Drop for AudioOutputUpdates {
    fn drop(&mut self) {
        if self.listener_ctx.is_null() {
            return;
        }
        let system_id = kAudioObjectSystemObject as AudioObjectID;
        #[allow(unsafe_code)]
        // SAFETY: Both listeners were registered with `hal_property_listener` and
        // `self.listener_ctx` on the system audio object, and `listener_ctx` remains
        // valid until reclaimed after both removals return.
        unsafe {
            let _ = AudioObjectRemovePropertyListener(
                system_id,
                NonNull::from(&self.devices_addr),
                Some(hal_property_listener),
                self.listener_ctx.cast(),
            );
            let _ = AudioObjectRemovePropertyListener(
                system_id,
                NonNull::from(&self.default_addr),
                Some(hal_property_listener),
                self.listener_ctx.cast(),
            );
            drop(Box::from_raw(self.listener_ctx));
        }
        self.listener_ctx = std::ptr::null_mut();
    }
}

impl AudioOutputUpdates {
    /// Reads the initial snapshot or the latest route state after CoreAudio notifies a change.
    pub async fn next(&mut self) -> Option<Result<AudioOutputState>> {
        if let Some(initial) = self.initial.take() {
            return Some(Ok(initial));
        }
        poll_fn(|cx| Pin::new(&mut self.updates).poll_next(cx)).await?;
        Some(snapshot_outputs())
    }
}

/// Opens a reader for macOS system audio output devices and route changes.
pub fn observe_audio_outputs() -> Result<AudioOutputUpdates> {
    let initial = snapshot_outputs()?;
    let (sender, updates) = mpsc::channel(0);
    let listener_ctx = Box::into_raw(Box::new(ListenerContext {
        sender: Mutex::new(sender),
    }));
    let system_id = kAudioObjectSystemObject as AudioObjectID;
    let devices_addr = property_address(
        kAudioHardwarePropertyDevices,
        kAudioObjectPropertyScopeGlobal,
    );
    let default_addr = property_address(
        kAudioHardwarePropertyDefaultOutputDevice,
        kAudioObjectPropertyScopeGlobal,
    );

    #[allow(unsafe_code)]
    // SAFETY: `hal_property_listener` only accesses `listener_ctx` cleanly and both addresses
    // point to initialized `AudioObjectPropertyAddress` structs on the stack.
    let status = unsafe {
        AudioObjectAddPropertyListener(
            system_id,
            NonNull::from(&devices_addr),
            Some(hal_property_listener),
            listener_ctx.cast(),
        )
    };
    if status != kAudioHardwareNoError {
        #[allow(unsafe_code)]
        // SAFETY: Registration failed so CoreAudio holds no callback referencing `listener_ctx`.
        unsafe {
            drop(Box::from_raw(listener_ctx));
        }
        return Err(core_audio_error(
            "registering CoreAudio device listener",
            status,
        ));
    }

    #[allow(unsafe_code)]
    // SAFETY: Same contract as `devices_addr` listener registration above.
    let status = unsafe {
        AudioObjectAddPropertyListener(
            system_id,
            NonNull::from(&default_addr),
            Some(hal_property_listener),
            listener_ctx.cast(),
        )
    };
    if status != kAudioHardwareNoError {
        #[allow(unsafe_code)]
        // SAFETY: Roll back the first listener before freeing `listener_ctx`.
        unsafe {
            let _ = AudioObjectRemovePropertyListener(
                system_id,
                NonNull::from(&devices_addr),
                Some(hal_property_listener),
                listener_ctx.cast(),
            );
            drop(Box::from_raw(listener_ctx));
        }
        return Err(core_audio_error(
            "registering CoreAudio default output listener",
            status,
        ));
    }

    Ok(AudioOutputUpdates {
        initial: Some(initial),
        updates,
        listener_ctx,
        devices_addr,
        default_addr,
    })
}

/// Audio output enumeration on macOS does not require runtime Bluetooth authorization prompts.
pub async fn authorize_audio_outputs() -> Result<bool> {
    Ok(true)
}

/// Switches the macOS system default audio output device to the device matching `id`.
pub fn request_audio_output(id: &str) -> Result<()> {
    let mut target_device: Option<AudioObjectID> = None;
    for device_id in all_device_ids()? {
        if !has_output_channels(device_id) {
            continue;
        }
        if device_cf_string(device_id, kAudioDevicePropertyDeviceUID).as_deref() == Some(id) {
            target_device = Some(device_id);
            break;
        }
    }
    let Some(mut device_id) = target_device else {
        return Err(
            Error::new(ErrorKind::NotFound, format!("audio output not found: {id}")).into(),
        );
    };
    let system_id = kAudioObjectSystemObject as AudioObjectID;
    let addr = property_address(
        kAudioHardwarePropertyDefaultOutputDevice,
        kAudioObjectPropertyScopeGlobal,
    );
    #[allow(unsafe_code)]
    // SAFETY: `addr` and `device_id` point to valid initialized stack values of size
    // `size_of::<AudioObjectID>()`.
    let status = unsafe {
        AudioObjectSetPropertyData(
            system_id,
            NonNull::from(&addr),
            0,
            std::ptr::null(),
            size_of::<AudioObjectID>() as u32,
            NonNull::from(&mut device_id).cast(),
        )
    };
    if status != kAudioHardwareNoError {
        return Err(core_audio_error(
            "setting default macOS audio output",
            status,
        ));
    }
    Ok(())
}

pub(crate) fn classify_audio_output(
    transport: u32,
    data_source: Option<u32>,
    name: &str,
) -> AudioOutputKind {
    match transport {
        t if t == kAudioDeviceTransportTypeBluetooth
            || t == kAudioDeviceTransportTypeBluetoothLE =>
        {
            AudioOutputKind::Bluetooth
        }
        t if t == kAudioDeviceTransportTypeUSB => AudioOutputKind::Usb,
        t if t == kAudioDeviceTransportTypeHDMI || t == kAudioDeviceTransportTypeDisplayPort => {
            AudioOutputKind::Hdmi
        }
        t if t == kAudioDeviceTransportTypeBuiltIn => {
            let lower = name.to_ascii_lowercase();
            if data_source == Some(DATA_SOURCE_HEADPHONES)
                || lower.contains("headphone")
                || lower.contains("headset")
                || lower.contains("earpiece")
            {
                AudioOutputKind::Headphones
            } else {
                AudioOutputKind::BuiltIn
            }
        }
        _ => AudioOutputKind::Other,
    }
}

pub(crate) fn snapshot_outputs() -> Result<AudioOutputState> {
    let default_id = default_output_device()?;
    let device_ids = all_device_ids()?;
    let mut outputs = Vec::new();
    for device_id in device_ids {
        if !has_output_channels(device_id) {
            continue;
        }
        let id = device_cf_string(device_id, kAudioDevicePropertyDeviceUID)
            .unwrap_or_else(|| format!("coreaudio-{device_id}"));
        let name =
            device_cf_string(device_id, kAudioObjectPropertyName).unwrap_or_else(|| id.clone());
        let transport = device_u32_property(
            device_id,
            kAudioDevicePropertyTransportType,
            kAudioObjectPropertyScopeGlobal,
        )
        .unwrap_or(0);
        let data_source = device_u32_property(
            device_id,
            kAudioDevicePropertyDataSource,
            kAudioObjectPropertyScopeOutput,
        );
        let kind = classify_audio_output(transport, data_source, &name);
        outputs.push(AudioOutput {
            id,
            name,
            kind,
            selected: default_id != kAudioObjectUnknown && device_id == default_id,
        });
    }
    Ok(AudioOutputState {
        outputs,
        bluetooth_permission_required: false,
        failed_output: None,
    })
}

fn property_address(
    selector: AudioObjectPropertySelector,
    scope: AudioObjectPropertyScope,
) -> AudioObjectPropertyAddress {
    AudioObjectPropertyAddress {
        mSelector: selector,
        mScope: scope,
        mElement: kAudioObjectPropertyElementMain,
    }
}

fn default_output_device() -> Result<AudioObjectID> {
    let system_id = kAudioObjectSystemObject as AudioObjectID;
    let addr = property_address(
        kAudioHardwarePropertyDefaultOutputDevice,
        kAudioObjectPropertyScopeGlobal,
    );
    let mut device_id: AudioObjectID = kAudioObjectUnknown;
    let mut data_size = size_of::<AudioObjectID>() as u32;
    #[allow(unsafe_code)]
    // SAFETY: `addr`, `data_size`, and `device_id` point to valid initialized stack values.
    let status = unsafe {
        AudioObjectGetPropertyData(
            system_id,
            NonNull::from(&addr),
            0,
            std::ptr::null(),
            NonNull::from(&mut data_size),
            NonNull::from(&mut device_id).cast(),
        )
    };
    if status != kAudioHardwareNoError {
        return Err(core_audio_error(
            "reading default macOS audio output",
            status,
        ));
    }
    Ok(device_id)
}

fn all_device_ids() -> Result<Vec<AudioObjectID>> {
    let system_id = kAudioObjectSystemObject as AudioObjectID;
    let addr = property_address(
        kAudioHardwarePropertyDevices,
        kAudioObjectPropertyScopeGlobal,
    );
    let mut data_size: u32 = 0;
    #[allow(unsafe_code)]
    // SAFETY: `addr` and `data_size` are valid stack values; `in_qualifier_data` is null with size 0.
    let status = unsafe {
        AudioObjectGetPropertyDataSize(
            system_id,
            NonNull::from(&addr),
            0,
            std::ptr::null(),
            NonNull::from(&mut data_size),
        )
    };
    if status != kAudioHardwareNoError {
        return Err(core_audio_error("querying CoreAudio devices size", status));
    }
    let count = data_size as usize / size_of::<AudioObjectID>();
    if count == 0 {
        return Ok(Vec::new());
    }
    let mut devices = vec![kAudioObjectUnknown; count];
    #[allow(unsafe_code)]
    // SAFETY: `devices` holds `count` elements covering `data_size` bytes.
    let status = unsafe {
        AudioObjectGetPropertyData(
            system_id,
            NonNull::from(&addr),
            0,
            std::ptr::null(),
            NonNull::from(&mut data_size),
            NonNull::new(devices.as_mut_ptr())
                .expect("non-empty Vec pointer")
                .cast(),
        )
    };
    if status != kAudioHardwareNoError {
        return Err(core_audio_error("reading CoreAudio device list", status));
    }
    let actual_count = (data_size as usize / size_of::<AudioObjectID>()).min(devices.len());
    devices.truncate(actual_count);
    Ok(devices)
}

fn has_output_channels(device_id: AudioObjectID) -> bool {
    let addr = property_address(
        kAudioDevicePropertyStreamConfiguration,
        kAudioObjectPropertyScopeOutput,
    );
    let mut data_size: u32 = 0;
    #[allow(unsafe_code)]
    // SAFETY: `addr` and `data_size` are valid initialized stack variables.
    let status = unsafe {
        AudioObjectGetPropertyDataSize(
            device_id,
            NonNull::from(&addr),
            0,
            std::ptr::null(),
            NonNull::from(&mut data_size),
        )
    };
    if status != kAudioHardwareNoError || (data_size as usize) < size_of::<u32>() {
        return false;
    }
    let words = (data_size as usize).div_ceil(size_of::<u64>());
    let mut raw = vec![0_u64; words];
    #[allow(unsafe_code)]
    // SAFETY: `raw` is 8-byte aligned and covers at least `data_size` bytes.
    let status = unsafe {
        AudioObjectGetPropertyData(
            device_id,
            NonNull::from(&addr),
            0,
            std::ptr::null(),
            NonNull::from(&mut data_size),
            NonNull::new(raw.as_mut_ptr())
                .expect("non-empty buffer")
                .cast(),
        )
    };
    if status != kAudioHardwareNoError || (data_size as usize) < size_of::<u32>() {
        return false;
    }
    let base_ptr = raw.as_ptr().cast::<u8>();
    #[allow(unsafe_code)]
    // SAFETY: `data_size >= size_of::<u32>()` was verified above and `raw` has valid memory.
    let num_buffers = unsafe { std::ptr::read_unaligned(base_ptr.cast::<u32>()) } as usize;
    let buffers_offset = offset_of!(AudioBufferList, mBuffers);
    let Some(bytes_needed) = num_buffers
        .checked_mul(size_of::<AudioBuffer>())
        .and_then(|n| buffers_offset.checked_add(n))
    else {
        return false;
    };
    if bytes_needed > data_size as usize {
        return false;
    }
    for index in 0..num_buffers {
        #[allow(unsafe_code)]
        // SAFETY: `buffers_offset + index * size_of::<AudioBuffer>() + size_of::<AudioBuffer>() <= data_size`.
        let buffer = unsafe {
            let ptr = base_ptr
                .add(buffers_offset + index * size_of::<AudioBuffer>())
                .cast::<AudioBuffer>();
            std::ptr::read_unaligned(ptr)
        };
        if buffer.mNumberChannels > 0 {
            return true;
        }
    }
    false
}

fn device_cf_string(
    device_id: AudioObjectID,
    selector: AudioObjectPropertySelector,
) -> Option<String> {
    let addr = property_address(selector, kAudioObjectPropertyScopeGlobal);
    let mut cf_ptr: *const CFString = std::ptr::null();
    let mut data_size = size_of::<*const CFString>() as u32;
    #[allow(unsafe_code)]
    // SAFETY: `cf_ptr` receives an owned CoreFoundation string reference on success.
    let status = unsafe {
        AudioObjectGetPropertyData(
            device_id,
            NonNull::from(&addr),
            0,
            std::ptr::null(),
            NonNull::from(&mut data_size),
            NonNull::from(&mut cf_ptr).cast(),
        )
    };
    if status != kAudioHardwareNoError {
        return None;
    }
    let nn = NonNull::new(cf_ptr.cast_mut())?;
    #[allow(unsafe_code)]
    // SAFETY: CoreAudio property getters follow the Create/Copy rule for CFString properties,
    // transferring one +1 retain to the caller.
    let cf_str = unsafe { CFRetained::from_raw(nn) };
    Some(cf_str.to_string())
}

fn device_u32_property(
    device_id: AudioObjectID,
    selector: AudioObjectPropertySelector,
    scope: AudioObjectPropertyScope,
) -> Option<u32> {
    let addr = property_address(selector, scope);
    let mut value: u32 = 0;
    let mut data_size = size_of::<u32>() as u32;
    #[allow(unsafe_code)]
    // SAFETY: `value` and `data_size` point to initialized `u32` variables on the stack.
    let status = unsafe {
        AudioObjectGetPropertyData(
            device_id,
            NonNull::from(&addr),
            0,
            std::ptr::null(),
            NonNull::from(&mut data_size),
            NonNull::from(&mut value).cast(),
        )
    };
    (status == kAudioHardwareNoError).then_some(value)
}

fn core_audio_error(context: &str, status: i32) -> anyhow::Error {
    Error::other(format!("{context} (OSStatus {status})")).into()
}

#[allow(unsafe_code)]
// SAFETY: `client_data` is the leaked `Box<ListenerContext>` pointer that remains valid until
// `AudioObjectRemovePropertyListener` finishes in `AudioOutputUpdates::drop`.
unsafe extern "C-unwind" fn hal_property_listener(
    _object_id: AudioObjectID,
    _num_addresses: u32,
    _addresses: NonNull<AudioObjectPropertyAddress>,
    client_data: *mut c_void,
) -> i32 {
    let Some(ctx_ptr) = NonNull::new(client_data.cast::<ListenerContext>()) else {
        return kAudioHardwareNoError;
    };
    // SAFETY: Valid for the lifetime of the listener registration as guaranteed by `drop`.
    let ctx = unsafe { ctx_ptr.as_ref() };
    let mut sender = match ctx.sender.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    let _ = sender.try_send(());
    kAudioHardwareNoError
}

#[cfg(test)]
#[path = "../tests/unit/audio_outputs.rs"]
mod tests;
