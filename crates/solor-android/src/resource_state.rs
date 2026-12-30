use solor::platform::{MemoryTrimLevel, ThermalState, WindowListeners, WindowSubscription};
use std::cell::Cell;

#[derive(Default)]
pub(super) struct ResourceState {
    trim_listeners: WindowListeners<MemoryTrimLevel>,
    thermal: Cell<Option<ThermalState>>,
    thermal_listeners: WindowListeners<ThermalState>,
}

impl ResourceState {
    pub(super) fn trim_memory(&self, level: i32) -> Option<MemoryTrimLevel> {
        let level = match level {
            80.. | 15..=19 => MemoryTrimLevel::Critical,
            60..=79 | 5..=14 => MemoryTrimLevel::Moderate,
            40..=59 => MemoryTrimLevel::Background,
            20..=39 => MemoryTrimLevel::UiHidden,
            _ => return None,
        };
        self.trim_listeners.notify(level);
        Some(level)
    }

    pub(super) fn observe_memory_trim(
        &self,
        listener: Box<dyn FnMut(MemoryTrimLevel)>,
    ) -> WindowSubscription {
        self.trim_listeners.observe(listener)
    }

    pub(super) fn thermal(&self) -> Option<ThermalState> {
        self.thermal.get()
    }

    pub(super) fn update_thermal(&self, status: i32) {
        let state = match status {
            0 => ThermalState::Nominal,
            1 => ThermalState::Fair,
            2 | 3 => ThermalState::Serious,
            4.. => ThermalState::Critical,
            _ => return,
        };
        if self.thermal.replace(Some(state)) != Some(state) {
            self.thermal_listeners.notify(state);
        }
    }

    pub(super) fn observe_thermal(
        &self,
        listener: Box<dyn FnMut(ThermalState)>,
    ) -> WindowSubscription {
        self.thermal_listeners.observe(listener)
    }

    pub(super) fn clear(&self) {
        self.trim_listeners.clear();
        self.thermal_listeners.clear();
    }
}
