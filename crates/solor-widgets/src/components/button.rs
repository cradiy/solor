//! Highly customizable, theme- and material-aware [`Button`] widget.
use std::{cell::Cell, rc::Rc, time::Duration};

use anyhow::Result;
use solor::{
    AbsoluteLength, AnyElement, Context, Fill, FocusHandle, IntoElement, Length, Pixels, Pressable,
    ReadContext, Render, Rgba, SharedString, Signal, Styled, Transition, TransitionProperty, div,
    layout::Size,
    percent, px, rgb,
    semantics::Role,
    style::{Background, BorderStyle, BoxShadow, Cursor, Property, Transform},
    text,
};

use super::{
    interaction::{FeedbackLayer, FeedbackSpec},
    shared::{
        PatchValidationCache, build_resolve_context, read_dynamic_style, resolve_with_layers,
    },
};
use crate::{
    icon::{IconContext, IconSource},
    style::{
        BorderMotion, ComputedStyle, ControlSize, MaterialMode, Part, Resolved, ResolvedGradient,
        State, StateSelector, StylePatch, WidgetStyled,
    },
    theme::{
        MaterialPreference, ResolveContext, StyleError, ThemeRuntime, ThemeScope, resolve_runtime,
        resolve_scope_stack,
    },
};

type PressCallback = Rc<dyn Fn(&mut Context<'_>) -> Result<()>>;
type KeyDownCallback =
    Rc<dyn Fn(&solor::keyboard::KeyEvent, &mut solor::keyboard::KeyDownContext<'_>) -> Result<()>>;

/// Sub-part selectors exposed by [`Button`] through [`WidgetStyled::part`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ButtonPart {
    /// Text label slot inside the button.
    Label,
    /// Optional monochrome icon slot inside the button.
    Icon,
}

impl Part for ButtonPart {
    fn name(&self) -> &str {
        match self {
            Self::Label => "label",
            Self::Icon => "icon",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct ButtonVisual {
    width: Length,
    height: Length,
    min_width: Length,
    min_height: Length,
    padding_top: AbsoluteLength,
    padding_right: AbsoluteLength,
    padding_bottom: AbsoluteLength,
    padding_left: AbsoluteLength,
    gap: AbsoluteLength,
    radius: AbsoluteLength,
    bg: Fill,
    fg: Rgba,
    font_size: AbsoluteLength,
    font_weight: u16,
    border_width: AbsoluteLength,
    border_style: BorderStyle,
    border_fill: Fill,
    border_flow: Option<(ResolvedGradient, f32)>,
    shadows: Rc<[BoxShadow]>,
    opacity: f32,
    transform: Rc<[Transform]>,
    outline_style: BorderStyle,
    outline_width: AbsoluteLength,
    outline_offset: AbsoluteLength,
    outline_color: Rgba,
    label_fg: Rgba,
    label_font_size: AbsoluteLength,
    label_font_weight: u16,
    icon_size: Length,
    icon_fg: Rgba,
    cursor: Cursor,
    touch_min_target: Pixels,
    animations_enabled: bool,
    feedback: FeedbackSpec,
    error: Option<StyleError>,
}

impl ButtonVisual {
    fn error_fallback(error: StyleError) -> Self {
        let fallback_bg = rgb(0xb91c1c);
        let fallback_fg = rgb(0xffffff);
        Self {
            width: Length::Auto,
            height: px(34.0).into(),
            min_width: Length::Auto,
            min_height: Length::Auto,
            padding_top: px(0.0).into(),
            padding_right: px(14.0).into(),
            padding_bottom: px(0.0).into(),
            padding_left: px(14.0).into(),
            gap: px(8.0).into(),
            radius: px(8.0).into(),
            bg: Fill::Solid(fallback_bg),
            fg: fallback_fg,
            font_size: px(14.0).into(),
            font_weight: 500,
            border_width: px(1.0).into(),
            border_style: BorderStyle::Dashed,
            border_fill: Fill::Solid(rgb(0xfecaca)),
            border_flow: None,
            shadows: Rc::from([]),
            opacity: 1.0,
            transform: Rc::from([]),
            outline_style: BorderStyle::None,
            outline_width: px(0.0).into(),
            outline_offset: px(0.0).into(),
            outline_color: Rgba::new(0, 0, 0, 0),
            label_fg: fallback_fg,
            label_font_size: px(14.0).into(),
            label_font_weight: 500,
            icon_size: px(16.0).into(),
            icon_fg: fallback_fg,
            cursor: Cursor::Default,
            touch_min_target: px(44.0),
            animations_enabled: false,
            feedback: FeedbackSpec::default(),
            error: Some(error),
        }
    }
}

fn resolved_px(prop: &Resolved<Pixels>, default: f32) -> Pixels {
    match prop {
        Resolved::Value(v) => *v,
        Resolved::Clear => px(0.0),
        Resolved::Unset => px(default),
    }
}

fn resolved_length(prop: &Resolved<Pixels>) -> Length {
    match prop {
        Resolved::Value(v) => Length::from(*v),
        Resolved::Unset | Resolved::Clear => Length::Auto,
    }
}

fn resolved_color(prop: &Resolved<Rgba>, default: Rgba) -> Rgba {
    match prop {
        Resolved::Value(c) => *c,
        Resolved::Clear => Rgba::new(0, 0, 0, 0),
        Resolved::Unset => default,
    }
}

fn has_flow_border(patch: &StylePatch) -> bool {
    if matches!(
        patch.properties.border_motion,
        Some(BorderMotion::Flow { .. })
    ) {
        return true;
    }
    patch.states.iter().any(|rule| has_flow_border(&rule.style))
}

#[allow(clippy::too_many_arguments)]
fn compute_button_visual(
    r: &ReadContext<'_>,
    runtime: ThemeRuntime,
    ancestor_scopes: &[ThemeScope],
    instance_scopes: &[ThemeScope],
    variant: Option<&str>,
    size: Option<ControlSize>,
    instance_patch: &StylePatch,
    validation_cache: &PatchValidationCache,
    dynamic_patch: Option<Signal<StylePatch>>,
    material_pref: MaterialPreference,
    disabled_prop: &Property<bool>,
    selected_prop: &Property<bool>,
    hovered: Signal<bool>,
    pressed: Signal<bool>,
    focus_visible: Signal<bool>,
    full_width: bool,
    transition_duration: Duration,
) -> anyhow::Result<ButtonVisual> {
    let state = r.read(runtime.state_signal())?;
    let disabled = r.read_prop(disabled_prop)?;
    let selected = r.read_prop(selected_prop)?;
    let is_hovered = !disabled && *r.read(hovered)?;
    let is_pressed = !disabled && *r.read(pressed)?;
    let is_focus_visible = !disabled && *r.read(focus_visible)?;

    let surface_free = matches!(variant, Some("text" | "link"));
    let material_mode = if surface_free {
        MaterialMode::Plain
    } else {
        match material_pref {
            MaterialPreference::Fixed(mode) => mode,
            MaterialPreference::Follow => *r.read(runtime.material_signal())?,
            MaterialPreference::Dynamic(sig) => match *r.read(sig)? {
                Some(mode) => mode,
                None => *r.read(runtime.material_signal())?,
            },
        }
    };

    let dynamic_style = read_dynamic_style(r, dynamic_patch)?;

    let build_visual = || -> Result<ButtonVisual, StyleError> {
        let recipe = state.styles.recipe("button")?;
        let size_layer = recipe.size(size);
        if recipe
            .parts
            .iter()
            .any(|part| part != "label" && part != "icon")
        {
            return Err(StyleError::new("button.parts", "unsupported button part"));
        }

        let context = build_resolve_context(state, ancestor_scopes, instance_scopes)?;
        let part_names = ["label", "icon"];
        validation_cache.validate(state.revision, instance_patch, &context, &part_names)?;
        if let Some(dynamic) = dynamic_style {
            dynamic.validate(&context, &part_names)?;
        }

        let mut states = StateSelector::default();
        if disabled {
            states.0.insert(State::Disabled);
        } else {
            if is_hovered {
                states.0.insert(State::Hovered);
            }
            if is_pressed {
                states.0.insert(State::Pressed);
            }
            if is_focus_visible {
                states.0.insert(State::FocusVisible);
            }
        }
        if selected {
            states.0.insert(State::Selected);
        }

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
        let icon = resolve_with_layers(
            recipe,
            variant,
            material_mode,
            size_layer,
            instance_patch,
            dynamic_style,
            &context,
            &states,
            Some("icon"),
        )?;
        Ok(materialize_visual(
            &root,
            &label,
            &icon,
            disabled,
            is_focus_visible,
            full_width,
            state.reduced_motion,
            state.touch_min_target,
            transition_duration,
        ))
    };

    Ok(match build_visual() {
        Ok(visual) => visual,
        Err(error) => {
            log::warn!("Button style error: {error}");
            ButtonVisual::error_fallback(error)
        }
    })
}

#[allow(clippy::too_many_arguments)]
fn materialize_visual(
    root: &ComputedStyle,
    label: &ComputedStyle,
    icon: &ComputedStyle,
    disabled: bool,
    focus_visible: bool,
    full_width: bool,
    reduced_motion: bool,
    touch_min_target: Pixels,
    transition_duration: Duration,
) -> ButtonVisual {
    let transparent = Rgba::new(0, 0, 0, 0);
    let animations_enabled = !reduced_motion && !transition_duration.is_zero() && !disabled;

    let bg = if let Some(gradient) = &root.background_gradient {
        Fill::Gradient(gradient.to_solor(0.0))
    } else {
        Fill::Solid(resolved_color(&root.background, transparent))
    };

    let mut border_flow = None;
    let border_fill = if let Some(gradient) = &root.border_gradient {
        if let Some(BorderMotion::Flow { seconds_per_cycle }) = root.border_motion
            && animations_enabled
            && resolved_px(&root.border_width, 0.0) > px(0.0)
        {
            border_flow = Some((gradient.clone(), seconds_per_cycle));
        }
        Fill::Gradient(gradient.to_solor(0.0))
    } else {
        Fill::Solid(resolved_color(&root.border_color, transparent))
    };

    let shadows = match &root.shadows {
        Resolved::Value(shadows) => shadows.clone(),
        Resolved::Clear | Resolved::Unset => Rc::from([]),
    };

    let fg = resolved_color(&root.foreground, Rgba::new(32, 33, 38, 255));
    let font_size = resolved_px(&root.font_size, 14.0);
    let font_weight = root.font_weight.unwrap_or(500);

    let label_fg = resolved_color(&label.foreground, fg);
    let label_font_size = resolved_px(&label.font_size, font_size.get());
    let label_font_weight = label.font_weight.unwrap_or(font_weight);

    let icon_fg = resolved_color(&icon.foreground, fg);
    let icon_size = match icon.width {
        Resolved::Value(w) => Length::from(w),
        _ => match icon.font_size {
            Resolved::Value(sz) => Length::from(sz),
            _ => Length::from(px((font_size.get() * 1.12).round().max(12.0))),
        },
    };

    let (outline_style, outline_width, outline_offset, outline_color) =
        if focus_visible && !disabled {
            let ring_color = resolved_color(&root.focus_ring_color, Rgba::new(40, 102, 199, 255));
            let ring_width = resolved_px(&root.focus_ring_width, 2.0);
            let ring_offset = resolved_px(&root.focus_ring_offset, 2.0);
            (
                BorderStyle::Solid,
                ring_width.into(),
                ring_offset.into(),
                ring_color,
            )
        } else {
            (
                BorderStyle::None,
                px(0.0).into(),
                px(0.0).into(),
                transparent,
            )
        };

    let opacity = match root.opacity {
        Resolved::Value(v) => v,
        Resolved::Clear | Resolved::Unset => 1.0,
    };

    let transform: Rc<[Transform]> = match root.scale {
        Resolved::Value(scale) if (scale - 1.0).abs() > 1e-4 && animations_enabled => {
            Rc::from([Transform::Scale(scale, scale)])
        }
        _ => Rc::from([]),
    };

    let width = if full_width {
        percent(100.0)
    } else {
        resolved_length(&root.width)
    };

    let radius: AbsoluteLength = resolved_px(&root.radius, 8.0).into();
    let state_layer_color = resolved_color(&root.state_layer_color, transparent);
    let state_layer_opacity = if disabled {
        0.0
    } else {
        match root.state_layer_opacity {
            Resolved::Value(v) => v,
            Resolved::Clear | Resolved::Unset => 0.0,
        }
    };
    let feedback = FeedbackSpec {
        color: state_layer_color,
        state_opacity: state_layer_opacity,
        ripple: if disabled { None } else { root.ripple },
        radius,
        animations_enabled,
    };

    ButtonVisual {
        width,
        height: resolved_length(&root.height),
        min_width: resolved_length(&root.min_width),
        min_height: resolved_length(&root.min_height),
        padding_top: resolved_px(&root.padding_top, 0.0).into(),
        padding_right: resolved_px(&root.padding_right, 0.0).into(),
        padding_bottom: resolved_px(&root.padding_bottom, 0.0).into(),
        padding_left: resolved_px(&root.padding_left, 0.0).into(),
        gap: resolved_px(&root.gap, 8.0).into(),
        radius,
        bg,
        fg,
        font_size: font_size.into(),
        font_weight,
        border_width: resolved_px(&root.border_width, 0.0).into(),
        border_style: root.border_style.unwrap_or(BorderStyle::Solid),
        border_fill,
        border_flow,
        shadows,
        opacity,
        transform,
        outline_style,
        outline_width,
        outline_offset,
        outline_color,
        label_fg,
        label_font_size: label_font_size.into(),
        label_font_weight,
        icon_size,
        icon_fg,
        cursor: if disabled {
            Cursor::NotAllowed
        } else {
            Cursor::Pointer
        },
        touch_min_target,
        animations_enabled,
        feedback,
        error: None,
    }
}

/// Interactive, theme- and material-aware button supporting variants, slots, sub-parts, and live style patches.
pub struct Button {
    label: Property<SharedString>,
    accessible_label: Option<Property<SharedString>>,
    on_press: Option<PressCallback>,
    on_key_down: Option<KeyDownCallback>,
    expanded: Option<Property<bool>>,
    variant: Option<String>,
    size: Option<ControlSize>,
    disabled: Property<bool>,
    selected: Property<bool>,
    full_width: bool,
    auto_focus: bool,
    focus_handle: Option<FocusHandle>,
    transition_duration: Duration,
    material: MaterialPreference,
    scopes: Vec<ThemeScope>,
    theme: Option<ThemeRuntime>,
    style: StylePatch,
    dynamic_style: Option<Signal<StylePatch>>,
    icon: Option<IconSource>,
    suffix_icon: Option<IconSource>,
    leading: Option<AnyElement>,
    trailing: Option<AnyElement>,
}

impl Button {
    /// Creates a new button displaying `label`.
    pub fn new(label: impl Into<Property<SharedString>>) -> Self {
        Self {
            label: label.into(),
            accessible_label: None,
            on_press: None,
            on_key_down: None,
            expanded: None,
            variant: None,
            size: None,
            disabled: false.into(),
            selected: false.into(),
            full_width: false,
            auto_focus: false,
            focus_handle: None,
            transition_duration: Duration::from_millis(140),
            material: MaterialPreference::Follow,
            scopes: Vec::new(),
            theme: None,
            style: StylePatch::default(),
            dynamic_style: None,
            icon: None,
            suffix_icon: None,
            leading: None,
            trailing: None,
        }
    }

    /// Sets the activation handler invoked on pointer click, Enter/Space key press, or semantic click.
    pub fn on_press(mut self, callback: impl Fn(&mut Context<'_>) -> Result<()> + 'static) -> Self {
        self.on_press = Some(Rc::new(callback));
        self
    }

    /// Selects a named recipe variant (such as `"primary"`, `"secondary"`, `"dashed"`, `"text"`, `"link"`, or `"destructive"`).
    pub fn variant(mut self, variant: impl Into<String>) -> Self {
        self.variant = Some(variant.into());
        self
    }

    /// Selects a preset control size layered between the variant recipe and instance overrides.
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = Some(size);
        self
    }

    /// Binds an explicit accessible label (recommended when rendering icon-only buttons).
    pub fn accessible_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }

    /// Controls whether the button ignores pointer, keyboard, and semantic activation.
    pub fn disabled(mut self, disabled: impl Into<Property<bool>>) -> Self {
        self.disabled = disabled.into();
        self
    }

    /// Drives [`State::Selected`] for toggleable, segmented, or filter-choice buttons.
    pub fn selected(mut self, selected: impl Into<Property<bool>>) -> Self {
        self.selected = selected.into();
        self
    }

    /// Expands the button width to fill its parent container (`100%`).
    pub fn full_width(mut self, full_width: bool) -> Self {
        self.full_width = full_width;
        self
    }

    /// Reuses an application-managed [`FocusHandle`].
    pub fn focus_handle(mut self, handle: FocusHandle) -> Self {
        self.focus_handle = Some(handle);
        self
    }

    /// Sets the property transition duration (`Duration::ZERO` disables transitions and border flow).
    pub fn transition_duration(mut self, duration: Duration) -> Self {
        self.transition_duration = duration;
        self
    }

    /// Pins this button to a fixed [`MaterialMode`], unsubscribing from global material changes.
    pub fn material_mode(mut self, mode: MaterialMode) -> Self {
        self.material = MaterialPreference::Fixed(mode);
        self
    }

    /// Binds a reactive `Option<MaterialMode>` signal (`None` follows global material, `Some` pins).
    pub fn material_mode_signal(mut self, signal: Signal<Option<MaterialMode>>) -> Self {
        self.material = MaterialPreference::Dynamic(signal);
        self
    }

    /// Pushes an instance-level [`ThemeScope`] override (repeatable; later scopes take precedence).
    pub fn scope(mut self, scope: ThemeScope) -> Self {
        self.scopes.push(scope);
        self
    }

    /// Overrides the [`ThemeRuntime`] instead of reading the nearest ancestor [`crate::provide_theme`].
    pub fn theme(mut self, runtime: ThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Attaches a live reactive [`StylePatch`] signal layered above static instance overrides.
    pub fn dynamic_style(mut self, patch: Signal<StylePatch>) -> Self {
        self.dynamic_style = Some(patch);
        self
    }

    /// Validates this button's scopes, instance style patch, and optional variant against `context`.
    pub fn validate(
        &self,
        context: &ResolveContext<'_>,
        styles: &crate::style::ComponentStyles,
    ) -> Result<(), StyleError> {
        let mut scoped = context.clone();
        for scope in &self.scopes {
            scoped = scoped.scoped(scope)?;
        }
        self.style.validate(&scoped, &["label", "icon"])?;
        if let Some(variant) = self.variant.as_deref() {
            let recipe = styles.recipe("button")?;
            if !recipe.variants.contains_key(variant) {
                return Err(StyleError::new(
                    format!("variants.{variant}"),
                    "unknown variant",
                ));
            }
        }
        Ok(())
    }

    /// Places a configurable icon before the label, styled by [`ButtonPart::Icon`].
    pub fn icon(mut self, icon: impl Into<IconSource>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Places a configurable prefix icon before the label (alias for [`Self::icon`]).
    pub fn prefix_icon(self, icon: impl Into<IconSource>) -> Self {
        self.icon(icon)
    }

    /// Places a configurable suffix icon after the label, styled by [`ButtonPart::Icon`].
    pub fn suffix_icon(mut self, icon: impl Into<IconSource>) -> Self {
        self.suffix_icon = Some(icon.into());
        self
    }

    /// Places custom element content before the icon and label.
    pub fn leading(mut self, element: impl IntoElement) -> Self {
        self.leading = Some(element.into_element());
        self
    }

    /// Places custom element content after the label.
    pub fn trailing(mut self, element: impl IntoElement) -> Self {
        self.trailing = Some(element.into_element());
        self
    }

    pub(crate) fn expanded(mut self, expanded: impl Into<Property<bool>>) -> Self {
        self.expanded = Some(expanded.into());
        self
    }

    pub(crate) fn on_key_down(
        mut self,
        handler: impl Fn(
            &solor::keyboard::KeyEvent,
            &mut solor::keyboard::KeyDownContext<'_>,
        ) -> Result<()>
        + 'static,
    ) -> Self {
        self.on_key_down = Some(Rc::new(handler));
        self
    }

    /// Requests focus for this button when its enclosing view or modal overlay mounts.
    pub fn auto_focus(mut self, enabled: bool) -> Self {
        self.auto_focus = enabled;
        self
    }
}

impl WidgetStyled for Button {
    type Part = ButtonPart;

    fn style_mut(&mut self) -> &mut StylePatch {
        &mut self.style
    }
}

impl Render for Button {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        if let Some(registry) = cx.use_context::<super::dialog::DialogDefaultActionRegistry>()
            && let Some(on_press) = &self.on_press
        {
            let priority = match self.variant.as_deref() {
                Some("primary") => 3,
                Some("destructive") => 2,
                _ => 1,
            };
            registry.register(priority, self.disabled.clone(), Rc::clone(on_press));
        }
        let runtime = resolve_runtime(cx, self.theme);
        let ancestor_scopes = resolve_scope_stack(cx).unwrap_or_else(|| Rc::from([]));
        let hovered = cx.signal(false);
        let pressed = cx.signal(false);
        let focus_visible = cx.signal(false);
        let flow_phase = cx.signal(0.0_f32);

        let variant = self.variant;
        let size = self.size;
        let instance_scopes = self.scopes;
        let instance_patch = self.style;
        let dynamic_patch = self.dynamic_style;
        let has_dynamic = dynamic_patch.is_some();
        let has_static_flow = has_flow_border(&instance_patch);
        let material_pref = self.material;
        let disabled_prop = self.disabled;
        let selected_prop = self.selected;
        let full_width = self.full_width;
        let transition_duration = self.transition_duration;
        let validation_cache = PatchValidationCache::default();

        let visual = cx
            .derived({
                let disabled_prop = disabled_prop.clone();
                let selected_prop = selected_prop.clone();
                move |r| {
                    compute_button_visual(
                        r,
                        runtime,
                        &ancestor_scopes,
                        &instance_scopes,
                        variant.as_deref(),
                        size,
                        &instance_patch,
                        &validation_cache,
                        dynamic_patch,
                        material_pref,
                        &disabled_prop,
                        &selected_prop,
                        hovered,
                        pressed,
                        focus_visible,
                        full_width,
                        transition_duration,
                    )
                }
            })
            .expect("button derived visual signal");

        let flow_active = cx
            .derived(move |r| {
                let v = r.read(visual)?;
                Ok(v.border_flow.is_some() && v.animations_enabled)
            })
            .expect("button flow active signal");

        let border_fill = cx
            .derived(move |r| {
                let v = r.read(visual)?;
                if let Some((gradient, _)) = &v.border_flow
                    && v.animations_enabled
                {
                    let phase = *r.read(flow_phase)?;
                    return Ok(Fill::Gradient(gradient.to_solor(phase)));
                }
                Ok(v.border_fill.clone())
            })
            .expect("button border fill signal");

        let initial_touch = cx
            .read(visual)
            .map(|v| v.touch_min_target)
            .unwrap_or_else(|_| px(44.0));
        let initial_reduced_motion = cx
            .read(runtime.state_signal())
            .map(|s| s.reduced_motion)
            .unwrap_or(false);
        let timing_duration = if initial_reduced_motion {
            Duration::ZERO
        } else {
            transition_duration
        };
        let timing = Transition::new(timing_duration).ease_out();
        let shape_timing = if initial_reduced_motion || timing_duration.is_zero() {
            Transition::new(Duration::ZERO)
        } else {
            Transition::spring(800.0, 0.7)
        };
        let feedback_spec = cx.derived(move |r| Ok(r.read(visual)?.feedback)).ok();
        let feedback = feedback_spec.and_then(|spec| FeedbackLayer::mount(cx, spec, pressed).ok());

        let on_press = self.on_press.unwrap_or_else(|| Rc::new(|_| Ok(())));
        let press_behavior = Pressable::new(move |cx| on_press(cx)).pressed_signal(pressed);

        let a11y_label = self.accessible_label.unwrap_or_else(|| self.label.clone());

        let icon_cx = (self.icon.is_some() || self.suffix_icon.is_some()).then(|| {
            let icon_fg = cx
                .derived(move |r| Ok(r.read(visual)?.icon_fg))
                .expect("button icon_fg");
            IconContext {
                size: Property::from_signal(visual, |v| v.icon_size),
                color: icon_fg,
            }
        });

        let mut content = div()
            .flex()
            .flex_row()
            .flex_shrink(0.0)
            .items_center()
            .justify_center()
            .gap(Property::from_signal(visual, |v| v.gap));

        if let Some(leading) = self.leading {
            content = content.child(leading);
        }

        if let (Some(icon), Some(icon_cx)) = (self.icon, icon_cx.as_ref()) {
            content = content.child(icon.render(icon_cx, cx));
        }

        let label_text = text(self.label)
            .whitespace_nowrap()
            .text_color(Property::from_signal(visual, |v| v.label_fg))
            .text_size(Property::from_signal(visual, |v| v.label_font_size))
            .font_weight(Property::from_signal(visual, |v| v.label_font_weight));
        content = content.child(label_text);

        if let (Some(suffix), Some(icon_cx)) = (self.suffix_icon, icon_cx.as_ref()) {
            content = content.child(suffix.render(icon_cx, cx));
        }

        if let Some(trailing) = self.trailing {
            content = content.child(trailing);
        }

        let mut node = div()
            .flex()
            .flex_row()
            .when(!full_width, |d| d.flex_shrink(0.0))
            .items_center()
            .justify_center()
            .w(Property::from_signal(visual, |v| v.width))
            .h(Property::from_signal(visual, |v| v.height))
            .min_w(Property::from_signal(visual, |v| v.min_width))
            .min_h(Property::from_signal(visual, |v| v.min_height))
            .pt(Property::from_signal(visual, |v| v.padding_top))
            .pr(Property::from_signal(visual, |v| v.padding_right))
            .pb(Property::from_signal(visual, |v| v.padding_bottom))
            .pl(Property::from_signal(visual, |v| v.padding_left))
            .rounded(Property::from_signal(visual, |v| v.radius))
            .bg(Property::from_signal(visual, |v| {
                Background::Fixed(v.bg.clone())
            }))
            .text_color(Property::from_signal(visual, |v| v.fg))
            .text_size(Property::from_signal(visual, |v| v.font_size))
            .font_weight(Property::from_signal(visual, |v| v.font_weight))
            .border(Property::from_signal(visual, |v| v.border_width))
            .border_style(Property::from_signal(visual, |v| v.border_style))
            .border_fill(Property::from_signal(border_fill, Clone::clone))
            .shadow(Property::from_signal(visual, |v| v.shadows.clone()))
            .opacity(Property::from_signal(visual, |v| v.opacity))
            .transform(Property::from_signal(visual, |v| v.transform.clone()))
            .outline_style(Property::from_signal(visual, |v| v.outline_style))
            .outline_width(Property::from_signal(visual, |v| v.outline_width))
            .outline_offset(Property::from_signal(visual, |v| v.outline_offset))
            .outline_color(Property::from_signal(visual, |v| v.outline_color))
            .cursor(Property::from_signal(visual, |v| v.cursor))
            .transition(
                [
                    TransitionProperty::BackgroundColor,
                    TransitionProperty::BorderColor,
                    TransitionProperty::BoxShadow,
                    TransitionProperty::Opacity,
                    TransitionProperty::OutlineColor,
                ],
                timing,
            )
            .transition(TransitionProperty::BorderRadius, shape_timing)
            .role(Role::Button)
            .label(a11y_label)
            .touch_min_size(Size {
                width: initial_touch,
                height: initial_touch,
            })
            .disabled(disabled_prop.clone())
            .tab_stop(disabled_prop.map(|d| !d));
        if let Some(expanded) = self.expanded {
            node = node.expanded(expanded);
        }
        let trigger = feedback.as_ref().map(|layer| layer.trigger);
        if let Some(layer) = feedback {
            node = layer.attach_pointer(node);
            node = layer.attach_layers(node, !initial_reduced_motion && !timing_duration.is_zero());
        }
        if self.on_key_down.is_some() || trigger.is_some() {
            let on_key_down = self.on_key_down;
            node = node.on_key_down(move |event, cx| {
                if let Some(handler) = &on_key_down {
                    handler(event, cx)?;
                }
                if let Some(trigger) = trigger
                    && !event.repeat
                    && !event.modifiers.alt
                    && !event.modifiers.control
                    && !event.modifiers.meta
                    && matches!(
                        event.key,
                        solor::keyboard::Key::Space | solor::keyboard::Key::Enter
                    )
                {
                    trigger.begin(None, cx)?;
                }
                Ok(())
            });
        }
        let mut node = node
            .pressable(press_behavior)
            .on_hover(move |entered, cx| cx.set(hovered, entered))
            .on_focus_visible(move |visible, cx| cx.set(focus_visible, visible))
            .on_blur(move |cx| cx.set(focus_visible, false))
            .child(content);

        if let Some(handle) = self.focus_handle {
            node = node.track_focus(handle);
        }
        if self.auto_focus {
            node = node.auto_focus();
        }

        if has_static_flow || has_dynamic {
            let flow_start = Rc::new(Cell::new(None::<Duration>));
            let visual_for_frame = visual;
            node = node.on_frame_when(flow_active, move |now, cx| {
                let Some((_, period)) = cx.read(visual_for_frame)?.border_flow else {
                    flow_start.set(None);
                    return Ok(());
                };
                if !period.is_finite() || period <= 0.0 {
                    return Ok(());
                }
                let origin = match flow_start.get() {
                    Some(t) => t,
                    None => {
                        flow_start.set(Some(now));
                        now
                    }
                };
                let elapsed = now.saturating_sub(origin).as_secs_f32();
                let degrees = (elapsed / period * 360.0).rem_euclid(360.0);
                cx.set(flow_phase, degrees)
            });
        }

        node
    }
}
