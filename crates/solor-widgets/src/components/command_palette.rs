//! Searchable command launcher (`CommandPalette`) supporting modal overlay and inline modes.
use std::{cell::Cell, rc::Rc, time::Duration};

use anyhow::Result;
use solor::{
    AbsoluteLength, AnyElement, Context, Div, Fill, FocusHandle, IntoElement, Length,
    ListScrollHandle, Overlay, OverlayPosition, ParentElement, Pixels, ReadContext, Render, Rgba,
    ScrollAlignment, SharedString, Signal, StyleRefinement, Styled, component, div,
    keyboard::{Key, NamedKey, Shortcut},
    percent, px,
    semantics::{Role, SemanticActionKind},
    style::{Background, BorderStyle, Display, Property, Transform},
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
    shared::{EntranceMotion, ShortcutHint, key_context},
};
use crate::{
    appearance::{
        CommandItemState, CommandItemStyle, CommandPaletteSpec, CommandPaletteStyle,
        FocusRingStyle, UnstyledTheme, WidgetTheme, WidgetThemeRuntime, resolve_widget_theme,
    },
    icon::{IconContext, IconSource, WidgetIcons, resolve_icons},
    style::FieldChrome,
};

type InvokeCallback = Rc<dyn Fn(CommandItem, &mut Context<'_>) -> Result<()>>;
type QueryChangeCallback = Rc<dyn Fn(SharedString, &mut Context<'_>) -> Result<()>>;
type OpenChangeCallback = Rc<dyn Fn(bool, &mut Context<'_>) -> Result<()>>;
type DismissCallback = Rc<dyn Fn(&mut Context<'_>) -> Result<()>>;
type CommandPaletteStyleHook = Rc<dyn Fn(&mut CommandPaletteStyle, &ReadContext<'_>) -> Result<()>>;
type CommandItemStyleHook =
    Rc<dyn Fn(&mut CommandItemStyle, CommandItemState, &ReadContext<'_>) -> Result<()>>;
type CommandPaletteDecorator = Rc<dyn Fn(Div, &mut Context<'_>) -> Result<AnyElement>>;

const DEFAULT_ROW_ESTIMATE_PX: f32 = 40.0;
const DESCRIPTION_EXTRA_HEIGHT_PX: f32 = 16.0;
const LIST_VERTICAL_PADDING_PX: f32 = 8.0;

/// One searchable command entry displayed inside a [`CommandPalette`].
#[derive(Clone, Debug)]
pub struct CommandItem {
    /// Unique identifier returned to [`CommandPalette::on_invoke`].
    pub id: SharedString,
    /// Primary display label shown in the palette row.
    pub label: Property<SharedString>,
    /// Optional secondary description line shown below [`Self::label`].
    pub description: Option<Property<SharedString>>,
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
    pub fn new(id: impl Into<SharedString>, label: impl Into<Property<SharedString>>) -> Self {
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
    pub fn description(mut self, description: impl Into<Property<SharedString>>) -> Self {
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
    mut read_prop: impl FnMut(&Property<SharedString>) -> Result<SharedString>,
) -> Result<FilteredPicker> {
    let mut resolved = Vec::with_capacity(items.len());
    for item in items {
        let label = read_prop(&item.label)?;
        let description = match &item.description {
            Some(desc) => Some(read_prop(desc)?),
            None => None,
        };
        resolved.push((label, description));
    }
    Ok(filter_and_group(
        items
            .iter()
            .zip(&resolved)
            .map(|(item, (label, description))| PickerCandidate {
                label: label.as_str(),
                description: description.as_deref(),
                keywords: item.keywords.as_str(),
                group: item.group.as_ref(),
                disabled: item.disabled,
            }),
        query,
        filtering,
        loading,
    ))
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

#[derive(Clone)]
struct PaletteStyleResolver {
    runtime: Option<WidgetThemeRuntime>,
    explicit_theme: Option<WidgetThemeRuntime>,
    variant: Option<String>,
    transition_duration: Duration,
    style_hook: Option<CommandPaletteStyleHook>,
    item_style_hook: Option<CommandItemStyleHook>,
}

#[derive(Clone, Debug, PartialEq)]
struct PaletteVisual {
    style: CommandPaletteStyle,
    animations_enabled: bool,
}

impl PaletteStyleResolver {
    fn spec(&self) -> CommandPaletteSpec<'_> {
        CommandPaletteSpec {
            variant: self.variant.as_deref(),
        }
    }

    fn resolve_palette(&self, r: &ReadContext<'_>) -> Result<PaletteVisual> {
        let spec = self.spec();
        let (mut style, animations_enabled) = match self.runtime {
            Some(rt) => {
                let theme_state = r.read(rt.state_signal())?;
                (
                    theme_state.theme.command_palette_style(spec),
                    !theme_state.reduced_motion && !self.transition_duration.is_zero(),
                )
            }
            None => (
                UnstyledTheme.command_palette_style(spec),
                !self.transition_duration.is_zero(),
            ),
        };
        if let Some(hook) = &self.style_hook {
            hook(&mut style, r)?;
        }
        Ok(PaletteVisual {
            style,
            animations_enabled,
        })
    }

    fn resolve_item(
        &self,
        r: &ReadContext<'_>,
        disabled: bool,
        active: Signal<bool>,
    ) -> Result<CommandItemStyle> {
        let state = CommandItemState {
            active: !disabled && *r.read(active)?,
            disabled,
        };
        let spec = self.spec();
        let mut style = match self.runtime {
            Some(rt) => r
                .read(rt.state_signal())?
                .theme
                .command_item_style(spec, state),
            None => UnstyledTheme.command_item_style(spec, state),
        };
        if let Some(hook) = &self.item_style_hook {
            hook(&mut style, state, r)?;
        }
        Ok(style)
    }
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
    theme: Option<WidgetThemeRuntime>,
    user_style: StyleRefinement,
    style_hook: Option<CommandPaletteStyleHook>,
    item_style_hook: Option<CommandItemStyleHook>,
    decorator: Option<CommandPaletteDecorator>,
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
            theme: None,
            user_style: StyleRefinement::default(),
            style_hook: None,
            item_style_hook: None,
            decorator: None,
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

    /// Selects a named variant (`"default"`, `"compact"`, `"wide"`).
    pub fn variant(mut self, name: impl Into<String>) -> Self {
        self.variant = Some(name.into());
        self
    }

    /// Pins this palette to a specific [`WidgetThemeRuntime`] instead of inheriting from context.
    pub fn theme(mut self, theme: WidgetThemeRuntime) -> Self {
        self.theme = Some(theme);
        self
    }

    /// Customizes the resolved [`CommandPaletteStyle`] dialog surface and chrome.
    pub fn style_with(mut self, f: impl Fn(&mut CommandPaletteStyle) + 'static) -> Self {
        self.style_hook = Some(Rc::new(move |style, _| {
            f(style);
            Ok(())
        }));
        self
    }

    /// Customizes the resolved [`CommandPaletteStyle`] with reactive [`ReadContext`] access.
    pub fn style_with_cx(
        mut self,
        f: impl Fn(&mut CommandPaletteStyle, &ReadContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.style_hook = Some(Rc::new(f));
        self
    }

    /// Customizes each resolved [`CommandItemStyle`] command row.
    pub fn item_style_with(
        mut self,
        f: impl Fn(&mut CommandItemStyle, CommandItemState) + 'static,
    ) -> Self {
        self.item_style_hook = Some(Rc::new(move |style, state, _| {
            f(style, state);
            Ok(())
        }));
        self
    }

    /// Customizes each resolved [`CommandItemStyle`] command row with reactive [`ReadContext`] access.
    pub fn item_style_with_cx(
        mut self,
        f: impl Fn(&mut CommandItemStyle, CommandItemState, &ReadContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.item_style_hook = Some(Rc::new(f));
        self
    }

    /// Wraps or replaces the built palette surface [`Div`] before mounting it.
    pub fn decorate(
        mut self,
        f: impl Fn(Div, &mut Context<'_>) -> Result<AnyElement> + 'static,
    ) -> Self {
        self.decorator = Some(Rc::new(f));
        self
    }

    /// Sets the entrance/transition duration (`Duration::ZERO` disables motion).
    pub fn transition_duration(mut self, duration: Duration) -> Self {
        self.transition_duration = duration;
        self
    }
}

impl Styled for CommandPalette {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.user_style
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
    resolver: Rc<PaletteStyleResolver>,
    user_style: StyleRefinement,
    decorator: Option<CommandPaletteDecorator>,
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
            let resolver = Rc::clone(&spec.resolver);
            move |r| resolver.resolve_palette(r)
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
            let filtered = filter_command_items(items, query.as_str(), filtering, loading, |p| {
                Ok(r.read_prop(p)?)
            })?;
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
            let item_h = pv.style.item_min_height.get();
            let group_h = pv.style.group_min_height.get();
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

    let transparent = Rgba::new(0, 0, 0, 0);
    let is_modal = spec.open.is_some();
    let on_query_change = spec.on_query_change.clone();
    let mut search_input = TextInput::new(input_state)
        .full_width(true)
        .search_icon()
        .clearable(true)
        .auto_focus(is_modal)
        .focus_handle(spec.search_focus)
        .placeholder(spec.placeholder.clone())
        .accessible_label(spec.placeholder.clone())
        .icons((*spec.resolved_icons).clone())
        .style_with_cx(move |s, _, r| {
            let pv = &r.read(palette_visual)?.style;
            s.bg = Fill::Solid(transparent);
            s.border_width = px(0.0);
            s.border_fill = Fill::Solid(transparent);
            s.shadows = Rc::from([]);
            s.focus_ring = FocusRingStyle::NONE;
            s.chrome = FieldChrome::Outlined;
            s.indicator_height = px(0.0);
            s.indicator_color = transparent;
            s.height = Length::from(pv.search_height);
            s.padding.left = pv.search_padding_x;
            s.padding.right = pv.search_padding_x;
            s.font_size = pv.search_font_size;
            s.text_color = pv.search_fg;
            Ok(())
        })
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
    if let Some(rt) = spec.resolver.explicit_theme {
        search_input = search_input.theme(rt);
    }

    let resolver = Rc::clone(&spec.resolver);
    let invoke_for_row = Rc::clone(&invoke_index);
    let list_view = variable_list(row_keys, px(DEFAULT_ROW_ESTIMATE_PX), move |key| {
        let resolver = Rc::clone(&resolver);
        let invoke_for_row = Rc::clone(&invoke_for_row);
        component(move |cx| match &key {
            PickerRowKey::Group { name, .. } => div()
                .w_full()
                .min_h(Property::from_signal(palette_visual, |v| {
                    Length::from(v.style.group_min_height)
                }))
                .pt(Property::from_signal(palette_visual, |v| {
                    AbsoluteLength::from(v.style.group_padding.top)
                }))
                .pb(Property::from_signal(palette_visual, |v| {
                    AbsoluteLength::from(v.style.group_padding.bottom)
                }))
                .pl(Property::from_signal(palette_visual, |v| {
                    AbsoluteLength::from(v.style.group_padding.left)
                }))
                .pr(Property::from_signal(palette_visual, |v| {
                    AbsoluteLength::from(v.style.group_padding.right)
                }))
                .flex()
                .flex_row()
                .items_center()
                .role(Role::Heading)
                .label(name.clone())
                .child(
                    text(name.clone())
                        .text_size(Property::from_signal(palette_visual, |v| {
                            AbsoluteLength::from(v.style.group_font_size)
                        }))
                        .font_weight(Property::from_signal(palette_visual, |v| {
                            v.style.group_font_weight
                        }))
                        .text_color(Property::from_signal(palette_visual, |v| v.style.group_fg))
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
                        let resolver = Rc::clone(&resolver);
                        move |r| resolver.resolve_item(r, item_disabled, is_active)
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
                    .px(Property::from_signal(row_visual, |v| {
                        AbsoluteLength::from(v.padding_x)
                    }))
                    .py(Property::from_signal(row_visual, |v| {
                        AbsoluteLength::from(v.padding_y)
                    }))
                    .gap(Property::from_signal(row_visual, |v| {
                        AbsoluteLength::from(v.gap)
                    }))
                    .rounded(Property::from_signal(row_visual, |v| {
                        AbsoluteLength::from(v.radius)
                    }))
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
                            size: Property::from_signal(row_visual, |v| Length::from(v.icon_size)),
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
                            .text_size(Property::from_signal(row_visual, |v| {
                                AbsoluteLength::from(v.font_size)
                            }))
                            .font_weight(Property::from_signal(row_visual, |v| v.font_weight))
                            .text_color(Property::from_signal(row_visual, |v| v.fg))
                            .truncate(),
                    );
                if let Some(desc) = &item.description {
                    text_col = text_col.child(
                        text(desc.clone())
                            .text_size(Property::from_signal(row_visual, |v| {
                                AbsoluteLength::from(v.description_font_size)
                            }))
                            .text_color(Property::from_signal(row_visual, |v| v.description_fg))
                            .truncate(),
                    );
                }
                row = row.child(text_col);

                if let Some(shortcut) = &item.shortcut {
                    row = row.child(
                        div()
                            .flex_shrink(0.0)
                            .px(Property::from_signal(row_visual, |v| {
                                AbsoluteLength::from(v.shortcut_padding_x)
                            }))
                            .py(Property::from_signal(row_visual, |v| {
                                AbsoluteLength::from(v.shortcut_padding_y)
                            }))
                            .rounded(Property::from_signal(row_visual, |v| {
                                AbsoluteLength::from(v.shortcut_radius)
                            }))
                            .border(Property::from_signal(row_visual, |v| {
                                AbsoluteLength::from(v.shortcut_border_width)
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
                                    .whitespace_nowrap()
                                    .text_size(Property::from_signal(row_visual, |v| {
                                        AbsoluteLength::from(v.shortcut_font_size)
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

    let mut scrollbar = ThemedScrollbar::for_list(&list_scroll)
        .variant("thin")
        .overlay_vertical(px(4.0), px(4.0), px(2.0));
    if let Some(rt) = spec.resolver.explicit_theme {
        scrollbar = scrollbar.theme(rt);
    }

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
        .child(scrollbar);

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
            Length::from(v.style.empty_min_height)
        }))
        .px(Property::from_signal(palette_visual, |v| {
            AbsoluteLength::from(v.style.empty_padding_x)
        }))
        .py(Property::from_signal(palette_visual, |v| {
            AbsoluteLength::from(v.style.empty_padding_y)
        }))
        .display(Property::from_signal(has_rows, |&show| {
            if show { Display::None } else { Display::Flex }
        }))
        .flex_row()
        .items_center()
        .justify_center()
        .child(
            text(Property::from_signal(status_text, |s| s.clone()))
                .text_size(Property::from_signal(palette_visual, |v| {
                    AbsoluteLength::from(v.style.empty_font_size)
                }))
                .text_color(Property::from_signal(palette_visual, |v| v.style.empty_fg)),
        );

    let mut surface = div()
        .bind_base_style(palette_visual, true, |v, s| {
            let st = &v.style;
            s.w(st.surface_width)
                .min_w(st.surface_min_width)
                .rounded(st.surface_radius)
                .border(st.surface_border_width)
                .border_style(if st.surface_border_width.get() > 0.0 {
                    st.surface_border_style
                } else {
                    BorderStyle::None
                })
                .border_color(st.surface_border_color)
                .bg(Background::Fixed(st.surface_bg.clone()))
                .shadow(Rc::clone(&st.surface_shadows))
        })
        .max_w(percent(100.0))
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
                    AbsoluteLength::from(v.style.separator_height)
                }))
                .bg(Property::from_signal(palette_visual, |v| {
                    Background::Fixed(v.style.separator_bg.clone())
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
                        AbsoluteLength::from(v.style.separator_height)
                    }))
                    .bg(Property::from_signal(palette_visual, |v| {
                        Background::Fixed(v.style.separator_bg.clone())
                    })),
            )
            .child(
                div()
                    .w_full()
                    .px(Property::from_signal(palette_visual, |v| {
                        AbsoluteLength::from(v.style.footer_padding_x)
                    }))
                    .py(Property::from_signal(palette_visual, |v| {
                        AbsoluteLength::from(v.style.footer_padding_y)
                    }))
                    .gap(Property::from_signal(palette_visual, |v| {
                        AbsoluteLength::from(v.style.footer_gap)
                    }))
                    .bg(Property::from_signal(palette_visual, |v| {
                        Background::Fixed(v.style.footer_bg.clone())
                    }))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        text("Up/Down Navigate   Enter Run")
                            .text_size(Property::from_signal(palette_visual, |v| {
                                AbsoluteLength::from(v.style.footer_font_size)
                            }))
                            .text_color(Property::from_signal(palette_visual, |v| {
                                v.style.footer_fg
                            })),
                    )
                    .child(
                        text(if is_modal {
                            "Esc Close"
                        } else {
                            "Type to filter"
                        })
                        .text_size(Property::from_signal(palette_visual, |v| {
                            AbsoluteLength::from(v.style.footer_font_size)
                        }))
                        .text_color(Property::from_signal(palette_visual, |v| v.style.footer_fg)),
                    ),
            );
    }

    surface.style().refine(&spec.user_style);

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
            filter_command_items(&items_now, &query_now, filtering, loading_now, |p| {
                p.read_in(cx)
            })?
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
        let explicit_theme = self.theme;
        let runtime = resolve_widget_theme(cx, explicit_theme);
        let resolved_icons = Rc::new(resolve_icons(cx, &self.icons));
        let resolver = Rc::new(PaletteStyleResolver {
            runtime,
            explicit_theme,
            variant: self.variant,
            transition_duration: self.transition_duration,
            style_hook: self.style_hook,
            item_style_hook: self.item_style_hook,
        });

        let input_state = self
            .query_state
            .unwrap_or_else(|| cx.signal(TextInputState::new("")));
        let search_focus = self.focus_handle.unwrap_or_default();

        let spec = Rc::new(PaletteSurfaceSpec {
            resolver: Rc::clone(&resolver),
            user_style: self.user_style,
            decorator: self.decorator,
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
            return component(move |cx| {
                let surface = build_palette_surface(&spec, false, cx);
                if let Some(decorator) = &spec.decorator {
                    return decorator(surface, cx).unwrap_or_else(|_| div().into_element());
                }
                surface.into_element()
            })
            .into_element();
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
            let resolver = Rc::clone(&resolver);
            let dismiss_overlay = Rc::clone(&dismiss_overlay);
            move || {
                let spec = Rc::clone(&spec);
                let resolver = Rc::clone(&resolver);
                let dismiss_overlay = Rc::clone(&dismiss_overlay);
                component(move |cx| {
                    let pv_sig = cx
                        .derived({
                            let resolver = Rc::clone(&resolver);
                            move |r| resolver.resolve_palette(r)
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
                            let fill = &r.read(pv_sig)?.style.backdrop_bg;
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

                    let surface_div = build_palette_surface(&spec, clear_query_on_open, cx)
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
                    let surface_el = if let Some(decorator) = &spec.decorator {
                        decorator(surface_div, cx).unwrap_or_else(|_| div().into_element())
                    } else {
                        surface_div.into_element()
                    };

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
                        .child(surface_el)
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
