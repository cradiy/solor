//! Bounded aspect-preserving viewport with pointer-anchored zoom and constrained pan.
pub mod state;

use std::rc::Rc;

use anyhow::Result;
use solor::{
    AbsoluteLength, AnyElement, Context, Fill, FocusHandle, Instant, IntoElement, Length, Pixels,
    ReadContext, Render, Rgba, ScrollHandle, SharedString, Signal, Styled, div,
    keyboard::{Key, KeyState, NamedKey},
    percent, px, rgb,
    semantics::Role,
    style::{Background, BorderStyle, Cursor, Property, Transform},
};
pub use state::{ZoomSnapshot, ZoomState};
use state::{clamp_pan, fitted_size};

use super::shared::{
    PatchValidationCache, build_resolve_context, build_state_selector, focus_ring,
    read_dynamic_style, resolve_material_mode, resolve_with_layers, resolved_background,
    resolved_border_fill, resolved_opacity, resolved_px, validate_component_style,
};
use crate::{
    style::{MaterialMode, Part, StylePatch, WidgetStyled},
    theme::{
        MaterialPreference, ResolveContext, StyleError, ThemeRuntime, ThemeScope, resolve_runtime,
        resolve_scope_stack,
    },
};

type ZoomCallback = Rc<dyn Fn(ZoomSnapshot, &mut Context<'_>) -> Result<()>>;

const ZOOM_VIEW_PARTS: &[&str] = &["viewport", "content"];

/// Sub-part selectors exposed by [`ZoomView`] via [`WidgetStyled::part`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ZoomViewPart {
    /// Outer clipping viewport container (`overflow_hidden`).
    Viewport,
    /// Inner aspect-fitted content stage wrapper.
    Content,
}

impl Part for ZoomViewPart {
    fn name(&self) -> &str {
        match self {
            Self::Viewport => "viewport",
            Self::Content => "content",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct ZoomViewVisual {
    radius: Pixels,
    bg: Fill,
    border_width: Pixels,
    border_style: BorderStyle,
    border_fill: Fill,
    opacity: f32,
    outline_style: BorderStyle,
    outline_width: AbsoluteLength,
    outline_offset: AbsoluteLength,
    outline_color: Rgba,
}

impl ZoomViewVisual {
    fn error_fallback() -> Self {
        let err = rgb(0xb91c1c);
        Self {
            radius: px(12.0),
            bg: Fill::Solid(rgb(0xffffff)),
            border_width: px(1.0),
            border_style: BorderStyle::Solid,
            border_fill: Fill::Solid(err),
            opacity: 1.0,
            outline_style: BorderStyle::None,
            outline_width: px(0.0).into(),
            outline_offset: px(0.0).into(),
            outline_color: Rgba::new(0, 0, 0, 0),
        }
    }
}

#[derive(Clone)]
struct ZoomViewConfig {
    runtime: ThemeRuntime,
    ancestor_scopes: Rc<[ThemeScope]>,
    instance_scopes: Vec<ThemeScope>,
    variant: Option<String>,
    instance_patch: StylePatch,
    validation_cache: PatchValidationCache,
    dynamic_patch: Option<Signal<StylePatch>>,
    material_pref: MaterialPreference,
}

impl ZoomViewConfig {
    fn compute_visual(&self, r: &ReadContext<'_>, focus_visible: bool) -> Result<ZoomViewVisual> {
        let state = r.read(self.runtime.state_signal())?;
        let material_mode = resolve_material_mode(r, self.runtime, self.material_pref)?;
        let dynamic_style = read_dynamic_style(r, self.dynamic_patch)?;

        let build = || -> std::result::Result<ZoomViewVisual, StyleError> {
            let recipe = state.styles.recipe("zoom_view")?;
            if recipe
                .parts
                .iter()
                .any(|part| !ZOOM_VIEW_PARTS.contains(&part.as_str()))
            {
                return Err(StyleError::new(
                    "zoom_view.parts",
                    "unsupported zoom_view part",
                ));
            }
            let context =
                build_resolve_context(state, &self.ancestor_scopes, &self.instance_scopes)?;
            self.validation_cache.validate(
                state.revision,
                &self.instance_patch,
                &context,
                ZOOM_VIEW_PARTS,
            )?;
            if let Some(dynamic) = dynamic_style {
                dynamic.validate(&context, ZOOM_VIEW_PARTS)?;
            }
            let states = build_state_selector(false, false, false, focus_visible, false, false);
            let vp = resolve_with_layers(
                recipe,
                self.variant.as_deref(),
                material_mode,
                None,
                &self.instance_patch,
                dynamic_style,
                &context,
                &states,
                Some("viewport"),
            )?;
            let (outline_style, outline_width, outline_offset, outline_color) =
                focus_ring(focus_visible, false, &vp.focus_ring_color);
            Ok(ZoomViewVisual {
                radius: resolved_px(&vp.radius, 12.0),
                bg: resolved_background(&vp, rgb(0xf3f5f8)),
                border_width: resolved_px(&vp.border_width, 1.0),
                border_style: vp.border_style.unwrap_or(BorderStyle::Solid),
                border_fill: resolved_border_fill(&vp, rgb(0xd9d9d9)),
                opacity: resolved_opacity(&vp.opacity, 1.0),
                outline_style,
                outline_width,
                outline_offset,
                outline_color,
            })
        };

        Ok(build().unwrap_or_else(|_| ZoomViewVisual::error_fallback()))
    }
}

/// Bounded fit-first viewport supporting pointer-anchored wheel zoom, double-click zoom toggle,
/// clamped panning, and keyboard shortcuts (`+`/`-`/`0`/Arrows).
pub struct ZoomView {
    state: ZoomState,
    content: AnyElement,
    wheel_zoom: Property<bool>,
    double_click_zoom: f32,
    wheel_sensitivity: f32,
    accessible_label: Property<SharedString>,
    on_change: Option<ZoomCallback>,
    variant: Option<String>,
    style: StylePatch,
    dynamic_style: Option<Signal<StylePatch>>,
    scopes: Vec<ThemeScope>,
    theme: Option<ThemeRuntime>,
    material: MaterialPreference,
}

impl ZoomView {
    /// Creates a [`ZoomView`] wrapping `content` controlled by `state`.
    pub fn new(state: ZoomState, content: impl IntoElement) -> Self {
        Self {
            state,
            content: content.into_element(),
            wheel_zoom: Property::from(true),
            double_click_zoom: 2.5,
            wheel_sensitivity: 0.0045,
            accessible_label: Property::from(SharedString::from("Zoomable viewport")),
            on_change: None,
            variant: None,
            style: StylePatch::default(),
            dynamic_style: None,
            scopes: Vec::new(),
            theme: None,
            material: MaterialPreference::Follow,
        }
    }

    /// Enables or disables wheel-to-zoom; when `false`, scroll events propagate to ancestors.
    pub fn wheel_zoom(mut self, enabled: impl Into<Property<bool>>) -> Self {
        self.wheel_zoom = enabled.into();
        self
    }

    /// Sets the target zoom multiplier toggled on double-click (`<= 1.0` disables double-click).
    pub fn double_click_zoom(mut self, zoom: f32) -> Self {
        self.double_click_zoom = zoom;
        self
    }

    /// Adjusts wheel-scroll zoom sensitivity (default `0.0045`).
    pub fn wheel_sensitivity(mut self, sensitivity: f32) -> Self {
        self.wheel_sensitivity = sensitivity.max(0.0005);
        self
    }

    /// Sets the accessibility label reported on the viewport region.
    pub fn accessible_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.accessible_label = label.into();
        self
    }

    /// Registers a callback invoked whenever pointer, wheel, or keyboard interactions change zoom/pan.
    pub fn on_change(
        mut self,
        handler: impl Fn(ZoomSnapshot, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }

    /// Selects a styled variant (`"default"` or `"plain"`).
    pub fn variant(mut self, variant: impl Into<String>) -> Self {
        self.variant = Some(variant.into());
        self
    }

    /// Overrides the active material mode.
    pub fn material_mode(mut self, mode: MaterialMode) -> Self {
        self.material = MaterialPreference::Fixed(mode);
        self
    }

    /// Binds a dynamic material mode signal.
    pub fn material_mode_signal(mut self, mode: Signal<Option<MaterialMode>>) -> Self {
        self.material = MaterialPreference::Dynamic(mode);
        self
    }

    /// Attaches a theme scope layer to this widget.
    pub fn scope(mut self, scope: impl Into<ThemeScope>) -> Self {
        self.scopes.push(scope.into());
        self
    }

    /// Pins this widget to an explicit [`ThemeRuntime`].
    pub fn theme(mut self, runtime: ThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Binds a reactive [`StylePatch`] override signal.
    pub fn dynamic_style(mut self, patch: Signal<StylePatch>) -> Self {
        self.dynamic_style = Some(patch);
        self
    }

    /// Validates this widget's variant, part overrides, and scopes against `ctx` and `styles`.
    pub fn validate(
        &self,
        ctx: &ResolveContext<'_>,
        styles: &crate::style::ComponentStyles,
    ) -> std::result::Result<(), StyleError> {
        validate_component_style(
            ctx,
            styles,
            "zoom_view",
            ZOOM_VIEW_PARTS,
            &self.scopes,
            &self.style,
            self.variant.as_deref(),
        )
    }
}

impl WidgetStyled for ZoomView {
    type Part = ZoomViewPart;

    fn style_mut(&mut self) -> &mut StylePatch {
        &mut self.style
    }
}

impl Render for ZoomView {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_runtime(cx, self.theme);
        let ancestor_scopes = resolve_scope_stack(cx).unwrap_or_else(|| Rc::from([]));

        let cfg = ZoomViewConfig {
            runtime,
            ancestor_scopes,
            instance_scopes: self.scopes,
            variant: self.variant,
            instance_patch: self.style,
            validation_cache: PatchValidationCache::default(),
            dynamic_patch: self.dynamic_style,
            material_pref: self.material,
        };

        let focus = FocusHandle::new();
        let focus_visible = cx.signal(false);
        let dragging = cx.signal(false);
        let visual = cx
            .derived({
                let cfg = cfg.clone();
                move |r| cfg.compute_visual(r, *r.read(focus_visible)?)
            })
            .expect("zoom view visual");

        let (measure_handle, metrics_sig) = ScrollHandle::with_metrics_signal(cx);
        let snap_sig = self.state.state_signal();

        let fitted_dims = cx
            .derived(move |r| {
                let metrics = *r.read(metrics_sig)?;
                let snap = *r.read(snap_sig)?;
                Ok(metrics.map(|m| fitted_size(m.viewport, snap.content_size)))
            })
            .expect("zoom view fitted size");

        let clamped_offset = cx
            .derived(move |r| {
                let snap = *r.read(snap_sig)?;
                let metrics = *r.read(metrics_sig)?;
                if snap.zoom <= 1.0 {
                    return Ok((1.0_f32, solor::layout::Origin::default()));
                }
                let pan = match metrics {
                    Some(m) => clamp_pan(
                        snap.offset,
                        snap.zoom,
                        fitted_size(m.viewport, snap.content_size),
                        m.viewport,
                    ),
                    None => snap.offset,
                };
                Ok((snap.zoom, pan))
            })
            .expect("zoom view transform parameters");

        let transform_sig = cx
            .derived(move |r| {
                let (zoom, pan) = *r.read(clamped_offset)?;
                if zoom <= 1.0 && pan.x.get() == 0.0 && pan.y.get() == 0.0 {
                    Ok(Rc::from([]))
                } else {
                    Ok(Rc::from([
                        Transform::Translate(Length::from(pan.x), Length::from(pan.y)),
                        Transform::Scale(zoom, zoom),
                    ]))
                }
            })
            .expect("zoom view transform");

        let cursor_sig = cx
            .derived(move |r| {
                let is_drag = *r.read(dragging)?;
                let (zoom, _) = *r.read(clamped_offset)?;
                Ok(if is_drag {
                    Cursor::Grabbing
                } else if zoom > 1.0 {
                    Cursor::Grab
                } else {
                    Cursor::Default
                })
            })
            .expect("zoom view cursor");

        let state = self.state;
        let on_change = self.on_change;
        let double_click_zoom = self.double_click_zoom;
        let wheel_zoom_prop = self.wheel_zoom;
        let wheel_zoom_sig = cx
            .derived(move |r| Ok(r.read_prop(&wheel_zoom_prop)?))
            .expect("zoom view wheel_zoom");
        let wheel_sensitivity = self.wheel_sensitivity;

        let content_box = div()
            .w(Property::from_signal(fitted_dims, |d| match d {
                Some(s) => Length::from(s.width),
                None => percent(100.0),
            }))
            .h(Property::from_signal(fitted_dims, |d| match d {
                Some(s) => Length::from(s.height),
                None => percent(100.0),
            }))
            .overflow_hidden()
            .child(self.content);

        let stage = div()
            .w_full()
            .h_full()
            .flex()
            .items_center()
            .justify_center()
            .transform(Property::from_signal(transform_sig, Clone::clone))
            .child(content_box);

        // Nested overflow container solely measures laid-out viewport dimensions cleanly;
        // max_offset remains (0, 0), so scroll wheel events bubble to `root.on_scroll`.
        let measure_viewport = div()
            .w_full()
            .h_full()
            .overflow_y_auto()
            .scrollbar_width(px(0.0))
            .track_scroll(&measure_handle)
            .child(stage);

        let root = div()
            .w_full()
            .h_full()
            .overflow_hidden()
            .rounded(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.radius)
            }))
            .border(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.border_width)
            }))
            .border_style(Property::from_signal(visual, |v| v.border_style))
            .border_fill(Property::from_signal(visual, |v| v.border_fill.clone()))
            .bg(Property::from_signal(visual, |v| {
                Background::Fixed(v.bg.clone())
            }))
            .opacity(Property::from_signal(visual, |v| v.opacity))
            .outline_style(Property::from_signal(visual, |v| v.outline_style))
            .outline_width(Property::from_signal(visual, |v| v.outline_width))
            .outline_offset(Property::from_signal(visual, |v| v.outline_offset))
            .outline_color(Property::from_signal(visual, |v| v.outline_color))
            .cursor(Property::from_signal(cursor_sig, |&c| c))
            .role(Role::Region)
            .label(self.accessible_label)
            .tab_stop(true)
            .track_focus(focus)
            .on_focus_visible(move |visible, cx| cx.set(focus_visible, visible))
            .paint({
                let state = state.clone();
                move |paint_cx| {
                    state.record_viewport(paint_cx.view_bounds());
                    Ok(())
                }
            })
            .on_pointer_down({
                let state = state.clone();
                let on_change = on_change.clone();
                move |event, cx| {
                    if !event.is_primary_action() {
                        return Ok(());
                    }
                    state.record_viewport(event.bounds());
                    let pos = event.sample.position;
                    if double_click_zoom > 1.0 && state.record_click_is_double(Instant::now(), pos)
                    {
                        let cur = state.zoom(cx)?;
                        let target = if cur > 1.01 { 1.0 } else { double_click_zoom };
                        let next = state.zoom_at(cx, target, pos)?;
                        if let Some(cb) = &on_change {
                            cb(next, cx)?;
                        }
                        return Ok(());
                    }
                    if state.begin_drag(event.pointer_id(), pos, cx)? {
                        cx.capture_pointer();
                        cx.set(dragging, true)?;
                    }
                    Ok(())
                }
            })
            .on_pointer_move({
                let state = state.clone();
                let on_change = on_change.clone();
                move |event, cx| {
                    if let Some(next) =
                        state.move_drag(event.pointer_id(), event.sample.position, cx)?
                        && let Some(cb) = &on_change
                    {
                        cb(next, cx)?;
                    }
                    Ok(())
                }
            })
            .on_pointer_up({
                let state = state.clone();
                move |event, cx| {
                    if event.is_primary_action() {
                        state.on_pointer_up(event.pointer_id(), event.sample.position);
                        cx.set(dragging, false)?;
                    }
                    Ok(())
                }
            })
            .on_pointer_cancel({
                let state = state.clone();
                move |_, cx| {
                    state.cancel_drag();
                    cx.set(dragging, false)
                }
            })
            .on_blur({
                let state = state.clone();
                move |cx| {
                    state.cancel_drag();
                    cx.set(dragging, false)
                }
            })
            .on_key_down({
                let state = state.clone();
                let on_change = on_change.clone();
                move |event, cx| {
                    if event.state != KeyState::Down {
                        return Ok(());
                    }
                    let step_pan = if event.modifiers.shift { 144.0 } else { 48.0 };
                    let mut changed = None;
                    match &event.key {
                        Key::Character('+' | '=') => {
                            let next = state.zoom(cx)? * 1.25;
                            changed = Some(state.zoom_to(cx, next)?);
                        }
                        Key::Character('-' | '_') => {
                            let next = state.zoom(cx)? / 1.25;
                            changed = Some(state.zoom_to(cx, next)?);
                        }
                        Key::Character('0') => {
                            changed = Some(state.reset(cx)?);
                        }
                        Key::Named(NamedKey::ArrowLeft) => {
                            if state.zoom(cx)? > 1.0 {
                                changed = Some(state.pan_by(cx, step_pan, 0.0)?);
                            }
                        }
                        Key::Named(NamedKey::ArrowRight) => {
                            if state.zoom(cx)? > 1.0 {
                                changed = Some(state.pan_by(cx, -step_pan, 0.0)?);
                            }
                        }
                        Key::Named(NamedKey::ArrowUp) => {
                            if state.zoom(cx)? > 1.0 {
                                changed = Some(state.pan_by(cx, 0.0, step_pan)?);
                            }
                        }
                        Key::Named(NamedKey::ArrowDown) if state.zoom(cx)? > 1.0 => {
                            changed = Some(state.pan_by(cx, 0.0, -step_pan)?);
                        }
                        _ => {}
                    }
                    if let Some(next) = changed {
                        cx.prevent_default();
                        if let Some(cb) = &on_change {
                            cb(next, cx)?;
                        }
                    }
                    Ok(())
                }
            })
            .on_scroll(move |event, cx| {
                if !*cx.read(wheel_zoom_sig)? {
                    return cx.propagate_remaining(event.delta);
                }
                state.record_viewport(event.pointer.bounds());
                let dy = event.delta.y.get();
                if dy.is_finite() && dy != 0.0 {
                    let cur = state.zoom(cx)?;
                    let factor = (-dy * wheel_sensitivity).clamp(-2.0, 2.0).exp();
                    let next = state.zoom_at(cx, cur * factor, event.pointer.sample.position)?;
                    if let Some(cb) = &on_change {
                        cb(next, cx)?;
                    }
                }
                Ok(())
            });

        root.child(measure_viewport)
    }
}
