//! Reactive theme runtime and scoped providers.
use std::{cell::OnceCell, rc::Rc};

use anyhow::Result;
use solor::{
    Context, IntoElement, Pixels, ProvideContext, Rgba, Signal, component, platform::WindowInsets,
    provide_context, px,
};

use crate::{
    design::DesignPack,
    style::{ComponentStyles, StyleValue, Token},
    theme::{ResolveContext, StyleError, ThemeConfig, ThemeScope, ThemeStore},
};

thread_local! {
    static DEFAULT_NEUTRAL: OnceCell<(Rc<ThemeStore>, Rc<ComponentStyles>)> = const { OnceCell::new() };
}

fn default_neutral_parts() -> (Rc<ThemeStore>, Rc<ComponentStyles>) {
    DEFAULT_NEUTRAL.with(|cell| {
        let (store, styles) = cell.get_or_init(|| {
            let pack = DesignPack::neutral();
            pack.validate()
                .expect("built-in neutral design pack must validate");
            let store = ThemeStore::new(pack.theme, "light")
                .expect("built-in neutral light mode must validate");
            (Rc::new(store), Rc::new(pack.styles))
        });
        (Rc::clone(store), Rc::clone(styles))
    })
}

/// Snapshot of validated theme, component recipes, motion, and touch settings.
#[derive(Clone, Debug)]
pub struct ThemeRuntimeState {
    /// Validated theme and mode store.
    pub store: Rc<ThemeStore>,
    /// Validated component recipe registry.
    pub styles: Rc<ComponentStyles>,
    /// Application default style set name.
    pub style_set: String,
    /// Monotonic revision incremented on theme/style/mode/set updates.
    pub revision: u64,
    /// Whether motion and transitions should be reduced.
    pub reduced_motion: bool,
    /// Minimum touch target extent applied when hit-testing touch pointers.
    pub touch_min_target: Pixels,
}

impl ThemeRuntimeState {
    /// Builds a scoped [`ResolveContext`] layering `ancestor_scopes` and `instance_scopes`.
    pub fn resolve_context<'a>(
        &'a self,
        ancestor_scopes: &'a [ThemeScope],
        instance_scopes: &'a [ThemeScope],
    ) -> Result<ResolveContext<'a>, StyleError> {
        let mut context =
            ResolveContext::new(self.store.theme(), self.store.mode(), &self.style_set)?;
        for scope in ancestor_scopes {
            context = context.scoped(scope)?;
        }
        for scope in instance_scopes {
            context = context.scoped(scope)?;
        }
        Ok(context)
    }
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
}

impl ThemeRuntime {
    /// Creates a theme runtime using `store`, `style_set`, and shared [`crate::style::default_styles()`].
    pub fn new(
        cx: &mut Context<'_>,
        store: ThemeStore,
        style_set: impl Into<String>,
    ) -> Result<Self, StyleError> {
        let (_, styles) = default_neutral_parts();
        Self::with_shared_styles(cx, store, style_set, styles)
    }

    /// Creates a theme runtime with custom validated [`ComponentStyles`].
    pub fn with_styles(
        cx: &mut Context<'_>,
        store: ThemeStore,
        style_set: impl Into<String>,
        styles: ComponentStyles,
    ) -> Result<Self, StyleError> {
        Self::with_shared_styles(cx, store, style_set, Rc::new(styles))
    }

    fn with_shared_styles(
        cx: &mut Context<'_>,
        store: ThemeStore,
        style_set: impl Into<String>,
        styles: Rc<ComponentStyles>,
    ) -> Result<Self, StyleError> {
        let style_set = style_set.into();
        ResolveContext::new(store.theme(), store.mode(), &style_set)?;
        styles.validate(store.theme())?;
        let state = cx.signal(ThemeRuntimeState {
            store: Rc::new(store),
            styles,
            style_set,
            revision: 0,
            reduced_motion: false,
            touch_min_target: px(44.0),
        });
        Ok(Self { state })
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

    /// Creates a runtime initialized with shared [`DesignPack::neutral`] tables in `"light"` mode.
    pub fn default_in(cx: &mut Context<'_>) -> Self {
        let (store, styles) = default_neutral_parts();
        let state = cx.signal(ThemeRuntimeState {
            store,
            styles,
            style_set: "neutral".into(),
            revision: 0,
            reduced_motion: false,
            touch_min_target: px(44.0),
        });
        Self { state }
    }

    /// Signal carrying validated theme, mode, style set, and component recipes.
    pub fn state_signal(self) -> Signal<ThemeRuntimeState> {
        self.state
    }

    /// Returns the active color mode name.
    pub fn mode(self, cx: &Context<'_>) -> Result<String> {
        Ok(cx.read(self.state)?.store.mode().to_owned())
    }

    /// Returns the active application default style set name.
    pub fn style_set(self, cx: &Context<'_>) -> Result<String> {
        Ok(cx.read(self.state)?.style_set.clone())
    }

    /// Returns the current theme/style revision number.
    pub fn revision(self, cx: &Context<'_>) -> Result<u64> {
        Ok(cx.read(self.state)?.revision)
    }

    /// Returns the complete current [`ThemeConfig`] snapshot.
    pub fn configuration(self, cx: &Context<'_>) -> Result<ThemeConfig> {
        let state = cx.read(self.state)?;
        Ok(ThemeConfig {
            theme: state.store.theme().clone(),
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
        let mut store = (*current.store).clone();
        if !store.set_mode(mode)? {
            return Ok(());
        }
        let next = ThemeRuntimeState {
            store: Rc::new(store),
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
            styles: Rc::new(styles),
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
    /// The active color mode is kept and must exist in the pack's theme.
    pub fn apply_design(self, cx: &mut Context<'_>, pack: DesignPack) -> Result<(), StyleError> {
        pack.validate()?;
        let current = cx
            .read(self.state)
            .map_err(|err| StyleError::new("runtime", err.to_string()))?
            .clone();
        let store = ThemeStore::new(pack.theme, current.store.mode())?;
        let next = ThemeRuntimeState {
            store: Rc::new(store),
            styles: Rc::new(pack.styles),
            style_set: pack.style_set,
            revision: current.revision.wrapping_add(1),
            ..current
        };
        cx.set(self.state, next)
            .map_err(|err| StyleError::new("runtime", err.to_string()))
    }

    /// Atomically applies a complete [`ThemeConfig`].
    pub fn apply_config(self, cx: &mut Context<'_>, config: ThemeConfig) -> Result<(), StyleError> {
        let current = cx
            .read(self.state)
            .map_err(|err| StyleError::new("runtime", err.to_string()))?
            .clone();

        let store = ThemeStore::new(config.theme, config.mode)?;
        ResolveContext::new(store.theme(), store.mode(), &config.style_set)?;
        current.styles.validate(store.theme())?;

        let theme_changed = current.store.theme().modes != store.theme().modes
            || current.store.theme().style_sets != store.theme().style_sets
            || current.store.mode() != store.mode()
            || current.style_set != config.style_set;

        if theme_changed {
            let next = ThemeRuntimeState {
                store: Rc::new(store),
                styles: current.styles,
                style_set: config.style_set,
                revision: current.revision.wrapping_add(1),
                reduced_motion: current.reduced_motion,
                touch_min_target: current.touch_min_target,
            };
            cx.set(self.state, next)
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

#[derive(Clone, Copy, Debug)]
struct WindowInsetsContext(Signal<WindowInsets>);

/// Provides reactive [`WindowInsets`] (safe areas and IME keyboard occlusion) to descendant
/// widgets and overlays such as [`crate::BottomSheet`].
pub fn provide_window_insets(
    insets: Signal<WindowInsets>,
    child: impl IntoElement,
) -> ProvideContext {
    provide_context(WindowInsetsContext(insets), child)
}

/// Resolves reactive [`WindowInsets`] from an explicit override, scoped context, or a default zero signal.
pub fn resolve_window_insets(
    cx: &mut Context<'_>,
    explicit: Option<Signal<WindowInsets>>,
) -> Signal<WindowInsets> {
    explicit
        .or_else(|| cx.use_context::<WindowInsetsContext>().map(|ctx| ctx.0))
        .unwrap_or_else(|| cx.signal(WindowInsets::default()))
}
