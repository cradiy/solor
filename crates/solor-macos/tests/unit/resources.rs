use super::*;
use dispatch2::dispatch_source_memorypressure_flags_t;

#[test]
fn map_thermal_state_maps_all_process_info_variants() {
    assert_eq!(
        map_thermal_state(NSProcessInfoThermalState::Nominal),
        ThermalState::Nominal
    );
    assert_eq!(
        map_thermal_state(NSProcessInfoThermalState::Fair),
        ThermalState::Fair
    );
    assert_eq!(
        map_thermal_state(NSProcessInfoThermalState::Serious),
        ThermalState::Serious
    );
    assert_eq!(
        map_thermal_state(NSProcessInfoThermalState::Critical),
        ThermalState::Critical
    );
    assert_eq!(
        map_thermal_state(NSProcessInfoThermalState(99)),
        ThermalState::Critical
    );
    assert!(thermal_state().is_ok());
}

#[test]
fn lifecycle_from_flags_combines_active_hidden_and_occlusion() {
    assert_eq!(
        lifecycle_from_flags(true, false, true),
        AppLifecycle::Foreground
    );
    assert_eq!(
        lifecycle_from_flags(true, false, false),
        AppLifecycle::Foreground
    );
    assert_eq!(
        lifecycle_from_flags(false, false, true),
        AppLifecycle::Foreground
    );
    assert_eq!(
        lifecycle_from_flags(false, false, false),
        AppLifecycle::Background
    );
    assert_eq!(
        lifecycle_from_flags(true, true, true),
        AppLifecycle::Background
    );
}

#[test]
fn memory_trim_from_pressure_flags_prioritizes_critical_over_warn() {
    assert_eq!(
        memory_trim_from_pressure_flags(
            dispatch_source_memorypressure_flags_t::DISPATCH_MEMORYPRESSURE_NORMAL.0 as usize
        ),
        None
    );
    assert_eq!(
        memory_trim_from_pressure_flags(
            dispatch_source_memorypressure_flags_t::DISPATCH_MEMORYPRESSURE_WARN.0 as usize
        ),
        Some(MemoryTrimLevel::Moderate)
    );
    assert_eq!(
        memory_trim_from_pressure_flags(
            dispatch_source_memorypressure_flags_t::DISPATCH_MEMORYPRESSURE_CRITICAL.0 as usize
        ),
        Some(MemoryTrimLevel::Critical)
    );
    assert_eq!(
        memory_trim_from_pressure_flags(
            (dispatch_source_memorypressure_flags_t::DISPATCH_MEMORYPRESSURE_WARN.0
                | dispatch_source_memorypressure_flags_t::DISPATCH_MEMORYPRESSURE_CRITICAL.0)
                as usize
        ),
        Some(MemoryTrimLevel::Critical)
    );
}
