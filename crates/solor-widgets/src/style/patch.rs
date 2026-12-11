//! Layered style patches, state rules, typed sub-parts, and recipe cascade resolution.
use std::collections::{BTreeMap, BTreeSet};

use solor::{Pixels, Rgba, SharedString, style::BorderStyle};

use crate::{
    style::{
        BorderMotion, ComputedStyle, ControlSize, Declarations, FieldChrome, IntoStyleShadows,
        LabelPlacement, RippleMode, ShadowOverride, State, StateSelector, StyleGradient,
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

#[derive(Clone, Debug, Default)]
struct StylePatchExtras {
    states: Vec<StateRule>,
    parts: Vec<(SharedString, StylePatch)>,
}

impl StylePatchExtras {
    fn is_empty(&self) -> bool {
        self.states.is_empty() && self.parts.is_empty()
    }
}

impl PartialEq for StylePatchExtras {
    fn eq(&self, other: &Self) -> bool {
        self.states == other.states && self.parts == other.parts
    }
}

#[derive(Clone, Debug, Default)]
struct StylePatchInner {
    properties: Declarations,
    extras: Option<Box<StylePatchExtras>>,
}

impl StylePatchInner {
    fn is_empty(&self) -> bool {
        self.properties.is_empty()
            && self
                .extras
                .as_deref()
                .is_none_or(StylePatchExtras::is_empty)
    }

    fn states(&self) -> &[StateRule] {
        self.extras
            .as_deref()
            .map_or(&[], |extras| extras.states.as_slice())
    }

    fn parts(&self) -> &[(SharedString, StylePatch)] {
        self.extras
            .as_deref()
            .map_or(&[], |extras| extras.parts.as_slice())
    }

    fn part_patch(&self, name: &str) -> Option<&StylePatch> {
        let parts = self.parts();
        let idx = parts
            .binary_search_by(|(key, _)| key.as_str().cmp(name))
            .ok()?;
        Some(&parts[idx].1)
    }

    fn shrink_to_fit(&mut self) {
        self.properties.shrink_to_fit();
        if let Some(extras) = self.extras.as_deref_mut() {
            for rule in &mut extras.states {
                rule.style.shrink_to_fit();
            }
            extras.states.shrink_to_fit();
            extras.parts.retain_mut(|(_, patch)| {
                patch.shrink_to_fit();
                !patch.is_empty()
            });
            extras.parts.shrink_to_fit();
            if extras.is_empty() {
                self.extras = None;
            }
        }
    }
}

impl PartialEq for StylePatchInner {
    fn eq(&self, other: &Self) -> bool {
        self.properties == other.properties
            && self.states() == other.states()
            && self.parts() == other.parts()
    }
}

/// Composable symbolic style override supporting state rules and typed sub-part patches.
///
/// Empty patches are represented inline with zero heap allocation (`8 B`); non-empty
/// patches allocate their sparse declarations, state rules, and part table lazily.
#[derive(Clone, Debug, Default)]
pub struct StylePatch(Option<Box<StylePatchInner>>);

impl PartialEq for StylePatch {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (None, None) => true,
            (Some(a), Some(b)) => a == b,
            (Some(a), None) | (None, Some(a)) => a.is_empty(),
        }
    }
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
    ($($method:ident => $setter:ident: $ty:ty),* $(,)?) => {
        $(
            #[doc = concat!("Sets symbolic `", stringify!($method), "` on this style layer.")]
            fn $method(mut self, value: impl Into<StyleValue<$ty>>) -> Self {
                self.style_mut()
                    .properties_mut()
                    .$setter(StyleProperty::Set(value.into()));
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
        w => set_width: Pixels,
        h => set_height: Pixels,
        min_w => set_min_width: Pixels,
        min_h => set_min_height: Pixels,
        text_size => set_font_size: Pixels,
        pt => set_padding_top: Pixels,
        pr => set_padding_right: Pixels,
        pb => set_padding_bottom: Pixels,
        pl => set_padding_left: Pixels,
        gap => set_gap: Pixels,
        rounded => set_radius: Pixels,
        border => set_border_width: Pixels,
        text_color => set_foreground: Rgba,
        focus_ring_color => set_focus_ring_color: Rgba,
        focus_ring_width => set_focus_ring_width: Pixels,
        focus_ring_offset => set_focus_ring_offset: Pixels,
        state_layer_color => set_state_layer_color: Rgba,
        state_layer_opacity => set_state_layer_opacity: f32,
        opacity => set_opacity: f32,
        scale => set_scale: f32,
    }

    /// Sets the ink ripple feedback mode for this style layer.
    fn ripple(mut self, mode: RippleMode) -> Self {
        self.style_mut().properties_mut().set_ripple(Some(mode));
        self
    }

    /// Clears any state layer color inherited from lower layers.
    fn clear_state_layer_color(mut self) -> Self {
        self.style_mut()
            .properties_mut()
            .set_state_layer_color(StyleProperty::Clear);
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
        self.style_mut()
            .properties_mut()
            .set_font_weight(Some(weight));
        self
    }

    /// Sets a solid or symbolic background color, clearing any inherited background gradient.
    fn bg(mut self, value: impl Into<StyleValue<Rgba>>) -> Self {
        self.style_mut()
            .properties_mut()
            .set_background(StyleProperty::Set(value.into()));
        self
    }

    /// Sets a theme-aware multi-stop background gradient.
    fn bg_gradient(mut self, gradient: StyleGradient) -> Self {
        self.style_mut()
            .properties_mut()
            .set_background_gradient(Some(gradient));
        self
    }

    /// Clears any background fill or gradient inherited from lower layers.
    fn clear_bg(mut self) -> Self {
        self.style_mut()
            .properties_mut()
            .set_background(StyleProperty::Clear);
        self
    }

    /// Clears any foreground color inherited from lower layers.
    fn clear_text_color(mut self) -> Self {
        self.style_mut()
            .properties_mut()
            .set_foreground(StyleProperty::Clear);
        self
    }

    /// Sets a solid or symbolic border color, clearing any inherited border gradient.
    fn border_color(mut self, value: impl Into<StyleValue<Rgba>>) -> Self {
        self.style_mut()
            .properties_mut()
            .set_border_color(StyleProperty::Set(value.into()));
        self
    }

    /// Sets a theme-aware multi-stop border gradient.
    fn border_gradient(mut self, gradient: StyleGradient) -> Self {
        self.style_mut()
            .properties_mut()
            .set_border_gradient(Some(gradient));
        self
    }

    /// Clears any border color or gradient inherited from lower layers.
    fn clear_border_color(mut self) -> Self {
        self.style_mut()
            .properties_mut()
            .set_border_color(StyleProperty::Clear);
        self
    }

    /// Selects a border stroke pattern.
    fn border_style(mut self, style: BorderStyle) -> Self {
        self.style_mut()
            .properties_mut()
            .set_border_style(Some(style));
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
        self.style_mut()
            .properties_mut()
            .set_border_motion(Some(motion));
        self
    }

    /// Sets the structural [`FieldChrome`] (`Outlined` or `Filled`) for text input controls.
    fn field_chrome(mut self, chrome: FieldChrome) -> Self {
        self.style_mut()
            .properties_mut()
            .set_field_chrome(Some(chrome));
        self
    }

    /// Sets how a text field places its `.label(...)` caption (`Outside` above box or `Floating` inside).
    fn label_placement(mut self, placement: LabelPlacement) -> Self {
        self.style_mut()
            .properties_mut()
            .set_label_placement(Some(placement));
        self
    }

    /// Sets concrete or theme-aware symbolic box shadows for this layer.
    fn shadow(mut self, shadows: impl IntoStyleShadows) -> Self {
        self.style_mut()
            .properties_mut()
            .set_shadows(shadows.into_shadow_override());
        self
    }

    /// Clears any box shadows inherited from lower layers.
    fn clear_shadow(mut self) -> Self {
        self.style_mut()
            .properties_mut()
            .set_shadows(ShadowOverride::Clear);
        self
    }

    /// Adds a conditional override applied when every state in `when` is active.
    fn state(
        mut self,
        when: impl Into<StateSelector>,
        build: impl FnOnce(StylePatch) -> StylePatch,
    ) -> Self {
        self.style_mut().push_state_rule(StateRule {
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

    /// Adds a [`State::Invalid`] conditional override.
    fn invalid_style(self, build: impl FnOnce(StylePatch) -> StylePatch) -> Self {
        self.state(State::Invalid, build)
    }

    /// Refines a named sub-part without leaking properties to the root box.
    fn part(mut self, part: Self::Part, build: impl FnOnce(StylePatch) -> StylePatch) -> Self {
        self.style_mut().edit_part(part.name(), build);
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
    /// Empty style patch constant with zero heap allocations.
    pub const EMPTY: Self = Self(None);

    fn inner_mut(&mut self) -> &mut StylePatchInner {
        self.0
            .get_or_insert_with(|| Box::new(StylePatchInner::default()))
    }

    pub(crate) fn properties_mut(&mut self) -> &mut Declarations {
        &mut self.inner_mut().properties
    }

    fn push_state_rule(&mut self, rule: StateRule) {
        self.inner_mut()
            .extras
            .get_or_insert_with(|| Box::new(StylePatchExtras::default()))
            .states
            .push(rule);
    }

    fn edit_part(&mut self, name: &str, build: impl FnOnce(StylePatch) -> StylePatch) {
        let extras = self
            .inner_mut()
            .extras
            .get_or_insert_with(|| Box::new(StylePatchExtras::default()));
        match extras
            .parts
            .binary_search_by(|(key, _)| key.as_str().cmp(name))
        {
            Ok(idx) => {
                let current = std::mem::take(&mut extras.parts[idx].1);
                let next = build(current);
                if next.is_empty() {
                    extras.parts.remove(idx);
                } else {
                    extras.parts[idx].1 = next;
                }
            }
            Err(idx) => {
                let next = build(StylePatch::default());
                if !next.is_empty() {
                    extras.parts.insert(idx, (SharedString::from(name), next));
                }
            }
        }
        if extras.is_empty()
            && let Some(inner) = self.0.as_deref_mut()
        {
            inner.extras = None;
            if inner.is_empty() {
                self.0 = None;
            }
        }
    }

    /// Returns `true` when this patch contains no property declarations, state rules, or part overrides.
    pub fn is_empty(&self) -> bool {
        self.0.as_deref().is_none_or(StylePatchInner::is_empty)
    }

    /// Borrows the base property declarations on this layer, if any are set.
    pub fn properties(&self) -> Option<&Declarations> {
        let props = &self.0.as_deref()?.properties;
        (!props.is_empty()).then_some(props)
    }

    /// Returns conditional state rules declared on this layer.
    pub fn states(&self) -> &[StateRule] {
        self.0.as_deref().map_or(&[], StylePatchInner::states)
    }

    /// Looks up a sub-part override by name.
    pub fn part_patch(&self, name: &str) -> Option<&StylePatch> {
        self.0.as_deref()?.part_patch(name)
    }

    /// Returns sub-part overrides stored on this layer in sorted key order.
    pub fn parts(&self) -> &[(SharedString, StylePatch)] {
        self.0.as_deref().map_or(&[], StylePatchInner::parts)
    }

    /// Recursively releases spare allocation capacity across declarations, states, and parts.
    pub fn shrink_to_fit(&mut self) {
        if let Some(inner) = self.0.as_deref_mut() {
            inner.shrink_to_fit();
            if inner.is_empty() {
                self.0 = None;
            }
        }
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
        let Some(inner) = self.0.as_deref() else {
            return Ok(());
        };
        if depth >= 64 {
            return Err(StyleError::new("style", "style nesting limit exceeded"));
        }
        if !inner.properties.is_empty() {
            let mut computed = ComputedStyle::default();
            inner.properties.apply(context, &mut computed)?;
            computed.validate()?;
        }
        for (index, rule) in inner.states().iter().enumerate() {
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
        for (name, style) in inner.parts() {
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
        let Some(inner) = self.0.as_deref() else {
            return Ok(());
        };
        if inner.is_empty() {
            return Ok(());
        }
        if depth >= 64 {
            return Err(StyleError::new("style", "style nesting limit exceeded"));
        }
        if let Some(part) = part {
            if let Some(style) = inner.part_patch(part) {
                style.apply(context, states, None, target, depth + 1)?;
            }
        } else if !inner.properties.is_empty() {
            inner.properties.apply(context, target)?;
        }
        for (index, rule) in inner.states().iter().enumerate() {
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

/// Complete component styling blueprint: `base`, named `variants`, size presets, and `parts`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Recipe {
    /// Valid sub-part names supported by this component.
    pub parts: BTreeSet<String>,
    /// Lowest-priority default style patch shared by all variants.
    pub base: StylePatch,
    /// Named emphasis or behavioral variants (for example `"primary"`, `"dashed"`, `"text"`).
    pub variants: BTreeMap<String, StylePatch>,
    /// Geometry for each [`ControlSize`] preset, applied above the variant layer.
    pub sizes: BTreeMap<ControlSize, StylePatch>,
}

impl Recipe {
    /// Returns the patch for `size`, or `None` when the preset keeps the base geometry.
    pub fn size(&self, size: Option<ControlSize>) -> Option<&StylePatch> {
        self.sizes.get(&size?)
    }

    /// Recursively releases spare allocation capacity in `base`, `variants`, and `sizes`.
    pub fn shrink_to_fit(&mut self) {
        self.base.shrink_to_fit();
        for patch in self.variants.values_mut() {
            patch.shrink_to_fit();
        }
        for patch in self.sizes.values_mut() {
            patch.shrink_to_fit();
        }
    }

    /// Validates `base`, all `sizes` patches, and all `variants` against `context`.
    pub fn validate(&self, context: &ResolveContext<'_>) -> Result<(), StyleError> {
        let parts: Vec<_> = self.parts.iter().map(String::as_str).collect();
        self.base.validate(context, &parts)?;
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

    /// Resolves `base` -> `variant` -> `extra_layers` for root or `part` without heap allocations.
    pub fn resolve_layers(
        &self,
        variant: Option<&str>,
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
        let max_needed = 2 + extra_layers.len();
        let variant_patch =
            match variant {
                Some(name) => Some(self.variants.get(name).ok_or_else(|| {
                    StyleError::new(format!("variants.{name}"), "unknown variant")
                })?),
                None => None,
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
            for &layer in extra_layers {
                if !layer.is_empty() {
                    layers.push(layer);
                }
            }
            resolve_style(&layers, context, states, part)
        }
    }

    /// Resolves `base` -> `variant` -> `extra_layers` -> `instance` for root or `part`.
    pub fn resolve(
        &self,
        variant: Option<&str>,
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
                &combined[..extra_layers.len() + 1],
                context,
                states,
                part,
            )
        } else {
            let mut combined = Vec::with_capacity(extra_layers.len() + 1);
            combined.extend_from_slice(extra_layers);
            combined.push(instance);
            self.resolve_layers(variant, &combined, context, states, part)
        }
    }
}
