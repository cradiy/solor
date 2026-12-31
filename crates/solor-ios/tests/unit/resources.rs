use super::*;

#[test]
fn maps_application_state_and_thermal_state() {
    assert_eq!(lifecycle_from_app_state_raw(0), AppLifecycle::Foreground);
    assert_eq!(lifecycle_from_app_state_raw(1), AppLifecycle::Foreground);
    assert_eq!(lifecycle_from_app_state_raw(2), AppLifecycle::Background);

    assert_eq!(thermal_from_raw(0), ThermalState::Nominal);
    assert_eq!(thermal_from_raw(1), ThermalState::Fair);
    assert_eq!(thermal_from_raw(2), ThermalState::Serious);
    assert_eq!(thermal_from_raw(3), ThermalState::Critical);
    assert_eq!(thermal_from_raw(99), ThermalState::Critical);
}
