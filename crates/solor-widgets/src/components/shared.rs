//! Shared style resolution and unified motion helpers for `solor-widgets` components.
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

use solor::{
    Context, Instant, OverlayPlacement, Pixels, ReadContext, Rgba, SharedString, Signal,
    keyboard::{Key, Shortcut},
    px,
    style::{BorderStyle, BoxShadow, Property, Transform},
};

use crate::{
    style::{Resolved, State, StateSelector, StylePatch},
    theme::{ResolveContext, StyleError, ThemeRuntimeState, ThemeScope},
};

#[allow(dead_code)]
pub(crate) fn resolved_px(prop: &Resolved<Pixels>, default: f32) -> Pixels {
    match prop {
        Resolved::Value(v) => *v,
        Resolved::Clear => solor::px(0.0),
        Resolved::Unset => solor::px(default),
    }
}

#[allow(dead_code)]
pub(crate) fn resolved_color(prop: &Resolved<Rgba>, default: Rgba) -> Rgba {
    match prop {
        Resolved::Value(c) => *c,
        Resolved::Clear => Rgba::new(0, 0, 0, 0),
        Resolved::Unset => default,
    }
}

#[allow(dead_code)]
pub(crate) fn resolved_opacity(prop: &Resolved<f32>, default: f32) -> f32 {
    match prop {
        Resolved::Value(v) => *v,
        Resolved::Clear | Resolved::Unset => default,
    }
}

#[allow(dead_code)]
pub(crate) fn resolved_background(
    style: &crate::style::ComputedStyle,
    default: Rgba,
) -> solor::Fill {
    if let Some(gradient) = &style.background_gradient {
        solor::Fill::Gradient(gradient.to_solor(0.0))
    } else {
        solor::Fill::Solid(resolved_color(&style.background, default))
    }
}

#[allow(dead_code)]
pub(crate) fn resolved_border_fill(
    style: &crate::style::ComputedStyle,
    default: Rgba,
) -> solor::Fill {
    if let Some(gradient) = &style.border_gradient {
        solor::Fill::Gradient(gradient.to_solor(0.0))
    } else {
        solor::Fill::Solid(resolved_color(&style.border_color, default))
    }
}

#[allow(dead_code)]
pub(crate) fn resolved_shadows(prop: &Resolved<Rc<[BoxShadow]>>) -> Rc<[BoxShadow]> {
    match prop {
        Resolved::Value(shadows) => shadows.clone(),
        Resolved::Clear | Resolved::Unset => Rc::from([]),
    }
}

#[allow(dead_code)]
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

#[allow(dead_code)]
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

#[allow(dead_code)]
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

#[allow(dead_code)]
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

#[allow(dead_code)]
pub(crate) fn read_dynamic_style<'a>(
    r: &'a ReadContext<'_>,
    dynamic_patch: Option<Signal<StylePatch>>,
) -> anyhow::Result<Option<&'a StylePatch>> {
    Ok(match dynamic_patch {
        Some(sig) => Some(r.read(sig)?),
        None => None,
    })
}

/// Stack-allocated overlay sequence of extra [`StylePatch`] references (size -> instance -> dynamic).
pub(crate) struct StyleLayers<'a> {
    buf: [Option<&'a StylePatch>; 4],
    len: usize,
}

#[allow(dead_code)]
impl<'a> StyleLayers<'a> {
    const EMPTY: &'a StylePatch = &StylePatch::EMPTY;

    pub(crate) fn from_parts(
        size: Option<&'a StylePatch>,
        instance: &'a StylePatch,
        dynamic: Option<&'a StylePatch>,
    ) -> Self {
        let mut layers = Self {
            buf: [None; 4],
            len: 0,
        };
        if let Some(size) = size {
            layers.push(size);
        }
        layers.push(instance);
        if let Some(dynamic) = dynamic {
            layers.push(dynamic);
        }
        layers
    }

    pub(crate) fn push(&mut self, patch: &'a StylePatch) {
        if !patch.is_empty() && self.len < self.buf.len() {
            self.buf[self.len] = Some(patch);
            self.len += 1;
        }
    }

    pub(crate) fn fill_slice<'b>(&self, out: &'b mut [&'a StylePatch; 4]) -> &'b [&'a StylePatch] {
        let mut count = 0usize;
        for slot in &self.buf[..self.len] {
            if let Some(patch) = *slot {
                out[count] = patch;
                count += 1;
            }
        }
        &out[..count]
    }

    #[allow(dead_code, clippy::too_many_arguments)]
    pub(crate) fn resolve(
        &self,
        recipe: &crate::style::Recipe,
        variant: Option<&str>,
        context: &ResolveContext<'_>,
        states: &StateSelector,
        part: Option<&str>,
    ) -> Result<crate::style::ComputedStyle, StyleError> {
        let mut buf = [Self::EMPTY; 4];
        recipe.resolve_layers(variant, self.fill_slice(&mut buf), context, states, part)
    }
}

#[allow(dead_code)]
type CachedValidation = (u64, Result<(), StyleError>);

/// Caches static [`StylePatch::validate`] outcomes per theme runtime `revision`.
///
/// Cloning shares the underlying cache cell across derived visual signals on the same widget instance.
#[allow(dead_code)]
#[derive(Clone, Default)]
pub(crate) struct PatchValidationCache {
    cached: Rc<RefCell<Option<CachedValidation>>>,
}

#[allow(dead_code)]
impl PatchValidationCache {
    pub(crate) fn validate(
        &self,
        revision: u64,
        patch: &StylePatch,
        context: &ResolveContext<'_>,
        parts: &[&str],
    ) -> Result<(), StyleError> {
        if patch.is_empty() {
            return Ok(());
        }
        if let Some((cached_rev, cached_res)) = self.cached.borrow().as_ref()
            && *cached_rev == revision
        {
            return cached_res.clone();
        }
        let res = patch.validate(context, parts);
        *self.cached.borrow_mut() = Some((revision, res.clone()));
        res
    }
}

/// Resolves a component recipe cleanly across `(size, instance, dynamic)` layers without cloning patches.
#[allow(dead_code, clippy::too_many_arguments)]
pub(crate) fn resolve_with_layers(
    recipe: &crate::style::Recipe,
    variant: Option<&str>,
    size_layer: Option<&StylePatch>,
    instance: &StylePatch,
    dynamic: Option<&StylePatch>,
    context: &ResolveContext<'_>,
    states: &StateSelector,
    part: Option<&str>,
) -> Result<crate::style::ComputedStyle, StyleError> {
    let layers = StyleLayers::from_parts(size_layer, instance, dynamic);
    let mut buf = [StyleLayers::EMPTY; 4];
    recipe.resolve_layers(variant, layers.fill_slice(&mut buf), context, states, part)
}

pub(crate) const FIRST_FRAME_LEAD: Duration = Duration::from_millis(16);

#[inline]
pub(crate) fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t >= 1.0 {
        1.0
    } else {
        1.0 - (1.0 - t).powi(3)
    }
}

#[inline]
pub(crate) fn eased_progress(elapsed: Duration, duration: Duration) -> f32 {
    let duration_secs = duration.as_secs_f32();
    if duration_secs <= 0.0 {
        return 1.0;
    }
    ease_out_cubic(elapsed.as_secs_f32() / duration_secs)
}

/// Scalar transition state with immediate first-frame lead and cubic ease-out settling.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ValueTransition {
    from: f32,
    target: f32,
    start: Option<Duration>,
}

impl ValueTransition {
    pub(crate) fn new(initial: f32) -> Self {
        Self {
            from: initial,
            target: initial,
            start: None,
        }
    }

    /// Advances the scalar transition at frame timestamp `now` and returns the next interpolated value.
    pub(crate) fn step(
        &mut self,
        now: Duration,
        current: f32,
        target: f32,
        duration: Duration,
    ) -> f32 {
        let duration_secs = duration.as_secs_f32();
        if duration_secs <= 0.0 {
            self.start = None;
            self.from = target;
            self.target = target;
            return target;
        }
        if (self.target - target).abs() > 1e-4 || self.start.is_none() {
            self.from = current;
            self.target = target;
            self.start = Some(now);
        }
        let start = self.start.unwrap_or(now);
        let elapsed = now.saturating_sub(start).saturating_add(FIRST_FRAME_LEAD);
        let raw_t = (elapsed.as_secs_f32() / duration_secs).clamp(0.0, 1.0);
        if raw_t >= 1.0 {
            self.start = None;
            self.from = target;
            target
        } else {
            self.from + (target - self.from) * ease_out_cubic(raw_t)
        }
    }
}

/// Signal-isolated one-shot entrance driver for mounted overlay surfaces.
///
/// Advances via cubic ease-out starting at `FIRST_FRAME_LEAD` on the initial mount paint and
/// stops requesting frames as soon as progress reaches `1.0`.
#[derive(Clone)]
pub(crate) struct EntranceMotion {
    progress: Signal<f32>,
    active: Signal<bool>,
    duration: Duration,
    start_instant: Instant,
    start_frame: Rc<Cell<Option<Duration>>>,
}

impl EntranceMotion {
    pub(crate) fn new(cx: &mut Context<'_>, enabled: bool, duration: Duration) -> Self {
        let animate = enabled && !duration.is_zero();
        let initial = if animate {
            eased_progress(FIRST_FRAME_LEAD, duration)
        } else {
            1.0
        };
        let progress = cx.signal(initial);
        let active = cx
            .derived(move |r| Ok(animate && *r.read(progress)? < 1.0))
            .expect("entrance motion active signal");
        Self {
            progress,
            active,
            duration,
            start_instant: Instant::now(),
            start_frame: Rc::new(Cell::new(None)),
        }
    }

    pub(crate) fn progress(&self) -> Signal<f32> {
        self.progress
    }

    pub(crate) fn active(&self) -> Signal<bool> {
        self.active
    }

    pub(crate) fn step(&self, now: Duration, cx: &mut Context<'_>) -> anyhow::Result<()> {
        let frame_elapsed = match self.start_frame.get() {
            Some(t) => now.saturating_sub(t).saturating_add(FIRST_FRAME_LEAD),
            None => {
                self.start_frame.set(Some(now));
                FIRST_FRAME_LEAD
            }
        };
        let wall_elapsed = self
            .start_instant
            .elapsed()
            .saturating_add(FIRST_FRAME_LEAD);
        let next = eased_progress(frame_elapsed.max(wall_elapsed), self.duration);
        cx.set(self.progress, next)
    }
}

/// Computes a lightweight directional entrance translation for an anchored overlay, returning an empty slice at rest.
pub(crate) fn placement_entrance_transform(
    placement: OverlayPlacement,
    progress: f32,
    distance_px: f32,
) -> Rc<[Transform]> {
    if progress >= 1.0 - 1e-4 || distance_px <= 0.0 {
        return Rc::from([]);
    }
    let shift = distance_px * (1.0 - progress.clamp(0.0, 1.0));
    let (tx, ty) = match placement {
        OverlayPlacement::Below => (0.0, -shift),
        OverlayPlacement::Above => (0.0, shift),
        OverlayPlacement::Right => (-shift, 0.0),
        OverlayPlacement::Left => (shift, 0.0),
    };
    Rc::from([Transform::Translate(px(tx).into(), px(ty).into())])
}

struct ActiveIndicatorState {
    from_scale: f32,
    from_alpha: f32,
    target: bool,
    start_frame: Option<Duration>,
}

/// Single-axis horizontal center unfold/fold motion for Material 3 active indicators
/// (`NavigationRail`, `NavigationBar`, `Tabs`).
///
/// Mirrors Material 3's `ActiveIndicatorTransform`:
/// - Entering (`false -> true`): unfolds horizontally from center (`scaleX: 0 -> 1`) via a fast
///   expressive spatial spring while fading in rapidly so the center flip/unfold reads clearly.
/// - Exiting (`true -> false`): folds horizontally back to center (`scaleX: 1 -> 0`) via a clean
///   ease-out while keeping its fill visible until near the center axis.
/// - Uses paint-only `Transform::Scale(scale_x, 1.0)` + `opacity` (zero per-frame layout work,
///   zero idle frames once settled).
#[derive(Clone)]
pub(crate) struct ActiveIndicatorMotion {
    active_sig: Signal<bool>,
    animate_sig: Signal<bool>,
    settled_target: Signal<bool>,
    animating: Signal<bool>,
    live_state: Signal<(f32, f32)>,
    render_state: Signal<(f32, f32)>,
    needs_frame: Signal<bool>,
    inner: Rc<RefCell<ActiveIndicatorState>>,
}

impl ActiveIndicatorMotion {
    pub(crate) fn new(
        cx: &mut Context<'_>,
        active_sig: Signal<bool>,
        animate_sig: Signal<bool>,
    ) -> Self {
        let initial_active = cx.read(active_sig).copied().unwrap_or(false);
        let initial_pair = if initial_active {
            (1.0_f32, 1.0_f32)
        } else {
            (0.001_f32, 0.0_f32)
        };
        let settled_target = cx.signal(initial_active);
        let animating = cx.signal(false);
        let live_state = cx.signal(initial_pair);
        let render_state = cx
            .derived(move |r| {
                let active = *r.read(active_sig)?;
                if !*r.read(animate_sig)? {
                    return Ok(if active { (1.0, 1.0) } else { (0.001, 0.0) });
                }
                Ok(*r.read(live_state)?)
            })
            .expect("active indicator render state");
        let needs_frame = cx
            .derived(move |r| {
                if !*r.read(animate_sig)? {
                    return Ok(false);
                }
                Ok(*r.read(animating)? || *r.read(active_sig)? != *r.read(settled_target)?)
            })
            .expect("active indicator needs_frame");
        Self {
            active_sig,
            animate_sig,
            settled_target,
            animating,
            live_state,
            render_state,
            needs_frame,
            inner: Rc::new(RefCell::new(ActiveIndicatorState {
                from_scale: initial_pair.0,
                from_alpha: initial_pair.1,
                target: initial_active,
                start_frame: None,
            })),
        }
    }

    pub(crate) fn needs_frame(&self) -> Signal<bool> {
        self.needs_frame
    }

    pub(crate) fn transform(&self) -> Property<Rc<[Transform]>> {
        Property::from_signal(self.render_state, |&(sx, alpha)| {
            if alpha <= 1e-4 || (sx - 1.0).abs() <= 1e-3 {
                Rc::from([])
            } else {
                Rc::from([Transform::Scale(sx.max(0.001), 1.0)])
            }
        })
    }

    pub(crate) fn opacity(&self) -> Property<f32> {
        Property::from_signal(self.render_state, |&(_, alpha)| alpha)
    }

    pub(crate) fn step(&self, now: Duration, cx: &mut Context<'_>) -> anyhow::Result<()> {
        let target = *cx.read(self.active_sig)?;
        let animate = *cx.read(self.animate_sig)?;
        if !animate {
            let pair = if target { (1.0, 1.0) } else { (0.001, 0.0) };
            {
                let mut inner = self.inner.borrow_mut();
                inner.from_scale = pair.0;
                inner.from_alpha = pair.1;
                inner.target = target;
                inner.start_frame = None;
            }
            cx.set(self.live_state, pair)?;
            cx.set(self.settled_target, target)?;
            cx.set(self.animating, false)?;
            return Ok(());
        }

        let (cur_scale, cur_alpha) = *cx.read(self.live_state)?;
        let (from_scale, from_alpha, start) = {
            let mut inner = self.inner.borrow_mut();
            if inner.start_frame.is_none() || inner.target != target {
                inner.from_scale = cur_scale;
                inner.from_alpha = cur_alpha;
                inner.target = target;
                inner.start_frame = Some(now);
            }
            (
                inner.from_scale,
                inner.from_alpha,
                inner.start_frame.unwrap_or(now),
            )
        };

        let elapsed = now.saturating_sub(start).saturating_add(FIRST_FRAME_LEAD);
        let (next_scale, next_alpha, done) = if target {
            let (p, done) = solor::Transition::spring(900.0, 0.85).sample(elapsed);
            let sx = (from_scale + (1.0 - from_scale) * p).max(0.001);
            let alpha_t = (p / 0.25).clamp(0.0, 1.0);
            let alpha = (from_alpha + (1.0 - from_alpha) * alpha_t).clamp(0.0, 1.0);
            (sx, alpha, done)
        } else {
            let (p, done) = solor::Transition::new(Duration::from_millis(190))
                .ease_out()
                .sample(elapsed);
            let rem = (1.0 - p).clamp(0.0, 1.0);
            let sx = (from_scale * rem).max(0.001);
            let alpha = (from_alpha * (rem / 0.65).clamp(0.0, 1.0)).clamp(0.0, 1.0);
            (sx, alpha, done)
        };

        if done {
            let pair = if target { (1.0, 1.0) } else { (0.001, 0.0) };
            {
                let mut inner = self.inner.borrow_mut();
                inner.from_scale = pair.0;
                inner.from_alpha = pair.1;
                inner.target = target;
                inner.start_frame = None;
            }
            cx.set(self.live_state, pair)?;
            cx.set(self.settled_target, target)?;
            cx.set(self.animating, false)?;
        } else {
            cx.set(self.live_state, (next_scale, next_alpha))?;
            cx.set(self.animating, true)?;
        }
        Ok(())
    }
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

    pub(crate) fn read_in(&self, cx: &Context<'_>) -> anyhow::Result<Option<SharedString>> {
        match &self.0 {
            SelectionSource::Fixed(value) => Ok(value.clone()),
            SelectionSource::Signal(sig) => Ok(cx.read(*sig)?.clone()),
            SelectionSource::Property(prop) => prop.read_in(cx),
            SelectionSource::ValueSignal(sig) => Ok(Some(cx.read(*sig)?.clone())),
            SelectionSource::ValueProperty(prop) => prop.read_in(cx).map(Some),
        }
    }

    pub(crate) fn write(&self, value: Option<SharedString>, cx: &mut Context<'_>) {
        match &self.0 {
            SelectionSource::Signal(sig) => {
                let _ = cx.set(*sig, value);
            }
            SelectionSource::ValueSignal(sig) => {
                if let Some(v) = value {
                    let _ = cx.set(*sig, v);
                }
            }
            SelectionSource::Fixed(_)
            | SelectionSource::Property(_)
            | SelectionSource::ValueProperty(_) => {}
        }
    }
}

/// Reactive or read-only value binding supporting automatic two-way updates on [`Signal<T>`].
#[derive(Clone)]
pub enum ValueBinding<T: Clone + PartialEq + 'static> {
    /// Two-way bound signal automatically updated by user interaction before `on_change` fires.
    TwoWay(Signal<T>),
    /// Read-only reactive property or constant value (never mutated directly by the widget).
    ReadOnly(Property<T>),
}

impl<T: Clone + PartialEq + 'static> ValueBinding<T> {
    pub(crate) fn into_parts(self) -> (Property<T>, Option<Signal<T>>) {
        match self {
            Self::TwoWay(sig) => (Property::from_signal(sig, T::clone), Some(sig)),
            Self::ReadOnly(prop) => (prop, None),
        }
    }
}

/// Conversions into a [`ValueBinding<T>`] (`Signal<T>` binds two-way; `T` and `Property<T>` bind read-only).
pub trait IntoValueBinding<T: Clone + PartialEq + 'static> {
    /// Converts `self` into a value binding.
    fn into_value_binding(self) -> ValueBinding<T>;
}

impl<T: Clone + PartialEq + 'static> IntoValueBinding<T> for ValueBinding<T> {
    fn into_value_binding(self) -> ValueBinding<T> {
        self
    }
}

impl<T: Clone + PartialEq + 'static> IntoValueBinding<T> for Signal<T> {
    fn into_value_binding(self) -> ValueBinding<T> {
        ValueBinding::TwoWay(self)
    }
}

impl<T: Clone + PartialEq + 'static> IntoValueBinding<T> for Property<T> {
    fn into_value_binding(self) -> ValueBinding<T> {
        ValueBinding::ReadOnly(self)
    }
}

impl IntoValueBinding<bool> for bool {
    fn into_value_binding(self) -> ValueBinding<bool> {
        ValueBinding::ReadOnly(Property::from(self))
    }
}

impl IntoValueBinding<f64> for f64 {
    fn into_value_binding(self) -> ValueBinding<f64> {
        ValueBinding::ReadOnly(Property::from(self))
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

/// Standard keyboard shortcut context names attached to interactive widgets.
pub mod key_context {
    /// Context attached to modal [`crate::Dialog`] and [`crate::AlertDialog`] surfaces.
    pub const DIALOG: &str = "Dialog";
    /// Context attached to [`crate::Drawer`] surfaces.
    pub const DRAWER: &str = "Drawer";
    /// Context attached to [`crate::Popover`] panels.
    pub const POPOVER: &str = "Popover";
    /// Context attached to [`crate::DropdownMenu`] and [`crate::ContextMenu`] panels.
    pub const MENU: &str = "Menu";
    /// Context attached to [`crate::Select`] triggers and popups.
    pub const SELECT: &str = "Select";
    /// Context attached to single-line [`crate::TextInput`] editors.
    pub const TEXT_INPUT: &str = "TextInput";
    /// Context attached to multi-line [`crate::TextArea`] editors.
    pub const TEXT_AREA: &str = "TextArea";
    /// Context attached to [`crate::Tabs`] containers.
    pub const TABS: &str = "Tabs";
    /// Context attached to [`crate::TabStrip`] containers.
    pub const TAB_STRIP: &str = "TabStrip";
    /// Context attached to [`crate::CommandPalette`] surfaces.
    pub const COMMAND_PALETTE: &str = "CommandPalette";
    /// Context attached to [`crate::Combobox`] inputs and popups.
    pub const COMBOBOX: &str = "Combobox";
    /// Context attached to [`crate::TreeView`] hierarchical lists.
    pub const TREE_VIEW: &str = "TreeView";
    /// Context attached to [`crate::NumberInput`] numeric spin inputs.
    pub const NUMBER_INPUT: &str = "NumberInput";
    /// Context attached to [`crate::TagsInput`] multi-value tag editors.
    pub const TAGS_INPUT: &str = "TagsInput";
    /// Context attached to [`crate::Table`] virtualized data tables.
    pub const TABLE: &str = "Table";
}

/// Display-only keyboard shortcut hint accepting either static/reactive text or a platform-formatted [`Shortcut`].
#[derive(Clone, Debug)]
pub enum ShortcutHint {
    /// Explicit static or reactive hint text.
    Text(Property<SharedString>),
    /// Typed shortcut formatted dynamically using the active host modifier policy (`Cmd+` vs `Ctrl+`).
    Key(Shortcut),
}

impl ShortcutHint {
    /// Converts this hint into a display property, formatting [`Self::Key`] against the active modifier policy.
    pub(crate) fn to_property(&self) -> Property<SharedString> {
        match self {
            Self::Text(prop) => prop.clone(),
            Self::Key(shortcut) => SharedString::from(shortcut.to_string()).into(),
        }
    }
}

impl From<Shortcut> for ShortcutHint {
    fn from(shortcut: Shortcut) -> Self {
        Self::Key(shortcut)
    }
}

impl From<Key> for ShortcutHint {
    fn from(key: Key) -> Self {
        Self::Key(Shortcut::from(key))
    }
}

impl From<&'static str> for ShortcutHint {
    fn from(text: &'static str) -> Self {
        Self::Text(text.into())
    }
}

impl From<String> for ShortcutHint {
    fn from(text: String) -> Self {
        Self::Text(text.into())
    }
}

impl From<SharedString> for ShortcutHint {
    fn from(text: SharedString) -> Self {
        Self::Text(text.into())
    }
}

impl From<Signal<SharedString>> for ShortcutHint {
    fn from(signal: Signal<SharedString>) -> Self {
        Self::Text(signal.into())
    }
}

impl From<Property<SharedString>> for ShortcutHint {
    fn from(prop: Property<SharedString>) -> Self {
        Self::Text(prop)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use solor::rgb;

    use super::*;
    use crate::{
        style::{StyleValue, Token, WidgetStyled},
        theme::{ModeValues, StyleSet, Theme, TokenDefinition},
    };

    #[test]
    fn patch_validation_cache_hits_same_revision_and_revalidates_on_bump() {
        let mut tokens_a = BTreeMap::new();
        tokens_a.insert(
            "only_a".into(),
            TokenDefinition::Color(ModeValues::empty().mode("a", rgb(0x112233))),
        );
        let theme = Theme {
            modes: BTreeSet::from(["a".into(), "b".into()]),
            style_sets: BTreeMap::from([(
                "base".into(),
                StyleSet {
                    extends: None,
                    tokens: tokens_a,
                },
            )]),
        };

        let ctx_a = ResolveContext::new(&theme, "a", "base").unwrap();
        let ctx_b = ResolveContext::new(&theme, "b", "base").unwrap();
        let patch = StylePatch::default().text_color(StyleValue::from(Token::new("only_a")));

        let cache = PatchValidationCache::default();
        let cloned = cache.clone();

        // Revision 0 validates against mode "a" and populates cache shared with clones.
        assert!(cache.validate(0, &patch, &ctx_a, &[]).is_ok());
        // Same revision 0 reuses cached result rather than re-evaluating against `ctx_b`.
        assert!(cloned.validate(0, &patch, &ctx_b, &[]).is_ok());

        // Bumping revision invalidates the cached outcome and re-validates against `ctx_b`.
        assert!(cloned.validate(1, &patch, &ctx_b, &[]).is_err());
    }

    #[test]
    fn value_transition_advances_first_frame_retargets_and_settles() {
        let duration = Duration::from_millis(100);
        let mut tr = ValueTransition::new(0.0);

        // First frame immediately steps forward due to FIRST_FRAME_LEAD rather than stalling at 0.0.
        let v1 = tr.step(Duration::from_millis(50), 0.0, 1.0, duration);
        assert!(
            v1 > 0.3 && v1 < 1.0,
            "expected immediate first-frame lead, got {v1}"
        );

        // Mid-flight retarget preserves current position and reverses cleanly toward 0.0.
        let v2 = tr.step(Duration::from_millis(70), v1, 0.0, duration);
        assert!(
            v2 < v1 && v2 > 0.0,
            "expected retarget toward 0.0, got {v2} (from {v1})"
        );

        // Reaching duration settles strictly at exact target.
        let settled = tr.step(Duration::from_millis(200), v2, 0.0, duration);
        assert_eq!(settled, 0.0);

        // Zero duration snaps immediately.
        assert_eq!(tr.step(Duration::ZERO, 0.25, 1.0, Duration::ZERO), 1.0);
    }

    #[test]
    fn placement_entrance_transform_clears_at_rest_and_slides_by_side() {
        assert!(placement_entrance_transform(OverlayPlacement::Below, 1.0, 6.0).is_empty());
        assert!(placement_entrance_transform(OverlayPlacement::Below, 0.5, 0.0).is_empty());

        let below = placement_entrance_transform(OverlayPlacement::Below, 0.0, 6.0);
        assert_eq!(below.len(), 1);
        let above = placement_entrance_transform(OverlayPlacement::Above, 0.0, 6.0);
        assert_eq!(above.len(), 1);
        assert_ne!(below, above);
    }
}
