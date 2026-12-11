//! Themeable, highly customizable widgets for Solor.

pub mod appearance;
pub mod components;
pub mod design;
pub mod icon;
pub mod interaction;
pub mod scrollbar;
pub mod style;
pub mod theme;

pub use appearance::{
    ButtonSpec, ButtonState, ButtonStyle, CardSpec, CardState, CardStyle, CheckboxSpec,
    CheckboxState, CheckboxStyle, FocusRingStyle, InputSpec, InputState, InputStyle, ListItemSpec,
    ListItemState, ListItemStyle, SwitchSpec, SwitchState, SwitchStyle, ThemeMode, ThemePalette,
    UnstyledTheme, WidgetTheme, WidgetThemeRuntime, WidgetThemeState, color_mix, color_with_alpha,
    provide_widget_theme, resolve_widget_theme,
};
pub use components::{
    Accordion, AccordionItem, AccordionMode, AccordionPart, Alert, AlertDialog, AlertKind,
    AlertPart, AlphaSlider, AppBar, Avatar, AvatarGroup, AvatarPart, AvatarShape, AvatarStatus,
    Badge, BadgeContent, BadgeCorner, BadgeHandle, BadgePart, Badged, BottomSheet, Breadcrumb,
    BreadcrumbItem, BreadcrumbItems, BreadcrumbPart, BreadcrumbSeparator, Button, ButtonGroup,
    ButtonGroupItem, Calendar, CalendarDate, CalendarDayLabel, CalendarLocale, CalendarPanelView,
    CalendarPart, CalendarSelection, CalendarSelectionMode, CalendarState, Card, Checkbox,
    CheckedBinding, ChevronPlacement, ColorPicker, ColorPickerEvent, ColorPickerPart,
    ColorPickerState, ColorPickerTrigger, Combobox, ComboboxAction, ComboboxOption,
    ComboboxOptions, ComboboxPart, CommandItem, CommandPalette, CommandPaletteAction,
    CommandPalettePart, ContextMenu, DatePicker, DatePickerPart, DateRange, Dialog, DialogPart,
    Disclosure, DisclosurePart, Divider, DividerLabelAlign, DividerOrientation, DividerPart,
    Drawer, DrawerPart, DrawerSide, DropdownMenu, EmptyState, EmptyStatePart, FeedbackLayer,
    FeedbackSpec, FloatingToolbar, Hsva, InputSlot, InputValidation, IntoBadgeContent,
    IntoBadgeCount, IntoBreadcrumbItems, IntoCheckedProperty, IntoComboboxOptions,
    IntoCommandItems, IntoProgressValue, IntoRadioSelection, IntoSelectionValue, IntoTableColumns,
    IntoTableRows, IntoTagSuggestions, IntoTreeNodes, IntoValueBinding, InvalidSliderRange,
    ListItem, MenuAction, MenuItem, MenuPart, MenuTrigger, NavigationBar, NavigationBarItem,
    NavigationRail, NavigationRailItem, NumberInput, NumberInputAction, NumberInputPart,
    NumberStepperStyle, Pagination, PaginationBinding, PaginationPart, PaginationSummary, Popover,
    PopoverPart, PopoverTrigger, Progress, ProgressPart, ProgressShape, ProgressValue, RadioGroup,
    RadioOption, RadioPart, RadioSelection, ReorderEvent, ReorderHandle, ReorderRowContext,
    ReorderState, ReorderableList, ReorderableListPart, ResizeLimits, RippleTrigger, ScrollArea,
    ScrollAreaAxis, ScrollAreaPart, ScrollbarMode, ScrollbarVisibility, SearchBar, Segment,
    Segmented, SegmentedPart, Select, SelectAction, SelectOption, SelectPart, SelectionValue,
    ShortcutHint, Skeleton, SkeletonAnimation, SkeletonPart, SkeletonShape, Slider, SliderPart,
    SliderRange, SplitAxis, SplitButton, SplitPane, SplitPanePart, SplitSizing, Switch,
    SwitchContent, Tab, TabDetachOutcome, TabDetachRequest, TabExternalHover, TabItem, TabStrip,
    TabStripClosePolicy, TabStripHandle, TabStripPart, TabStripRenderState, Table, TableAction,
    TableAlign, TableCellContext, TableCellRenderState, TableColumn, TableColumns,
    TableContextMenuEvent, TableHeaderContext, TablePart, TableRow, TableRows, TableSelectionMode,
    TableSort, TableSortDirection, Tabs, TabsPart, Tag, TagPart, TagSuggestion, TagSuggestions,
    TagsInput, TagsInputError, TagsInputOptions, TagsInputPart, TagsInputState, TextArea,
    TextAreaResize, TextInput, TextInputMode, ThemedScrollbar, TitleAlignment, TitleBar,
    TitleBarPart, TitleBarPlatform, TitleBarWindowControls, Toast, ToastHandle, ToastHost, ToastId,
    ToastKind, ToastPart, ToastPlacement, ToolbarItem, Tooltip, TooltipHandle, TooltipPart,
    TooltipSide, TreeCheckMode, TreeContextMenuEvent, TreeDropEvent, TreeDropPosition, TreeNode,
    TreeNodes, TreeRowContext, TreeRowRenderState, TreeSelectionMode, TreeView, TreeViewAction,
    TreeViewPart, ValueBinding, Weekday, YearCalendar, YearCalendarPart, YearMonth, ZoomSnapshot,
    ZoomState, ZoomView, ZoomViewPart, apply_reorder, apply_tree_drop, format_badge_content,
    format_hex_color, format_hsl_color, format_hsv_color, format_rgb_color, key_context,
    parse_hex_color, sheet_gesture_exclusion,
};
pub use design::DesignPack;
pub use icon::{BuiltinIcon, IconContext, IconSource, WidgetIcons, provide_icons, resolve_icons};
pub use interaction::{
    Adjustable, Interactive, Pressable, RovingFocus, RovingItem, RovingOrientation,
};
pub use jiff;
pub use scrollbar::{
    Scrollbar, ScrollbarPaintState, ScrollbarThumbStyle, horizontal_scrollbar, scrollbar,
};
pub use solor::Checked;
pub use style::{
    BorderMotion, CORE_RECIPE_CONTRACTS, ComponentStyles, ComputedStyle, ControlSize, FieldChrome,
    IntoStyleShadows, LabelPlacement, Part, PartName, Recipe, RecipeContract, Resolved, RippleMode,
    State, StateSelector, StyleGradient, StylePatch, StyleShadow, StyleValue, Token, WidgetStyled,
    default_styles, resolve_style,
};
pub use theme::{
    ModeValues, ResolveContext, StyleError, StyleSet, Theme, ThemeConfig, ThemeRuntime,
    ThemeRuntimeState, ThemeScope, ThemeStore, TokenDefinition, default_theme, provide_scope,
    provide_theme, provide_window_insets, resolve_runtime, resolve_scope_stack,
    resolve_window_insets,
};

/// Convenient imports for building themed and customizable widgets.
pub mod prelude {
    pub use crate::appearance::{
        ButtonSpec, ButtonState, ButtonStyle, CardSpec, CardState, CardStyle, CheckboxSpec,
        CheckboxState, CheckboxStyle, FocusRingStyle, InputSpec, InputState, InputStyle,
        ListItemSpec, ListItemState, ListItemStyle, SwitchSpec, SwitchState, SwitchStyle,
        ThemeMode, ThemePalette, UnstyledTheme, WidgetTheme, WidgetThemeRuntime, WidgetThemeState,
        color_mix, color_with_alpha, provide_widget_theme, resolve_widget_theme,
    };
    pub use crate::components::{
        Accordion, AccordionItem, AccordionMode, AccordionPart, Alert, AlertDialog, AlertKind,
        AlertPart, AlphaSlider, AppBar, Avatar, AvatarGroup, AvatarPart, AvatarShape, AvatarStatus,
        Badge, BadgeContent, BadgeCorner, BadgeHandle, BadgePart, Badged, BottomSheet, Breadcrumb,
        BreadcrumbItem, BreadcrumbItems, BreadcrumbPart, BreadcrumbSeparator, Button, ButtonGroup,
        ButtonGroupItem, Calendar, CalendarDate, CalendarDayLabel, CalendarLocale,
        CalendarPanelView, CalendarPart, CalendarSelection, CalendarSelectionMode, CalendarState,
        Card, Checkbox, CheckedBinding, ChevronPlacement, ColorPicker, ColorPickerEvent,
        ColorPickerPart, ColorPickerState, ColorPickerTrigger, Combobox, ComboboxAction,
        ComboboxOption, ComboboxOptions, ComboboxPart, CommandItem, CommandPalette,
        CommandPaletteAction, CommandPalettePart, ContextMenu, DatePicker, DatePickerPart,
        DateRange, Dialog, DialogPart, Disclosure, DisclosurePart, Divider, DividerLabelAlign,
        DividerOrientation, DividerPart, Drawer, DrawerPart, DrawerSide, DropdownMenu, EmptyState,
        EmptyStatePart, FloatingToolbar, Hsva, InputSlot, InputValidation, IntoBadgeContent,
        IntoBadgeCount, IntoBreadcrumbItems, IntoCheckedProperty, IntoComboboxOptions,
        IntoCommandItems, IntoProgressValue, IntoRadioSelection, IntoSelectionValue,
        IntoTableColumns, IntoTableRows, IntoTagSuggestions, IntoTreeNodes, IntoValueBinding,
        InvalidSliderRange, ListItem, MenuAction, MenuItem, MenuPart, MenuTrigger, NavigationBar,
        NavigationBarItem, NavigationRail, NavigationRailItem, NumberInput, NumberInputAction,
        NumberInputPart, NumberStepperStyle, Pagination, PaginationBinding, PaginationPart,
        PaginationSummary, Popover, PopoverPart, PopoverTrigger, Progress, ProgressPart,
        ProgressShape, ProgressValue, RadioGroup, RadioOption, RadioPart, RadioSelection,
        ReorderEvent, ReorderHandle, ReorderRowContext, ReorderState, ReorderableList,
        ReorderableListPart, ResizeLimits, ScrollArea, ScrollAreaAxis, ScrollAreaPart,
        ScrollbarMode, ScrollbarVisibility, SearchBar, Segment, Segmented, SegmentedPart, Select,
        SelectAction, SelectOption, SelectPart, SelectionValue, ShortcutHint, Skeleton,
        SkeletonAnimation, SkeletonPart, SkeletonShape, Slider, SliderPart, SliderRange, SplitAxis,
        SplitButton, SplitPane, SplitPanePart, SplitSizing, Switch, SwitchContent, Tab,
        TabDetachOutcome, TabDetachRequest, TabExternalHover, TabItem, TabStrip,
        TabStripClosePolicy, TabStripHandle, TabStripPart, TabStripRenderState, Table, TableAction,
        TableAlign, TableCellContext, TableCellRenderState, TableColumn, TableColumns,
        TableContextMenuEvent, TableHeaderContext, TablePart, TableRow, TableRows,
        TableSelectionMode, TableSort, TableSortDirection, Tabs, TabsPart, Tag, TagPart,
        TagSuggestion, TagSuggestions, TagsInput, TagsInputError, TagsInputOptions, TagsInputPart,
        TagsInputState, TextArea, TextAreaResize, TextInput, TextInputMode, ThemedScrollbar,
        TitleAlignment, TitleBar, TitleBarPart, TitleBarPlatform, TitleBarWindowControls, Toast,
        ToastHandle, ToastHost, ToastId, ToastKind, ToastPart, ToastPlacement, ToolbarItem,
        Tooltip, TooltipHandle, TooltipPart, TooltipSide, TreeCheckMode, TreeContextMenuEvent,
        TreeDropEvent, TreeDropPosition, TreeNode, TreeNodes, TreeRowContext, TreeRowRenderState,
        TreeSelectionMode, TreeView, TreeViewAction, TreeViewPart, ValueBinding, Weekday,
        YearCalendar, YearCalendarPart, YearMonth, ZoomSnapshot, ZoomState, ZoomView, ZoomViewPart,
        apply_reorder, apply_tree_drop, format_badge_content, format_hex_color, format_hsl_color,
        format_hsv_color, format_rgb_color, key_context, parse_hex_color, sheet_gesture_exclusion,
    };
    pub use crate::design::DesignPack;
    pub use crate::icon::{
        BuiltinIcon, IconContext, IconSource, WidgetIcons, provide_icons, resolve_icons,
    };
    pub use crate::interaction::{
        Adjustable, Interactive, Pressable, RovingFocus, RovingItem, RovingOrientation,
    };
    pub use crate::scrollbar::{
        Scrollbar, ScrollbarPaintState, ScrollbarThumbStyle, horizontal_scrollbar, scrollbar,
    };
    pub use crate::style::{
        BorderMotion, ControlSize, FieldChrome, IntoStyleShadows, LabelPlacement, Part,
        RecipeContract, RippleMode, State, StyleGradient, StylePatch, StyleShadow, StyleValue,
        Token, WidgetStyled, default_styles,
    };
    pub use crate::theme::{
        ModeValues, StyleError, StyleSet, Theme, ThemeConfig, ThemeRuntime, ThemeScope, ThemeStore,
        TokenDefinition, default_theme, provide_scope, provide_theme, provide_window_insets,
    };
    pub use solor::Checked;
}
