use super::*;
use std::io::ErrorKind;

#[test]
fn classify_audio_output_maps_transport_types_and_headphones() {
    assert_eq!(
        classify_audio_output(
            kAudioDeviceTransportTypeBuiltIn,
            None,
            "MacBook Pro Speakers"
        ),
        AudioOutputKind::BuiltIn
    );
    assert_eq!(
        classify_audio_output(
            kAudioDeviceTransportTypeBuiltIn,
            Some(DATA_SOURCE_HEADPHONES),
            "Built-in Output",
        ),
        AudioOutputKind::Headphones
    );
    assert_eq!(
        classify_audio_output(
            kAudioDeviceTransportTypeBuiltIn,
            None,
            "External Headphones",
        ),
        AudioOutputKind::Headphones
    );
    assert_eq!(
        classify_audio_output(kAudioDeviceTransportTypeBluetooth, None, "AirPods Pro"),
        AudioOutputKind::Bluetooth
    );
    assert_eq!(
        classify_audio_output(kAudioDeviceTransportTypeBluetoothLE, None, "BLE Audio"),
        AudioOutputKind::Bluetooth
    );
    assert_eq!(
        classify_audio_output(kAudioDeviceTransportTypeUSB, None, "USB DAC"),
        AudioOutputKind::Usb
    );
    assert_eq!(
        classify_audio_output(kAudioDeviceTransportTypeHDMI, None, "Studio Display"),
        AudioOutputKind::Hdmi
    );
    assert_eq!(
        classify_audio_output(kAudioDeviceTransportTypeDisplayPort, None, "DP Monitor"),
        AudioOutputKind::Hdmi
    );
    assert_eq!(
        classify_audio_output(
            objc2_core_audio::kAudioDeviceTransportTypeAirPlay,
            None,
            "Living Room"
        ),
        AudioOutputKind::Other
    );
    assert_eq!(
        classify_audio_output(
            objc2_core_audio::kAudioDeviceTransportTypeVirtual,
            None,
            "Virtual"
        ),
        AudioOutputKind::Other
    );
}

#[test]
fn snapshot_outputs_reads_coreaudio_devices_cleanly() {
    let state = snapshot_outputs().expect("CoreAudio output snapshot should succeed");
    assert!(!state.bluetooth_permission_required);
    assert!(state.failed_output.is_none());
    let selected_count = state.outputs.iter().filter(|o| o.selected).count();
    assert!(selected_count <= 1);
    for output in &state.outputs {
        assert!(!output.id.is_empty());
        assert!(!output.name.is_empty());
    }
}

#[test]
fn request_audio_output_rejects_unknown_device_id() {
    let err = request_audio_output("nonexistent-solor-audio-uid")
        .expect_err("unknown UID should return NotFound");
    let io_err = err.downcast_ref::<std::io::Error>();
    assert_eq!(io_err.map(|e| e.kind()), Some(ErrorKind::NotFound));
}
