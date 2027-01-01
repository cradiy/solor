//! Typed, zero-table widget appearance & theming architecture (Route C).
//!
//! `solor-widgets` ships no built-in theme tables: without a [`provide_widget_theme`] ancestor,
//! widgets render with minimal unstyled defaults and zero theme allocations. Applications can
//! customize any widget directly via `solor::Styled`, `.style_with(...)`, `.style_with_cx(...)`,
//! and `.decorate(...)`, or plug in a peer theme crate (such as `solor-neutral` or
//! `solor-material3`) implementing [`WidgetTheme`].
mod backdrop;
mod calendar;
mod chart;
mod controls;
mod data;
mod overlays;
mod structural;
mod widgets;

use std::rc::Rc;

use anyhow::Result;
use solor::{
    Context, Div, IntoElement, Pixels, ProvideContext, Rgba, Signal, platform::WindowInsets,
    provide_context, px, rgb, rgba,
};

pub(crate) use backdrop::attach_surface_backdrop;
pub use backdrop::{
    BackdropCursorLightParamsFn, BackdropFadeParamsFn, BackdropLightParamsFn, BackdropMotion,
    BackdropRadiusParamsFn, BackdropStretchParamsFn, DropletOverlay, SubtreeCpuFilterFn,
    SurfaceBackdrop,
};

pub use calendar::{
    CalendarSpec, CalendarStyle, DatePickerSpec, DatePickerState, DatePickerStyle, DateReelSpec,
    DateReelStyle, YearCalendarSpec, YearCalendarStyle,
};
pub use chart::{ChartSpec, ChartStyle};
pub use controls::{
    ActionButtonPhase, ActionButtonSpec, ActionButtonState, ActionButtonStyle, AlertSpec,
    AlertStyle, AppBarSpec, AppBarState, AppBarStyle, BadgeSpec, BadgeStyle, ButtonGroupChrome,
    ButtonGroupItemStyle, ButtonGroupSlot, ButtonGroupSpec, ButtonGroupState, CounterSpec,
    CounterStyle, DividerSpec, DividerStyle, FloatingToolbarItemStyle, FloatingToolbarStyle,
    NavigationBarItemStyle, NavigationBarStyle, NavigationItemState, NavigationRailItemStyle,
    NavigationRailStyle, ProgressSpec, ProgressState, ProgressStyle, RadioSpec, RadioState,
    RadioStyle, SegmentItemStyle, SegmentState, SegmentedSpec, SegmentedStyle, SlideToConfirmPhase,
    SlideToConfirmSpec, SlideToConfirmState, SlideToConfirmStyle, SliderSpec, SliderState,
    SliderStyle, TabItemState, TabItemStyle, TabsSpec, TabsStyle, TagSpec, TagState, TagStyle,
};
pub use data::{
    ColorPickerSpec, ColorPickerStyle, ColorPickerTriggerState, ColorPickerTriggerStyle,
    ComboboxOptionState, ComboboxOptionStyle, ComboboxSpec, ComboboxStyle, CommandItemState,
    CommandItemStyle, CommandPaletteSpec, CommandPaletteStyle, NumberInputSpec, NumberInputState,
    NumberInputStyle, ReorderRowState, ReorderableListSpec, ReorderableListStyle,
    TabStripButtonPaint, TabStripSpec, TabStripStyle, TabStripTabPaint, TableCheckboxState,
    TableCheckboxStyle, TableHeaderCellStyle, TableHeaderState, TableRowState, TableRowStyle,
    TableSpec, TableStyle, TagChipState, TagChipStyle, TagSuggestionState, TagSuggestionStyle,
    TagsInputFrameState, TagsInputSpec, TagsInputStyle, TreeCheckboxState, TreeCheckboxStyle,
    TreeRowState, TreeRowStyle, TreeViewSpec, TreeViewStyle,
};
pub use overlays::{
    BottomSheetSpec, BottomSheetStyle, DialogSpec, DialogStyle, DrawerSpec, DrawerStyle,
    MenuItemState, MenuItemStyle, MenuOpeningMode, MenuSpec, MenuStyle, PopoverSpec, PopoverStyle,
    SelectOptionState, SelectOptionStyle, SelectPopupStyle, SelectSpec, SelectTriggerState,
    SelectTriggerStyle, ToastSpec, ToastStyle, TooltipSpec, TooltipStyle,
};
pub use structural::{
    AccordionItemStyle, AccordionSpec, AccordionStyle, AvatarSpec, AvatarStyle,
    BreadcrumbItemState, BreadcrumbItemStyle, BreadcrumbSpec, BreadcrumbStyle, DisclosureSpec,
    DisclosureState, DisclosureStyle, EmptyStateSpec, EmptyStateStyle, PaginationItemKind,
    PaginationItemState, PaginationItemStyle, PaginationSpec, PaginationStyle, ScrollAreaSpec,
    ScrollAreaStyle, SkeletonSpec, SkeletonStyle, SplitPaneSpec, SplitPaneStyle,
    TitleBarButtonStyle, TitleBarSpec, TitleBarStyle, ZoomViewSpec, ZoomViewStyle,
};
pub use widgets::{
    ButtonSpec, ButtonState, ButtonStyle, CardSpec, CardState, CardStyle, CheckboxSpec,
    CheckboxState, CheckboxStyle, DEFAULT_TRANSITION_DURATION, FocusRingStyle, InputSpec,
    InputState, InputStyle, ListItemSpec, ListItemState, ListItemStyle, SwitchSpec, SwitchState,
    SwitchStyle,
};

/// Color mode advertised by a [`WidgetTheme`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ThemeMode {
    /// Light background surfaces with dark ink.
    #[default]
    Light,
    /// Dark background surfaces with light ink.
    Dark,
}

impl ThemeMode {
    /// Returns `true` when this mode is [`Self::Dark`].
    pub const fn is_dark(self) -> bool {
        matches!(self, Self::Dark)
    }

    /// Returns the opposite mode (`Light <-> Dark`).
    pub const fn toggle(self) -> Self {
        match self {
            Self::Light => Self::Dark,
            Self::Dark => Self::Light,
        }
    }
}

/// Blends `layer` over `base` linearly in RGBA space using `weight` clamped to `0.0..=1.0`.
pub fn color_mix(base: Rgba, layer: Rgba, weight: f32) -> Rgba {
    let w = weight.clamp(0.0, 1.0);
    let inv = 1.0 - w;
    Rgba::new(
        (f32::from(base.red) * inv + f32::from(layer.red) * w).round() as u8,
        (f32::from(base.green) * inv + f32::from(layer.green) * w).round() as u8,
        (f32::from(base.blue) * inv + f32::from(layer.blue) * w).round() as u8,
        (f32::from(base.alpha) * inv + f32::from(layer.alpha) * w).round() as u8,
    )
}

/// Multiplies `color`'s alpha channel by `opacity` clamped to `0.0..=1.0`.
pub fn color_with_alpha(mut color: Rgba, opacity: f32) -> Rgba {
    color.alpha = (f32::from(color.alpha) * opacity.clamp(0.0, 1.0)).round() as u8;
    color
}

/// Semantic color palette exposed by a [`WidgetTheme`] for application layouts and custom controls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThemePalette {
    /// Root application canvas background.
    pub canvas: Rgba,
    /// Primary content surface.
    pub surface: Rgba,
    /// Elevated / raised card or popover surface.
    pub surface_raised: Rgba,
    /// Sunken / recessed container surface.
    pub surface_sunken: Rgba,
    /// Primary ink color.
    pub foreground: Rgba,
    /// Secondary ink color for subtitles and metadata.
    pub foreground_secondary: Rgba,
    /// Muted ink color for placeholders and hints.
    pub foreground_muted: Rgba,
    /// Disabled ink color.
    pub foreground_disabled: Rgba,
    /// Standard divider / container border.
    pub border: Rgba,
    /// Emphasized border (hover / strong outline).
    pub border_strong: Rgba,
    /// Hairline separator color.
    pub divider: Rgba,
    /// Primary brand/action accent color.
    pub primary: Rgba,
    /// Foreground ink on top of `primary`.
    pub on_primary: Rgba,
    /// Tonal/subtle primary container fill.
    pub primary_subtle: Rgba,
    /// Secondary/accent color.
    pub accent: Rgba,
    /// Foreground ink on top of `accent`.
    pub on_accent: Rgba,
    /// Positive / success semantic color.
    pub success: Rgba,
    /// Warning semantic color.
    pub warning: Rgba,
    /// Error / destructive semantic color.
    pub error: Rgba,
    /// Foreground ink on top of `error`.
    pub on_error: Rgba,
    /// Keyboard focus-visible ring color.
    pub focus_ring: Rgba,
    /// Selection highlight fill.
    pub selection: Rgba,
    /// Foreground ink on top of `selection`.
    pub on_selection: Rgba,
    /// Modal backdrop scrim color.
    pub scrim: Rgba,
    /// Ambient shadow color.
    pub shadow: Rgba,
}

impl Default for ThemePalette {
    fn default() -> Self {
        Self {
            canvas: rgb(0xfafafa),
            surface: rgb(0xffffff),
            surface_raised: rgb(0xffffff),
            surface_sunken: rgb(0xf0f1f3),
            foreground: rgb(0x1f2328),
            foreground_secondary: rgb(0x57606a),
            foreground_muted: rgb(0x6e7781),
            foreground_disabled: rgb(0x8c959f),
            border: rgb(0xd0d7de),
            border_strong: rgb(0x8c959f),
            divider: rgb(0xe5e7eb),
            primary: rgb(0x2563eb),
            on_primary: rgb(0xffffff),
            primary_subtle: rgb(0xeff6ff),
            accent: rgb(0x7c3aed),
            on_accent: rgb(0xffffff),
            success: rgb(0x16a34a),
            warning: rgb(0xd97706),
            error: rgb(0xdc2626),
            on_error: rgb(0xffffff),
            focus_ring: rgb(0x2563eb),
            selection: rgb(0xdbeafe),
            on_selection: rgb(0x1d4ed8),
            scrim: rgba(0x00000055),
            shadow: rgba(0x00000024),
        }
    }
}

/// Typed, pure-Rust theme provider for widgets.
///
/// Every method has a minimal unstyled default so custom themes only need to implement the
/// palette and controls they wish to customize. Themes can also compose or wrap another theme
/// directly in Rust.
pub trait WidgetTheme: 'static {
    /// Human-readable identifier of this theme (for example `"neutral"` or `"material3"`).
    fn name(&self) -> &str {
        "unstyled"
    }

    /// Light or dark polarity of this theme.
    fn mode(&self) -> ThemeMode {
        ThemeMode::Light
    }

    /// Semantic palette exposed to application surfaces and custom widgets.
    fn palette(&self) -> ThemePalette {
        ThemePalette::default()
    }

    /// Resolves typed styles for a [`crate::Button`].
    fn button_style(&self, spec: ButtonSpec<'_>, state: ButtonState) -> ButtonStyle {
        ButtonStyle::unstyled(spec, state)
    }

    /// Optional structural or paint decorator applied to a [`crate::Button`]'s root `Div`.
    fn decorate_button(
        &self,
        node: Div,
        _spec: ButtonSpec<'_>,
        _state: Signal<ButtonState>,
        _style: Signal<ButtonStyle>,
        _cx: &mut Context<'_>,
    ) -> Div {
        node
    }

    /// Resolves typed styles for a [`crate::Card`].
    fn card_style(&self, spec: CardSpec<'_>, state: CardState) -> CardStyle {
        CardStyle::unstyled(spec, state)
    }

    /// Optional structural or paint decorator applied to a [`crate::Card`]'s root `Div`.
    fn decorate_card(
        &self,
        node: Div,
        _spec: CardSpec<'_>,
        _state: Signal<CardState>,
        _style: Signal<CardStyle>,
        _cx: &mut Context<'_>,
    ) -> Div {
        node
    }

    /// Resolves typed styles for a [`crate::ListItem`].
    fn list_item_style(&self, spec: ListItemSpec<'_>, state: ListItemState) -> ListItemStyle {
        ListItemStyle::unstyled(spec, state)
    }

    /// Optional structural or paint decorator applied to a [`crate::ListItem`]'s root `Div`.
    fn decorate_list_item(
        &self,
        node: Div,
        _spec: ListItemSpec<'_>,
        _state: Signal<ListItemState>,
        _style: Signal<ListItemStyle>,
        _cx: &mut Context<'_>,
    ) -> Div {
        node
    }

    /// Resolves typed styles for a [`crate::Checkbox`].
    fn checkbox_style(&self, spec: CheckboxSpec<'_>, state: CheckboxState) -> CheckboxStyle {
        CheckboxStyle::unstyled(spec, state)
    }

    /// Optional decorator applied to a [`crate::Checkbox`]'s `(row, indicator)` nodes.
    fn decorate_checkbox(
        &self,
        row: Div,
        indicator: Div,
        _spec: CheckboxSpec<'_>,
        _state: Signal<CheckboxState>,
        _style: Signal<CheckboxStyle>,
        _cx: &mut Context<'_>,
    ) -> (Div, Div) {
        (row, indicator)
    }

    /// Resolves typed styles for a [`crate::Switch`].
    fn switch_style(&self, spec: SwitchSpec<'_>, state: SwitchState) -> SwitchStyle {
        SwitchStyle::unstyled(spec, state)
    }

    /// Optional decorator applied to a [`crate::Switch`]'s `(row, track, thumb)` nodes.
    #[allow(clippy::too_many_arguments)]
    fn decorate_switch(
        &self,
        row: Div,
        track: Div,
        thumb: Div,
        _spec: SwitchSpec<'_>,
        _state: Signal<SwitchState>,
        _style: Signal<SwitchStyle>,
        _cx: &mut Context<'_>,
    ) -> (Div, Div, Div) {
        (row, track, thumb)
    }

    /// Resolves typed styles for a [`crate::TextInput`] or [`crate::TextArea`].
    fn input_style(&self, spec: InputSpec<'_>, state: InputState) -> InputStyle {
        InputStyle::unstyled(spec, state)
    }

    /// Optional decorator applied to a [`crate::TextInput`] or [`crate::TextArea`]'s frame node.
    fn decorate_input(
        &self,
        frame: Div,
        _spec: InputSpec<'_>,
        _state: Signal<InputState>,
        _style: Signal<InputStyle>,
        _cx: &mut Context<'_>,
    ) -> Div {
        frame
    }

    /// Resolves typed styles for a [`crate::Divider`].
    fn divider_style(&self, spec: DividerSpec<'_>) -> DividerStyle {
        DividerStyle::from_palette(self.palette(), self.mode(), spec)
    }

    /// Resolves typed styles for an [`crate::Alert`].
    fn alert_style(&self, spec: AlertSpec<'_>) -> AlertStyle {
        AlertStyle::from_palette(self.palette(), self.mode(), spec)
    }

    /// Resolves typed styles for a [`crate::Tag`].
    fn tag_style(&self, spec: TagSpec<'_>, state: TagState) -> TagStyle {
        TagStyle::from_palette(self.palette(), self.mode(), spec, state)
    }

    /// Resolves typed styles for a [`crate::Badge`].
    fn badge_style(&self, spec: BadgeSpec<'_>) -> BadgeStyle {
        BadgeStyle::from_palette(self.palette(), self.mode(), spec)
    }

    /// Resolves typed styles for a [`crate::RadioGroup`] option.
    fn radio_style(&self, spec: RadioSpec<'_>, state: RadioState) -> RadioStyle {
        RadioStyle::from_palette(self.palette(), self.mode(), spec, state)
    }

    /// Resolves typed styles for a [`crate::Slider`].
    fn slider_style(&self, spec: SliderSpec<'_>, state: SliderState) -> SliderStyle {
        SliderStyle::from_palette(self.palette(), self.mode(), spec, state)
    }

    /// Resolves typed styles for a [`crate::Progress`].
    fn progress_style(&self, spec: ProgressSpec<'_>, state: ProgressState) -> ProgressStyle {
        ProgressStyle::from_palette(self.palette(), self.mode(), spec, state)
    }

    /// Resolves typed container styles for [`crate::Tabs`].
    fn tabs_style(&self, spec: TabsSpec<'_>) -> TabsStyle {
        TabsStyle::from_palette(self.palette(), self.mode(), spec)
    }

    /// Resolves typed per-tab styles for [`crate::Tabs`].
    fn tab_item_style(&self, spec: TabsSpec<'_>, state: TabItemState) -> TabItemStyle {
        TabItemStyle::from_palette(self.palette(), self.mode(), spec, state)
    }

    /// Resolves typed container styles for [`crate::Segmented`].
    fn segmented_style(&self, spec: SegmentedSpec<'_>, disabled: bool) -> SegmentedStyle {
        SegmentedStyle::from_palette(self.palette(), self.mode(), spec, disabled)
    }

    /// Resolves typed per-segment styles for [`crate::Segmented`].
    fn segment_item_style(&self, spec: SegmentedSpec<'_>, state: SegmentState) -> SegmentItemStyle {
        SegmentItemStyle::from_palette(self.palette(), self.mode(), spec, state)
    }

    /// Resolves shared chrome metrics for [`crate::ButtonGroup`] and [`crate::SplitButton`].
    fn button_group_chrome(&self) -> ButtonGroupChrome {
        ButtonGroupChrome::from_palette(self.palette())
    }

    /// Resolves typed per-item styles for [`crate::ButtonGroup`] and [`crate::SplitButton`].
    fn button_group_item_style(
        &self,
        spec: ButtonGroupSpec<'_>,
        state: ButtonGroupState,
    ) -> ButtonGroupItemStyle {
        ButtonGroupItemStyle::from_palette(self.palette(), self.mode(), spec, state)
    }

    /// Resolves typed styles for an [`crate::AppBar`].
    fn app_bar_style(&self, spec: AppBarSpec<'_>, state: AppBarState) -> AppBarStyle {
        AppBarStyle::from_palette(self.palette(), self.mode(), spec, state)
    }

    /// Resolves typed bar styles for a [`crate::NavigationBar`].
    fn navigation_bar_style(&self) -> NavigationBarStyle {
        NavigationBarStyle::from_palette(self.palette())
    }

    /// Resolves typed item styles for a [`crate::NavigationBar`].
    fn navigation_bar_item_style(&self, state: NavigationItemState) -> NavigationBarItemStyle {
        NavigationBarItemStyle::from_palette(self.palette(), state)
    }

    /// Resolves typed rail styles for a [`crate::NavigationRail`].
    fn navigation_rail_style(&self) -> NavigationRailStyle {
        NavigationRailStyle::from_palette(self.palette())
    }

    /// Resolves typed item styles for a [`crate::NavigationRail`].
    fn navigation_rail_item_style(&self, state: NavigationItemState) -> NavigationRailItemStyle {
        NavigationRailItemStyle::from_palette(self.palette(), state)
    }

    /// Resolves typed container styles for a [`crate::FloatingToolbar`].
    fn floating_toolbar_style(&self) -> FloatingToolbarStyle {
        FloatingToolbarStyle::from_palette(self.palette())
    }

    /// Resolves typed item styles for a [`crate::FloatingToolbar`].
    fn floating_toolbar_item_style(&self, state: NavigationItemState) -> FloatingToolbarItemStyle {
        FloatingToolbarItemStyle::from_palette(self.palette(), state)
    }

    /// Resolves typed styles for a [`crate::Tooltip`] bubble.
    fn tooltip_style(&self, spec: TooltipSpec<'_>) -> TooltipStyle {
        TooltipStyle::from_palette(self.palette(), self.mode(), spec)
    }

    /// Resolves typed styles for a [`crate::Popover`] surface.
    fn popover_style(&self, spec: PopoverSpec<'_>) -> PopoverStyle {
        PopoverStyle::from_palette(self.palette(), self.mode(), spec)
    }

    /// Resolves typed panel styles for [`crate::DropdownMenu`] and [`crate::ContextMenu`].
    fn menu_style(&self, spec: MenuSpec<'_>) -> MenuStyle {
        MenuStyle::from_palette(self.palette(), self.mode(), spec)
    }

    /// Resolves typed row styles for [`crate::DropdownMenu`] and [`crate::ContextMenu`].
    fn menu_item_style(&self, spec: MenuSpec<'_>, state: MenuItemState) -> MenuItemStyle {
        MenuItemStyle::from_palette(self.palette(), self.mode(), spec, state)
    }

    /// Resolves typed trigger styles for [`crate::Select`].
    fn select_trigger_style(
        &self,
        spec: SelectSpec<'_>,
        state: SelectTriggerState,
    ) -> SelectTriggerStyle {
        SelectTriggerStyle::from_palette(self.palette(), self.mode(), spec, state)
    }

    /// Resolves typed popup container styles for [`crate::Select`].
    fn select_popup_style(&self, spec: SelectSpec<'_>) -> SelectPopupStyle {
        SelectPopupStyle::from_palette(self.palette(), self.mode(), spec)
    }

    /// Resolves typed option row styles for [`crate::Select`].
    fn select_option_style(
        &self,
        spec: SelectSpec<'_>,
        state: SelectOptionState,
    ) -> SelectOptionStyle {
        SelectOptionStyle::from_palette(self.palette(), self.mode(), spec, state)
    }

    /// Resolves typed styles for [`crate::Dialog`] and [`crate::AlertDialog`].
    fn dialog_style(&self, spec: DialogSpec<'_>) -> DialogStyle {
        DialogStyle::from_palette(self.palette(), self.mode(), spec)
    }

    /// Resolves typed styles for a [`crate::Drawer`].
    fn drawer_style(&self, spec: DrawerSpec<'_>) -> DrawerStyle {
        DrawerStyle::from_palette(self.palette(), self.mode(), spec)
    }

    /// Resolves typed styles for a [`crate::BottomSheet`].
    fn bottom_sheet_style(&self, spec: BottomSheetSpec<'_>) -> BottomSheetStyle {
        BottomSheetStyle::from_palette(self.palette(), self.mode(), spec)
    }

    /// Resolves typed card styles for [`crate::ToastHost`].
    fn toast_style(&self, spec: ToastSpec<'_>) -> ToastStyle {
        ToastStyle::from_palette(self.palette(), self.mode(), spec)
    }

    /// Resolves typed styles for a [`crate::Calendar`] panel.
    fn calendar_style(&self, spec: CalendarSpec<'_>) -> CalendarStyle {
        CalendarStyle::from_palette(self.palette(), self.mode(), spec)
    }

    /// Resolves typed trigger and popup styles for a [`crate::DatePicker`].
    fn date_picker_style(
        &self,
        spec: DatePickerSpec<'_>,
        state: DatePickerState,
    ) -> DatePickerStyle {
        DatePickerStyle::from_palette(self.palette(), self.mode(), spec, state)
    }

    /// Resolves typed styles for a 12-month [`crate::YearCalendar`] overview.
    fn year_calendar_style(&self, spec: YearCalendarSpec<'_>) -> YearCalendarStyle {
        YearCalendarStyle::from_palette(self.palette(), self.mode(), spec)
    }

    /// Resolves typed styles for [`crate::Avatar`] and [`crate::AvatarGroup`].
    fn avatar_style(&self, spec: AvatarSpec<'_>) -> AvatarStyle {
        AvatarStyle::from_palette(self.palette(), self.mode(), spec)
    }

    /// Resolves typed styles for [`crate::Skeleton`] placeholders.
    fn skeleton_style(&self, spec: SkeletonSpec<'_>) -> SkeletonStyle {
        SkeletonStyle::from_palette(self.palette(), self.mode(), spec)
    }

    /// Resolves typed styles for an [`crate::EmptyState`] block.
    fn empty_state_style(&self, spec: EmptyStateSpec<'_>) -> EmptyStateStyle {
        EmptyStateStyle::from_palette(self.palette(), self.mode(), spec)
    }

    /// Resolves typed container styles for a [`crate::Breadcrumb`] trail.
    fn breadcrumb_style(&self, spec: BreadcrumbSpec<'_>) -> BreadcrumbStyle {
        BreadcrumbStyle::from_palette(self.palette(), self.mode(), spec)
    }

    /// Resolves typed segment styles for a [`crate::Breadcrumb`] item or ellipsis trigger.
    fn breadcrumb_item_style(
        &self,
        spec: BreadcrumbSpec<'_>,
        state: BreadcrumbItemState,
    ) -> BreadcrumbItemStyle {
        BreadcrumbItemStyle::from_palette(self.palette(), self.mode(), spec, state)
    }

    /// Resolves typed styles for a [`crate::Disclosure`] panel.
    fn disclosure_style(
        &self,
        spec: DisclosureSpec<'_>,
        state: DisclosureState,
    ) -> DisclosureStyle {
        DisclosureStyle::from_palette(self.palette(), self.mode(), spec, state)
    }

    /// Resolves typed container styles for an [`crate::Accordion`].
    fn accordion_style(&self, spec: AccordionSpec<'_>) -> AccordionStyle {
        AccordionStyle::from_palette(self.palette(), self.mode(), spec)
    }

    /// Resolves typed item styles for an [`crate::AccordionItem`].
    fn accordion_item_style(
        &self,
        spec: AccordionSpec<'_>,
        state: DisclosureState,
    ) -> AccordionItemStyle {
        AccordionItemStyle::from_palette(self.palette(), self.mode(), spec, state)
    }

    /// Resolves typed container styles for a [`crate::Pagination`] bar.
    fn pagination_style(&self, spec: PaginationSpec<'_>) -> PaginationStyle {
        PaginationStyle::from_palette(self.palette(), self.mode(), spec)
    }

    /// Resolves typed item styles for a [`crate::Pagination`] button or ellipsis.
    fn pagination_item_style(
        &self,
        spec: PaginationSpec<'_>,
        kind: PaginationItemKind,
        state: PaginationItemState,
    ) -> PaginationItemStyle {
        PaginationItemStyle::from_palette(self.palette(), self.mode(), spec, kind, state)
    }

    /// Resolves typed styles for [`crate::ScrollArea`] and [`crate::ThemedScrollbar`].
    fn scroll_area_style(&self, spec: ScrollAreaSpec<'_>) -> ScrollAreaStyle {
        ScrollAreaStyle::from_palette(self.palette(), self.mode(), spec)
    }

    /// Resolves typed styles for a [`crate::SplitPane`] container and resize handle.
    fn split_pane_style(&self, spec: SplitPaneSpec<'_>) -> SplitPaneStyle {
        SplitPaneStyle::from_palette(self.palette(), self.mode(), spec)
    }

    /// Resolves typed styles for a [`crate::TitleBar`] strip and window caption buttons.
    fn title_bar_style(&self, spec: TitleBarSpec<'_>) -> TitleBarStyle {
        TitleBarStyle::from_palette(self.palette(), self.mode(), spec)
    }

    /// Resolves typed styles for a [`crate::ZoomView`] viewport container.
    fn zoom_view_style(&self, spec: ZoomViewSpec<'_>) -> ZoomViewStyle {
        ZoomViewStyle::from_palette(self.palette(), self.mode(), spec)
    }

    /// Resolves typed styles for a [`crate::NumberInput`].
    fn number_input_style(
        &self,
        spec: NumberInputSpec<'_>,
        state: NumberInputState,
    ) -> NumberInputStyle {
        NumberInputStyle::from_palette(self.palette(), self.mode(), spec, state)
    }

    /// Resolves typed container & popup chrome styles for a [`crate::Combobox`].
    fn combobox_style(&self, spec: ComboboxSpec<'_>, disabled: bool) -> ComboboxStyle {
        ComboboxStyle::from_palette(self.palette(), self.mode(), spec, disabled)
    }

    /// Resolves typed option row styles for a [`crate::Combobox`].
    fn combobox_option_style(
        &self,
        spec: ComboboxSpec<'_>,
        state: ComboboxOptionState,
    ) -> ComboboxOptionStyle {
        ComboboxOptionStyle::from_palette(self.palette(), self.mode(), spec, state)
    }

    /// Resolves typed dialog surface & chrome styles for a [`crate::CommandPalette`].
    fn command_palette_style(&self, spec: CommandPaletteSpec<'_>) -> CommandPaletteStyle {
        CommandPaletteStyle::from_palette(self.palette(), self.mode(), spec)
    }

    /// Resolves typed command row styles for a [`crate::CommandPalette`].
    fn command_item_style(
        &self,
        spec: CommandPaletteSpec<'_>,
        state: CommandItemState,
    ) -> CommandItemStyle {
        CommandItemStyle::from_palette(self.palette(), self.mode(), spec, state)
    }

    /// Resolves typed styles for [`crate::ColorPicker`] and [`crate::AlphaSlider`].
    fn color_picker_style(&self, spec: ColorPickerSpec<'_>, disabled: bool) -> ColorPickerStyle {
        ColorPickerStyle::from_palette(self.palette(), self.mode(), spec, disabled)
    }

    /// Resolves typed styles for a [`crate::ColorPickerTrigger`] swatch button.
    fn color_picker_trigger_style(
        &self,
        spec: ColorPickerSpec<'_>,
        state: ColorPickerTriggerState,
    ) -> ColorPickerTriggerStyle {
        ColorPickerTriggerStyle::from_palette(self.palette(), self.mode(), spec, state)
    }

    /// Resolves typed frame & popup chrome styles for a [`crate::TagsInput`].
    fn tags_input_style(
        &self,
        spec: TagsInputSpec<'_>,
        state: TagsInputFrameState,
    ) -> TagsInputStyle {
        TagsInputStyle::from_palette(self.palette(), self.mode(), spec, state)
    }

    /// Resolves typed chip styles for a [`crate::TagsInput`] item.
    fn tag_chip_style(&self, spec: TagsInputSpec<'_>, state: TagChipState) -> TagChipStyle {
        TagChipStyle::from_palette(self.palette(), self.mode(), spec, state)
    }

    /// Resolves typed autocomplete suggestion row styles for a [`crate::TagsInput`].
    fn tag_suggestion_style(
        &self,
        spec: TagsInputSpec<'_>,
        state: TagSuggestionState,
    ) -> TagSuggestionStyle {
        TagSuggestionStyle::from_palette(self.palette(), self.mode(), spec, state)
    }

    /// Resolves typed styles for a [`crate::ReorderableList`] viewport, row card, and handle.
    fn reorderable_list_style(
        &self,
        spec: ReorderableListSpec<'_>,
        state: ReorderRowState,
    ) -> ReorderableListStyle {
        ReorderableListStyle::from_palette(self.palette(), self.mode(), spec, state)
    }

    /// Resolves typed styles for a [`crate::TabStrip`] bar, tabs, and preview card.
    fn tab_strip_style(&self, spec: TabStripSpec<'_>) -> TabStripStyle {
        TabStripStyle::from_palette(self.palette(), self.mode(), spec)
    }

    /// Resolves typed container & chrome styles for a [`crate::Table`].
    fn table_style(&self, spec: TableSpec<'_>, focused: bool, disabled: bool) -> TableStyle {
        TableStyle::from_palette(self.palette(), self.mode(), spec, focused, disabled)
    }

    /// Resolves typed column header cell styles for a [`crate::Table`].
    fn table_header_cell_style(
        &self,
        spec: TableSpec<'_>,
        state: TableHeaderState,
    ) -> TableHeaderCellStyle {
        TableHeaderCellStyle::from_palette(self.palette(), self.mode(), spec, state)
    }

    /// Resolves typed data row styles for a [`crate::Table`].
    fn table_row_style(&self, spec: TableSpec<'_>, state: TableRowState) -> TableRowStyle {
        TableRowStyle::from_palette(self.palette(), self.mode(), spec, state)
    }

    /// Resolves typed inline checkbox styles for a [`crate::Table`].
    fn table_checkbox_style(
        &self,
        spec: TableSpec<'_>,
        state: TableCheckboxState,
    ) -> TableCheckboxStyle {
        TableCheckboxStyle::from_palette(self.palette(), self.mode(), spec, state)
    }

    /// Resolves typed container & chrome styles for a [`crate::TreeView`].
    fn tree_view_style(
        &self,
        spec: TreeViewSpec<'_>,
        focused: bool,
        disabled: bool,
    ) -> TreeViewStyle {
        TreeViewStyle::from_palette(self.palette(), self.mode(), spec, focused, disabled)
    }

    /// Resolves typed node row styles for a [`crate::TreeView`].
    fn tree_row_style(&self, spec: TreeViewSpec<'_>, state: TreeRowState) -> TreeRowStyle {
        TreeRowStyle::from_palette(self.palette(), self.mode(), spec, state)
    }

    /// Resolves typed inline checkbox styles for a [`crate::TreeView`].
    fn tree_checkbox_style(
        &self,
        spec: TreeViewSpec<'_>,
        state: TreeCheckboxState,
    ) -> TreeCheckboxStyle {
        TreeCheckboxStyle::from_palette(self.palette(), self.mode(), spec, state)
    }

    /// Resolves typed styles for an [`crate::ActionButton`].
    fn action_button_style(
        &self,
        spec: ActionButtonSpec<'_>,
        state: ActionButtonState,
    ) -> ActionButtonStyle {
        ActionButtonStyle::from_palette(self.palette(), self.mode(), spec, state)
    }

    /// Resolves typed styles for a [`crate::SlideToConfirm`] control.
    fn slide_to_confirm_style(
        &self,
        spec: SlideToConfirmSpec<'_>,
        state: SlideToConfirmState,
    ) -> SlideToConfirmStyle {
        SlideToConfirmStyle::from_palette(self.palette(), self.mode(), spec, state)
    }

    /// Resolves typed styles for a [`crate::Counter`] numeric drum readout.
    fn counter_style(&self, spec: CounterSpec<'_>) -> CounterStyle {
        CounterStyle::from_palette(self.palette(), self.mode(), spec)
    }

    /// Resolves typed styles for a [`crate::DateReel`] cylindrical wheel picker.
    fn date_reel_style(&self, spec: DateReelSpec<'_>) -> DateReelStyle {
        DateReelStyle::from_palette(self.palette(), self.mode(), spec)
    }

    /// Resolves typed styles for [`crate::LineChart`], [`crate::AreaChart`], and [`crate::BarChart`].
    fn chart_style(&self, spec: ChartSpec<'_>) -> ChartStyle {
        ChartStyle::from_palette(self.palette(), self.mode(), spec)
    }
}

/// Zero-allocation minimal unstyled theme used when no [`provide_widget_theme`] is present.
#[derive(Clone, Copy, Debug, Default)]
pub struct UnstyledTheme;

impl WidgetTheme for UnstyledTheme {}

/// Reactive snapshot stored inside [`WidgetThemeRuntime`].
#[derive(Clone)]
pub struct WidgetThemeState {
    /// Active theme implementation.
    pub theme: Rc<dyn WidgetTheme>,
    /// Monotonic revision incremented on every theme replacement.
    pub revision: u64,
    /// Whether motion and transitions should be reduced.
    pub reduced_motion: bool,
    /// Minimum touch hit-target extent applied to touch pointers.
    pub touch_min_target: Pixels,
}

impl std::fmt::Debug for WidgetThemeState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WidgetThemeState")
            .field("theme", &self.theme.name())
            .field("mode", &self.theme.mode())
            .field("revision", &self.revision)
            .field("reduced_motion", &self.reduced_motion)
            .field("touch_min_target", &self.touch_min_target)
            .finish()
    }
}

impl PartialEq for WidgetThemeState {
    fn eq(&self, other: &Self) -> bool {
        self.revision == other.revision
            && self.reduced_motion == other.reduced_motion
            && self.touch_min_target == other.touch_min_target
    }
}

/// Reactive theme runtime handle injected via [`provide_widget_theme`] or passed explicitly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WidgetThemeRuntime {
    state: Signal<WidgetThemeState>,
}

impl WidgetThemeRuntime {
    /// Creates a new reactive widget theme runtime initialized with `theme`.
    pub fn new(cx: &mut Context<'_>, theme: impl WidgetTheme) -> Self {
        Self::from_rc(cx, Rc::new(theme))
    }

    /// Creates a new reactive widget theme runtime from a shared [`WidgetTheme`] object.
    pub fn from_rc(cx: &mut Context<'_>, theme: Rc<dyn WidgetTheme>) -> Self {
        let state = cx.signal(WidgetThemeState {
            theme,
            revision: 0,
            reduced_motion: false,
            touch_min_target: px(44.0),
        });
        Self { state }
    }

    /// Replaces the active theme and notifies subscribed widgets.
    pub fn set(self, cx: &mut Context<'_>, theme: impl WidgetTheme) -> Result<()> {
        self.set_rc(cx, Rc::new(theme))
    }

    /// Replaces the active theme with a shared [`WidgetTheme`] and notifies subscribed widgets.
    pub fn set_rc(self, cx: &mut Context<'_>, theme: Rc<dyn WidgetTheme>) -> Result<()> {
        let current = cx.read(self.state)?.clone();
        cx.set(
            self.state,
            WidgetThemeState {
                theme,
                revision: current.revision.wrapping_add(1),
                reduced_motion: current.reduced_motion,
                touch_min_target: current.touch_min_target,
            },
        )?;
        Ok(())
    }

    /// Updates the reduced-motion preference.
    pub fn set_reduced_motion(self, cx: &mut Context<'_>, reduced_motion: bool) -> Result<()> {
        let current = cx.read(self.state)?.clone();
        if current.reduced_motion == reduced_motion {
            return Ok(());
        }
        cx.set(
            self.state,
            WidgetThemeState {
                reduced_motion,
                ..current
            },
        )?;
        Ok(())
    }

    /// Updates the minimum touch target extent.
    pub fn set_touch_min_target(
        self,
        cx: &mut Context<'_>,
        touch_min_target: Pixels,
    ) -> Result<()> {
        let current = cx.read(self.state)?.clone();
        if current.touch_min_target == touch_min_target {
            return Ok(());
        }
        cx.set(
            self.state,
            WidgetThemeState {
                touch_min_target,
                ..current
            },
        )?;
        Ok(())
    }

    /// Returns the underlying reactive [`WidgetThemeState`] signal.
    pub fn state_signal(self) -> Signal<WidgetThemeState> {
        self.state
    }

    /// Returns the monotonically increasing revision counter bumped on theme replacement.
    pub fn revision(self, cx: &Context<'_>) -> Result<u64> {
        Ok(cx.read(self.state)?.revision)
    }

    /// Reads the current semantic palette.
    pub fn palette(self, cx: &Context<'_>) -> Result<ThemePalette> {
        Ok(cx.read(self.state)?.theme.palette())
    }

    /// Reads the current light/dark polarity.
    pub fn mode(self, cx: &Context<'_>) -> Result<ThemeMode> {
        Ok(cx.read(self.state)?.theme.mode())
    }

    /// Reads the current theme identifier.
    pub fn name(self, cx: &Context<'_>) -> Result<String> {
        Ok(cx.read(self.state)?.theme.name().to_owned())
    }
}

/// Provides a [`WidgetThemeRuntime`] to `child` and its descendants.
/// Nested providers shadow outer themes within their subtree.
pub fn provide_widget_theme(
    runtime: WidgetThemeRuntime,
    child: impl IntoElement,
) -> ProvideContext {
    provide_context(runtime, child)
}

/// Resolves an explicit [`WidgetThemeRuntime`] or the nearest ancestor [`provide_widget_theme`],
/// returning `None` (zero allocation) when no theme has been provided.
pub fn resolve_widget_theme(
    cx: &Context<'_>,
    explicit: Option<WidgetThemeRuntime>,
) -> Option<WidgetThemeRuntime> {
    explicit.or_else(|| cx.use_context::<WidgetThemeRuntime>().copied())
}

#[derive(Clone, Copy, Debug)]
struct WindowInsetsContext(Signal<WindowInsets>);

/// Provides reactive [`WindowInsets`] (safe areas and IME keyboard occlusion) to descendant
/// widgets and overlays such as [`crate::BottomSheet`].
pub fn provide_window_insets(
    insets: Signal<WindowInsets>,
    child: impl IntoElement,
) -> ProvideContext {
    provide_context(WindowInsetsContext(insets), child)
}

/// Resolves reactive [`WindowInsets`] from an explicit override, scoped context, or a default zero signal.
pub fn resolve_window_insets(
    cx: &mut Context<'_>,
    explicit: Option<Signal<WindowInsets>>,
) -> Signal<WindowInsets> {
    explicit
        .or_else(|| cx.use_context::<WindowInsetsContext>().map(|ctx| ctx.0))
        .unwrap_or_else(|| cx.signal(WindowInsets::default()))
}
