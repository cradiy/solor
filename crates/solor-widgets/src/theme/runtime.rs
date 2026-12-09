//! Reactive theme runtime, decoupled material channel, and scoped providers.
use std::rc::Rc;

use anyhow::Result;
use solor::{
    Context, IntoElement, Pixels, ProvideContext, Rgba, Signal, component, provide_context, px,
};

use crate::{
    design::DesignPack,
    style::{ComponentStyles, MaterialMode, StyleValue, Token, default_styles},
    theme::{ResolveContext, StyleError, ThemeConfig, ThemeScope, ThemeStore},
};

/// How a widget binds to the application's [`MaterialMode`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MaterialPreference {
    /// Follow the active [`ThemeRuntime`] material mode reactively.
    #[default]
    Follow,
    /// Pin a fixed material mode and never subscribe to global material updates.
    Fixed(MaterialMode),
    /// Follow a reactive `Option<MaterialMode>` signal (`None` follows global, `Some` pins).
    Dynamic(Signal<Option<MaterialMode>>),
}

/// Snapshot of validated theme, component recipes, motion, and touch settings.
///
/// Material changes are carried on [`ThemeRuntime::material_signal`] so fixed-material
/// widgets do not recompute when only the global material switches.
#[derive(Clone, Debug)]
pub struct ThemeRuntimeState {
    /// Validated theme and mode store.
    pub store: ThemeStore,
    /// Validated component recipe registry.
    pub styles: ComponentStyles,
    /// Application default style set name.
    pub style_set: String,
    /// Monotonic revision incremented only on non-material theme/style/mode/set updates.
    pub revision: u64,
    /// Whether motion and transitions should be reduced.
    pub reduced_motion: bool,
    /// Minimum touch target extent applied when hit-testing touch pointers.
    pub touch_min_target: Pixels,
}

impl PartialEq for ThemeRuntimeState {
    fn eq(&self, other: &Self) -> bool {
        self.revision == other.revision
            && self.reduced_motion == other.reduced_motion
            && self.touch_min_target == other.touch_min_target
    }
}

/// Reactive theme runtime injected via [`provide_theme`] or passed explicitly to widgets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThemeRuntime {
    state: Signal<ThemeRuntimeState>,
    material: Signal<MaterialMode>,
}

impl ThemeRuntime {
    /// Creates a theme runtime using `store`, `style_set`, and [`default_styles()`].
    pub fn new(
        cx: &mut Context<'_>,
        store: ThemeStore,
        style_set: impl Into<String>,
    ) -> Result<Self, StyleError> {
        Self::with_styles(cx, store, style_set, default_styles())
    }

    /// Creates a theme runtime with custom validated [`ComponentStyles`].
    pub fn with_styles(
        cx: &mut Context<'_>,
        store: ThemeStore,
        style_set: impl Into<String>,
        styles: ComponentStyles,
    ) -> Result<Self, StyleError> {
        let style_set = style_set.into();
        ResolveContext::new(store.theme(), store.mode(), &style_set)?;
        styles.validate(store.theme())?;
        let initial_material = store.theme().material;
        let state = cx.signal(ThemeRuntimeState {
            store,
            styles,
            style_set,
            revision: 0,
            reduced_motion: false,
            touch_min_target: px(44.0),
        });
        let material = cx.signal(initial_material);
        Ok(Self { state, material })
    }

    /// Creates a theme runtime from a validated [`ThemeConfig`].
    pub fn from_config(cx: &mut Context<'_>, config: ThemeConfig) -> Result<Self, StyleError> {
        let store = ThemeStore::new(config.theme, config.mode)?;
        Self::new(cx, store, config.style_set)
    }

    /// Creates a theme runtime from a [`DesignPack`] in the given color `mode`.
    pub fn from_design(
        cx: &mut Context<'_>,
        pack: DesignPack,
        mode: impl Into<String>,
    ) -> Result<Self, StyleError> {
        pack.validate()?;
        let store = ThemeStore::new(pack.theme, mode)?;
        Self::with_styles(cx, store, pack.style_set, pack.styles)
    }

    /// Creates a runtime initialized with [`DesignPack::neutral`] in `"light"` mode.
    pub fn default_in(cx: &mut Context<'_>) -> Self {
        Self::from_design(cx, DesignPack::neutral(), "light")
            .expect("built-in neutral design pack must validate")
    }

    /// Signal carrying validated theme, mode, style set, and component recipes.
    pub fn state_signal(self) -> Signal<ThemeRuntimeState> {
        self.state
    }

    /// Decoupled signal carrying the global [`MaterialMode`].
    pub fn material_signal(self) -> Signal<MaterialMode> {
        self.material
    }

    /// Returns the active color mode name.
    pub fn mode(self, cx: &Context<'_>) -> Result<String> {
        Ok(cx.read(self.state)?.store.mode().to_owned())
    }

    /// Returns the active application default style set name.
    pub fn style_set(self, cx: &Context<'_>) -> Result<String> {
        Ok(cx.read(self.state)?.style_set.clone())
    }

    /// Returns the active global [`MaterialMode`].
    pub fn material_mode(self, cx: &Context<'_>) -> Result<MaterialMode> {
        Ok(*cx.read(self.material)?)
    }

    /// Returns the current theme/style revision number.
    pub fn revision(self, cx: &Context<'_>) -> Result<u64> {
        Ok(cx.read(self.state)?.revision)
    }

    /// Returns the complete current [`ThemeConfig`] snapshot (including global material mode).
    pub fn configuration(self, cx: &Context<'_>) -> Result<ThemeConfig> {
        let state = cx.read(self.state)?;
        let material = *cx.read(self.material)?;
        let mut theme = state.store.theme().clone();
        theme.material = material;
        Ok(ThemeConfig {
            theme,
            mode: state.store.mode().to_owned(),
            style_set: state.style_set.clone(),
        })
    }

    /// Resolves a named color token against the current active theme, mode, and style set.
    pub fn resolve_color(self, cx: &Context<'_>, token: &str) -> Result<Rgba, StyleError> {
        let state = cx
            .read(self.state)
            .map_err(|err| StyleError::new("runtime", err.to_string()))?;
        let context =
            ResolveContext::new(state.store.theme(), state.store.mode(), &state.style_set)?;
        context.resolve(&StyleValue::from(Token::<Rgba>::new(token)))
    }

    /// Switches the active color mode atomically after confirming it exists in the theme.
    pub fn set_mode(self, cx: &mut Context<'_>, mode: impl Into<String>) -> Result<(), StyleError> {
        let mode = mode.into();
        let current = cx
            .read(self.state)
            .map_err(|err| StyleError::new("runtime", err.to_string()))?
            .clone();
        let mut store = current.store.clone();
        if !store.set_mode(mode)? {
            return Ok(());
        }
        let next = ThemeRuntimeState {
            store,
            styles: current.styles,
            style_set: current.style_set,
            revision: current.revision.wrapping_add(1),
            reduced_motion: current.reduced_motion,
            touch_min_target: current.touch_min_target,
        };
        cx.set(self.state, next)
            .map_err(|err| StyleError::new("runtime", err.to_string()))
    }

    /// Toggles between `"light"` and `"dark"` modes when both are present.
    pub fn toggle_mode(self, cx: &mut Context<'_>) -> Result<(), StyleError> {
        let next = if self
            .mode(cx)
            .map_err(|err| StyleError::new("runtime", err.to_string()))?
            == "dark"
        {
            "light"
        } else {
            "dark"
        };
        self.set_mode(cx, next)
    }

    /// Switches the application default style set atomically after validation.
    pub fn set_style_set(
        self,
        cx: &mut Context<'_>,
        style_set: impl Into<String>,
    ) -> Result<(), StyleError> {
        let style_set = style_set.into();
        let current = cx
            .read(self.state)
            .map_err(|err| StyleError::new("runtime", err.to_string()))?
            .clone();
        ResolveContext::new(current.store.theme(), current.store.mode(), &style_set)?;
        if current.style_set == style_set {
            return Ok(());
        }
        let next = ThemeRuntimeState {
            store: current.store,
            styles: current.styles,
            style_set,
            revision: current.revision.wrapping_add(1),
            reduced_motion: current.reduced_motion,
            touch_min_target: current.touch_min_target,
        };
        cx.set(self.state, next)
            .map_err(|err| StyleError::new("runtime", err.to_string()))
    }

    /// Updates only the global [`MaterialMode`] without bumping theme revision or notifying fixed controls.
    pub fn set_material_mode(self, cx: &mut Context<'_>, mode: MaterialMode) -> Result<()> {
        if *cx.read(self.material)? != mode {
            cx.set(self.material, mode)?;
        }
        Ok(())
    }

    /// Atomically validates and replaces the active [`ComponentStyles`] registry.
    pub fn replace_styles(
        self,
        cx: &mut Context<'_>,
        styles: ComponentStyles,
    ) -> Result<(), StyleError> {
        let current = cx
            .read(self.state)
            .map_err(|err| StyleError::new("runtime", err.to_string()))?
            .clone();
        styles.validate(current.store.theme())?;
        let next = ThemeRuntimeState {
            store: current.store,
            styles,
            style_set: current.style_set,
            revision: current.revision.wrapping_add(1),
            reduced_motion: current.reduced_motion,
            touch_min_target: current.touch_min_target,
        };
        cx.set(self.state, next)
            .map_err(|err| StyleError::new("runtime", err.to_string()))
    }

    /// Atomically switches to another [`DesignPack`], replacing tokens, recipes, and style set.
    ///
    /// The active color mode is kept and must exist in the pack's theme. The global
    /// [`MaterialMode`] is independent of the design pack and stays unchanged.
    pub fn apply_design(self, cx: &mut Context<'_>, pack: DesignPack) -> Result<(), StyleError> {
        pack.validate()?;
        let current = cx
            .read(self.state)
            .map_err(|err| StyleError::new("runtime", err.to_string()))?
            .clone();
        let mut theme = pack.theme;
        theme.material = current.store.theme().material;
        let store = ThemeStore::new(theme, current.store.mode())?;
        let next = ThemeRuntimeState {
            store,
            styles: pack.styles,
            style_set: pack.style_set,
            revision: current.revision.wrapping_add(1),
            ..current
        };
        cx.set(self.state, next)
            .map_err(|err| StyleError::new("runtime", err.to_string()))
    }

    /// Atomically applies a complete [`ThemeConfig`].
    ///
    /// Material-only configuration changes update [`Self::material_signal`] alone without
    /// incrementing [`ThemeRuntimeState::revision`] or firing fixed-material subscribers.
    pub fn apply_config(self, cx: &mut Context<'_>, config: ThemeConfig) -> Result<(), StyleError> {
        let current = cx
            .read(self.state)
            .map_err(|err| StyleError::new("runtime", err.to_string()))?
            .clone();
        let current_material = *cx
            .read(self.material)
            .map_err(|err| StyleError::new("runtime", err.to_string()))?;

        let store = ThemeStore::new(config.theme, config.mode)?;
        ResolveContext::new(store.theme(), store.mode(), &config.style_set)?;
        current.styles.validate(store.theme())?;

        let theme_changed = current.store.theme().modes != store.theme().modes
            || current.store.theme().style_sets != store.theme().style_sets
            || current.store.mode() != store.mode()
            || current.style_set != config.style_set;
        let next_material = store.theme().material;
        let material_changed = next_material != current_material;

        if theme_changed {
            let next = ThemeRuntimeState {
                store,
                styles: current.styles,
                style_set: config.style_set,
                revision: current.revision.wrapping_add(1),
                reduced_motion: current.reduced_motion,
                touch_min_target: current.touch_min_target,
            };
            cx.set(self.state, next)
                .map_err(|err| StyleError::new("runtime", err.to_string()))?;
        }
        if material_changed {
            cx.set(self.material, next_material)
                .map_err(|err| StyleError::new("runtime", err.to_string()))?;
        }
        Ok(())
    }

    /// Enables or disables reduced-motion mode across widgets following this runtime.
    pub fn set_reduced_motion(self, cx: &mut Context<'_>, reduced: bool) -> Result<()> {
        let current = cx.read(self.state)?.clone();
        if current.reduced_motion == reduced {
            return Ok(());
        }
        let next = ThemeRuntimeState {
            reduced_motion: reduced,
            ..current
        };
        cx.set(self.state, next)
    }

    /// Sets the minimum touch target extent enforced by widgets for touch pointers.
    pub fn set_touch_min_target(self, cx: &mut Context<'_>, min_target: Pixels) -> Result<()> {
        let current = cx.read(self.state)?.clone();
        if current.touch_min_target == min_target {
            return Ok(());
        }
        let next = ThemeRuntimeState {
            touch_min_target: min_target,
            ..current
        };
        cx.set(self.state, next)
    }
}

/// Accumulated stack of ancestor [`ThemeScope`] overrides stored in Solor's scoped context.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScopedThemeStack {
    /// Scopes ordered from outermost ancestor to innermost provider.
    pub scopes: Rc<[ThemeScope]>,
}

impl ScopedThemeStack {
    fn extended(parent: Option<&Self>, scope: ThemeScope) -> Self {
        let mut scopes: Vec<ThemeScope> = parent
            .map(|stack| stack.scopes.to_vec())
            .unwrap_or_default();
        scopes.push(scope);
        Self {
            scopes: Rc::from(scopes),
        }
    }
}

/// Provides a [`ThemeRuntime`] to `child`, its descendants, and overlays declared inside it.
pub fn provide_theme(runtime: ThemeRuntime, child: impl IntoElement) -> ProvideContext {
    provide_context(runtime, child)
}

/// Pushes a local [`ThemeScope`] onto `child`'s context stack, accumulating outer scopes.
pub fn provide_scope(scope: ThemeScope, child: impl IntoElement + 'static) -> impl IntoElement {
    component(move |cx| {
        let parent = cx.use_context::<ScopedThemeStack>();
        let stack = ScopedThemeStack::extended(parent, scope);
        provide_context(stack, child)
    })
}

/// Resolves the active [`ThemeRuntime`] from explicit override, scoped context, or a default local instance.
pub fn resolve_runtime(cx: &mut Context<'_>, explicit: Option<ThemeRuntime>) -> ThemeRuntime {
    explicit
        .or_else(|| cx.use_context::<ThemeRuntime>().copied())
        .unwrap_or_else(|| ThemeRuntime::default_in(cx))
}

/// Reads the accumulated ancestor [`ScopedThemeStack`] if any [`provide_scope`] wraps this subtree.
pub fn resolve_scope_stack(cx: &Context<'_>) -> Option<Rc<[ThemeScope]>> {
    cx.use_context::<ScopedThemeStack>()
        .map(|stack| stack.scopes.clone())
}
