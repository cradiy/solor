//! Delayed hover and keyboard-focus hint bubble ([`Tooltip`]) anchored via viewport overlay.
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};

use anyhow::Result;
use solor::{
    AbsoluteLength, AnchorHandle, AnchorOptions, AnyElement, Context, Fill, IntoElement, Overlay,
    OverlayAlignment, OverlayPlacement, ParentElement, Pixels, ReadContext, Rgba, SharedString,
    Signal, Styled, TaskHandle, component, div,
    keyboard::{Key, NamedKey},
    px, rgb,
    semantics::Role,
    sleep,
    style::{Background, BorderStyle, BoxShadow, Property},
    text,
};

use super::shared::{
    PatchValidationCache, build_resolve_context, read_dynamic_style, resolve_material_mode,
    resolve_with_layers, resolved_color, resolved_opacity, resolved_px, resolved_shadows,
    validate_component_style,
};
use crate::{
    style::{MaterialMode, Part, StateSelector, StylePatch, WidgetStyled},
    theme::{
        MaterialPreference, ResolveContext, StyleError, ThemeRuntime, ThemeScope, resolve_runtime,
        resolve_scope_stack,
    },
};

const TOOLTIP_PARTS: &[&str] = &["shortcut"];
const FIRST_FRAME_LEAD: Duration = Duration::from_millis(16);

/// Preferred side of the target element on which a [`Tooltip`] opens.
///
/// The overlay may flip to the opposite side if viewport space is constrained.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TooltipSide {
    /// Above the wrapped target.
    #[default]
    Top,
    /// Below the wrapped target.
    Bottom,
    /// To the left of the wrapped target.
    Left,
    /// To the right of the wrapped target.
    Right,
}

impl TooltipSide {
    fn to_overlay_placement(self) -> OverlayPlacement {
        match self {
            Self::Top => OverlayPlacement::Above,
            Self::Bottom => OverlayPlacement::Below,
            Self::Left => OverlayPlacement::Left,
            Self::Right => OverlayPlacement::Right,
        }
    }
}

/// Customizable sub-part targets on a [`Tooltip`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TooltipPart {
    /// Optional trailing keyboard shortcut label rendered beside the hint text.
    Shortcut,
}

impl Part for TooltipPart {
    fn name(&self) -> &'static str {
        match self {
            Self::Shortcut => "shortcut",
        }
    }
}

/// Handle for observing or imperatively dismissing a mounted [`Tooltip`].
#[derive(Clone)]
pub struct TooltipHandle {
    visible: Signal<bool>,
    state: Rc<RefCell<Option<Rc<RefCell<TooltipState>>>>>,
}

impl TooltipHandle {
    /// Creates a detached handle bound when passed to [`Tooltip::handle`].
    pub fn new(cx: &mut Context<'_>) -> Self {
        Self {
            visible: cx.signal(false),
            state: Rc::new(RefCell::new(None)),
        }
    }

    /// Returns whether the tooltip bubble is currently visible.
    pub fn is_visible(&self, r: &ReadContext<'_>) -> Result<bool> {
        Ok(*r.read(self.visible)?)
    }

    /// Returns the reactive visibility signal for observing tooltip state outside [`ReadContext`].
    pub fn visible_signal(&self) -> Signal<bool> {
        self.visible
    }

    /// Dismisses the tooltip immediately and suppresses re-opening until hover/focus leaves.
    pub fn dismiss(&self, cx: &mut Context<'_>) -> Result<()> {
        if let Some(state) = self.state.borrow().as_ref().cloned() {
            TooltipState::dismiss(&state, cx)?;
        } else {
            cx.set(self.visible, false)?;
        }
        Ok(())
    }
}

struct TooltipState {
    visible: Signal<bool>,
    hovered: bool,
    popup_hovered: bool,
    focused: bool,
    dismissed: bool,
    pending: Option<bool>,
    timer_gen: u64,
    timer_task: Option<TaskHandle>,
    show_delay: Duration,
    hide_delay: Duration,
    text: Property<SharedString>,
    disabled: Property<bool>,
}

impl TooltipState {
    fn cancel(&mut self) {
        self.timer_gen = self.timer_gen.wrapping_add(1);
        self.pending = None;
        if let Some(task) = self.timer_task.take() {
            task.cancel();
        }
    }

    fn dismiss(state: &Rc<RefCell<Self>>, cx: &mut Context<'_>) -> Result<()> {
        let visible_sig = {
            let mut inner = state.borrow_mut();
            inner.dismissed = true;
            inner.popup_hovered = false;
            inner.cancel();
            inner.visible
        };
        if *cx.read(visible_sig)? {
            cx.set(visible_sig, false)?;
        }
        Ok(())
    }

    fn sync(state: &Rc<RefCell<Self>>, cx: &mut Context<'_>) -> Result<()> {
        let (text_prop, disabled_prop, visible_sig) = {
            let inner = state.borrow();
            (inner.text.clone(), inner.disabled.clone(), inner.visible)
        };
        let disabled = disabled_prop.read_in(cx)?;
        let empty = text_prop.read_in(cx)?.is_empty();
        let currently_visible = *cx.read(visible_sig)?;

        enum Transition {
            None,
            Immediate(bool),
            Delayed {
                wanted: bool,
                delay: Duration,
                generation: u64,
            },
        }

        let action = {
            let mut inner = state.borrow_mut();
            let interested = inner.hovered || inner.popup_hovered || inner.focused;
            if !interested {
                inner.dismissed = false;
            }
            let wanted = interested && !inner.dismissed && !disabled && !empty;
            if wanted == currently_visible {
                inner.cancel();
                Transition::None
            } else if inner.pending == Some(wanted) && !(wanted && inner.focused) {
                Transition::None
            } else {
                inner.cancel();
                let delay = if wanted && !inner.focused {
                    inner.show_delay
                } else if !wanted && !disabled && !empty {
                    inner.hide_delay
                } else {
                    Duration::ZERO
                };
                if delay.is_zero() {
                    if !wanted {
                        inner.popup_hovered = false;
                    }
                    Transition::Immediate(wanted)
                } else {
                    inner.pending = Some(wanted);
                    let generation = inner.timer_gen;
                    Transition::Delayed {
                        wanted,
                        delay,
                        generation,
                    }
                }
            }
        };

        match action {
            Transition::None => {}
            Transition::Immediate(next) => {
                if *cx.read(visible_sig)? != next {
                    cx.set(visible_sig, next)?;
                }
            }
            Transition::Delayed {
                wanted,
                delay,
                generation,
            } => {
                let weak = Rc::downgrade(state);
                let task = cx.spawn(move |async_cx| async move {
                    sleep(delay).await?;
                    let Some(strong) = weak.upgrade() else {
                        return Ok(());
                    };
                    let should_apply = {
                        let mut inner = strong.borrow_mut();
                        if inner.timer_gen != generation {
                            false
                        } else {
                            inner.pending = None;
                            inner.timer_task = None;
                            if !wanted {
                                inner.popup_hovered = false;
                            }
                            true
                        }
                    };
                    if should_apply && async_cx.read(visible_sig, |&v| v)? != wanted {
                        async_cx.set(visible_sig, wanted)?;
                    }
                    Ok(())
                });
                let mut inner = state.borrow_mut();
                if inner.timer_gen == generation && inner.pending == Some(wanted) {
                    inner.timer_task = Some(task);
                } else {
                    task.cancel();
                }
            }
        }

        Ok(())
    }
}

#[derive(Clone, PartialEq)]
struct TooltipVisual {
    padding_top: AbsoluteLength,
    padding_right: AbsoluteLength,
    padding_bottom: AbsoluteLength,
    padding_left: AbsoluteLength,
    gap: AbsoluteLength,
    radius: AbsoluteLength,
    bg: Fill,
    border_width: AbsoluteLength,
    border_style: BorderStyle,
    border_color: Rgba,
    shadows: Rc<[BoxShadow]>,
    text_color: Rgba,
    font_size: AbsoluteLength,
    font_weight: u16,
    shortcut_color: Rgba,
    shortcut_font_size: AbsoluteLength,
    shortcut_font_weight: u16,
    opacity: f32,
    animations_enabled: bool,
    #[allow(dead_code)]
    error: Option<StyleError>,
}

impl TooltipVisual {
    fn error_fallback(error: StyleError) -> Self {
        Self {
            padding_top: px(7.0).into(),
            padding_right: px(10.0).into(),
            padding_bottom: px(7.0).into(),
            padding_left: px(10.0).into(),
            gap: px(10.0).into(),
            radius: px(9.0).into(),
            bg: Fill::Solid(rgb(0xb91c1c)),
            border_width: px(1.0).into(),
            border_style: BorderStyle::Solid,
            border_color: rgb(0x7f1d1d),
            shadows: Rc::from([]),
            text_color: rgb(0xffffff),
            font_size: px(13.0).into(),
            font_weight: 400,
            shortcut_color: rgb(0xfee2e2),
            shortcut_font_size: px(12.0).into(),
            shortcut_font_weight: 400,
            opacity: 1.0,
            animations_enabled: false,
            error: Some(error),
        }
    }
}

#[derive(Clone)]
struct TooltipStyleContext {
    runtime: ThemeRuntime,
    ancestor_scopes: Rc<[ThemeScope]>,
    instance_scopes: Vec<ThemeScope>,
    variant: Option<String>,
    instance_patch: StylePatch,
    validation_cache: PatchValidationCache,
    dynamic_patch: Option<Signal<StylePatch>>,
    material_pref: MaterialPreference,
}

fn compute_tooltip_visual(
    r: &ReadContext<'_>,
    style_cx: &TooltipStyleContext,
) -> Result<TooltipVisual> {
    let state = r.read(style_cx.runtime.state_signal())?;
    let material_mode = resolve_material_mode(r, style_cx.runtime, style_cx.material_pref)?;
    let dynamic_style = read_dynamic_style(r, style_cx.dynamic_patch)?;

    let build = || -> std::result::Result<TooltipVisual, StyleError> {
        let recipe = state.styles.recipe("tooltip")?;
        let context =
            build_resolve_context(state, &style_cx.ancestor_scopes, &style_cx.instance_scopes)?;
        style_cx.validation_cache.validate(
            state.revision,
            &style_cx.instance_patch,
            &context,
            TOOLTIP_PARTS,
        )?;
        if let Some(dynamic) = dynamic_style {
            dynamic.validate(&context, TOOLTIP_PARTS)?;
        }

        let variant = style_cx.variant.as_deref();
        let states = StateSelector::default();
        let root = resolve_with_layers(
            recipe,
            variant,
            material_mode,
            None,
            &style_cx.instance_patch,
            dynamic_style,
            &context,
            &states,
            None,
        )?;
        let shortcut = resolve_with_layers(
            recipe,
            variant,
            material_mode,
            None,
            &style_cx.instance_patch,
            dynamic_style,
            &context,
            &states,
            Some("shortcut"),
        )?;

        let border_width = resolved_px(&root.border_width, 1.0);
        let border_style = root.border_style.unwrap_or(if border_width.get() > 0.0 {
            BorderStyle::Solid
        } else {
            BorderStyle::None
        });

        Ok(TooltipVisual {
            padding_top: resolved_px(&root.padding_top, 7.0).into(),
            padding_right: resolved_px(&root.padding_right, 10.0).into(),
            padding_bottom: resolved_px(&root.padding_bottom, 7.0).into(),
            padding_left: resolved_px(&root.padding_left, 10.0).into(),
            gap: resolved_px(&root.gap, 10.0).into(),
            radius: resolved_px(&root.radius, 9.0).into(),
            bg: Fill::from(resolved_color(&root.background, rgb(0xffffff))),
            border_width: border_width.into(),
            border_style,
            border_color: resolved_color(&root.border_color, Rgba::new(226, 232, 240, 255)),
            shadows: resolved_shadows(&root.shadows),
            text_color: resolved_color(&root.foreground, Rgba::new(15, 23, 42, 255)),
            font_size: resolved_px(&root.font_size, 13.0).into(),
            font_weight: root.font_weight.unwrap_or(400),
            shortcut_color: resolved_color(&shortcut.foreground, Rgba::new(100, 116, 139, 255)),
            shortcut_font_size: resolved_px(&shortcut.font_size, 12.0).into(),
            shortcut_font_weight: shortcut.font_weight.unwrap_or(400),
            opacity: resolved_opacity(&root.opacity, 1.0).clamp(0.0, 1.0),
            animations_enabled: !state.reduced_motion,
            error: None,
        })
    };

    match build() {
        Ok(visual) => Ok(visual),
        Err(error) => Ok(TooltipVisual::error_fallback(error)),
    }
}

fn eased_fade(elapsed: Duration, duration: Duration) -> f32 {
    let duration_secs = duration.as_secs_f32();
    if duration_secs <= 0.0 {
        return 1.0;
    }
    let raw_t = (elapsed.as_secs_f32() / duration_secs).clamp(0.0, 1.0);
    if raw_t >= 1.0 {
        1.0
    } else {
        1.0 - (1.0 - raw_t).powi(3)
    }
}

fn step_fade_frame(
    now: Duration,
    start_instant: Instant,
    start_time: &Cell<Option<Duration>>,
    duration: Duration,
    fade: Signal<f32>,
    cx: &mut Context<'_>,
) -> Result<()> {
    let frame_elapsed = match start_time.get() {
        Some(t) => now.saturating_sub(t).saturating_add(FIRST_FRAME_LEAD),
        None => {
            start_time.set(Some(now));
            FIRST_FRAME_LEAD
        }
    };
    let wall_elapsed = start_instant.elapsed().saturating_add(FIRST_FRAME_LEAD);
    cx.set(fade, eased_fade(frame_elapsed.max(wall_elapsed), duration))
}

/// Hover and keyboard-focus hint bubble wrapping an existing UI element.
pub struct Tooltip {
    target: AnyElement,
    text: Property<SharedString>,
    shortcut: Option<Property<SharedString>>,
    side: TooltipSide,
    gap: Pixels,
    max_width: Pixels,
    show_delay: Duration,
    hide_delay: Duration,
    transition_duration: Duration,
    disabled: Property<bool>,
    handle: Option<TooltipHandle>,
    variant: Option<String>,
    material: MaterialPreference,
    scopes: Vec<ThemeScope>,
    theme: Option<ThemeRuntime>,
    style: StylePatch,
    dynamic_style: Option<Signal<StylePatch>>,
}

impl Tooltip {
    /// Creates a tooltip displaying `text` when `target` is hovered or receives keyboard focus.
    pub fn new(text: impl Into<Property<SharedString>>, target: impl IntoElement) -> Self {
        Self {
            target: target.into_element(),
            text: text.into(),
            shortcut: None,
            side: TooltipSide::Top,
            gap: px(8.0),
            max_width: px(300.0),
            show_delay: Duration::from_millis(500),
            hide_delay: Duration::from_millis(120),
            transition_duration: Duration::from_millis(120),
            disabled: false.into(),
            handle: None,
            variant: None,
            material: MaterialPreference::Follow,
            scopes: Vec::new(),
            theme: None,
            style: StylePatch::default(),
            dynamic_style: None,
        }
    }

    /// Appends an optional trailing shortcut hint (such as `"Ctrl+S"`).
    pub fn shortcut(mut self, shortcut: impl Into<Property<SharedString>>) -> Self {
        self.shortcut = Some(shortcut.into());
        self
    }

    /// Sets the preferred side of the target on which the tooltip bubble appears.
    pub fn side(mut self, side: TooltipSide) -> Self {
        self.side = side;
        self
    }

    /// Sets spacing between the target element and the tooltip bubble (`0px` minimum).
    pub fn gap(mut self, gap: Pixels) -> Self {
        self.gap = gap.max(px(0.0));
        self
    }

    /// Sets the maximum width of the tooltip bubble (`1px` minimum, defaults to `300px`).
    pub fn max_width(mut self, width: Pixels) -> Self {
        self.max_width = width.max(px(1.0));
        self
    }

    /// Sets the pointer hover delay before showing (`500ms` by default).
    pub fn show_delay(mut self, delay: Duration) -> Self {
        self.show_delay = delay;
        self
    }

    /// Sets the delay before hiding when pointer leaves (`120ms` by default).
    pub fn hide_delay(mut self, delay: Duration) -> Self {
        self.hide_delay = delay;
        self
    }

    /// Sets the opacity fade-in duration (`120ms` by default; `Duration::ZERO` disables).
    pub fn transition_duration(mut self, duration: Duration) -> Self {
        self.transition_duration = duration;
        self
    }

    /// Suppresses the tooltip hint without disabling the wrapped target control.
    pub fn disabled(mut self, disabled: impl Into<Property<bool>>) -> Self {
        self.disabled = disabled.into();
        self
    }

    /// Attaches a [`TooltipHandle`] to inspect visibility or dismiss the tooltip imperatively.
    pub fn handle(mut self, handle: TooltipHandle) -> Self {
        self.handle = Some(handle);
        self
    }

    /// Selects a theme recipe variant name.
    pub fn variant(mut self, variant: impl Into<String>) -> Self {
        self.variant = Some(variant.into());
        self
    }

    /// Fixes the material mode for the tooltip bubble.
    pub fn material_mode(mut self, mode: MaterialMode) -> Self {
        self.material = MaterialPreference::Fixed(mode);
        self
    }

    /// Binds a reactive `Option<MaterialMode>` signal (`None` follows global material).
    pub fn material_mode_signal(mut self, signal: Signal<Option<MaterialMode>>) -> Self {
        self.material = MaterialPreference::Dynamic(signal);
        self
    }

    /// Attaches a theme scope override layer.
    pub fn scope(mut self, scope: ThemeScope) -> Self {
        self.scopes.push(scope);
        self
    }

    /// Overrides the [`ThemeRuntime`] used to resolve this tooltip's styles.
    pub fn theme(mut self, theme: ThemeRuntime) -> Self {
        self.theme = Some(theme);
        self
    }

    /// Binds a reactive [`StylePatch`] signal layered above static overrides.
    pub fn dynamic_style(mut self, style: Signal<StylePatch>) -> Self {
        self.dynamic_style = Some(style);
        self
    }

    /// Validates this tooltip's variant, part overrides, and theme token references.
    pub fn validate(
        &self,
        context: &ResolveContext<'_>,
        styles: &crate::style::ComponentStyles,
    ) -> std::result::Result<(), StyleError> {
        validate_component_style(
            context,
            styles,
            "tooltip",
            TOOLTIP_PARTS,
            &self.scopes,
            &self.style,
            self.variant.as_deref(),
        )
    }
}

impl WidgetStyled for Tooltip {
    type Part = TooltipPart;

    fn style_mut(&mut self) -> &mut StylePatch {
        &mut self.style
    }
}

impl IntoElement for Tooltip {
    fn into_element(self) -> AnyElement {
        component(move |cx| {
            let runtime = resolve_runtime(cx, self.theme);
            let ancestor_scopes = resolve_scope_stack(cx).unwrap_or_else(|| Rc::from([]));
            let style_cx = Rc::new(TooltipStyleContext {
                runtime,
                ancestor_scopes,
                instance_scopes: self.scopes,
                variant: self.variant,
                instance_patch: self.style,
                validation_cache: PatchValidationCache::default(),
                dynamic_patch: self.dynamic_style,
                material_pref: self.material,
            });

            let handle = self.handle.unwrap_or_else(|| TooltipHandle::new(cx));
            let visible_sig = handle.visible;
            let state = Rc::new(RefCell::new(TooltipState {
                visible: visible_sig,
                hovered: false,
                popup_hovered: false,
                focused: false,
                dismissed: false,
                pending: None,
                timer_gen: 0,
                timer_task: None,
                show_delay: self.show_delay,
                hide_delay: self.hide_delay,
                text: self.text.clone(),
                disabled: self.disabled.clone(),
            }));
            *handle.state.borrow_mut() = Some(Rc::clone(&state));

            let overlay_open = cx
                .derived({
                    let text_prop = self.text.clone();
                    let disabled_prop = self.disabled.clone();
                    move |r| {
                        let visible = *r.read(visible_sig)?;
                        let disabled = r.read_prop(&disabled_prop)?;
                        let empty = r.read_prop(&text_prop)?.is_empty();
                        Ok(visible && !disabled && !empty)
                    }
                })
                .expect("tooltip overlay open");

            let anchor = AnchorHandle::new();
            let max_width = self.max_width;
            let transition_duration = self.transition_duration;
            let text_prop = self.text;
            let shortcut_prop = self.shortcut;

            let popup_overlay = Overlay::new(Property::from_signal(overlay_open, |&open| open), {
                let state = Rc::clone(&state);
                let style_cx = Rc::clone(&style_cx);
                move || {
                    let state = Rc::clone(&state);
                    let style_cx = Rc::clone(&style_cx);
                    let text_prop = text_prop.clone();
                    let shortcut_prop = shortcut_prop.clone();

                    component(move |cx| {
                        let visual = cx
                            .derived({
                                let style_cx = Rc::clone(&style_cx);
                                move |r| compute_tooltip_visual(r, &style_cx)
                            })
                            .expect("tooltip visual");

                        let initial = cx.read(visual).expect("tooltip visual");
                        let animate = initial.animations_enabled && !transition_duration.is_zero();
                        let initial_fade = if animate {
                            eased_fade(FIRST_FRAME_LEAD, transition_duration)
                        } else {
                            1.0
                        };
                        let fade = cx.signal(initial_fade);
                        let fade_active = cx
                            .derived(move |r| Ok(animate && *r.read(fade)? < 1.0))
                            .expect("tooltip fade active");
                        let start_instant = Instant::now();
                        let fade_start = Rc::new(Cell::new(None));

                        let effective_opacity = cx
                            .derived(move |r| {
                                let base_opacity = r.read(visual)?.opacity;
                                let fade_t = *r.read(fade)?;
                                Ok((base_opacity * fade_t).clamp(0.0, 1.0))
                            })
                            .expect("tooltip effective opacity");

                        let mut bubble = div()
                            .role(Role::Tooltip)
                            .label(text_prop.clone())
                            .flex()
                            .flex_row()
                            .items_center()
                            .max_w(max_width)
                            .pt(Property::from_signal(visual, |v| v.padding_top))
                            .pr(Property::from_signal(visual, |v| v.padding_right))
                            .pb(Property::from_signal(visual, |v| v.padding_bottom))
                            .pl(Property::from_signal(visual, |v| v.padding_left))
                            .gap(Property::from_signal(visual, |v| v.gap))
                            .rounded(Property::from_signal(visual, |v| v.radius))
                            .bg(Property::from_signal(visual, |v| {
                                Background::Fixed(v.bg.clone())
                            }))
                            .border(Property::from_signal(visual, |v| v.border_width))
                            .border_style(Property::from_signal(visual, |v| v.border_style))
                            .border_color(Property::from_signal(visual, |v| v.border_color))
                            .shadow(Property::from_signal(visual, |v| v.shadows.clone()))
                            .opacity(Property::from_signal(effective_opacity, |&o| o))
                            .on_frame_when(fade_active, {
                                let fade_start = Rc::clone(&fade_start);
                                move |now, cx| {
                                    step_fade_frame(
                                        now,
                                        start_instant,
                                        &fade_start,
                                        transition_duration,
                                        fade,
                                        cx,
                                    )
                                }
                            })
                            .on_hover({
                                let state = Rc::clone(&state);
                                move |entered, cx| {
                                    state.borrow_mut().popup_hovered = entered;
                                    TooltipState::sync(&state, cx)
                                }
                            })
                            .child(
                                div().min_w(px(0.0)).flex_shrink(1.0).child(
                                    text(text_prop)
                                        .text_color(Property::from_signal(visual, |v| v.text_color))
                                        .text_size(Property::from_signal(visual, |v| v.font_size))
                                        .font_weight(Property::from_signal(visual, |v| {
                                            v.font_weight
                                        })),
                                ),
                            );

                        if let Some(shortcut_prop) = shortcut_prop {
                            let has_shortcut = cx
                                .derived({
                                    let shortcut_prop = shortcut_prop.clone();
                                    move |r| Ok(!r.read_prop(&shortcut_prop)?.is_empty())
                                })
                                .expect("tooltip has shortcut");
                            bubble = bubble.child_when(has_shortcut, move || {
                                div().flex_shrink(0.0).child(
                                    text(shortcut_prop.clone())
                                        .whitespace_nowrap()
                                        .text_color(Property::from_signal(visual, |v| {
                                            v.shortcut_color
                                        }))
                                        .text_size(Property::from_signal(visual, |v| {
                                            v.shortcut_font_size
                                        }))
                                        .font_weight(Property::from_signal(visual, |v| {
                                            v.shortcut_font_weight
                                        })),
                                )
                            });
                        }

                        bubble
                    })
                }
            })
            .anchored(
                anchor,
                AnchorOptions::new()
                    .placement(self.side.to_overlay_placement())
                    .alignment(OverlayAlignment::Center)
                    .gap(self.gap)
                    .viewport_padding(px(8.0))
                    .flip(true)
                    .clamp(true),
            )
            .modal(false)
            .restore_focus(false)
            .dismiss_on_escape(true)
            .dismiss_on_outside_pointer(true)
            .consume_outside_pointer(false)
            .on_dismiss({
                let state = Rc::clone(&state);
                move |cx| TooltipState::dismiss(&state, cx)
            });

            let hover_state = Rc::clone(&state);
            let focus_state = Rc::clone(&state);
            let down_state = Rc::clone(&state);
            let key_state = Rc::clone(&state);

            div()
                .relative()
                .flex()
                .items_center()
                .flex_shrink(0.0)
                .track_anchor(anchor)
                .on_hover(move |entered, cx| {
                    hover_state.borrow_mut().hovered = entered;
                    TooltipState::sync(&hover_state, cx)
                })
                .on_focus_within_visible(move |focused, cx| {
                    focus_state.borrow_mut().focused = focused;
                    TooltipState::sync(&focus_state, cx)
                })
                .on_pointer_down(move |_, cx| TooltipState::dismiss(&down_state, cx))
                .on_key_down(move |event, cx| {
                    if !event.repeat && matches!(event.key, Key::Named(NamedKey::Escape)) {
                        let has_pending_or_visible = {
                            let inner = key_state.borrow();
                            inner.pending.is_some() || *cx.read(inner.visible)?
                        };
                        if has_pending_or_visible {
                            TooltipState::dismiss(&key_state, cx)?;
                            cx.prevent_default();
                        }
                    }
                    Ok(())
                })
                .child(self.target)
                .overlay(popup_overlay)
        })
        .into_element()
    }
}
