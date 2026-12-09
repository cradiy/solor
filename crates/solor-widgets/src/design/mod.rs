//! Design packs: complete visual languages selected independently of color mode and material.
pub mod material3;

use crate::{
    style::{ComponentStyles, default_styles},
    theme::{ResolveContext, StyleError, Theme, default_theme},
};

/// Complete visual language: semantic tokens, component recipes, and their size presets.
///
/// A design pack decides geometry, typography, state treatment, and component variants.
/// Color modes and style sets select values inside its theme. Surface materials such as
/// glass remain a separate choice on [`crate::ThemeRuntime`].
#[derive(Clone, Debug, PartialEq)]
pub struct DesignPack {
    /// Stable identifier of the visual language (for example `"neutral"`).
    pub name: String,
    /// Semantic tokens referenced by `styles`.
    pub theme: Theme,
    /// Component recipes, including variants, size presets, and material adaptations.
    pub styles: ComponentStyles,
    /// Style set selected when the pack is applied.
    pub style_set: String,
}

impl DesignPack {
    /// Neutral, conventional pack built from [`default_theme`] and [`default_styles`].
    pub fn neutral() -> Self {
        Self {
            name: "neutral".into(),
            theme: default_theme(),
            styles: default_styles(),
            style_set: "neutral".into(),
        }
    }

    /// Validates the theme, the default style set, and every recipe against the theme.
    pub fn validate(&self) -> Result<(), StyleError> {
        if self.name.is_empty() {
            return Err(StyleError::new(
                "name",
                "design pack names must not be empty",
            ));
        }
        self.theme.validate()?;
        for mode in &self.theme.modes {
            ResolveContext::new(&self.theme, mode, &self.style_set)?;
        }
        self.styles.validate(&self.theme)
    }
}
