//! Cross-platform Apple Liquid Glass [`WidgetTheme`] pack built on [`solor_effects::LiquidGlass`]
//! and [`solor_widgets::SurfaceBackdrop`].
//!
//! Keeps primary reading surfaces, inputs, tables, and default cards calm and high-contrast while
//! equipping floating chrome, overlays, and tactile controls with GPU multi-pass / CPU optical glass.
mod chrome;
mod controls;
mod glass;
mod palette;

use std::rc::Rc;

use solor::{
    Context, CpuSubtreeFilter, Div, LayerShader, Rgba, Signal, px, rgba, style::BoxShadow,
};
use solor_effects::LiquidGlass;
use solor_neutral::{NeutralPalette, NeutralTheme};
use solor_widgets::{
    AccordionItemStyle, AccordionSpec, AccordionStyle, ActionButtonSpec, ActionButtonState,
    ActionButtonStyle, AlertSpec, AlertStyle, AppBarSpec, AppBarState, AppBarStyle, AvatarSpec,
    AvatarStyle, BadgeSpec, BadgeStyle, BottomSheetSpec, BottomSheetStyle, BreadcrumbItemState,
    BreadcrumbItemStyle, BreadcrumbSpec, BreadcrumbStyle, ButtonGroupChrome, ButtonGroupItemStyle,
    ButtonGroupSpec, ButtonGroupState, ButtonSpec, ButtonState, ButtonStyle, CalendarSpec,
    CalendarStyle, CardSpec, CardState, CardStyle, ChartSpec, ChartStyle, CheckboxSpec,
    CheckboxState, CheckboxStyle, ColorPickerSpec, ColorPickerStyle, ColorPickerTriggerState,
    ColorPickerTriggerStyle, ComboboxOptionState, ComboboxOptionStyle, ComboboxSpec, ComboboxStyle,
    CommandItemState, CommandItemStyle, CommandPaletteSpec, CommandPaletteStyle, CounterSpec,
    CounterStyle, DatePickerSpec, DatePickerState, DatePickerStyle, DateReelSpec, DateReelStyle,
    DialogSpec, DialogStyle, DisclosureSpec, DisclosureState, DisclosureStyle, DividerSpec,
    DividerStyle, DrawerSpec, DrawerStyle, EmptyStateSpec, EmptyStateStyle,
    FloatingToolbarItemStyle, FloatingToolbarStyle, InputSpec, InputState, InputStyle,
    ListItemSpec, ListItemState, ListItemStyle, MenuItemState, MenuItemStyle, MenuSpec, MenuStyle,
    NavigationBarItemStyle, NavigationBarStyle, NavigationItemState, NavigationRailItemStyle,
    NavigationRailStyle, NumberInputSpec, NumberInputState, NumberInputStyle, PaginationItemKind,
    PaginationItemState, PaginationItemStyle, PaginationSpec, PaginationStyle, PopoverSpec,
    PopoverStyle, ProgressSpec, ProgressState, ProgressStyle, RadioSpec, RadioState, RadioStyle,
    ReorderRowState, ReorderableListSpec, ReorderableListStyle, ScrollAreaSpec, ScrollAreaStyle,
    SegmentItemStyle, SegmentState, SegmentedSpec, SegmentedStyle, SelectOptionState,
    SelectOptionStyle, SelectPopupStyle, SelectSpec, SelectTriggerState, SelectTriggerStyle,
    SkeletonSpec, SkeletonStyle, SlideToConfirmSpec, SlideToConfirmState, SlideToConfirmStyle,
    SliderSpec, SliderState, SliderStyle, SplitPaneSpec, SplitPaneStyle, SwitchSpec, SwitchState,
    SwitchStyle, TabItemState, TabItemStyle, TabStripSpec, TabStripStyle, TableCheckboxState,
    TableCheckboxStyle, TableHeaderCellStyle, TableHeaderState, TableRowState, TableRowStyle,
    TableSpec, TableStyle, TabsSpec, TabsStyle, TagChipState, TagChipStyle, TagSpec, TagState,
    TagStyle, TagSuggestionState, TagSuggestionStyle, TagsInputFrameState, TagsInputSpec,
    TagsInputStyle, ThemeMode, ThemePalette, TitleBarSpec, TitleBarStyle, ToastSpec, ToastStyle,
    TooltipSpec, TooltipStyle, TreeCheckboxState, TreeCheckboxStyle, TreeRowState, TreeRowStyle,
    TreeViewSpec, TreeViewStyle, WidgetTheme, YearCalendarSpec, YearCalendarStyle, ZoomViewSpec,
    ZoomViewStyle,
};

use palette::{DEFAULT_DARK_ACCENT, DEFAULT_LIGHT_ACCENT};
pub use palette::{dark_palette, light_palette};

/// Cross-platform Liquid Glass [`WidgetTheme`] implementation.
///
/// Pre-caches GPU backdrop shader pipelines and the CPU software filter on construction so per-frame
/// theme resolution avoids allocating shaders or rebuilding filter closures.
#[derive(Clone)]
pub struct LiquidGlassTheme {
    pub(crate) mode: ThemeMode,
    pub(crate) accent: Rgba,
    pub(crate) base: NeutralTheme,
    pub(crate) frosted_shader: LayerShader,
    pub(crate) clear_shader: LayerShader,
    pub(crate) cpu_filter: CpuSubtreeFilter,
    pub(crate) elevation_shadows: Rc<[BoxShadow]>,
    pub(crate) control_shadows: Rc<[BoxShadow]>,
    pub(crate) pill_indicator_shadows: Rc<[BoxShadow]>,
}

impl LiquidGlassTheme {
    /// Creates a Liquid Glass theme for `mode` using the platform-neutral system blue accent.
    pub fn new(mode: ThemeMode) -> Self {
        let accent = match mode {
            ThemeMode::Light => DEFAULT_LIGHT_ACCENT,
            ThemeMode::Dark => DEFAULT_DARK_ACCENT,
        };
        let palette = match mode {
            ThemeMode::Light => light_palette(accent),
            ThemeMode::Dark => dark_palette(accent),
        };
        Self::with_palette(mode, palette)
    }

    /// Creates a Light mode Liquid Glass theme.
    pub fn light() -> Self {
        Self::new(ThemeMode::Light)
    }

    /// Creates a Dark mode Liquid Glass theme.
    pub fn dark() -> Self {
        Self::new(ThemeMode::Dark)
    }

    /// Creates a Liquid Glass theme from an explicit [`NeutralPalette`].
    pub fn with_palette(mode: ThemeMode, palette: NeutralPalette) -> Self {
        let is_dark = mode.is_dark();
        let control_shadows = Rc::from([BoxShadow::new(
            px(0.0),
            px(2.0),
            rgba(if is_dark { 0x00000038 } else { 0x0f172a16 }),
        )
        .blur(px(8.0))]);
        let pill_indicator_shadows = Rc::from([
            BoxShadow::new(
                px(0.0),
                px(2.0),
                rgba(if is_dark { 0x00000038 } else { 0x0f172a14 }),
            )
            .blur(px(8.0)),
            BoxShadow::new(
                px(0.0),
                px(1.0),
                rgba(if is_dark { 0xffffff44 } else { 0xffffffdc }),
            )
            .blur(px(1.5))
            .inset(),
            BoxShadow::new(
                px(0.0),
                px(-0.5),
                rgba(if is_dark { 0xffffff18 } else { 0xffffff68 }),
            )
            .blur(px(1.0))
            .inset(),
        ]);
        Self {
            mode,
            accent: palette.primary,
            base: NeutralTheme::from_palette(mode, palette),
            frosted_shader: LiquidGlass::regular().into_shader(),
            clear_shader: LiquidGlass::clear().into_shader(),
            cpu_filter: LiquidGlass::cpu_filter(),
            elevation_shadows: LiquidGlass::elevation_shadows(is_dark),
            control_shadows,
            pill_indicator_shadows,
        }
    }

    /// Updates the theme accent color across primary glass buttons, pills, focus rings, and fills.
    pub fn with_accent(mut self, accent: Rgba) -> Self {
        let palette = match self.mode {
            ThemeMode::Light => light_palette(accent),
            ThemeMode::Dark => dark_palette(accent),
        };
        self.accent = palette.primary;
        self.base = NeutralTheme::from_palette(self.mode, palette);
        self
    }

    /// Returns the active accent color.
    pub const fn accent(&self) -> Rgba {
        self.accent
    }
}

impl Default for LiquidGlassTheme {
    fn default() -> Self {
        Self::light()
    }
}

impl WidgetTheme for LiquidGlassTheme {
    fn name(&self) -> &str {
        "liquid-glass"
    }

    fn mode(&self) -> ThemeMode {
        self.mode
    }

    fn palette(&self) -> ThemePalette {
        self.base.palette()
    }

    // Optical glass controls & interactive inputs (`controls.rs`).

    fn button_style(&self, spec: ButtonSpec<'_>, state: ButtonState) -> ButtonStyle {
        self.resolve_button_style(spec, state)
    }

    fn card_style(&self, spec: CardSpec<'_>, state: CardState) -> CardStyle {
        self.resolve_card_style(spec, state)
    }

    fn checkbox_style(&self, spec: CheckboxSpec<'_>, state: CheckboxState) -> CheckboxStyle {
        self.resolve_checkbox_style(spec, state)
    }

    fn switch_style(&self, spec: SwitchSpec<'_>, state: SwitchState) -> SwitchStyle {
        self.resolve_switch_style(spec, state)
    }

    fn input_style(&self, spec: InputSpec<'_>, state: InputState) -> InputStyle {
        self.resolve_input_style(spec, state)
    }

    fn badge_style(&self, spec: BadgeSpec<'_>) -> BadgeStyle {
        self.resolve_badge_style(spec)
    }

    fn radio_style(&self, spec: RadioSpec<'_>, state: RadioState) -> RadioStyle {
        self.resolve_radio_style(spec, state)
    }

    fn slider_style(&self, spec: SliderSpec<'_>, state: SliderState) -> SliderStyle {
        self.resolve_slider_style(spec, state)
    }

    fn action_button_style(
        &self,
        spec: ActionButtonSpec<'_>,
        state: ActionButtonState,
    ) -> ActionButtonStyle {
        self.resolve_action_button_style(spec, state)
    }

    fn slide_to_confirm_style(
        &self,
        spec: SlideToConfirmSpec<'_>,
        state: SlideToConfirmState,
    ) -> SlideToConfirmStyle {
        self.resolve_slide_to_confirm_style(spec, state)
    }

    fn counter_style(&self, spec: CounterSpec<'_>) -> CounterStyle {
        self.resolve_counter_style(spec)
    }

    fn date_reel_style(&self, spec: DateReelSpec<'_>) -> DateReelStyle {
        self.resolve_date_reel_style(spec)
    }

    // Navigation chrome, overlays & disclosure surfaces (`chrome.rs`).

    fn tabs_style(&self, spec: TabsSpec<'_>) -> TabsStyle {
        self.resolve_tabs_style(spec)
    }

    fn tab_item_style(&self, spec: TabsSpec<'_>, state: TabItemState) -> TabItemStyle {
        self.resolve_tab_item_style(spec, state)
    }

    fn segmented_style(&self, spec: SegmentedSpec<'_>, disabled: bool) -> SegmentedStyle {
        self.resolve_segmented_style(spec, disabled)
    }

    fn segment_item_style(&self, spec: SegmentedSpec<'_>, state: SegmentState) -> SegmentItemStyle {
        self.resolve_segment_item_style(spec, state)
    }

    fn button_group_chrome(&self) -> ButtonGroupChrome {
        self.resolve_button_group_chrome()
    }

    fn button_group_item_style(
        &self,
        spec: ButtonGroupSpec<'_>,
        state: ButtonGroupState,
    ) -> ButtonGroupItemStyle {
        self.resolve_button_group_item_style(spec, state)
    }

    fn app_bar_style(&self, spec: AppBarSpec<'_>, state: AppBarState) -> AppBarStyle {
        self.resolve_app_bar_style(spec, state)
    }

    fn navigation_bar_style(&self) -> NavigationBarStyle {
        self.resolve_navigation_bar_style()
    }

    fn navigation_bar_item_style(&self, state: NavigationItemState) -> NavigationBarItemStyle {
        self.resolve_navigation_bar_item_style(state)
    }

    fn floating_toolbar_style(&self) -> FloatingToolbarStyle {
        self.resolve_floating_toolbar_style()
    }

    fn floating_toolbar_item_style(&self, state: NavigationItemState) -> FloatingToolbarItemStyle {
        self.resolve_floating_toolbar_item_style(state)
    }

    fn tooltip_style(&self, spec: TooltipSpec<'_>) -> TooltipStyle {
        self.resolve_tooltip_style(spec)
    }

    fn popover_style(&self, spec: PopoverSpec<'_>) -> PopoverStyle {
        self.resolve_popover_style(spec)
    }

    fn menu_style(&self, spec: MenuSpec<'_>) -> MenuStyle {
        self.resolve_menu_style(spec)
    }

    fn menu_item_style(&self, spec: MenuSpec<'_>, state: MenuItemState) -> MenuItemStyle {
        self.resolve_menu_item_style(spec, state)
    }

    fn select_popup_style(&self, spec: SelectSpec<'_>) -> SelectPopupStyle {
        self.resolve_select_popup_style(spec)
    }

    fn select_trigger_style(
        &self,
        spec: SelectSpec<'_>,
        state: SelectTriggerState,
    ) -> SelectTriggerStyle {
        self.resolve_select_trigger_style(spec, state)
    }

    fn select_option_style(
        &self,
        spec: SelectSpec<'_>,
        state: SelectOptionState,
    ) -> SelectOptionStyle {
        self.resolve_select_option_style(spec, state)
    }

    fn dialog_style(&self, spec: DialogSpec<'_>) -> DialogStyle {
        self.resolve_dialog_style(spec)
    }

    fn toast_style(&self, spec: ToastSpec<'_>) -> ToastStyle {
        self.resolve_toast_style(spec)
    }

    fn disclosure_style(
        &self,
        spec: DisclosureSpec<'_>,
        state: DisclosureState,
    ) -> DisclosureStyle {
        self.resolve_disclosure_style(spec, state)
    }

    fn accordion_style(&self, spec: AccordionSpec<'_>) -> AccordionStyle {
        self.resolve_accordion_style(spec)
    }

    fn accordion_item_style(
        &self,
        spec: AccordionSpec<'_>,
        state: DisclosureState,
    ) -> AccordionItemStyle {
        self.resolve_accordion_item_style(spec, state)
    }

    // Delegated neutral surfaces, decorations & data controls.

    fn decorate_button(
        &self,
        node: Div,
        spec: ButtonSpec<'_>,
        state: Signal<ButtonState>,
        style: Signal<ButtonStyle>,
        cx: &mut Context<'_>,
    ) -> Div {
        self.base.decorate_button(node, spec, state, style, cx)
    }

    fn decorate_card(
        &self,
        node: Div,
        spec: CardSpec<'_>,
        state: Signal<CardState>,
        style: Signal<CardStyle>,
        cx: &mut Context<'_>,
    ) -> Div {
        self.base.decorate_card(node, spec, state, style, cx)
    }

    fn list_item_style(&self, spec: ListItemSpec<'_>, state: ListItemState) -> ListItemStyle {
        self.base.list_item_style(spec, state)
    }

    fn decorate_list_item(
        &self,
        node: Div,
        spec: ListItemSpec<'_>,
        state: Signal<ListItemState>,
        style: Signal<ListItemStyle>,
        cx: &mut Context<'_>,
    ) -> Div {
        self.base.decorate_list_item(node, spec, state, style, cx)
    }

    fn decorate_checkbox(
        &self,
        row: Div,
        indicator: Div,
        spec: CheckboxSpec<'_>,
        state: Signal<CheckboxState>,
        style: Signal<CheckboxStyle>,
        cx: &mut Context<'_>,
    ) -> (Div, Div) {
        self.base
            .decorate_checkbox(row, indicator, spec, state, style, cx)
    }

    fn decorate_switch(
        &self,
        row: Div,
        track: Div,
        thumb: Div,
        spec: SwitchSpec<'_>,
        state: Signal<SwitchState>,
        style: Signal<SwitchStyle>,
        cx: &mut Context<'_>,
    ) -> (Div, Div, Div) {
        self.base
            .decorate_switch(row, track, thumb, spec, state, style, cx)
    }

    fn decorate_input(
        &self,
        frame: Div,
        spec: InputSpec<'_>,
        state: Signal<InputState>,
        style: Signal<InputStyle>,
        cx: &mut Context<'_>,
    ) -> Div {
        self.base.decorate_input(frame, spec, state, style, cx)
    }

    fn divider_style(&self, spec: DividerSpec<'_>) -> DividerStyle {
        self.base.divider_style(spec)
    }

    fn alert_style(&self, spec: AlertSpec<'_>) -> AlertStyle {
        self.base.alert_style(spec)
    }

    fn tag_style(&self, spec: TagSpec<'_>, state: TagState) -> TagStyle {
        self.base.tag_style(spec, state)
    }

    fn progress_style(&self, spec: ProgressSpec<'_>, state: ProgressState) -> ProgressStyle {
        self.base.progress_style(spec, state)
    }

    fn navigation_rail_style(&self) -> NavigationRailStyle {
        self.base.navigation_rail_style()
    }

    fn navigation_rail_item_style(&self, state: NavigationItemState) -> NavigationRailItemStyle {
        self.base.navigation_rail_item_style(state)
    }

    fn drawer_style(&self, spec: DrawerSpec<'_>) -> DrawerStyle {
        self.base.drawer_style(spec)
    }

    fn bottom_sheet_style(&self, spec: BottomSheetSpec<'_>) -> BottomSheetStyle {
        self.base.bottom_sheet_style(spec)
    }

    fn calendar_style(&self, spec: CalendarSpec<'_>) -> CalendarStyle {
        self.base.calendar_style(spec)
    }

    fn date_picker_style(
        &self,
        spec: DatePickerSpec<'_>,
        state: DatePickerState,
    ) -> DatePickerStyle {
        self.base.date_picker_style(spec, state)
    }

    fn year_calendar_style(&self, spec: YearCalendarSpec<'_>) -> YearCalendarStyle {
        self.base.year_calendar_style(spec)
    }

    fn avatar_style(&self, spec: AvatarSpec<'_>) -> AvatarStyle {
        self.base.avatar_style(spec)
    }

    fn skeleton_style(&self, spec: SkeletonSpec<'_>) -> SkeletonStyle {
        self.base.skeleton_style(spec)
    }

    fn empty_state_style(&self, spec: EmptyStateSpec<'_>) -> EmptyStateStyle {
        self.base.empty_state_style(spec)
    }

    fn breadcrumb_style(&self, spec: BreadcrumbSpec<'_>) -> BreadcrumbStyle {
        self.base.breadcrumb_style(spec)
    }

    fn breadcrumb_item_style(
        &self,
        spec: BreadcrumbSpec<'_>,
        state: BreadcrumbItemState,
    ) -> BreadcrumbItemStyle {
        self.base.breadcrumb_item_style(spec, state)
    }

    fn pagination_style(&self, spec: PaginationSpec<'_>) -> PaginationStyle {
        self.base.pagination_style(spec)
    }

    fn pagination_item_style(
        &self,
        spec: PaginationSpec<'_>,
        kind: PaginationItemKind,
        state: PaginationItemState,
    ) -> PaginationItemStyle {
        self.base.pagination_item_style(spec, kind, state)
    }

    fn scroll_area_style(&self, spec: ScrollAreaSpec<'_>) -> ScrollAreaStyle {
        self.base.scroll_area_style(spec)
    }

    fn split_pane_style(&self, spec: SplitPaneSpec<'_>) -> SplitPaneStyle {
        self.base.split_pane_style(spec)
    }

    fn title_bar_style(&self, spec: TitleBarSpec<'_>) -> TitleBarStyle {
        self.base.title_bar_style(spec)
    }

    fn zoom_view_style(&self, spec: ZoomViewSpec<'_>) -> ZoomViewStyle {
        self.base.zoom_view_style(spec)
    }

    fn number_input_style(
        &self,
        spec: NumberInputSpec<'_>,
        state: NumberInputState,
    ) -> NumberInputStyle {
        self.base.number_input_style(spec, state)
    }

    fn combobox_style(&self, spec: ComboboxSpec<'_>, disabled: bool) -> ComboboxStyle {
        self.base.combobox_style(spec, disabled)
    }

    fn combobox_option_style(
        &self,
        spec: ComboboxSpec<'_>,
        state: ComboboxOptionState,
    ) -> ComboboxOptionStyle {
        self.base.combobox_option_style(spec, state)
    }

    fn command_palette_style(&self, spec: CommandPaletteSpec<'_>) -> CommandPaletteStyle {
        self.base.command_palette_style(spec)
    }

    fn command_item_style(
        &self,
        spec: CommandPaletteSpec<'_>,
        state: CommandItemState,
    ) -> CommandItemStyle {
        self.base.command_item_style(spec, state)
    }

    fn color_picker_style(&self, spec: ColorPickerSpec<'_>, disabled: bool) -> ColorPickerStyle {
        self.base.color_picker_style(spec, disabled)
    }

    fn color_picker_trigger_style(
        &self,
        spec: ColorPickerSpec<'_>,
        state: ColorPickerTriggerState,
    ) -> ColorPickerTriggerStyle {
        self.base.color_picker_trigger_style(spec, state)
    }

    fn tags_input_style(
        &self,
        spec: TagsInputSpec<'_>,
        state: TagsInputFrameState,
    ) -> TagsInputStyle {
        self.base.tags_input_style(spec, state)
    }

    fn tag_chip_style(&self, spec: TagsInputSpec<'_>, state: TagChipState) -> TagChipStyle {
        self.base.tag_chip_style(spec, state)
    }

    fn tag_suggestion_style(
        &self,
        spec: TagsInputSpec<'_>,
        state: TagSuggestionState,
    ) -> TagSuggestionStyle {
        self.base.tag_suggestion_style(spec, state)
    }

    fn reorderable_list_style(
        &self,
        spec: ReorderableListSpec<'_>,
        state: ReorderRowState,
    ) -> ReorderableListStyle {
        self.base.reorderable_list_style(spec, state)
    }

    fn tab_strip_style(&self, spec: TabStripSpec<'_>) -> TabStripStyle {
        self.base.tab_strip_style(spec)
    }

    fn table_style(&self, spec: TableSpec<'_>, focused: bool, disabled: bool) -> TableStyle {
        self.base.table_style(spec, focused, disabled)
    }

    fn table_header_cell_style(
        &self,
        spec: TableSpec<'_>,
        state: TableHeaderState,
    ) -> TableHeaderCellStyle {
        self.base.table_header_cell_style(spec, state)
    }

    fn table_row_style(&self, spec: TableSpec<'_>, state: TableRowState) -> TableRowStyle {
        self.base.table_row_style(spec, state)
    }

    fn table_checkbox_style(
        &self,
        spec: TableSpec<'_>,
        state: TableCheckboxState,
    ) -> TableCheckboxStyle {
        self.base.table_checkbox_style(spec, state)
    }

    fn tree_view_style(
        &self,
        spec: TreeViewSpec<'_>,
        focused: bool,
        disabled: bool,
    ) -> TreeViewStyle {
        self.base.tree_view_style(spec, focused, disabled)
    }

    fn tree_row_style(&self, spec: TreeViewSpec<'_>, state: TreeRowState) -> TreeRowStyle {
        self.base.tree_row_style(spec, state)
    }

    fn tree_checkbox_style(
        &self,
        spec: TreeViewSpec<'_>,
        state: TreeCheckboxState,
    ) -> TreeCheckboxStyle {
        self.base.tree_checkbox_style(spec, state)
    }

    fn chart_style(&self, spec: ChartSpec<'_>) -> ChartStyle {
        let mut style = self.base.chart_style(spec);
        if spec.variant != Some("plain") {
            style.radius = px(16.0);
        }
        style.tooltip_radius = px(12.0);
        style
    }
}
