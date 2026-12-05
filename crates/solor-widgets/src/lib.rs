//! Themeable, highly customizable widgets for Solor.

pub mod components;
pub mod style;
pub mod theme;

pub use components::{Button, ButtonPart};
pub use style::{
    BorderMotion, ComponentStyles, Material, MaterialMode, Part, Recipe, State, StateSelector,
    StyleGradient, StylePatch, StyleValue, Token, WidgetStyled, default_styles,
};
pub use theme::{
    ControlSize, ModeValues, ResolveContext, StyleError, StyleSet, Theme, ThemeConfig,
    ThemeRuntime, ThemeScope, ThemeStore, TokenDefinition, default_theme, provide_scope,
    provide_theme,
};

/// Convenient imports for building themed and customizable widgets.
pub mod prelude {
    pub use crate::components::{Button, ButtonPart};
    pub use crate::style::{
        BorderMotion, Material, MaterialMode, Part, State, StyleGradient, StylePatch, StyleValue,
        Token, WidgetStyled, default_styles,
    };
    pub use crate::theme::{
        ControlSize, ModeValues, StyleError, StyleSet, Theme, ThemeConfig, ThemeRuntime,
        ThemeScope, ThemeStore, TokenDefinition, default_theme, provide_scope, provide_theme,
    };
}
