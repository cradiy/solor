//! Symbolic theme definitions, scoped lookup context, and atomic theme store.
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

use solor::{Pixels, Rgba};

use crate::style::{MaterialMode, StyleType, StyleValue};

/// Validation or resolution failure in a theme, style patch, or component recipe.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StyleError {
    /// Dot-delimited path locating the invalid item or token.
    pub path: String,
    /// Human-readable description of the error.
    pub message: String,
}

impl StyleError {
    /// Constructs a style error anchored at `path`.
    pub(crate) fn new(path: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            message: message.into(),
        }
    }
}

impl fmt::Display for StyleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.path, self.message)
    }
}

impl std::error::Error for StyleError {}

/// Per-mode and fallback values for a typed theme token.
#[derive(Clone, Debug, PartialEq)]
pub struct ModeValues<T: StyleType> {
    /// Default value used when the active mode has no dedicated override.
    pub default: Option<StyleValue<T>>,
    /// Mode-specific overrides keyed by mode name (for example `"light"` or `"dark"`).
    pub modes: BTreeMap<String, StyleValue<T>>,
}

impl<T: StyleType> ModeValues<T> {
    /// Creates a token value with an empty default and no mode overrides.
    pub fn empty() -> Self {
        Self {
            default: None,
            modes: BTreeMap::new(),
        }
    }

    /// Creates a token value with a constant default across modes.
    pub fn constant(value: impl Into<StyleValue<T>>) -> Self {
        Self {
            default: Some(value.into()),
            modes: BTreeMap::new(),
        }
    }

    /// Registers or replaces a mode-specific expression.
    pub fn mode(mut self, name: impl Into<String>, value: impl Into<StyleValue<T>>) -> Self {
        self.modes.insert(name.into(), value.into());
        self
    }
}

/// Typed semantic token entry in a [`StyleSet`] or [`ThemeScope`].
#[derive(Clone, Debug, PartialEq)]
pub enum TokenDefinition {
    /// Color token resolved to [`Rgba`].
    Color(ModeValues<Rgba>),
    /// Length token resolved to [`Pixels`].
    Length(ModeValues<Pixels>),
    /// Unitless scalar token resolved to [`f32`].
    Number(ModeValues<f32>),
}

/// Named collection of semantic tokens with optional single-parent inheritance.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StyleSet {
    /// Optional parent style set inherited when a token is absent here.
    pub extends: Option<String>,
    /// Token definitions keyed by semantic name.
    pub tokens: BTreeMap<String, TokenDefinition>,
}

impl StyleSet {
    /// Creates an empty style set.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the parent style set from which tokens are inherited.
    pub fn extends(mut self, parent: impl Into<String>) -> Self {
        self.extends = Some(parent.into());
        self
    }

    /// Inserts or replaces a color token definition.
    pub fn color(mut self, name: impl Into<String>, values: ModeValues<Rgba>) -> Self {
        self.tokens
            .insert(name.into(), TokenDefinition::Color(values));
        self
    }

    /// Inserts or replaces a length token definition.
    pub fn length(mut self, name: impl Into<String>, values: ModeValues<Pixels>) -> Self {
        self.tokens
            .insert(name.into(), TokenDefinition::Length(values));
        self
    }

    /// Inserts or replaces a scalar number token definition.
    pub fn number(mut self, name: impl Into<String>, values: ModeValues<f32>) -> Self {
        self.tokens
            .insert(name.into(), TokenDefinition::Number(values));
        self
    }
}

/// Symbolic theme containing supported color modes, style sets, and default material preference.
///
/// Themes hold semantic tokens only; component recipes live independently in
/// [`crate::style::ComponentStyles`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Theme {
    /// Global material mode preference associated with this theme.
    pub material: MaterialMode,
    /// Valid color mode names (for example `"light"` and `"dark"`).
    pub modes: BTreeSet<String>,
    /// Named style sets keyed by identifier (default includes `"neutral"`).
    pub style_sets: BTreeMap<String, StyleSet>,
}

/// Local token overrides and optional style-set switch applied to a subtree or widget.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ThemeScope {
    /// Optional style set selected for descendants inside this scope.
    pub style_set: Option<String>,
    /// Token overrides resolved before inherited style-set tokens.
    pub tokens: BTreeMap<String, TokenDefinition>,
}

impl ThemeScope {
    /// Creates an empty local theme scope.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a scope that switches the active style set for its target.
    pub fn with_style_set(style_set: impl Into<String>) -> Self {
        Self {
            style_set: Some(style_set.into()),
            tokens: BTreeMap::new(),
        }
    }

    /// Switches the active style set within this scope.
    pub fn style_set(mut self, style_set: impl Into<String>) -> Self {
        self.style_set = Some(style_set.into());
        self
    }

    /// Inserts a constant color token override across all modes.
    pub fn color(mut self, name: impl Into<String>, value: impl Into<StyleValue<Rgba>>) -> Self {
        self.tokens.insert(
            name.into(),
            TokenDefinition::Color(ModeValues::constant(value)),
        );
        self
    }

    /// Inserts a mode-aware color token definition into this scope.
    pub fn color_modes(mut self, name: impl Into<String>, values: ModeValues<Rgba>) -> Self {
        self.tokens
            .insert(name.into(), TokenDefinition::Color(values));
        self
    }

    /// Inserts a constant length token override across all modes.
    pub fn length(mut self, name: impl Into<String>, value: impl Into<StyleValue<Pixels>>) -> Self {
        self.tokens.insert(
            name.into(),
            TokenDefinition::Length(ModeValues::constant(value)),
        );
        self
    }

    /// Inserts a mode-aware length token definition into this scope.
    pub fn length_modes(mut self, name: impl Into<String>, values: ModeValues<Pixels>) -> Self {
        self.tokens
            .insert(name.into(), TokenDefinition::Length(values));
        self
    }

    /// Inserts a constant scalar number token override across all modes.
    pub fn number(mut self, name: impl Into<String>, value: impl Into<StyleValue<f32>>) -> Self {
        self.tokens.insert(
            name.into(),
            TokenDefinition::Number(ModeValues::constant(value)),
        );
        self
    }

    /// Inserts a mode-aware scalar number token definition into this scope.
    pub fn number_modes(mut self, name: impl Into<String>, values: ModeValues<f32>) -> Self {
        self.tokens
            .insert(name.into(), TokenDefinition::Number(values));
        self
    }
}

impl Theme {
    /// Exhaustively validates all modes, style-set inheritance chains, token types, and aliases.
    pub fn validate(&self) -> Result<(), StyleError> {
        if self.modes.is_empty() {
            return Err(StyleError::new("modes", "at least one mode is required"));
        }
        if self.modes.iter().any(|name| name.is_empty()) {
            return Err(StyleError::new("modes", "mode names must not be empty"));
        }
        for (name, set) in &self.style_sets {
            if name.is_empty() {
                return Err(StyleError::new(
                    "style_sets",
                    "style set names must not be empty",
                ));
            }
            let mut visited = BTreeSet::new();
            let mut current = Some(name.as_str());
            let mut inherited_tokens = BTreeSet::new();
            while let Some(parent) = current {
                if !visited.insert(parent) {
                    return Err(StyleError::new(name, "style inheritance cycle"));
                }
                let style = self
                    .style_sets
                    .get(parent)
                    .ok_or_else(|| StyleError::new(parent, "unknown style set"))?;
                inherited_tokens.extend(style.tokens.keys());
                current = style.extends.as_deref();
            }
            for (token, definition) in &set.tokens {
                if token.is_empty() {
                    return Err(StyleError::new(name, "token names must not be empty"));
                }
                let modes: Vec<_> = match definition {
                    TokenDefinition::Color(v) => v.modes.keys().collect(),
                    TokenDefinition::Length(v) => v.modes.keys().collect(),
                    TokenDefinition::Number(v) => v.modes.keys().collect(),
                };
                for mode in modes {
                    if !self.modes.contains(mode) {
                        return Err(StyleError::new(
                            format!("{name}.{token}.{mode}"),
                            "unknown mode",
                        ));
                    }
                }
            }
            for mode in &self.modes {
                let context = ResolveContext::new(self, mode, name)?;
                for (token, definition) in &set.tokens {
                    let validate = match definition {
                        TokenDefinition::Color(values) => values
                            .default
                            .as_ref()
                            .map(|value| context.resolve(value).map(|_| ())),
                        TokenDefinition::Length(values) => values
                            .default
                            .as_ref()
                            .map(|value| context.resolve(value).map(|_| ())),
                        TokenDefinition::Number(values) => values
                            .default
                            .as_ref()
                            .map(|value| context.resolve(value).map(|_| ())),
                    };
                    if let Some(result) = validate {
                        result.map_err(|error| {
                            StyleError::new(format!("{name}.{token}.default"), error.to_string())
                        })?;
                    }
                }

                for token in &inherited_tokens {
                    let definition = context.first_definition(name, token)?;
                    match definition {
                        TokenDefinition::Color(_) => {
                            context.resolve(&StyleValue::<Rgba>::from(
                                crate::style::Token::new(*token),
                            ))?;
                        }
                        TokenDefinition::Length(_) => {
                            context.resolve(&StyleValue::<Pixels>::from(
                                crate::style::Token::new(*token),
                            ))?;
                        }
                        TokenDefinition::Number(_) => {
                            context.resolve(&StyleValue::<f32>::from(crate::style::Token::new(
                                *token,
                            )))?;
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

/// Bound resolution context pairing a theme, active mode, active style set, and local scopes.
#[derive(Clone)]
pub struct ResolveContext<'a> {
    theme: &'a Theme,
    mode: &'a str,
    style_set: &'a str,
    scopes: Vec<&'a ThemeScope>,
}

impl<'a> ResolveContext<'a> {
    /// Creates a resolution context after verifying that `mode` and `style_set` exist in `theme`.
    pub fn new(theme: &'a Theme, mode: &'a str, style_set: &'a str) -> Result<Self, StyleError> {
        if !theme.modes.contains(mode) {
            return Err(StyleError::new(mode, "unknown mode"));
        }
        if !theme.style_sets.contains_key(style_set) {
            return Err(StyleError::new(style_set, "unknown style set"));
        }
        Ok(Self {
            theme,
            mode,
            style_set,
            scopes: Vec::new(),
        })
    }

    /// Returns the underlying [`Theme`].
    pub fn theme(&self) -> &'a Theme {
        self.theme
    }

    /// Returns the active color mode name.
    pub fn mode(&self) -> &'a str {
        self.mode
    }

    /// Returns the active style set name after applying any local scope switches.
    pub fn style_set(&self) -> &'a str {
        self.style_set
    }

    /// Returns `true` when the active mode is `"dark"`.
    pub fn is_dark(&self) -> bool {
        self.mode == "dark"
    }

    /// Pushes an inner [`ThemeScope`] onto this context, optionally switching the active style set.
    pub fn scoped(mut self, scope: &'a ThemeScope) -> Result<Self, StyleError> {
        if let Some(name) = scope.style_set.as_deref() {
            if !self.theme.style_sets.contains_key(name) {
                return Err(StyleError::new(name, "unknown style set"));
            }
            self.style_set = name;
        }
        for (token, definition) in &scope.tokens {
            let unknown_mode = match definition {
                TokenDefinition::Color(v) => {
                    v.modes.keys().find(|m| !self.theme.modes.contains(*m))
                }
                TokenDefinition::Length(v) => {
                    v.modes.keys().find(|m| !self.theme.modes.contains(*m))
                }
                TokenDefinition::Number(v) => {
                    v.modes.keys().find(|m| !self.theme.modes.contains(*m))
                }
            };
            if let Some(mode) = unknown_mode {
                return Err(StyleError::new(
                    format!("scope.{token}.{mode}"),
                    "unknown mode",
                ));
            }
        }
        self.scopes.push(scope);
        Ok(self)
    }

    fn first_definition(&self, style: &str, token: &str) -> Result<&TokenDefinition, StyleError> {
        let mut current = Some(style);
        let mut visited = BTreeSet::new();
        while let Some(name) = current {
            if !visited.insert(name) {
                return Err(StyleError::new(name, "style inheritance cycle"));
            }
            let set = self
                .theme
                .style_sets
                .get(name)
                .ok_or_else(|| StyleError::new(name, "unknown style set"))?;
            if let Some(definition) = set.tokens.get(token) {
                return Ok(definition);
            }
            current = set.extends.as_deref();
        }
        Err(StyleError::new(format!("{style}.{token}"), "unknown token"))
    }

    fn find_token_expression<'b, T: StyleType>(
        &'b self,
        style: &'b str,
        token: &'b str,
        qualified: bool,
        frame: &ResolveFrame<'b>,
    ) -> Result<&'b StyleValue<T>, StyleError> {
        let mut found_any = false;

        if !qualified {
            for scope in self.scopes.iter().rev() {
                if let Some(definition) = scope.tokens.get(token) {
                    found_any = true;
                    let values = T::definition(definition).ok_or_else(|| {
                        StyleError::new(format_frame_key(frame), "token type mismatch")
                    })?;
                    if let Some(expr) = values.modes.get(self.mode).or(values.default.as_ref()) {
                        return Ok(expr);
                    }
                }
            }
        }

        const STACK_VISITED: usize = 16;
        let mut visited_arr: [&str; STACK_VISITED] = [""; STACK_VISITED];
        let mut visited_len = 0usize;
        let mut overflow_visited: Option<BTreeSet<&str>> = None;

        let mut current = Some(style);
        while let Some(name) = current {
            let is_new = if let Some(set) = overflow_visited.as_mut() {
                set.insert(name)
            } else if visited_arr[..visited_len].contains(&name) {
                false
            } else if visited_len < STACK_VISITED {
                visited_arr[visited_len] = name;
                visited_len += 1;
                true
            } else {
                let mut set: BTreeSet<&str> = visited_arr.into_iter().collect();
                let inserted = set.insert(name);
                overflow_visited = Some(set);
                inserted
            };
            if !is_new {
                return Err(StyleError::new(name, "style inheritance cycle"));
            }

            let set = self
                .theme
                .style_sets
                .get(name)
                .ok_or_else(|| StyleError::new(name, "unknown style set"))?;
            if let Some(definition) = set.tokens.get(token) {
                found_any = true;
                let values = T::definition(definition).ok_or_else(|| {
                    StyleError::new(format_frame_key(frame), "token type mismatch")
                })?;
                if let Some(expr) = values.modes.get(self.mode).or(values.default.as_ref()) {
                    return Ok(expr);
                }
            }
            current = set.extends.as_deref();
        }

        if found_any {
            Err(StyleError::new(
                format_frame_key(frame),
                "no value for mode and no default",
            ))
        } else {
            Err(StyleError::new(format!("{style}.{token}"), "unknown token"))
        }
    }

    /// Resolves a symbolic [`StyleValue`] to a validated concrete value.
    pub fn resolve<T: StyleType>(&self, value: &StyleValue<T>) -> Result<T, StyleError> {
        let mut frames = [const { None }; MAX_RESOLVE_DEPTH];
        self.resolve_inner(value, self.style_set, false, &mut frames, 0)
    }

    fn resolve_inner<'b, T: StyleType>(
        &'b self,
        value: &'b StyleValue<T>,
        style: &'b str,
        qualified: bool,
        frames: &mut [Option<ResolveFrame<'b>>; MAX_RESOLVE_DEPTH],
        depth: usize,
    ) -> Result<T, StyleError> {
        if depth >= MAX_RESOLVE_DEPTH {
            return Err(StyleError::new(
                format_trace(&frames[..depth]),
                "style expression exceeds nesting limit",
            ));
        }
        let result = match value {
            StyleValue::Literal { value } => value.clone(),
            StyleValue::Mix { from, to, weight } => {
                if !weight.is_finite() || !(0.0..=1.0).contains(weight) {
                    return Err(StyleError::new(
                        format_trace(&frames[..depth]),
                        "mix weight must be in 0..=1",
                    ));
                }
                self.resolve_inner(from, style, qualified, frames, depth + 1)?
                    .mix(
                        self.resolve_inner(to, style, qualified, frames, depth + 1)?,
                        *weight,
                    )
            }
            StyleValue::Derived { source, transform } => self
                .resolve_inner(source, style, qualified, frames, depth + 1)?
                .transform(transform)
                .ok_or_else(|| {
                    StyleError::new(format_trace(&frames[..depth]), "invalid transformation")
                })?,
            StyleValue::Token { token } => {
                let selected = token.style_set.as_deref().unwrap_or(style);
                let qualified = qualified || token.style_set.is_some();
                let frame = ResolveFrame {
                    style: selected,
                    token: &token.name,
                    mode: self.mode,
                    qualified,
                };
                if frames[..depth].iter().flatten().any(|f| {
                    f.style == frame.style
                        && f.token == frame.token
                        && f.qualified == frame.qualified
                }) {
                    return Err(StyleError::new(
                        format_frame_key(&frame),
                        "token reference cycle",
                    ));
                }
                let expression =
                    self.find_token_expression::<T>(selected, &token.name, qualified, &frame)?;
                frames[depth] = Some(frame);
                let resolved = self
                    .resolve_inner(expression, selected, qualified, frames, depth + 1)
                    .map_err(|e| StyleError::new(format_frame_key(&frame), e.to_string()));
                frames[depth] = None;
                resolved?
            }
        };
        if !result.validate() {
            return Err(StyleError::new(
                format_trace(&frames[..depth]),
                "invalid style value",
            ));
        }
        Ok(result)
    }
}

const MAX_RESOLVE_DEPTH: usize = 64;

#[derive(Clone, Copy)]
struct ResolveFrame<'a> {
    style: &'a str,
    token: &'a str,
    mode: &'a str,
    qualified: bool,
}

#[cold]
fn format_frame_key(frame: &ResolveFrame<'_>) -> String {
    format!(
        "{}.{}.{}@{}",
        frame.style,
        frame.token,
        frame.mode,
        if frame.qualified { "theme" } else { "scope" }
    )
}

#[cold]
fn format_trace(frames: &[Option<ResolveFrame<'_>>]) -> String {
    let mut out = String::new();
    for frame in frames.iter().flatten() {
        if !out.is_empty() {
            out.push_str(" -> ");
        }
        out.push_str(&format_frame_key(frame));
    }
    out
}

/// Validated theme state with atomic replacement and monotonic revision tracking.
#[derive(Clone, Debug, PartialEq)]
pub struct ThemeStore {
    theme: Theme,
    mode: String,
    revision: u64,
}

impl ThemeStore {
    /// Creates a store after validating `theme` and confirming `mode` is defined.
    pub fn new(theme: Theme, mode: impl Into<String>) -> Result<Self, StyleError> {
        theme.validate()?;
        let mode = mode.into();
        if !theme.modes.contains(&mode) {
            return Err(StyleError::new(mode, "unknown mode"));
        }
        Ok(Self {
            theme,
            mode,
            revision: 0,
        })
    }

    /// Returns the active validated [`Theme`].
    pub fn theme(&self) -> &Theme {
        &self.theme
    }

    /// Returns the active color mode name.
    pub fn mode(&self) -> &str {
        &self.mode
    }

    /// Returns the monotonic revision incremented whenever store state changes.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Updates the theme's material preference, returning `true` if it changed.
    pub fn set_material_mode(&mut self, material: MaterialMode) -> bool {
        if self.theme.material == material {
            return false;
        }
        self.theme.material = material;
        self.revision = self.revision.wrapping_add(1);
        true
    }

    /// Switches to another declared mode, returning `Ok(true)` if the active mode changed.
    pub fn set_mode(&mut self, mode: impl Into<String>) -> Result<bool, StyleError> {
        let mode = mode.into();
        if !self.theme.modes.contains(&mode) {
            return Err(StyleError::new(mode, "unknown mode"));
        }
        if mode == self.mode {
            return Ok(false);
        }
        self.mode = mode;
        self.revision = self.revision.wrapping_add(1);
        Ok(true)
    }

    /// Atomically replaces the active theme after full validation and active-mode verification.
    pub fn replace(&mut self, theme: Theme) -> Result<(), StyleError> {
        theme.validate()?;
        if !theme.modes.contains(&self.mode) {
            return Err(StyleError::new(&self.mode, "replacement omits active mode"));
        }
        self.theme = theme;
        self.revision = self.revision.wrapping_add(1);
        Ok(())
    }
}

/// Complete validated application appearance selection.
#[derive(Clone, Debug, PartialEq)]
pub struct ThemeConfig {
    /// Theme definition (modes, style sets, and material mode).
    pub theme: Theme,
    /// Initial active color mode.
    pub mode: String,
    /// Initial active style set.
    pub style_set: String,
}

impl ThemeConfig {
    /// Constructs and validates a complete theme configuration.
    pub fn new(
        theme: Theme,
        mode: impl Into<String>,
        style_set: impl Into<String>,
    ) -> Result<Self, StyleError> {
        let config = Self {
            theme,
            mode: mode.into(),
            style_set: style_set.into(),
        };
        config.validate()?;
        Ok(config)
    }

    /// Validates the embedded theme as well as `mode` and `style_set`.
    pub fn validate(&self) -> Result<(), StyleError> {
        self.theme.validate()?;
        ResolveContext::new(&self.theme, &self.mode, &self.style_set)?;
        Ok(())
    }
}
