use solor::{
    layout::Edges,
    platform::{WindowInsets, WindowListeners, WindowState, WindowSubscription},
    px,
};
use std::cell::Cell;

#[derive(Default)]
pub(super) struct PresentationState {
    current: Cell<WindowState>,
    reported: Cell<WindowState>,
    listeners: WindowListeners<WindowState>,
    insets: Cell<Option<WindowInsets>>,
    reported_insets: Cell<Option<WindowInsets>>,
    inset_listeners: WindowListeners<WindowInsets>,
}

impl PresentationState {
    pub(super) fn set_active(&self, active: bool) -> bool {
        self.update(WindowState {
            active,
            ..self.get()
        })
    }

    pub(super) fn set_fullscreen(&self, fullscreen: bool) -> bool {
        self.update(WindowState {
            fullscreen,
            ..self.get()
        })
    }

    fn update(&self, state: WindowState) -> bool {
        self.current.replace(state) != state
    }

    pub(super) fn get(&self) -> WindowState {
        self.current.get()
    }

    pub(super) fn observe(&self, listener: Box<dyn FnMut(WindowState)>) -> WindowSubscription {
        self.listeners.observe(listener)
    }

    pub(super) fn insets(&self) -> Option<WindowInsets> {
        self.insets.get()
    }

    pub(super) fn set_insets(&self, insets: WindowInsets) {
        self.insets.set(Some(insets));
    }

    pub(super) fn observe_insets(
        &self,
        listener: Box<dyn FnMut(WindowInsets)>,
    ) -> WindowSubscription {
        self.inset_listeners.observe(listener)
    }

    pub(super) fn publish(&self) {
        let state = self.get();
        if self.reported.replace(state) != state {
            self.listeners.notify(state);
        }
        if let Some(insets) = self.insets.get()
            && self.reported_insets.replace(Some(insets)) != Some(insets)
        {
            self.inset_listeners.notify(insets);
        }
    }

    pub(super) fn clear(&self) {
        self.listeners.clear();
        self.inset_listeners.clear();
    }
}

pub(super) fn from_android_insets(values: [i32; 12], density: f32) -> anyhow::Result<WindowInsets> {
    anyhow::ensure!(
        density.is_finite() && density > 0.0,
        "invalid Android inset density"
    );
    // Each Android inset group is sent in left, top, right, bottom order.
    let logical = |index: usize| px(values[index] as f32 / density);
    let [safe_area, ime, consumed] = std::array::from_fn(|group| {
        let offset = group * 4;
        Edges {
            left: logical(offset),
            top: logical(offset + 1),
            right: logical(offset + 2),
            bottom: logical(offset + 3),
        }
    });
    Ok(WindowInsets {
        safe_area,
        ime,
        consumed,
    })
}
