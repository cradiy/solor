use super::*;

#[test]
fn classifies_ios_audio_session_ports_and_deduplicates_routes() {
    assert_eq!(classify_ios_port_type("Speaker"), AudioOutputKind::BuiltIn);
    assert_eq!(classify_ios_port_type("Receiver"), AudioOutputKind::BuiltIn);
    assert_eq!(
        classify_ios_port_type("Headphones"),
        AudioOutputKind::Headphones
    );
    assert_eq!(
        classify_ios_port_type("BluetoothA2DPOutput"),
        AudioOutputKind::Bluetooth
    );
    assert_eq!(
        classify_ios_port_type("BluetoothHFP"),
        AudioOutputKind::Bluetooth
    );
    assert_eq!(
        classify_ios_port_type("BluetoothLE"),
        AudioOutputKind::Bluetooth
    );
    assert_eq!(classify_ios_port_type("USBAudio"), AudioOutputKind::Usb);
    assert_eq!(classify_ios_port_type("HDMI"), AudioOutputKind::Hdmi);
    assert_eq!(classify_ios_port_type("DisplayPort"), AudioOutputKind::Hdmi);
    assert_eq!(classify_ios_port_type("AirPlay"), AudioOutputKind::Other);

    let state = state_from_raw_outputs([
        (
            "bt-1".to_owned(),
            "AirPods Pro".to_owned(),
            "BluetoothA2DPOutput".to_owned(),
        ),
        (
            "bt-1".to_owned(),
            "Duplicate".to_owned(),
            "BluetoothA2DPOutput".to_owned(),
        ),
        ("".to_owned(), "".to_owned(), "Speaker".to_owned()),
    ]);
    assert!(!state.bluetooth_permission_required);
    assert_eq!(state.failed_output, None);
    assert_eq!(state.outputs.len(), 2);
    assert_eq!(state.outputs[0].id, "bt-1");
    assert_eq!(state.outputs[0].name, "AirPods Pro");
    assert_eq!(state.outputs[0].kind, AudioOutputKind::Bluetooth);
    assert!(state.outputs[0].selected);
    assert_eq!(state.outputs[1].id, "Speaker");
    assert_eq!(state.outputs[1].name, "Speaker");
    assert_eq!(state.outputs[1].kind, AudioOutputKind::BuiltIn);
}
