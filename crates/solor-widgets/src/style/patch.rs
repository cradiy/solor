//! Layered style patches, state rules, typed sub-parts, and recipe cascade resolution.
use std::collections::{BTreeMap, BTreeSet, HashMap};

use solor::{Pixels, Rgba, style::BorderStyle};

use crate::{
    style::{
        BorderMotion, ComputedStyle, ControlSize, Declarations, IntoStyleShadows, Material,
        MaterialMode, RippleMode, ShadowOverride, State, StateSelector, StyleGradient,
        StyleProperty, StyleValue,
    },
    theme::{ResolveContext, StyleError},
};

/// Rule applying `style` whenever all flags in `when` are active.
#[derive(Clone, Debug, PartialEq)]
pub struct StateRule {
    /// Required interactive state combination.
    pub when: StateSelector,
    /// Declarations applied when `when` matches.
    pub style: StylePatch,
}

/// Composable symbolic style override supporting state rules and typed sub-part patches.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StylePatch {
    /// Base property declarations for this layer.
    pub properties: Declarations,
    /// Conditional overrides evaluated in declaration order when their selector matches.
    pub states: Vec<StateRule>,
    /// Independent sub-part overrides keyed by part name (cannot nest parts inside parts).
    pub parts: BTreeMap<String, StylePatch>,
}

/// Components implement this trait for their typed sub-part identifiers.
pub trait Part {
    /// Returns the stable part key used inside recipes and style validation.
    fn name(&self) -> &str;
}

/// Dynamic string-backed [`Part`] identifier used by standalone [`StylePatch`] values.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartName(pub String);

impl Part for PartName {
    fn name(&self) -> &str {
        &self.0
    }
}

macro_rules! property_methods {
    ($($method:ident => $field:ident: $ty:ty),* $(,)?) => {
        $(
            #[doc = concat!("Sets symbolic `", stringify!($field), "` on this style layer.")]
            fn $method(mut self, value: impl Into<StyleValue<$ty>>) -> Self {
                self.style_mut().properties.$field = StyleProperty::Set(value.into());
                self
            }
        )*
    };
}

/// Curated symbolic styling trait implemented by supported widgets and [`StylePatch`].
///
/// Unlike blanket `solor::Styled` exposure, widgets only expose customization options
/// that their layout and rendering model honors.
pub trait WidgetStyled: Sized {
    /// Sub-part selector type supported by this widget.
    type Part: Part;

    /// Borrows the underlying instance [`StylePatch`].
    fn style_mut(&mut self) -> &mut StylePatch;

    property_methods! {
        w => width: Pixels,
        h => height: Pixels,
        min_w => min_width: Pixels,
        min_h => min_height: Pixels,
        text_size => font_size: Pixels,
        pt => padding_top: Pixels,
        pr => padding_right: Pixels,
        pb => padding_bottom: Pixels,
        pl => padding_left: Pixels,
        gap => gap: Pixels,
        rounded => radius: Pixels,
        border => border_width: Pixels,
        text_color => foreground: Rgba,
        focus_ring_color => focus_ring_color: Rgba,
        focus_ring_width => focus_ring_width: Pixels,
        focus_ring_offset => focus_ring_offset: Pixels,
        state_layer_color => state_layer_color: Rgba,
        state_layer_opacity => state_layer_opacity: f32,
        opacity => opacity: f32,
        scale => scale: f32,
    }

    /// Sets the ink ripple feedback mode for this style layer.
    fn ripple(mut self, mode: RippleMode) -> Self {
        self.style_mut().properties.ripple = Some(mode);
        self
    }

    /// Clears any state layer color inherited from lower layers.
    fn clear_state_layer_color(mut self) -> Self {
        self.style_mut().properties.state_layer_color = StyleProperty::Clear;
        self
    }

    /// Sets a uniform padding on all four sides.
    fn p(self, value: impl Into<StyleValue<Pixels>>) -> Self {
        let value = value.into();
        self.pt(value.clone())
            .pr(value.clone())
            .pb(value.clone())
            .pl(value)
    }

    /// Sets horizontal (`left` and `right`) padding.
    fn px(self, value: impl Into<StyleValue<Pixels>>) -> Self {
        let value = value.into();
        self.pl(value.clone()).pr(value)
    }

    /// Sets vertical (`top` and `bottom`) padding.
    fn py(self, value: impl Into<StyleValue<Pixels>>) -> Self {
        let value = value.into();
        self.pt(value.clone()).pb(value)
    }

    /// Sets the font weight (`100..=900`).
    fn font_weight(mut self, weight: u16) -> Self {
        self.style_mut().properties.font_weight = Some(weight);
        self
    }

    /// Sets a solid or symbolic background color, clearing any inherited background gradient.
    fn bg(mut self, value: impl Into<StyleValue<Rgba>>) -> Self {
        let properties = &mut self.style_mut().properties;
        properties.background = StyleProperty::Set(value.into());
        properties.background_gradient = None;
        self
    }

    /// Sets a theme-aware multi-stop background gradient.
    fn bg_gradient(mut self, gradient: StyleGradient) -> Self {
        let properties = &mut self.style_mut().properties;
        properties.background = StyleProperty::Unset;
        properties.background_gradient = Some(gradient);
        self
    }

    /// Clears any background fill or gradient inherited from lower layers.
    fn clear_bg(mut self) -> Self {
        let properties = &mut self.style_mut().properties;
        properties.background = StyleProperty::Clear;
        properties.background_gradient = None;
        self
    }

    /// Clears any foreground color inherited from lower layers.
    fn clear_text_color(mut self) -> Self {
        self.style_mut().properties.foreground = StyleProperty::Clear;
        self
    }

    /// Sets a solid or symbolic border color, clearing any inherited border gradient.
    fn border_color(mut self, value: impl Into<StyleValue<Rgba>>) -> Self {
        let properties = &mut self.style_mut().properties;
        properties.border_color = StyleProperty::Set(value.into());
        properties.border_gradient = None;
        self
    }

    /// Sets a theme-aware multi-stop border gradient.
    fn border_gradient(mut self, gradient: StyleGradient) -> Self {
        let properties = &mut self.style_mut().properties;
        properties.border_color = StyleProperty::Unset;
        properties.border_gradient = Some(gradient);
        self
    }

    /// Clears any border color or gradient inherited from lower layers.
    fn clear_border_color(mut self) -> Self {
        let properties = &mut self.style_mut().properties;
        properties.border_color = StyleProperty::Clear;
        properties.border_gradient = None;
        self
    }

    /// Selects a border stroke pattern.
    fn border_style(mut self, style: BorderStyle) -> Self {
        self.style_mut().properties.border_style = Some(style);
        self
    }

    /// Selects a continuous solid border stroke.
    fn border_solid(self) -> Self {
        self.border_style(BorderStyle::Solid)
    }

    /// Selects a dashed border stroke.
    fn border_dashed(self) -> Self {
        self.border_style(BorderStyle::Dashed)
    }

    /// Selects a dotted border stroke.
    fn border_dotted(self) -> Self {
        self.border_style(BorderStyle::Dotted)
    }

    /// Configures animated border motion (such as [`BorderMotion::Flow`]).
    fn border_motion(mut self, motion: BorderMotion) -> Self {
        self.style_mut().properties.border_motion = Some(motion);
        self
    }

    /// Sets concrete or theme-aware symbolic box shadows for this layer.
    fn shadow(mut self, shadows: impl IntoStyleShadows) -> Self {
        self.style_mut().properties.shadows = shadows.into_shadow_override();
        self
    }

    /// Clears any box shadows inherited from lower layers.
    fn clear_shadow(mut self) -> Self {
        self.style_mut().properties.shadows = ShadowOverride::Clear;
        self
    }

    /// Sets or removes the surface [`Material`] on this layer.
    fn material(mut self, material: Material) -> Self {
        self.style_mut().properties.material = Some(material);
        self
    }

    /// Adds a conditional override applied when every state in `when` is active.
    fn state(
        mut self,
        when: impl Into<StateSelector>,
        build: impl FnOnce(StylePatch) -> StylePatch,
    ) -> Self {
        self.style_mut().states.push(StateRule {
            when: when.into(),
            style: build(StylePatch::default()),
        });
        self
    }

    /// Adds a [`State::Hovered`] conditional override.
    fn hover(self, build: impl FnOnce(StylePatch) -> StylePatch) -> Self {
        self.state(State::Hovered, build)
    }

    /// Adds a [`State::Pressed`] conditional override.
    fn pressed(self, build: impl FnOnce(StylePatch) -> StylePatch) -> Self {
        self.state(State::Pressed, build)
    }

    /// Adds a [`State::FocusVisible`] conditional override.
    fn focus_visible(self, build: impl FnOnce(StylePatch) -> StylePatch) -> Self {
        self.state(State::FocusVisible, build)
    }

    /// Adds a [`State::Disabled`] conditional override.
    fn disabled_style(self, build: impl FnOnce(StylePatch) -> StylePatch) -> Self {
        self.state(State::Disabled, build)
    }

    /// Adds a [`State::Selected`] conditional override.
    fn selected_style(self, build: impl FnOnce(StylePatch) -> StylePatch) -> Self {
        self.state(State::Selected, build)
    }

    /// Adds a [`State::Indeterminate`] conditional override.
    fn indeterminate_style(self, build: impl FnOnce(StylePatch) -> StylePatch) -> Self {
        self.state(State::Indeterminate, build)
    }

    /// Refines a named sub-part without leaking properties to the root box.
    fn part(mut self, part: Self::Part, build: impl FnOnce(StylePatch) -> StylePatch) -> Self {
        let target = self
            .style_mut()
            .parts
            .entry(part.name().to_owned())
            .or_default();
        *target = build(std::mem::take(target));
        self
    }
}

impl WidgetStyled for StylePatch {
    type Part = PartName;

    fn style_mut(&mut self) -> &mut StylePatch {
        self
    }
}

impl StylePatch {
    /// Returns `true` when this patch contains no property declarations, state rules, or part overrides.
    pub fn is_empty(&self) -> bool {
        self.properties.is_empty() && self.states.is_empty() && self.parts.is_empty()
    }

    /// Checks every branch — including currently inactive state rules and parts — against `context`.
    pub fn validate(&self, context: &ResolveContext<'_>, parts: &[&str]) -> Result<(), StyleError> {
        if self.is_empty() {
            return Ok(());
        }
        self.validate_inner(context, parts, 0)
    }

    fn validate_inner(
        &self,
        context: &ResolveContext<'_>,
        parts: &[&str],
        depth: usize,
    ) -> Result<(), StyleError> {
        if depth >= 64 {
            return Err(StyleError::new("style", "style nesting limit exceeded"));
        }
        if !self.properties.is_empty() {
            let mut computed = ComputedStyle::default();
            self.properties.apply(context, &mut computed)?;
            computed.validate()?;
        }
        for (index, rule) in self.states.iter().enumerate() {
            if rule.when.is_empty() {
                return Err(StyleError::new(
                    format!("states[{index}]"),
                    "state selector must not be empty",
                ));
            }
            rule.style
                .validate_inner(context, parts, depth + 1)
                .map_err(|e| StyleError::new(format!("states[{index}].{}", e.path), e.message))?;
        }
        for (name, style) in &self.parts {
            if !parts.contains(&name.as_str()) {
                return Err(StyleError::new(
                    format!("parts.{name}"),
                    "unknown component part",
                ));
            }
            style
                .validate_inner(context, &[], depth + 1)
                .map_err(|e| StyleError::new(format!("parts.{name}.{}", e.path), e.message))?;
        }
        Ok(())
    }

    fn apply(
        &self,
        context: &ResolveContext<'_>,
        states: &StateSelector,
        part: Option<&str>,
        target: &mut ComputedStyle,
        depth: usize,
    ) -> Result<(), StyleError> {
        if self.is_empty() {
            return Ok(());
        }
        if depth >= 64 {
            return Err(StyleError::new("style", "style nesting limit exceeded"));
        }
        if let Some(part) = part {
            if let Some(style) = self.parts.get(part) {
                style.apply(context, states, None, target, depth + 1)?;
            }
        } else if !self.properties.is_empty() {
            self.properties.apply(context, target)?;
        }
        for (index, rule) in self.states.iter().enumerate() {
            if rule.when.is_empty() {
                return Err(StyleError::new(
                    format!("states[{index}]"),
                    "state selector must not be empty",
                ));
            }
            if states.contains(&rule.when) {
                rule.style.apply(context, states, part, target, depth + 1)?;
            }
        }
        Ok(())
    }
}

/// Resolves ordered `layers` from lowest priority to highest in `context` and `states`.
pub fn resolve_style(
    layers: &[&StylePatch],
    context: &ResolveContext<'_>,
    states: &StateSelector,
    part: Option<&str>,
) -> Result<ComputedStyle, StyleError> {
    let mut computed = ComputedStyle::default();
    for layer in layers {
        layer.apply(context, states, part, &mut computed, 0)?;
    }
    computed.validate()?;
    Ok(computed)
}

/// Complete component styling blueprint: `base`, named `variants`, size presets, material adaptations, and `parts`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Recipe {
    /// Valid sub-part names supported by this component.
    pub parts: BTreeSet<String>,
    /// Lowest-priority default style patch shared by all variants.
    pub base: StylePatch,
    /// Named emphasis or behavioral variants (for example `"primary"`, `"dashed"`, `"text"`).
    pub variants: BTreeMap<String, StylePatch>,
    /// Material-specific adaptations keyed by [`MaterialMode`] (for example `Glass`).
    pub materials: HashMap<MaterialMode, StylePatch>,
    /// Geometry for each [`ControlSize`] preset, applied above the material adaptation.
    pub sizes: BTreeMap<ControlSize, StylePatch>,
}

impl Recipe {
    /// Returns the patch for `size`, or `None` when the preset keeps the base geometry.
    pub fn size(&self, size: Option<ControlSize>) -> Option<&StylePatch> {
        self.sizes.get(&size?)
    }

    /// Validates `base`, all `materials` and `sizes` patches, and all `variants` against `context`.
    pub fn validate(&self, context: &ResolveContext<'_>) -> Result<(), StyleError> {
        let parts: Vec<_> = self.parts.iter().map(String::as_str).collect();
        self.base.validate(context, &parts)?;
        for (mode, patch) in &self.materials {
            patch
                .validate(context, &parts)
                .map_err(|e| StyleError::new(format!("materials.{mode:?}"), e.to_string()))?;
        }
        for (size, patch) in &self.sizes {
            patch
                .validate(context, &parts)
                .map_err(|e| StyleError::new(format!("sizes.{size:?}"), e.to_string()))?;
        }
        for (name, variant) in &self.variants {
            variant
                .validate(context, &parts)
                .map_err(|e| StyleError::new(format!("variants.{name}"), e.to_string()))?;
        }
        Ok(())
    }

    /// Resolves `base` -> `variant` -> `material` -> `extra_layers` for root or `part` without heap allocations.
    pub fn resolve_layers(
        &self,
        variant: Option<&str>,
        material: MaterialMode,
        extra_layers: &[&StylePatch],
        context: &ResolveContext<'_>,
        states: &StateSelector,
        part: Option<&str>,
    ) -> Result<ComputedStyle, StyleError> {
        if let Some(name) = part
            && !self.parts.contains(name)
        {
            return Err(StyleError::new(
                format!("parts.{name}"),
                "unknown component part",
            ));
        }
        const STACK_LAYERS: usize = 8;
        let max_needed = 3 + extra_layers.len();
        let variant_patch =
            match variant {
                Some(name) => Some(self.variants.get(name).ok_or_else(|| {
                    StyleError::new(format!("variants.{name}"), "unknown variant")
                })?),
                None => None,
            };
        let material_patch = if material != MaterialMode::Plain {
            self.materials.get(&material)
        } else {
            None
        };

        if max_needed <= STACK_LAYERS {
            let mut stack: [&StylePatch; STACK_LAYERS] = [&self.base; STACK_LAYERS];
            let mut len = 0usize;
            if !self.base.is_empty() {
                stack[len] = &self.base;
                len += 1;
            }
            if let Some(patch) = variant_patch
                && !patch.is_empty()
            {
                stack[len] = patch;
                len += 1;
            }
            if let Some(patch) = material_patch
                && !patch.is_empty()
            {
                stack[len] = patch;
                len += 1;
            }
            for &layer in extra_layers {
                if !layer.is_empty() {
                    stack[len] = layer;
                    len += 1;
                }
            }
            resolve_style(&stack[..len], context, states, part)
        } else {
            let mut layers: Vec<&StylePatch> = Vec::with_capacity(max_needed);
            if !self.base.is_empty() {
                layers.push(&self.base);
            }
            if let Some(patch) = variant_patch
                && !patch.is_empty()
            {
                layers.push(patch);
            }
            if let Some(patch) = material_patch
                && !patch.is_empty()
            {
                layers.push(patch);
            }
            for &layer in extra_layers {
                if !layer.is_empty() {
                    layers.push(layer);
                }
            }
            resolve_style(&layers, context, states, part)
        }
    }

    /// Resolves `base` -> `variant` -> `material` -> `extra_layers` -> `instance` for root or `part`.
    #[allow(clippy::too_many_arguments)]
    pub fn resolve(
        &self,
        variant: Option<&str>,
        material: MaterialMode,
        extra_layers: &[&StylePatch],
        instance: &StylePatch,
        context: &ResolveContext<'_>,
        states: &StateSelector,
        part: Option<&str>,
    ) -> Result<ComputedStyle, StyleError> {
        const STACK_EXTRA: usize = 5;
        if extra_layers.len() < STACK_EXTRA {
            let mut combined = [instance; STACK_EXTRA];
            for (dst, src) in combined.iter_mut().zip(extra_layers.iter()) {
                *dst = *src;
            }
            combined[extra_layers.len()] = instance;
            self.resolve_layers(
                variant,
                material,
                &combined[..extra_layers.len() + 1],
                context,
                states,
                part,
            )
        } else {
            let mut combined = Vec::with_capacity(extra_layers.len() + 1);
            combined.extend_from_slice(extra_layers);
            combined.push(instance);
            self.resolve_layers(variant, material, &combined, context, states, part)
        }
    }
}
