//! Themeable, resizable horizontal and vertical split-pane workspace container.
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

use anyhow::Result;
use solor::{
    AbsoluteLength, AnyElement, Context, Fill, FocusHandle, Instant, IntoElement, Length, Pixels,
    ReadContext, Render, Rgba, SharedString, Signal, div,
    keyboard::{Key, NamedKey},
    layout::Origin,
    px, rgb,
    semantics::{Orientation, Role},
    style::{Background, BorderStyle, Cursor, Property, Styled, Visibility},
};

use super::shared::{
    PatchValidationCache, build_resolve_context, build_state_selector, read_dynamic_style,
    resolve_material_mode, resolve_with_layers, resolved_color, resolved_opacity, resolved_px,
    validate_component_style,
};
use crate::{
    style::{Part, StylePatch, WidgetStyled},
    theme::{
        MaterialPreference, ResolveContext, StyleError, ThemeRuntime, ThemeScope, resolve_runtime,
        resolve_scope_stack,
    },
};

const SPLIT_PANE_PARTS: &[&str] = &["first", "second", "handle", "handle_grip"];
const DOUBLE_CLICK_MAX_INTERVAL: Duration = Duration::from_millis(400);
const DOUBLE_CLICK_MAX_DISTANCE_PX: f32 = 6.0;

/// Orientation of a [`SplitPane`] container.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SplitAxis {
    /// Arranges the first and second panes side by side (left / right).
    Horizontal,
    /// Stacks the first and second panes vertically (top / bottom).
    Vertical,
}

/// Strategy used by [`SplitPane`] to distribute space when the container resizes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SplitSizing {
    /// Preserves the fractional ratio of available pane space (`0.0..=1.0`, default).
    #[default]
    Ratio,
    /// Pins the first pane's logical extent in pixels while the second pane flexes.
    FixedFirst,
    /// Pins the second pane's logical extent in pixels while the first pane flexes.
    FixedSecond,
}

/// Sub-part selectors exposed by [`SplitPane`] through [`WidgetStyled::part`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SplitPanePart {
    /// Container wrapping the first (leading or top) pane.
    First,
    /// Container wrapping the second (trailing or bottom) pane.
    Second,
    /// Interactive divider strip between panes (`width` controls thickness along split axis).
    Handle,
    /// Optional pill grip centered inside wider handles (`"grip"` variant).
    HandleGrip,
}

impl Part for SplitPanePart {
    fn name(&self) -> &str {
        match self {
            Self::First => "first",
            Self::Second => "second",
            Self::Handle => "handle",
            Self::HandleGrip => "handle_grip",
        }
    }
}

type ResizeCallback = Rc<dyn Fn(Pixels, f32, &mut Context<'_>) -> Result<()>>;
type CollapseCallback = Rc<dyn Fn(bool, &mut Context<'_>) -> Result<()>>;

#[derive(Clone, Debug, PartialEq)]
struct SplitPaneVisual {
    root_bg: Fill,
    first_bg: Fill,
    second_bg: Fill,
    handle_thickness: f32,
    handle_active_thickness: f32,
    handle_rest_bg: Rgba,
    handle_hover_bg: Rgba,
    handle_pressed_bg: Rgba,
    handle_focus_bg: Rgba,
    handle_focus_ring: Rgba,
    handle_disabled_opacity: f32,
    grip_thickness: f32,
    grip_length: f32,
    grip_radius: f32,
    grip_rest_bg: Rgba,
    grip_hover_bg: Rgba,
    grip_pressed_bg: Rgba,
}

impl SplitPaneVisual {
    fn fallback() -> Self {
        let transparent = Rgba::new(0, 0, 0, 0);
        Self {
            root_bg: Fill::from(transparent),
            first_bg: Fill::from(transparent),
            second_bg: Fill::from(transparent),
            handle_thickness: 1.0,
            handle_active_thickness: 3.0,
            handle_rest_bg: rgb(0xd9d9d9),
            handle_hover_bg: rgb(0x3b82f6),
            handle_pressed_bg: rgb(0x3b82f6),
            handle_focus_bg: rgb(0x3b82f6),
            handle_focus_ring: rgb(0x3b82f6),
            handle_disabled_opacity: 0.45,
            grip_thickness: 4.0,
            grip_length: 28.0,
            grip_radius: 2.0,
            grip_rest_bg: rgb(0x9aa4b2),
            grip_hover_bg: rgb(0x3b82f6),
            grip_pressed_bg: rgb(0x3b82f6),
        }
    }
}

#[derive(Clone)]
struct SplitPaneStyleContext {
    runtime: ThemeRuntime,
    ancestor_scopes: Rc<[ThemeScope]>,
    instance_scopes: Vec<ThemeScope>,
    variant: Option<String>,
    instance_patch: StylePatch,
    validation_cache: PatchValidationCache,
    dynamic_patch: Option<Signal<StylePatch>>,
    material_pref: MaterialPreference,
}

fn compute_split_pane_visual(
    r: &ReadContext<'_>,
    style_cx: &SplitPaneStyleContext,
) -> Result<SplitPaneVisual> {
    let state = r.read(style_cx.runtime.state_signal())?;
    let material = resolve_material_mode(r, style_cx.runtime, style_cx.material_pref)?;
    let dyn_patch = read_dynamic_style(r, style_cx.dynamic_patch)?;

    let build = || -> Result<SplitPaneVisual, StyleError> {
        let context =
            build_resolve_context(state, &style_cx.ancestor_scopes, &style_cx.instance_scopes)?;
        let recipe = state.styles.recipes.get("split_pane").ok_or_else(|| {
            StyleError::new("split_pane", "missing 'split_pane' component recipe")
        })?;
        let variant = style_cx.variant.as_deref();
        if let Some(name) = variant
            && !recipe.variants.contains_key(name)
        {
            return Err(StyleError::new(
                "split_pane",
                format!("unknown variant '{name}'"),
            ));
        }
        style_cx.validation_cache.validate(
            state.revision,
            &style_cx.instance_patch,
            &context,
            SPLIT_PANE_PARTS,
        )?;
        if let Some(patch) = dyn_patch {
            patch.validate(&context, SPLIT_PANE_PARTS)?;
        }

        let rest_sel = build_state_selector(false, false, false, false, false, false);
        let hover_sel = build_state_selector(false, true, false, false, false, false);
        let press_sel = build_state_selector(false, false, true, false, false, false);
        let focus_sel = build_state_selector(false, false, false, true, false, false);
        let disabled_sel = build_state_selector(true, false, false, false, false, false);

        let resolve_part = |part_name: Option<&str>, selector: &crate::style::StateSelector| {
            resolve_with_layers(
                recipe,
                variant,
                material,
                None,
                &style_cx.instance_patch,
                dyn_patch,
                &context,
                selector,
                part_name,
            )
        };

        let root = resolve_part(None, &rest_sel)?;
        let first = resolve_part(Some("first"), &rest_sel)?;
        let second = resolve_part(Some("second"), &rest_sel)?;
        let handle_r = resolve_part(Some("handle"), &rest_sel)?;
        let handle_h = resolve_part(Some("handle"), &hover_sel)?;
        let handle_p = resolve_part(Some("handle"), &press_sel)?;
        let handle_f = resolve_part(Some("handle"), &focus_sel)?;
        let handle_d = resolve_part(Some("handle"), &disabled_sel)?;
        let grip_r = resolve_part(Some("handle_grip"), &rest_sel)?;
        let grip_h = resolve_part(Some("handle_grip"), &hover_sel)?;
        let grip_p = resolve_part(Some("handle_grip"), &press_sel)?;

        let transparent = Rgba::new(0, 0, 0, 0);
        let handle_thickness = resolved_px(&handle_r.width, 1.0).get().max(1.0);
        let handle_active_thickness = resolved_px(&handle_h.width, handle_thickness.max(3.0))
            .get()
            .max(handle_thickness);

        Ok(SplitPaneVisual {
            root_bg: Fill::from(resolved_color(&root.background, transparent)),
            first_bg: Fill::from(resolved_color(&first.background, transparent)),
            second_bg: Fill::from(resolved_color(&second.background, transparent)),
            handle_thickness,
            handle_active_thickness,
            handle_rest_bg: resolved_color(&handle_r.background, rgb(0xd9d9d9)),
            handle_hover_bg: resolved_color(&handle_h.background, rgb(0x3b82f6)),
            handle_pressed_bg: resolved_color(&handle_p.background, rgb(0x3b82f6)),
            handle_focus_bg: resolved_color(&handle_f.background, rgb(0x3b82f6)),
            handle_focus_ring: resolved_color(&handle_f.focus_ring_color, rgb(0x3b82f6)),
            handle_disabled_opacity: resolved_opacity(&handle_d.opacity, 0.45),
            grip_thickness: resolved_px(&grip_r.width, 4.0).get().max(1.0),
            grip_length: resolved_px(&grip_r.height, 28.0).get().max(4.0),
            grip_radius: resolved_px(&grip_r.radius, 2.0).get().max(0.0),
            grip_rest_bg: resolved_color(&grip_r.background, rgb(0x9aa4b2)),
            grip_hover_bg: resolved_color(&grip_h.background, rgb(0x3b82f6)),
            grip_pressed_bg: resolved_color(&grip_p.background, rgb(0x3b82f6)),
        })
    };

    Ok(build().unwrap_or_else(|error| {
        log::warn!("SplitPane style error: {error}");
        SplitPaneVisual::fallback()
    }))
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct PaneFlexLayout {
    first_grow: f32,
    first_shrink: f32,
    first_basis: Length,
    second_grow: f32,
    second_shrink: f32,
    second_basis: Length,
    collapsed_first: bool,
    collapsed_second: bool,
}

#[derive(Clone, Copy)]
struct SplitConstraints {
    sizing: SplitSizing,
    initial_ratio: f32,
    initial_size: Pixels,
    min_first: f32,
    max_first: Option<f32>,
    min_second: f32,
    max_second: Option<f32>,
    collapsible_first: bool,
    collapsible_second: bool,
}

#[derive(Clone, Copy)]
struct SplitSignals {
    ratio_sig: Signal<f32>,
    size_sig: Signal<Pixels>,
    collapsed_first_sig: Signal<bool>,
    collapsed_second_sig: Signal<bool>,
}

#[derive(Clone)]
struct SplitCallbacks {
    on_resize: Option<ResizeCallback>,
    on_collapse_change: Option<CollapseCallback>,
}

#[derive(Clone, Copy)]
struct DragState {
    start_coord: f32,
    start_first_px: f32,
    start_total_px: f32,
}

fn clamp_split_pixels(raw_first_px: f32, usable: f32, c: &SplitConstraints) -> (f32, f32) {
    let eff_min_first = c.min_first.min(usable);
    let eff_min_second = c.min_second.min(usable);
    let mut lo = eff_min_first;
    let mut hi = usable - eff_min_second;
    if let Some(max_f) = c.max_first {
        hi = hi.min(max_f);
    }
    if let Some(max_s) = c.max_second {
        lo = lo.max(usable - max_s);
    }
    let first_px = if hi < lo {
        let sum = (eff_min_first + eff_min_second).max(1.0);
        (usable * (eff_min_first / sum)).clamp(0.0, usable)
    } else {
        raw_first_px.clamp(lo, hi)
    };
    let ratio = if usable > 0.0 {
        (first_px / usable).clamp(0.0, 1.0)
    } else {
        c.initial_ratio
    };
    (first_px, ratio)
}

fn current_first_px(
    usable: f32,
    cx: &Context<'_>,
    sigs: SplitSignals,
    c: &SplitConstraints,
) -> f32 {
    if cx.read(sigs.collapsed_first_sig).is_ok_and(|&v| v) {
        return 0.0;
    }
    if cx.read(sigs.collapsed_second_sig).is_ok_and(|&v| v) {
        return usable;
    }
    match c.sizing {
        SplitSizing::Ratio => cx
            .read(sigs.ratio_sig)
            .map_or(c.initial_ratio * usable, |&r| r * usable)
            .clamp(0.0, usable),
        SplitSizing::FixedFirst => cx
            .read(sigs.size_sig)
            .map_or(c.initial_size.get(), |s| s.get())
            .clamp(0.0, usable),
        SplitSizing::FixedSecond => {
            let second_px = cx
                .read(sigs.size_sig)
                .map_or(c.initial_size.get(), |s| s.get())
                .clamp(0.0, usable);
            (usable - second_px).max(0.0)
        }
    }
}

#[derive(Clone, Copy)]
enum SplitChangeTarget {
    CollapseFirst,
    CollapseSecond,
    Expand(Option<f32>),
}

fn default_first_px(usable: f32, c: &SplitConstraints) -> f32 {
    match c.sizing {
        SplitSizing::Ratio => c.initial_ratio * usable,
        SplitSizing::FixedFirst => c.initial_size.get(),
        SplitSizing::FixedSecond => (usable - c.initial_size.get()).max(0.0),
    }
}

fn apply_split_change(
    target: SplitChangeTarget,
    usable: f32,
    c: &SplitConstraints,
    sigs: SplitSignals,
    last_expanded: &Cell<(f32, f32)>,
    cbs: &SplitCallbacks,
    cx: &mut Context<'_>,
) -> Result<()> {
    let prev_cf = *cx.read(sigs.collapsed_first_sig)?;
    let prev_cs = *cx.read(sigs.collapsed_second_sig)?;
    let prev_ratio = *cx.read(sigs.ratio_sig)?;
    let prev_size = *cx.read(sigs.size_sig)?;

    let raw_first_px = match target {
        SplitChangeTarget::CollapseFirst => {
            if !prev_cf && !prev_cs {
                last_expanded.set((prev_ratio, prev_size.get()));
            }
            cx.set(sigs.collapsed_first_sig, true)?;
            cx.set(sigs.collapsed_second_sig, false)?;
            if !prev_cf && let Some(cb) = &cbs.on_collapse_change {
                cb(true, cx)?;
            }
            if prev_size.get() != 0.0
                && c.sizing != SplitSizing::FixedSecond
                && let Some(cb) = &cbs.on_resize
            {
                cb(px(0.0), 0.0, cx)?;
            }
            return Ok(());
        }
        SplitChangeTarget::CollapseSecond => {
            if !prev_cf && !prev_cs {
                last_expanded.set((prev_ratio, prev_size.get()));
            }
            cx.set(sigs.collapsed_first_sig, false)?;
            cx.set(sigs.collapsed_second_sig, true)?;
            if !prev_cs && let Some(cb) = &cbs.on_collapse_change {
                cb(true, cx)?;
            }
            if let Some(cb) = &cbs.on_resize
                && (prev_ratio - 1.0).abs() > 1e-4
            {
                cb(px(usable), 1.0, cx)?;
            }
            return Ok(());
        }
        SplitChangeTarget::Expand(raw) => raw,
    };

    let was_collapsed = prev_cf || prev_cs;
    let candidate_first = raw_first_px.unwrap_or_else(|| {
        let (saved_ratio, saved_px) = last_expanded.get();
        match c.sizing {
            SplitSizing::Ratio => saved_ratio * usable,
            SplitSizing::FixedFirst => saved_px,
            SplitSizing::FixedSecond => (usable - saved_px).max(0.0),
        }
    });
    let (clamped_first, next_ratio) = clamp_split_pixels(candidate_first, usable, c);
    let next_px = match c.sizing {
        SplitSizing::Ratio | SplitSizing::FixedFirst => clamped_first,
        SplitSizing::FixedSecond => (usable - clamped_first).max(0.0),
    };

    cx.set(sigs.collapsed_first_sig, false)?;
    cx.set(sigs.collapsed_second_sig, false)?;
    cx.set(sigs.ratio_sig, next_ratio)?;
    cx.set(sigs.size_sig, px(next_px))?;
    last_expanded.set((next_ratio, next_px));

    if was_collapsed && let Some(cb) = &cbs.on_collapse_change {
        cb(false, cx)?;
    }
    let changed = was_collapsed
        || (next_px - prev_size.get()).abs() > 0.01
        || (next_ratio - prev_ratio).abs() > 1e-4;
    if changed && let Some(cb) = &cbs.on_resize {
        cb(px(next_px), next_ratio, cx)?;
    }
    Ok(())
}

/// Interactive horizontal or vertical split-pane container with draggable sash handle.
///
/// Nest `SplitPane` instances inside one another to construct multi-pane desktop
/// workspaces (sidebar, editor, bottom terminal, inspector) with minimum/maximum
/// constraints, collapsible edges, double-click reset, and keyboard adjustments.
pub struct SplitPane {
    axis: SplitAxis,
    sizing: SplitSizing,
    first: AnyElement,
    second: AnyElement,
    initial_ratio: f32,
    ratio: Option<Signal<f32>>,
    initial_size: Pixels,
    size_px: Option<Signal<Pixels>>,
    min_first: Pixels,
    max_first: Option<Pixels>,
    min_second: Pixels,
    max_second: Option<Pixels>,
    handle_hit_size: Pixels,
    collapsible_first: bool,
    collapsible_second: bool,
    collapsed_first: Option<Signal<bool>>,
    collapsed_second: Option<Signal<bool>>,
    reset_on_double_click: bool,
    keyboard_step: Pixels,
    disabled: Property<bool>,
    accessible_label: Option<SharedString>,
    focus_handle: Option<FocusHandle>,
    on_resize: Option<ResizeCallback>,
    on_collapse_change: Option<CollapseCallback>,
    theme: Option<ThemeRuntime>,
    scopes: Vec<ThemeScope>,
    variant: Option<String>,
    style: StylePatch,
    dynamic_style: Option<Signal<StylePatch>>,
    material: MaterialPreference,
}

impl SplitPane {
    /// Creates a [`SplitPane`] dividing `first` and `second` along `axis`.
    pub fn new(axis: SplitAxis, first: impl IntoElement, second: impl IntoElement) -> Self {
        Self {
            axis,
            sizing: SplitSizing::default(),
            first: first.into_element(),
            second: second.into_element(),
            initial_ratio: 0.5,
            ratio: None,
            initial_size: px(240.0),
            size_px: None,
            min_first: px(80.0),
            max_first: None,
            min_second: px(80.0),
            max_second: None,
            handle_hit_size: px(9.0),
            collapsible_first: false,
            collapsible_second: false,
            collapsed_first: None,
            collapsed_second: None,
            reset_on_double_click: true,
            keyboard_step: px(16.0),
            disabled: false.into(),
            accessible_label: None,
            focus_handle: None,
            on_resize: None,
            on_collapse_change: None,
            theme: None,
            scopes: Vec::new(),
            variant: None,
            style: StylePatch::default(),
            dynamic_style: None,
            material: MaterialPreference::default(),
        }
    }

    /// Creates a left/right horizontal [`SplitPane`].
    pub fn horizontal(first: impl IntoElement, second: impl IntoElement) -> Self {
        Self::new(SplitAxis::Horizontal, first, second)
    }

    /// Creates a top/bottom vertical [`SplitPane`].
    pub fn vertical(first: impl IntoElement, second: impl IntoElement) -> Self {
        Self::new(SplitAxis::Vertical, first, second)
    }

    /// Configures how pane extents behave when the container resizes (default: [`SplitSizing::Ratio`]).
    pub fn sizing(mut self, sizing: SplitSizing) -> Self {
        self.sizing = sizing;
        self
    }

    /// Sets the initial fractional split ratio (`0.0..=1.0`, default: `0.5`) and double-click reset target.
    pub fn initial_ratio(mut self, ratio: f32) -> Self {
        if ratio.is_finite() {
            self.initial_ratio = ratio.clamp(0.0, 1.0);
        }
        self
    }

    /// Binds an external controlled ratio signal (`0.0..=1.0`) for [`SplitSizing::Ratio`] mode.
    pub fn ratio(mut self, ratio: Signal<f32>) -> Self {
        self.ratio = Some(ratio);
        self
    }

    /// Sets the initial pinned pane size in logical pixels (default: `240px`) for fixed-sizing modes.
    pub fn initial_size(mut self, size: Pixels) -> Self {
        if size.get().is_finite() {
            self.initial_size = size.max(px(0.0));
        }
        self
    }

    /// Binds an external controlled pixel-size signal for [`SplitSizing::FixedFirst`] or [`SplitSizing::FixedSecond`].
    pub fn size_px(mut self, size: Signal<Pixels>) -> Self {
        self.size_px = Some(size);
        self
    }

    /// Sets the minimum extent of the first pane in logical pixels (default: `80px`).
    pub fn min_first(mut self, min: Pixels) -> Self {
        if min.get().is_finite() {
            self.min_first = min.max(px(0.0));
        }
        self
    }

    /// Sets an optional maximum extent of the first pane in logical pixels.
    pub fn max_first(mut self, max: Pixels) -> Self {
        if max.get().is_finite() {
            self.max_first = Some(max.max(px(0.0)));
        }
        self
    }

    /// Sets the minimum extent of the second pane in logical pixels (default: `80px`).
    pub fn min_second(mut self, min: Pixels) -> Self {
        if min.get().is_finite() {
            self.min_second = min.max(px(0.0));
        }
        self
    }

    /// Sets an optional maximum extent of the second pane in logical pixels.
    pub fn max_second(mut self, max: Pixels) -> Self {
        if max.get().is_finite() {
            self.max_second = Some(max.max(px(0.0)));
        }
        self
    }

    /// Sets the invisible pointer hit target width centered on the divider handle (default: `9px`).
    pub fn handle_hit_size(mut self, size: Pixels) -> Self {
        if size.get().is_finite() {
            self.handle_hit_size = size.max(px(4.0));
        }
        self
    }

    /// Allows dragging or snapping the first pane closed past half of [`Self::min_first`] (default: `false`).
    pub fn collapsible_first(mut self, collapsible: bool) -> Self {
        self.collapsible_first = collapsible;
        self
    }

    /// Allows dragging or snapping the second pane closed past half of [`Self::min_second`] (default: `false`).
    pub fn collapsible_second(mut self, collapsible: bool) -> Self {
        self.collapsible_second = collapsible;
        self
    }

    /// Binds an external signal controlling whether the first pane is collapsed.
    pub fn collapsed_first(mut self, collapsed: Signal<bool>) -> Self {
        self.collapsed_first = Some(collapsed);
        self
    }

    /// Binds an external signal controlling whether the second pane is collapsed.
    pub fn collapsed_second(mut self, collapsed: Signal<bool>) -> Self {
        self.collapsed_second = Some(collapsed);
        self
    }

    /// Controls whether double-clicking the divider resets to the initial size/ratio (default: `true`).
    pub fn reset_on_double_click(mut self, reset: bool) -> Self {
        self.reset_on_double_click = reset;
        self
    }

    /// Sets the step moved per arrow key press when the divider has keyboard focus (default: `16px`).
    pub fn keyboard_step(mut self, step: Pixels) -> Self {
        if step.get().is_finite() {
            self.keyboard_step = step.max(px(1.0));
        }
        self
    }

    /// Disables interactive dragging and keyboard adjustments when `true`.
    pub fn disabled(mut self, disabled: impl Into<Property<bool>>) -> Self {
        self.disabled = disabled.into();
        self
    }

    /// Sets the accessible label attached to the divider `Slider` handle.
    pub fn accessible_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }

    /// Supplies a [`FocusHandle`] bound to the interactive divider handle.
    pub fn focus_handle(mut self, handle: FocusHandle) -> Self {
        self.focus_handle = Some(handle);
        self
    }

    /// Invoked whenever dragging, keyboard adjustment, or double-click reset updates the split size.
    /// Receives `(primary_pane_px, ratio, cx)`.
    pub fn on_resize(
        mut self,
        callback: impl Fn(Pixels, f32, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_resize = Some(Rc::new(callback));
        self
    }

    /// Invoked when the pane transitions between collapsed and expanded states.
    pub fn on_collapse_change(
        mut self,
        callback: impl Fn(bool, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_collapse_change = Some(Rc::new(callback));
        self
    }

    /// Pushes an instance-level [`ThemeScope`] override.
    pub fn scope(mut self, scope: ThemeScope) -> Self {
        self.scopes.push(scope);
        self
    }

    /// Overrides the [`ThemeRuntime`] instead of reading ancestor `provide_theme`.
    pub fn theme(mut self, runtime: ThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Selects a named recipe variant (`"default"`, `"ghost"`, `"grip"`).
    pub fn variant(mut self, name: impl Into<String>) -> Self {
        self.variant = Some(name.into());
        self
    }

    /// Attaches a live reactive [`StylePatch`] signal layered above static overrides.
    pub fn dynamic_style(mut self, style: Signal<StylePatch>) -> Self {
        self.dynamic_style = Some(style);
        self
    }

    /// Sets how this widget chooses between plain and material surfaces.
    pub fn material(mut self, pref: MaterialPreference) -> Self {
        self.material = pref;
        self
    }

    /// Validates style patches against the resolved theme and `"split_pane"` recipe.
    pub fn validate(
        &self,
        context: &ResolveContext<'_>,
        styles: &crate::style::ComponentStyles,
    ) -> Result<(), StyleError> {
        validate_component_style(
            context,
            styles,
            "split_pane",
            SPLIT_PANE_PARTS,
            &self.scopes,
            &self.style,
            self.variant.as_deref(),
        )
    }
}

impl WidgetStyled for SplitPane {
    type Part = SplitPanePart;

    fn style_mut(&mut self) -> &mut StylePatch {
        &mut self.style
    }
}

impl Render for SplitPane {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_runtime(cx, self.theme);
        let ancestor_scopes = resolve_scope_stack(cx).unwrap_or_else(|| Rc::from([]));
        let style_cx = Rc::new(SplitPaneStyleContext {
            runtime,
            ancestor_scopes,
            instance_scopes: self.scopes,
            variant: self.variant,
            instance_patch: self.style,
            validation_cache: PatchValidationCache::default(),
            dynamic_patch: self.dynamic_style,
            material_pref: self.material,
        });
        let visual = cx
            .derived({
                let style_cx = Rc::clone(&style_cx);
                move |r| compute_split_pane_visual(r, &style_cx)
            })
            .expect("split_pane visual");

        let axis = self.axis;
        let sizing = self.sizing;
        let ratio_sig = self.ratio.unwrap_or_else(|| cx.signal(self.initial_ratio));
        let size_sig = self.size_px.unwrap_or_else(|| cx.signal(self.initial_size));
        let collapsed_first_sig = self.collapsed_first.unwrap_or_else(|| cx.signal(false));
        let collapsed_second_sig = self.collapsed_second.unwrap_or_else(|| cx.signal(false));

        let constraints = SplitConstraints {
            sizing,
            initial_ratio: self.initial_ratio,
            initial_size: self.initial_size,
            min_first: self.min_first.get(),
            max_first: self.max_first.map(Pixels::get),
            min_second: self.min_second.get(),
            max_second: self.max_second.map(Pixels::get),
            collapsible_first: self.collapsible_first,
            collapsible_second: self.collapsible_second,
        };
        let sigs = SplitSignals {
            ratio_sig,
            size_sig,
            collapsed_first_sig,
            collapsed_second_sig,
        };
        let cbs = SplitCallbacks {
            on_resize: self.on_resize,
            on_collapse_change: self.on_collapse_change,
        };

        let init_ratio = cx.read(ratio_sig).copied().unwrap_or(self.initial_ratio);
        let init_px = cx
            .read(size_sig)
            .copied()
            .unwrap_or(self.initial_size)
            .get();
        let last_expanded = Rc::new(Cell::new((init_ratio, init_px)));
        let container_extent = Rc::new(Cell::new(0.0_f32));

        let pane_layout = cx
            .derived(move |r| {
                let cf = *r.read(collapsed_first_sig)?;
                let cs = *r.read(collapsed_second_sig)?;
                if cf {
                    return Ok(PaneFlexLayout {
                        first_grow: 0.0,
                        first_shrink: 0.0,
                        first_basis: px(0.0).into(),
                        second_grow: 1.0,
                        second_shrink: 1.0,
                        second_basis: px(0.0).into(),
                        collapsed_first: true,
                        collapsed_second: false,
                    });
                }
                if cs {
                    return Ok(PaneFlexLayout {
                        first_grow: 1.0,
                        first_shrink: 1.0,
                        first_basis: px(0.0).into(),
                        second_grow: 0.0,
                        second_shrink: 0.0,
                        second_basis: px(0.0).into(),
                        collapsed_first: false,
                        collapsed_second: true,
                    });
                }
                Ok(match sizing {
                    SplitSizing::Ratio => {
                        let ratio = r.read(ratio_sig)?.clamp(0.0001, 0.9999);
                        PaneFlexLayout {
                            first_grow: ratio,
                            first_shrink: 1.0,
                            first_basis: px(0.0).into(),
                            second_grow: 1.0 - ratio,
                            second_shrink: 1.0,
                            second_basis: px(0.0).into(),
                            collapsed_first: false,
                            collapsed_second: false,
                        }
                    }
                    SplitSizing::FixedFirst => {
                        let extent = r.read(size_sig)?.get().max(0.0);
                        PaneFlexLayout {
                            first_grow: 0.0,
                            first_shrink: 1.0,
                            first_basis: px(extent).into(),
                            second_grow: 1.0,
                            second_shrink: 1.0,
                            second_basis: px(0.0).into(),
                            collapsed_first: false,
                            collapsed_second: false,
                        }
                    }
                    SplitSizing::FixedSecond => {
                        let extent = r.read(size_sig)?.get().max(0.0);
                        PaneFlexLayout {
                            first_grow: 1.0,
                            first_shrink: 1.0,
                            first_basis: px(0.0).into(),
                            second_grow: 0.0,
                            second_shrink: 1.0,
                            second_basis: px(extent).into(),
                            collapsed_first: false,
                            collapsed_second: false,
                        }
                    }
                })
            })
            .expect("split_pane layout");

        let first_pane = div()
            .min_w(px(0.0))
            .min_h(px(0.0))
            .overflow_hidden()
            .flex_grow(Property::from_signal(pane_layout, |l| l.first_grow))
            .flex_shrink(Property::from_signal(pane_layout, |l| l.first_shrink))
            .flex_basis(Property::from_signal(pane_layout, |l| l.first_basis))
            .visibility(Property::from_signal(pane_layout, |l| {
                Visibility::from(!l.collapsed_first)
            }))
            .bg(Property::from_signal(visual, |v| {
                Background::from(v.first_bg.clone())
            }))
            .flex()
            .flex_col()
            .items_stretch()
            .child(self.first);

        let second_pane = div()
            .min_w(px(0.0))
            .min_h(px(0.0))
            .overflow_hidden()
            .flex_grow(Property::from_signal(pane_layout, |l| l.second_grow))
            .flex_shrink(Property::from_signal(pane_layout, |l| l.second_shrink))
            .flex_basis(Property::from_signal(pane_layout, |l| l.second_basis))
            .visibility(Property::from_signal(pane_layout, |l| {
                Visibility::from(!l.collapsed_second)
            }))
            .bg(Property::from_signal(visual, |v| {
                Background::from(v.second_bg.clone())
            }))
            .flex()
            .flex_col()
            .items_stretch()
            .child(self.second);

        let handle_hovered = cx.signal(false);
        let handle_dragging = cx.signal(false);
        let handle_focused = cx.signal(false);
        let disabled_prop = self.disabled;
        let disabled_sig = cx
            .derived(move |r| Ok(r.read_prop(&disabled_prop)?))
            .expect("split_pane disabled");

        let bar_thickness = cx
            .derived(move |r| {
                let vis = r.read(visual)?;
                let active = *r.read(handle_hovered)?
                    || *r.read(handle_dragging)?
                    || *r.read(handle_focused)?;
                Ok(Length::from(px(if active && !*r.read(disabled_sig)? {
                    vis.handle_active_thickness
                } else {
                    vis.handle_thickness
                })))
            })
            .expect("split_pane bar thickness");

        let bar_bg = cx
            .derived(move |r| {
                let vis = r.read(visual)?;
                Ok(if *r.read(disabled_sig)? {
                    vis.handle_rest_bg
                } else if *r.read(handle_dragging)? {
                    vis.handle_pressed_bg
                } else if *r.read(handle_hovered)? {
                    vis.handle_hover_bg
                } else if *r.read(handle_focused)? {
                    vis.handle_focus_bg
                } else {
                    vis.handle_rest_bg
                })
            })
            .expect("split_pane bar bg");

        let bar_opacity = cx
            .derived(move |r| {
                Ok(if *r.read(disabled_sig)? {
                    r.read(visual)?.handle_disabled_opacity
                } else {
                    1.0
                })
            })
            .expect("split_pane bar opacity");

        let grip_bg = cx
            .derived(move |r| {
                let vis = r.read(visual)?;
                Ok(if *r.read(disabled_sig)? {
                    vis.grip_rest_bg
                } else if *r.read(handle_dragging)? {
                    vis.grip_pressed_bg
                } else if *r.read(handle_hovered)? {
                    vis.grip_hover_bg
                } else {
                    vis.grip_rest_bg
                })
            })
            .expect("split_pane grip bg");

        let show_grip = cx
            .derived(move |r| {
                let vis = r.read(visual)?;
                Ok(vis.handle_thickness >= vis.grip_thickness + 1.0)
            })
            .expect("split_pane show grip");

        let hit_size = self.handle_hit_size;
        let focus_handle = self.focus_handle.unwrap_or_default();
        let drag_state: Rc<RefCell<Option<DragState>>> = Rc::new(RefCell::new(None));
        let last_click: Rc<RefCell<Option<(Instant, Origin)>>> = Rc::new(RefCell::new(None));
        let reset_on_double_click = self.reset_on_double_click;
        let keyboard_step = self.keyboard_step.get();
        let default_label = match axis {
            SplitAxis::Horizontal => SharedString::from("Horizontal split handle"),
            SplitAxis::Vertical => SharedString::from("Vertical split handle"),
        };
        let a11y_label = self.accessible_label.unwrap_or(default_label);

        let mut bar = div()
            .bg(Property::from_signal(bar_bg, |&c| Background::from(c)))
            .opacity(Property::from_signal(bar_opacity, |&o| o))
            .outline_style(BorderStyle::Solid)
            .outline_width(Property::from_signal(handle_focused, |&f| {
                AbsoluteLength::from(px(if f { 1.0 } else { 0.0 }))
            }))
            .outline_color(Property::from_signal(visual, |v| v.handle_focus_ring))
            .flex()
            .items_center()
            .justify_center();

        bar = bar.child_when(show_grip, move || match axis {
            SplitAxis::Horizontal => div()
                .w(Property::from_signal(visual, |v| {
                    Length::from(px(v.grip_thickness))
                }))
                .h(Property::from_signal(visual, |v| {
                    Length::from(px(v.grip_length))
                }))
                .rounded(Property::from_signal(visual, |v| {
                    AbsoluteLength::from(px(v.grip_radius))
                }))
                .bg(Property::from_signal(grip_bg, |&c| Background::from(c))),
            SplitAxis::Vertical => div()
                .w(Property::from_signal(visual, |v| {
                    Length::from(px(v.grip_length))
                }))
                .h(Property::from_signal(visual, |v| {
                    Length::from(px(v.grip_thickness))
                }))
                .rounded(Property::from_signal(visual, |v| {
                    AbsoluteLength::from(px(v.grip_radius))
                }))
                .bg(Property::from_signal(grip_bg, |&c| Background::from(c))),
        });

        bar = match axis {
            SplitAxis::Horizontal => bar
                .w(Property::from_signal(bar_thickness, |&l| l))
                .h_full()
                .flex_col(),
            SplitAxis::Vertical => bar
                .w_full()
                .h(Property::from_signal(bar_thickness, |&l| l))
                .flex_row(),
        };

        let mut hit_target = div()
            .absolute()
            .flex()
            .items_center()
            .justify_center()
            .focusable()
            .track_focus(focus_handle)
            .role(Role::Slider)
            .orientation(match axis {
                SplitAxis::Horizontal => Orientation::Horizontal,
                SplitAxis::Vertical => Orientation::Vertical,
            })
            .label(a11y_label)
            .disabled(Property::from_signal(disabled_sig, |&d| d))
            .cursor(Property::from_signal(disabled_sig, move |&d| {
                if d {
                    Cursor::Default
                } else {
                    match axis {
                        SplitAxis::Horizontal => Cursor::ColResize,
                        SplitAxis::Vertical => Cursor::RowResize,
                    }
                }
            }))
            .on_hover(move |inside, cx| cx.set(handle_hovered, inside))
            .on_focus_visible(move |visible, cx| cx.set(handle_focused, visible))
            .on_pointer_down({
                let drag_state = Rc::clone(&drag_state);
                let last_click = Rc::clone(&last_click);
                let container_extent = Rc::clone(&container_extent);
                let last_expanded = Rc::clone(&last_expanded);
                let cbs = cbs.clone();
                move |event, cx| {
                    if *cx.read(disabled_sig)? || !event.is_primary_action() {
                        return Ok(());
                    }
                    let handle_t = cx.read(visual)?.handle_thickness;
                    let total = container_extent.get().max(handle_t);
                    let usable = (total - handle_t).max(0.0);
                    let coord = match axis {
                        SplitAxis::Horizontal => event.sample.position.x.get(),
                        SplitAxis::Vertical => event.sample.position.y.get(),
                    };

                    let now = Instant::now();
                    let is_double = if reset_on_double_click
                        && let Some((prev_time, prev_pos)) = *last_click.borrow()
                    {
                        now.saturating_duration_since(prev_time) <= DOUBLE_CLICK_MAX_INTERVAL
                            && (event.sample.position.x - prev_pos.x)
                                .get()
                                .hypot((event.sample.position.y - prev_pos.y).get())
                                <= DOUBLE_CLICK_MAX_DISTANCE_PX
                    } else {
                        false
                    };
                    if is_double {
                        *last_click.borrow_mut() = None;
                        *drag_state.borrow_mut() = None;
                        cx.set(handle_dragging, false)?;
                        let reset_px = default_first_px(usable, &constraints);
                        apply_split_change(
                            SplitChangeTarget::Expand(Some(reset_px)),
                            usable,
                            &constraints,
                            sigs,
                            &last_expanded,
                            &cbs,
                            cx,
                        )?;
                        return Ok(());
                    }
                    *last_click.borrow_mut() = Some((now, event.sample.position));

                    let start_first_px = current_first_px(usable, cx, sigs, &constraints);
                    *drag_state.borrow_mut() = Some(DragState {
                        start_coord: coord,
                        start_first_px,
                        start_total_px: usable,
                    });
                    cx.capture_pointer();
                    let _ = cx.focus(focus_handle);
                    cx.set(handle_dragging, true)
                }
            })
            .on_pointer_move({
                let drag_state = Rc::clone(&drag_state);
                let last_expanded = Rc::clone(&last_expanded);
                let cbs = cbs.clone();
                move |event, cx| {
                    let Some(drag) = *drag_state.borrow() else {
                        return Ok(());
                    };
                    if *cx.read(disabled_sig)? {
                        *drag_state.borrow_mut() = None;
                        return cx.set(handle_dragging, false);
                    }
                    let coord = match axis {
                        SplitAxis::Horizontal => event.sample.position.x.get(),
                        SplitAxis::Vertical => event.sample.position.y.get(),
                    };
                    let raw_first = drag.start_first_px + (coord - drag.start_coord);
                    let target = if constraints.collapsible_first
                        && raw_first < constraints.min_first * 0.5
                    {
                        SplitChangeTarget::CollapseFirst
                    } else if constraints.collapsible_second
                        && (drag.start_total_px - raw_first) < constraints.min_second * 0.5
                    {
                        SplitChangeTarget::CollapseSecond
                    } else {
                        SplitChangeTarget::Expand(Some(raw_first))
                    };
                    apply_split_change(
                        target,
                        drag.start_total_px,
                        &constraints,
                        sigs,
                        &last_expanded,
                        &cbs,
                        cx,
                    )
                }
            })
            .on_pointer_up({
                let drag_state = Rc::clone(&drag_state);
                move |_, cx| {
                    *drag_state.borrow_mut() = None;
                    cx.set(handle_dragging, false)
                }
            })
            .on_pointer_cancel({
                let drag_state = Rc::clone(&drag_state);
                move |_, cx| {
                    *drag_state.borrow_mut() = None;
                    cx.set(handle_dragging, false)
                }
            })
            .on_key_down({
                let container_extent = Rc::clone(&container_extent);
                let last_expanded = Rc::clone(&last_expanded);
                let cbs = cbs.clone();
                move |event, cx| {
                    if *cx.read(disabled_sig)? {
                        return Ok(());
                    }
                    let handle_t = cx.read(visual)?.handle_thickness;
                    let total = container_extent.get();
                    let usable = if total > handle_t {
                        total - handle_t
                    } else {
                        (cx.read(size_sig)?.get() * 2.0).max(400.0)
                    };
                    let mult = if event.modifiers.shift { 4.0 } else { 1.0 };
                    let cur_first = current_first_px(usable, cx, sigs, &constraints);
                    let delta = match (&event.key, axis) {
                        (Key::Named(NamedKey::ArrowLeft), SplitAxis::Horizontal)
                        | (Key::Named(NamedKey::ArrowUp), SplitAxis::Vertical) => {
                            Some(-(keyboard_step * mult))
                        }
                        (Key::Named(NamedKey::ArrowRight), SplitAxis::Horizontal)
                        | (Key::Named(NamedKey::ArrowDown), SplitAxis::Vertical) => {
                            Some(keyboard_step * mult)
                        }
                        _ => None,
                    };

                    if let Some(d) = delta {
                        apply_split_change(
                            SplitChangeTarget::Expand(Some(cur_first + d)),
                            usable,
                            &constraints,
                            sigs,
                            &last_expanded,
                            &cbs,
                            cx,
                        )?;
                        cx.prevent_default();
                        return Ok(());
                    }

                    match event.key {
                        Key::Named(NamedKey::Home) => {
                            let target = if constraints.collapsible_first {
                                SplitChangeTarget::CollapseFirst
                            } else {
                                SplitChangeTarget::Expand(Some(constraints.min_first))
                            };
                            apply_split_change(
                                target,
                                usable,
                                &constraints,
                                sigs,
                                &last_expanded,
                                &cbs,
                                cx,
                            )?;
                            cx.prevent_default();
                        }
                        Key::Named(NamedKey::End) => {
                            let target = if constraints.collapsible_second {
                                SplitChangeTarget::CollapseSecond
                            } else {
                                SplitChangeTarget::Expand(Some(
                                    (usable - constraints.min_second).max(0.0),
                                ))
                            };
                            apply_split_change(
                                target,
                                usable,
                                &constraints,
                                sigs,
                                &last_expanded,
                                &cbs,
                                cx,
                            )?;
                            cx.prevent_default();
                        }
                        Key::Enter | Key::Space => {
                            let collapsed =
                                *cx.read(collapsed_first_sig)? || *cx.read(collapsed_second_sig)?;
                            let target = if collapsed {
                                SplitChangeTarget::Expand(None)
                            } else if constraints.collapsible_first {
                                SplitChangeTarget::CollapseFirst
                            } else if constraints.collapsible_second {
                                SplitChangeTarget::CollapseSecond
                            } else {
                                SplitChangeTarget::Expand(Some(default_first_px(
                                    usable,
                                    &constraints,
                                )))
                            };
                            apply_split_change(
                                target,
                                usable,
                                &constraints,
                                sigs,
                                &last_expanded,
                                &cbs,
                                cx,
                            )?;
                            cx.prevent_default();
                        }
                        _ => {}
                    }
                    Ok(())
                }
            })
            .child(bar);

        hit_target = match axis {
            SplitAxis::Horizontal => hit_target
                .top(px(0.0))
                .bottom(px(0.0))
                .left(Property::from_signal(visual, move |v| {
                    Length::from(px(-((hit_size.get() - v.handle_thickness) * 0.5)))
                }))
                .w(hit_size)
                .flex_col(),
            SplitAxis::Vertical => hit_target
                .left(px(0.0))
                .right(px(0.0))
                .top(Property::from_signal(visual, move |v| {
                    Length::from(px(-((hit_size.get() - v.handle_thickness) * 0.5)))
                }))
                .h(hit_size)
                .flex_row(),
        };

        let sash_slot = match axis {
            SplitAxis::Horizontal => div()
                .relative()
                .z_index(10)
                .flex_shrink(0.0)
                .h_full()
                .w(Property::from_signal(visual, |v| {
                    Length::from(px(v.handle_thickness))
                }))
                .child(hit_target),
            SplitAxis::Vertical => div()
                .relative()
                .z_index(10)
                .flex_shrink(0.0)
                .w_full()
                .h(Property::from_signal(visual, |v| {
                    Length::from(px(v.handle_thickness))
                }))
                .child(hit_target),
        };

        let extent_ref = Rc::clone(&container_extent);
        let root = div()
            .w_full()
            .h_full()
            .flex()
            .items_stretch()
            .bg(Property::from_signal(visual, |v| {
                Background::from(v.root_bg.clone())
            }))
            .paint(move |paint_cx| {
                let extent = match axis {
                    SplitAxis::Horizontal => paint_cx.size.width.get(),
                    SplitAxis::Vertical => paint_cx.size.height.get(),
                };
                extent_ref.set(extent);
                Ok(())
            });

        let root = match axis {
            SplitAxis::Horizontal => root.flex_row(),
            SplitAxis::Vertical => root.flex_col(),
        };

        root.child(first_pane).child(sash_slot).child(second_pane)
    }
}
