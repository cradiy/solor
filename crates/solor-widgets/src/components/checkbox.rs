//! Accessible, theme- and icon-configurable [`Checkbox`] widget supporting checked,
//! unchecked, and indeterminate (`Mixed`) states.
use std::{rc::Rc, time::Duration};

use crate::{Interactive, Pressable};
use anyhow::Result;
use solor::{
    AbsoluteLength, Context, Fill, FocusHandle, IntoElement, Length, Pixels, ReadContext, Render,
    Rgba, SharedString, Signal, Styled, Transition, TransitionProperty, div,
    layout::Size,
    px, rgb,
    semantics::{Checked, Role},
    style::{Background, BorderStyle, BoxShadow, Cursor, Property},
    text,
};

use super::{
    interaction::{FeedbackLayer, FeedbackSpec},
    shared::{
        PatchValidationCache, build_resolve_context, build_state_selector, focus_ring_from,
        read_dynamic_style, resolve_with_layers, resolved_color, resolved_opacity, resolved_px,
        resolved_shadows, validate_component_style,
    },
};
use crate::{
    icon::{BuiltinIcon, IconContext, IconSource, WidgetIcons, resolve_icons},
    style::{ControlSize, Part, StylePatch, WidgetStyled},
    theme::{
        ResolveContext, StyleError, ThemeRuntime, ThemeScope, resolve_runtime, resolve_scope_stack,
    },
};

type ChangeCallback = Rc<dyn Fn(bool, &mut Context<'_>) -> Result<()>>;

/// Sub-part selectors exposed by [`Checkbox`] through [`WidgetStyled::part`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CheckboxPart {
    /// Square selection indicator box containing the check or indeterminate glyph.
    Indicator,
    /// Glyph slot rendered inside the indicator box when checked or mixed.
    Mark,
    /// Text label rendered beside the indicator box.
    Label,
}

impl Part for CheckboxPart {
    fn name(&self) -> &str {
        match self {
            Self::Indicator => "indicator",
            Self::Mark => "mark",
            Self::Label => "label",
        }
    }
}

#[derive(Clone, Copy)]
enum CheckedWriter {
    Bool(Signal<bool>),
    Checked(Signal<Checked>),
}

impl CheckedWriter {
    fn write(self, next: bool, cx: &mut Context<'_>) {
        match self {
            Self::Bool(sig) => {
                let _ = cx.set(sig, next);
            }
            Self::Checked(sig) => {
                let _ = cx.set(sig, Checked::from(next));
            }
        }
    }
}

/// Checked state binding supporting automatic two-way updates when constructed from [`Signal<bool>`] or [`Signal<Checked>`].
#[derive(Clone)]
pub struct CheckedBinding {
    prop: Property<Checked>,
    writer: Option<CheckedWriter>,
}

/// Conversions into a [`CheckedBinding`] accepted by [`Checkbox::new`].
pub trait IntoCheckedProperty {
    /// Converts `self` into a checked binding.
    fn into_checked_property(self) -> CheckedBinding;
}

impl IntoCheckedProperty for CheckedBinding {
    fn into_checked_property(self) -> CheckedBinding {
        self
    }
}

impl IntoCheckedProperty for Checked {
    fn into_checked_property(self) -> CheckedBinding {
        CheckedBinding {
            prop: Property::from(self),
            writer: None,
        }
    }
}

impl IntoCheckedProperty for bool {
    fn into_checked_property(self) -> CheckedBinding {
        CheckedBinding {
            prop: Property::from(Checked::from(self)),
            writer: None,
        }
    }
}

impl IntoCheckedProperty for Signal<Checked> {
    fn into_checked_property(self) -> CheckedBinding {
        CheckedBinding {
            prop: Property::from(self),
            writer: Some(CheckedWriter::Checked(self)),
        }
    }
}

impl IntoCheckedProperty for Signal<bool> {
    fn into_checked_property(self) -> CheckedBinding {
        CheckedBinding {
            prop: Property::from_signal(self, |value| Checked::from(*value)),
            writer: Some(CheckedWriter::Bool(self)),
        }
    }
}

impl IntoCheckedProperty for Property<Checked> {
    fn into_checked_property(self) -> CheckedBinding {
        CheckedBinding {
            prop: self,
            writer: None,
        }
    }
}

impl IntoCheckedProperty for Property<bool> {
    fn into_checked_property(self) -> CheckedBinding {
        CheckedBinding {
            prop: self.map(Checked::from),
            writer: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct CheckboxVisual {
    gap: AbsoluteLength,
    padding_top: AbsoluteLength,
    padding_bottom: AbsoluteLength,
    opacity: f32,
    indicator_width: Length,
    indicator_height: Length,
    indicator_radius: AbsoluteLength,
    indicator_bg: Fill,
    indicator_border_width: AbsoluteLength,
    indicator_border_style: BorderStyle,
    indicator_border_color: Rgba,
    indicator_shadows: Rc<[BoxShadow]>,
    outline_style: BorderStyle,
    outline_width: AbsoluteLength,
    outline_offset: AbsoluteLength,
    outline_color: Rgba,
    mark_size: Length,
    mark_fg: Rgba,
    label_fg: Rgba,
    label_font_size: AbsoluteLength,
    label_font_weight: u16,
    cursor: Cursor,
    touch_min_target: Pixels,
    feedback: FeedbackSpec,
}

impl CheckboxVisual {
    fn error_fallback() -> Self {
        let err_border = rgb(0xb91c1c);
        Self {
            gap: px(8.0).into(),
            padding_top: px(2.0).into(),
            padding_bottom: px(2.0).into(),
            opacity: 1.0,
            indicator_width: px(18.0).into(),
            indicator_height: px(18.0).into(),
            indicator_radius: px(5.0).into(),
            indicator_bg: Fill::Solid(rgb(0xffffff)),
            indicator_border_width: px(1.5).into(),
            indicator_border_style: BorderStyle::Dashed,
            indicator_border_color: err_border,
            indicator_shadows: Rc::from([]),
            outline_style: BorderStyle::None,
            outline_width: px(0.0).into(),
            outline_offset: px(0.0).into(),
            outline_color: Rgba::new(0, 0, 0, 0),
            mark_size: px(12.0).into(),
            mark_fg: rgb(0xffffff),
            label_fg: err_border,
            label_font_size: px(14.0).into(),
            label_font_weight: 400,
            cursor: Cursor::Default,
            touch_min_target: px(44.0),
            feedback: FeedbackSpec::default(),
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn compute_checkbox_visual(
    r: &ReadContext<'_>,
    runtime: ThemeRuntime,
    ancestor_scopes: &[ThemeScope],
    instance_scopes: &[ThemeScope],
    variant: Option<&str>,
    size: Option<ControlSize>,
    instance_patch: &StylePatch,
    validation_cache: &PatchValidationCache,
    dynamic_patch: Option<Signal<StylePatch>>,
    disabled_prop: &Property<bool>,
    checked_sig: Signal<Checked>,
    hovered: Signal<bool>,
    pressed: Signal<bool>,
    focus_visible: Signal<bool>,
) -> Result<CheckboxVisual> {
    let state = r.read(runtime.state_signal())?;
    let disabled = r.read_prop(disabled_prop)?;
    let checked = *r.read(checked_sig)?;
    let is_hovered = !disabled && *r.read(hovered)?;
    let is_pressed = !disabled && *r.read(pressed)?;
    let is_focus_visible = !disabled && *r.read(focus_visible)?;
    let dynamic_style = read_dynamic_style(r, dynamic_patch)?;

    let build_visual = || -> Result<CheckboxVisual, StyleError> {
        let recipe = state.styles.recipe("checkbox")?;
        let size_layer = recipe.size(size);
        let part_names = ["indicator", "mark", "label"];
        if recipe
            .parts
            .iter()
            .any(|part| !part_names.contains(&part.as_str()))
        {
            return Err(StyleError::new(
                "checkbox.parts",
                "unsupported checkbox part",
            ));
        }

        let context = build_resolve_context(state, ancestor_scopes, instance_scopes)?;
        validation_cache.validate(state.revision, instance_patch, &context, &part_names)?;
        if let Some(dynamic) = dynamic_style {
            dynamic.validate(&context, &part_names)?;
        }

        let states = build_state_selector(
            disabled,
            is_hovered,
            is_pressed,
            is_focus_visible,
            matches!(checked, Checked::Checked),
            matches!(checked, Checked::Mixed),
        );

        let root = resolve_with_layers(
            recipe,
            variant,
            size_layer,
            instance_patch,
            dynamic_style,
            &context,
            &states,
            None,
        )?;
        let indicator = resolve_with_layers(
            recipe,
            variant,
            size_layer,
            instance_patch,
            dynamic_style,
            &context,
            &states,
            Some("indicator"),
        )?;
        let mark = resolve_with_layers(
            recipe,
            variant,
            size_layer,
            instance_patch,
            dynamic_style,
            &context,
            &states,
            Some("mark"),
        )?;
        let label = resolve_with_layers(
            recipe,
            variant,
            size_layer,
            instance_patch,
            dynamic_style,
            &context,
            &states,
            Some("label"),
        )?;

        let transparent = Rgba::new(0, 0, 0, 0);
        let root_fg = resolved_color(&root.foreground, Rgba::new(32, 33, 38, 255));
        let root_font_size = resolved_px(&root.font_size, 14.0);
        let root_font_weight = root.font_weight.unwrap_or(400);

        let indicator_bg = if let Some(gradient) = &indicator.background_gradient {
            Fill::Gradient(gradient.to_solor(0.0))
        } else {
            Fill::Solid(resolved_color(&indicator.background, transparent))
        };

        let (outline_style, outline_width, outline_offset, outline_color) =
            focus_ring_from(is_focus_visible, disabled, &indicator);
        let indicator_radius: AbsoluteLength = resolved_px(&indicator.radius, 5.0).into();
        let feedback = FeedbackSpec {
            color: resolved_color(&indicator.state_layer_color, transparent),
            state_opacity: if disabled {
                0.0
            } else {
                match indicator.state_layer_opacity {
                    crate::style::Resolved::Value(v) => v,
                    crate::style::Resolved::Clear | crate::style::Resolved::Unset => 0.0,
                }
            },
            ripple: if disabled { None } else { indicator.ripple },
            radius: indicator_radius,
            animations_enabled: !state.reduced_motion,
        };

        let mark_extent = match mark.width {
            crate::style::Resolved::Value(v) => v,
            _ => match mark.font_size {
                crate::style::Resolved::Value(v) => v,
                _ => px(12.0),
            },
        };

        Ok(CheckboxVisual {
            gap: resolved_px(&root.gap, 8.0).into(),
            padding_top: resolved_px(&root.padding_top, 2.0).into(),
            padding_bottom: resolved_px(&root.padding_bottom, 2.0).into(),
            opacity: resolved_opacity(&root.opacity, 1.0),
            indicator_width: Length::from(resolved_px(&indicator.width, 18.0)),
            indicator_height: Length::from(resolved_px(&indicator.height, 18.0)),
            indicator_radius,
            indicator_bg,
            indicator_border_width: resolved_px(&indicator.border_width, 1.5).into(),
            indicator_border_style: indicator.border_style.unwrap_or(BorderStyle::Solid),
            indicator_border_color: resolved_color(&indicator.border_color, transparent),
            indicator_shadows: resolved_shadows(&indicator.shadows),
            outline_style,
            outline_width,
            outline_offset,
            outline_color,
            mark_size: Length::from(mark_extent),
            mark_fg: resolved_color(&mark.foreground, Rgba::new(255, 255, 255, 255)),
            label_fg: resolved_color(&label.foreground, root_fg),
            label_font_size: resolved_px(&label.font_size, root_font_size.get()).into(),
            label_font_weight: label.font_weight.unwrap_or(root_font_weight),
            cursor: if disabled {
                Cursor::NotAllowed
            } else {
                Cursor::Pointer
            },
            touch_min_target: state.touch_min_target,
            feedback,
        })
    };

    Ok(match build_visual() {
        Ok(visual) => visual,
        Err(error) => {
            log::warn!("Checkbox style error: {error}");
            CheckboxVisual::error_fallback()
        }
    })
}

/// Interactive, theme- and icon-configurable checkbox supporting checked, unchecked, and
/// indeterminate (`Mixed`) states.
pub struct Checkbox {
    checked: CheckedBinding,
    indeterminate: Property<bool>,
    label: Option<Property<SharedString>>,
    label_visible: bool,
    accessible_label: Option<Property<SharedString>>,
    on_change: Option<ChangeCallback>,
    disabled: Property<bool>,
    variant: Option<String>,
    size: Option<ControlSize>,
    icons: WidgetIcons,
    focus_handle: Option<FocusHandle>,
    transition_duration: Duration,
    scopes: Vec<ThemeScope>,
    theme: Option<ThemeRuntime>,
    style: StylePatch,
    dynamic_style: Option<Signal<StylePatch>>,
}

impl Checkbox {
    /// Creates a checkbox bound to `checked` (`bool`, `Checked`, or reactive signals/properties).
    pub fn new(checked: impl IntoCheckedProperty) -> Self {
        Self {
            checked: checked.into_checked_property(),
            indeterminate: false.into(),
            label: None,
            label_visible: true,
            accessible_label: None,
            on_change: None,
            disabled: false.into(),
            variant: None,
            size: None,
            icons: WidgetIcons::default(),
            focus_handle: None,
            transition_duration: Duration::from_millis(140),
            scopes: Vec::new(),
            theme: None,
            style: StylePatch::default(),
            dynamic_style: None,
        }
    }

    /// Drives [`Checked::Mixed`] when `indeterminate` evaluates to `true`.
    pub fn indeterminate(mut self, indeterminate: impl Into<Property<bool>>) -> Self {
        self.indeterminate = indeterminate.into();
        self
    }

    /// Sets the label displayed alongside the checkbox (and its default accessible name).
    pub fn label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Controls whether the visual label text is rendered (`true` by default).
    ///
    /// When `false`, [`Self::label`] is still exposed as the accessible name unless
    /// overridden by [`Self::accessible_label`].
    pub fn label_visible(mut self, visible: bool) -> Self {
        self.label_visible = visible;
        self
    }

    /// Sets an explicit accessible name for assistive technologies.
    pub fn accessible_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }

    /// Sets the callback invoked when the user activates the checkbox.
    ///
    /// Activating from `Unchecked` or `Mixed` passes `true`; activating from `Checked`
    /// passes `false`.
    pub fn on_change(
        mut self,
        callback: impl Fn(bool, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_change = Some(Rc::new(callback));
        self
    }

    /// Controls whether the checkbox ignores user interaction.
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

    /// Overrides the [`WidgetIcons`] pack resolved for this checkbox.
    pub fn icons(mut self, icons: WidgetIcons) -> Self {
        self.icons = icons;
        self
    }

    /// Overrides the checkmark icon displayed when checked.
    pub fn check_icon(mut self, icon: impl Into<IconSource>) -> Self {
        self.icons.set(BuiltinIcon::Check, icon);
        self
    }

    /// Overrides the dash icon displayed when indeterminate (`Mixed`).
    pub fn indeterminate_icon(mut self, icon: impl Into<IconSource>) -> Self {
        self.icons.set(BuiltinIcon::Minus, icon);
        self
    }

    /// Reuses an application-managed [`FocusHandle`].
    pub fn focus_handle(mut self, handle: FocusHandle) -> Self {
        self.focus_handle = Some(handle);
        self
    }

    /// Sets the visual transition duration (`Duration::ZERO` disables transitions).
    pub fn transition_duration(mut self, duration: Duration) -> Self {
        self.transition_duration = duration;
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

    /// Validates this checkbox's scopes, instance style patch, and optional variant.
    pub fn validate(
        &self,
        context: &ResolveContext<'_>,
        styles: &crate::style::ComponentStyles,
    ) -> Result<(), StyleError> {
        validate_component_style(
            context,
            styles,
            "checkbox",
            &["indicator", "mark", "label"],
            &self.scopes,
            &self.style,
            self.variant.as_deref(),
        )
    }
}

impl WidgetStyled for Checkbox {
    type Part = CheckboxPart;

    fn style_mut(&mut self) -> &mut StylePatch {
        &mut self.style
    }
}

impl Render for Checkbox {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_runtime(cx, self.theme);
        let ancestor_scopes = resolve_scope_stack(cx).unwrap_or_else(|| Rc::from([]));
        let icons = resolve_icons(cx, &self.icons);
        let check_icon = icons.resolve(BuiltinIcon::Check);
        let mixed_icon = icons.resolve(BuiltinIcon::Minus);

        let hovered = cx.signal(false);
        let pressed = cx.signal(false);
        let focus_visible = cx.signal(false);

        let CheckedBinding {
            prop: checked_prop,
            writer: checked_writer,
        } = self.checked;
        let indeterminate_prop = self.indeterminate;
        let effective_checked = cx
            .derived(move |r| {
                if r.read_prop(&indeterminate_prop)? {
                    Ok(Checked::Mixed)
                } else {
                    Ok(r.read_prop(&checked_prop)?)
                }
            })
            .expect("checkbox effective checked signal");

        let is_checked = cx
            .derived(move |r| Ok(*r.read(effective_checked)? == Checked::Checked))
            .expect("checkbox is_checked signal");
        let is_mixed = cx
            .derived(move |r| Ok(*r.read(effective_checked)? == Checked::Mixed))
            .expect("checkbox is_mixed signal");

        let variant = self.variant;
        let size = self.size;
        let instance_scopes = self.scopes;
        let instance_patch = self.style;
        let dynamic_patch = self.dynamic_style;
        let disabled_prop = self.disabled;
        let is_disabled = cx
            .derived({
                let disabled_prop = disabled_prop.clone();
                move |r| Ok(r.read_prop(&disabled_prop)?)
            })
            .expect("checkbox disabled signal");
        let transition_duration = self.transition_duration;
        let validation_cache = PatchValidationCache::default();

        let visual = cx
            .derived({
                let disabled_prop = disabled_prop.clone();
                move |r| {
                    compute_checkbox_visual(
                        r,
                        runtime,
                        &ancestor_scopes,
                        &instance_scopes,
                        variant.as_deref(),
                        size,
                        &instance_patch,
                        &validation_cache,
                        dynamic_patch,
                        &disabled_prop,
                        effective_checked,
                        hovered,
                        pressed,
                        focus_visible,
                    )
                }
            })
            .expect("checkbox derived visual signal");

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
        let feedback_spec = cx.derived(move |r| Ok(r.read(visual)?.feedback)).ok();
        let feedback = feedback_spec.and_then(|spec| FeedbackLayer::mount(cx, spec, pressed).ok());
        let trigger = feedback.as_ref().map(|layer| layer.trigger);

        let mark_fg = cx
            .derived(move |r| Ok(r.read(visual)?.mark_fg))
            .expect("checkbox mark_fg");
        let mark_icon_cx = IconContext {
            size: Property::from_signal(visual, |v| v.mark_size),
            color: mark_fg,
        };

        let mut indicator = div()
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink(0.0)
            .w(Property::from_signal(visual, |v| v.indicator_width))
            .h(Property::from_signal(visual, |v| v.indicator_height))
            .rounded(Property::from_signal(visual, |v| v.indicator_radius))
            .bg(Property::from_signal(visual, |v| {
                Background::Fixed(v.indicator_bg.clone())
            }))
            .border(Property::from_signal(visual, |v| v.indicator_border_width))
            .border_style(Property::from_signal(visual, |v| v.indicator_border_style))
            .border_color(Property::from_signal(visual, |v| v.indicator_border_color))
            .shadow(Property::from_signal(visual, |v| {
                v.indicator_shadows.clone()
            }))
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
            );
        if let Some(layer) = feedback {
            indicator = layer.attach_layers(
                indicator,
                !initial_reduced_motion && !timing_duration.is_zero(),
            );
        }
        let indicator = indicator
            .child_when(is_checked, {
                let mark_icon_cx = mark_icon_cx.clone();
                move || {
                    let check_icon = check_icon.clone();
                    let mark_icon_cx = mark_icon_cx.clone();
                    solor::component(move |cx| check_icon.render(&mark_icon_cx, cx))
                }
            })
            .child_when(is_mixed, move || {
                let mixed_icon = mixed_icon.clone();
                let mark_icon_cx = mark_icon_cx.clone();
                solor::component(move |cx| mixed_icon.render(&mark_icon_cx, cx))
            });

        let on_change = self.on_change;
        let press_behavior = Pressable::new(move |cx| {
            if *cx.read(is_disabled)? {
                return Ok(());
            }
            let current = *cx.read(effective_checked)?;
            let next = !matches!(current, Checked::Checked);
            if let Some(writer) = checked_writer {
                writer.write(next, cx);
            }
            if let Some(cb) = &on_change {
                cb(next, cx)?;
            }
            Ok(())
        })
        .pressed_signal(pressed);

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
            .pt(Property::from_signal(visual, |v| v.padding_top))
            .pb(Property::from_signal(visual, |v| v.padding_bottom))
            .opacity(Property::from_signal(visual, |v| v.opacity))
            .cursor(Property::from_signal(visual, |v| v.cursor))
            .transition([TransitionProperty::Opacity], timing)
            .role(Role::CheckBox)
            .checked(Property::from_signal(effective_checked, |c| *c))
            .label(a11y_label)
            .touch_min_size(Size {
                width: initial_touch,
                height: initial_touch,
            })
            .disabled(disabled_prop.clone())
            .tab_stop(disabled_prop.map(|d| !d))
            .pressable(press_behavior)
            .on_pointer_down(move |event, cx| {
                if event.is_primary_action()
                    && let Some(trigger) = trigger
                {
                    trigger.begin(None, cx)?;
                }
                Ok(())
            })
            .on_hover(move |entered, cx| cx.set(hovered, entered))
            .on_focus_visible(move |visible, cx| cx.set(focus_visible, visible))
            .on_blur(move |cx| cx.set(focus_visible, false))
            .child(indicator);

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
