//! Component recipe registry independent of theme palettes.
use std::collections::BTreeMap;

use crate::{
    style::Recipe,
    theme::{ResolveContext, StyleError, Theme},
};

/// Registry of component styling recipes keyed by component name (for example `"button"`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ComponentStyles {
    /// Component recipes keyed by stable component identifier.
    pub recipes: BTreeMap<String, Recipe>,
}

impl ComponentStyles {
    /// Creates an empty component style registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts or replaces a component recipe under `name`.
    pub fn insert(&mut self, name: impl Into<String>, recipe: Recipe) {
        self.recipes.insert(name.into(), recipe);
    }

    /// Looks up a registered component recipe by `name`.
    pub fn recipe(&self, name: &str) -> Result<&Recipe, StyleError> {
        self.recipes
            .get(name)
            .ok_or_else(|| StyleError::new(name, "unknown component recipe"))
    }

    /// Mutably borrows an existing component recipe by `name`.
    pub fn recipe_mut(&mut self, name: &str) -> Result<&mut Recipe, StyleError> {
        self.recipes
            .get_mut(name)
            .ok_or_else(|| StyleError::new(name, "unknown component recipe"))
    }

    /// Validates every recipe across every mode and style set in `theme`.
    pub fn validate(&self, theme: &Theme) -> Result<(), StyleError> {
        for mode in &theme.modes {
            for style_set in theme.style_sets.keys() {
                let context = ResolveContext::new(theme, mode, style_set)?;
                for (name, recipe) in &self.recipes {
                    recipe
                        .validate(&context)
                        .map_err(|e| StyleError::new(format!("{name}.{}", e.path), e.message))?;
                }
            }
        }
        Ok(())
    }
}
