//! Anchored dropdown selection widget (`Select`) with keyboard navigation and scrolling list.
use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

use anyhow::Result;
use solor::{
    AbsoluteLength, AnchorHandle, AnchorOptions, Context, Fill, FocusHandle, IntoElement, Length,
    Overlay, OverlayPlacement, ParentElement, Pixels, Pressable, ReadContext, Render, Rgba,
    ScrollHandle, SemanticHandle, SharedString, Signal, Styled, Transition, TransitionProperty,
    component, div,
    keyboard::{Key, NamedKey, Shortcut},
    layout::{Origin, Size},
    percent, px, rgb,
    semantics::Role,
    style::{Background, BorderStyle, BoxShadow, Cursor, Display, Property},
    text,
};

use super::{
    ThemedScrollbar,
    shared::{
        EntranceMotion, IntoSelectionValue, PatchValidationCache, SelectionValue,
        build_resolve_context, build_state_selector, focus_ring, key_context,
        placement_entrance_transform, read_dynamic_style, resolve_material_mode,
        resolve_with_layers, resolved_color, resolved_opacity, resolved_px, resolved_shadows,
        validate_component_style,
    },
};
use crate::{
    icon::{BuiltinIcon, IconContext, IconSource, WidgetIcons, resolve_icons},
    style::{ComputedStyle, MaterialMode, Part, Resolved, StylePatch, WidgetStyled},
    theme::{
        ControlSize, MaterialPreference, ResolveContext, StyleError, ThemeRuntime, ThemeScope,
        resolve_runtime, resolve_scope_stack,
    },
};

type ChangeCallback = Rc<dyn Fn(SharedString, &mut Context<'_>) -> Result<()>>;
type OpenChangeCallback = Rc<dyn Fn(bool, &mut Context<'_>) -> Result<()>>;
type ResolvedSelectParts =
    std::result::Result<(Vec<ComputedStyle>, bool, MaterialMode), StyleError>;

const SELECT_PARTS: &[&str] = &[
    "value",
    "placeholder",
    "chevron",
    "popup",
    "option",
    "option_description",
    "check",
    "icon",
    "empty",
];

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
    pub label: SharedString,
    /// Optional secondary description line shown below [`Self::label`] inside the popup.
    pub description: Option<SharedString>,
    /// Optional leading icon rendered in the option row and selected trigger.
    pub icon: Option<IconSource>,
    /// Disables selection and keyboard highlighting for this individual option.
    pub disabled: bool,
}

impl SelectOption {
    /// Creates an enabled option with `value` and display `label`.
    pub fn new(value: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            description: None,
            icon: None,
            disabled: false,
        }
    }

    /// Sets an optional secondary description displayed below [`Self::label`] in the popup.
    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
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

/// Sub-part selectors exposed by [`Select`] through [`WidgetStyled::part`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SelectPart {
    /// Selected value text displayed inside the trigger button.
    Value,
    /// Placeholder text displayed in the trigger when nothing is selected.
    Placeholder,
    /// Trailing chevron indicator inside the trigger button.
    Chevron,
    /// Floating anchored listbox container.
    Popup,
    /// Individual selectable option row inside the popup.
    Option,
    /// Secondary description text inside an option row.
    OptionDescription,
    /// Leading checkmark shown on the currently selected option row.
    Check,
    /// Optional leading icon inside an option row and trigger.
    Icon,
    /// Empty-state message displayed when no options are provided.
    Empty,
}

impl Part for SelectPart {
    fn name(&self) -> &str {
        match self {
            Self::Value => "value",
            Self::Placeholder => "placeholder",
            Self::Chevron => "chevron",
            Self::Popup => "popup",
            Self::Option => "option",
            Self::OptionDescription => "option_description",
            Self::Check => "check",
            Self::Icon => "icon",
            Self::Empty => "empty",
        }
    }
}

#[derive(Clone)]
struct SelectStyleConfig {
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

impl SelectStyleConfig {
    fn resolve_parts(
        &self,
        r: &ReadContext<'_>,
        states: &crate::style::StateSelector,
        parts: &[Option<&str>],
    ) -> Result<ResolvedSelectParts> {
        let state = r.read(self.runtime.state_signal())?;
        let material_mode = resolve_material_mode(r, self.runtime, self.material_pref)?;
        let dynamic_style = read_dynamic_style(r, self.dynamic_patch)?;

        let build = || -> std::result::Result<_, StyleError> {
            let recipe = state.styles.recipe("select")?;
            if recipe
                .parts
                .iter()
                .any(|part| !SELECT_PARTS.contains(&part.as_str()))
            {
                return Err(StyleError::new("select.parts", "unsupported select part"));
            }

            let context =
                build_resolve_context(state, &self.ancestor_scopes, &self.instance_scopes)?;
            self.validation_cache.validate(
                state.revision,
                &self.instance_patch,
                &context,
                SELECT_PARTS,
            )?;
            if let Some(dynamic) = dynamic_style {
                dynamic.validate(&context, SELECT_PARTS)?;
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
struct SelectTriggerVisual {
    width: Length,
    min_width: Length,
    height: Length,
    padding_left: AbsoluteLength,
    padding_right: AbsoluteLength,
    gap: AbsoluteLength,
    radius: AbsoluteLength,
    border_width: AbsoluteLength,
    border_style: BorderStyle,
    border_color: Rgba,
    bg: Fill,
    opacity: f32,
    value_fg: Rgba,
    placeholder_fg: Rgba,
    font_size: AbsoluteLength,
    font_weight: u16,
    icon_size: Length,
    icon_fg: Rgba,
    chevron_size: Length,
    chevron_fg: Rgba,
    outline_style: BorderStyle,
    outline_width: AbsoluteLength,
    outline_offset: AbsoluteLength,
    outline_color: Rgba,
    cursor: Cursor,
    animations_enabled: bool,
}

impl SelectTriggerVisual {
    fn error_fallback(full_width: bool) -> Self {
        Self {
            width: if full_width {
                percent(100.0)
            } else {
                Length::from(px(240.0))
            },
            min_width: Length::from(px(120.0)),
            height: Length::from(px(34.0)),
            padding_left: px(12.0).into(),
            padding_right: px(12.0).into(),
            gap: px(8.0).into(),
            radius: px(8.0).into(),
            border_width: px(1.0).into(),
            border_style: BorderStyle::Solid,
            border_color: rgb(0xd9d9d9),
            bg: Fill::Solid(rgb(0xffffff)),
            opacity: 1.0,
            value_fg: rgb(0x202126),
            placeholder_fg: rgb(0x626c7b),
            font_size: px(14.0).into(),
            font_weight: 400,
            icon_size: Length::from(px(15.0)),
            icon_fg: rgb(0x505866),
            chevron_size: Length::from(px(14.0)),
            chevron_fg: rgb(0x626c7b),
            outline_style: BorderStyle::None,
            outline_width: px(0.0).into(),
            outline_offset: px(0.0).into(),
            outline_color: Rgba::new(0, 0, 0, 0),
            cursor: Cursor::Pointer,
            animations_enabled: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct SelectPopupVisual {
    padding_top: AbsoluteLength,
    padding_right: AbsoluteLength,
    padding_bottom: AbsoluteLength,
    padding_left: AbsoluteLength,
    padding_top_px: f32,
    gap: AbsoluteLength,
    gap_px: f32,
    radius: AbsoluteLength,
    border_width: AbsoluteLength,
    border_style: BorderStyle,
    border_color: Rgba,
    bg: Fill,
    shadows: Rc<[BoxShadow]>,
    empty_px: AbsoluteLength,
    empty_py: AbsoluteLength,
    empty_fg: Rgba,
    empty_font_size: AbsoluteLength,
    row_stride_plain: f32,
    row_stride_desc: f32,
    animations_enabled: bool,
}

impl SelectPopupVisual {
    fn error_fallback() -> Self {
        Self {
            padding_top: px(4.0).into(),
            padding_right: px(4.0).into(),
            padding_bottom: px(4.0).into(),
            padding_left: px(4.0).into(),
            padding_top_px: 4.0,
            gap: px(2.0).into(),
            gap_px: 2.0,
            radius: px(8.0).into(),
            border_width: px(1.0).into(),
            border_style: BorderStyle::Solid,
            border_color: rgb(0xe7e9ee),
            bg: Fill::Solid(rgb(0xffffff)),
            shadows: Rc::from([]),
            empty_px: px(10.0).into(),
            empty_py: px(12.0).into(),
            empty_fg: rgb(0x626c7b),
            empty_font_size: px(13.0).into(),
            row_stride_plain: 34.0,
            row_stride_desc: 48.0,
            animations_enabled: false,
        }
    }

    fn option_reveal_bounds(&self, options: &[SelectOption], index: usize) -> (Origin, Size) {
        let top_pad = self.padding_top_px;
        let gap = self.gap_px;
        let mut y = top_pad;
        for opt in options.iter().take(index) {
            let h = if opt.description.is_some() {
                self.row_stride_desc
            } else {
                self.row_stride_plain
            };
            y += h + gap;
        }
        let target_h = if options
            .get(index)
            .is_some_and(|opt| opt.description.is_some())
        {
            self.row_stride_desc
        } else {
            self.row_stride_plain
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

#[derive(Clone, Debug, PartialEq)]
struct SelectOptionVisual {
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

impl SelectOptionVisual {
    fn error_fallback(disabled: bool, selected: bool, hovered: bool) -> Self {
        let bg = if selected {
            rgb(0xeaf3ff)
        } else if hovered && !disabled {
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
                Cursor::Default
            } else {
                Cursor::Pointer
            },
        }
    }
}

fn fill_of(
    gradient: &Option<crate::style::ResolvedGradient>,
    bg: &Resolved<Rgba>,
    default: Rgba,
) -> Fill {
    if let Some(grad) = gradient {
        Fill::Gradient(grad.to_solor(0.0))
    } else {
        Fill::Solid(resolved_color(bg, default))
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
    let states = build_state_selector(
        disabled,
        is_hovered,
        is_pressed,
        is_focus_visible,
        is_open,
        false,
    );

    let resolved = cfg.resolve_parts(
        r,
        &states,
        &[
            None,
            Some("value"),
            Some("placeholder"),
            Some("chevron"),
            Some("icon"),
        ],
    )?;

    Ok(match resolved {
        Ok((parts, animations_enabled, _)) => {
            let [root, value, placeholder, chevron, icon] = parts.try_into().expect("5 parts");
            let (outline_style, outline_width, outline_offset, outline_color) =
                focus_ring(is_focus_visible, disabled, &root.focus_ring_color);
            let width = if cfg.full_width {
                percent(100.0)
            } else {
                match root.width {
                    Resolved::Value(v) => Length::from(v),
                    _ => Length::from(px(240.0)),
                }
            };
            let min_width = match root.min_width {
                Resolved::Value(v) => Length::from(v),
                _ => Length::from(px(120.0)),
            };
            let height = match root.height {
                Resolved::Value(v) => Length::from(v),
                _ => Length::from(px(34.0)),
            };
            let border_color = resolved_color(&root.border_color, rgb(0xd9d9d9));
            let border_width = resolved_px(&root.border_width, 1.0);
            let border_style = root.border_style.unwrap_or(BorderStyle::Solid);

            SelectTriggerVisual {
                width,
                min_width,
                height,
                padding_left: resolved_px(&root.padding_left, 12.0).into(),
                padding_right: resolved_px(&root.padding_right, 12.0).into(),
                gap: resolved_px(&root.gap, 8.0).into(),
                radius: resolved_px(&root.radius, 8.0).into(),
                border_width: border_width.into(),
                border_style,
                border_color,
                bg: fill_of(&root.background_gradient, &root.background, rgb(0xffffff)),
                opacity: resolved_opacity(&root.opacity, 1.0),
                value_fg: resolved_color(
                    &value.foreground,
                    resolved_color(&root.foreground, rgb(0x202126)),
                ),
                placeholder_fg: resolved_color(&placeholder.foreground, rgb(0x626c7b)),
                font_size: resolved_px(&value.font_size, resolved_px(&root.font_size, 14.0).get())
                    .into(),
                font_weight: value.font_weight.or(root.font_weight).unwrap_or(400),
                icon_size: match icon.width {
                    Resolved::Value(v) => Length::from(v),
                    _ => Length::from(px(15.0)),
                },
                icon_fg: resolved_color(&icon.foreground, rgb(0x505866)),
                chevron_size: match chevron.width {
                    Resolved::Value(v) => Length::from(v),
                    _ => Length::from(px(14.0)),
                },
                chevron_fg: resolved_color(&chevron.foreground, rgb(0x626c7b)),
                outline_style,
                outline_width,
                outline_offset,
                outline_color,
                cursor: if disabled {
                    Cursor::Default
                } else {
                    Cursor::Pointer
                },
                animations_enabled: animations_enabled && !disabled,
            }
        }
        Err(err) => {
            log::warn!("Select trigger style error: {err}");
            SelectTriggerVisual::error_fallback(cfg.full_width)
        }
    })
}

fn compute_popup_visual(r: &ReadContext<'_>, cfg: &SelectStyleConfig) -> Result<SelectPopupVisual> {
    let states = build_state_selector(false, false, false, false, false, false);
    let resolved = cfg.resolve_parts(
        r,
        &states,
        &[
            Some("popup"),
            Some("option"),
            Some("option_description"),
            Some("empty"),
        ],
    )?;

    Ok(match resolved {
        Ok((parts, animations_enabled, _)) => {
            let [popup, option, desc, empty] = parts.try_into().expect("4 parts");
            let opt_min_h = resolved_px(&option.min_height, 32.0).get();
            let opt_py = resolved_px(&option.padding_top, 6.0).get()
                + resolved_px(&option.padding_bottom, 6.0).get();
            let opt_font = resolved_px(&option.font_size, 14.0).get();
            let desc_font = resolved_px(&desc.font_size, 12.0).get();
            let row_plain = opt_min_h.max(opt_font * 1.35 + opt_py);
            let row_desc = opt_min_h.max(opt_font * 1.35 + desc_font * 1.35 + 2.0 + opt_py);
            let border_style = popup.border_style.unwrap_or(BorderStyle::Solid);

            let padding_top = resolved_px(&popup.padding_top, 4.0);
            let gap = resolved_px(&popup.gap, 2.0);
            SelectPopupVisual {
                padding_top: padding_top.into(),
                padding_right: resolved_px(&popup.padding_right, 4.0).into(),
                padding_bottom: resolved_px(&popup.padding_bottom, 4.0).into(),
                padding_left: resolved_px(&popup.padding_left, 4.0).into(),
                padding_top_px: padding_top.get(),
                gap: gap.into(),
                gap_px: gap.get(),
                radius: resolved_px(&popup.radius, 8.0).into(),
                border_width: resolved_px(&popup.border_width, 1.0).into(),
                border_style,
                border_color: resolved_color(&popup.border_color, rgb(0xe7e9ee)),
                bg: fill_of(&popup.background_gradient, &popup.background, rgb(0xffffff)),
                shadows: resolved_shadows(&popup.shadows),
                empty_px: resolved_px(&empty.padding_left, 10.0).into(),
                empty_py: resolved_px(&empty.padding_top, 12.0).into(),
                empty_fg: resolved_color(&empty.foreground, rgb(0x626c7b)),
                empty_font_size: resolved_px(&empty.font_size, 13.0).into(),
                row_stride_plain: row_plain,
                row_stride_desc: row_desc,
                animations_enabled,
            }
        }
        Err(err) => {
            log::warn!("Select popup style error: {err}");
            SelectPopupVisual::error_fallback()
        }
    })
}

fn compute_option_visual(
    r: &ReadContext<'_>,
    cfg: &SelectStyleConfig,
    disabled: bool,
    selected_sig: Signal<bool>,
    highlighted_sig: Signal<bool>,
) -> Result<SelectOptionVisual> {
    let selected = *r.read(selected_sig)?;
    let hovered = !disabled && *r.read(highlighted_sig)?;
    let states = build_state_selector(disabled, hovered, false, false, selected, false);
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

    Ok(match resolved {
        Ok((parts, _, _)) => {
            let [option, desc, check, icon] = parts.try_into().expect("4 parts");
            let fg = resolved_color(&option.foreground, rgb(0x202126));
            SelectOptionVisual {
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
                font_weight: option
                    .font_weight
                    .unwrap_or(if selected { 500 } else { 400 }),
                desc_fg: resolved_color(&desc.foreground, rgb(0x626c7b)),
                desc_font_size: resolved_px(&desc.font_size, 12.0).into(),
                check_size: match check.width {
                    Resolved::Value(v) => Length::from(v),
                    _ => Length::from(px(14.0)),
                },
                check_fg: resolved_color(&check.foreground, fg),
                icon_size: match icon.width {
                    Resolved::Value(v) => Length::from(v),
                    _ => Length::from(px(15.0)),
                },
                icon_fg: resolved_color(&icon.foreground, fg),
                cursor: if disabled {
                    Cursor::Default
                } else {
                    Cursor::Pointer
                },
            }
        }
        Err(err) => {
            log::warn!("Select option style error: {err}");
            SelectOptionVisual::error_fallback(disabled, selected, hovered)
        }
    })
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

struct TypeaheadState {
    query: String,
    last_key: Instant,
}

impl Default for TypeaheadState {
    fn default() -> Self {
        Self {
            query: String::new(),
            last_key: Instant::now() - TYPEAHEAD_TIMEOUT,
        }
    }
}

impl TypeaheadState {
    fn push_and_find(
        &mut self,
        ch: char,
        options: &[SelectOption],
        current: Option<usize>,
    ) -> Option<usize> {
        if options.is_empty() {
            return None;
        }
        let now = Instant::now();
        if now.saturating_duration_since(self.last_key) > TYPEAHEAD_TIMEOUT {
            self.query.clear();
        }
        self.last_key = now;
        for lower in ch.to_lowercase() {
            self.query.push(lower);
        }

        let start = current.map_or(0, |idx| (idx + 1) % options.len());
        let matches_query = |opt: &SelectOption, needle: &str| -> bool {
            !opt.disabled && opt.label.to_lowercase().starts_with(needle)
        };

        if let Some(found) = (0..options.len())
            .map(|offset| (start + offset) % options.len())
            .find(|&i| matches_query(&options[i], &self.query))
        {
            return Some(found);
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
            return (0..options.len())
                .map(|offset| (start + offset) % options.len())
                .find(|&i| matches_query(&options[i], &self.query));
        }
        None
    }
}

/// Anchored dropdown selector (`ComboBox` trigger + `ListBox` popup) with `"select"` recipe styling.
pub struct Select {
    value: SelectionValue,
    options: Vec<SelectOption>,
    placeholder: Property<SharedString>,
    empty_label: Property<SharedString>,
    disabled: Property<bool>,
    open: Option<Signal<bool>>,
    on_change: Option<ChangeCallback>,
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
    key_bindings: Vec<(Shortcut, SelectAction)>,
    scopes: Vec<ThemeScope>,
    theme: Option<ThemeRuntime>,
    material: MaterialPreference,
    style: StylePatch,
    dynamic_style: Option<Signal<StylePatch>>,
    transition_duration: Duration,
}

impl Select {
    /// Creates a dropdown selector bound to `value` and populated with `options`.
    pub fn new(value: impl IntoSelectionValue, options: Vec<SelectOption>) -> Self {
        Self {
            value: value.into_selection_value(),
            options,
            placeholder: Property::from(SharedString::from("Select an option")),
            empty_label: Property::from(SharedString::from("No options")),
            disabled: Property::from(false),
            open: None,
            on_change: None,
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
            key_bindings: default_select_bindings(),
            scopes: Vec::new(),
            theme: None,
            material: MaterialPreference::Follow,
            style: StylePatch::default(),
            dynamic_style: None,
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
        self.size = Some(size);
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

    /// Controls whether the popup width matches the trigger's laid-out width (`true` by default).
    pub fn match_trigger_width(mut self, match_width: bool) -> Self {
        self.match_trigger_width = match_width;
        self
    }

    /// Selects a named variant from the `"select"` recipe (`"outline"`, `"filled"`, `"subtle"`, `"invalid"`).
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

    /// Overrides icons used by this selector (merges onto ancestor [`crate::provide_icons`]).
    pub fn icons(mut self, icons: WidgetIcons) -> Self {
        self.icons = icons;
        self
    }

    /// Sets an explicit accessible label on the [`Role::ComboBox`] trigger.
    pub fn aria_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.accessible_label = Some(label.into());
        self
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

    /// Applies an instance theme scope (`"light"`, `"dark"`, style set, or overlay).
    pub fn scope(mut self, scope: ThemeScope) -> Self {
        self.scopes.push(scope);
        self
    }

    /// Pins this selector to a specific [`ThemeRuntime`] instead of resolving from context.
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

    /// Binds a custom keyboard `shortcut` to a [`SelectAction`], taking precedence over earlier bindings for the same shortcut.
    pub fn key_binding(mut self, shortcut: impl Into<Shortcut>, action: SelectAction) -> Self {
        self.key_bindings.push((shortcut.into(), action));
        self
    }

    /// Validates this selector's scopes, style overrides, and variant against `"select"`.
    pub fn validate(
        &self,
        context: &ResolveContext<'_>,
        styles: &crate::style::ComponentStyles,
    ) -> std::result::Result<(), StyleError> {
        validate_component_style(
            context,
            styles,
            "select",
            SELECT_PARTS,
            &self.scopes,
            &self.style,
            self.variant.as_deref(),
        )
    }
}

impl WidgetStyled for Select {
    type Part = SelectPart;

    fn style_mut(&mut self) -> &mut StylePatch {
        &mut self.style
    }
}

impl Render for Select {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_runtime(cx, self.theme);
        let ancestor_scopes = resolve_scope_stack(cx).unwrap_or_else(|| Rc::from([]));
        let cfg = Rc::new(SelectStyleConfig {
            runtime,
            ancestor_scopes,
            instance_scopes: self.scopes,
            variant: self.variant,
            size_layer: self.size.map(ControlSize::style_patch),
            instance_patch: self.style,
            validation_cache: PatchValidationCache::default(),
            dynamic_patch: self.dynamic_style,
            material_pref: self.material,
            full_width: self.full_width,
            transition_duration: self.transition_duration,
        });

        let resolved_icons = Rc::new(resolve_icons(cx, &self.icons));
        let options: Rc<[SelectOption]> = Rc::from(self.options);
        let value_prop = self.value;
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
                    Some(idx) => Ok(options[idx].label.clone()),
                    None => Ok(r.read_prop(&placeholder_prop)?),
                }
            })
            .expect("trigger text signal");
        let trigger_value_sem = cx
            .derived({
                let options = Rc::clone(&options);
                move |r| match *r.read(selected_option)? {
                    Some(idx) => Ok(options[idx].label.clone()),
                    None => Ok(SharedString::from("")),
                }
            })
            .expect("trigger semantic value signal");

        let trigger_text_color = cx
            .derived(move |r| {
                let tv = r.read(trigger_visual)?;
                let selected = *r.read(has_selection)?;
                Ok(if selected {
                    tv.value_fg
                } else {
                    tv.placeholder_fg
                })
            })
            .expect("trigger text color");

        let trigger_icon_color = cx
            .derived(move |r| Ok(r.read(trigger_visual)?.icon_fg))
            .expect("trigger icon color");
        let trigger_chevron_color = cx
            .derived(move |r| Ok(r.read(trigger_visual)?.chevron_fg))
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
                if *cx.read(open_sig)? != next_open {
                    cx.set(open_sig, next_open)?;
                }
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
            Rc::new(move |idx: usize, cx: &mut Context<'_>| -> Result<()> {
                let Some(opt) = options.get(idx) else {
                    return Ok(());
                };
                if opt.disabled {
                    return Ok(());
                }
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
        let chevron_size = Property::from_signal(trigger_visual, |v| v.chevron_size);

        let trigger_leading_icon = {
            let options = Rc::clone(&options);
            let icon_size = Property::from_signal(trigger_visual, |v| v.icon_size);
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
        let overlay_match_width = self.match_trigger_width;
        let max_popup_height = self.max_popup_height;
        let empty_label = self.empty_label;

        let popup_overlay = Overlay::new(Property::from_signal(effective_open, |&open| open), {
            let cfg = Rc::clone(&cfg);
            let options = Rc::clone(&options);
            let resolved_icons = Rc::clone(&resolved_icons);
            let scroll_handle = scroll_handle.clone();
            let commit_index = Rc::clone(&commit_index);
            let empty_label = empty_label.clone();
            move || {
                let cfg = Rc::clone(&cfg);
                let options = Rc::clone(&options);
                let resolved_icons = Rc::clone(&resolved_icons);
                let scroll_handle = scroll_handle.clone();
                let commit_index = Rc::clone(&commit_index);
                let empty_label = empty_label.clone();
                component(move |cx| {
                    let pv = cx.read(popup_visual).expect("popup visual").clone();
                    let entrance =
                        EntranceMotion::new(cx, pv.animations_enabled, cfg.transition_duration);
                    let check_icon = resolved_icons.resolve(BuiltinIcon::Check);

                    let popup_shell = div()
                        .w_full()
                        .min_w(px(140.0))
                        .max_h(max_popup_height)
                        .relative()
                        .flex()
                        .flex_col()
                        .items_stretch()
                        .rounded(Property::from_signal(popup_visual, |v| v.radius))
                        .bg(Property::from_signal(popup_visual, |v| {
                            Background::Fixed(v.bg.clone())
                        }))
                        .border(Property::from_signal(popup_visual, |v| v.border_width))
                        .border_style(Property::from_signal(popup_visual, |v| v.border_style))
                        .border_color(Property::from_signal(popup_visual, |v| v.border_color))
                        .shadow(Property::from_signal(popup_visual, |v| v.shadows.clone()))
                        .opacity(Property::from_signal(entrance.progress(), |&p| p))
                        .transform(Property::from_signal(entrance.progress(), move |&p| {
                            placement_entrance_transform(overlay_placement, p, 6.0)
                        }))
                        .on_frame_when(entrance.active(), {
                            let entrance = entrance.clone();
                            move |now, cx| entrance.step(now, cx)
                        });

                    let mut list = div()
                        .w_full()
                        .flex_1()
                        .min_h(px(0.0))
                        .overflow_y_scroll()
                        .track_scroll(&scroll_handle)
                        .flex()
                        .flex_col()
                        .items_stretch()
                        .pt(Property::from_signal(popup_visual, |v| v.padding_top))
                        .pr(Property::from_signal(popup_visual, |v| v.padding_right))
                        .pb(Property::from_signal(popup_visual, |v| v.padding_bottom))
                        .pl(Property::from_signal(popup_visual, |v| v.padding_left))
                        .gap(Property::from_signal(popup_visual, |v| v.gap))
                        .role(Role::ListBox)
                        .track_semantics(listbox_sem)
                        .labelled_by(trigger_sem);

                    if options.is_empty() {
                        list = list.child(
                            div()
                                .px(Property::from_signal(popup_visual, |v| v.empty_px))
                                .py(Property::from_signal(popup_visual, |v| v.empty_py))
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_center()
                                .child(
                                    text(empty_label.clone())
                                        .text_size(Property::from_signal(popup_visual, |v| {
                                            v.empty_font_size
                                        }))
                                        .text_color(Property::from_signal(popup_visual, |v| {
                                            v.empty_fg
                                        })),
                                ),
                        );
                        return popup_shell.child(list);
                    }

                    for (idx, opt) in options.iter().enumerate() {
                        let opt_value = opt.value.clone();
                        let opt_disabled = opt.disabled;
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
                                size: Property::from_signal(opt_visual, |v| v.check_size),
                                color: check_fg_sig,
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
                                    .display(Property::from_signal(is_selected, |&sel| {
                                        if sel { Display::Flex } else { Display::None }
                                    }))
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
                                    .text_size(Property::from_signal(opt_visual, |v| v.font_size))
                                    .font_weight(Property::from_signal(opt_visual, |v| {
                                        v.font_weight
                                    }))
                                    .text_color(Property::from_signal(opt_visual, |v| v.fg))
                                    .truncate(),
                            );
                        if let Some(desc) = &opt.description {
                            label_col = label_col.child(
                                text(desc.clone())
                                    .text_size(Property::from_signal(opt_visual, |v| {
                                        v.desc_font_size
                                    }))
                                    .text_color(Property::from_signal(opt_visual, |v| v.desc_fg))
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
                            .flex_shrink(0.0)
                            .role(Role::ListBoxOption)
                            .label(opt.label.clone())
                            .selected(Property::from_signal(is_selected, |&s| s))
                            .disabled(opt_disabled)
                            .child(check_slot);

                        if let Some(icon) = &opt.icon {
                            let icon_el = icon.render(
                                &IconContext {
                                    size: Property::from_signal(opt_visual, |v| v.icon_size),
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
                                    if entered {
                                        cx.set(highlighted, Some(idx))?;
                                    }
                                    Ok(())
                                })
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

                        list = list.child(row);
                    }
                    popup_shell.child(list).child(
                        ThemedScrollbar::vertical(&scroll_handle)
                            .variant("thin")
                            .theme(cfg.runtime)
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
                .match_anchor_width(overlay_match_width),
        )
        .dismiss_on_escape(true)
        .dismiss_on_outside_pointer(true)
        .on_dismiss({
            let set_open = Rc::clone(&set_open);
            move |cx| set_open(false, cx)
        });

        let mut trigger = div()
            .w(Property::from_signal(trigger_visual, |v| v.width))
            .min_w(Property::from_signal(trigger_visual, |v| v.min_width))
            .h(Property::from_signal(trigger_visual, |v| v.height))
            .pl(Property::from_signal(trigger_visual, |v| v.padding_left))
            .pr(Property::from_signal(trigger_visual, |v| v.padding_right))
            .gap(Property::from_signal(trigger_visual, |v| v.gap))
            .rounded(Property::from_signal(trigger_visual, |v| v.radius))
            .border(Property::from_signal(trigger_visual, |v| v.border_width))
            .border_style(Property::from_signal(trigger_visual, |v| v.border_style))
            .border_color(Property::from_signal(trigger_visual, |v| v.border_color))
            .bg(Property::from_signal(trigger_visual, |v| {
                Background::Fixed(v.bg.clone())
            }))
            .opacity(Property::from_signal(trigger_visual, |v| v.opacity))
            .outline_style(Property::from_signal(trigger_visual, |v| v.outline_style))
            .outline_width(Property::from_signal(trigger_visual, |v| v.outline_width))
            .outline_offset(Property::from_signal(trigger_visual, |v| v.outline_offset))
            .outline_color(Property::from_signal(trigger_visual, |v| v.outline_color))
            .cursor(Property::from_signal(trigger_visual, |v| v.cursor))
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
                        .text_size(Property::from_signal(trigger_visual, |v| v.font_size))
                        .font_weight(Property::from_signal(trigger_visual, |v| v.font_weight))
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
                    if let Some(next) = typeahead.borrow_mut().push_and_find(ch, &options, cur) {
                        cx.set(highlighted, Some(next))?;
                        reveal_index(next, cx)?;
                    }
                    cx.prevent_default();
                }
                Ok(())
            }
        });

        trigger.pressable(press_behavior)
    }
}
