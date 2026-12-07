//! Searchable command launcher (`CommandPalette`) supporting modal overlay and inline modes.
use std::{cell::Cell, rc::Rc, time::Duration};

use anyhow::Result;
use solor::{
    AbsoluteLength, Context, Fill, FocusHandle, IntoElement, Length, ListScrollHandle, Overlay,
    OverlayPosition, ParentElement, Pixels, ReadContext, Render, Rgba, ScrollAlignment,
    SharedString, Signal, Styled, component, div,
    keyboard::{Key, NamedKey, Shortcut},
    percent, px, rgb,
    semantics::{Role, SemanticActionKind},
    style::{Background, BorderStyle, BoxShadow, Cursor, Display, Property, Transform},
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
        EntranceMotion, PatchValidationCache, ShortcutHint, build_resolve_context,
        build_state_selector, key_context, read_dynamic_style, resolve_material_mode,
        resolve_with_layers, resolved_color, resolved_opacity, resolved_px, resolved_shadows,
        validate_component_style,
    },
};
use crate::{
    icon::{IconContext, IconSource, WidgetIcons, resolve_icons},
    style::{
        ComputedStyle, MaterialMode, Part, Resolved, ResolvedGradient, StylePatch, WidgetStyled,
    },
    theme::{
        MaterialPreference, ResolveContext, StyleError, ThemeRuntime, ThemeScope, resolve_runtime,
        resolve_scope_stack,
    },
};

type InvokeCallback = Rc<dyn Fn(CommandItem, &mut Context<'_>) -> Result<()>>;
type QueryChangeCallback = Rc<dyn Fn(SharedString, &mut Context<'_>) -> Result<()>>;
type OpenChangeCallback = Rc<dyn Fn(bool, &mut Context<'_>) -> Result<()>>;
type DismissCallback = Rc<dyn Fn(&mut Context<'_>) -> Result<()>>;
type ResolvedPaletteParts =
    std::result::Result<(Vec<ComputedStyle>, bool, MaterialMode), StyleError>;

const COMMAND_PALETTE_PARTS: &[&str] = &[
    "backdrop",
    "surface",
    "search",
    "separator",
    "group",
    "item",
    "description",
    "shortcut",
    "icon",
    "empty",
    "footer",
];

const DEFAULT_ROW_ESTIMATE_PX: f32 = 40.0;
const DESCRIPTION_EXTRA_HEIGHT_PX: f32 = 16.0;
const LIST_VERTICAL_PADDING_PX: f32 = 8.0;

/// One searchable command entry displayed inside a [`CommandPalette`].
#[derive(Clone, Debug)]
pub struct CommandItem {
    /// Unique identifier returned to [`CommandPalette::on_invoke`].
    pub id: SharedString,
    /// Primary display label shown in the palette row.
    pub label: SharedString,
    /// Optional secondary description line shown below [`Self::label`].
    pub description: Option<SharedString>,
    /// Extra whitespace-separated search terms matched alongside `label` and `description`.
    pub keywords: SharedString,
    /// Optional section heading used to group related commands.
    pub group: Option<SharedString>,
    /// Optional leading icon rendered before the label.
    pub icon: Option<IconSource>,
    /// Optional trailing keyboard shortcut badge rendered on the row.
    pub shortcut: Option<ShortcutHint>,
    /// Disables pointer and keyboard selection for this command.
    pub disabled: bool,
}

impl CommandItem {
    /// Creates an enabled command with identifier `id` and display `label`.
    pub fn new(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            description: None,
            keywords: SharedString::from_static(""),
            group: None,
            icon: None,
            shortcut: None,
            disabled: false,
        }
    }

    /// Sets an optional secondary description displayed below [`Self::label`].
    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Sets additional search keywords matched during filtering.
    pub fn keywords(mut self, keywords: impl Into<SharedString>) -> Self {
        self.keywords = keywords.into();
        self
    }

    /// Assigns this command to a named visual group section.
    pub fn group(mut self, group: impl Into<SharedString>) -> Self {
        self.group = Some(group.into());
        self
    }

    /// Sets an optional leading icon rendered before [`Self::label`].
    pub fn icon(mut self, icon: impl Into<IconSource>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Sets an optional trailing shortcut hint badge (display-only).
    pub fn shortcut(mut self, shortcut: impl Into<ShortcutHint>) -> Self {
        self.shortcut = Some(shortcut.into());
        self
    }

    /// Disables selection and invocation for this command.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

#[derive(Clone)]
enum CommandItemsSource {
    Fixed(Rc<[CommandItem]>),
    Signal(Signal<Vec<CommandItem>>),
    Property(Property<Vec<CommandItem>>),
}

impl CommandItemsSource {
    fn read_rc(&self, r: &ReadContext<'_>) -> Result<Rc<[CommandItem]>> {
        match self {
            Self::Fixed(items) => Ok(Rc::clone(items)),
            Self::Signal(sig) => Ok(Rc::from(r.read(*sig)?.as_slice())),
            Self::Property(prop) => Ok(Rc::from(r.read_prop(prop)?.as_slice())),
        }
    }

    fn read_in(&self, cx: &Context<'_>) -> Result<Rc<[CommandItem]>> {
        match self {
            Self::Fixed(items) => Ok(Rc::clone(items)),
            Self::Signal(sig) => Ok(Rc::from(cx.read(*sig)?.as_slice())),
            Self::Property(prop) => Ok(Rc::from(prop.read_in(cx)?.as_slice())),
        }
    }
}

fn filter_command_items(
    items: &[CommandItem],
    query: &str,
    filtering: bool,
    loading: bool,
) -> FilteredPicker {
    filter_and_group(
        items.iter().map(|item| PickerCandidate {
            label: item.label.as_str(),
            description: item.description.as_deref(),
            keywords: item.keywords.as_str(),
            group: item.group.as_ref(),
            disabled: item.disabled,
        }),
        query,
        filtering,
        loading,
    )
}

fn resolve_effective_active(
    desired: Option<&SharedString>,
    filtered: &FilteredPicker,
    items: &[CommandItem],
) -> Option<usize> {
    if let Some(target_id) = desired
        && let Some(&(idx, _)) = filtered
            .enabled
            .iter()
            .find(|&&(idx, _)| items.get(idx).is_some_and(|it| it.id == *target_id))
    {
        return Some(idx);
    }
    filtered.enabled.first().map(|&(idx, _)| idx)
}

/// Opaque command source produced by [`IntoCommandItems`].
#[doc(hidden)]
#[derive(Clone)]
pub struct CommandItems(CommandItemsSource);

/// Converts static slices, vectors, signals, or properties of [`CommandItem`] into a [`CommandPalette`] source.
pub trait IntoCommandItems {
    #[doc(hidden)]
    fn into_command_items(self) -> CommandItems;
}

impl IntoCommandItems for Vec<CommandItem> {
    fn into_command_items(self) -> CommandItems {
        CommandItems(CommandItemsSource::Fixed(Rc::from(self)))
    }
}

impl IntoCommandItems for Rc<[CommandItem]> {
    fn into_command_items(self) -> CommandItems {
        CommandItems(CommandItemsSource::Fixed(self))
    }
}

impl IntoCommandItems for Signal<Vec<CommandItem>> {
    fn into_command_items(self) -> CommandItems {
        CommandItems(CommandItemsSource::Signal(self))
    }
}

impl IntoCommandItems for Property<Vec<CommandItem>> {
    fn into_command_items(self) -> CommandItems {
        CommandItems(CommandItemsSource::Property(self))
    }
}

/// Keyboard navigation and invocation actions supported by [`CommandPalette`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CommandPaletteAction {
    /// Highlight the previous enabled command.
    Previous,
    /// Highlight the next enabled command.
    Next,
    /// Highlight the first enabled command.
    First,
    /// Highlight the last enabled command.
    Last,
    /// Invoke the currently highlighted command.
    Confirm,
    /// Dismiss the palette without invoking a command.
    Dismiss,
}

fn default_palette_bindings() -> Vec<(Shortcut, CommandPaletteAction)> {
    vec![
        (Key::ArrowUp.into(), CommandPaletteAction::Previous),
        (Key::ArrowDown.into(), CommandPaletteAction::Next),
        (Key::Enter.into(), CommandPaletteAction::Confirm),
        (Key::Escape.into(), CommandPaletteAction::Dismiss),
    ]
}

/// Sub-part selectors exposed by [`CommandPalette`] through [`WidgetStyled::part`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CommandPalettePart {
    /// Full-viewport scrim rendered behind modal palettes.
    Backdrop,
    /// Floating or inline palette surface container.
    Surface,
    /// Search input bar at the top of the palette.
    Search,
    /// Divider line separating the search input from results.
    Separator,
    /// Section group header row inside the results list.
    Group,
    /// Selectable command item row.
    Item,
    /// Secondary description text inside a command row.
    Description,
    /// Trailing shortcut keycap pill inside a command row.
    Shortcut,
    /// Optional leading icon inside a command row.
    Icon,
    /// Empty or loading placeholder box shown when no results are displayed.
    Empty,
    /// Bottom keyboard hint bar inside the palette.
    Footer,
}

impl Part for CommandPalettePart {
    fn name(&self) -> &str {
        match self {
            Self::Backdrop => "backdrop",
            Self::Surface => "surface",
            Self::Search => "search",
            Self::Separator => "separator",
            Self::Group => "group",
            Self::Item => "item",
            Self::Description => "description",
            Self::Shortcut => "shortcut",
            Self::Icon => "icon",
            Self::Empty => "empty",
            Self::Footer => "footer",
        }
    }
}

#[derive(Clone)]
struct PaletteStyleConfig {
    runtime: ThemeRuntime,
    ancestor_scopes: Rc<[ThemeScope]>,
    instance_scopes: Vec<ThemeScope>,
    variant: Option<String>,
    instance_patch: StylePatch,
    validation_cache: PatchValidationCache,
    dynamic_patch: Option<Signal<StylePatch>>,
    material_pref: MaterialPreference,
    transition_duration: Duration,
}

impl PaletteStyleConfig {
    fn resolve_parts(
        &self,
        r: &ReadContext<'_>,
        states: &crate::style::StateSelector,
        parts: &[Option<&str>],
    ) -> Result<ResolvedPaletteParts> {
        let state = r.read(self.runtime.state_signal())?;
        let material_mode = resolve_material_mode(r, self.runtime, self.material_pref)?;
        let dynamic_style = read_dynamic_style(r, self.dynamic_patch)?;

        let build = || -> std::result::Result<_, StyleError> {
            let recipe = state.styles.recipe("command_palette")?;
            if recipe
                .parts
                .iter()
                .any(|part| !COMMAND_PALETTE_PARTS.contains(&part.as_str()))
            {
                return Err(StyleError::new(
                    "command_palette.parts",
                    "unsupported command_palette part",
                ));
            }

            let context =
                build_resolve_context(state, &self.ancestor_scopes, &self.instance_scopes)?;
            self.validation_cache.validate(
                state.revision,
                &self.instance_patch,
                &context,
                COMMAND_PALETTE_PARTS,
            )?;
            if let Some(dynamic) = dynamic_style {
                dynamic.validate(&context, COMMAND_PALETTE_PARTS)?;
            }

            let variant = self.variant.as_deref();
            let mut resolved = Vec::with_capacity(parts.len());
            for part in parts {
                resolved.push(resolve_with_layers(
                    recipe,
                    variant,
                    material_mode,
                    None,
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
struct PaletteVisual {
    backdrop_bg: Fill,
    surface_width: Length,
    surface_min_width: Length,
    surface_radius: AbsoluteLength,
    surface_border_width: AbsoluteLength,
    surface_border_style: BorderStyle,
    surface_border_color: Rgba,
    surface_bg: Fill,
    surface_shadows: Rc<[BoxShadow]>,
    search_height: Pixels,
    search_padding_x: Pixels,
    search_font_size: Pixels,
    search_fg: Rgba,
    separator_height: Pixels,
    separator_bg: Fill,
    group_min_height: Pixels,
    group_padding_top: AbsoluteLength,
    group_padding_bottom: AbsoluteLength,
    group_padding_left: AbsoluteLength,
    group_padding_right: AbsoluteLength,
    group_font_size: AbsoluteLength,
    group_font_weight: u16,
    group_fg: Rgba,
    empty_min_height: Length,
    empty_px: AbsoluteLength,
    empty_py: AbsoluteLength,
    empty_font_size: AbsoluteLength,
    empty_fg: Rgba,
    footer_px: AbsoluteLength,
    footer_py: AbsoluteLength,
    footer_gap: AbsoluteLength,
    footer_bg: Fill,
    footer_font_size: AbsoluteLength,
    footer_fg: Rgba,
    item_min_height: Pixels,
    animations_enabled: bool,
}

impl PaletteVisual {
    fn error_fallback() -> Self {
        let err = rgb(0xb91c1c);
        Self {
            backdrop_bg: Fill::Solid(Rgba::new(0, 0, 0, 110)),
            surface_width: px(560.0).into(),
            surface_min_width: px(320.0).into(),
            surface_radius: px(12.0).into(),
            surface_border_width: px(1.0).into(),
            surface_border_style: BorderStyle::Solid,
            surface_border_color: err,
            surface_bg: Fill::Solid(rgb(0xffffff)),
            surface_shadows: Rc::from([]),
            search_height: px(46.0),
            search_padding_x: px(14.0),
            search_font_size: px(14.5),
            search_fg: rgb(0x202126),
            separator_height: px(1.0),
            separator_bg: Fill::Solid(rgb(0xe7e9ee)),
            group_min_height: px(26.0),
            group_padding_top: px(8.0).into(),
            group_padding_bottom: px(4.0).into(),
            group_padding_left: px(14.0).into(),
            group_padding_right: px(14.0).into(),
            group_font_size: px(11.5).into(),
            group_font_weight: 600,
            group_fg: rgb(0x626c7b),
            empty_min_height: px(88.0).into(),
            empty_px: px(16.0).into(),
            empty_py: px(24.0).into(),
            empty_font_size: px(14.0).into(),
            empty_fg: err,
            footer_px: px(14.0).into(),
            footer_py: px(8.0).into(),
            footer_gap: px(12.0).into(),
            footer_bg: Fill::Solid(rgb(0xf8f9fb)),
            footer_font_size: px(11.5).into(),
            footer_fg: rgb(0x626c7b),
            item_min_height: px(36.0),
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

fn compute_palette_visual(r: &ReadContext<'_>, cfg: &PaletteStyleConfig) -> Result<PaletteVisual> {
    let normal = build_state_selector(false, false, false, false, false, false);
    let resolved = cfg.resolve_parts(
        r,
        &normal,
        &[
            Some("backdrop"),
            Some("surface"),
            Some("search"),
            Some("separator"),
            Some("group"),
            Some("item"),
            Some("empty"),
            Some("footer"),
        ],
    )?;

    let Ok((parts, animations_enabled, _)) = resolved else {
        return Ok(PaletteVisual::error_fallback());
    };

    let backdrop = &parts[0];
    let surface = &parts[1];
    let search = &parts[2];
    let separator = &parts[3];
    let group = &parts[4];
    let item = &parts[5];
    let empty = &parts[6];
    let footer = &parts[7];

    Ok(PaletteVisual {
        backdrop_bg: fill_of(
            &backdrop.background_gradient,
            &backdrop.background,
            Rgba::new(16, 24, 40, 102),
        ),
        surface_width: Length::from(resolved_px(&surface.width, 560.0)),
        surface_min_width: Length::from(resolved_px(&surface.min_width, 320.0)),
        surface_radius: resolved_px(&surface.radius, 12.0).into(),
        surface_border_width: resolved_px(&surface.border_width, 1.0).into(),
        surface_border_style: surface.border_style.unwrap_or(BorderStyle::Solid),
        surface_border_color: resolved_color(&surface.border_color, rgb(0xe7e9ee)),
        surface_bg: fill_of(
            &surface.background_gradient,
            &surface.background,
            rgb(0xffffff),
        ),
        surface_shadows: resolved_shadows(&surface.shadows),
        search_height: resolved_px(&search.height, 46.0),
        search_padding_x: resolved_px(&search.padding_left, 14.0),
        search_font_size: resolved_px(&search.font_size, 14.5),
        search_fg: resolved_color(&search.foreground, rgb(0x202126)),
        separator_height: resolved_px(&separator.height, 1.0),
        separator_bg: fill_of(
            &separator.background_gradient,
            &separator.background,
            rgb(0xe7e9ee),
        ),
        group_min_height: resolved_px(&group.min_height, 26.0),
        group_padding_top: resolved_px(&group.padding_top, 8.0).into(),
        group_padding_bottom: resolved_px(&group.padding_bottom, 4.0).into(),
        group_padding_left: resolved_px(&group.padding_left, 14.0).into(),
        group_padding_right: resolved_px(&group.padding_right, 14.0).into(),
        group_font_size: resolved_px(&group.font_size, 11.5).into(),
        group_font_weight: group.font_weight.unwrap_or(600),
        group_fg: resolved_color(&group.foreground, rgb(0x626c7b)),
        empty_min_height: Length::from(resolved_px(&empty.min_height, 88.0)),
        empty_px: resolved_px(&empty.padding_left, 16.0).into(),
        empty_py: resolved_px(&empty.padding_top, 24.0).into(),
        empty_font_size: resolved_px(&empty.font_size, 14.0).into(),
        empty_fg: resolved_color(&empty.foreground, rgb(0x626c7b)),
        footer_px: resolved_px(&footer.padding_left, 14.0).into(),
        footer_py: resolved_px(&footer.padding_top, 8.0).into(),
        footer_gap: resolved_px(&footer.gap, 12.0).into(),
        footer_bg: fill_of(
            &footer.background_gradient,
            &footer.background,
            rgb(0xf8f9fb),
        ),
        footer_font_size: resolved_px(&footer.font_size, 11.5).into(),
        footer_fg: resolved_color(&footer.foreground, rgb(0x626c7b)),
        item_min_height: resolved_px(&item.min_height, 36.0),
        animations_enabled,
    })
}

#[derive(Clone, Debug, PartialEq)]
struct ItemRowVisual {
    min_height: Pixels,
    padding_x: AbsoluteLength,
    padding_y: AbsoluteLength,
    gap: AbsoluteLength,
    radius: AbsoluteLength,
    bg: Fill,
    fg: Rgba,
    font_size: AbsoluteLength,
    font_weight: u16,
    opacity: f32,
    cursor: Cursor,
    desc_fg: Rgba,
    desc_font_size: AbsoluteLength,
    icon_size: Length,
    icon_fg: Rgba,
    shortcut_px: AbsoluteLength,
    shortcut_py: AbsoluteLength,
    shortcut_radius: AbsoluteLength,
    shortcut_border_width: AbsoluteLength,
    shortcut_border_color: Rgba,
    shortcut_bg: Fill,
    shortcut_font_size: AbsoluteLength,
    shortcut_font_weight: u16,
    shortcut_fg: Rgba,
}

impl ItemRowVisual {
    fn error_fallback() -> Self {
        Self {
            min_height: px(36.0),
            padding_x: px(10.0).into(),
            padding_y: px(7.0).into(),
            gap: px(10.0).into(),
            radius: px(8.0).into(),
            bg: Fill::Solid(Rgba::new(0, 0, 0, 0)),
            fg: rgb(0x202126),
            font_size: px(14.0).into(),
            font_weight: 500,
            opacity: 1.0,
            cursor: Cursor::Pointer,
            desc_fg: rgb(0x626c7b),
            desc_font_size: px(12.0).into(),
            icon_size: Length::from(px(16.0)),
            icon_fg: rgb(0x626c7b),
            shortcut_px: px(6.0).into(),
            shortcut_py: px(2.0).into(),
            shortcut_radius: px(5.0).into(),
            shortcut_border_width: px(1.0).into(),
            shortcut_border_color: rgb(0xd9d9d9),
            shortcut_bg: Fill::Solid(rgb(0xffffff)),
            shortcut_font_size: px(11.5).into(),
            shortcut_font_weight: 500,
            shortcut_fg: rgb(0x626c7b),
        }
    }
}

fn compute_item_visual(
    r: &ReadContext<'_>,
    cfg: &PaletteStyleConfig,
    disabled: bool,
    active: Signal<bool>,
) -> Result<ItemRowVisual> {
    let is_active = !disabled && *r.read(active)?;
    let states = build_state_selector(disabled, is_active, false, false, is_active, false);
    let resolved = cfg.resolve_parts(
        r,
        &states,
        &[
            Some("item"),
            Some("description"),
            Some("icon"),
            Some("shortcut"),
        ],
    )?;

    let Ok((parts, _, _)) = resolved else {
        return Ok(ItemRowVisual::error_fallback());
    };

    let item = &parts[0];
    let desc = &parts[1];
    let icon = &parts[2];
    let shortcut = &parts[3];

    let fg = resolved_color(&item.foreground, rgb(0x202126));
    Ok(ItemRowVisual {
        min_height: resolved_px(&item.min_height, 36.0),
        padding_x: resolved_px(&item.padding_left, 10.0).into(),
        padding_y: resolved_px(&item.padding_top, 7.0).into(),
        gap: resolved_px(&item.gap, 10.0).into(),
        radius: resolved_px(&item.radius, 8.0).into(),
        bg: fill_of(
            &item.background_gradient,
            &item.background,
            Rgba::new(0, 0, 0, 0),
        ),
        fg,
        font_size: resolved_px(&item.font_size, 14.0).into(),
        font_weight: item.font_weight.unwrap_or(500),
        opacity: resolved_opacity(&item.opacity, 1.0),
        cursor: if disabled {
            Cursor::NotAllowed
        } else {
            Cursor::Pointer
        },
        desc_fg: resolved_color(&desc.foreground, rgb(0x626c7b)),
        desc_font_size: resolved_px(&desc.font_size, 12.0).into(),
        icon_size: Length::from(resolved_px(&icon.width, 16.0)),
        icon_fg: resolved_color(&icon.foreground, fg),
        shortcut_px: resolved_px(&shortcut.padding_left, 6.0).into(),
        shortcut_py: resolved_px(&shortcut.padding_top, 2.0).into(),
        shortcut_radius: resolved_px(&shortcut.radius, 5.0).into(),
        shortcut_border_width: resolved_px(&shortcut.border_width, 1.0).into(),
        shortcut_border_color: resolved_color(&shortcut.border_color, rgb(0xd9d9d9)),
        shortcut_bg: fill_of(
            &shortcut.background_gradient,
            &shortcut.background,
            rgb(0xffffff),
        ),
        shortcut_font_size: resolved_px(&shortcut.font_size, 11.5).into(),
        shortcut_font_weight: shortcut.font_weight.unwrap_or(500),
        shortcut_fg: resolved_color(&shortcut.foreground, rgb(0x626c7b)),
    })
}

/// Filterable, grouped command launcher rendered either inside a modal overlay ([`Self::new`])
/// or inline in the view hierarchy ([`Self::inline`]).
pub struct CommandPalette {
    open: Option<Signal<bool>>,
    items: CommandItemsSource,
    query_state: Option<Signal<TextInputState>>,
    placeholder: Property<SharedString>,
    accessible_label: Property<SharedString>,
    empty_label: Property<SharedString>,
    loading: Property<bool>,
    loading_label: Property<SharedString>,
    filtering: bool,
    clear_query_on_open: bool,
    close_on_backdrop: bool,
    close_on_escape: bool,
    close_on_invoke: bool,
    show_footer: bool,
    max_list_height: Pixels,
    focus_handle: Option<FocusHandle>,
    on_invoke: Option<InvokeCallback>,
    on_query_change: Option<QueryChangeCallback>,
    on_open_change: Option<OpenChangeCallback>,
    on_dismiss: Option<DismissCallback>,
    key_bindings: Vec<(Shortcut, CommandPaletteAction)>,
    icons: WidgetIcons,
    variant: Option<String>,
    scopes: Vec<ThemeScope>,
    theme: Option<ThemeRuntime>,
    material: MaterialPreference,
    style: StylePatch,
    dynamic_style: Option<Signal<StylePatch>>,
    transition_duration: Duration,
}

impl CommandPalette {
    /// Creates a modal command palette controlled by `open` and populated by `items`.
    pub fn new(open: Signal<bool>, items: impl IntoCommandItems) -> Self {
        Self::with_open(Some(open), items)
    }

    /// Creates an always-mounted inline command palette without a modal backdrop.
    pub fn inline(items: impl IntoCommandItems) -> Self {
        Self::with_open(None, items)
    }

    fn with_open(open: Option<Signal<bool>>, items: impl IntoCommandItems) -> Self {
        Self {
            open,
            items: items.into_command_items().0,
            query_state: None,
            placeholder: SharedString::from("Search commands...").into(),
            accessible_label: SharedString::from("Command Palette").into(),
            empty_label: SharedString::from("No matching commands").into(),
            loading: false.into(),
            loading_label: SharedString::from("Loading commands...").into(),
            filtering: true,
            clear_query_on_open: true,
            close_on_backdrop: true,
            close_on_escape: true,
            close_on_invoke: true,
            show_footer: true,
            max_list_height: px(340.0),
            focus_handle: None,
            on_invoke: None,
            on_query_change: None,
            on_open_change: None,
            on_dismiss: None,
            key_bindings: default_palette_bindings(),
            icons: WidgetIcons::default(),
            variant: None,
            scopes: Vec::new(),
            theme: None,
            material: MaterialPreference::Follow,
            style: StylePatch::default(),
            dynamic_style: None,
            transition_duration: Duration::from_millis(140),
        }
    }

    /// Sets placeholder text shown in the search input when empty.
    pub fn placeholder(mut self, text: impl Into<Property<SharedString>>) -> Self {
        self.placeholder = text.into();
        self
    }

    /// Sets the accessible label on the palette surface (`Role::Dialog` or region).
    pub fn accessible_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.accessible_label = label.into();
        self
    }

    /// Sets the message shown when no commands match the current query.
    pub fn empty_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.empty_label = label.into();
        self
    }

    /// Controls whether the palette is currently loading commands.
    pub fn loading(mut self, loading: impl Into<Property<bool>>) -> Self {
        self.loading = loading.into();
        self
    }

    /// Sets the message shown while [`Self::loading`] is true.
    pub fn loading_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.loading_label = label.into();
        self
    }

    /// Enables (`true`, default) or disables local substring/relevance filtering.
    ///
    /// Disable local filtering when the application ranks and supplies `items` dynamically.
    pub fn filter(mut self, enabled: bool) -> Self {
        self.filtering = enabled;
        self
    }

    /// Clears the search query whenever the modal palette opens (`true` by default).
    pub fn clear_query_on_open(mut self, clear: bool) -> Self {
        self.clear_query_on_open = clear;
        self
    }

    /// Controls whether clicking the modal backdrop dismisses the palette (`true` by default).
    pub fn close_on_backdrop(mut self, close: bool) -> Self {
        self.close_on_backdrop = close;
        self
    }

    /// Controls whether pressing `Escape` dismisses the modal palette (`true` by default).
    pub fn close_on_escape(mut self, close: bool) -> Self {
        self.close_on_escape = close;
        self
    }

    /// Controls whether activating a command automatically closes the modal palette (`true` by default).
    pub fn close_on_invoke(mut self, close: bool) -> Self {
        self.close_on_invoke = close;
        self
    }

    /// Shows or hides the keyboard shortcut legend footer (`true` by default).
    pub fn show_footer(mut self, show: bool) -> Self {
        self.show_footer = show;
        self
    }

    /// Caps the maximum height of the virtualized results list (`340px` by default).
    pub fn max_list_height(mut self, height: Pixels) -> Self {
        self.max_list_height = height;
        self
    }

    /// Binds an external [`Signal<TextInputState>`] for reading or controlling the search query.
    pub fn query_state(mut self, state: Signal<TextInputState>) -> Self {
        self.query_state = Some(state);
        self
    }

    /// Reuses an application-owned [`FocusHandle`] on the embedded search input.
    pub fn focus_handle(mut self, handle: FocusHandle) -> Self {
        self.focus_handle = Some(handle);
        self
    }

    /// Registers a callback invoked with the chosen [`CommandItem`] on confirmation or click.
    pub fn on_invoke(
        mut self,
        handler: impl Fn(CommandItem, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_invoke = Some(Rc::new(handler));
        self
    }

    /// Registers a callback invoked whenever the search query text changes.
    pub fn on_query_change(
        mut self,
        handler: impl Fn(SharedString, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_query_change = Some(Rc::new(handler));
        self
    }

    /// Registers a callback invoked when the modal open state closes programmatically or by user action.
    pub fn on_open_change(
        mut self,
        handler: impl Fn(bool, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_open_change = Some(Rc::new(handler));
        self
    }

    /// Registers a callback invoked when the palette is dismissed without invoking a command.
    pub fn on_dismiss(
        mut self,
        handler: impl Fn(&mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_dismiss = Some(Rc::new(handler));
        self
    }

    /// Binds a custom keyboard `shortcut` to a [`CommandPaletteAction`] (last matching binding wins).
    pub fn key_binding(
        mut self,
        shortcut: impl Into<Shortcut>,
        action: CommandPaletteAction,
    ) -> Self {
        self.key_bindings.push((shortcut.into(), action));
        self
    }

    /// Overrides icons used by this palette (merges onto ancestor [`crate::provide_icons`]).
    pub fn icons(mut self, icons: WidgetIcons) -> Self {
        self.icons = icons;
        self
    }

    /// Selects a named variant from `"command_palette"` (`"default"`, `"compact"`, `"wide"`).
    pub fn variant(mut self, name: impl Into<String>) -> Self {
        self.variant = Some(name.into());
        self
    }

    /// Applies an instance theme scope (`"light"`, `"dark"`, style set, or overlay).
    pub fn scope(mut self, scope: ThemeScope) -> Self {
        self.scopes.push(scope);
        self
    }

    /// Pins this palette to a specific [`ThemeRuntime`] instead of resolving from context.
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

    /// Sets the entrance/transition duration (`Duration::ZERO` disables motion).
    pub fn transition_duration(mut self, duration: Duration) -> Self {
        self.transition_duration = duration;
        self
    }

    /// Validates this palette's scopes, style overrides, and variant against `"command_palette"`.
    pub fn validate(
        &self,
        context: &ResolveContext<'_>,
        styles: &crate::style::ComponentStyles,
    ) -> std::result::Result<(), StyleError> {
        validate_component_style(
            context,
            styles,
            "command_palette",
            COMMAND_PALETTE_PARTS,
            &self.scopes,
            &self.style,
            self.variant.as_deref(),
        )
    }
}

impl WidgetStyled for CommandPalette {
    type Part = CommandPalettePart;

    fn style_mut(&mut self) -> &mut StylePatch {
        &mut self.style
    }
}

#[derive(Clone)]
struct VersionedItems {
    generation: u64,
    items: Rc<[CommandItem]>,
}

impl PartialEq for VersionedItems {
    fn eq(&self, other: &Self) -> bool {
        self.generation == other.generation
    }
}

#[derive(Clone)]
struct FilteredSnapshot {
    generation: u64,
    filtered: Rc<FilteredPicker>,
    row_keys: Vec<PickerRowKey>,
}

impl PartialEq for FilteredSnapshot {
    fn eq(&self, other: &Self) -> bool {
        self.generation == other.generation && self.filtered == other.filtered
    }
}

#[derive(Clone)]
struct PaletteSurfaceSpec {
    cfg: Rc<PaletteStyleConfig>,
    resolved_icons: Rc<WidgetIcons>,
    items_source: CommandItemsSource,
    input_state: Signal<TextInputState>,
    search_focus: FocusHandle,
    placeholder: Property<SharedString>,
    accessible_label: Property<SharedString>,
    empty_label: Property<SharedString>,
    loading_prop: Property<bool>,
    loading_label: Property<SharedString>,
    filtering: bool,
    show_footer: bool,
    max_list_height: Pixels,
    close_on_escape: bool,
    close_on_invoke: bool,
    open: Option<Signal<bool>>,
    on_invoke: Option<InvokeCallback>,
    on_query_change: Option<QueryChangeCallback>,
    on_open_change: Option<OpenChangeCallback>,
    on_dismiss: Option<DismissCallback>,
    key_bindings: Rc<[(Shortcut, CommandPaletteAction)]>,
}

fn build_palette_surface(
    spec: &PaletteSurfaceSpec,
    clear_on_mount: bool,
    cx: &mut Context<'_>,
) -> solor::Div {
    let items_source = spec.items_source.clone();
    let item_generation = Rc::new(Cell::new(0u64));
    let items_snapshot: Signal<VersionedItems> = cx
        .derived(move |r| {
            let generation = item_generation.get().wrapping_add(1);
            item_generation.set(generation);
            Ok(VersionedItems {
                generation,
                items: items_source.read_rc(r)?,
            })
        })
        .expect("command palette items snapshot");

    let input_state = spec.input_state;
    let active_id: Signal<Option<SharedString>> = cx.signal(None);
    if clear_on_mount {
        let should_clear = cx
            .read(input_state)
            .map(|s| !s.text().is_empty())
            .unwrap_or(false);
        if should_clear {
            let _ = cx.update_in_place(input_state, |s| {
                s.select_all();
                s.commit("");
            });
        }
        let _ = cx.set(active_id, None);
    }

    let palette_visual = cx
        .derived({
            let cfg = Rc::clone(&spec.cfg);
            move |r| compute_palette_visual(r, &cfg)
        })
        .expect("command palette visual");

    let query_sig = cx
        .derived(move |r| Ok(SharedString::from(r.read(input_state)?.text())))
        .expect("command palette query");

    let filtering = spec.filtering;
    let loading_prop = spec.loading_prop.clone();
    let filtered_snapshot = cx
        .derived(move |r| {
            let VersionedItems {
                generation,
                ref items,
            } = *r.read(items_snapshot)?;
            let query = r.read(query_sig)?;
            let loading = r.read_prop(&loading_prop)?;
            let filtered = filter_command_items(items, query.as_str(), filtering, loading);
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
            Ok(FilteredSnapshot {
                generation,
                filtered: Rc::new(filtered),
                row_keys,
            })
        })
        .expect("command palette filtered snapshot");

    let effective_active = cx
        .derived(move |r| {
            let snap = r.read(filtered_snapshot)?;
            let VersionedItems { ref items, .. } = *r.read(items_snapshot)?;
            let desired = r.read(active_id)?;
            Ok(resolve_effective_active(
                desired.as_ref(),
                &snap.filtered,
                items,
            ))
        })
        .expect("command palette effective active");

    let row_keys = cx
        .derived(move |r| Ok(r.read(filtered_snapshot)?.row_keys.clone()))
        .expect("command palette row keys");

    let show_loading = spec.loading_prop.clone();
    let has_rows = cx
        .derived(move |r| {
            let loading = r.read_prop(&show_loading)?;
            let empty = r.read(filtered_snapshot)?.filtered.rows.is_empty();
            Ok(!loading && !empty)
        })
        .expect("command palette has rows");

    let max_list_height = spec.max_list_height;
    let list_height = cx
        .derived(move |r| {
            let snap = r.read(filtered_snapshot)?;
            if snap.filtered.rows.is_empty() {
                return Ok(px(1.0));
            }
            let VersionedItems { ref items, .. } = *r.read(items_snapshot)?;
            let pv = r.read(palette_visual)?;
            let item_h = pv.item_min_height.get();
            let group_h = pv.group_min_height.get();
            let mut total = LIST_VERTICAL_PADDING_PX;
            for row in &snap.filtered.rows {
                match row {
                    PickerRow::Group(_) => total += group_h,
                    PickerRow::Item(idx) => {
                        total += item_h;
                        if items.get(*idx).is_some_and(|it| it.description.is_some()) {
                            total += DESCRIPTION_EXTRA_HEIGHT_PX;
                        }
                    }
                }
            }
            Ok(px(total.min(max_list_height.get()).max(1.0)))
        })
        .expect("command palette list height");

    let list_scroll = ListScrollHandle::new();

    let close_modal = {
        let open = spec.open;
        let on_open_change = spec.on_open_change.clone();
        Rc::new(move |cx: &mut Context<'_>| -> Result<()> {
            if let Some(open_sig) = open
                && *cx.read(open_sig)?
            {
                cx.set(open_sig, false)?;
                if let Some(cb) = &on_open_change {
                    cb(false, cx)?;
                }
            }
            Ok(())
        })
    };

    let dismiss_palette = {
        let close_modal = Rc::clone(&close_modal);
        let on_dismiss = spec.on_dismiss.clone();
        Rc::new(move |cx: &mut Context<'_>| -> Result<()> {
            close_modal(cx)?;
            if let Some(cb) = &on_dismiss {
                cb(cx)?;
            }
            Ok(())
        })
    };

    let invoke_index = {
        let loading_prop = spec.loading_prop.clone();
        let on_invoke = spec.on_invoke.clone();
        let close_on_invoke = spec.close_on_invoke;
        let close_modal = Rc::clone(&close_modal);
        let is_modal = spec.open.is_some();
        let search_focus = spec.search_focus;
        Rc::new(move |index: usize, cx: &mut Context<'_>| -> Result<()> {
            if loading_prop.read_in(cx)? {
                return Ok(());
            }
            let item = {
                let VersionedItems { ref items, .. } = *cx.read(items_snapshot)?;
                items.get(index).cloned()
            };
            let Some(item) = item else {
                return Ok(());
            };
            if item.disabled {
                return Ok(());
            }
            if let Some(cb) = &on_invoke {
                cb(item, cx)?;
            }
            if is_modal && close_on_invoke {
                close_modal(cx)?;
            } else {
                let _ = cx.focus(search_focus);
            }
            Ok(())
        })
    };

    let initial_pv = cx.read(palette_visual).expect("palette visual").clone();
    let transparent = Rgba::new(0, 0, 0, 0);
    let is_modal = spec.open.is_some();
    let on_query_change = spec.on_query_change.clone();
    let search_input = TextInput::new(input_state)
        .full_width(true)
        .search_icon()
        .clearable(true)
        .auto_focus(is_modal)
        .focus_handle(spec.search_focus)
        .placeholder(spec.placeholder.clone())
        .accessible_label(spec.placeholder.clone())
        .icons((*spec.resolved_icons).clone())
        .theme(spec.cfg.runtime)
        .bg(transparent)
        .border(px(0.0))
        .border_color(transparent)
        .clear_shadow()
        .h(initial_pv.search_height)
        .px(initial_pv.search_padding_x)
        .text_size(initial_pv.search_font_size)
        .text_color(initial_pv.search_fg)
        .hover(move |s| s.bg(transparent).border_color(transparent))
        .focus_visible(move |s| s.border_color(transparent).focus_ring_color(transparent))
        .on_change({
            let list_scroll = list_scroll.clone();
            move |value, cx| {
                cx.set(active_id, None)?;
                list_scroll.scroll_to(0, ScrollAlignment::Top);
                if let Some(cb) = &on_query_change {
                    cb(SharedString::from(value.to_owned()), cx)?;
                }
                Ok(())
            }
        });

    let cfg = Rc::clone(&spec.cfg);
    let invoke_for_row = Rc::clone(&invoke_index);
    let list_view = variable_list(row_keys, px(DEFAULT_ROW_ESTIMATE_PX), move |key| {
        let cfg = Rc::clone(&cfg);
        let invoke_for_row = Rc::clone(&invoke_for_row);
        component(move |cx| match &key {
            PickerRowKey::Group { name, .. } => div()
                .w_full()
                .min_h(Property::from_signal(palette_visual, |v| {
                    Length::from(v.group_min_height)
                }))
                .pt(Property::from_signal(palette_visual, |v| {
                    v.group_padding_top
                }))
                .pb(Property::from_signal(palette_visual, |v| {
                    v.group_padding_bottom
                }))
                .pl(Property::from_signal(palette_visual, |v| {
                    v.group_padding_left
                }))
                .pr(Property::from_signal(palette_visual, |v| {
                    v.group_padding_right
                }))
                .flex()
                .flex_row()
                .items_center()
                .role(Role::Heading)
                .label(name.clone())
                .child(
                    text(name.clone())
                        .text_size(Property::from_signal(palette_visual, |v| v.group_font_size))
                        .font_weight(Property::from_signal(palette_visual, |v| {
                            v.group_font_weight
                        }))
                        .text_color(Property::from_signal(palette_visual, |v| v.group_fg))
                        .truncate(),
                ),
            PickerRowKey::Item { index, .. } => {
                let index = *index;
                let item_opt = {
                    let VersionedItems { ref items, .. } =
                        *cx.read(items_snapshot).expect("items snapshot");
                    items.get(index).cloned()
                };
                let Some(item) = item_opt else {
                    return div().h(px(1.0));
                };

                let item_id = item.id.clone();
                let item_disabled = item.disabled;
                let is_active = cx
                    .derived(move |r| Ok(*r.read(effective_active)? == Some(index)))
                    .expect("command item active signal");
                let row_visual = cx
                    .derived({
                        let cfg = Rc::clone(&cfg);
                        move |r| compute_item_visual(r, &cfg, item_disabled, is_active)
                    })
                    .expect("command item visual");

                let icon_fg = cx
                    .derived(move |r| Ok(r.read(row_visual)?.icon_fg))
                    .expect("command icon fg");

                let mut row = div()
                    .w_full()
                    .min_h(Property::from_signal(row_visual, |v| {
                        Length::from(v.min_height)
                    }))
                    .px(Property::from_signal(row_visual, |v| v.padding_x))
                    .py(Property::from_signal(row_visual, |v| v.padding_y))
                    .gap(Property::from_signal(row_visual, |v| v.gap))
                    .rounded(Property::from_signal(row_visual, |v| v.radius))
                    .bg(Property::from_signal(row_visual, |v| {
                        Background::Fixed(v.bg.clone())
                    }))
                    .opacity(Property::from_signal(row_visual, |v| v.opacity))
                    .cursor(Property::from_signal(row_visual, |v| v.cursor))
                    .flex()
                    .flex_row()
                    .items_center()
                    .role(Role::ListBoxOption)
                    .label(item.label.clone())
                    .selected(Property::from_signal(is_active, |&a| a))
                    .disabled(item_disabled);

                if let Some(icon) = &item.icon {
                    let icon_el = icon.render(
                        &IconContext {
                            size: Property::from_signal(row_visual, |v| v.icon_size),
                            color: icon_fg,
                        },
                        cx,
                    );
                    row = row.child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .flex_shrink(0.0)
                            .child(icon_el),
                    );
                }

                let mut text_col = div()
                    .flex_1()
                    .min_w(px(0.0))
                    .flex()
                    .flex_col()
                    .items_stretch()
                    .gap(px(2.0))
                    .child(
                        text(item.label.clone())
                            .text_size(Property::from_signal(row_visual, |v| v.font_size))
                            .font_weight(Property::from_signal(row_visual, |v| v.font_weight))
                            .text_color(Property::from_signal(row_visual, |v| v.fg))
                            .truncate(),
                    );
                if let Some(desc) = &item.description {
                    text_col = text_col.child(
                        text(desc.clone())
                            .text_size(Property::from_signal(row_visual, |v| v.desc_font_size))
                            .text_color(Property::from_signal(row_visual, |v| v.desc_fg))
                            .truncate(),
                    );
                }
                row = row.child(text_col);

                if let Some(shortcut) = &item.shortcut {
                    row = row.child(
                        div()
                            .flex_shrink(0.0)
                            .px(Property::from_signal(row_visual, |v| v.shortcut_px))
                            .py(Property::from_signal(row_visual, |v| v.shortcut_py))
                            .rounded(Property::from_signal(row_visual, |v| v.shortcut_radius))
                            .border(Property::from_signal(row_visual, |v| {
                                v.shortcut_border_width
                            }))
                            .border_solid()
                            .border_color(Property::from_signal(row_visual, |v| {
                                v.shortcut_border_color
                            }))
                            .bg(Property::from_signal(row_visual, |v| {
                                Background::Fixed(v.shortcut_bg.clone())
                            }))
                            .child(
                                text(shortcut.to_property())
                                    .text_size(Property::from_signal(row_visual, |v| {
                                        v.shortcut_font_size
                                    }))
                                    .font_weight(Property::from_signal(row_visual, |v| {
                                        v.shortcut_font_weight
                                    }))
                                    .text_color(Property::from_signal(row_visual, |v| {
                                        v.shortcut_fg
                                    })),
                            ),
                    );
                }

                if !item_disabled {
                    let invoke_click = Rc::clone(&invoke_for_row);
                    let invoke_sem = Rc::clone(&invoke_for_row);
                    row = row
                        .on_hover(move |entered, cx| {
                            if entered {
                                cx.set(active_id, Some(item_id.clone()))?;
                            }
                            Ok(())
                        })
                        .on_click(move |cx| invoke_click(index, cx))
                        .on_semantic_action(move |action, cx| {
                            if action.kind() == SemanticActionKind::Click {
                                invoke_sem(index, cx)?;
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
    .label("Commands");

    let list_section = div()
        .relative()
        .w_full()
        .px(px(6.0))
        .py(px(4.0))
        .display(Property::from_signal(has_rows, |&show| {
            if show { Display::Flex } else { Display::None }
        }))
        .flex_col()
        .items_stretch()
        .child(list_view)
        .child(
            ThemedScrollbar::for_list(&list_scroll)
                .variant("thin")
                .theme(spec.cfg.runtime)
                .overlay_vertical(px(4.0), px(4.0), px(2.0)),
        );

    let status_text = {
        let loading_prop = spec.loading_prop.clone();
        let loading_label = spec.loading_label.clone();
        let empty_label = spec.empty_label.clone();
        cx.derived(move |r| {
            Ok(if r.read_prop(&loading_prop)? {
                r.read_prop(&loading_label)?
            } else {
                r.read_prop(&empty_label)?
            })
        })
        .expect("command palette empty/loading status")
    };

    let empty_section = div()
        .w_full()
        .min_h(Property::from_signal(palette_visual, |v| {
            v.empty_min_height
        }))
        .px(Property::from_signal(palette_visual, |v| v.empty_px))
        .py(Property::from_signal(palette_visual, |v| v.empty_py))
        .display(Property::from_signal(has_rows, |&show| {
            if show { Display::None } else { Display::Flex }
        }))
        .flex_row()
        .items_center()
        .justify_center()
        .child(
            text(Property::from_signal(status_text, |s| s.clone()))
                .text_size(Property::from_signal(palette_visual, |v| v.empty_font_size))
                .text_color(Property::from_signal(palette_visual, |v| v.empty_fg)),
        );

    let mut surface = div()
        .w(Property::from_signal(palette_visual, |v| v.surface_width))
        .min_w(Property::from_signal(palette_visual, |v| {
            v.surface_min_width
        }))
        .max_w(percent(100.0))
        .rounded(Property::from_signal(palette_visual, |v| v.surface_radius))
        .border(Property::from_signal(palette_visual, |v| {
            v.surface_border_width
        }))
        .border_style(Property::from_signal(palette_visual, |v| {
            v.surface_border_style
        }))
        .border_color(Property::from_signal(palette_visual, |v| {
            v.surface_border_color
        }))
        .bg(Property::from_signal(palette_visual, |v| {
            Background::Fixed(v.surface_bg.clone())
        }))
        .shadow(Property::from_signal(palette_visual, |v| {
            v.surface_shadows.clone()
        }))
        .overflow_hidden()
        .flex()
        .flex_col()
        .items_stretch()
        .key_context(key_context::COMMAND_PALETTE)
        .label(spec.accessible_label.clone())
        .on_pointer_down(|_, _| Ok(()))
        .child(search_input)
        .child(
            div()
                .w_full()
                .h(Property::from_signal(palette_visual, |v| {
                    AbsoluteLength::from(v.separator_height)
                }))
                .bg(Property::from_signal(palette_visual, |v| {
                    Background::Fixed(v.separator_bg.clone())
                })),
        )
        .child(list_section)
        .child(empty_section);

    if is_modal {
        surface = surface.role(Role::Dialog);
    }

    if spec.show_footer {
        surface = surface
            .child(
                div()
                    .w_full()
                    .h(Property::from_signal(palette_visual, |v| {
                        AbsoluteLength::from(v.separator_height)
                    }))
                    .bg(Property::from_signal(palette_visual, |v| {
                        Background::Fixed(v.separator_bg.clone())
                    })),
            )
            .child(
                div()
                    .w_full()
                    .px(Property::from_signal(palette_visual, |v| v.footer_px))
                    .py(Property::from_signal(palette_visual, |v| v.footer_py))
                    .gap(Property::from_signal(palette_visual, |v| v.footer_gap))
                    .bg(Property::from_signal(palette_visual, |v| {
                        Background::Fixed(v.footer_bg.clone())
                    }))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        text("Up/Down Navigate   Enter Run")
                            .text_size(Property::from_signal(palette_visual, |v| {
                                v.footer_font_size
                            }))
                            .text_color(Property::from_signal(palette_visual, |v| v.footer_fg)),
                    )
                    .child(
                        text(if is_modal {
                            "Esc Close"
                        } else {
                            "Type to filter"
                        })
                        .text_size(Property::from_signal(palette_visual, |v| {
                            v.footer_font_size
                        }))
                        .text_color(Property::from_signal(palette_visual, |v| v.footer_fg)),
                    ),
            );
    }

    let key_bindings = Rc::clone(&spec.key_bindings);
    let close_on_escape = spec.close_on_escape;
    let loading_prop_key = spec.loading_prop.clone();
    let items_source_key = spec.items_source.clone();
    surface.on_key_down(move |event, cx| {
        if cx.read(input_state)?.preedit().is_some() {
            return Ok(());
        }
        let Some((_, action)) = key_bindings.iter().rev().find(|(s, _)| s.matches(event)) else {
            return Ok(());
        };

        let items_now = items_source_key.read_in(cx)?;
        let loading_now = loading_prop_key.read_in(cx)?;
        let filtered_now = {
            let query_now = cx.read(input_state)?.text().to_owned();
            filter_command_items(&items_now, &query_now, filtering, loading_now)
        };
        let desired_now = cx.read(active_id)?.clone();
        let cur = resolve_effective_active(desired_now.as_ref(), &filtered_now, &items_now);

        let move_highlight = |target: Option<(usize, usize)>, cx: &mut Context<'_>| -> Result<()> {
            let Some((item_idx, row_idx)) = target else {
                return Ok(());
            };
            let next_id = items_now.get(item_idx).map(|it| it.id.clone());
            cx.set(active_id, next_id)?;
            list_scroll.scroll_to(row_idx, ScrollAlignment::Nearest);
            Ok(())
        };

        match action {
            CommandPaletteAction::Previous => {
                let target = step_picker_enabled(&filtered_now.enabled, cur, -1);
                move_highlight(target, cx)?;
                cx.prevent_default();
            }
            CommandPaletteAction::Next => {
                let target = step_picker_enabled(&filtered_now.enabled, cur, 1);
                move_highlight(target, cx)?;
                cx.prevent_default();
            }
            CommandPaletteAction::First => {
                let target = filtered_now.enabled.first().copied();
                move_highlight(target, cx)?;
                cx.prevent_default();
            }
            CommandPaletteAction::Last => {
                let target = filtered_now.enabled.last().copied();
                move_highlight(target, cx)?;
                cx.prevent_default();
            }
            CommandPaletteAction::Confirm => {
                if !loading_now && let Some(idx) = cur {
                    invoke_index(idx, cx)?;
                }
                cx.prevent_default();
            }
            CommandPaletteAction::Dismiss => {
                if !is_modal || close_on_escape || event.key != Key::Named(NamedKey::Escape) {
                    dismiss_palette(cx)?;
                }
                cx.prevent_default();
            }
        }
        Ok(())
    })
}

impl Render for CommandPalette {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_runtime(cx, self.theme);
        let ancestor_scopes = resolve_scope_stack(cx).unwrap_or_else(|| Rc::from([]));
        let resolved_icons = Rc::new(resolve_icons(cx, &self.icons));
        let cfg = Rc::new(PaletteStyleConfig {
            runtime,
            ancestor_scopes,
            instance_scopes: self.scopes,
            variant: self.variant,
            instance_patch: self.style,
            validation_cache: PatchValidationCache::default(),
            dynamic_patch: self.dynamic_style,
            material_pref: self.material,
            transition_duration: self.transition_duration,
        });

        let input_state = self
            .query_state
            .unwrap_or_else(|| cx.signal(TextInputState::new("")));
        let search_focus = self.focus_handle.unwrap_or_default();

        let spec = Rc::new(PaletteSurfaceSpec {
            cfg: Rc::clone(&cfg),
            resolved_icons,
            items_source: self.items,
            input_state,
            search_focus,
            placeholder: self.placeholder,
            accessible_label: self.accessible_label,
            empty_label: self.empty_label,
            loading_prop: self.loading,
            loading_label: self.loading_label,
            filtering: self.filtering,
            show_footer: self.show_footer,
            max_list_height: self.max_list_height,
            close_on_escape: self.close_on_escape,
            close_on_invoke: self.close_on_invoke,
            open: self.open,
            on_invoke: self.on_invoke,
            on_query_change: self.on_query_change,
            on_open_change: self.on_open_change,
            on_dismiss: self.on_dismiss,
            key_bindings: Rc::from(self.key_bindings),
        });

        let Some(open_sig) = self.open else {
            return component(move |cx| build_palette_surface(&spec, false, cx)).into_element();
        };

        let clear_query_on_open = self.clear_query_on_open;
        let close_on_backdrop = self.close_on_backdrop;
        let close_on_escape = self.close_on_escape;
        let transition_duration = self.transition_duration;
        let on_open_change = spec.on_open_change.clone();
        let on_dismiss = spec.on_dismiss.clone();

        let dismiss_overlay = Rc::new(move |cx: &mut Context<'_>| -> Result<()> {
            if *cx.read(open_sig)? {
                cx.set(open_sig, false)?;
                if let Some(cb) = &on_dismiss {
                    cb(cx)?;
                }
                if let Some(cb) = &on_open_change {
                    cb(false, cx)?;
                }
            }
            Ok(())
        });

        let overlay = Overlay::new(Property::from_signal(open_sig, |&open| open), {
            let spec = Rc::clone(&spec);
            let cfg = Rc::clone(&cfg);
            let dismiss_overlay = Rc::clone(&dismiss_overlay);
            move || {
                let spec = Rc::clone(&spec);
                let cfg = Rc::clone(&cfg);
                let dismiss_overlay = Rc::clone(&dismiss_overlay);
                component(move |cx| {
                    let pv_sig = cx
                        .derived({
                            let cfg = Rc::clone(&cfg);
                            move |r| compute_palette_visual(r, &cfg)
                        })
                        .expect("palette overlay visual");
                    let initial = cx.read(pv_sig).expect("palette overlay visual");
                    let timing = if initial.animations_enabled {
                        transition_duration
                    } else {
                        Duration::ZERO
                    };
                    let entrance = EntranceMotion::new(cx, initial.animations_enabled, timing);
                    let progress = entrance.progress();
                    let backdrop_fill = cx
                        .derived(move |r| {
                            let p = *r.read(progress)?;
                            let fill = &r.read(pv_sig)?.backdrop_bg;
                            Ok(match fill {
                                Fill::Solid(c) => {
                                    let alpha =
                                        ((c.alpha as f32) * p).round().clamp(0.0, 255.0) as u8;
                                    Fill::Solid(Rgba::new(c.red, c.green, c.blue, alpha))
                                }
                                other => other.clone(),
                            })
                        })
                        .expect("command palette backdrop fill");

                    let surface = build_palette_surface(&spec, clear_query_on_open, cx)
                        .opacity(Property::from_signal(progress, |&p| p))
                        .transform(Property::from_signal(progress, |&p| {
                            if p >= 1.0 - 1e-4 {
                                Rc::from([])
                            } else {
                                Rc::from([Transform::Translate(
                                    px(0.0).into(),
                                    px(-8.0 * (1.0 - p)).into(),
                                )])
                            }
                        }))
                        .on_frame_when(entrance.active(), {
                            let entrance = entrance.clone();
                            move |now, cx| entrance.step(now, cx)
                        });

                    div()
                        .w_full()
                        .h_full()
                        .pt(px(88.0))
                        .px(px(24.0))
                        .pb(px(24.0))
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_start()
                        .bg(Property::from_signal(backdrop_fill, |fill| {
                            Background::Fixed(fill.clone())
                        }))
                        .on_pointer_down({
                            let dismiss_overlay = Rc::clone(&dismiss_overlay);
                            move |event, cx| {
                                if close_on_backdrop && event.is_primary_action() {
                                    dismiss_overlay(cx)?;
                                }
                                Ok(())
                            }
                        })
                        .child(surface)
                })
            }
        })
        .position(OverlayPosition::Viewport)
        .modal(true)
        .restore_focus(true)
        .dismiss_on_escape(close_on_escape)
        .dismiss_on_outside_pointer(false)
        .on_dismiss(move |cx| dismiss_overlay(cx));

        div().display(Display::None).overlay(overlay).into_element()
    }
}
