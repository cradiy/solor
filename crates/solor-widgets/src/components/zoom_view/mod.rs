//! Bounded aspect-preserving viewport with pointer-anchored zoom and constrained pan.
pub mod state;

use std::rc::Rc;

use anyhow::Result;
use solor::{
    AbsoluteLength, AnyElement, Context, Div, FocusHandle, Instant, IntoElement, Length,
    ReadContext, Render, ScrollHandle, SharedString, StyleRefinement, Styled, div,
    keyboard::{Key, KeyState, NamedKey},
    percent, px,
    semantics::Role,
    style::{Background, Cursor, Property, Transform},
};
pub use state::{ZoomSnapshot, ZoomState};
use state::{clamp_pan, fitted_size};

use crate::appearance::{
    FocusRingStyle, UnstyledTheme, WidgetTheme, WidgetThemeRuntime, ZoomViewSpec, ZoomViewStyle,
    resolve_widget_theme,
};

type ZoomCallback = Rc<dyn Fn(ZoomSnapshot, &mut Context<'_>) -> Result<()>>;
type ZoomViewStyleHook = Rc<dyn Fn(&mut ZoomViewStyle, &ReadContext<'_>) -> Result<()>>;
type ZoomViewDecorator = Box<dyn FnOnce(Div, &mut Context<'_>) -> Result<AnyElement>>;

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
    theme: Option<WidgetThemeRuntime>,
    user_style: StyleRefinement,
    style_hook: Option<ZoomViewStyleHook>,
    decorator: Option<ZoomViewDecorator>,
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
            theme: None,
            user_style: StyleRefinement::default(),
            style_hook: None,
            decorator: None,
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

    /// Overrides the [`WidgetThemeRuntime`] instead of inheriting from [`crate::provide_widget_theme`].
    pub fn theme(mut self, runtime: WidgetThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Customizes the resolved [`ZoomViewStyle`].
    pub fn style_with(mut self, f: impl Fn(&mut ZoomViewStyle) + 'static) -> Self {
        self.style_hook = Some(Rc::new(move |style, _| {
            f(style);
            Ok(())
        }));
        self
    }

    /// Customizes the resolved [`ZoomViewStyle`] with reactive [`ReadContext`] access.
    pub fn style_with_cx(
        mut self,
        f: impl Fn(&mut ZoomViewStyle, &ReadContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.style_hook = Some(Rc::new(f));
        self
    }

    /// Wraps or replaces the built root [`Div`] before returning it.
    pub fn decorate(
        mut self,
        f: impl FnOnce(Div, &mut Context<'_>) -> Result<AnyElement> + 'static,
    ) -> Self {
        self.decorator = Some(Box::new(f));
        self
    }
}

impl Styled for ZoomView {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.user_style
    }
}

impl Render for ZoomView {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_widget_theme(cx, self.theme);
        let focus = FocusHandle::new();
        let focus_visible = cx.signal(false);
        let dragging = cx.signal(false);

        let variant = self.variant;
        let style_hook = self.style_hook;
        let visual = cx
            .derived(move |r| {
                let spec = ZoomViewSpec {
                    variant: variant.as_deref(),
                };
                let mut style = match runtime {
                    Some(rt) => r.read(rt.state_signal())?.theme.zoom_view_style(spec),
                    None => UnstyledTheme.zoom_view_style(spec),
                };
                if let Some(hook) = &style_hook {
                    hook(&mut style, r)?;
                }
                Ok(style)
            })
            .expect("zoom view visual");

        let active_ring = cx
            .derived(move |r| {
                if *r.read(focus_visible)? {
                    Ok(r.read(visual)?.focus_ring)
                } else {
                    Ok(FocusRingStyle::NONE)
                }
            })
            .expect("zoom view focus ring");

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

        let mut root = div()
            .w_full()
            .h_full()
            .overflow_hidden()
            .bind_base_style(visual, true, |v, s| {
                s.rounded(v.radius)
                    .border(v.border_width)
                    .border_style(v.border_style)
                    .border_color(v.border_color)
                    .bg(Background::Fixed(v.bg.clone()))
                    .opacity(v.opacity)
            })
            .outline_style(Property::from_signal(active_ring, |r| r.style))
            .outline_width(Property::from_signal(active_ring, |r| {
                AbsoluteLength::from(r.width)
            }))
            .outline_offset(Property::from_signal(active_ring, |r| {
                AbsoluteLength::from(r.offset)
            }))
            .outline_color(Property::from_signal(active_ring, |r| r.color))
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
            .on_scroll({
                let state = state.clone();
                let on_change = on_change.clone();
                move |event, cx| {
                    if !*cx.read(wheel_zoom_sig)? {
                        return cx.propagate_remaining(event.delta);
                    }
                    state.record_viewport(event.pointer.bounds());
                    let dy = event.delta.y.get();
                    if dy.is_finite() && dy != 0.0 {
                        let cur = state.zoom(cx)?;
                        let factor = (-dy * wheel_sensitivity).clamp(-2.0, 2.0).exp();
                        let next =
                            state.zoom_at(cx, cur * factor, event.pointer.sample.position)?;
                        if let Some(cb) = &on_change {
                            cb(next, cx)?;
                        }
                    }
                    Ok(())
                }
            })
            .on_pinch(move |event, cx| {
                if !*cx.read(wheel_zoom_sig)? {
                    cx.propagate();
                    return Ok(());
                }
                state.record_viewport(event.pointer.bounds());
                if (event.scale - 1.0).abs() > f32::EPSILON {
                    let cur = state.zoom(cx)?;
                    let next =
                        state.zoom_at(cx, cur * event.scale, event.pointer.sample.position)?;
                    if let Some(cb) = &on_change {
                        cb(next, cx)?;
                    }
                }
                Ok(())
            })
            .child(measure_viewport);

        root.style().refine(&self.user_style);
        if let Some(decorator) = self.decorator {
            return decorator(root, cx).unwrap_or_else(|_| div().w(px(0.0)).into_element());
        }
        root.into_element()
    }
}
