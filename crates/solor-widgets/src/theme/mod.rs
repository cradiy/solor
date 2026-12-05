//! Symbolic theme model, semantic defaults, scoped providers, and reactive theme runtime.

mod defaults;
mod model;
mod runtime;

pub use defaults::default_theme;
pub use model::{
    ModeValues, ResolveContext, StyleError, StyleSet, Theme, ThemeConfig, ThemeScope, ThemeStore,
    TokenDefinition,
};
pub use runtime::{
    ControlSize, MaterialPreference, ScopedThemeStack, ThemeRuntime, ThemeRuntimeState,
    provide_scope, provide_theme, resolve_runtime, resolve_scope_stack,
};
