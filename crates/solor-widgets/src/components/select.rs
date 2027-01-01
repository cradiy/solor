//! Anchored dropdown selection widget (`Select`) with keyboard navigation and scrolling list.
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

use crate::{Interactive, Pressable};
use anyhow::Result;
use solor::{
    AnchorHandle, AnchorOptions, Context, Div, FocusHandle, Instant, IntoElement, Length, Overlay,
    OverlayAlignment, OverlayPlacement, ParentElement, Pixels, ReadContext, Render, ScrollHandle,
    SemanticHandle, SharedString, Signal, StyleRefinement, Styled, Transition, TransitionProperty,
    component, div,
    keyboard::{Key, NamedKey, Shortcut},
    layout::{Origin, Size},
    percent,
    platform::SurfaceRect,
    px,
    semantics::Role,
    style::{Background, BorderStyle, Display, PointerEvents, Property, Transform},
    text,
};

use super::{
    ThemedScrollbar,
    shared::{
        EntranceMotion, IntoSelectionValue, PopupMorphSpring, PopupMorphTarget, PopupOpeningMode,
        SelectionValue, key_context, paint_morphed_surface_chrome, placement_entrance_transform,
        relative_trigger_box,
    },
};
use crate::{
    LazyFeedback,
    appearance::{
        FocusRingStyle, SelectOptionState, SelectOptionStyle, SelectPopupStyle, SelectSpec,
        SelectTriggerState, SelectTriggerStyle, WidgetThemeRuntime, resolve_widget_theme,
    },
    icon::{BuiltinIcon, IconContext, IconSource, WidgetIcons, resolve_icons},
    style::ControlSize,
};

type ChangeCallback = Rc<dyn Fn(SharedString, &mut Context<'_>) -> Result<()>>;
type OpenChangeCallback = Rc<dyn Fn(bool, &mut Context<'_>) -> Result<()>>;
type SelectTriggerStyleOverride = Rc<dyn Fn(&mut SelectTriggerStyle, SelectTriggerState)>;
type SelectTriggerStyleCxOverride =
    Rc<dyn Fn(&mut SelectTriggerStyle, SelectTriggerState, &ReadContext<'_>) -> Result<()>>;
type SelectPopupStyleOverride = Rc<dyn Fn(&mut SelectPopupStyle)>;
type SelectPopupStyleCxOverride = Rc<dyn Fn(&mut SelectPopupStyle, &ReadContext<'_>) -> Result<()>>;
type SelectOptionStyleOverride = Rc<dyn Fn(&mut SelectOptionStyle, SelectOptionState)>;
type SelectOptionStyleCxOverride =
    Rc<dyn Fn(&mut SelectOptionStyle, SelectOptionState, &ReadContext<'_>) -> Result<()>>;
type SelectDecorator = Rc<dyn Fn(Div, &mut Context<'_>) -> Div>;

const TYPEAHEAD_TIMEOUT: Duration = Duration::from_millis(600);

/// Keyboard navigation and selection actions supported by [`Select`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SelectAction {
    /// Highlight the previous enabled option (or open highlighting the current/last option).
    Previous,
    /// Highlight the next enabled option (or open the popup).
    Next,
    /// Highlight the first enabled option when open.
    First,
    /// Highlight the last enabled option when open.
    Last,
    /// Open the popup when closed, or commit the highlighted option when open.
    Confirm,
    /// Close the popup without changing selection.
    Dismiss,
}

fn default_select_bindings() -> Vec<(Shortcut, SelectAction)> {
    vec![
        (Key::ArrowUp.into(), SelectAction::Previous),
        (Key::ArrowDown.into(), SelectAction::Next),
        (Key::Home.into(), SelectAction::First),
        (Key::End.into(), SelectAction::Last),
        (Key::Enter.into(), SelectAction::Confirm),
        (Key::Space.into(), SelectAction::Confirm),
        (Key::Escape.into(), SelectAction::Dismiss),
    ]
}

/// One selectable item inside a [`Select`] dropdown.
#[derive(Clone, Debug)]
pub struct SelectOption {
    /// Unique string value emitted when this option is chosen.
    pub value: SharedString,
    /// Primary display label shown in the trigger and option row.
    pub label: Property<SharedString>,
    /// Optional secondary description line shown below [`Self::label`] inside the popup.
    pub description: Option<Property<SharedString>>,
    /// Optional leading icon rendered in the option row and selected trigger.
    pub icon: Option<IconSource>,
    /// Disables selection and keyboard highlighting for this individual option.
    pub disabled: bool,
}

impl SelectOption {
    /// Creates an enabled option with `value` and display `label`.
    pub fn new(value: impl Into<SharedString>, label: impl Into<Property<SharedString>>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            description: None,
            icon: None,
            disabled: false,
        }
    }

    /// Sets an optional secondary description displayed below [`Self::label`] in the popup.
    pub fn description(mut self, description: impl Into<Property<SharedString>>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Sets a leading icon displayed next to [`Self::label`].
    pub fn icon(mut self, icon: impl Into<IconSource>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Marks this individual option as disabled.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

#[derive(Clone)]
struct SelectStyleConfig {
    theme: Option<WidgetThemeRuntime>,
    variant: Option<String>,
    size: ControlSize,
    full_width: bool,
    invalid: bool,
    style_override: Option<SelectTriggerStyleOverride>,
    style_cx_override: Option<SelectTriggerStyleCxOverride>,
    popup_style_override: Option<SelectPopupStyleOverride>,
    popup_style_cx_override: Option<SelectPopupStyleCxOverride>,
    option_style_override: Option<SelectOptionStyleOverride>,
    option_style_cx_override: Option<SelectOptionStyleCxOverride>,
    transition_duration: Duration,
}

#[derive(Clone, Debug, PartialEq)]
struct SelectTriggerVisual {
    style: SelectTriggerStyle,
    focus_ring: FocusRingStyle,
    animations_enabled: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct SelectPopupVisual {
    style: SelectPopupStyle,
    animations_enabled: bool,
}

impl SelectPopupVisual {
    fn option_reveal_bounds(&self, options: &[SelectOption], index: usize) -> (Origin, Size) {
        let top_pad = self.style.padding.top.get();
        let gap = self.style.gap.get();
        let mut y = top_pad;
        for opt in options.iter().take(index) {
            let h = if opt.description.is_some() {
                self.style.row_stride_desc
            } else {
                self.style.row_stride_plain
            };
            y += h + gap;
        }
        let target_h = if options
            .get(index)
            .is_some_and(|opt| opt.description.is_some())
        {
            self.style.row_stride_desc
        } else {
            self.style.row_stride_plain
        };
        (
            Origin {
                x: px(0.0),
                y: px(y),
            },
            Size {
                width: px(1.0),
                height: px(target_h),
            },
        )
    }
}

fn compute_trigger_visual(
    r: &ReadContext<'_>,
    cfg: &SelectStyleConfig,
    disabled_prop: &solor::style::Property<bool>,
    open_sig: Signal<bool>,
    hovered: Signal<bool>,
    pressed: Signal<bool>,
    focus_visible: Signal<bool>,
) -> Result<SelectTriggerVisual> {
    let disabled = r.read_prop(disabled_prop)?;
    let is_open = !disabled && *r.read(open_sig)?;
    let is_hovered = !disabled && *r.read(hovered)?;
    let is_pressed = !disabled && *r.read(pressed)?;
    let is_focus_visible = !disabled && *r.read(focus_visible)?;
    let spec = SelectSpec {
        variant: cfg.variant.as_deref(),
        size: cfg.size,
        full_width: cfg.full_width,
    };
    let st = SelectTriggerState {
        open: is_open,
        hovered: is_hovered,
        pressed: is_pressed,
        focused: is_focus_visible,
        disabled,
        invalid: cfg.invalid || cfg.variant.as_deref() == Some("invalid"),
    };
    let (mut style, reduced) = match cfg.theme {
        Some(rt) => {
            let state = r.read(rt.state_signal())?;
            (
                state.theme.select_trigger_style(spec, st),
                state.reduced_motion,
            )
        }
        None => (SelectTriggerStyle::unstyled(spec, st), false),
    };
    if let Some(f) = &cfg.style_override {
        f(&mut style, st);
    }
    if let Some(f) = &cfg.style_cx_override {
        f(&mut style, st, r)?;
    }
    let focus_ring = if is_focus_visible && !disabled {
        style.focus_ring
    } else {
        FocusRingStyle::NONE
    };
    Ok(SelectTriggerVisual {
        style,
        focus_ring,
        animations_enabled: !reduced && !disabled && !cfg.transition_duration.is_zero(),
    })
}

fn compute_popup_visual(r: &ReadContext<'_>, cfg: &SelectStyleConfig) -> Result<SelectPopupVisual> {
    let spec = SelectSpec {
        variant: cfg.variant.as_deref(),
        size: cfg.size,
        full_width: cfg.full_width,
    };
    let (mut style, reduced) = match cfg.theme {
        Some(rt) => {
            let state = r.read(rt.state_signal())?;
            (state.theme.select_popup_style(spec), state.reduced_motion)
        }
        None => (SelectPopupStyle::unstyled(spec), false),
    };
    if let Some(f) = &cfg.popup_style_override {
        f(&mut style);
    }
    if let Some(f) = &cfg.popup_style_cx_override {
        f(&mut style, r)?;
    }
    Ok(SelectPopupVisual {
        style,
        animations_enabled: !reduced && !cfg.transition_duration.is_zero(),
    })
}

#[allow(clippy::too_many_arguments)]
fn compute_option_visual(
    r: &ReadContext<'_>,
    cfg: &SelectStyleConfig,
    disabled: bool,
    selected_sig: Signal<bool>,
    highlighted_sig: Signal<bool>,
    hovered_sig: Signal<bool>,
    pressed_sig: Signal<bool>,
) -> Result<SelectOptionStyle> {
    let selected = *r.read(selected_sig)?;
    let highlighted = !disabled && *r.read(highlighted_sig)?;
    let hovered = !disabled && *r.read(hovered_sig)?;
    let pressed = !disabled && *r.read(pressed_sig)?;
    let spec = SelectSpec {
        variant: cfg.variant.as_deref(),
        size: cfg.size,
        full_width: cfg.full_width,
    };
    let st = SelectOptionState {
        selected,
        highlighted,
        hovered,
        pressed,
        disabled,
    };
    let (mut style, reduced) = match cfg.theme {
        Some(rt) => {
            let state = r.read(rt.state_signal())?;
            (
                state.theme.select_option_style(spec, st),
                state.reduced_motion,
            )
        }
        None => (SelectOptionStyle::unstyled(spec, st), false),
    };
    if reduced {
        style.feedback.animations_enabled = false;
    }
    if disabled {
        style.feedback.state_opacity = 0.0;
        style.feedback.ripple = None;
    }
    if let Some(f) = &cfg.option_style_override {
        f(&mut style, st);
    }
    if let Some(f) = &cfg.option_style_cx_override {
        f(&mut style, st, r)?;
    }
    Ok(style)
}

fn find_enabled(options: &[SelectOption], from: usize, forward: bool) -> Option<usize> {
    if options.is_empty() {
        return None;
    }
    if forward {
        (from..options.len()).find(|&i| !options[i].disabled)
    } else {
        (0..=from.min(options.len() - 1))
            .rev()
            .find(|&i| !options[i].disabled)
    }
}

fn step_enabled(options: &[SelectOption], current: Option<usize>, delta: isize) -> Option<usize> {
    if options.is_empty() {
        return None;
    }
    match (current, delta >= 0) {
        (None, true) => find_enabled(options, 0, true),
        (None, false) => find_enabled(options, options.len() - 1, false),
        (Some(idx), true) => {
            find_enabled(options, idx.saturating_add(1).min(options.len()), true).or(Some(idx))
        }
        (Some(0), false) => Some(0),
        (Some(idx), false) => find_enabled(options, idx - 1, false).or(Some(idx)),
    }
}

#[derive(Default)]
struct TypeaheadState {
    query: String,
    last_key: Option<Instant>,
}

impl TypeaheadState {
    fn push_and_find(
        &mut self,
        ch: char,
        options: &[SelectOption],
        current: Option<usize>,
        cx: &Context<'_>,
    ) -> Result<Option<usize>> {
        if options.is_empty() {
            return Ok(None);
        }
        let now = Instant::now();
        if let Some(previous) = self.last_key.replace(now)
            && now.saturating_duration_since(previous) > TYPEAHEAD_TIMEOUT
        {
            self.query.clear();
        }
        for lower in ch.to_lowercase() {
            self.query.push(lower);
        }

        let start = current.map_or(0, |idx| (idx + 1) % options.len());
        let matches_query = |opt: &SelectOption, needle: &str| -> Result<bool> {
            if opt.disabled {
                return Ok(false);
            }
            let label = opt.label.read_in(cx)?;
            Ok(label.to_lowercase().starts_with(needle))
        };

        for offset in 0..options.len() {
            let i = (start + offset) % options.len();
            if matches_query(&options[i], &self.query)? {
                return Ok(Some(i));
            }
        }

        // Repeating the same single letter cycles through matching options.
        if self.query.chars().count() > 1
            && self
                .query
                .chars()
                .all(|c| c == self.query.chars().next().unwrap())
        {
            let single: String = ch.to_lowercase().collect();
            self.query = single;
            for offset in 0..options.len() {
                let i = (start + offset) % options.len();
                if matches_query(&options[i], &self.query)? {
                    return Ok(Some(i));
                }
            }
        }
        Ok(None)
    }
}

/// Anchored dropdown selector (`ComboBox` trigger + `ListBox` popup).
pub struct Select {
    value: SelectionValue,
    options: Vec<SelectOption>,
    placeholder: Property<SharedString>,
    empty_label: Property<SharedString>,
    disabled: Property<bool>,
    open: Option<Signal<bool>>,
    on_change: Option<ChangeCallback>,
    on_open_change: Option<OpenChangeCallback>,
    size: ControlSize,
    full_width: bool,
    invalid: bool,
    max_popup_height: Pixels,
    placement: OverlayPlacement,
    match_trigger_width: bool,
    variant: Option<String>,
    icons: WidgetIcons,
    accessible_label: Option<Property<SharedString>>,
    focus_handle: Option<FocusHandle>,
    key_bindings: Vec<(Shortcut, SelectAction)>,
    theme: Option<WidgetThemeRuntime>,
    user_style: StyleRefinement,
    style_override: Option<SelectTriggerStyleOverride>,
    style_cx_override: Option<SelectTriggerStyleCxOverride>,
    popup_style_override: Option<SelectPopupStyleOverride>,
    popup_style_cx_override: Option<SelectPopupStyleCxOverride>,
    option_style_override: Option<SelectOptionStyleOverride>,
    option_style_cx_override: Option<SelectOptionStyleCxOverride>,
    decorator: Option<SelectDecorator>,
    transition_duration: Duration,
}

impl Select {
    /// Creates a dropdown selector bound to `value` and populated with `options`.
    pub fn new(
        value: impl IntoSelectionValue,
        options: impl IntoIterator<Item = SelectOption>,
    ) -> Self {
        Self {
            value: value.into_selection_value(),
            options: options.into_iter().collect(),
            placeholder: Property::from(SharedString::from("Select an option")),
            empty_label: Property::from(SharedString::from("No options")),
            disabled: Property::from(false),
            open: None,
            on_change: None,
            on_open_change: None,
            size: ControlSize::Md,
            full_width: false,
            invalid: false,
            max_popup_height: px(280.0),
            placement: OverlayPlacement::Below,
            match_trigger_width: false,
            variant: None,
            icons: WidgetIcons::default(),
            accessible_label: None,
            focus_handle: None,
            key_bindings: default_select_bindings(),
            theme: None,
            user_style: StyleRefinement::default(),
            style_override: None,
            style_cx_override: None,
            popup_style_override: None,
            popup_style_cx_override: None,
            option_style_override: None,
            option_style_cx_override: None,
            decorator: None,
            transition_duration: Duration::from_millis(120),
        }
    }

    /// Sets the placeholder text displayed when no option matches the current value.
    pub fn placeholder(mut self, text: impl Into<Property<SharedString>>) -> Self {
        self.placeholder = text.into();
        self
    }

    /// Sets the message shown inside the popup when `options` is empty.
    pub fn empty_label(mut self, text: impl Into<Property<SharedString>>) -> Self {
        self.empty_label = text.into();
        self
    }

    /// Controls whether the selector ignores pointer, keyboard, and semantic interaction.
    pub fn disabled(mut self, disabled: impl Into<Property<bool>>) -> Self {
        self.disabled = disabled.into();
        self
    }

    /// Binds an external boolean signal controlling whether the dropdown popup is open.
    pub fn open(mut self, open: Signal<bool>) -> Self {
        self.open = Some(open);
        self
    }

    /// Registers a callback invoked with the chosen option's value when selection changes.
    pub fn on_change(
        mut self,
        handler: impl Fn(SharedString, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }

    /// Registers a callback invoked whenever user interaction opens or closes the popup.
    pub fn on_open_change(
        mut self,
        handler: impl Fn(bool, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_open_change = Some(Rc::new(handler));
        self
    }

    /// Applies a [`ControlSize`] density layer (`Sm`, `Md`, or `Lg`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    /// Stretches the trigger width to `100%` of its container.
    pub fn full_width(mut self) -> Self {
        self.full_width = true;
        self
    }

    /// Sets the maximum height of the scrollable popup list (defaults to `280px`).
    pub fn max_popup_height(mut self, height: Pixels) -> Self {
        self.max_popup_height = height.max(px(48.0));
        self
    }

    /// Sets the preferred side of the trigger for placing the dropdown popup.
    pub fn placement(mut self, placement: OverlayPlacement) -> Self {
        self.placement = placement;
        self
    }

    /// Locks the popup width strictly to the trigger's laid-out width (`false` by default, so
    /// the popup is at least as wide as the trigger and expands to fit longer options up to
    /// the viewport bounds).
    pub fn match_trigger_width(mut self, match_width: bool) -> Self {
        self.match_trigger_width = match_width;
        self
    }

    /// Selects a named variant (`"outline"`, `"filled"`, `"subtle"`, `"invalid"`).
    pub fn variant(mut self, name: impl Into<String>) -> Self {
        let name = name.into();
        if name == "invalid" {
            self.invalid = true;
        }
        self.variant = Some(name);
        self
    }

    /// Marks the control invalid.
    pub fn invalid(mut self, invalid: bool) -> Self {
        self.invalid = invalid;
        if !invalid && self.variant.as_deref() == Some("invalid") {
            self.variant = None;
        }
        self
    }

    /// Overrides icons used by this selector (merges onto ancestor [`crate::provide_icons`]).
    pub fn icons(mut self, icons: WidgetIcons) -> Self {
        self.icons = icons;
        self
    }

    /// Sets an explicit accessible label on the [`Role::ComboBox`] trigger.
    pub fn accessible_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }

    /// Alias for [`Self::accessible_label`].
    pub fn aria_label(self, label: impl Into<Property<SharedString>>) -> Self {
        self.accessible_label(label)
    }

    /// Reuses an application-owned [`FocusHandle`] on the trigger.
    pub fn focus_handle(mut self, handle: FocusHandle) -> Self {
        self.focus_handle = Some(handle);
        self
    }

    /// Sets the color transition duration (`Duration::ZERO` disables transitions).
    pub fn transition_duration(mut self, duration: Duration) -> Self {
        self.transition_duration = duration;
        self
    }

    /// Pins this selector to a specific [`WidgetThemeRuntime`] instead of resolving from context.
    pub fn theme(mut self, theme: WidgetThemeRuntime) -> Self {
        self.theme = Some(theme);
        self
    }

    /// Customizes the resolved [`SelectTriggerStyle`] after theme resolution.
    pub fn style_with(
        mut self,
        f: impl Fn(&mut SelectTriggerStyle, SelectTriggerState) + 'static,
    ) -> Self {
        self.style_override = Some(Rc::new(f));
        self
    }

    /// Reactively customizes the resolved [`SelectTriggerStyle`] using a [`ReadContext`].
    pub fn style_with_cx(
        mut self,
        f: impl Fn(&mut SelectTriggerStyle, SelectTriggerState, &ReadContext<'_>) -> Result<()>
        + 'static,
    ) -> Self {
        self.style_cx_override = Some(Rc::new(f));
        self
    }

    /// Customizes the resolved [`SelectPopupStyle`] after theme resolution.
    pub fn popup_style_with(mut self, f: impl Fn(&mut SelectPopupStyle) + 'static) -> Self {
        self.popup_style_override = Some(Rc::new(f));
        self
    }

    /// Reactively customizes the resolved [`SelectPopupStyle`] using a [`ReadContext`].
    pub fn popup_style_with_cx(
        mut self,
        f: impl Fn(&mut SelectPopupStyle, &ReadContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.popup_style_cx_override = Some(Rc::new(f));
        self
    }

    /// Customizes each option row's resolved [`SelectOptionStyle`] after theme resolution.
    pub fn option_style_with(
        mut self,
        f: impl Fn(&mut SelectOptionStyle, SelectOptionState) + 'static,
    ) -> Self {
        self.option_style_override = Some(Rc::new(f));
        self
    }

    /// Reactively customizes each option row's resolved [`SelectOptionStyle`] using a
    /// [`ReadContext`].
    pub fn option_style_with_cx(
        mut self,
        f: impl Fn(&mut SelectOptionStyle, SelectOptionState, &ReadContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.option_style_cx_override = Some(Rc::new(f));
        self
    }

    /// Decorates the built trigger [`Div`] before final user style refinement.
    pub fn decorate(mut self, f: impl Fn(Div, &mut Context<'_>) -> Div + 'static) -> Self {
        self.decorator = Some(Rc::new(f));
        self
    }

    /// Binds a custom keyboard `shortcut` to a [`SelectAction`], taking precedence over earlier bindings for the same shortcut.
    pub fn key_binding(mut self, shortcut: impl Into<Shortcut>, action: SelectAction) -> Self {
        self.key_bindings.push((shortcut.into(), action));
        self
    }
}

impl Styled for Select {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.user_style
    }
}

impl Render for Select {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let theme = resolve_widget_theme(cx, self.theme);
        let cfg = Rc::new(SelectStyleConfig {
            theme,
            variant: self.variant,
            size: self.size,
            full_width: self.full_width,
            invalid: self.invalid,
            style_override: self.style_override,
            style_cx_override: self.style_cx_override,
            popup_style_override: self.popup_style_override,
            popup_style_cx_override: self.popup_style_cx_override,
            option_style_override: self.option_style_override,
            option_style_cx_override: self.option_style_cx_override,
            transition_duration: self.transition_duration,
        });

        let resolved_icons = Rc::new(resolve_icons(cx, &self.icons));
        let options: Rc<[SelectOption]> = Rc::from(self.options);
        let value_prop = self.value;
        let value_writer = value_prop.clone();
        let selected_sig = cx
            .derived(move |r| value_prop.read(r))
            .expect("select value signal");

        let open_sig = self.open.unwrap_or_else(|| cx.signal(false));
        let disabled_prop = self.disabled;
        let effective_open = cx
            .derived({
                let disabled_prop = disabled_prop.clone();
                move |r| Ok(*r.read(open_sig)? && !r.read_prop(&disabled_prop)?)
            })
            .expect("select effective open signal");
        let highlighted: Signal<Option<usize>> = cx.signal(None);

        let hovered = cx.signal(false);
        let pressed = cx.signal(false);
        let focus_visible = cx.signal(false);

        let trigger_visual = cx
            .derived({
                let cfg = Rc::clone(&cfg);
                let disabled_prop = disabled_prop.clone();
                move |r| {
                    compute_trigger_visual(
                        r,
                        &cfg,
                        &disabled_prop,
                        effective_open,
                        hovered,
                        pressed,
                        focus_visible,
                    )
                }
            })
            .expect("select trigger visual");

        let popup_visual = cx
            .derived({
                let cfg = Rc::clone(&cfg);
                move |r| compute_popup_visual(r, &cfg)
            })
            .expect("select popup visual");

        let initial_trigger = cx.read(trigger_visual).expect("trigger visual").clone();
        let timing = if initial_trigger.animations_enabled {
            self.transition_duration
        } else {
            Duration::ZERO
        };

        let selected_option = cx
            .derived({
                let options = Rc::clone(&options);
                move |r| {
                    let current = r.read(selected_sig)?;
                    Ok(current
                        .as_ref()
                        .and_then(|val| options.iter().position(|opt| opt.value == *val)))
                }
            })
            .expect("selected option index");

        let placeholder_prop = self.placeholder.clone();
        let has_selection = cx
            .derived(move |r| Ok(r.read(selected_option)?.is_some()))
            .expect("has selection signal");
        let trigger_text = cx
            .derived({
                let options = Rc::clone(&options);
                let placeholder_prop = placeholder_prop.clone();
                move |r| match *r.read(selected_option)? {
                    Some(idx) => Ok(r.read_prop(&options[idx].label)?),
                    None => Ok(r.read_prop(&placeholder_prop)?),
                }
            })
            .expect("trigger text signal");
        let trigger_value_sem = cx
            .derived({
                let options = Rc::clone(&options);
                move |r| match *r.read(selected_option)? {
                    Some(idx) => Ok(r.read_prop(&options[idx].label)?),
                    None => Ok(SharedString::from("")),
                }
            })
            .expect("trigger semantic value signal");

        let trigger_text_color = cx
            .derived(move |r| {
                let tv = r.read(trigger_visual)?;
                let selected = *r.read(has_selection)?;
                Ok(if selected {
                    tv.style.value_fg
                } else {
                    tv.style.placeholder_fg
                })
            })
            .expect("trigger text color");

        let trigger_icon_color = cx
            .derived(move |r| Ok(r.read(trigger_visual)?.style.icon_fg))
            .expect("trigger icon color");
        let trigger_chevron_color = cx
            .derived(move |r| Ok(r.read(trigger_visual)?.style.chevron_fg))
            .expect("trigger chevron color");

        let anchor = AnchorHandle::new();
        let trigger_focus = self.focus_handle.unwrap_or_default();
        let scroll_handle = ScrollHandle::new();
        let trigger_sem = SemanticHandle::new();
        let listbox_sem = SemanticHandle::new();
        let typeahead = Rc::new(RefCell::new(TypeaheadState::default()));

        let on_change = self.on_change;
        let on_open_change = self.on_open_change;

        let set_open = {
            let on_open_change = on_open_change.clone();
            let options = Rc::clone(&options);
            let scroll_handle = scroll_handle.clone();
            Rc::new(move |next_open: bool, cx: &mut Context<'_>| -> Result<()> {
                let currently_open = *cx.read(effective_open)?;
                if next_open {
                    let initial_hl = cx
                        .read(selected_option)?
                        .and_then(|idx| (!options[idx].disabled).then_some(idx))
                        .or_else(|| find_enabled(&options, 0, true));
                    cx.set(highlighted, initial_hl)?;
                    if let Some(idx) = initial_hl {
                        let pv = cx.read(popup_visual)?;
                        let (origin, size) = pv.option_reveal_bounds(&options, idx);
                        let _ = scroll_handle.scroll_to_reveal(origin, size);
                    }
                } else {
                    cx.set(highlighted, None)?;
                }
                cx.set(open_sig, next_open)?;
                if currently_open != next_open
                    && let Some(cb) = &on_open_change
                {
                    cb(next_open, cx)?;
                }
                Ok(())
            })
        };

        let commit_index = {
            let options = Rc::clone(&options);
            let on_change = on_change.clone();
            let set_open = Rc::clone(&set_open);
            let value_writer = value_writer.clone();
            Rc::new(move |idx: usize, cx: &mut Context<'_>| -> Result<()> {
                let Some(opt) = options.get(idx) else {
                    return Ok(());
                };
                if opt.disabled {
                    return Ok(());
                };
                value_writer.write(Some(opt.value.clone()), cx);
                if let Some(cb) = &on_change {
                    cb(opt.value.clone(), cx)?;
                }
                set_open(false, cx)?;
                cx.focus(trigger_focus)?;
                Ok(())
            })
        };

        let press_behavior = Pressable::new({
            let disabled_prop = disabled_prop.clone();
            let set_open = Rc::clone(&set_open);
            move |cx| {
                if disabled_prop.read_in(cx)? {
                    return Ok(());
                }
                cx.focus(trigger_focus)?;
                if !*cx.read(effective_open)? {
                    set_open(true, cx)?;
                }
                Ok(())
            }
        })
        .pressed_signal(pressed)
        .activate_on_enter(false)
        .activate_on_space(false);

        let reveal_index = {
            let options = Rc::clone(&options);
            let scroll_handle = scroll_handle.clone();
            move |idx: usize, cx: &Context<'_>| -> Result<()> {
                let pv = cx.read(popup_visual)?;
                let (origin, size) = pv.option_reveal_bounds(&options, idx);
                scroll_handle.scroll_to_reveal(origin, size)
            }
        };

        let chevron_down = resolved_icons.resolve(BuiltinIcon::ChevronDown);
        let chevron_up = resolved_icons.resolve(BuiltinIcon::ChevronUp);
        let chevron_size =
            Property::from_signal(trigger_visual, |v| Length::from(v.style.chevron_size));

        let trigger_leading_icon = {
            let options = Rc::clone(&options);
            let icon_size =
                Property::from_signal(trigger_visual, |v| Length::from(v.style.icon_size));
            let has_any_icon = options.iter().any(|opt| opt.icon.is_some());
            let has_selected_icon = cx
                .derived({
                    let options = Rc::clone(&options);
                    move |r| {
                        Ok(r.read(selected_option)?
                            .is_some_and(|idx| options.get(idx).is_some_and(|o| o.icon.is_some())))
                    }
                })
                .expect("selected icon visibility");
            component(move |cx| {
                if !has_any_icon {
                    return div().display(Display::None);
                }
                let mut container = div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .flex_shrink(0.0)
                    .display(Property::from_signal(has_selected_icon, |&show| {
                        if show { Display::Flex } else { Display::None }
                    }));
                for (idx, opt) in options.iter().enumerate() {
                    if let Some(icon) = &opt.icon {
                        let icon_cx = IconContext {
                            size: icon_size.clone(),
                            color: trigger_icon_color,
                        };
                        let icon_el = icon.render(&icon_cx, cx);
                        container = container.child(
                            div()
                                .display(Property::from_signal(selected_option, move |&cur| {
                                    if cur == Some(idx) {
                                        Display::Flex
                                    } else {
                                        Display::None
                                    }
                                }))
                                .child(icon_el),
                        );
                    }
                }
                container
            })
        };

        let chevron_slot = component(move |cx| {
            let down_el = chevron_down.render(
                &IconContext {
                    size: chevron_size.clone(),
                    color: trigger_chevron_color,
                },
                cx,
            );
            let up_el = chevron_up.render(
                &IconContext {
                    size: chevron_size.clone(),
                    color: trigger_chevron_color,
                },
                cx,
            );
            div()
                .flex()
                .flex_row()
                .items_center()
                .flex_shrink(0.0)
                .child(
                    div()
                        .display(Property::from_signal(effective_open, |&open| {
                            if open { Display::None } else { Display::Flex }
                        }))
                        .child(down_el),
                )
                .child(
                    div()
                        .display(Property::from_signal(effective_open, |&open| {
                            if open { Display::Flex } else { Display::None }
                        }))
                        .child(up_el),
                )
        });

        let accessible_label = self
            .accessible_label
            .unwrap_or_else(|| Property::from_signal(trigger_text, |s| s.clone()));

        let overlay_anchor = anchor;
        let overlay_placement = self.placement;
        let overlay_alignment = OverlayAlignment::Start;
        let overlay_match_width = self.match_trigger_width;
        let max_popup_height = self.max_popup_height;
        let empty_label = self.empty_label;
        let exiting = cx.signal(false);
        let trigger_bounds: Rc<Cell<Option<SurfaceRect>>> = Rc::new(Cell::new(None));
        let mounted = cx
            .derived(move |r| {
                let is_open = *r.read(effective_open)?;
                let is_exiting = *r.read(exiting)?;
                Ok(is_open || is_exiting)
            })
            .expect("select popup mounted");

        let popup_overlay = Overlay::new(Property::from_signal(mounted, |&open| open), {
            let cfg = Rc::clone(&cfg);
            let options = Rc::clone(&options);
            let resolved_icons = Rc::clone(&resolved_icons);
            let scroll_handle = scroll_handle.clone();
            let commit_index = Rc::clone(&commit_index);
            let empty_label = empty_label.clone();
            let trigger_bounds = Rc::clone(&trigger_bounds);
            move || {
                let cfg = Rc::clone(&cfg);
                let options = Rc::clone(&options);
                let resolved_icons = Rc::clone(&resolved_icons);
                let scroll_handle = scroll_handle.clone();
                let commit_index = Rc::clone(&commit_index);
                let empty_label = empty_label.clone();
                let trigger_bounds = Rc::clone(&trigger_bounds);
                component(move |cx| {
                    let pv = cx.read(popup_visual).expect("popup visual").clone();
                    let use_spring = pv.style.spring_motion;
                    let entrance = (!use_spring).then(|| {
                        EntranceMotion::new(cx, pv.animations_enabled, cfg.transition_duration)
                    });
                    let spring = use_spring.then(|| {
                        PopupMorphSpring::new(
                            cx,
                            effective_open,
                            exiting,
                            None,
                            PopupOpeningMode::Stretch,
                            pv.animations_enabled,
                        )
                    });
                    let panel_bounds: Rc<Cell<Option<SurfaceRect>>> = Rc::new(Cell::new(None));
                    let check_icon = resolved_icons.resolve(BuiltinIcon::Check);

                    let mut popup_shell = div()
                        .max_h(max_popup_height)
                        .relative()
                        .flex()
                        .flex_col()
                        .items_stretch()
                        .pointer_events(Property::from_signal(effective_open, |&o| {
                            if o {
                                PointerEvents::Auto
                            } else {
                                PointerEvents::None
                            }
                        }))
                        .bind_base_style(popup_visual, true, move |v, s| {
                            let st = &v.style;
                            let styled = s
                                .min_w(st.min_width)
                                .rounded(st.radius)
                                .bg(Background::Fixed(if use_spring {
                                    solor::Fill::Solid(solor::rgba(0))
                                } else {
                                    st.bg.clone()
                                }))
                                .border(st.border_width)
                                .border_style(if st.border_width.get() > 0.0 {
                                    st.border_style
                                } else {
                                    BorderStyle::None
                                })
                                .border_color(if use_spring {
                                    solor::rgba(0)
                                } else {
                                    st.border_color
                                });
                            if !use_spring {
                                styled.shadow(Rc::clone(&st.shadows))
                            } else {
                                styled
                            }
                        });
                    if let Some(sp) = spring.clone() {
                        let sample_sig = sp.sample();
                        let panel_bounds_paint = Rc::clone(&panel_bounds);
                        let trigger_bounds_paint = Rc::clone(&trigger_bounds);
                        let panel_bounds_step = Rc::clone(&panel_bounds);
                        let trigger_bounds_step = Rc::clone(&trigger_bounds);
                        popup_shell = popup_shell
                            .paint(move |paint_cx| {
                                let pb = paint_cx.view_bounds();
                                panel_bounds_paint.set(Some(pb));
                                let v = paint_cx.read(popup_visual)?;
                                let sample = *paint_cx.read(sample_sig)?;
                                let (panel_box, trig_box) = relative_trigger_box(
                                    pb,
                                    trigger_bounds_paint.get(),
                                    overlay_placement,
                                    overlay_alignment,
                                );
                                let geom =
                                    sample.evaluate(panel_box, trig_box, v.style.radius.get());
                                paint_morphed_surface_chrome(
                                    paint_cx,
                                    geom.origin,
                                    geom.size,
                                    px(geom.radius),
                                    &v.style.shadows,
                                    geom.shadow_fade,
                                    &v.style.bg,
                                    v.style.border_width,
                                    v.style.border_style,
                                    v.style.border_color,
                                    geom.glass_fade,
                                    |cx| {
                                        if let Some(backdrop) = &v.style.backdrop {
                                            backdrop.paint_in_morphed(
                                                cx,
                                                geom.origin,
                                                geom.size,
                                                Some(geom.shader_radius),
                                                None,
                                                geom.glass_fade,
                                            )?;
                                        }
                                        Ok(())
                                    },
                                )
                            })
                            .on_frame_when(sp.needs_tick(cx), move |now, cx| {
                                let r = cx.read(popup_visual)?.style.radius.get();
                                sp.step(
                                    now,
                                    PopupMorphTarget {
                                        panel: panel_bounds_step.get(),
                                        trigger: trigger_bounds_step.get(),
                                        placement: overlay_placement,
                                        alignment: overlay_alignment,
                                        panel_radius: r,
                                    },
                                    cx,
                                )
                            });
                    } else if let Some(ent) = entrance {
                        popup_shell = popup_shell
                            .opacity(Property::from_signal(ent.progress(), |&p| p))
                            .transform(Property::from_signal(ent.progress(), move |&p| {
                                placement_entrance_transform(overlay_placement, p, 6.0)
                            }))
                            .on_frame_when(ent.active(), move |now, cx| ent.step(now, cx));
                        popup_shell = crate::appearance::attach_surface_backdrop(
                            popup_shell,
                            popup_visual,
                            |v| v.style.backdrop.as_ref(),
                            cx,
                        );
                    }
                    if overlay_match_width {
                        popup_shell = popup_shell.w_full();
                    }

                    let mut list = div()
                        .flex_1()
                        .min_h(px(0.0))
                        .overflow_y_scroll()
                        .track_scroll(&scroll_handle)
                        .flex()
                        .flex_col()
                        .items_stretch()
                        .bind_base_style(popup_visual, true, |v, s| {
                            let st = &v.style;
                            s.pt(st.padding.top)
                                .pr(st.padding.right)
                                .pb(st.padding.bottom)
                                .pl(st.padding.left)
                                .gap(st.gap)
                        })
                        .role(Role::ListBox)
                        .track_semantics(listbox_sem)
                        .labelled_by(trigger_sem);
                    if let Some(sp) = spring.as_ref() {
                        let pose_sig = sp.content_pose();
                        let active_sig = sp.active();
                        let content_tr = cx
                            .derived(move |r| {
                                if !*r.read(active_sig)? {
                                    Ok(Rc::from([]))
                                } else {
                                    let (tx, ty, sx, sy, _) = *r.read(pose_sig)?;
                                    Ok(Rc::from([
                                        Transform::Translate(px(tx).into(), px(ty).into()),
                                        Transform::Scale(sx, sy),
                                    ]))
                                }
                            })
                            .expect("select list transform");
                        list = list
                            .transform_origin_x(percent(50.0))
                            .transform_origin_y(percent(50.0))
                            .opacity(Property::from_signal(pose_sig, |&(_, _, _, _, op)| op))
                            .transform(Property::from_signal(content_tr, Clone::clone));
                    }

                    if options.is_empty() {
                        list = list.child(
                            div()
                                .bind_base_style(popup_visual, true, |v, s| {
                                    s.px(v.style.empty_px).py(v.style.empty_py)
                                })
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_center()
                                .child(text(empty_label.clone()).bind_base_style(
                                    popup_visual,
                                    true,
                                    |v, s| {
                                        s.text_size(v.style.empty_font_size)
                                            .text_color(v.style.empty_fg)
                                    },
                                )),
                        );
                        return popup_shell.child(list);
                    }

                    for (idx, opt) in options.iter().enumerate() {
                        let opt_value = opt.value.clone();
                        let opt_disabled = opt.disabled;
                        let opt_hovered = cx.signal(false);
                        let opt_pressed = cx.signal(false);
                        let is_selected = cx
                            .derived(
                                move |r| Ok(r.read(selected_sig)?.as_ref() == Some(&opt_value)),
                            )
                            .expect("option selected signal");
                        let is_highlighted = cx
                            .derived(move |r| Ok(*r.read(highlighted)? == Some(idx)))
                            .expect("option highlighted signal");
                        let opt_visual = cx
                            .derived({
                                let cfg = Rc::clone(&cfg);
                                move |r| {
                                    compute_option_visual(
                                        r,
                                        &cfg,
                                        opt_disabled,
                                        is_selected,
                                        is_highlighted,
                                        opt_hovered,
                                        opt_pressed,
                                    )
                                }
                            })
                            .expect("option visual signal");

                        let check_fg_sig = cx
                            .derived(move |r| Ok(r.read(opt_visual)?.check_fg))
                            .expect("check fg");
                        let icon_fg_sig = cx
                            .derived(move |r| Ok(r.read(opt_visual)?.icon_fg))
                            .expect("icon fg");

                        let check_el = check_icon.render(
                            &IconContext {
                                size: Property::from_signal(opt_visual, |v| {
                                    Length::from(v.check_size)
                                }),
                                color: check_fg_sig,
                            },
                            cx,
                        );
                        let check_slot = div()
                            .bind_base_style(opt_visual, true, |v, s| {
                                s.w(v.check_size).h(v.check_size)
                            })
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_center()
                            .flex_shrink(0.0)
                            .child(
                                div()
                                    .display(Property::from_signal(is_selected, |&sel| {
                                        if sel { Display::Flex } else { Display::None }
                                    }))
                                    .child(check_el),
                            );

                        let mut label_col = div()
                            .flex_grow(1.0)
                            .flex_shrink(1.0)
                            .min_w(px(0.0))
                            .flex()
                            .flex_col()
                            .items_stretch()
                            .gap(px(2.0))
                            .child(
                                text(opt.label.clone())
                                    .bind_base_style(opt_visual, true, |v, s| {
                                        s.text_size(v.font_size)
                                            .font_weight(v.font_weight)
                                            .text_color(v.fg)
                                    })
                                    .truncate(),
                            );
                        if let Some(desc) = &opt.description {
                            label_col = label_col.child(
                                text(desc.clone())
                                    .bind_base_style(opt_visual, true, |v, s| {
                                        s.text_size(v.description_font_size)
                                            .text_color(v.description_fg)
                                    })
                                    .truncate(),
                            );
                        }

                        let feedback = LazyFeedback::new(cx);
                        let feedback_down = feedback.clone();

                        let mut row = div()
                            .relative()
                            .overflow_hidden()
                            .bind_base_style(opt_visual, true, |v, s| {
                                s.min_h(v.min_height)
                                    .px(v.padding_x)
                                    .py(v.padding_y)
                                    .gap(v.gap)
                                    .rounded(v.radius)
                                    .bg(Background::Fixed(v.bg.clone()))
                                    .opacity(v.opacity)
                                    .cursor(v.cursor)
                            })
                            .flex()
                            .flex_row()
                            .items_center()
                            .flex_shrink(0.0)
                            .role(Role::ListBoxOption)
                            .label(opt.label.clone())
                            .selected(Property::from_signal(is_selected, |&s| s))
                            .disabled(opt_disabled)
                            .child(check_slot);

                        if let Some(icon) = &opt.icon {
                            let icon_el = icon.render(
                                &IconContext {
                                    size: Property::from_signal(opt_visual, |v| {
                                        Length::from(v.icon_size)
                                    }),
                                    color: icon_fg_sig,
                                },
                                cx,
                            );
                            row = row.child(icon_el);
                        }

                        row = row.child(label_col);

                        if !opt_disabled {
                            let commit = Rc::clone(&commit_index);
                            let commit_sem = Rc::clone(&commit_index);
                            row = row
                                .on_hover(move |entered, cx| {
                                    cx.set(opt_hovered, entered)?;
                                    if entered {
                                        cx.set(highlighted, Some(idx))?;
                                    }
                                    Ok(())
                                })
                                .on_pointer_down(move |event, cx| {
                                    if event.is_primary_action() {
                                        cx.set(opt_pressed, true)?;
                                        let spec = cx.read(opt_visual)?.feedback;
                                        feedback_down.begin(
                                            spec,
                                            Some(event.local_position()),
                                            cx,
                                        )?;
                                    }
                                    Ok(())
                                })
                                .on_pointer_up(move |_, cx| cx.set(opt_pressed, false))
                                .on_pointer_cancel(move |_, cx| cx.set(opt_pressed, false))
                                .on_click(move |cx| commit(idx, cx))
                                .on_semantic_action(move |action, cx| {
                                    if action.kind() == solor::semantics::SemanticActionKind::Click
                                    {
                                        commit_sem(idx, cx)?;
                                        return Ok(true);
                                    }
                                    Ok(false)
                                });
                        }

                        row = feedback.attach(
                            row,
                            opt_visual,
                            |v| v.feedback,
                            move |cx| Ok(*cx.read(opt_pressed)?),
                            cx,
                        );

                        list = list.child(row);
                    }
                    popup_shell.child(list).child(
                        ThemedScrollbar::vertical(&scroll_handle)
                            .variant("thin")
                            .overlay_vertical(px(4.0), px(4.0), px(2.0)),
                    )
                })
            }
        })
        .anchored(
            overlay_anchor,
            AnchorOptions::new()
                .placement(overlay_placement)
                .gap(px(4.0))
                .flip(true)
                .clamp(true)
                .match_anchor_width(overlay_match_width)
                .min_anchor_width(!overlay_match_width),
        )
        .dismiss_on_escape(true)
        .dismiss_on_outside_pointer(true)
        .on_dismiss({
            let set_open = Rc::clone(&set_open);
            move |cx| set_open(false, cx)
        });

        let mut trigger = div()
            .bind_base_style(trigger_visual, true, |v, s| {
                let st = &v.style;
                s.w(st.width)
                    .min_w(st.min_width)
                    .h(st.height)
                    .px(st.padding_x)
                    .gap(st.gap)
                    .rounded(st.radius)
                    .border(st.border_width)
                    .border_style(if st.border_width.get() > 0.0 {
                        st.border_style
                    } else {
                        BorderStyle::None
                    })
                    .border_color(st.border_color)
                    .bg(Background::Fixed(st.bg.clone()))
                    .shadow(Rc::clone(&st.shadows))
                    .opacity(st.opacity)
                    .outline_style(v.focus_ring.style)
                    .outline_width(v.focus_ring.width)
                    .outline_offset(v.focus_ring.offset)
                    .outline_color(v.focus_ring.color)
                    .cursor(st.cursor)
            })
            .paint({
                let trigger_bounds = Rc::clone(&trigger_bounds);
                move |paint_cx| {
                    trigger_bounds.set(Some(paint_cx.view_bounds()));
                    Ok(())
                }
            });
        trigger = crate::appearance::attach_surface_backdrop(
            trigger,
            trigger_visual,
            |v| v.style.backdrop.as_ref(),
            cx,
        );
        trigger = trigger
            .transition(
                [
                    TransitionProperty::BackgroundColor,
                    TransitionProperty::BorderColor,
                    TransitionProperty::Opacity,
                ],
                Transition::new(timing),
            )
            .flex()
            .flex_row()
            .items_center()
            .track_anchor(anchor)
            .role(Role::ComboBox)
            .track_semantics(trigger_sem)
            .label(accessible_label)
            .placeholder(self.placeholder)
            .value(Property::from_signal(trigger_value_sem, |s| s.clone()))
            .expanded(Property::from_signal(effective_open, |&v| v))
            .disabled(disabled_prop.clone())
            .controls(listbox_sem)
            .track_focus(trigger_focus)
            .key_context(key_context::SELECT)
            .on_hover(move |entered, cx| cx.set(hovered, entered))
            .on_focus_visible(move |visible, cx| cx.set(focus_visible, visible))
            .on_blur(move |cx| cx.set(focus_visible, false))
            .child(trigger_leading_icon)
            .child(
                div().flex_1().min_w(px(0.0)).child(
                    text(Property::from_signal(trigger_text, |s| s.clone()))
                        .bind_base_style(trigger_visual, true, |v, s| {
                            s.text_size(v.style.font_size)
                                .font_weight(v.style.font_weight)
                        })
                        .text_color(Property::from_signal(trigger_text_color, |&c| c))
                        .truncate(),
                ),
            )
            .child(chevron_slot)
            .overlay(popup_overlay);

        trigger = trigger.on_key_down({
            let options = Rc::clone(&options);
            let disabled_prop = disabled_prop.clone();
            let set_open = Rc::clone(&set_open);
            let commit = Rc::clone(&commit_index);
            let typeahead = Rc::clone(&typeahead);
            let key_bindings: Rc<[(Shortcut, SelectAction)]> = Rc::from(self.key_bindings);
            move |event, cx| {
                if disabled_prop.read_in(cx)? {
                    return Ok(());
                }
                let is_open = *cx.read(effective_open)?;
                if event.key == Key::Named(NamedKey::Tab) {
                    if is_open {
                        set_open(false, cx)?;
                    }
                    return Ok(());
                }
                if let Some((_, action)) = key_bindings.iter().rev().find(|(s, _)| s.matches(event))
                {
                    match action {
                        SelectAction::Dismiss if is_open => {
                            set_open(false, cx)?;
                            cx.prevent_default();
                        }
                        SelectAction::Confirm => {
                            if !is_open {
                                set_open(true, cx)?;
                            } else if let Some(idx) = *cx.read(highlighted)? {
                                commit(idx, cx)?;
                            } else {
                                set_open(false, cx)?;
                            }
                            cx.prevent_default();
                        }
                        SelectAction::Next => {
                            if !is_open {
                                set_open(true, cx)?;
                            } else {
                                let cur = *cx.read(highlighted)?;
                                if let Some(next) = step_enabled(&options, cur, 1) {
                                    cx.set(highlighted, Some(next))?;
                                    reveal_index(next, cx)?;
                                }
                            }
                            cx.prevent_default();
                        }
                        SelectAction::Previous => {
                            if !is_open {
                                let initial_hl = cx
                                    .read(selected_option)?
                                    .and_then(|idx| (!options[idx].disabled).then_some(idx))
                                    .or_else(|| {
                                        (!options.is_empty())
                                            .then(|| {
                                                find_enabled(&options, options.len() - 1, false)
                                            })
                                            .flatten()
                                    });
                                set_open(true, cx)?;
                                if let Some(idx) = initial_hl {
                                    cx.set(highlighted, Some(idx))?;
                                    reveal_index(idx, cx)?;
                                }
                            } else {
                                let cur = *cx.read(highlighted)?;
                                if let Some(next) = step_enabled(&options, cur, -1) {
                                    cx.set(highlighted, Some(next))?;
                                    reveal_index(next, cx)?;
                                }
                            }
                            cx.prevent_default();
                        }
                        SelectAction::First if is_open => {
                            if let Some(first) = find_enabled(&options, 0, true) {
                                cx.set(highlighted, Some(first))?;
                                reveal_index(first, cx)?;
                            }
                            cx.prevent_default();
                        }
                        SelectAction::Last if is_open => {
                            if !options.is_empty()
                                && let Some(last) = find_enabled(&options, options.len() - 1, false)
                            {
                                cx.set(highlighted, Some(last))?;
                                reveal_index(last, cx)?;
                            }
                            cx.prevent_default();
                        }
                        SelectAction::Dismiss | SelectAction::First | SelectAction::Last => {}
                    }
                    return Ok(());
                }
                if let Key::Character(ch) = event.key
                    && is_open
                    && !event.modifiers.control
                    && !event.modifiers.alt
                    && !event.modifiers.meta
                    && !ch.is_control()
                {
                    let cur = *cx.read(highlighted)?;
                    if let Some(next) = typeahead
                        .borrow_mut()
                        .push_and_find(ch, &options, cur, cx)?
                    {
                        cx.set(highlighted, Some(next))?;
                        reveal_index(next, cx)?;
                    }
                    cx.prevent_default();
                }
                Ok(())
            }
        });

        if let Some(decorator) = self.decorator {
            trigger = decorator(trigger, cx);
        }
        trigger.style().refine(&self.user_style);

        trigger.pressable(press_behavior)
    }
}
