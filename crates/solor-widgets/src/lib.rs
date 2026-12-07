//! Themeable, highly customizable widgets for Solor.

pub mod components;
pub mod icon;
pub mod style;
pub mod theme;

pub use components::{
    Accordion, AccordionItem, AccordionMode, AccordionPart, AlertDialog, Badge, BadgeContent,
    BadgeCorner, BadgeHandle, BadgePart, Badged, Breadcrumb, BreadcrumbItem, BreadcrumbItems,
    BreadcrumbPart, BreadcrumbSeparator, Button, ButtonPart, Checkbox, CheckboxPart,
    ChevronPlacement, Combobox, ComboboxAction, ComboboxOption, ComboboxOptions, ComboboxPart,
    CommandItem, CommandPalette, CommandPaletteAction, CommandPalettePart, ContextMenu, Dialog,
    DialogPart, Disclosure, DisclosurePart, Divider, DividerLabelAlign, DividerOrientation,
    DividerPart, Drawer, DrawerPart, DrawerSide, DropdownMenu, InputPart, InputSlot,
    InputValidation, IntoBadgeContent, IntoBadgeCount, IntoBreadcrumbItems, IntoCheckedProperty,
    IntoComboboxOptions, IntoCommandItems, IntoProgressValue, IntoRadioSelection,
    IntoSelectionValue, IntoTreeNodes, InvalidSliderRange, MenuAction, MenuItem, MenuPart,
    MenuTrigger, NumberInput, NumberInputAction, NumberInputPart, NumberStepperStyle, Popover,
    PopoverPart, PopoverTrigger, Progress, ProgressPart, ProgressShape, ProgressValue, RadioGroup,
    RadioOption, RadioPart, RadioSelection, ResizeLimits, ScrollArea, ScrollAreaAxis,
    ScrollAreaPart, ScrollbarMode, ScrollbarVisibility, Segment, Segmented, SegmentedPart, Select,
    SelectAction, SelectOption, SelectPart, SelectionValue, ShortcutHint, Slider, SliderPart,
    SliderRange, SplitAxis, SplitPane, SplitPanePart, SplitSizing, Switch, SwitchContent,
    SwitchPart, Tab, TabDetachOutcome, TabDetachRequest, TabExternalHover, TabItem, TabStrip,
    TabStripClosePolicy, TabStripHandle, TabStripPart, TabStripRenderState, Tabs, TabsPart, Tag,
    TagPart, TextArea, TextAreaResize, TextInput, TextInputMode, ThemedScrollbar, TitleAlignment,
    TitleBar, TitleBarPart, TitleBarPlatform, TitleBarWindowControls, Toast, ToastHandle,
    ToastHost, ToastId, ToastKind, ToastPart, ToastPlacement, Tooltip, TooltipHandle, TooltipPart,
    TooltipSide, TreeCheckMode, TreeContextMenuEvent, TreeDropEvent, TreeDropPosition, TreeNode,
    TreeNodes, TreeRowContext, TreeRowRenderState, TreeSelectionMode, TreeView, TreeViewAction,
    TreeViewPart, apply_tree_drop, format_badge_content, key_context,
};
pub use icon::{BuiltinIcon, IconContext, IconSource, WidgetIcons, provide_icons, resolve_icons};
pub use solor::Checked;
pub use style::{
    BorderMotion, ComponentStyles, IntoStyleShadows, Material, MaterialMode, Part, Recipe, State,
    StateSelector, StyleGradient, StylePatch, StyleShadow, StyleValue, Token, WidgetStyled,
    default_styles,
};
pub use theme::{
    ControlSize, ModeValues, ResolveContext, StyleError, StyleSet, Theme, ThemeConfig,
    ThemeRuntime, ThemeScope, ThemeStore, TokenDefinition, default_theme, provide_scope,
    provide_theme,
};

/// Convenient imports for building themed and customizable widgets.
pub mod prelude {
    pub use crate::components::{
        Accordion, AccordionItem, AccordionMode, AccordionPart, AlertDialog, Badge, BadgeContent,
        BadgeCorner, BadgeHandle, BadgePart, Badged, Breadcrumb, BreadcrumbItem, BreadcrumbItems,
        BreadcrumbPart, BreadcrumbSeparator, Button, ButtonPart, Checkbox, CheckboxPart,
        ChevronPlacement, Combobox, ComboboxAction, ComboboxOption, ComboboxOptions, ComboboxPart,
        CommandItem, CommandPalette, CommandPaletteAction, CommandPalettePart, ContextMenu, Dialog,
        DialogPart, Disclosure, DisclosurePart, Divider, DividerLabelAlign, DividerOrientation,
        DividerPart, Drawer, DrawerPart, DrawerSide, DropdownMenu, InputPart, InputSlot,
        InputValidation, IntoBadgeContent, IntoBadgeCount, IntoBreadcrumbItems,
        IntoCheckedProperty, IntoComboboxOptions, IntoCommandItems, IntoProgressValue,
        IntoRadioSelection, IntoSelectionValue, IntoTreeNodes, InvalidSliderRange, MenuAction,
        MenuItem, MenuPart, MenuTrigger, NumberInput, NumberInputAction, NumberInputPart,
        NumberStepperStyle, Popover, PopoverPart, PopoverTrigger, Progress, ProgressPart,
        ProgressShape, ProgressValue, RadioGroup, RadioOption, RadioPart, RadioSelection,
        ResizeLimits, ScrollArea, ScrollAreaAxis, ScrollAreaPart, ScrollbarMode,
        ScrollbarVisibility, Segment, Segmented, SegmentedPart, Select, SelectAction, SelectOption,
        SelectPart, SelectionValue, ShortcutHint, Slider, SliderPart, SliderRange, SplitAxis,
        SplitPane, SplitPanePart, SplitSizing, Switch, SwitchContent, SwitchPart, Tab,
        TabDetachOutcome, TabDetachRequest, TabExternalHover, TabItem, TabStrip,
        TabStripClosePolicy, TabStripHandle, TabStripPart, TabStripRenderState, Tabs, TabsPart,
        Tag, TagPart, TextArea, TextAreaResize, TextInput, TextInputMode, ThemedScrollbar,
        TitleAlignment, TitleBar, TitleBarPart, TitleBarPlatform, TitleBarWindowControls, Toast,
        ToastHandle, ToastHost, ToastId, ToastKind, ToastPart, ToastPlacement, Tooltip,
        TooltipHandle, TooltipPart, TooltipSide, TreeCheckMode, TreeContextMenuEvent,
        TreeDropEvent, TreeDropPosition, TreeNode, TreeNodes, TreeRowContext, TreeRowRenderState,
        TreeSelectionMode, TreeView, TreeViewAction, TreeViewPart, apply_tree_drop,
        format_badge_content, key_context,
    };
    pub use crate::icon::{
        BuiltinIcon, IconContext, IconSource, WidgetIcons, provide_icons, resolve_icons,
    };
    pub use crate::style::{
        BorderMotion, IntoStyleShadows, Material, MaterialMode, Part, State, StyleGradient,
        StylePatch, StyleShadow, StyleValue, Token, WidgetStyled, default_styles,
    };
    pub use crate::theme::{
        ControlSize, ModeValues, StyleError, StyleSet, Theme, ThemeConfig, ThemeRuntime,
        ThemeScope, ThemeStore, TokenDefinition, default_theme, provide_scope, provide_theme,
    };
    pub use solor::Checked;
}
