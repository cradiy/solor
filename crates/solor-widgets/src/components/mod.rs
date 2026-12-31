//! Interactive styled UI components built on Solor primitives.

pub mod accordion;
pub mod action_button;
pub mod alert;
pub mod app_bar;
pub mod avatar;
pub mod badge;
pub mod bottom_sheet;
pub mod breadcrumb;
pub mod button;
pub mod button_group;
pub mod calendar;
pub mod card;
pub mod chart;
pub mod checkbox;
pub mod color_picker;
pub mod combobox;
pub mod command_palette;
pub mod counter;
pub mod date_reel;
pub mod dialog;
pub mod divider;
pub mod drawer;
pub mod empty_state;
pub mod floating_toolbar;
pub mod input;
pub mod interaction;
pub mod list_item;
pub mod menu;
pub mod navigation_bar;
pub mod navigation_rail;
pub mod number_input;
pub mod page_curl_view;
pub mod page_flip_view;
pub mod pagination;
pub(crate) mod picker;
pub mod popover;
pub mod progress;
pub mod radio;
pub mod reorderable_list;
pub mod scroll_area;
pub mod search_bar;
pub mod segmented;
pub mod select;
mod shared;
pub mod skeleton;
pub mod slide_to_confirm;
pub mod slider;
pub mod split_pane;
pub mod switch;
pub mod tab_strip;
pub mod table;
pub mod tabs;
pub mod tag;
pub mod tags_input;
pub mod text_view;
pub mod title_bar;
pub mod toast;
pub mod tooltip;
pub mod tree_view;
pub mod zoom_view;

pub use accordion::{Accordion, AccordionItem, AccordionMode, ChevronPlacement, Disclosure};
pub use action_button::ActionButton;
pub use alert::{Alert, AlertKind};
pub use app_bar::AppBar;
pub use avatar::{Avatar, AvatarGroup, AvatarShape, AvatarStatus};
pub use badge::{
    Badge, BadgeContent, BadgeCorner, BadgeHandle, Badged, IntoBadgeContent, IntoBadgeCount,
    format_badge_content,
};
pub use bottom_sheet::{BottomSheet, sheet_gesture_exclusion};
pub use breadcrumb::{
    Breadcrumb, BreadcrumbItem, BreadcrumbItems, BreadcrumbSeparator, IntoBreadcrumbItems,
};
pub use button::Button;
pub use button_group::{ButtonGroup, ButtonGroupItem, SplitButton};
pub use calendar::{
    Calendar, CalendarDate, CalendarDayLabel, CalendarLocale, CalendarPanelView, CalendarSelection,
    CalendarSelectionMode, CalendarState, DatePicker, DateRange, Weekday, YearCalendar, YearMonth,
};
pub use card::Card;
pub use chart::{
    AreaChart, AreaStackMode, AxisScaleKind, BandScale, BarCategories, BarChart, BarLayout,
    BarOrientation, BarSeries, BarValues, ChartAxisConfig, ChartDataSource, ChartGridConfig,
    ChartHit, ChartHitEntry, ChartLayerPainter, ChartLegendItem, ChartLegendPosition,
    ChartLegendRenderer, ChartPaintArea, ChartPoint, ChartReadContext, ChartReferenceLine,
    ChartSeries, ChartSeriesVisibility, ChartStream, ChartTooltipRenderer, ChartViewport,
    ChartViewportState, ChartYAxis, CurveMode, DonutChart, LineChart, LinearScale, NumericDomain,
    NumericScale, PieChart, PieHit, PieSlice, PointScale, ReferenceAxis, ScatterChart,
    ScatterDataSource, ScatterMarkerShape, ScatterPoint, ScatterSeries, Sparkline, SparklineData,
    SparklineHit, SparklineKind, axis_ticks, build_polyline_points, format_tick_value, log_ticks,
    lttb_downsample, nice_ticks, split_finite_runs, visible_slice_indices,
};
pub use checkbox::{Checkbox, CheckedBinding, IntoCheckedProperty};
pub use color_picker::{
    AlphaSlider, ColorPicker, ColorPickerEvent, ColorPickerState, ColorPickerTrigger, Hsva,
    format_hex_color, format_hsl_color, format_hsv_color, format_rgb_color, parse_hex_color,
};
pub use combobox::{
    Combobox, ComboboxAction, ComboboxOption, ComboboxOptions, IntoComboboxOptions,
};
pub use command_palette::{CommandItem, CommandPalette, CommandPaletteAction, IntoCommandItems};
pub use counter::Counter;
pub use date_reel::{DateReel, DateReelLabels, DateReelMode, DateReelValue};
pub use dialog::{AlertDialog, Dialog};
pub use divider::{Divider, DividerLabelAlign, DividerOrientation};
pub use drawer::{Drawer, DrawerSide};
pub use empty_state::EmptyState;
pub use floating_toolbar::{FloatingToolbar, ToolbarItem};
pub use input::{
    InputSlot, InputValidation, ResizeLimits, TextArea, TextAreaResize, TextInput, TextInputMode,
};
pub use interaction::{FeedbackLayer, FeedbackSpec, LazyFeedback, RippleTrigger};
pub use list_item::ListItem;
pub use menu::{ContextMenu, DropdownMenu, MenuAction, MenuItem, MenuTrigger};
pub use navigation_bar::{NavigationBar, NavigationBarItem};
pub use navigation_rail::{NavigationRail, NavigationRailItem};
pub use number_input::{NumberInput, NumberInputAction, NumberInputHandle, NumberStepperStyle};
pub use page_curl_view::{
    PageCurlBack, PageCurlController, PageCurlDirection, PageCurlLayout, PageCurlProp, PageCurlView,
};
pub use page_flip_view::{
    PageFlipAxis, PageFlipController, PageFlipDirection, PageFlipProp, PageFlipView,
};
pub use pagination::{Pagination, PaginationBinding, PaginationSummary};
pub use popover::{Popover, PopoverTrigger};
pub use progress::{IntoProgressValue, Progress, ProgressShape, ProgressValue};
pub use radio::{IntoRadioSelection, RadioGroup, RadioOption, RadioSelection};
pub use reorderable_list::{
    ReorderEvent, ReorderHandle, ReorderRowContext, ReorderState, ReorderableList, apply_reorder,
};
pub use scroll_area::{
    ScrollArea, ScrollAreaAxis, ScrollbarMode, ScrollbarVisibility, ThemedScrollbar,
};
pub use search_bar::SearchBar;
pub use segmented::{Segment, Segmented};
pub use select::{Select, SelectAction, SelectOption};
pub use shared::{
    IntoSelectionValue, IntoValueBinding, SelectionValue, ShortcutHint, ValueBinding, key_context,
};
pub use skeleton::{Skeleton, SkeletonAnimation, SkeletonShape};
pub use slide_to_confirm::SlideToConfirm;
pub use slider::{InvalidSliderRange, Slider, SliderRange};
pub use split_pane::{SplitAxis, SplitPane, SplitSizing};
pub use switch::{Switch, SwitchContent};
pub use tab_strip::{
    IntoTabItems, TabDetachOutcome, TabDetachRequest, TabExternalHover, TabItem, TabItems,
    TabStrip, TabStripClosePolicy, TabStripHandle, TabStripRenderState,
};
pub use table::{
    IntoTableColumns, IntoTableRows, Table, TableAction, TableAlign, TableCellContext,
    TableCellRenderState, TableColumn, TableColumns, TableContextMenuEvent, TableHeaderContext,
    TableRow, TableRows, TableSelectionMode, TableSort, TableSortDirection,
};
pub use tabs::{Tab, Tabs};
pub use tag::Tag;
pub use tags_input::{
    IntoTagSuggestions, TagSuggestion, TagSuggestions, TagsInput, TagsInputError, TagsInputOptions,
    TagsInputState,
};
pub use text_view::{SelectionArea, TextView};
pub use title_bar::{
    TitleAlignment, TitleBar, TitleBarPlatform, TitleBarWindowControls, window_frame_signals,
};
pub use toast::{Toast, ToastHandle, ToastHost, ToastId, ToastKind, ToastPlacement};
pub use tooltip::{Tooltip, TooltipHandle, TooltipSide};
pub use tree_view::{
    IntoTreeNodes, TreeCheckMode, TreeContextMenuEvent, TreeDropEvent, TreeDropPosition, TreeNode,
    TreeNodes, TreeRowContext, TreeRowRenderState, TreeSelectionMode, TreeView, TreeViewAction,
    apply_tree_drop,
};
pub use zoom_view::{ZoomSnapshot, ZoomState, ZoomView};
