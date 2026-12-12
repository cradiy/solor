//! Themeable, highly customizable widgets for Solor.

pub mod appearance;
pub mod components;
pub mod icon;
pub mod interaction;
pub mod scrollbar;
pub mod style;

pub use appearance::{
    AccordionItemStyle, AccordionSpec, AccordionStyle, AlertSpec, AlertStyle, AppBarSpec,
    AppBarState, AppBarStyle, AvatarSpec, AvatarStyle, BadgeSpec, BadgeStyle, BottomSheetSpec,
    BottomSheetStyle, BreadcrumbItemState, BreadcrumbItemStyle, BreadcrumbSpec, BreadcrumbStyle,
    ButtonGroupChrome, ButtonGroupItemStyle, ButtonGroupSlot, ButtonGroupSpec, ButtonGroupState,
    ButtonSpec, ButtonState, ButtonStyle, CalendarSpec, CalendarStyle, CardSpec, CardState,
    CardStyle, CheckboxSpec, CheckboxState, CheckboxStyle, ColorPickerSpec, ColorPickerStyle,
    ColorPickerTriggerState, ColorPickerTriggerStyle, ComboboxOptionState, ComboboxOptionStyle,
    ComboboxSpec, ComboboxStyle, CommandItemState, CommandItemStyle, CommandPaletteSpec,
    CommandPaletteStyle, DatePickerSpec, DatePickerState, DatePickerStyle, DialogSpec, DialogStyle,
    DisclosureSpec, DisclosureState, DisclosureStyle, DividerSpec, DividerStyle, DrawerSpec,
    DrawerStyle, EmptyStateSpec, EmptyStateStyle, FloatingToolbarItemStyle, FloatingToolbarStyle,
    FocusRingStyle, InputSpec, InputState, InputStyle, ListItemSpec, ListItemState, ListItemStyle,
    MenuItemState, MenuItemStyle, MenuSpec, MenuStyle, NavigationBarItemStyle, NavigationBarStyle,
    NavigationItemState, NavigationRailItemStyle, NavigationRailStyle, NumberInputSpec,
    NumberInputState, NumberInputStyle, PaginationItemKind, PaginationItemState,
    PaginationItemStyle, PaginationSpec, PaginationStyle, PopoverSpec, PopoverStyle, ProgressSpec,
    ProgressState, ProgressStyle, RadioSpec, RadioState, RadioStyle, ReorderRowState,
    ReorderableListSpec, ReorderableListStyle, ScrollAreaSpec, ScrollAreaStyle, SegmentItemStyle,
    SegmentState, SegmentedSpec, SegmentedStyle, SelectOptionState, SelectOptionStyle,
    SelectPopupStyle, SelectSpec, SelectTriggerState, SelectTriggerStyle, SkeletonSpec,
    SkeletonStyle, SliderSpec, SliderState, SliderStyle, SplitPaneSpec, SplitPaneStyle, SwitchSpec,
    SwitchState, SwitchStyle, TabItemState, TabItemStyle, TabStripButtonPaint, TabStripSpec,
    TabStripStyle, TabStripTabPaint, TableCheckboxState, TableCheckboxStyle, TableHeaderCellStyle,
    TableHeaderState, TableRowState, TableRowStyle, TableSpec, TableStyle, TabsSpec, TabsStyle,
    TagChipState, TagChipStyle, TagSpec, TagState, TagStyle, TagSuggestionState,
    TagSuggestionStyle, TagsInputFrameState, TagsInputSpec, TagsInputStyle, ThemeMode,
    ThemePalette, TitleBarButtonStyle, TitleBarSpec, TitleBarStyle, ToastSpec, ToastStyle,
    TooltipSpec, TooltipStyle, TreeCheckboxState, TreeCheckboxStyle, TreeRowState, TreeRowStyle,
    TreeViewSpec, TreeViewStyle, UnstyledTheme, WidgetTheme, WidgetThemeRuntime, WidgetThemeState,
    YearCalendarSpec, YearCalendarStyle, ZoomViewSpec, ZoomViewStyle, color_mix, color_with_alpha,
    provide_widget_theme, provide_window_insets, resolve_widget_theme, resolve_window_insets,
};
pub use components::{
    Accordion, AccordionItem, AccordionMode, Alert, AlertDialog, AlertKind, AlphaSlider, AppBar,
    Avatar, AvatarGroup, AvatarShape, AvatarStatus, Badge, BadgeContent, BadgeCorner, BadgeHandle,
    Badged, BottomSheet, Breadcrumb, BreadcrumbItem, BreadcrumbItems, BreadcrumbSeparator, Button,
    ButtonGroup, ButtonGroupItem, Calendar, CalendarDate, CalendarDayLabel, CalendarLocale,
    CalendarPanelView, CalendarSelection, CalendarSelectionMode, CalendarState, Card, Checkbox,
    CheckedBinding, ChevronPlacement, ColorPicker, ColorPickerEvent, ColorPickerState,
    ColorPickerTrigger, Combobox, ComboboxAction, ComboboxOption, ComboboxOptions, CommandItem,
    CommandPalette, CommandPaletteAction, ContextMenu, DatePicker, DateRange, Dialog, Disclosure,
    Divider, DividerLabelAlign, DividerOrientation, Drawer, DrawerSide, DropdownMenu, EmptyState,
    FeedbackLayer, FeedbackSpec, FloatingToolbar, Hsva, InputSlot, InputValidation,
    IntoBadgeContent, IntoBadgeCount, IntoBreadcrumbItems, IntoCheckedProperty,
    IntoComboboxOptions, IntoCommandItems, IntoProgressValue, IntoRadioSelection,
    IntoSelectionValue, IntoTableColumns, IntoTableRows, IntoTagSuggestions, IntoTreeNodes,
    IntoValueBinding, InvalidSliderRange, LazyFeedback, ListItem, MenuAction, MenuItem,
    MenuTrigger, NavigationBar, NavigationBarItem, NavigationRail, NavigationRailItem, NumberInput,
    NumberInputAction, NumberStepperStyle, Pagination, PaginationBinding, PaginationSummary,
    Popover, PopoverTrigger, Progress, ProgressShape, ProgressValue, RadioGroup, RadioOption,
    RadioSelection, ReorderEvent, ReorderHandle, ReorderRowContext, ReorderState, ReorderableList,
    ResizeLimits, RippleTrigger, ScrollArea, ScrollAreaAxis, ScrollbarMode, ScrollbarVisibility,
    SearchBar, Segment, Segmented, Select, SelectAction, SelectOption, SelectionArea,
    SelectionValue, ShortcutHint, Skeleton, SkeletonAnimation, SkeletonShape, Slider, SliderRange,
    SplitAxis, SplitButton, SplitPane, SplitSizing, Switch, SwitchContent, Tab, TabDetachOutcome,
    TabDetachRequest, TabExternalHover, TabItem, TabStrip, TabStripClosePolicy, TabStripHandle,
    TabStripRenderState, Table, TableAction, TableAlign, TableCellContext, TableCellRenderState,
    TableColumn, TableColumns, TableContextMenuEvent, TableHeaderContext, TableRow, TableRows,
    TableSelectionMode, TableSort, TableSortDirection, Tabs, Tag, TagSuggestion, TagSuggestions,
    TagsInput, TagsInputError, TagsInputOptions, TagsInputState, TextArea, TextAreaResize,
    TextInput, TextInputMode, TextView, ThemedScrollbar, TitleAlignment, TitleBar,
    TitleBarPlatform, TitleBarWindowControls, Toast, ToastHandle, ToastHost, ToastId, ToastKind,
    ToastPlacement, ToolbarItem, Tooltip, TooltipHandle, TooltipSide, TreeCheckMode,
    TreeContextMenuEvent, TreeDropEvent, TreeDropPosition, TreeNode, TreeNodes, TreeRowContext,
    TreeRowRenderState, TreeSelectionMode, TreeView, TreeViewAction, ValueBinding, Weekday,
    YearCalendar, YearMonth, ZoomSnapshot, ZoomState, ZoomView, apply_reorder, apply_tree_drop,
    format_badge_content, format_hex_color, format_hsl_color, format_hsv_color, format_rgb_color,
    key_context, parse_hex_color, sheet_gesture_exclusion,
};
pub use icon::{BuiltinIcon, IconContext, IconSource, WidgetIcons, provide_icons, resolve_icons};
pub use interaction::{
    Adjustable, Interactive, Pressable, RovingFocus, RovingItem, RovingOrientation,
};
pub use jiff;
pub use scrollbar::{
    Scrollbar, ScrollbarPaintState, ScrollbarThumbStyle, horizontal_scrollbar, scrollbar,
};
pub use solor::{Checked, TextRangeFragment, TextSelectionHandle, TextSelectionSnapshot};
pub use style::{ControlSize, FieldChrome, LabelPlacement, RippleMode};

/// Convenient imports for building themed and customizable widgets.
pub mod prelude {
    pub use crate::appearance::{
        AccordionItemStyle, AccordionSpec, AccordionStyle, AlertSpec, AlertStyle, AppBarSpec,
        AppBarState, AppBarStyle, AvatarSpec, AvatarStyle, BadgeSpec, BadgeStyle, BottomSheetSpec,
        BottomSheetStyle, BreadcrumbItemState, BreadcrumbItemStyle, BreadcrumbSpec,
        BreadcrumbStyle, ButtonGroupChrome, ButtonGroupItemStyle, ButtonGroupSlot, ButtonGroupSpec,
        ButtonGroupState, ButtonSpec, ButtonState, ButtonStyle, CalendarSpec, CalendarStyle,
        CardSpec, CardState, CardStyle, CheckboxSpec, CheckboxState, CheckboxStyle,
        ColorPickerSpec, ColorPickerStyle, ColorPickerTriggerState, ColorPickerTriggerStyle,
        ComboboxOptionState, ComboboxOptionStyle, ComboboxSpec, ComboboxStyle, CommandItemState,
        CommandItemStyle, CommandPaletteSpec, CommandPaletteStyle, DatePickerSpec, DatePickerState,
        DatePickerStyle, DialogSpec, DialogStyle, DisclosureSpec, DisclosureState, DisclosureStyle,
        DividerSpec, DividerStyle, DrawerSpec, DrawerStyle, EmptyStateSpec, EmptyStateStyle,
        FloatingToolbarItemStyle, FloatingToolbarStyle, FocusRingStyle, InputSpec, InputState,
        InputStyle, ListItemSpec, ListItemState, ListItemStyle, MenuItemState, MenuItemStyle,
        MenuSpec, MenuStyle, NavigationBarItemStyle, NavigationBarStyle, NavigationItemState,
        NavigationRailItemStyle, NavigationRailStyle, NumberInputSpec, NumberInputState,
        NumberInputStyle, PaginationItemKind, PaginationItemState, PaginationItemStyle,
        PaginationSpec, PaginationStyle, PopoverSpec, PopoverStyle, ProgressSpec, ProgressState,
        ProgressStyle, RadioSpec, RadioState, RadioStyle, ReorderRowState, ReorderableListSpec,
        ReorderableListStyle, ScrollAreaSpec, ScrollAreaStyle, SegmentItemStyle, SegmentState,
        SegmentedSpec, SegmentedStyle, SelectOptionState, SelectOptionStyle, SelectPopupStyle,
        SelectSpec, SelectTriggerState, SelectTriggerStyle, SkeletonSpec, SkeletonStyle,
        SliderSpec, SliderState, SliderStyle, SplitPaneSpec, SplitPaneStyle, SwitchSpec,
        SwitchState, SwitchStyle, TabItemState, TabItemStyle, TabStripButtonPaint, TabStripSpec,
        TabStripStyle, TabStripTabPaint, TableCheckboxState, TableCheckboxStyle,
        TableHeaderCellStyle, TableHeaderState, TableRowState, TableRowStyle, TableSpec,
        TableStyle, TabsSpec, TabsStyle, TagChipState, TagChipStyle, TagSpec, TagState, TagStyle,
        TagSuggestionState, TagSuggestionStyle, TagsInputFrameState, TagsInputSpec, TagsInputStyle,
        ThemeMode, ThemePalette, TitleBarButtonStyle, TitleBarSpec, TitleBarStyle, ToastSpec,
        ToastStyle, TooltipSpec, TooltipStyle, TreeCheckboxState, TreeCheckboxStyle, TreeRowState,
        TreeRowStyle, TreeViewSpec, TreeViewStyle, UnstyledTheme, WidgetTheme, WidgetThemeRuntime,
        WidgetThemeState, YearCalendarSpec, YearCalendarStyle, ZoomViewSpec, ZoomViewStyle,
        color_mix, color_with_alpha, provide_widget_theme, provide_window_insets,
        resolve_widget_theme, resolve_window_insets,
    };
    pub use crate::components::{
        Accordion, AccordionItem, AccordionMode, Alert, AlertDialog, AlertKind, AlphaSlider,
        AppBar, Avatar, AvatarGroup, AvatarShape, AvatarStatus, Badge, BadgeContent, BadgeCorner,
        BadgeHandle, Badged, BottomSheet, Breadcrumb, BreadcrumbItem, BreadcrumbItems,
        BreadcrumbSeparator, Button, ButtonGroup, ButtonGroupItem, Calendar, CalendarDate,
        CalendarDayLabel, CalendarLocale, CalendarPanelView, CalendarSelection,
        CalendarSelectionMode, CalendarState, Card, Checkbox, CheckedBinding, ChevronPlacement,
        ColorPicker, ColorPickerEvent, ColorPickerState, ColorPickerTrigger, Combobox,
        ComboboxAction, ComboboxOption, ComboboxOptions, CommandItem, CommandPalette,
        CommandPaletteAction, ContextMenu, DatePicker, DateRange, Dialog, Disclosure, Divider,
        DividerLabelAlign, DividerOrientation, Drawer, DrawerSide, DropdownMenu, EmptyState,
        FeedbackLayer, FeedbackSpec, FloatingToolbar, Hsva, InputSlot, InputValidation,
        IntoBadgeContent, IntoBadgeCount, IntoBreadcrumbItems, IntoCheckedProperty,
        IntoComboboxOptions, IntoCommandItems, IntoProgressValue, IntoRadioSelection,
        IntoSelectionValue, IntoTableColumns, IntoTableRows, IntoTagSuggestions, IntoTreeNodes,
        IntoValueBinding, InvalidSliderRange, LazyFeedback, ListItem, MenuAction, MenuItem,
        MenuTrigger, NavigationBar, NavigationBarItem, NavigationRail, NavigationRailItem,
        NumberInput, NumberInputAction, NumberStepperStyle, Pagination, PaginationBinding,
        PaginationSummary, Popover, PopoverTrigger, Progress, ProgressShape, ProgressValue,
        RadioGroup, RadioOption, RadioSelection, ReorderEvent, ReorderHandle, ReorderRowContext,
        ReorderState, ReorderableList, ResizeLimits, RippleTrigger, ScrollArea, ScrollAreaAxis,
        ScrollbarMode, ScrollbarVisibility, SearchBar, Segment, Segmented, Select, SelectAction,
        SelectOption, SelectionArea, SelectionValue, ShortcutHint, Skeleton, SkeletonAnimation,
        SkeletonShape, Slider, SliderRange, SplitAxis, SplitButton, SplitPane, SplitSizing, Switch,
        SwitchContent, Tab, TabDetachOutcome, TabDetachRequest, TabExternalHover, TabItem,
        TabStrip, TabStripClosePolicy, TabStripHandle, TabStripRenderState, Table, TableAction,
        TableAlign, TableCellContext, TableCellRenderState, TableColumn, TableColumns,
        TableContextMenuEvent, TableHeaderContext, TableRow, TableRows, TableSelectionMode,
        TableSort, TableSortDirection, Tabs, Tag, TagSuggestion, TagSuggestions, TagsInput,
        TagsInputError, TagsInputOptions, TagsInputState, TextArea, TextAreaResize, TextInput,
        TextInputMode, TextView, ThemedScrollbar, TitleAlignment, TitleBar, TitleBarPlatform,
        TitleBarWindowControls, Toast, ToastHandle, ToastHost, ToastId, ToastKind, ToastPlacement,
        ToolbarItem, Tooltip, TooltipHandle, TooltipSide, TreeCheckMode, TreeContextMenuEvent,
        TreeDropEvent, TreeDropPosition, TreeNode, TreeNodes, TreeRowContext, TreeRowRenderState,
        TreeSelectionMode, TreeView, TreeViewAction, ValueBinding, Weekday, YearCalendar,
        YearMonth, ZoomSnapshot, ZoomState, ZoomView, apply_reorder, apply_tree_drop,
        format_badge_content, format_hex_color, format_hsl_color, format_hsv_color,
        format_rgb_color, key_context, parse_hex_color, sheet_gesture_exclusion,
    };
    pub use crate::icon::{
        BuiltinIcon, IconContext, IconSource, WidgetIcons, provide_icons, resolve_icons,
    };
    pub use crate::interaction::{
        Adjustable, Interactive, Pressable, RovingFocus, RovingItem, RovingOrientation,
    };
    pub use crate::scrollbar::{
        Scrollbar, ScrollbarPaintState, ScrollbarThumbStyle, horizontal_scrollbar, scrollbar,
    };
    pub use crate::style::{ControlSize, FieldChrome, LabelPlacement, RippleMode};
    pub use solor::{Checked, TextRangeFragment, TextSelectionHandle, TextSelectionSnapshot};
}
