//! Accessible, roving-focus [`RadioGroup`] and [`RadioOption`] form selection widgets.
use std::{rc::Rc, time::Duration};

use anyhow::Result;
use solor::{
    AbsoluteLength, Context, Fill, FocusHandle, IntoElement, Length, Pixels, Pressable,
    ReadContext, Render, Rgba, RovingFocus, RovingItem, RovingOrientation, SharedString, Signal,
    Styled, Transition, TransitionProperty, div,
    layout::Size,
    px, rgb,
    semantics::{Checked, Orientation, Role},
    style::{Background, BorderStyle, BoxShadow, Cursor, Property},
    text,
};

use super::{
    interaction::{FeedbackLayer, FeedbackSpec},
    shared::{
        PatchValidationCache, build_resolve_context, build_state_selector, focus_ring_from,
        read_dynamic_style, resolve_material_mode, resolve_with_layers, resolved_color,
        resolved_opacity, resolved_px, resolved_shadows, validate_component_style,
    },
};
use crate::{
    style::{ControlSize, MaterialMode, Part, StylePatch, WidgetStyled},
    theme::{
        MaterialPreference, ResolveContext, StyleError, ThemeRuntime, ThemeScope, resolve_runtime,
        resolve_scope_stack,
    },
};

type ChangeCallback = Rc<dyn Fn(SharedString, &mut Context<'_>) -> Result<()>>;

/// Sub-part selectors exposed by [`RadioGroup`] through [`WidgetStyled::part`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RadioPart {
    /// Clickable row containing a radio indicator circle and its label.
    Item,
    /// Outer circular radio indicator ring.
    Indicator,
    /// Inner filled dot shown inside the active item's indicator.
    Dot,
    /// Text label displayed beside each radio indicator.
    Label,
}

impl Part for RadioPart {
    fn name(&self) -> &str {
        match self {
            Self::Item => "item",
            Self::Indicator => "indicator",
            Self::Dot => "dot",
            Self::Label => "label",
        }
    }
}

/// Option entry displayed within a [`RadioGroup`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RadioOption {
    /// Value emitted by `on_change` and matched against the active selection.
    pub value: SharedString,
    /// Visible and accessible label for this choice.
    pub label: SharedString,
    /// Disables interaction and navigation for this individual option.
    pub disabled: bool,
}

impl RadioOption {
    /// Creates an enabled radio option with `value` and display `label`.
    pub fn new(value: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            disabled: false,
        }
    }

    /// Marks this individual option as disabled.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

#[derive(Clone)]
enum SelectionSource {
    Fixed(Option<SharedString>),
    Signal(Signal<Option<SharedString>>),
    Property(Property<Option<SharedString>>),
    ValueSignal(Signal<SharedString>),
    ValueProperty(Property<SharedString>),
}

/// Reactive optional radio selection passed to [`RadioGroup::new`].
#[derive(Clone)]
pub struct RadioSelection(SelectionSource);

impl RadioSelection {
    fn read(&self, r: &ReadContext<'_>) -> Result<Option<SharedString>> {
        match &self.0 {
            SelectionSource::Fixed(value) => Ok(value.clone()),
            SelectionSource::Signal(sig) => Ok(r.read(*sig)?.clone()),
            SelectionSource::Property(prop) => Ok(r.read_prop(prop)?),
            SelectionSource::ValueSignal(sig) => Ok(Some(r.read(*sig)?.clone())),
            SelectionSource::ValueProperty(prop) => Ok(Some(r.read_prop(prop)?)),
        }
    }
}

/// Conversions into a reactive [`RadioSelection`] accepted by [`RadioGroup::new`].
pub trait IntoRadioSelection {
    /// Converts `self` into a reactive optional selection value.
    fn into_radio_selection(self) -> RadioSelection;
}

impl IntoRadioSelection for RadioSelection {
    fn into_radio_selection(self) -> RadioSelection {
        self
    }
}

impl IntoRadioSelection for Option<SharedString> {
    fn into_radio_selection(self) -> RadioSelection {
        RadioSelection(SelectionSource::Fixed(self))
    }
}

impl IntoRadioSelection for Option<&'static str> {
    fn into_radio_selection(self) -> RadioSelection {
        RadioSelection(SelectionSource::Fixed(self.map(SharedString::from)))
    }
}

impl IntoRadioSelection for Option<String> {
    fn into_radio_selection(self) -> RadioSelection {
        RadioSelection(SelectionSource::Fixed(self.map(SharedString::from)))
    }
}

impl IntoRadioSelection for Signal<Option<SharedString>> {
    fn into_radio_selection(self) -> RadioSelection {
        RadioSelection(SelectionSource::Signal(self))
    }
}

impl IntoRadioSelection for Property<Option<SharedString>> {
    fn into_radio_selection(self) -> RadioSelection {
        RadioSelection(SelectionSource::Property(self))
    }
}

impl IntoRadioSelection for SharedString {
    fn into_radio_selection(self) -> RadioSelection {
        RadioSelection(SelectionSource::Fixed(Some(self)))
    }
}

impl IntoRadioSelection for &str {
    fn into_radio_selection(self) -> RadioSelection {
        RadioSelection(SelectionSource::Fixed(Some(SharedString::from(
            self.to_owned(),
        ))))
    }
}

impl IntoRadioSelection for String {
    fn into_radio_selection(self) -> RadioSelection {
        RadioSelection(SelectionSource::Fixed(Some(SharedString::from(self))))
    }
}

impl IntoRadioSelection for Signal<SharedString> {
    fn into_radio_selection(self) -> RadioSelection {
        RadioSelection(SelectionSource::ValueSignal(self))
    }
}

impl IntoRadioSelection for Property<SharedString> {
    fn into_radio_selection(self) -> RadioSelection {
        RadioSelection(SelectionSource::ValueProperty(self))
    }
}

#[derive(Clone)]
struct RadioStyleConfig {
    runtime: ThemeRuntime,
    ancestor_scopes: Rc<[ThemeScope]>,
    instance_scopes: Vec<ThemeScope>,
    variant: Option<String>,
    size: Option<ControlSize>,
    instance_patch: StylePatch,
    validation_cache: PatchValidationCache,
    dynamic_patch: Option<Signal<StylePatch>>,
    material_pref: MaterialPreference,
}

#[derive(Clone, Debug, PartialEq)]
struct RadioItemVisual {
    item_gap: AbsoluteLength,
    item_padding_y: AbsoluteLength,
    item_opacity: f32,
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
    dot_width: Length,
    dot_height: Length,
    dot_radius: AbsoluteLength,
    dot_bg: Fill,
    label_fg: Rgba,
    label_font_size: AbsoluteLength,
    label_font_weight: u16,
    cursor: Cursor,
    touch_min_target: Pixels,
    feedback: FeedbackSpec,
}

impl RadioItemVisual {
    fn error_fallback() -> Self {
        let err = rgb(0xb91c1c);
        Self {
            item_gap: px(8.0).into(),
            item_padding_y: px(2.0).into(),
            item_opacity: 1.0,
            indicator_width: px(18.0).into(),
            indicator_height: px(18.0).into(),
            indicator_radius: px(999.0).into(),
            indicator_bg: Fill::Solid(rgb(0xffffff)),
            indicator_border_width: px(1.5).into(),
            indicator_border_style: BorderStyle::Dashed,
            indicator_border_color: err,
            indicator_shadows: Rc::from([]),
            outline_style: BorderStyle::None,
            outline_width: px(0.0).into(),
            outline_offset: px(0.0).into(),
            outline_color: Rgba::new(0, 0, 0, 0),
            dot_width: px(7.0).into(),
            dot_height: px(7.0).into(),
            dot_radius: px(999.0).into(),
            dot_bg: Fill::Solid(rgb(0xffffff)),
            label_fg: err,
            label_font_size: px(14.0).into(),
            label_font_weight: 400,
            cursor: Cursor::Default,
            touch_min_target: px(44.0),
            feedback: FeedbackSpec::default(),
        }
    }
}

fn compute_group_gap(
    r: &ReadContext<'_>,
    cfg: &RadioStyleConfig,
    group_disabled: bool,
) -> Result<AbsoluteLength> {
    let state = r.read(cfg.runtime.state_signal())?;
    let material_mode = resolve_material_mode(r, cfg.runtime, cfg.material_pref)?;
    let dynamic_style = read_dynamic_style(r, cfg.dynamic_patch)?;

    let resolve_gap = || -> Result<AbsoluteLength, StyleError> {
        let recipe = state.styles.recipe("radio")?;
        let context = build_resolve_context(state, &cfg.ancestor_scopes, &cfg.instance_scopes)?;
        let states = build_state_selector(group_disabled, false, false, false, false, false);
        let size_layer = recipe.size(cfg.size);
        let root = resolve_with_layers(
            recipe,
            cfg.variant.as_deref(),
            material_mode,
            size_layer,
            &cfg.instance_patch,
            dynamic_style,
            &context,
            &states,
            None,
        )?;
        Ok(resolved_px(&root.gap, 8.0).into())
    };

    Ok(resolve_gap().unwrap_or_else(|_| px(8.0).into()))
}

fn compute_radio_item_visual(
    r: &ReadContext<'_>,
    cfg: &RadioStyleConfig,
    disabled_sig: Signal<bool>,
    selected_sig: Signal<bool>,
    hovered: Signal<bool>,
    pressed: Signal<bool>,
    focus_visible: Signal<bool>,
) -> Result<RadioItemVisual> {
    let state = r.read(cfg.runtime.state_signal())?;
    let disabled = *r.read(disabled_sig)?;
    let selected = *r.read(selected_sig)?;
    let is_hovered = !disabled && *r.read(hovered)?;
    let is_pressed = !disabled && *r.read(pressed)?;
    let is_focus_visible = !disabled && *r.read(focus_visible)?;
    let material_mode = resolve_material_mode(r, cfg.runtime, cfg.material_pref)?;
    let dynamic_style = read_dynamic_style(r, cfg.dynamic_patch)?;

    let build_visual = || -> Result<RadioItemVisual, StyleError> {
        let recipe = state.styles.recipe("radio")?;
        let part_names = ["item", "indicator", "dot", "label"];
        if recipe
            .parts
            .iter()
            .any(|part| !part_names.contains(&part.as_str()))
        {
            return Err(StyleError::new("radio.parts", "unsupported radio part"));
        }

        let context = build_resolve_context(state, &cfg.ancestor_scopes, &cfg.instance_scopes)?;
        cfg.validation_cache.validate(
            state.revision,
            &cfg.instance_patch,
            &context,
            &part_names,
        )?;
        if let Some(dynamic) = dynamic_style {
            dynamic.validate(&context, &part_names)?;
        }

        let states = build_state_selector(
            disabled,
            is_hovered,
            is_pressed,
            is_focus_visible,
            selected,
            false,
        );

        let variant = cfg.variant.as_deref();
        let size_layer = recipe.size(cfg.size);
        let root = resolve_with_layers(
            recipe,
            variant,
            material_mode,
            size_layer,
            &cfg.instance_patch,
            dynamic_style,
            &context,
            &states,
            None,
        )?;
        let item = resolve_with_layers(
            recipe,
            variant,
            material_mode,
            size_layer,
            &cfg.instance_patch,
            dynamic_style,
            &context,
            &states,
            Some("item"),
        )?;
        let indicator = resolve_with_layers(
            recipe,
            variant,
            material_mode,
            size_layer,
            &cfg.instance_patch,
            dynamic_style,
            &context,
            &states,
            Some("indicator"),
        )?;
        let dot = resolve_with_layers(
            recipe,
            variant,
            material_mode,
            size_layer,
            &cfg.instance_patch,
            dynamic_style,
            &context,
            &states,
            Some("dot"),
        )?;
        let label = resolve_with_layers(
            recipe,
            variant,
            material_mode,
            size_layer,
            &cfg.instance_patch,
            dynamic_style,
            &context,
            &states,
            Some("label"),
        )?;

        let transparent = Rgba::new(0, 0, 0, 0);
        let root_fg = resolved_color(&root.foreground, Rgba::new(32, 33, 38, 255));
        let root_font_size = resolved_px(&root.font_size, 14.0);
        let root_font_weight = root.font_weight.unwrap_or(400);
        let item_fg = resolved_color(&item.foreground, root_fg);

        let indicator_bg = if let Some(gradient) = &indicator.background_gradient {
            Fill::Gradient(gradient.to_solor(0.0))
        } else {
            Fill::Solid(resolved_color(&indicator.background, transparent))
        };

        let dot_bg = if let Some(gradient) = &dot.background_gradient {
            Fill::Gradient(gradient.to_solor(0.0))
        } else {
            Fill::Solid(resolved_color(
                &dot.background,
                Rgba::new(255, 255, 255, 255),
            ))
        };

        let (outline_style, outline_width, outline_offset, outline_color) =
            focus_ring_from(is_focus_visible, disabled, &indicator);

        let ind_w = resolved_px(&indicator.width, 18.0);
        let ind_h = resolved_px(&indicator.height, 18.0);
        let indicator_radius: AbsoluteLength =
            resolved_px(&indicator.radius, ind_h.get() * 0.5).into();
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

        Ok(RadioItemVisual {
            item_gap: resolved_px(&item.gap, 8.0).into(),
            item_padding_y: resolved_px(&item.padding_top, 2.0).into(),
            item_opacity: resolved_opacity(&item.opacity, 1.0),
            indicator_width: Length::from(ind_w),
            indicator_height: Length::from(ind_h),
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
            dot_width: Length::from(resolved_px(&dot.width, 7.0)),
            dot_height: Length::from(resolved_px(&dot.height, 7.0)),
            dot_radius: resolved_px(&dot.radius, 999.0).into(),
            dot_bg,
            label_fg: resolved_color(&label.foreground, item_fg),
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
            log::warn!("RadioGroup style error: {error}");
            RadioItemVisual::error_fallback()
        }
    })
}

/// Accessible mutually-exclusive selection group using single-Tab-stop roving keyboard focus.
pub struct RadioGroup {
    options: Vec<RadioOption>,
    selected: RadioSelection,
    accessible_label: Option<Property<SharedString>>,
    horizontal: bool,
    disabled: Property<bool>,
    on_change: Option<ChangeCallback>,
    variant: Option<String>,
    size: Option<ControlSize>,
    focus_handles: Vec<Option<FocusHandle>>,
    transition_duration: Duration,
    material: MaterialPreference,
    scopes: Vec<ThemeScope>,
    theme: Option<ThemeRuntime>,
    style: StylePatch,
    dynamic_style: Option<Signal<StylePatch>>,
}

impl RadioGroup {
    /// Creates a radio group presenting `options` bound to `selected`.
    pub fn new(
        options: impl IntoIterator<Item = RadioOption>,
        selected: impl IntoRadioSelection,
    ) -> Self {
        let options: Vec<RadioOption> = options.into_iter().collect();
        let focus_handles = vec![None; options.len()];
        Self {
            options,
            selected: selected.into_radio_selection(),
            accessible_label: None,
            horizontal: false,
            disabled: false.into(),
            on_change: None,
            variant: None,
            size: None,
            focus_handles,
            transition_duration: Duration::from_millis(140),
            material: MaterialPreference::Follow,
            scopes: Vec::new(),
            theme: None,
            style: StylePatch::default(),
            dynamic_style: None,
        }
    }

    /// Sets the callback invoked when clicking or arrow-navigating selects an option value.
    pub fn on_change(
        mut self,
        callback: impl Fn(SharedString, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_change = Some(Rc::new(callback));
        self
    }

    /// Arranges radio options horizontally (`true`) instead of vertically (`false`, the default).
    pub fn horizontal(mut self, horizontal: bool) -> Self {
        self.horizontal = horizontal;
        self
    }

    /// Disables all options within the group.
    pub fn disabled(mut self, disabled: impl Into<Property<bool>>) -> Self {
        self.disabled = disabled.into();
        self
    }

    /// Sets an accessible group label on the [`Role::Group`] container.
    pub fn accessible_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.accessible_label = Some(label.into());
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

    /// Attaches an explicit [`FocusHandle`] for a specific option index (useful for tests/focus calls).
    pub fn option_focus_handle(mut self, index: usize, handle: FocusHandle) -> Self {
        if let Some(slot) = self.focus_handles.get_mut(index) {
            *slot = Some(handle);
        }
        self
    }

    /// Sets the visual transition duration (`Duration::ZERO` disables transitions).
    pub fn transition_duration(mut self, duration: Duration) -> Self {
        self.transition_duration = duration;
        self
    }

    /// Pins this radio group to a fixed [`MaterialMode`].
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

    /// Validates this radio group's scopes, instance style patch, and optional variant.
    pub fn validate(
        &self,
        context: &ResolveContext<'_>,
        styles: &crate::style::ComponentStyles,
    ) -> Result<(), StyleError> {
        validate_component_style(
            context,
            styles,
            "radio",
            &["item", "indicator", "dot", "label"],
            &self.scopes,
            &self.style,
            self.variant.as_deref(),
        )
    }
}

impl WidgetStyled for RadioGroup {
    type Part = RadioPart;

    fn style_mut(&mut self) -> &mut StylePatch {
        &mut self.style
    }
}

impl Render for RadioGroup {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_runtime(cx, self.theme);
        let ancestor_scopes = resolve_scope_stack(cx).unwrap_or_else(|| Rc::from([]));
        let cfg = Rc::new(RadioStyleConfig {
            runtime,
            ancestor_scopes,
            instance_scopes: self.scopes,
            variant: self.variant,
            size: self.size,
            instance_patch: self.style,
            validation_cache: PatchValidationCache::default(),
            dynamic_patch: self.dynamic_style,
            material_pref: self.material,
        });

        let selected_prop = self.selected;
        let selected_sig = cx
            .derived(move |r| selected_prop.read(r))
            .expect("radio selected signal");

        let group_disabled_prop = self.disabled;
        let group_disabled_sig = cx
            .derived({
                let group_disabled_prop = group_disabled_prop.clone();
                move |r| Ok(r.read_prop(&group_disabled_prop)?)
            })
            .expect("radio group disabled signal");

        let group_gap = cx
            .derived({
                let cfg = Rc::clone(&cfg);
                move |r| compute_group_gap(r, &cfg, *r.read(group_disabled_sig)?)
            })
            .expect("radio group gap signal");

        let first_enabled = self
            .options
            .iter()
            .position(|opt| !opt.disabled)
            .unwrap_or(0);
        let fallback_active = cx.signal(first_enabled);
        let option_meta: Rc<[(SharedString, bool)]> = self
            .options
            .iter()
            .map(|opt| (opt.value.clone(), opt.disabled))
            .collect();

        let effective_active = cx
            .derived({
                let option_meta = Rc::clone(&option_meta);
                move |r| {
                    let current = r.read(selected_sig)?;
                    if let Some(val) = current.as_ref()
                        && let Some(idx) = option_meta
                            .iter()
                            .position(|(opt_val, opt_disabled)| !*opt_disabled && opt_val == val)
                    {
                        return Ok(idx);
                    }
                    let fb = *r.read(fallback_active)?;
                    if option_meta.get(fb).is_some_and(|(_, dis)| !*dis) {
                        return Ok(fb);
                    }
                    Ok(option_meta.iter().position(|(_, dis)| !*dis).unwrap_or(0))
                }
            })
            .expect("radio effective active index signal");

        let on_change = self.on_change;
        let roving = RovingFocus::new(effective_active, {
            let option_meta = Rc::clone(&option_meta);
            let on_change = on_change.clone();
            move |target_index, cx| {
                cx.set(fallback_active, target_index)?;
                if *cx.read(group_disabled_sig)? {
                    return Ok(());
                }
                let Some((val, opt_disabled)) = option_meta.get(target_index) else {
                    return Ok(());
                };
                if *opt_disabled {
                    return Ok(());
                }
                let already = cx.read(selected_sig)?.as_ref() == Some(val);
                if !already && let Some(cb) = &on_change {
                    cb(val.clone(), cx)?;
                }
                Ok(())
            }
        })
        .orientation(RovingOrientation::Both)
        .loop_navigation(true)
        .home_end(true);

        let initial_reduced_motion = cx
            .read(runtime.state_signal())
            .map(|s| s.reduced_motion)
            .unwrap_or(false);
        let timing_duration = if initial_reduced_motion {
            Duration::ZERO
        } else {
            self.transition_duration
        };
        let timing = Transition::new(timing_duration).ease_out();

        let mut container = div()
            .flex()
            .when(self.horizontal, |d| d.flex_row().items_center())
            .when(!self.horizontal, |d| d.flex_col().items_start())
            .gap(Property::from_signal(group_gap, |g| *g))
            .role(Role::Group)
            .orientation(if self.horizontal {
                Orientation::Horizontal
            } else {
                Orientation::Vertical
            });

        if let Some(a11y_label) = self.accessible_label {
            container = container.label(a11y_label);
        }

        for (index, option) in self.options.into_iter().enumerate() {
            let hovered = cx.signal(false);
            let pressed = cx.signal(false);
            let focus_visible = cx.signal(false);

            let opt_value = option.value;
            let opt_disabled = option.disabled;
            let item_disabled_prop: Property<bool> = if opt_disabled {
                true.into()
            } else {
                group_disabled_prop.clone()
            };
            let item_disabled_sig = cx
                .derived({
                    let item_disabled_prop = item_disabled_prop.clone();
                    move |r| Ok(r.read_prop(&item_disabled_prop)?)
                })
                .expect("radio item disabled signal");

            let is_selected = cx
                .derived({
                    let opt_value = opt_value.clone();
                    move |r| Ok(r.read(selected_sig)?.as_ref() == Some(&opt_value))
                })
                .expect("radio item selected signal");

            let visual = cx
                .derived({
                    let cfg = Rc::clone(&cfg);
                    move |r| {
                        compute_radio_item_visual(
                            r,
                            &cfg,
                            item_disabled_sig,
                            is_selected,
                            hovered,
                            pressed,
                            focus_visible,
                        )
                    }
                })
                .expect("radio item visual signal");

            let initial_touch = cx
                .read(visual)
                .map(|v| v.touch_min_target)
                .unwrap_or_else(|_| px(44.0));

            let feedback_spec = cx.derived(move |r| Ok(r.read(visual)?.feedback)).ok();
            let feedback =
                feedback_spec.and_then(|spec| FeedbackLayer::mount(cx, spec, pressed).ok());
            let trigger = feedback.as_ref().map(|layer| layer.trigger);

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
            let indicator = indicator.child_when(is_selected, move || {
                div()
                    .w(Property::from_signal(visual, |v| v.dot_width))
                    .h(Property::from_signal(visual, |v| v.dot_height))
                    .rounded(Property::from_signal(visual, |v| v.dot_radius))
                    .bg(Property::from_signal(visual, |v| {
                        Background::Fixed(v.dot_bg.clone())
                    }))
            });

            let press_behavior = Pressable::new({
                let on_change = on_change.clone();
                let opt_value = opt_value.clone();
                move |cx| {
                    if *cx.read(item_disabled_sig)? {
                        return Ok(());
                    }
                    cx.set(fallback_active, index)?;
                    let already = cx.read(selected_sig)?.as_ref() == Some(&opt_value);
                    if !already && let Some(cb) = &on_change {
                        cb(opt_value.clone(), cx)?;
                    }
                    Ok(())
                }
            })
            .pressed_signal(pressed);

            let mut roving_item = RovingItem::new(index).disabled(item_disabled_prop);
            if let Some(Some(handle)) = self.focus_handles.get(index) {
                roving_item = roving_item.handle(*handle);
            }

            let item_row = div()
                .flex()
                .flex_row()
                .flex_shrink(0.0)
                .items_center()
                .gap(Property::from_signal(visual, |v| v.item_gap))
                .pt(Property::from_signal(visual, |v| v.item_padding_y))
                .pb(Property::from_signal(visual, |v| v.item_padding_y))
                .opacity(Property::from_signal(visual, |v| v.item_opacity))
                .cursor(Property::from_signal(visual, |v| v.cursor))
                .transition([TransitionProperty::Opacity], timing)
                .role(Role::Radio)
                .checked(Property::from_signal(is_selected, |s| Checked::from(*s)))
                .label(option.label.clone())
                .touch_min_size(Size {
                    width: initial_touch,
                    height: initial_touch,
                })
                .pressable(press_behavior)
                .on_pointer_down(move |event, cx| {
                    if event.is_primary_action()
                        && let Some(trigger) = trigger
                    {
                        trigger.begin(None, cx)?;
                    }
                    Ok(())
                })
                .roving_item(&roving, roving_item)
                .on_hover(move |entered, cx| cx.set(hovered, entered))
                .on_focus_visible(move |visible, cx| cx.set(focus_visible, visible))
                .on_blur(move |cx| cx.set(focus_visible, false))
                .child(indicator)
                .child(
                    text(option.label)
                        .text_color(Property::from_signal(visual, |v| v.label_fg))
                        .text_size(Property::from_signal(visual, |v| v.label_font_size))
                        .font_weight(Property::from_signal(visual, |v| v.label_font_weight)),
                );

            container = container.child(item_row);
        }

        container
    }
}
