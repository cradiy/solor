//! Searchable, keyboard-navigable dropdown combobox (`Combobox`) supporting strict selection
//! and optional custom free-text submission.
use std::{cell::Cell, rc::Rc, time::Duration};

use anyhow::Result;
use solor::{
    AbsoluteLength, AnchorHandle, AnchorOptions, Context, Fill, FocusHandle, IntoElement, Length,
    ListScrollHandle, Overlay, OverlayPlacement, ParentElement, Pixels, Pressable, ReadContext,
    Render, Rgba, ScrollAlignment, SemanticHandle, SharedString, Signal, Styled, component, div,
    keyboard::{Key, NamedKey, Shortcut},
    px, rgb,
    semantics::{Role, SemanticActionKind},
    style::{Background, BorderStyle, BoxShadow, Cursor, Display, Property},
    text,
    text::TextInputState,
    variable_list,
};

use super::{
    TextInput, ThemedScrollbar,
    picker::{
        FilteredPicker, PickerCandidate, PickerRow, PickerRowKey, filter_and_group,
        step_picker_enabled,
    },
    shared::{
        EntranceMotion, IntoSelectionValue, PatchValidationCache, SelectionValue,
        build_resolve_context, build_state_selector, key_context, placement_entrance_transform,
        read_dynamic_style, resolve_material_mode, resolve_with_layers, resolved_color,
        resolved_opacity, resolved_px, resolved_shadows, validate_component_style,
    },
};
use crate::{
    icon::{BuiltinIcon, IconContext, IconSource, WidgetIcons, resolve_icons},
    style::{
        ComputedStyle, MaterialMode, Part, Resolved, ResolvedGradient, StylePatch, Token,
        WidgetStyled,
    },
    theme::{
        ControlSize, MaterialPreference, ResolveContext, StyleError, ThemeRuntime, ThemeScope,
        resolve_runtime, resolve_scope_stack,
    },
};

type ChangeCallback = Rc<dyn Fn(SharedString, &mut Context<'_>) -> Result<()>>;
type ClearCallback = Rc<dyn Fn(&mut Context<'_>) -> Result<()>>;
type QueryChangeCallback = Rc<dyn Fn(SharedString, &mut Context<'_>) -> Result<()>>;
type SubmitCallback = Rc<dyn Fn(SharedString, &mut Context<'_>) -> Result<()>>;
type OpenChangeCallback = Rc<dyn Fn(bool, &mut Context<'_>) -> Result<()>>;
type ResolvedComboboxParts =
    std::result::Result<(Vec<ComputedStyle>, bool, MaterialMode), StyleError>;

const COMBOBOX_PARTS: &[&str] = &[
    "popup",
    "group",
    "option",
    "option_description",
    "check",
    "icon",
    "chevron",
    "empty",
];

const DEFAULT_ROW_ESTIMATE_PX: f32 = 34.0;
const DESCRIPTION_EXTRA_HEIGHT_PX: f32 = 16.0;
const POPUP_VERTICAL_PADDING_PX: f32 = 10.0;

/// One selectable option inside a [`Combobox`] popup.
#[derive(Clone, Debug)]
pub struct ComboboxOption {
    /// Unique value emitted to [`Combobox::on_change`] when chosen.
    pub value: SharedString,
    /// Primary display label shown in the input and option row.
    pub label: SharedString,
    /// Optional secondary description line shown below [`Self::label`].
    pub description: Option<SharedString>,
    /// Extra whitespace-separated terms matched alongside `label` and `description`.
    pub keywords: SharedString,
    /// Optional section heading grouping related options together.
    pub group: Option<SharedString>,
    /// Optional leading icon rendered inside the option row.
    pub icon: Option<IconSource>,
    /// Disables selection and keyboard highlighting for this individual option.
    pub disabled: bool,
}

impl ComboboxOption {
    /// Creates an enabled option with `value` and display `label`.
    pub fn new(value: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            description: None,
            keywords: SharedString::from_static(""),
            group: None,
            icon: None,
            disabled: false,
        }
    }

    /// Sets an optional secondary description displayed below [`Self::label`] inside the popup.
    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Sets extra search keywords matched during local filtering.
    pub fn keywords(mut self, keywords: impl Into<SharedString>) -> Self {
        self.keywords = keywords.into();
        self
    }

    /// Assigns this option to a named visual group section.
    pub fn group(mut self, group: impl Into<SharedString>) -> Self {
        self.group = Some(group.into());
        self
    }

    /// Sets a leading icon displayed next to [`Self::label`] inside the popup.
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
enum ComboboxOptionsSource {
    Fixed(Rc<[ComboboxOption]>),
    Signal(Signal<Vec<ComboboxOption>>),
    Property(Property<Vec<ComboboxOption>>),
}

impl ComboboxOptionsSource {
    fn read_rc(&self, r: &ReadContext<'_>) -> Result<Rc<[ComboboxOption]>> {
        match self {
            Self::Fixed(options) => Ok(Rc::clone(options)),
            Self::Signal(sig) => Ok(Rc::from(r.read(*sig)?.as_slice())),
            Self::Property(prop) => Ok(Rc::from(r.read_prop(prop)?.as_slice())),
        }
    }

    fn read_in(&self, cx: &Context<'_>) -> Result<Rc<[ComboboxOption]>> {
        match self {
            Self::Fixed(options) => Ok(Rc::clone(options)),
            Self::Signal(sig) => Ok(Rc::from(cx.read(*sig)?.as_slice())),
            Self::Property(prop) => Ok(Rc::from(prop.read_in(cx)?.as_slice())),
        }
    }
}

/// Opaque options source produced by [`IntoComboboxOptions`].
#[doc(hidden)]
#[derive(Clone)]
pub struct ComboboxOptions(ComboboxOptionsSource);

/// Converts vectors, slices, signals, or properties of [`ComboboxOption`] into a [`Combobox`] source.
pub trait IntoComboboxOptions {
    #[doc(hidden)]
    fn into_combobox_options(self) -> ComboboxOptions;
}

impl IntoComboboxOptions for Vec<ComboboxOption> {
    fn into_combobox_options(self) -> ComboboxOptions {
        ComboboxOptions(ComboboxOptionsSource::Fixed(Rc::from(self)))
    }
}

impl IntoComboboxOptions for Rc<[ComboboxOption]> {
    fn into_combobox_options(self) -> ComboboxOptions {
        ComboboxOptions(ComboboxOptionsSource::Fixed(self))
    }
}

impl IntoComboboxOptions for Signal<Vec<ComboboxOption>> {
    fn into_combobox_options(self) -> ComboboxOptions {
        ComboboxOptions(ComboboxOptionsSource::Signal(self))
    }
}

impl IntoComboboxOptions for Property<Vec<ComboboxOption>> {
    fn into_combobox_options(self) -> ComboboxOptions {
        ComboboxOptions(ComboboxOptionsSource::Property(self))
    }
}

/// Keyboard navigation and selection actions supported by [`Combobox`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ComboboxAction {
    /// Open the suggestion popup when closed.
    Open,
    /// Highlight the previous enabled option (or open highlighting the current/last option).
    Previous,
    /// Highlight the next enabled option (or open the popup).
    Next,
    /// Highlight the first enabled option when open.
    First,
    /// Highlight the last enabled option when open.
    Last,
    /// Commit the highlighted option (or custom text / open popup when closed).
    Confirm,
    /// Close the popup and restore display text in strict mode.
    Dismiss,
}

fn default_combobox_bindings() -> Vec<(Shortcut, ComboboxAction)> {
    vec![
        (Key::ArrowUp.into(), ComboboxAction::Previous),
        (Key::ArrowDown.into(), ComboboxAction::Next),
        (Key::Enter.into(), ComboboxAction::Confirm),
        (Key::Escape.into(), ComboboxAction::Dismiss),
    ]
}

/// Sub-part selectors exposed by [`Combobox`] through [`WidgetStyled::part`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ComboboxPart {
    /// Floating anchored popup container.
    Popup,
    /// Section group header row inside the popup.
    Group,
    /// Individual selectable option row inside the popup.
    Option,
    /// Secondary description text inside an option row.
    OptionDescription,
    /// Leading checkmark shown on the currently selected option row.
    Check,
    /// Optional leading icon inside an option row.
    Icon,
    /// Trailing chevron toggle icon inside the input slot.
    Chevron,
    /// Empty or loading message displayed inside the popup.
    Empty,
}

impl Part for ComboboxPart {
    fn name(&self) -> &str {
        match self {
            Self::Popup => "popup",
            Self::Group => "group",
            Self::Option => "option",
            Self::OptionDescription => "option_description",
            Self::Check => "check",
            Self::Icon => "icon",
            Self::Chevron => "chevron",
            Self::Empty => "empty",
        }
    }
}

#[derive(Clone)]
struct ComboboxStyleConfig {
    runtime: ThemeRuntime,
    ancestor_scopes: Rc<[ThemeScope]>,
    instance_scopes: Vec<ThemeScope>,
    variant: Option<String>,
    size_layer: Option<StylePatch>,
    instance_patch: StylePatch,
    validation_cache: PatchValidationCache,
    dynamic_patch: Option<Signal<StylePatch>>,
    material_pref: MaterialPreference,
    full_width: bool,
    transition_duration: Duration,
}

impl ComboboxStyleConfig {
    fn resolve_parts(
        &self,
        r: &ReadContext<'_>,
        states: &crate::style::StateSelector,
        parts: &[Option<&str>],
    ) -> Result<ResolvedComboboxParts> {
        let state = r.read(self.runtime.state_signal())?;
        let material_mode = resolve_material_mode(r, self.runtime, self.material_pref)?;
        let dynamic_style = read_dynamic_style(r, self.dynamic_patch)?;

        let build = || -> std::result::Result<_, StyleError> {
            let recipe = state.styles.recipe("combobox")?;
            if recipe
                .parts
                .iter()
                .any(|part| !COMBOBOX_PARTS.contains(&part.as_str()))
            {
                return Err(StyleError::new(
                    "combobox.parts",
                    "unsupported combobox part",
                ));
            }

            let context =
                build_resolve_context(state, &self.ancestor_scopes, &self.instance_scopes)?;
            self.validation_cache.validate(
                state.revision,
                &self.instance_patch,
                &context,
                COMBOBOX_PARTS,
            )?;
            if let Some(dynamic) = dynamic_style {
                dynamic.validate(&context, COMBOBOX_PARTS)?;
            }

            let variant = self.variant.as_deref();
            let mut resolved = Vec::with_capacity(parts.len());
            for part in parts {
                resolved.push(resolve_with_layers(
                    recipe,
                    variant,
                    material_mode,
                    self.size_layer.as_ref(),
                    &self.instance_patch,
                    dynamic_style,
                    &context,
                    states,
                    *part,
                )?);
            }
            Ok((
                resolved,
                !state.reduced_motion && !self.transition_duration.is_zero(),
                material_mode,
            ))
        };

        Ok(build())
    }
}

#[derive(Clone, Debug, PartialEq)]
struct ComboboxVisual {
    width: Length,
    min_width: Length,
    chevron_size: Length,
    chevron_fg: Rgba,
    popup_padding_x: AbsoluteLength,
    popup_padding_y: Pixels,
    popup_radius: AbsoluteLength,
    popup_border_width: AbsoluteLength,
    popup_border_style: BorderStyle,
    popup_border_color: Rgba,
    popup_bg: Fill,
    popup_shadows: Rc<[BoxShadow]>,
    group_min_height: Pixels,
    group_padding_top: AbsoluteLength,
    group_padding_bottom: AbsoluteLength,
    group_padding_left: AbsoluteLength,
    group_padding_right: AbsoluteLength,
    group_font_size: AbsoluteLength,
    group_font_weight: u16,
    group_fg: Rgba,
    empty_px: AbsoluteLength,
    empty_py: AbsoluteLength,
    empty_font_size: AbsoluteLength,
    empty_fg: Rgba,
    option_min_height: Pixels,
    animations_enabled: bool,
}

impl ComboboxVisual {
    fn error_fallback() -> Self {
        let err = rgb(0xb91c1c);
        Self {
            width: px(240.0).into(),
            min_width: px(140.0).into(),
            chevron_size: Length::from(px(14.0)),
            chevron_fg: rgb(0x626c7b),
            popup_padding_x: px(4.0).into(),
            popup_padding_y: px(4.0),
            popup_radius: px(8.0).into(),
            popup_border_width: px(1.0).into(),
            popup_border_style: BorderStyle::Solid,
            popup_border_color: err,
            popup_bg: Fill::Solid(rgb(0xffffff)),
            popup_shadows: Rc::from([]),
            group_min_height: px(24.0),
            group_padding_top: px(6.0).into(),
            group_padding_bottom: px(3.0).into(),
            group_padding_left: px(10.0).into(),
            group_padding_right: px(10.0).into(),
            group_font_size: px(11.5).into(),
            group_font_weight: 600,
            group_fg: rgb(0x626c7b),
            empty_px: px(12.0).into(),
            empty_py: px(14.0).into(),
            empty_font_size: px(13.0).into(),
            empty_fg: err,
            option_min_height: px(32.0),
            animations_enabled: false,
        }
    }
}

fn fill_of(gradient: &Option<ResolvedGradient>, bg: &Resolved<Rgba>, default: Rgba) -> Fill {
    if let Some(grad) = gradient {
        Fill::Gradient(grad.to_solor(0.0))
    } else {
        Fill::Solid(resolved_color(bg, default))
    }
}

fn compute_combobox_visual(
    r: &ReadContext<'_>,
    cfg: &ComboboxStyleConfig,
    disabled_prop: &Property<bool>,
) -> Result<ComboboxVisual> {
    let disabled = r.read_prop(disabled_prop)?;
    let states = build_state_selector(disabled, false, false, false, false, false);
    let resolved = cfg.resolve_parts(
        r,
        &states,
        &[
            None,
            Some("chevron"),
            Some("popup"),
            Some("group"),
            Some("option"),
            Some("empty"),
        ],
    )?;

    let Ok((parts, animations_enabled, _)) = resolved else {
        return Ok(ComboboxVisual::error_fallback());
    };

    let root = &parts[0];
    let chevron = &parts[1];
    let popup = &parts[2];
    let group = &parts[3];
    let option = &parts[4];
    let empty = &parts[5];

    let width = if cfg.full_width {
        Length::Percent(100.0)
    } else {
        match root.width {
            Resolved::Value(w) => Length::from(w),
            Resolved::Clear => Length::Auto,
            Resolved::Unset => Length::from(px(240.0)),
        }
    };

    Ok(ComboboxVisual {
        width,
        min_width: Length::from(resolved_px(&root.min_width, 140.0)),
        chevron_size: Length::from(resolved_px(&chevron.width, 14.0)),
        chevron_fg: resolved_color(&chevron.foreground, rgb(0x626c7b)),
        popup_padding_x: resolved_px(&popup.padding_left, 4.0).into(),
        popup_padding_y: resolved_px(&popup.padding_top, 4.0),
        popup_radius: resolved_px(&popup.radius, 8.0).into(),
        popup_border_width: resolved_px(&popup.border_width, 1.0).into(),
        popup_border_style: popup.border_style.unwrap_or(BorderStyle::Solid),
        popup_border_color: resolved_color(&popup.border_color, rgb(0xe7e9ee)),
        popup_bg: fill_of(&popup.background_gradient, &popup.background, rgb(0xffffff)),
        popup_shadows: resolved_shadows(&popup.shadows),
        group_min_height: resolved_px(&group.min_height, 24.0),
        group_padding_top: resolved_px(&group.padding_top, 6.0).into(),
        group_padding_bottom: resolved_px(&group.padding_bottom, 3.0).into(),
        group_padding_left: resolved_px(&group.padding_left, 10.0).into(),
        group_padding_right: resolved_px(&group.padding_right, 10.0).into(),
        group_font_size: resolved_px(&group.font_size, 11.5).into(),
        group_font_weight: group.font_weight.unwrap_or(600),
        group_fg: resolved_color(&group.foreground, rgb(0x626c7b)),
        empty_px: resolved_px(&empty.padding_left, 12.0).into(),
        empty_py: resolved_px(&empty.padding_top, 14.0).into(),
        empty_font_size: resolved_px(&empty.font_size, 13.0).into(),
        empty_fg: resolved_color(&empty.foreground, rgb(0x626c7b)),
        option_min_height: resolved_px(&option.min_height, 32.0),
        animations_enabled,
    })
}

#[derive(Clone, Debug, PartialEq)]
struct ComboboxOptionVisual {
    min_height: AbsoluteLength,
    padding_x: AbsoluteLength,
    padding_y: AbsoluteLength,
    gap: AbsoluteLength,
    radius: AbsoluteLength,
    bg: Fill,
    opacity: f32,
    fg: Rgba,
    font_size: AbsoluteLength,
    font_weight: u16,
    desc_fg: Rgba,
    desc_font_size: AbsoluteLength,
    check_size: Length,
    check_fg: Rgba,
    icon_size: Length,
    icon_fg: Rgba,
    cursor: Cursor,
}

impl ComboboxOptionVisual {
    fn error_fallback(disabled: bool, selected: bool, highlighted: bool) -> Self {
        let bg = if selected {
            rgb(0xeaf3ff)
        } else if highlighted && !disabled {
            rgb(0xe9ecf1)
        } else {
            Rgba::new(0, 0, 0, 0)
        };
        let fg = if disabled {
            rgb(0x929292)
        } else if selected {
            rgb(0x0958d9)
        } else {
            rgb(0x202126)
        };
        Self {
            min_height: px(32.0).into(),
            padding_x: px(10.0).into(),
            padding_y: px(6.0).into(),
            gap: px(8.0).into(),
            radius: px(6.0).into(),
            bg: Fill::Solid(bg),
            opacity: if disabled { 0.55 } else { 1.0 },
            fg,
            font_size: px(14.0).into(),
            font_weight: if selected { 500 } else { 400 },
            desc_fg: rgb(0x626c7b),
            desc_font_size: px(12.0).into(),
            check_size: Length::from(px(14.0)),
            check_fg: fg,
            icon_size: Length::from(px(15.0)),
            icon_fg: fg,
            cursor: if disabled {
                Cursor::NotAllowed
            } else {
                Cursor::Pointer
            },
        }
    }
}

fn compute_option_visual(
    r: &ReadContext<'_>,
    cfg: &ComboboxStyleConfig,
    disabled: bool,
    selected: Signal<bool>,
    highlighted: Signal<bool>,
) -> Result<ComboboxOptionVisual> {
    let is_selected = *r.read(selected)?;
    let is_highlighted = !disabled && *r.read(highlighted)?;
    let states = build_state_selector(disabled, is_highlighted, false, false, is_selected, false);
    let resolved = cfg.resolve_parts(
        r,
        &states,
        &[
            Some("option"),
            Some("option_description"),
            Some("check"),
            Some("icon"),
        ],
    )?;

    let Ok((parts, _, _)) = resolved else {
        return Ok(ComboboxOptionVisual::error_fallback(
            disabled,
            is_selected,
            is_highlighted,
        ));
    };

    let option = &parts[0];
    let desc = &parts[1];
    let check = &parts[2];
    let icon = &parts[3];
    let fg = resolved_color(&option.foreground, rgb(0x202126));

    Ok(ComboboxOptionVisual {
        min_height: resolved_px(&option.min_height, 32.0).into(),
        padding_x: resolved_px(&option.padding_left, 10.0).into(),
        padding_y: resolved_px(&option.padding_top, 6.0).into(),
        gap: resolved_px(&option.gap, 8.0).into(),
        radius: resolved_px(&option.radius, 6.0).into(),
        bg: fill_of(
            &option.background_gradient,
            &option.background,
            Rgba::new(0, 0, 0, 0),
        ),
        opacity: resolved_opacity(&option.opacity, 1.0),
        fg,
        font_size: resolved_px(&option.font_size, 14.0).into(),
        font_weight: option.font_weight.unwrap_or(400),
        desc_fg: resolved_color(&desc.foreground, rgb(0x626c7b)),
        desc_font_size: resolved_px(&desc.font_size, 12.0).into(),
        check_size: Length::from(resolved_px(&check.width, 14.0)),
        check_fg: resolved_color(&check.foreground, fg),
        icon_size: Length::from(resolved_px(&icon.width, 15.0)),
        icon_fg: resolved_color(&icon.foreground, fg),
        cursor: if disabled {
            Cursor::NotAllowed
        } else {
            Cursor::Pointer
        },
    })
}

/// Searchable dropdown selection widget with virtualized popup options, optional grouping,
/// custom free-text support, and customizable keyboard bindings (`"combobox"` recipe).
pub struct Combobox {
    value: SelectionValue,
    options: ComboboxOptionsSource,
    query_state: Option<Signal<TextInputState>>,
    placeholder: Property<SharedString>,
    empty_label: Property<SharedString>,
    loading: Property<bool>,
    loading_label: Property<SharedString>,
    disabled: Property<bool>,
    clearable: bool,
    filtering: bool,
    allow_custom_value: bool,
    open_on_focus: bool,
    open: Option<Signal<bool>>,
    on_change: Option<ChangeCallback>,
    on_clear: Option<ClearCallback>,
    on_query_change: Option<QueryChangeCallback>,
    on_submit: Option<SubmitCallback>,
    on_open_change: Option<OpenChangeCallback>,
    size: Option<ControlSize>,
    full_width: bool,
    max_popup_height: Pixels,
    placement: OverlayPlacement,
    match_trigger_width: bool,
    variant: Option<String>,
    icons: WidgetIcons,
    accessible_label: Option<Property<SharedString>>,
    focus_handle: Option<FocusHandle>,
    key_bindings: Vec<(Shortcut, ComboboxAction)>,
    scopes: Vec<ThemeScope>,
    theme: Option<ThemeRuntime>,
    material: MaterialPreference,
    style: StylePatch,
    dynamic_style: Option<Signal<StylePatch>>,
    transition_duration: Duration,
}

impl Combobox {
    /// Creates a searchable combobox bound to reactive/static `value` and `options`.
    pub fn new(value: impl IntoSelectionValue, options: impl IntoComboboxOptions) -> Self {
        Self {
            value: value.into_selection_value(),
            options: options.into_combobox_options().0,
            query_state: None,
            placeholder: SharedString::from("Search or select...").into(),
            empty_label: SharedString::from("No matching options").into(),
            loading: false.into(),
            loading_label: SharedString::from("Loading...").into(),
            disabled: false.into(),
            clearable: false,
            filtering: true,
            allow_custom_value: false,
            open_on_focus: true,
            open: None,
            on_change: None,
            on_clear: None,
            on_query_change: None,
            on_submit: None,
            on_open_change: None,
            size: None,
            full_width: false,
            max_popup_height: px(280.0),
            placement: OverlayPlacement::Below,
            match_trigger_width: true,
            variant: None,
            icons: WidgetIcons::default(),
            accessible_label: None,
            focus_handle: None,
            key_bindings: default_combobox_bindings(),
            scopes: Vec::new(),
            theme: None,
            material: MaterialPreference::Follow,
            style: StylePatch::default(),
            dynamic_style: None,
            transition_duration: Duration::from_millis(120),
        }
    }

    /// Sets placeholder text shown in the input when empty.
    pub fn placeholder(mut self, text: impl Into<Property<SharedString>>) -> Self {
        self.placeholder = text.into();
        self
    }

    /// Sets the message displayed inside the popup when no options match.
    pub fn empty_label(mut self, text: impl Into<Property<SharedString>>) -> Self {
        self.empty_label = text.into();
        self
    }

    /// Controls whether the popup shows the loading placeholder and blocks item activation.
    pub fn loading(mut self, loading: impl Into<Property<bool>>) -> Self {
        self.loading = loading.into();
        self
    }

    /// Sets the message shown while [`Self::loading`] is true.
    pub fn loading_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.loading_label = label.into();
        self
    }

    /// Controls whether the combobox ignores pointer, keyboard, and semantic interaction.
    pub fn disabled(mut self, disabled: impl Into<Property<bool>>) -> Self {
        self.disabled = disabled.into();
        self
    }

    /// Shows a trailing clear button inside the input when non-empty and editable.
    pub fn clearable(mut self, clearable: bool) -> Self {
        self.clearable = clearable;
        self
    }

    /// Enables (`true`, default) or disables local substring/relevance filtering.
    pub fn filter(mut self, enabled: bool) -> Self {
        self.filtering = enabled;
        self
    }

    /// Allows committing arbitrary typed text on `Enter` even when no option matches (`false` by default).
    pub fn allow_custom_value(mut self, allow: bool) -> Self {
        self.allow_custom_value = allow;
        self
    }

    /// Opens the popup automatically when the input receives keyboard focus (`true` by default).
    pub fn open_on_focus(mut self, open_on_focus: bool) -> Self {
        self.open_on_focus = open_on_focus;
        self
    }

    /// Binds an external boolean signal controlling whether the popup is open.
    pub fn open(mut self, open: Signal<bool>) -> Self {
        self.open = Some(open);
        self
    }

    /// Binds an external [`Signal<TextInputState>`] for reading or controlling input text.
    pub fn query_state(mut self, state: Signal<TextInputState>) -> Self {
        self.query_state = Some(state);
        self
    }

    /// Registers a callback invoked when an option is chosen (or custom text committed).
    pub fn on_change(
        mut self,
        handler: impl Fn(SharedString, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }

    /// Registers a callback invoked when the clear button resets an active selection.
    pub fn on_clear(mut self, handler: impl Fn(&mut Context<'_>) -> Result<()> + 'static) -> Self {
        self.on_clear = Some(Rc::new(handler));
        self
    }

    /// Registers a callback invoked whenever typing modifies the filter query.
    pub fn on_query_change(
        mut self,
        handler: impl Fn(SharedString, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_query_change = Some(Rc::new(handler));
        self
    }

    /// Registers a callback invoked when custom text is submitted via `Enter`.
    pub fn on_submit(
        mut self,
        handler: impl Fn(SharedString, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_submit = Some(Rc::new(handler));
        self
    }

    /// Registers a callback invoked whenever the popup opens or closes.
    pub fn on_open_change(
        mut self,
        handler: impl Fn(bool, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_open_change = Some(Rc::new(handler));
        self
    }

    /// Applies a [`ControlSize`] density layer (`Sm`, `Md`, `Lg`) to the input trigger.
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = Some(size);
        self
    }

    /// Stretches the combobox input to 100% of its parent container width.
    pub fn full_width(mut self, full_width: bool) -> Self {
        self.full_width = full_width;
        self
    }

    /// Caps the maximum height of the popup option list (`280px` by default).
    pub fn max_popup_height(mut self, height: Pixels) -> Self {
        self.max_popup_height = height;
        self
    }

    /// Sets preferred popup placement (`Below` by default, flips on viewport edge).
    pub fn placement(mut self, placement: OverlayPlacement) -> Self {
        self.placement = placement;
        self
    }

    /// Controls whether the popup width matches the input trigger's laid-out width (`true` by default).
    pub fn match_trigger_width(mut self, match_width: bool) -> Self {
        self.match_trigger_width = match_width;
        self
    }

    /// Selects a named variant (`"outline"`, `"filled"`, `"subtle"`, `"invalid"`).
    pub fn variant(mut self, name: impl Into<String>) -> Self {
        self.variant = Some(name.into());
        self
    }

    /// Marks the control invalid using the `"invalid"` recipe variant.
    pub fn invalid(mut self, invalid: bool) -> Self {
        if invalid {
            self.variant = Some("invalid".into());
        } else if self.variant.as_deref() == Some("invalid") {
            self.variant = None;
        }
        self
    }

    /// Overrides icons used by this combobox (merges onto ancestor [`crate::provide_icons`]).
    pub fn icons(mut self, icons: WidgetIcons) -> Self {
        self.icons = icons;
        self
    }

    /// Sets an explicit accessible label on the combobox and embedded input.
    pub fn aria_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }

    /// Reuses an application-owned [`FocusHandle`] on the text input.
    pub fn focus_handle(mut self, handle: FocusHandle) -> Self {
        self.focus_handle = Some(handle);
        self
    }

    /// Binds a custom keyboard `shortcut` to a [`ComboboxAction`] (last matching binding wins).
    pub fn key_binding(mut self, shortcut: impl Into<Shortcut>, action: ComboboxAction) -> Self {
        self.key_bindings.push((shortcut.into(), action));
        self
    }

    /// Applies an instance theme scope (`"light"`, `"dark"`, style set, or overlay).
    pub fn scope(mut self, scope: ThemeScope) -> Self {
        self.scopes.push(scope);
        self
    }

    /// Pins this combobox to a specific [`ThemeRuntime`] instead of resolving from context.
    pub fn theme(mut self, theme: ThemeRuntime) -> Self {
        self.theme = Some(theme);
        self
    }

    /// Pins this widget to a fixed [`MaterialMode`], unsubscribing from global material changes.
    pub fn material_mode(mut self, mode: MaterialMode) -> Self {
        self.material = MaterialPreference::Fixed(mode);
        self
    }

    /// Binds a reactive `Option<MaterialMode>` signal (`None` follows global material).
    pub fn material_mode_signal(mut self, signal: Signal<Option<MaterialMode>>) -> Self {
        self.material = MaterialPreference::Dynamic(signal);
        self
    }

    /// Attaches a live reactive [`StylePatch`] signal layered above static overrides.
    pub fn dynamic_style(mut self, patch: Signal<StylePatch>) -> Self {
        self.dynamic_style = Some(patch);
        self
    }

    /// Sets the transition duration (`Duration::ZERO` disables motion).
    pub fn transition_duration(mut self, duration: Duration) -> Self {
        self.transition_duration = duration;
        self
    }

    /// Validates this combobox's scopes, style overrides, and variant against `"combobox"`.
    pub fn validate(
        &self,
        context: &ResolveContext<'_>,
        styles: &crate::style::ComponentStyles,
    ) -> std::result::Result<(), StyleError> {
        validate_component_style(
            context,
            styles,
            "combobox",
            COMBOBOX_PARTS,
            &self.scopes,
            &self.style,
            self.variant.as_deref(),
        )
    }
}

impl WidgetStyled for Combobox {
    type Part = ComboboxPart;

    fn style_mut(&mut self) -> &mut StylePatch {
        &mut self.style
    }
}

#[derive(Clone)]
struct VersionedOptions {
    generation: u64,
    options: Rc<[ComboboxOption]>,
}

impl PartialEq for VersionedOptions {
    fn eq(&self, other: &Self) -> bool {
        self.generation == other.generation
    }
}

#[derive(Clone)]
struct FilteredOptionsSnapshot {
    generation: u64,
    filtered: Rc<FilteredPicker>,
    row_keys: Vec<PickerRowKey>,
}

impl PartialEq for FilteredOptionsSnapshot {
    fn eq(&self, other: &Self) -> bool {
        self.generation == other.generation && self.filtered == other.filtered
    }
}

fn filter_combobox_options(
    options: &[ComboboxOption],
    query: &str,
    filtering: bool,
    loading: bool,
) -> FilteredPicker {
    filter_and_group(
        options.iter().map(|opt| PickerCandidate {
            label: opt.label.as_str(),
            description: opt.description.as_deref(),
            keywords: opt.keywords.as_str(),
            group: opt.group.as_ref(),
            disabled: opt.disabled,
        }),
        query,
        filtering,
        loading,
    )
}

fn display_text_for_value(
    value: Option<&SharedString>,
    options: &[ComboboxOption],
    allow_custom_value: bool,
) -> SharedString {
    match value {
        Some(val) => {
            if let Some(opt) = options.iter().find(|opt| opt.value == *val) {
                opt.label.clone()
            } else if allow_custom_value {
                val.clone()
            } else {
                SharedString::from_static("")
            }
        }
        None => SharedString::from_static(""),
    }
}

fn resolve_active_option(
    desired_value: Option<&SharedString>,
    selected_idx: Option<usize>,
    filtered: &FilteredPicker,
    options: &[ComboboxOption],
) -> Option<usize> {
    if let Some(val) = desired_value
        && let Some(&(idx, _)) = filtered
            .enabled
            .iter()
            .find(|&&(idx, _)| options.get(idx).is_some_and(|opt| opt.value == *val))
    {
        return Some(idx);
    }
    if let Some(sel) = selected_idx
        && filtered.enabled.iter().any(|&(idx, _)| idx == sel)
    {
        return Some(sel);
    }
    filtered.enabled.first().map(|&(idx, _)| idx)
}

fn set_input_text(
    cx: &mut Context<'_>,
    input_state: Signal<TextInputState>,
    text: &str,
) -> Result<()> {
    let changed = cx.read(input_state)?.text() != text;
    if changed {
        cx.update_in_place(input_state, |s| {
            s.select_all();
            s.commit(text);
        })?;
    }
    Ok(())
}

impl Render for Combobox {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_runtime(cx, self.theme);
        let ancestor_scopes = resolve_scope_stack(cx).unwrap_or_else(|| Rc::from([]));
        let resolved_icons = Rc::new(resolve_icons(cx, &self.icons));
        let cfg = Rc::new(ComboboxStyleConfig {
            runtime,
            ancestor_scopes,
            instance_scopes: self.scopes.clone(),
            variant: self.variant.clone(),
            size_layer: self.size.map(ControlSize::style_patch),
            instance_patch: self.style,
            validation_cache: PatchValidationCache::default(),
            dynamic_patch: self.dynamic_style,
            material_pref: self.material,
            full_width: self.full_width,
            transition_duration: self.transition_duration,
        });

        let options_source = self.options;
        let option_generation = Rc::new(Cell::new(0u64));
        let options_snapshot: Signal<VersionedOptions> = cx
            .derived({
                let options_source = options_source.clone();
                move |r| {
                    let generation = option_generation.get().wrapping_add(1);
                    option_generation.set(generation);
                    Ok(VersionedOptions {
                        generation,
                        options: options_source.read_rc(r)?,
                    })
                }
            })
            .expect("combobox options snapshot");

        let value_prop = self.value;
        let selected_sig = cx
            .derived({
                let value_prop = value_prop.clone();
                move |r| value_prop.read(r)
            })
            .expect("combobox selected value signal");

        let selected_option = cx
            .derived(move |r| {
                let current = r.read(selected_sig)?;
                let VersionedOptions { ref options, .. } = *r.read(options_snapshot)?;
                Ok(current
                    .as_ref()
                    .and_then(|val| options.iter().position(|opt| opt.value == *val)))
            })
            .expect("combobox selected option index");

        let initial_text = {
            let cur_val = cx.read(selected_sig).ok().and_then(|v| v.clone());
            let opts = &cx.read(options_snapshot).expect("initial options").options;
            display_text_for_value(cur_val.as_ref(), opts, self.allow_custom_value)
        };
        let input_state = match self.query_state {
            Some(sig) => {
                if !initial_text.is_empty()
                    && cx.read(sig).map(|s| s.text().is_empty()).unwrap_or(false)
                {
                    let _ = set_input_text(cx, sig, initial_text.as_str());
                }
                sig
            }
            None => cx.signal(TextInputState::new(initial_text.as_str())),
        };

        let open_sig = self.open.unwrap_or_else(|| cx.signal(false));
        let disabled_prop = self.disabled;
        let effective_open = cx
            .derived({
                let disabled_prop = disabled_prop.clone();
                move |r| Ok(*r.read(open_sig)? && !r.read_prop(&disabled_prop)?)
            })
            .expect("combobox effective open");

        let is_editing = cx.signal(false);
        let active_value: Signal<Option<SharedString>> = cx.signal(None);

        let combo_visual = cx
            .derived({
                let cfg = Rc::clone(&cfg);
                let disabled_prop = disabled_prop.clone();
                move |r| compute_combobox_visual(r, &cfg, &disabled_prop)
            })
            .expect("combobox visual");

        let query_sig = cx
            .derived(move |r| Ok(SharedString::from(r.read(input_state)?.text())))
            .expect("combobox query signal");

        let filtering = self.filtering;
        let loading_prop = self.loading.clone();
        let filtered_snapshot = cx
            .derived(move |r| {
                let VersionedOptions {
                    generation,
                    ref options,
                } = *r.read(options_snapshot)?;
                let editing = *r.read(is_editing)?;
                let query = r.read(query_sig)?;
                let effective_query = if editing { query.as_str() } else { "" };
                let loading = r.read_prop(&loading_prop)?;
                let filtered =
                    filter_combobox_options(options, effective_query, filtering, loading);
                let row_keys = filtered
                    .rows
                    .iter()
                    .map(|row| match row {
                        PickerRow::Group(name) => PickerRowKey::Group {
                            generation,
                            name: name.clone(),
                        },
                        PickerRow::Item(index) => PickerRowKey::Item {
                            generation,
                            index: *index,
                        },
                    })
                    .collect();
                Ok(FilteredOptionsSnapshot {
                    generation,
                    filtered: Rc::new(filtered),
                    row_keys,
                })
            })
            .expect("combobox filtered snapshot");

        let effective_active = cx
            .derived(move |r| {
                let snap = r.read(filtered_snapshot)?;
                let VersionedOptions { ref options, .. } = *r.read(options_snapshot)?;
                let desired = r.read(active_value)?;
                let selected = *r.read(selected_option)?;
                Ok(resolve_active_option(
                    desired.as_ref(),
                    selected,
                    &snap.filtered,
                    options,
                ))
            })
            .expect("combobox effective active");

        let row_keys = cx
            .derived(move |r| Ok(r.read(filtered_snapshot)?.row_keys.clone()))
            .expect("combobox row keys");

        let has_rows = cx
            .derived({
                let loading_prop = self.loading.clone();
                move |r| {
                    let loading = r.read_prop(&loading_prop)?;
                    let empty = r.read(filtered_snapshot)?.filtered.rows.is_empty();
                    Ok(!loading && !empty)
                }
            })
            .expect("combobox has rows");

        let max_popup_height = self.max_popup_height;
        let list_height = cx
            .derived(move |r| {
                let snap = r.read(filtered_snapshot)?;
                if snap.filtered.rows.is_empty() {
                    return Ok(px(1.0));
                }
                let VersionedOptions { ref options, .. } = *r.read(options_snapshot)?;
                let cv = r.read(combo_visual)?;
                let opt_h = cv.option_min_height.get();
                let group_h = cv.group_min_height.get();
                let mut total = 0.0f32;
                for row in &snap.filtered.rows {
                    match row {
                        PickerRow::Group(_) => total += group_h,
                        PickerRow::Item(idx) => {
                            total += opt_h;
                            if options
                                .get(*idx)
                                .is_some_and(|opt| opt.description.is_some())
                            {
                                total += DESCRIPTION_EXTRA_HEIGHT_PX;
                            }
                        }
                    }
                }
                let max_inner = (max_popup_height.get() - POPUP_VERTICAL_PADDING_PX).max(1.0);
                Ok(px(total.min(max_inner).max(1.0)))
            })
            .expect("combobox list height");

        let anchor = AnchorHandle::new();
        let input_focus = self.focus_handle.unwrap_or_default();
        let list_scroll = ListScrollHandle::new();
        let input_sem = SemanticHandle::new();
        let listbox_sem = SemanticHandle::new();
        let allow_custom_value = self.allow_custom_value;
        let suppress_focus_open = Rc::new(Cell::new(false));

        let is_open_now = {
            let disabled_prop = disabled_prop.clone();
            Rc::new(move |cx: &Context<'_>| -> Result<bool> {
                Ok(*cx.read(open_sig)? && !disabled_prop.read_in(cx)?)
            })
        };

        let selected_index_now = {
            let value_prop = value_prop.clone();
            let options_source = options_source.clone();
            Rc::new(move |cx: &Context<'_>| -> Result<Option<usize>> {
                let current = value_prop.read_in(cx)?;
                let options = options_source.read_in(cx)?;
                Ok(current
                    .as_ref()
                    .and_then(|val| options.iter().position(|opt| opt.value == *val)))
            })
        };

        let restore_display_text = {
            let value_prop = value_prop.clone();
            let options_source = options_source.clone();
            Rc::new(move |cx: &mut Context<'_>| -> Result<()> {
                if allow_custom_value {
                    return Ok(());
                }
                let current = value_prop.read_in(cx)?;
                let options = options_source.read_in(cx)?;
                let display = display_text_for_value(current.as_ref(), &options, false);
                set_input_text(cx, input_state, display.as_str())
            })
        };

        let set_open_with_restore = {
            let on_open_change = self.on_open_change.clone();
            let list_scroll = list_scroll.clone();
            let is_open_now = Rc::clone(&is_open_now);
            let selected_index_now = Rc::clone(&selected_index_now);
            let options_source = options_source.clone();
            let restore_display_text = Rc::clone(&restore_display_text);
            Rc::new(
                move |next_open: bool, restore_text: bool, cx: &mut Context<'_>| -> Result<()> {
                    let currently_open = is_open_now(cx)?;
                    if next_open {
                        let options = options_source.read_in(cx)?;
                        let editing = *cx.read(is_editing)?;
                        let q = if editing {
                            cx.read(input_state)?.text().to_owned()
                        } else {
                            String::new()
                        };
                        let filtered = filter_combobox_options(&options, &q, filtering, false);
                        let sel = selected_index_now(cx)?;
                        let initial_opt = resolve_active_option(None, sel, &filtered, &options)
                            .map(|idx| {
                                let row_idx = filtered
                                    .enabled
                                    .iter()
                                    .find(|&&(i, _)| i == idx)
                                    .map(|&(_, r)| r);
                                (options[idx].value.clone(), row_idx)
                            });
                        if let Some((val, row_idx)) = initial_opt {
                            cx.set(active_value, Some(val))?;
                            if let Some(row_idx) = row_idx {
                                list_scroll.scroll_to(row_idx, ScrollAlignment::Nearest);
                            }
                        } else {
                            cx.set(active_value, None)?;
                        }
                    } else {
                        cx.set(is_editing, false)?;
                        cx.set(active_value, None)?;
                        if restore_text {
                            restore_display_text(cx)?;
                        }
                    }
                    if *cx.read(open_sig)? != next_open {
                        cx.set(open_sig, next_open)?;
                    }
                    if currently_open != next_open
                        && let Some(cb) = &on_open_change
                    {
                        cb(next_open, cx)?;
                    }
                    Ok(())
                },
            )
        };

        let set_open = {
            let set_open_with_restore = Rc::clone(&set_open_with_restore);
            Rc::new(move |next_open: bool, cx: &mut Context<'_>| -> Result<()> {
                set_open_with_restore(next_open, true, cx)
            })
        };

        let commit_index = {
            let on_change = self.on_change.clone();
            let set_open_with_restore = Rc::clone(&set_open_with_restore);
            let options_source = options_source.clone();
            let suppress_focus_open = Rc::clone(&suppress_focus_open);
            Rc::new(
                move |idx: usize, refocus: bool, cx: &mut Context<'_>| -> Result<()> {
                    let options = options_source.read_in(cx)?;
                    let Some(opt) = options.get(idx).cloned() else {
                        return Ok(());
                    };
                    if opt.disabled {
                        return Ok(());
                    }
                    cx.set(is_editing, false)?;
                    set_input_text(cx, input_state, opt.label.as_str())?;
                    if let Some(cb) = &on_change {
                        cb(opt.value.clone(), cx)?;
                    }
                    set_open_with_restore(false, false, cx)?;
                    if refocus {
                        suppress_focus_open.set(true);
                        cx.focus(input_focus)?;
                    }
                    Ok(())
                },
            )
        };

        let chevron_down = resolved_icons.resolve(BuiltinIcon::ChevronDown);
        let chevron_up = resolved_icons.resolve(BuiltinIcon::ChevronUp);
        let chevron_size = Property::from_signal(combo_visual, |v| v.chevron_size);
        let chevron_fg = cx
            .derived(move |r| Ok(r.read(combo_visual)?.chevron_fg))
            .expect("combobox chevron color");

        let accessible_label = self
            .accessible_label
            .unwrap_or_else(|| self.placeholder.clone());

        let mut text_input = TextInput::new(input_state)
            .placeholder(self.placeholder)
            .accessible_label(accessible_label.clone())
            .disabled(disabled_prop.clone())
            .clearable(self.clearable)
            .focus_handle(input_focus)
            .full_width(true)
            .icons((*resolved_icons).clone())
            .theme(cfg.runtime)
            .trailing({
                let disabled_prop = disabled_prop.clone();
                let set_open = Rc::clone(&set_open);
                let is_open_now = Rc::clone(&is_open_now);
                let suppress_focus_open = Rc::clone(&suppress_focus_open);
                move |cx| {
                    let down_el = chevron_down.render(
                        &IconContext {
                            size: chevron_size.clone(),
                            color: chevron_fg,
                        },
                        cx,
                    );
                    let up_el = chevron_up.render(
                        &IconContext {
                            size: chevron_size.clone(),
                            color: chevron_fg,
                        },
                        cx,
                    );
                    let toggle_press = Pressable::new({
                        let disabled_prop = disabled_prop.clone();
                        let set_open = Rc::clone(&set_open);
                        let is_open_now = Rc::clone(&is_open_now);
                        move |cx| {
                            if disabled_prop.read_in(cx)? {
                                return Ok(());
                            }
                            let next = !is_open_now(cx)?;
                            cx.focus(input_focus)?;
                            set_open(next, cx)?;
                            Ok(())
                        }
                    })
                    .activate_on_enter(false)
                    .activate_on_space(false);

                    div()
                        .w(px(22.0))
                        .h(px(22.0))
                        .rounded(px(4.0))
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_center()
                        .cursor(disabled_prop.clone().map(|d| {
                            if d {
                                Cursor::NotAllowed
                            } else {
                                Cursor::Pointer
                            }
                        }))
                        .on_pointer_down({
                            let suppress_focus_open = Rc::clone(&suppress_focus_open);
                            move |_, _| {
                                suppress_focus_open.set(true);
                                Ok(())
                            }
                        })
                        .pressable(toggle_press)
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
                        .into_element()
                }
            });

        if let Some(size) = self.size {
            text_input = text_input.size(size);
        }

        let color = Token::<Rgba>::new;
        let transparent = Rgba::new(0, 0, 0, 0);
        match self.variant.as_deref() {
            Some("invalid") => {
                text_input = text_input.invalid(true);
            }
            Some("filled") => {
                text_input = text_input
                    .bg(color("muted_surface"))
                    .border_color(color("edge_subtle"))
                    .hover(move |s| s.bg(color("fill_hover")).border_color(color("edge_strong")));
            }
            Some("subtle") => {
                text_input = text_input
                    .bg(transparent)
                    .border_color(transparent)
                    .hover(move |s| s.bg(color("fill_hover")).border_color(transparent));
            }
            _ => {}
        }

        let open_on_focus = self.open_on_focus;
        let on_query_change = self.on_query_change.clone();
        let on_clear = self.on_clear.clone();
        text_input = text_input
            .on_focus({
                let disabled_prop = disabled_prop.clone();
                let set_open = Rc::clone(&set_open);
                let is_open_now = Rc::clone(&is_open_now);
                let suppress_focus_open = Rc::clone(&suppress_focus_open);
                move |cx| {
                    let suppressed = suppress_focus_open.replace(false);
                    if !suppressed
                        && open_on_focus
                        && !disabled_prop.read_in(cx)?
                        && !is_open_now(cx)?
                    {
                        set_open(true, cx)?;
                    }
                    Ok(())
                }
            })
            .on_change({
                let set_open = Rc::clone(&set_open);
                let is_open_now = Rc::clone(&is_open_now);
                let list_scroll = list_scroll.clone();
                move |value, cx| {
                    let was_editing = *cx.read(is_editing)?;
                    cx.set(is_editing, true)?;
                    cx.set(active_value, None)?;
                    if !is_open_now(cx)? {
                        set_open(true, cx)?;
                    }
                    list_scroll.scroll_to(0, ScrollAlignment::Top);
                    if !was_editing
                        && value.is_empty()
                        && let Some(cb) = &on_clear
                    {
                        cb(cx)?;
                    }
                    if let Some(cb) = &on_query_change {
                        cb(SharedString::from(value.to_owned()), cx)?;
                    }
                    Ok(())
                }
            });

        let overlay_anchor = anchor;
        let overlay_placement = self.placement;
        let overlay_match_width = self.match_trigger_width;
        let max_popup_height = self.max_popup_height;
        let empty_label = self.empty_label.clone();
        let loading_label = self.loading_label.clone();
        let loading_prop_overlay = self.loading.clone();

        let popup_overlay = Overlay::new(Property::from_signal(effective_open, |&open| open), {
            let cfg = Rc::clone(&cfg);
            let resolved_icons = Rc::clone(&resolved_icons);
            let list_scroll = list_scroll.clone();
            let commit_index = Rc::clone(&commit_index);
            let empty_label = empty_label.clone();
            let loading_label = loading_label.clone();
            let loading_prop_overlay = loading_prop_overlay.clone();
            move || {
                let cfg = Rc::clone(&cfg);
                let resolved_icons = Rc::clone(&resolved_icons);
                let list_scroll = list_scroll.clone();
                let commit_index = Rc::clone(&commit_index);
                let empty_label = empty_label.clone();
                let loading_label = loading_label.clone();
                let loading_prop_overlay = loading_prop_overlay.clone();
                component(move |cx| {
                    let cv = cx.read(combo_visual).expect("combobox visual").clone();
                    let entrance =
                        EntranceMotion::new(cx, cv.animations_enabled, cfg.transition_duration);
                    let check_icon = resolved_icons.resolve(BuiltinIcon::Check);

                    let cfg_row = Rc::clone(&cfg);
                    let commit_for_row = Rc::clone(&commit_index);
                    let list_view =
                        variable_list(row_keys, px(DEFAULT_ROW_ESTIMATE_PX), move |key| {
                            let cfg = Rc::clone(&cfg_row);
                            let check_icon = check_icon.clone();
                            let commit_for_row = Rc::clone(&commit_for_row);
                            component(move |cx| match &key {
                                PickerRowKey::Group { name, .. } => div()
                                    .w_full()
                                    .min_h(Property::from_signal(combo_visual, |v| {
                                        Length::from(v.group_min_height)
                                    }))
                                    .pt(Property::from_signal(combo_visual, |v| {
                                        v.group_padding_top
                                    }))
                                    .pb(Property::from_signal(combo_visual, |v| {
                                        v.group_padding_bottom
                                    }))
                                    .pl(Property::from_signal(combo_visual, |v| {
                                        v.group_padding_left
                                    }))
                                    .pr(Property::from_signal(combo_visual, |v| {
                                        v.group_padding_right
                                    }))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .role(Role::Heading)
                                    .label(name.clone())
                                    .child(
                                        text(name.clone())
                                            .text_size(Property::from_signal(combo_visual, |v| {
                                                v.group_font_size
                                            }))
                                            .font_weight(Property::from_signal(combo_visual, |v| {
                                                v.group_font_weight
                                            }))
                                            .text_color(Property::from_signal(combo_visual, |v| {
                                                v.group_fg
                                            }))
                                            .truncate(),
                                    ),
                                PickerRowKey::Item { index, .. } => {
                                    let index = *index;
                                    let opt_opt = {
                                        let VersionedOptions { ref options, .. } =
                                            *cx.read(options_snapshot).expect("options snapshot");
                                        options.get(index).cloned()
                                    };
                                    let Some(opt) = opt_opt else {
                                        return div().h(px(1.0));
                                    };

                                    let opt_value = opt.value.clone();
                                    let opt_disabled = opt.disabled;
                                    let is_selected = cx
                                        .derived({
                                            let opt_value = opt_value.clone();
                                            move |r| {
                                                Ok(r.read(selected_sig)?.as_ref()
                                                    == Some(&opt_value))
                                            }
                                        })
                                        .expect("option selected");
                                    let is_highlighted = cx
                                        .derived(move |r| {
                                            Ok(*r.read(effective_active)? == Some(index))
                                        })
                                        .expect("option highlighted");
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
                                                )
                                            }
                                        })
                                        .expect("option visual");

                                    let check_fg = cx
                                        .derived(move |r| Ok(r.read(opt_visual)?.check_fg))
                                        .expect("check fg");
                                    let icon_fg = cx
                                        .derived(move |r| Ok(r.read(opt_visual)?.icon_fg))
                                        .expect("icon fg");

                                    let check_el = check_icon.render(
                                        &IconContext {
                                            size: Property::from_signal(opt_visual, |v| {
                                                v.check_size
                                            }),
                                            color: check_fg,
                                        },
                                        cx,
                                    );
                                    let check_slot = div()
                                        .w(Property::from_signal(opt_visual, |v| v.check_size))
                                        .h(Property::from_signal(opt_visual, |v| v.check_size))
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .justify_center()
                                        .flex_shrink(0.0)
                                        .child(
                                            div()
                                                .display(Property::from_signal(
                                                    is_selected,
                                                    |&sel| {
                                                        if sel {
                                                            Display::Flex
                                                        } else {
                                                            Display::None
                                                        }
                                                    },
                                                ))
                                                .child(check_el),
                                        );

                                    let mut label_col = div()
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .flex()
                                        .flex_col()
                                        .items_stretch()
                                        .gap(px(2.0))
                                        .child(
                                            text(opt.label.clone())
                                                .text_size(Property::from_signal(opt_visual, |v| {
                                                    v.font_size
                                                }))
                                                .font_weight(Property::from_signal(
                                                    opt_visual,
                                                    |v| v.font_weight,
                                                ))
                                                .text_color(Property::from_signal(
                                                    opt_visual,
                                                    |v| v.fg,
                                                ))
                                                .truncate(),
                                        );
                                    if let Some(desc) = &opt.description {
                                        label_col = label_col.child(
                                            text(desc.clone())
                                                .text_size(Property::from_signal(opt_visual, |v| {
                                                    v.desc_font_size
                                                }))
                                                .text_color(Property::from_signal(
                                                    opt_visual,
                                                    |v| v.desc_fg,
                                                ))
                                                .truncate(),
                                        );
                                    }

                                    let mut row = div()
                                        .w_full()
                                        .min_h(Property::from_signal(opt_visual, |v| v.min_height))
                                        .px(Property::from_signal(opt_visual, |v| v.padding_x))
                                        .py(Property::from_signal(opt_visual, |v| v.padding_y))
                                        .gap(Property::from_signal(opt_visual, |v| v.gap))
                                        .rounded(Property::from_signal(opt_visual, |v| v.radius))
                                        .bg(Property::from_signal(opt_visual, |v| {
                                            Background::Fixed(v.bg.clone())
                                        }))
                                        .opacity(Property::from_signal(opt_visual, |v| v.opacity))
                                        .cursor(Property::from_signal(opt_visual, |v| v.cursor))
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .role(Role::ListBoxOption)
                                        .label(opt.label.clone())
                                        .selected(Property::from_signal(is_selected, |&s| s))
                                        .disabled(opt_disabled)
                                        .child(check_slot);

                                    if let Some(icon) = &opt.icon {
                                        let icon_el = icon.render(
                                            &IconContext {
                                                size: Property::from_signal(opt_visual, |v| {
                                                    v.icon_size
                                                }),
                                                color: icon_fg,
                                            },
                                            cx,
                                        );
                                        row = row.child(icon_el);
                                    }

                                    row = row.child(label_col);

                                    if !opt_disabled {
                                        let commit_click = Rc::clone(&commit_for_row);
                                        let commit_sem = Rc::clone(&commit_for_row);
                                        row = row
                                            .on_hover(move |entered, cx| {
                                                if entered {
                                                    cx.set(active_value, Some(opt_value.clone()))?;
                                                }
                                                Ok(())
                                            })
                                            .on_click(move |cx| commit_click(index, true, cx))
                                            .on_semantic_action(move |action, cx| {
                                                if action.kind() == SemanticActionKind::Click {
                                                    commit_sem(index, true, cx)?;
                                                    return Ok(true);
                                                }
                                                Ok(false)
                                            });
                                    }

                                    row
                                }
                            })
                        })
                        .scroll_handle(&list_scroll)
                        .w_full()
                        .h(Property::from_signal(list_height, |&h| Length::from(h)))
                        .role(Role::ListBox)
                        .semantic_handle(listbox_sem)
                        .labelled_by(input_sem);

                    let status_text = {
                        let loading_prop_overlay = loading_prop_overlay.clone();
                        let loading_label = loading_label.clone();
                        let empty_label = empty_label.clone();
                        cx.derived(move |r| {
                            Ok(if r.read_prop(&loading_prop_overlay)? {
                                r.read_prop(&loading_label)?
                            } else {
                                r.read_prop(&empty_label)?
                            })
                        })
                        .expect("combobox popup status text")
                    };

                    let list_section = div()
                        .relative()
                        .w_full()
                        .display(Property::from_signal(has_rows, |&show| {
                            if show { Display::Flex } else { Display::None }
                        }))
                        .flex_col()
                        .items_stretch()
                        .child(list_view)
                        .child(
                            ThemedScrollbar::for_list(&list_scroll)
                                .variant("thin")
                                .theme(cfg.runtime)
                                .overlay_vertical(px(2.0), px(2.0), px(2.0)),
                        );

                    let empty_section = div()
                        .w_full()
                        .px(Property::from_signal(combo_visual, |v| v.empty_px))
                        .py(Property::from_signal(combo_visual, |v| v.empty_py))
                        .display(Property::from_signal(has_rows, |&show| {
                            if show { Display::None } else { Display::Flex }
                        }))
                        .flex_row()
                        .items_center()
                        .justify_center()
                        .child(
                            text(Property::from_signal(status_text, |s| s.clone()))
                                .text_size(Property::from_signal(combo_visual, |v| {
                                    v.empty_font_size
                                }))
                                .text_color(Property::from_signal(combo_visual, |v| v.empty_fg)),
                        );

                    div()
                        .w_full()
                        .min_w(px(140.0))
                        .max_h(max_popup_height)
                        .px(Property::from_signal(combo_visual, |v| v.popup_padding_x))
                        .py(Property::from_signal(combo_visual, |v| {
                            AbsoluteLength::from(v.popup_padding_y)
                        }))
                        .rounded(Property::from_signal(combo_visual, |v| v.popup_radius))
                        .bg(Property::from_signal(combo_visual, |v| {
                            Background::Fixed(v.popup_bg.clone())
                        }))
                        .border(Property::from_signal(combo_visual, |v| {
                            v.popup_border_width
                        }))
                        .border_style(Property::from_signal(combo_visual, |v| {
                            v.popup_border_style
                        }))
                        .border_color(Property::from_signal(combo_visual, |v| {
                            v.popup_border_color
                        }))
                        .shadow(Property::from_signal(combo_visual, |v| {
                            v.popup_shadows.clone()
                        }))
                        .opacity(Property::from_signal(entrance.progress(), |&p| p))
                        .transform(Property::from_signal(entrance.progress(), move |&p| {
                            placement_entrance_transform(overlay_placement, p, 6.0)
                        }))
                        .on_frame_when(entrance.active(), {
                            let entrance = entrance.clone();
                            move |now, cx| entrance.step(now, cx)
                        })
                        .overflow_hidden()
                        .flex()
                        .flex_col()
                        .items_stretch()
                        .child(list_section)
                        .child(empty_section)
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
                .match_anchor_width(overlay_match_width),
        )
        .dismiss_on_escape(true)
        .dismiss_on_outside_pointer(true)
        .consume_outside_pointer(false)
        .ignore_declarer_on_outside_pointer(true)
        .on_dismiss({
            let set_open = Rc::clone(&set_open);
            move |cx| set_open(false, cx)
        });

        let key_bindings: Rc<[(Shortcut, ComboboxAction)]> = Rc::from(self.key_bindings);
        let on_change_submit = self.on_change.clone();
        let on_submit = self.on_submit.clone();
        let loading_prop_key = self.loading;

        div()
            .w(Property::from_signal(combo_visual, |v| v.width))
            .min_w(Property::from_signal(combo_visual, |v| v.min_width))
            .flex()
            .flex_row()
            .items_center()
            .track_anchor(anchor)
            .role(Role::ComboBox)
            .track_semantics(input_sem)
            .label(accessible_label)
            .expanded(Property::from_signal(effective_open, |&v| v))
            .disabled(disabled_prop.clone())
            .controls(listbox_sem)
            .key_context(key_context::COMBOBOX)
            .overlay(popup_overlay)
            .on_key_down(move |event, cx| {
                if disabled_prop.read_in(cx)? || cx.read(input_state)?.preedit().is_some() {
                    return Ok(());
                }
                let is_open = is_open_now(cx)?;
                let Some((_, action)) = key_bindings.iter().rev().find(|(s, _)| s.matches(event))
                else {
                    if event.key == Key::Named(NamedKey::Tab)
                        && !event.modifiers.control
                        && !event.modifiers.alt
                        && !event.modifiers.meta
                        && is_open
                    {
                        set_open(false, cx)?;
                    }
                    return Ok(());
                };

                let options_now = options_source.read_in(cx)?;
                let loading_now = loading_prop_key.read_in(cx)?;
                let editing_now = *cx.read(is_editing)?;
                let query_now = if editing_now {
                    cx.read(input_state)?.text().to_owned()
                } else {
                    String::new()
                };
                let filtered_now =
                    filter_combobox_options(&options_now, &query_now, filtering, loading_now);
                let desired_now = cx.read(active_value)?.clone();
                let selected_now = selected_index_now(cx)?;
                let cur = resolve_active_option(
                    desired_now.as_ref(),
                    selected_now,
                    &filtered_now,
                    &options_now,
                );

                let move_highlight =
                    |target: Option<(usize, usize)>, cx: &mut Context<'_>| -> Result<()> {
                        let Some((opt_idx, row_idx)) = target else {
                            return Ok(());
                        };
                        let next_val = options_now.get(opt_idx).map(|opt| opt.value.clone());
                        cx.set(active_value, next_val)?;
                        list_scroll.scroll_to(row_idx, ScrollAlignment::Nearest);
                        Ok(())
                    };

                match action {
                    ComboboxAction::Open => {
                        if !is_open {
                            set_open(true, cx)?;
                        }
                        cx.prevent_default();
                    }
                    ComboboxAction::Next => {
                        if !is_open {
                            set_open(true, cx)?;
                        } else {
                            let target = step_picker_enabled(&filtered_now.enabled, cur, 1);
                            move_highlight(target, cx)?;
                        }
                        cx.prevent_default();
                    }
                    ComboboxAction::Previous => {
                        if !is_open {
                            set_open(true, cx)?;
                            let back_pick = selected_now
                                .filter(|&idx| filtered_now.enabled.iter().any(|&(i, _)| i == idx))
                                .and_then(|idx| {
                                    filtered_now
                                        .enabled
                                        .iter()
                                        .find(|&&(i, _)| i == idx)
                                        .copied()
                                })
                                .or_else(|| filtered_now.enabled.last().copied());
                            move_highlight(back_pick, cx)?;
                        } else {
                            let target = step_picker_enabled(&filtered_now.enabled, cur, -1);
                            move_highlight(target, cx)?;
                        }
                        cx.prevent_default();
                    }
                    ComboboxAction::First if is_open => {
                        let target = filtered_now.enabled.first().copied();
                        move_highlight(target, cx)?;
                        cx.prevent_default();
                    }
                    ComboboxAction::Last if is_open => {
                        let target = filtered_now.enabled.last().copied();
                        move_highlight(target, cx)?;
                        cx.prevent_default();
                    }
                    ComboboxAction::Confirm => {
                        if is_open && !loading_now {
                            if let Some(idx) = cur {
                                commit_index(idx, false, cx)?;
                            } else if allow_custom_value {
                                let raw =
                                    SharedString::from(cx.read(input_state)?.text().to_owned());
                                cx.set(is_editing, false)?;
                                if let Some(cb) = &on_change_submit {
                                    cb(raw.clone(), cx)?;
                                }
                                if let Some(cb) = &on_submit {
                                    cb(raw, cx)?;
                                }
                                set_open_with_restore(false, false, cx)?;
                            } else {
                                set_open(false, cx)?;
                            }
                        } else if !is_open {
                            if allow_custom_value {
                                if !loading_now {
                                    let raw =
                                        SharedString::from(cx.read(input_state)?.text().to_owned());
                                    if let Some(cb) = &on_change_submit {
                                        cb(raw.clone(), cx)?;
                                    }
                                    if let Some(cb) = &on_submit {
                                        cb(raw, cx)?;
                                    }
                                }
                            } else {
                                set_open(true, cx)?;
                            }
                        }
                        cx.prevent_default();
                    }
                    ComboboxAction::Dismiss if is_open => {
                        set_open(false, cx)?;
                        cx.prevent_default();
                    }
                    ComboboxAction::First | ComboboxAction::Last | ComboboxAction::Dismiss => {}
                }
                Ok(())
            })
            .child(text_input)
    }
}
