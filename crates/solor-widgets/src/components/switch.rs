//! Accessible, draggable, theme- and material-aware [`Switch`] toggle widget.
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

use anyhow::Result;
use solor::{
    AbsoluteLength, Context, Fill, FocusHandle, IntoElement, Length, Pixels, ReadContext, Render,
    Rgba, SharedString, Signal, Styled, Transition, TransitionProperty, div,
    keyboard::{Key, KeyState},
    layout::Size,
    pointer::PointerId,
    px, rgb,
    semantics::{Checked, Role, SemanticAction, SemanticActionKind},
    style::{Background, BorderStyle, BoxShadow, Cursor, Property},
    text,
};

use super::shared::{
    PatchValidationCache, build_resolve_context, build_state_selector, focus_ring,
    read_dynamic_style, resolve_material_mode, resolve_with_layers, resolved_color,
    resolved_opacity, resolved_px, resolved_shadows, validate_component_style,
};
use crate::{
    icon::{BuiltinIcon, IconContext, IconSource},
    style::{MaterialMode, Part, PartName, Resolved, StylePatch, WidgetStyled},
    theme::{
        ControlSize, MaterialPreference, ResolveContext, StyleError, ThemeRuntime, ThemeScope,
        resolve_runtime, resolve_scope_stack,
    },
};

type ChangeCallback = Rc<dyn Fn(bool, &mut Context<'_>) -> Result<()>>;

/// Sub-part selectors exposed by [`Switch`] through [`WidgetStyled::part`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SwitchPart {
    /// Sliding circular or pill thumb inside the switch track.
    Thumb,
    /// Optional text label displayed beside the switch track.
    Label,
}

impl Part for SwitchPart {
    fn name(&self) -> &str {
        match self {
            Self::Thumb => "thumb",
            Self::Label => "label",
        }
    }
}

/// Optional content centered inside a [`Switch`] thumb for checked or unchecked states.
#[derive(Clone, Debug)]
pub enum SwitchContent {
    /// Short text label rendered inside the thumb (such as `"ON"` or `"OFF"`).
    Text(SharedString),
    /// Vector or custom icon rendered inside the thumb.
    Icon(IconSource),
}

impl SwitchContent {
    /// Creates text content rendered inside the switch thumb.
    pub fn text(text: impl Into<SharedString>) -> Self {
        Self::Text(text.into())
    }

    /// Creates icon content rendered inside the switch thumb.
    pub fn icon(icon: impl Into<IconSource>) -> Self {
        Self::Icon(icon.into())
    }
}

impl From<SharedString> for SwitchContent {
    fn from(value: SharedString) -> Self {
        Self::Text(value)
    }
}

impl From<&'static str> for SwitchContent {
    fn from(value: &'static str) -> Self {
        Self::Text(value.into())
    }
}

impl From<String> for SwitchContent {
    fn from(value: String) -> Self {
        Self::Text(value.into())
    }
}

impl From<IconSource> for SwitchContent {
    fn from(value: IconSource) -> Self {
        Self::Icon(value)
    }
}

impl From<BuiltinIcon> for SwitchContent {
    fn from(value: BuiltinIcon) -> Self {
        Self::Icon(value.into())
    }
}

#[derive(Clone, Copy, Debug)]
struct SwitchDrag {
    pointer_id: PointerId,
    start_x: f32,
    base_pos: f32,
    travel: f32,
    dragged: bool,
}

#[derive(Clone, Copy, Debug, Default)]
struct SlideAnim {
    from: f32,
    target: f32,
    start: Option<Duration>,
}

#[derive(Clone, Debug, PartialEq)]
struct SwitchVisual {
    gap: AbsoluteLength,
    opacity: f32,
    track_width: Length,
    track_height: Length,
    track_padding_y: AbsoluteLength,
    track_padding_x: AbsoluteLength,
    track_radius: AbsoluteLength,
    track_bg: Fill,
    track_border_width: AbsoluteLength,
    track_border_style: BorderStyle,
    track_border_color: Rgba,
    track_shadows: Rc<[BoxShadow]>,
    outline_style: BorderStyle,
    outline_width: AbsoluteLength,
    outline_offset: AbsoluteLength,
    outline_color: Rgba,
    thumb_width: Length,
    thumb_height: Length,
    thumb_radius: AbsoluteLength,
    thumb_bg: Fill,
    thumb_fg: Rgba,
    thumb_font_size: AbsoluteLength,
    thumb_font_weight: u16,
    thumb_border_width: AbsoluteLength,
    thumb_border_style: BorderStyle,
    thumb_border_color: Rgba,
    thumb_shadows: Rc<[BoxShadow]>,
    thumb_left: AbsoluteLength,
    thumb_icon_size: Length,
    travel: f32,
    label_fg: Rgba,
    label_font_size: AbsoluteLength,
    label_font_weight: u16,
    cursor: Cursor,
    touch_min_target: Pixels,
    animations_enabled: bool,
}

impl SwitchVisual {
    fn error_fallback() -> Self {
        let err = rgb(0xb91c1c);
        Self {
            gap: px(8.0).into(),
            opacity: 1.0,
            track_width: px(44.0).into(),
            track_height: px(24.0).into(),
            track_padding_y: px(2.0).into(),
            track_padding_x: px(2.0).into(),
            track_radius: px(999.0).into(),
            track_bg: Fill::Solid(rgb(0xd9d9d9)),
            track_border_width: px(1.0).into(),
            track_border_style: BorderStyle::Dashed,
            track_border_color: err,
            track_shadows: Rc::from([]),
            outline_style: BorderStyle::None,
            outline_width: px(0.0).into(),
            outline_offset: px(0.0).into(),
            outline_color: Rgba::new(0, 0, 0, 0),
            thumb_width: px(18.0).into(),
            thumb_height: px(18.0).into(),
            thumb_radius: px(999.0).into(),
            thumb_bg: Fill::Solid(rgb(0xffffff)),
            thumb_fg: err,
            thumb_font_size: px(10.0).into(),
            thumb_font_weight: 600,
            thumb_border_width: px(0.0).into(),
            thumb_border_style: BorderStyle::Solid,
            thumb_border_color: Rgba::new(0, 0, 0, 0),
            thumb_shadows: Rc::from([]),
            thumb_left: px(0.0).into(),
            thumb_icon_size: px(11.0).into(),
            travel: 20.0,
            label_fg: err,
            label_font_size: px(14.0).into(),
            label_font_weight: 400,
            cursor: Cursor::Default,
            touch_min_target: px(44.0),
            animations_enabled: false,
        }
    }
}

fn switch_size_patch(size: ControlSize) -> Option<StylePatch> {
    match size {
        ControlSize::Sm => Some(
            StylePatch::default()
                .w(px(36.0))
                .h(px(20.0))
                .gap(px(6.0))
                .text_size(px(12.5))
                .part(PartName("thumb".into()), |s| s.text_size(px(9.5)))
                .part(PartName("label".into()), |s| s.text_size(px(12.5))),
        ),
        ControlSize::Md => None,
        ControlSize::Lg => Some(
            StylePatch::default()
                .w(px(52.0))
                .h(px(28.0))
                .gap(px(10.0))
                .text_size(px(15.5))
                .part(PartName("thumb".into()), |s| s.text_size(px(12.5)))
                .part(PartName("label".into()), |s| s.text_size(px(15.5))),
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn compute_switch_visual(
    r: &ReadContext<'_>,
    runtime: ThemeRuntime,
    ancestor_scopes: &[ThemeScope],
    instance_scopes: &[ThemeScope],
    variant: Option<&str>,
    size_layer: Option<&StylePatch>,
    instance_patch: &StylePatch,
    validation_cache: &PatchValidationCache,
    dynamic_patch: Option<Signal<StylePatch>>,
    material_pref: MaterialPreference,
    disabled_sig: Signal<bool>,
    is_checked_sig: Signal<bool>,
    drag_pos_sig: Signal<Option<f32>>,
    anim_pos_sig: Signal<f32>,
    hovered: Signal<bool>,
    pressed: Signal<bool>,
    focus_visible: Signal<bool>,
    transition_duration: Duration,
) -> Result<SwitchVisual> {
    let state = r.read(runtime.state_signal())?;
    let disabled = *r.read(disabled_sig)?;
    let checked = *r.read(is_checked_sig)?;
    let drag_pos = *r.read(drag_pos_sig)?;
    let anim_pos = *r.read(anim_pos_sig)?;
    let is_hovered = !disabled && *r.read(hovered)?;
    let is_pressed = !disabled && *r.read(pressed)?;
    let is_focus_visible = !disabled && *r.read(focus_visible)?;
    let material_mode = resolve_material_mode(r, runtime, material_pref)?;
    let dynamic_style = read_dynamic_style(r, dynamic_patch)?;

    let build_visual = || -> Result<SwitchVisual, StyleError> {
        let recipe = state.styles.recipe("switch")?;
        let part_names = ["thumb", "label"];
        if recipe
            .parts
            .iter()
            .any(|part| !part_names.contains(&part.as_str()))
        {
            return Err(StyleError::new("switch.parts", "unsupported switch part"));
        }

        let context = build_resolve_context(state, ancestor_scopes, instance_scopes)?;
        validation_cache.validate(state.revision, instance_patch, &context, &part_names)?;
        if let Some(dynamic) = dynamic_style {
            dynamic.validate(&context, &part_names)?;
        }

        let active_selected = match drag_pos {
            Some(pos) => pos >= 0.5,
            None => checked,
        };
        let states = build_state_selector(
            disabled,
            is_hovered,
            is_pressed,
            is_focus_visible,
            active_selected,
            false,
        );

        let root = resolve_with_layers(
            recipe,
            variant,
            material_mode,
            size_layer,
            instance_patch,
            dynamic_style,
            &context,
            &states,
            None,
        )?;
        let thumb = resolve_with_layers(
            recipe,
            variant,
            material_mode,
            size_layer,
            instance_patch,
            dynamic_style,
            &context,
            &states,
            Some("thumb"),
        )?;
        let label = resolve_with_layers(
            recipe,
            variant,
            material_mode,
            size_layer,
            instance_patch,
            dynamic_style,
            &context,
            &states,
            Some("label"),
        )?;

        let transparent = Rgba::new(0, 0, 0, 0);
        let animations_enabled =
            !state.reduced_motion && !transition_duration.is_zero() && !disabled;

        let track_w = resolved_px(&root.width, 44.0).get().max(24.0);
        let track_h = resolved_px(&root.height, 24.0).get().max(16.0);
        let border_w = resolved_px(&root.border_width, 1.0).get().max(0.0);
        let pad_x = resolved_px(&root.padding_left, 2.0).get().max(0.0);
        let pad_y = resolved_px(&root.padding_top, 2.0).get().max(0.0);
        let inner_h = (track_h - 2.0 * border_w - 2.0 * pad_y).max(8.0);
        let thumb_w = match thumb.width {
            Resolved::Value(v) => v.get().max(8.0),
            _ => inner_h,
        };
        let thumb_h = match thumb.height {
            Resolved::Value(v) => v.get().max(8.0),
            _ => inner_h,
        };
        let travel = (track_w - 2.0 * border_w - 2.0 * pad_x - thumb_w).max(0.0);

        let visual_pos = match drag_pos {
            Some(pos) => pos.clamp(0.0, 1.0),
            None if animations_enabled => anim_pos.clamp(0.0, 1.0),
            None => {
                if checked {
                    1.0
                } else {
                    0.0
                }
            }
        };

        let track_bg = if let Some(gradient) = &root.background_gradient {
            Fill::Gradient(gradient.to_solor(0.0))
        } else {
            Fill::Solid(resolved_color(&root.background, transparent))
        };
        let thumb_bg = if let Some(gradient) = &thumb.background_gradient {
            Fill::Gradient(gradient.to_solor(0.0))
        } else {
            Fill::Solid(resolved_color(
                &thumb.background,
                Rgba::new(255, 255, 255, 255),
            ))
        };

        let (outline_style, outline_width, outline_offset, outline_color) =
            focus_ring(is_focus_visible, disabled, &root.focus_ring_color);

        let root_fg = resolved_color(&root.foreground, Rgba::new(32, 33, 38, 255));
        let root_font_size = resolved_px(&root.font_size, 14.0);
        let root_font_weight = root.font_weight.unwrap_or(400);

        Ok(SwitchVisual {
            gap: resolved_px(&root.gap, 8.0).into(),
            opacity: resolved_opacity(&root.opacity, 1.0),
            track_width: px(track_w).into(),
            track_height: px(track_h).into(),
            track_padding_y: px(pad_y).into(),
            track_padding_x: px(pad_x).into(),
            track_radius: resolved_px(&root.radius, track_h * 0.5).into(),
            track_bg,
            track_border_width: px(border_w).into(),
            track_border_style: root.border_style.unwrap_or(BorderStyle::Solid),
            track_border_color: resolved_color(&root.border_color, transparent),
            track_shadows: resolved_shadows(&root.shadows),
            outline_style,
            outline_width,
            outline_offset,
            outline_color,
            thumb_width: px(thumb_w).into(),
            thumb_height: px(thumb_h).into(),
            thumb_radius: resolved_px(&thumb.radius, thumb_h * 0.5).into(),
            thumb_bg,
            thumb_fg: resolved_color(&thumb.foreground, root_fg),
            thumb_font_size: resolved_px(&thumb.font_size, 11.0).into(),
            thumb_font_weight: thumb.font_weight.unwrap_or(600),
            thumb_border_width: resolved_px(&thumb.border_width, 0.0).into(),
            thumb_border_style: thumb.border_style.unwrap_or(BorderStyle::Solid),
            thumb_border_color: resolved_color(&thumb.border_color, transparent),
            thumb_shadows: resolved_shadows(&thumb.shadows),
            thumb_left: px(travel * visual_pos).into(),
            thumb_icon_size: px((thumb_h * 0.58).max(8.0)).into(),
            travel,
            label_fg: resolved_color(&label.foreground, root_fg),
            label_font_size: resolved_px(&label.font_size, root_font_size.get()).into(),
            label_font_weight: label.font_weight.unwrap_or(root_font_weight),
            cursor: if disabled {
                Cursor::NotAllowed
            } else {
                Cursor::Pointer
            },
            touch_min_target: state.touch_min_target,
            animations_enabled,
        })
    };

    Ok(match build_visual() {
        Ok(visual) => visual,
        Err(error) => {
            log::warn!("Switch style error: {error}");
            SwitchVisual::error_fallback()
        }
    })
}

/// Interactive, draggable, theme- and material-aware toggle switch widget.
pub struct Switch {
    checked: Property<bool>,
    label: Option<Property<SharedString>>,
    label_visible: bool,
    accessible_label: Option<Property<SharedString>>,
    unchecked_content: Option<SwitchContent>,
    checked_content: Option<SwitchContent>,
    on_change: Option<ChangeCallback>,
    disabled: Property<bool>,
    variant: Option<String>,
    size: Option<ControlSize>,
    focus_handle: Option<FocusHandle>,
    transition_duration: Duration,
    material: MaterialPreference,
    scopes: Vec<ThemeScope>,
    theme: Option<ThemeRuntime>,
    style: StylePatch,
    dynamic_style: Option<Signal<StylePatch>>,
}

impl Switch {
    /// Creates a switch bound to `checked`.
    pub fn new(checked: impl Into<Property<bool>>) -> Self {
        Self {
            checked: checked.into(),
            label: None,
            label_visible: true,
            accessible_label: None,
            unchecked_content: None,
            checked_content: None,
            on_change: None,
            disabled: false.into(),
            variant: None,
            size: None,
            focus_handle: None,
            transition_duration: Duration::from_millis(140),
            material: MaterialPreference::Follow,
            scopes: Vec::new(),
            theme: None,
            style: StylePatch::default(),
            dynamic_style: None,
        }
    }

    /// Sets the callback invoked when clicking, keyboard-activating, or dragging toggles the value.
    pub fn on_change(
        mut self,
        callback: impl Fn(bool, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_change = Some(Rc::new(callback));
        self
    }

    /// Sets the label displayed alongside the switch track (and its default accessible name).
    pub fn label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Controls whether the visual label text is rendered (`true` by default).
    pub fn label_visible(mut self, visible: bool) -> Self {
        self.label_visible = visible;
        self
    }

    /// Sets an explicit accessible name for assistive technologies.
    pub fn accessible_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }

    /// Sets optional text or icon content centered inside the thumb when unchecked.
    pub fn unchecked_content(mut self, content: impl Into<SwitchContent>) -> Self {
        self.unchecked_content = Some(content.into());
        self
    }

    /// Sets optional text or icon content centered inside the thumb when checked.
    pub fn checked_content(mut self, content: impl Into<SwitchContent>) -> Self {
        self.checked_content = Some(content.into());
        self
    }

    /// Controls whether the switch ignores pointer, drag, keyboard, and semantic input.
    pub fn disabled(mut self, disabled: impl Into<Property<bool>>) -> Self {
        self.disabled = disabled.into();
        self
    }

    /// Selects a named recipe variant (such as `"invalid"`).
    pub fn variant(mut self, variant: impl Into<String>) -> Self {
        self.variant = Some(variant.into());
        self
    }

    /// Selects a preset control size (`Sm`, `Md`, or `Lg`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = Some(size);
        self
    }

    /// Reuses an application-managed [`FocusHandle`].
    pub fn focus_handle(mut self, handle: FocusHandle) -> Self {
        self.focus_handle = Some(handle);
        self
    }

    /// Sets the thumb slide and track transition duration (`Duration::ZERO` snaps immediately).
    pub fn transition_duration(mut self, duration: Duration) -> Self {
        self.transition_duration = duration;
        self
    }

    /// Pins this switch to a fixed [`MaterialMode`].
    pub fn material_mode(mut self, mode: MaterialMode) -> Self {
        self.material = MaterialPreference::Fixed(mode);
        self
    }

    /// Binds a reactive `Option<MaterialMode>` signal (`None` follows global material).
    pub fn material_mode_signal(mut self, signal: Signal<Option<MaterialMode>>) -> Self {
        self.material = MaterialPreference::Dynamic(signal);
        self
    }

    /// Pushes an instance-level [`ThemeScope`] override.
    pub fn scope(mut self, scope: ThemeScope) -> Self {
        self.scopes.push(scope);
        self
    }

    /// Overrides the [`ThemeRuntime`] instead of reading the nearest ancestor [`crate::provide_theme`].
    pub fn theme(mut self, runtime: ThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Attaches a live reactive [`StylePatch`] signal layered above static overrides.
    pub fn dynamic_style(mut self, patch: Signal<StylePatch>) -> Self {
        self.dynamic_style = Some(patch);
        self
    }

    /// Validates this switch's scopes, instance style patch, and optional variant.
    pub fn validate(
        &self,
        context: &ResolveContext<'_>,
        styles: &crate::style::ComponentStyles,
    ) -> Result<(), StyleError> {
        validate_component_style(
            context,
            styles,
            "switch",
            &["thumb", "label"],
            &self.scopes,
            &self.style,
            self.variant.as_deref(),
        )
    }
}

impl WidgetStyled for Switch {
    type Part = SwitchPart;

    fn style_mut(&mut self) -> &mut StylePatch {
        &mut self.style
    }
}

fn render_thumb_content(
    content: SwitchContent,
    visual: Signal<SwitchVisual>,
    thumb_fg: Signal<Rgba>,
    cx: &mut Context<'_>,
) -> solor::AnyElement {
    match content {
        SwitchContent::Text(label) => text(label)
            .text_color(Property::from_signal(visual, |v| v.thumb_fg))
            .text_size(Property::from_signal(visual, |v| v.thumb_font_size))
            .font_weight(Property::from_signal(visual, |v| v.thumb_font_weight))
            .into_element(),
        SwitchContent::Icon(icon) => {
            let icon_cx = IconContext {
                size: Property::from_signal(visual, |v| v.thumb_icon_size),
                color: thumb_fg,
            };
            icon.render(&icon_cx, cx)
        }
    }
}

impl Render for Switch {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_runtime(cx, self.theme);
        let ancestor_scopes = resolve_scope_stack(cx).unwrap_or_else(|| Rc::from([]));
        let hovered = cx.signal(false);
        let pressed = cx.signal(false);
        let focus_visible = cx.signal(false);
        let drag_pos = cx.signal(None::<f32>);

        let checked_prop = self.checked;
        let is_checked = cx
            .derived({
                let checked_prop = checked_prop.clone();
                move |r| Ok(r.read_prop(&checked_prop)?)
            })
            .expect("switch checked signal");

        let is_unchecked = cx
            .derived(move |r| Ok(!*r.read(is_checked)?))
            .expect("switch unchecked signal");

        let disabled_prop = self.disabled;
        let is_disabled = cx
            .derived({
                let disabled_prop = disabled_prop.clone();
                move |r| Ok(r.read_prop(&disabled_prop)?)
            })
            .expect("switch disabled signal");

        let initial_checked = cx.read(is_checked).copied().unwrap_or(false);
        let initial_pos = if initial_checked { 1.0_f32 } else { 0.0_f32 };
        let anim_pos = cx.signal(initial_pos);

        let variant = self.variant;
        let size_layer = self.size.and_then(switch_size_patch);
        let instance_scopes = self.scopes;
        let instance_patch = self.style;
        let dynamic_patch = self.dynamic_style;
        let material_pref = self.material;
        let transition_duration = self.transition_duration;
        let validation_cache = PatchValidationCache::default();

        let visual = cx
            .derived(move |r| {
                compute_switch_visual(
                    r,
                    runtime,
                    &ancestor_scopes,
                    &instance_scopes,
                    variant.as_deref(),
                    size_layer.as_ref(),
                    &instance_patch,
                    &validation_cache,
                    dynamic_patch,
                    material_pref,
                    is_disabled,
                    is_checked,
                    drag_pos,
                    anim_pos,
                    hovered,
                    pressed,
                    focus_visible,
                    transition_duration,
                )
            })
            .expect("switch derived visual signal");

        let anim_needs_tick = cx
            .derived(move |r| {
                let v = r.read(visual)?;
                if !v.animations_enabled || r.read(drag_pos)?.is_some() {
                    return Ok(false);
                }
                let target = if *r.read(is_checked)? { 1.0 } else { 0.0 };
                Ok((*r.read(anim_pos)? - target).abs() > 1e-3)
            })
            .expect("switch anim tick signal");

        let initial_reduced_motion = cx
            .read(runtime.state_signal())
            .map(|s| s.reduced_motion)
            .unwrap_or(false);
        let initial_touch = cx
            .read(visual)
            .map(|v| v.touch_min_target)
            .unwrap_or_else(|_| px(44.0));
        let timing_duration = if initial_reduced_motion {
            Duration::ZERO
        } else {
            transition_duration
        };
        let timing = Transition::new(timing_duration).ease_out();

        let thumb_fg = cx
            .derived(move |r| Ok(r.read(visual)?.thumb_fg))
            .expect("switch thumb_fg");

        let mut thumb = div()
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink(0.0)
            .w(Property::from_signal(visual, |v| v.thumb_width))
            .h(Property::from_signal(visual, |v| v.thumb_height))
            .ml(Property::from_signal(visual, |v| v.thumb_left))
            .rounded(Property::from_signal(visual, |v| v.thumb_radius))
            .bg(Property::from_signal(visual, |v| {
                Background::Fixed(v.thumb_bg.clone())
            }))
            .border(Property::from_signal(visual, |v| v.thumb_border_width))
            .border_style(Property::from_signal(visual, |v| v.thumb_border_style))
            .border_color(Property::from_signal(visual, |v| v.thumb_border_color))
            .shadow(Property::from_signal(visual, |v| v.thumb_shadows.clone()));

        if let Some(checked_content) = self.checked_content {
            thumb = thumb.child_when(is_checked, move || {
                let checked_content = checked_content.clone();
                solor::component(move |cx| {
                    render_thumb_content(checked_content, visual, thumb_fg, cx)
                })
            });
        }
        if let Some(unchecked_content) = self.unchecked_content {
            thumb = thumb.child_when(is_unchecked, move || {
                let unchecked_content = unchecked_content.clone();
                solor::component(move |cx| {
                    render_thumb_content(unchecked_content, visual, thumb_fg, cx)
                })
            });
        }

        let track = div()
            .flex()
            .flex_row()
            .items_center()
            .flex_shrink(0.0)
            .w(Property::from_signal(visual, |v| v.track_width))
            .h(Property::from_signal(visual, |v| v.track_height))
            .pt(Property::from_signal(visual, |v| v.track_padding_y))
            .pb(Property::from_signal(visual, |v| v.track_padding_y))
            .pl(Property::from_signal(visual, |v| v.track_padding_x))
            .pr(Property::from_signal(visual, |v| v.track_padding_x))
            .rounded(Property::from_signal(visual, |v| v.track_radius))
            .bg(Property::from_signal(visual, |v| {
                Background::Fixed(v.track_bg.clone())
            }))
            .border(Property::from_signal(visual, |v| v.track_border_width))
            .border_style(Property::from_signal(visual, |v| v.track_border_style))
            .border_color(Property::from_signal(visual, |v| v.track_border_color))
            .shadow(Property::from_signal(visual, |v| v.track_shadows.clone()))
            .outline_style(Property::from_signal(visual, |v| v.outline_style))
            .outline_width(Property::from_signal(visual, |v| v.outline_width))
            .outline_offset(Property::from_signal(visual, |v| v.outline_offset))
            .outline_color(Property::from_signal(visual, |v| v.outline_color))
            .transition(
                [
                    TransitionProperty::BackgroundColor,
                    TransitionProperty::BorderColor,
                    TransitionProperty::OutlineColor,
                ],
                timing,
            )
            .child(thumb);

        let on_change = self.on_change;
        let drag_state: Rc<RefCell<Option<SwitchDrag>>> = Rc::new(RefCell::new(None));
        let space_pressed = Rc::new(Cell::new(false));
        let slide_state = Rc::new(RefCell::new(SlideAnim {
            from: initial_pos,
            target: initial_pos,
            start: None,
        }));

        let a11y_label = self
            .accessible_label
            .or_else(|| self.label.clone())
            .unwrap_or_else(|| SharedString::from("").into());

        let mut node = div()
            .flex()
            .flex_row()
            .flex_shrink(0.0)
            .items_center()
            .gap(Property::from_signal(visual, |v| v.gap))
            .opacity(Property::from_signal(visual, |v| v.opacity))
            .cursor(Property::from_signal(visual, |v| v.cursor))
            .transition([TransitionProperty::Opacity], timing)
            .role(Role::Switch)
            .checked(checked_prop.map(Checked::from))
            .label(a11y_label)
            .touch_min_size(Size {
                width: initial_touch,
                height: initial_touch,
            })
            .disabled(disabled_prop.clone())
            .focusable()
            .tab_stop(disabled_prop.map(|d| !d))
            .semantic_actions([SemanticActionKind::Click])
            .on_hover(move |entered, cx| cx.set(hovered, entered))
            .on_focus_visible(move |visible, cx| cx.set(focus_visible, visible))
            .on_pointer_down({
                let drag_state = Rc::clone(&drag_state);
                move |event, cx| {
                    if !event.is_primary_action() || *cx.read(is_disabled)? {
                        return Ok(());
                    }
                    cx.capture_pointer();
                    cx.set(pressed, true)?;
                    let base_pos = if *cx.read(is_checked)? { 1.0 } else { 0.0 };
                    let travel = cx.read(visual)?.travel;
                    *drag_state.borrow_mut() = Some(SwitchDrag {
                        pointer_id: event.pointer_id(),
                        start_x: event.sample.position.x.get(),
                        base_pos,
                        travel,
                        dragged: false,
                    });
                    Ok(())
                }
            })
            .on_pointer_move({
                let drag_state = Rc::clone(&drag_state);
                move |event, cx| {
                    let mut guard = drag_state.borrow_mut();
                    let Some(drag) = guard.as_mut() else {
                        return Ok(());
                    };
                    if drag.pointer_id != event.pointer_id() {
                        return Ok(());
                    }
                    let dx = event.sample.position.x.get() - drag.start_x;
                    if !drag.dragged && dx.abs() >= 3.0 {
                        drag.dragged = true;
                    }
                    if drag.dragged {
                        let next_pos = if drag.travel > 0.0 {
                            (drag.base_pos + dx / drag.travel).clamp(0.0, 1.0)
                        } else {
                            drag.base_pos
                        };
                        drop(guard);
                        cx.set(drag_pos, Some(next_pos))?;
                    }
                    Ok(())
                }
            })
            .on_pointer_up({
                let drag_state = Rc::clone(&drag_state);
                let on_change = on_change.clone();
                move |event, cx| {
                    if !event.is_primary_action() {
                        return Ok(());
                    }
                    let maybe_drag = {
                        let mut guard = drag_state.borrow_mut();
                        if guard
                            .as_ref()
                            .is_some_and(|d| d.pointer_id == event.pointer_id())
                        {
                            guard.take()
                        } else {
                            None
                        }
                    };
                    let Some(drag) = maybe_drag else {
                        return Ok(());
                    };
                    cx.set(pressed, false)?;
                    let current = *cx.read(is_checked)?;
                    if drag.dragged {
                        let dx = event.sample.position.x.get() - drag.start_x;
                        let pos = if drag.travel > 0.0 {
                            (drag.base_pos + dx / drag.travel).clamp(0.0, 1.0)
                        } else {
                            drag.base_pos
                        };
                        cx.set(anim_pos, pos)?;
                        cx.set(drag_pos, None)?;
                        if !*cx.read(is_disabled)? {
                            let target = pos >= 0.5;
                            if target != current
                                && let Some(cb) = &on_change
                            {
                                cb(target, cx)?;
                            }
                        }
                    } else {
                        cx.set(drag_pos, None)?;
                        if !*cx.read(is_disabled)?
                            && let Some(cb) = &on_change
                        {
                            cb(!current, cx)?;
                        }
                    }
                    Ok(())
                }
            })
            .on_pointer_cancel({
                let drag_state = Rc::clone(&drag_state);
                move |pointer_id, cx| {
                    let matched = {
                        let mut guard = drag_state.borrow_mut();
                        if guard.as_ref().is_some_and(|d| d.pointer_id == pointer_id) {
                            *guard = None;
                            true
                        } else {
                            false
                        }
                    };
                    if matched {
                        cx.set(pressed, false)?;
                        cx.set(drag_pos, None)?;
                    }
                    Ok(())
                }
            })
            .on_key_down({
                let space_pressed = Rc::clone(&space_pressed);
                let on_change = on_change.clone();
                move |event, cx| {
                    if event.state != KeyState::Down
                        || event.modifiers.control
                        || event.modifiers.alt
                        || event.modifiers.meta
                        || event.modifiers.shift
                        || *cx.read(is_disabled)?
                    {
                        return Ok(());
                    }
                    if event.key == Key::Enter {
                        cx.prevent_default();
                        if !event.repeat
                            && let Some(cb) = &on_change
                        {
                            let next = !*cx.read(is_checked)?;
                            cb(next, cx)?;
                        }
                    } else if event.key == Key::Space {
                        cx.prevent_default();
                        if !event.repeat && !space_pressed.replace(true) {
                            cx.set(pressed, true)?;
                        }
                    }
                    Ok(())
                }
            })
            .on_key_up({
                let space_pressed = Rc::clone(&space_pressed);
                let on_change = on_change.clone();
                move |event, cx| {
                    if event.state == KeyState::Up
                        && event.key == Key::Space
                        && space_pressed.replace(false)
                    {
                        cx.set(pressed, false)?;
                        if !*cx.read(is_disabled)?
                            && let Some(cb) = &on_change
                        {
                            let next = !*cx.read(is_checked)?;
                            cb(next, cx)?;
                        }
                    }
                    Ok(())
                }
            })
            .on_blur({
                let drag_state = Rc::clone(&drag_state);
                let space_pressed = Rc::clone(&space_pressed);
                move |cx| {
                    *drag_state.borrow_mut() = None;
                    space_pressed.set(false);
                    cx.set(pressed, false)?;
                    cx.set(drag_pos, None)?;
                    cx.set(focus_visible, false)
                }
            })
            .on_semantic_action({
                let on_change = on_change;
                move |action, cx| {
                    if matches!(action, SemanticAction::Click) && !*cx.read(is_disabled)? {
                        if let Some(cb) = &on_change {
                            let next = !*cx.read(is_checked)?;
                            cb(next, cx)?;
                        }
                        return Ok(true);
                    }
                    Ok(false)
                }
            })
            .on_frame_when(anim_needs_tick, move |now, cx| {
                let target = if *cx.read(is_checked)? {
                    1.0_f32
                } else {
                    0.0_f32
                };
                let current = *cx.read(anim_pos)?;
                let mut slide = slide_state.borrow_mut();
                if (slide.target - target).abs() > 1e-4 || slide.start.is_none() {
                    slide.from = current;
                    slide.target = target;
                    slide.start = Some(now);
                }
                let start = slide.start.unwrap_or(now);
                let duration_secs = timing_duration.as_secs_f32();
                if duration_secs <= 0.0 {
                    slide.start = None;
                    return cx.set(anim_pos, target);
                }
                let raw_t =
                    (now.saturating_sub(start).as_secs_f32() / duration_secs).clamp(0.0, 1.0);
                let eased = 1.0 - (1.0 - raw_t) * (1.0 - raw_t);
                let next = slide.from + (target - slide.from) * eased;
                if raw_t >= 1.0 {
                    slide.start = None;
                    cx.set(anim_pos, target)
                } else {
                    cx.set(anim_pos, next)
                }
            })
            .child(track);

        if self.label_visible
            && let Some(label_prop) = self.label
        {
            node = node.child(
                text(label_prop)
                    .text_color(Property::from_signal(visual, |v| v.label_fg))
                    .text_size(Property::from_signal(visual, |v| v.label_font_size))
                    .font_weight(Property::from_signal(visual, |v| v.label_font_weight)),
            );
        }

        if let Some(handle) = self.focus_handle {
            node = node.track_focus(handle);
        }

        node
    }
}
