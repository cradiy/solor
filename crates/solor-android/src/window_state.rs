use solor::{
    Rgba,
    layout::Edges,
    platform::{
        AppLifecycle, ColorScheme, WindowInsets, WindowListeners, WindowState, WindowSubscription,
    },
    px,
};
use std::cell::Cell;

pub(super) struct LifecycleState {
    current: Cell<AppLifecycle>,
    listeners: WindowListeners<AppLifecycle>,
}

impl LifecycleState {
    pub(super) fn new(initial: AppLifecycle) -> Self {
        Self {
            current: Cell::new(initial),
            listeners: WindowListeners::default(),
        }
    }

    pub(super) fn get(&self) -> AppLifecycle {
        self.current.get()
    }

    pub(super) fn update(&self, phase: AppLifecycle) {
        if self.current.replace(phase) != phase {
            self.listeners.notify(phase);
        }
    }

    pub(super) fn observe(&self, listener: Box<dyn FnMut(AppLifecycle)>) -> WindowSubscription {
        self.listeners.observe(listener)
    }

    pub(super) fn clear(&self) {
        self.listeners.clear();
    }
}

#[derive(Default)]
pub(super) struct PresentationState {
    current: Cell<WindowState>,
    reported: Cell<WindowState>,
    listeners: WindowListeners<WindowState>,
    insets: Cell<Option<WindowInsets>>,
    reported_insets: Cell<Option<WindowInsets>>,
    inset_listeners: WindowListeners<WindowInsets>,
    reduced_motion: Cell<bool>,
    reported_reduced_motion: Cell<bool>,
    motion_listeners: WindowListeners<bool>,
    color_scheme: Cell<Option<ColorScheme>>,
    color_scheme_listeners: WindowListeners<Option<ColorScheme>>,
    accent_color: Cell<Option<Rgba>>,
    accent_color_listeners: WindowListeners<Option<Rgba>>,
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

    pub(super) fn prefers_reduced_motion(&self) -> bool {
        self.reduced_motion.get()
    }

    pub(super) fn set_reduced_motion(&self, reduced: bool) {
        self.reduced_motion.set(reduced);
    }

    pub(super) fn observe_reduced_motion(
        &self,
        listener: Box<dyn FnMut(bool)>,
    ) -> WindowSubscription {
        self.motion_listeners.observe(listener)
    }

    pub(super) fn color_scheme(&self) -> Option<ColorScheme> {
        self.color_scheme.get()
    }

    pub(super) fn update_color_scheme(&self, scheme: Option<ColorScheme>) {
        if self.color_scheme.replace(scheme) != scheme {
            self.color_scheme_listeners.notify(scheme);
        }
    }

    pub(super) fn observe_color_scheme(
        &self,
        listener: Box<dyn FnMut(Option<ColorScheme>)>,
    ) -> WindowSubscription {
        self.color_scheme_listeners.observe(listener)
    }

    pub(super) fn accent_color(&self) -> Option<Rgba> {
        self.accent_color.get()
    }

    pub(super) fn update_accent_color(&self, color: Option<Rgba>) {
        if self.accent_color.replace(color) != color {
            self.accent_color_listeners.notify(color);
        }
    }

    pub(super) fn observe_accent_color(
        &self,
        listener: Box<dyn FnMut(Option<Rgba>)>,
    ) -> WindowSubscription {
        self.accent_color_listeners.observe(listener)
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
        let reduced = self.prefers_reduced_motion();
        if self.reported_reduced_motion.replace(reduced) != reduced {
            self.motion_listeners.notify(reduced);
        }
    }

    pub(super) fn clear(&self) {
        self.listeners.clear();
        self.inset_listeners.clear();
        self.motion_listeners.clear();
        self.color_scheme_listeners.clear();
        self.accent_color_listeners.clear();
    }
}

pub(super) fn from_android_argb(argb: i32) -> Option<Rgba> {
    let bits = argb as u32;
    let alpha = ((bits >> 24) & 0xff) as u8;
    if alpha == 0 {
        return None;
    }
    Some(Rgba::new(
        ((bits >> 16) & 0xff) as u8,
        ((bits >> 8) & 0xff) as u8,
        (bits & 0xff) as u8,
        alpha,
    ))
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
