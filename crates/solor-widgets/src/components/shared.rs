//! Shared style resolution helpers for form selection components.
use std::rc::Rc;

use solor::{
    Pixels, ReadContext, Rgba, SharedString, Signal,
    style::{BorderStyle, BoxShadow, Property},
};

use crate::{
    style::{MaterialMode, Resolved, State, StateSelector, StylePatch},
    theme::{
        MaterialPreference, ResolveContext, StyleError, ThemeRuntime, ThemeRuntimeState, ThemeScope,
    },
};

pub(crate) fn resolved_px(prop: &Resolved<Pixels>, default: f32) -> Pixels {
    match prop {
        Resolved::Value(v) => *v,
        Resolved::Clear => solor::px(0.0),
        Resolved::Unset => solor::px(default),
    }
}

pub(crate) fn resolved_color(prop: &Resolved<Rgba>, default: Rgba) -> Rgba {
    match prop {
        Resolved::Value(c) => *c,
        Resolved::Clear => Rgba::new(0, 0, 0, 0),
        Resolved::Unset => default,
    }
}

pub(crate) fn resolved_opacity(prop: &Resolved<f32>, default: f32) -> f32 {
    match prop {
        Resolved::Value(v) => *v,
        Resolved::Clear | Resolved::Unset => default,
    }
}

pub(crate) fn resolved_shadows(prop: &Resolved<Rc<[BoxShadow]>>) -> Rc<[BoxShadow]> {
    match prop {
        Resolved::Value(shadows) => shadows.clone(),
        Resolved::Clear | Resolved::Unset => Rc::from([]),
    }
}

pub(crate) fn resolve_material_mode(
    r: &ReadContext<'_>,
    runtime: ThemeRuntime,
    pref: MaterialPreference,
) -> anyhow::Result<MaterialMode> {
    Ok(match pref {
        MaterialPreference::Fixed(mode) => mode,
        MaterialPreference::Follow => *r.read(runtime.material_signal())?,
        MaterialPreference::Dynamic(sig) => match *r.read(sig)? {
            Some(mode) => mode,
            None => *r.read(runtime.material_signal())?,
        },
    })
}

pub(crate) fn build_resolve_context<'a>(
    state: &'a ThemeRuntimeState,
    ancestor_scopes: &'a [ThemeScope],
    instance_scopes: &'a [ThemeScope],
) -> Result<ResolveContext<'a>, StyleError> {
    let mut context =
        ResolveContext::new(state.store.theme(), state.store.mode(), &state.style_set)?;
    for scope in ancestor_scopes {
        context = context.scoped(scope)?;
    }
    for scope in instance_scopes {
        context = context.scoped(scope)?;
    }
    Ok(context)
}

pub(crate) fn build_state_selector(
    disabled: bool,
    hovered: bool,
    pressed: bool,
    focus_visible: bool,
    selected: bool,
    indeterminate: bool,
) -> StateSelector {
    let mut states = StateSelector::default();
    if disabled {
        states.0.insert(State::Disabled);
    } else {
        if hovered {
            states.0.insert(State::Hovered);
        }
        if pressed {
            states.0.insert(State::Pressed);
        }
        if focus_visible {
            states.0.insert(State::FocusVisible);
        }
    }
    if selected {
        states.0.insert(State::Selected);
    }
    if indeterminate {
        states.0.insert(State::Indeterminate);
    }
    states
}

pub(crate) fn validate_component_style(
    context: &ResolveContext<'_>,
    styles: &crate::style::ComponentStyles,
    recipe_name: &str,
    parts: &[&str],
    scopes: &[ThemeScope],
    style: &StylePatch,
    variant: Option<&str>,
) -> Result<(), StyleError> {
    let mut scoped = context.clone();
    for scope in scopes {
        scoped = scoped.scoped(scope)?;
    }
    style.validate(&scoped, parts)?;
    if let Some(variant) = variant {
        let recipe = styles.recipe(recipe_name)?;
        if !recipe.variants.contains_key(variant) {
            return Err(StyleError::new(
                format!("variants.{variant}"),
                "unknown variant",
            ));
        }
    }
    Ok(())
}

pub(crate) fn focus_ring(
    focus_visible: bool,
    disabled: bool,
    ring_color: &Resolved<Rgba>,
) -> (
    BorderStyle,
    solor::AbsoluteLength,
    solor::AbsoluteLength,
    Rgba,
) {
    let transparent = Rgba::new(0, 0, 0, 0);
    if focus_visible && !disabled {
        (
            BorderStyle::Solid,
            solor::px(2.0).into(),
            solor::px(2.0).into(),
            resolved_color(ring_color, Rgba::new(40, 102, 199, 255)),
        )
    } else {
        (
            BorderStyle::None,
            solor::px(0.0).into(),
            solor::px(0.0).into(),
            transparent,
        )
    }
}

pub(crate) fn read_dynamic_style(
    r: &ReadContext<'_>,
    dynamic_patch: Option<Signal<StylePatch>>,
) -> anyhow::Result<Option<StylePatch>> {
    Ok(match dynamic_patch {
        Some(sig) => Some(r.read(sig)?.clone()),
        None => None,
    })
}

pub(crate) fn circle_points(
    cx: f32,
    cy: f32,
    radius: f32,
    steps: usize,
) -> Vec<solor::layout::Origin> {
    (0..steps)
        .map(|i| {
            let angle = (i as f32 / steps as f32) * std::f32::consts::TAU;
            solor::layout::Origin {
                x: solor::px(cx + radius * angle.cos()),
                y: solor::px(cy + radius * angle.sin()),
            }
        })
        .collect()
}

#[derive(Clone)]
enum SelectionSource {
    Fixed(Option<SharedString>),
    Signal(Signal<Option<SharedString>>),
    Property(Property<Option<SharedString>>),
    ValueSignal(Signal<SharedString>),
    ValueProperty(Property<SharedString>),
}

/// Reactive optional string selection passed to [`super::Segmented::new`] and [`super::Tabs::new`].
#[derive(Clone)]
pub struct SelectionValue(SelectionSource);

impl SelectionValue {
    pub(crate) fn read(&self, r: &ReadContext<'_>) -> anyhow::Result<Option<SharedString>> {
        match &self.0 {
            SelectionSource::Fixed(value) => Ok(value.clone()),
            SelectionSource::Signal(sig) => Ok(r.read(*sig)?.clone()),
            SelectionSource::Property(prop) => Ok(r.read_prop(prop)?),
            SelectionSource::ValueSignal(sig) => Ok(Some(r.read(*sig)?.clone())),
            SelectionSource::ValueProperty(prop) => Ok(Some(r.read_prop(prop)?)),
        }
    }
}

/// Conversions into a reactive [`SelectionValue`].
pub trait IntoSelectionValue {
    /// Converts `self` into a reactive optional selection value.
    fn into_selection_value(self) -> SelectionValue;
}

impl IntoSelectionValue for SelectionValue {
    fn into_selection_value(self) -> SelectionValue {
        self
    }
}

impl IntoSelectionValue for Option<SharedString> {
    fn into_selection_value(self) -> SelectionValue {
        SelectionValue(SelectionSource::Fixed(self))
    }
}

impl IntoSelectionValue for Option<&'static str> {
    fn into_selection_value(self) -> SelectionValue {
        SelectionValue(SelectionSource::Fixed(self.map(SharedString::from)))
    }
}

impl IntoSelectionValue for Option<String> {
    fn into_selection_value(self) -> SelectionValue {
        SelectionValue(SelectionSource::Fixed(self.map(SharedString::from)))
    }
}

impl IntoSelectionValue for Signal<Option<SharedString>> {
    fn into_selection_value(self) -> SelectionValue {
        SelectionValue(SelectionSource::Signal(self))
    }
}

impl IntoSelectionValue for Property<Option<SharedString>> {
    fn into_selection_value(self) -> SelectionValue {
        SelectionValue(SelectionSource::Property(self))
    }
}

impl IntoSelectionValue for SharedString {
    fn into_selection_value(self) -> SelectionValue {
        SelectionValue(SelectionSource::Fixed(Some(self)))
    }
}

impl IntoSelectionValue for &str {
    fn into_selection_value(self) -> SelectionValue {
        SelectionValue(SelectionSource::Fixed(Some(SharedString::from(
            self.to_owned(),
        ))))
    }
}

impl IntoSelectionValue for String {
    fn into_selection_value(self) -> SelectionValue {
        SelectionValue(SelectionSource::Fixed(Some(SharedString::from(self))))
    }
}

impl IntoSelectionValue for Signal<SharedString> {
    fn into_selection_value(self) -> SelectionValue {
        SelectionValue(SelectionSource::ValueSignal(self))
    }
}

impl IntoSelectionValue for Property<SharedString> {
    fn into_selection_value(self) -> SelectionValue {
        SelectionValue(SelectionSource::ValueProperty(self))
    }
}
