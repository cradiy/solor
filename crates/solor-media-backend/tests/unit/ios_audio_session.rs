use super::*;

#[test]
fn classifies_ios_audio_interruption_and_route_suspension_codes() {
    assert!(is_interruption_began(AV_AUDIO_SESSION_INTERRUPTION_BEGAN));
    assert!(!is_interruption_began(0));
    assert!(!is_interruption_began(2));

    assert!(is_old_device_unavailable(
        AV_AUDIO_SESSION_ROUTE_OLD_DEVICE_UNAVAILABLE
    ));
    assert!(!is_old_device_unavailable(0));
    assert!(!is_old_device_unavailable(1));
    assert!(!is_old_device_unavailable(3));
}
