//! Neutral, conventional theme pack implementing [`solor_widgets::WidgetTheme`].
//!
//! Provides light and dark modes with zero heap-allocated token/recipe tables and direct
//! palette customization via [`NeutralTheme::with_palette`].
use std::{rc::Rc, time::Duration};

use solor::{
    Checked, Edges, Fill, Length, Pixels, Rgba, percent, px, rgb, rgba,
    style::{BorderStyle, BoxShadow, Corners, Cursor, Transform},
};
use solor_widgets::{
    AccordionItemStyle, AccordionSpec, AccordionStyle, AlertKind, AlertSpec, AlertStyle,
    AppBarSpec, AppBarState, AppBarStyle, AvatarShape, AvatarSpec, AvatarStyle, BadgeSpec,
    BadgeStyle, BottomSheetSpec, BottomSheetStyle, BreadcrumbItemState, BreadcrumbItemStyle,
    BreadcrumbSpec, BreadcrumbStyle, ButtonGroupChrome, ButtonGroupItemStyle, ButtonGroupSlot,
    ButtonGroupSpec, ButtonGroupState, ButtonSpec, ButtonState, ButtonStyle, CalendarSpec,
    CalendarStyle, CardSpec, CardState, CardStyle, ChartSpec, ChartStyle, CheckboxSpec,
    CheckboxState, CheckboxStyle, ColorPickerSpec, ColorPickerStyle, ColorPickerTriggerState,
    ColorPickerTriggerStyle, ComboboxOptionState, ComboboxOptionStyle, ComboboxSpec, ComboboxStyle,
    CommandItemState, CommandItemStyle, CommandPaletteSpec, CommandPaletteStyle, ControlSize,
    DatePickerSpec, DatePickerState, DatePickerStyle, DialogSpec, DialogStyle, DisclosureSpec,
    DisclosureState, DisclosureStyle, DividerSpec, DividerStyle, DrawerSide, DrawerSpec,
    DrawerStyle, EmptyStateSpec, EmptyStateStyle, FeedbackSpec, FieldChrome,
    FloatingToolbarItemStyle, FloatingToolbarStyle, FocusRingStyle, InputSpec, InputState,
    InputStyle, LabelPlacement, ListItemSpec, ListItemState, ListItemStyle, MenuItemState,
    MenuItemStyle, MenuOpeningMode, MenuSpec, MenuStyle, NavigationBarItemStyle,
    NavigationBarStyle, NavigationItemState, NavigationRailItemStyle, NavigationRailStyle,
    NumberInputSpec, NumberInputState, NumberInputStyle, PaginationItemKind, PaginationItemState,
    PaginationItemStyle, PaginationSpec, PaginationStyle, PopoverSpec, PopoverStyle, ProgressShape,
    ProgressSpec, ProgressState, ProgressStyle, RadioSpec, RadioState, RadioStyle, ReorderRowState,
    ReorderableListSpec, ReorderableListStyle, ScrollAreaSpec, ScrollAreaStyle, SegmentItemStyle,
    SegmentState, SegmentedSpec, SegmentedStyle, SelectOptionState, SelectOptionStyle,
    SelectPopupStyle, SelectSpec, SelectTriggerState, SelectTriggerStyle, SkeletonSpec,
    SkeletonStyle, SliderSpec, SliderState, SliderStyle, SplitPaneSpec, SplitPaneStyle, SwitchSpec,
    SwitchState, SwitchStyle, TabItemState, TabItemStyle, TabStripButtonPaint, TabStripSpec,
    TabStripStyle, TabStripTabPaint, TableCheckboxState, TableCheckboxStyle, TableHeaderCellStyle,
    TableHeaderState, TableRowState, TableRowStyle, TableSpec, TableStyle, TabsSpec, TabsStyle,
    TagChipState, TagChipStyle, TagSpec, TagState, TagStyle, TagSuggestionState,
    TagSuggestionStyle, TagsInputFrameState, TagsInputSpec, TagsInputStyle, ThemeMode,
    ThemePalette, TitleBarButtonStyle, TitleBarPlatform, TitleBarSpec, TitleBarStyle, ToastKind,
    ToastSpec, ToastStyle, TooltipSpec, TooltipStyle, TreeCheckboxState, TreeCheckboxStyle,
    TreeRowState, TreeRowStyle, TreeViewSpec, TreeViewStyle, WidgetTheme, YearCalendarSpec,
    YearCalendarStyle, ZoomViewSpec, ZoomViewStyle, color_mix, color_with_alpha,
};

const TRANSPARENT: Rgba = Rgba::new(0, 0, 0, 0);

/// Complete color palette backing [`NeutralTheme`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NeutralPalette {
    /// Root canvas background.
    pub canvas: Rgba,
    /// Primary content surface.
    pub surface: Rgba,
    /// Raised card/popover surface.
    pub surface_raised: Rgba,
    /// Muted tonal container surface.
    pub muted_surface: Rgba,
    /// Disabled surface fill.
    pub surface_disabled: Rgba,
    /// Sunken surface fill.
    pub surface_sunken: Rgba,
    /// High-contrast knob/handle surface.
    pub surface_contrast: Rgba,
    /// Hover surface fill.
    pub fill_hover: Rgba,
    /// Pressed surface fill.
    pub fill_pressed: Rgba,
    /// Disabled active fill.
    pub fill_disabled: Rgba,
    /// Primary text ink.
    pub foreground: Rgba,
    /// Secondary text ink.
    pub foreground_secondary: Rgba,
    /// Muted / placeholder text ink.
    pub foreground_muted: Rgba,
    /// Disabled text ink.
    pub foreground_disabled: Rgba,
    /// Standard border color.
    pub edge: Rgba,
    /// Subtle hairline border / divider color.
    pub edge_subtle: Rgba,
    /// Emphasized border color (hover / control outlines).
    pub edge_strong: Rgba,
    /// Primary action fill.
    pub primary: Rgba,
    /// Primary action hover fill.
    pub primary_hover: Rgba,
    /// Primary action pressed fill.
    pub primary_pressed: Rgba,
    /// Tonal primary surface fill.
    pub primary_subtle: Rgba,
    /// Primary foreground ink on tonal surfaces and links.
    pub primary_foreground: Rgba,
    /// Primary accent border.
    pub primary_edge: Rgba,
    /// Ink over `primary`.
    pub on_primary: Rgba,
    /// Secondary accent color.
    pub accent: Rgba,
    /// Ink over `accent`.
    pub on_accent: Rgba,
    /// Success semantic color.
    pub success: Rgba,
    /// Warning semantic color.
    pub warning: Rgba,
    /// Error / destructive action fill.
    pub error: Rgba,
    /// Error hover fill.
    pub error_hover: Rgba,
    /// Error pressed fill.
    pub error_pressed: Rgba,
    /// Ink over `error`.
    pub on_error: Rgba,
    /// Keyboard focus ring color.
    pub focus: Rgba,
    /// Modal scrim color.
    pub scrim: Rgba,
    /// Ambient shadow tint.
    pub shadow: Rgba,
}

impl NeutralPalette {
    /// Conventional light Neutral palette.
    pub const fn light() -> Self {
        Self {
            canvas: rgb(0xf5f6f8),
            surface: rgb(0xffffff),
            surface_raised: rgb(0xffffff),
            muted_surface: rgb(0xf0f0f0),
            surface_disabled: rgb(0xf0f0f0),
            surface_sunken: rgb(0xe9ecf1),
            surface_contrast: rgb(0xf8f9fb),
            fill_hover: rgb(0xe9ecf1),
            fill_pressed: rgb(0xdce1e8),
            fill_disabled: rgb(0xaeb5bf),
            foreground: rgb(0x202126),
            foreground_secondary: rgb(0x505866),
            foreground_muted: rgb(0x626c7b),
            foreground_disabled: rgb(0x929292),
            edge: rgb(0xd9d9d9),
            edge_subtle: rgb(0xe7e9ee),
            edge_strong: rgb(0x8893a3),
            primary: rgb(0x1677ff),
            primary_hover: rgb(0x4096ff),
            primary_pressed: rgb(0x0958d9),
            primary_subtle: rgb(0xeaf3ff),
            primary_foreground: rgb(0x0958d9),
            primary_edge: rgb(0x91caff),
            on_primary: rgb(0xffffff),
            accent: rgb(0x6d28d9),
            on_accent: rgb(0xffffff),
            success: rgb(0x237a40),
            warning: rgb(0xfbbf24),
            error: rgb(0xb91c1c),
            error_hover: rgb(0x991b1b),
            error_pressed: rgb(0x7f1d1d),
            on_error: rgb(0xffffff),
            focus: rgb(0x2866c7),
            scrim: rgba(0x10182866),
            shadow: rgba(0x10182824),
        }
    }

    /// Conventional dark Neutral palette.
    pub const fn dark() -> Self {
        Self {
            canvas: rgb(0x16181c),
            surface: rgb(0x25272b),
            surface_raised: rgb(0x2e3137),
            muted_surface: rgb(0x303030),
            surface_disabled: rgb(0x303030),
            surface_sunken: rgb(0x101216),
            surface_contrast: rgb(0xdfe3e9),
            fill_hover: rgb(0x343840),
            fill_pressed: rgb(0x414650),
            fill_disabled: rgb(0x737e8d),
            foreground: rgb(0xf1f2f4),
            foreground_secondary: rgb(0xb8c0cc),
            foreground_muted: rgb(0x99a3b3),
            foreground_disabled: rgb(0x777777),
            edge: rgb(0x494f5c),
            edge_subtle: rgb(0x3d424d),
            edge_strong: rgb(0x8290a4),
            primary: rgb(0x1668dc),
            primary_hover: rgb(0x3c89e8),
            primary_pressed: rgb(0x1554ad),
            primary_subtle: rgb(0x162e4c),
            primary_foreground: rgb(0x91caff),
            primary_edge: rgb(0x285994),
            on_primary: rgb(0xffffff),
            accent: rgb(0x7c3aed),
            on_accent: rgb(0xffffff),
            success: rgb(0x4ade80),
            warning: rgb(0xfbbf24),
            error: rgb(0xf87171),
            error_hover: rgb(0xfca5a5),
            error_pressed: rgb(0xef4444),
            on_error: rgb(0x450a0a),
            focus: rgb(0x8cb7ff),
            scrim: rgba(0x00000099),
            shadow: rgba(0x00000073),
        }
    }

    /// Returns the Neutral palette matching `mode`.
    pub const fn for_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Light => Self::light(),
            ThemeMode::Dark => Self::dark(),
        }
    }

    /// Converts this palette into [`ThemePalette`].
    pub const fn to_theme_palette(&self) -> ThemePalette {
        ThemePalette {
            canvas: self.canvas,
            surface: self.surface,
            surface_raised: self.surface_raised,
            surface_sunken: self.surface_sunken,
            foreground: self.foreground,
            foreground_secondary: self.foreground_secondary,
            foreground_muted: self.foreground_muted,
            foreground_disabled: self.foreground_disabled,
            border: self.edge,
            border_strong: self.edge_strong,
            divider: self.edge_subtle,
            primary: self.primary,
            on_primary: self.on_primary,
            primary_subtle: self.primary_subtle,
            accent: self.accent,
            on_accent: self.on_accent,
            success: self.success,
            warning: self.warning,
            error: self.error,
            on_error: self.on_error,
            focus_ring: self.focus,
            selection: self.primary_subtle,
            on_selection: self.primary_foreground,
            scrim: self.scrim,
            shadow: self.shadow,
        }
    }
}

/// Clean, conventional Neutral theme implementing [`WidgetTheme`].
#[derive(Clone, Debug, PartialEq)]
pub struct NeutralTheme {
    mode: ThemeMode,
    palette: NeutralPalette,
    control_shadow: Rc<[BoxShadow]>,
    handle_shadow: Rc<[BoxShadow]>,
    card_shadow: Rc<[BoxShadow]>,
    overlay_shadow: Rc<[BoxShadow]>,
    pressed_scale: Rc<[Transform]>,
    empty_shadows: Rc<[BoxShadow]>,
    empty_transforms: Rc<[Transform]>,
}

impl Default for NeutralTheme {
    fn default() -> Self {
        Self::light()
    }
}

impl NeutralTheme {
    /// Creates a light Neutral theme.
    pub fn light() -> Self {
        Self::new(ThemeMode::Light)
    }

    /// Creates a dark Neutral theme.
    pub fn dark() -> Self {
        Self::new(ThemeMode::Dark)
    }

    /// Creates a Neutral theme for the given `mode`.
    pub fn new(mode: ThemeMode) -> Self {
        Self::from_palette(mode, NeutralPalette::for_mode(mode))
    }

    /// Creates a Neutral theme with a custom [`NeutralPalette`].
    pub fn from_palette(mode: ThemeMode, palette: NeutralPalette) -> Self {
        let control_shadow =
            Rc::from([
                BoxShadow::new(px(0.0), px(1.0), color_with_alpha(palette.shadow, 0.55))
                    .blur(px(2.0)),
            ]);
        let handle_shadow =
            Rc::from([
                BoxShadow::new(px(0.0), px(1.0), color_with_alpha(palette.shadow, 0.85))
                    .blur(px(3.0)),
            ]);
        let card_shadow =
            Rc::from([
                BoxShadow::new(px(0.0), px(4.0), color_with_alpha(palette.shadow, 0.9))
                    .blur(px(12.0))
                    .spread(px(-2.0)),
            ]);
        let overlay_shadow = Rc::from([
            BoxShadow::new(px(0.0), px(10.0), color_with_alpha(palette.shadow, 0.95))
                .blur(px(28.0))
                .spread(px(-4.0)),
            BoxShadow::new(px(0.0), px(2.0), color_with_alpha(palette.shadow, 0.55)).blur(px(6.0)),
        ]);
        Self {
            mode,
            palette,
            control_shadow,
            handle_shadow,
            card_shadow,
            overlay_shadow,
            pressed_scale: Rc::from([Transform::Scale(0.985, 0.985)]),
            empty_shadows: Rc::from([]),
            empty_transforms: Rc::from([]),
        }
    }

    /// Customizes the palette in place and rebuilds cached shadow layers.
    pub fn with_palette(self, edit: impl FnOnce(&mut NeutralPalette)) -> Self {
        let mut palette = self.palette;
        edit(&mut palette);
        Self::from_palette(self.mode, palette)
    }

    /// Returns the underlying [`NeutralPalette`].
    pub const fn neutral_palette(&self) -> &NeutralPalette {
        &self.palette
    }
}

fn control_size_metrics(size: ControlSize) -> (Pixels, Pixels, Pixels, Pixels, Pixels) {
    match size {
        ControlSize::Sm => (px(28.0), px(11.0), px(6.0), px(12.5), px(6.0)),
        ControlSize::Md => (px(34.0), px(16.0), px(8.0), px(14.0), px(8.0)),
        ControlSize::Lg => (px(44.0), px(20.0), px(10.0), px(15.5), px(10.0)),
    }
}

impl WidgetTheme for NeutralTheme {
    fn name(&self) -> &str {
        "neutral"
    }

    fn mode(&self) -> ThemeMode {
        self.mode
    }

    fn palette(&self) -> ThemePalette {
        self.palette.to_theme_palette()
    }

    fn button_style(&self, spec: ButtonSpec<'_>, state: ButtonState) -> ButtonStyle {
        let p = &self.palette;
        let (height, pad_x, gap, font_size, radius) = control_size_metrics(spec.size);
        let variant = spec.variant.unwrap_or("secondary");

        let mut border_style = BorderStyle::Solid;
        let mut border_width = px(1.0);
        let mut shadows = Rc::clone(&self.control_shadow);

        let (bg, fg, border_color) = match variant {
            "primary" | "filled" => {
                let bg = if state.disabled {
                    p.primary
                } else if state.pressed || state.selected {
                    p.primary_pressed
                } else if state.hovered {
                    p.primary_hover
                } else {
                    p.primary
                };
                (bg, p.on_primary, TRANSPARENT)
            }
            "destructive" => {
                let bg = if state.disabled {
                    p.error
                } else if state.pressed {
                    p.error_pressed
                } else if state.hovered {
                    p.error_hover
                } else {
                    p.error
                };
                (bg, p.on_error, TRANSPARENT)
            }
            "dashed" => {
                border_style = BorderStyle::Dashed;
                if state.disabled {
                    (p.surface, p.foreground, p.edge)
                } else if state.selected {
                    (p.primary_subtle, p.primary_foreground, p.primary_edge)
                } else if state.pressed {
                    (p.fill_pressed, p.primary_pressed, p.primary_pressed)
                } else if state.hovered {
                    (p.fill_hover, p.primary_hover, p.primary_hover)
                } else {
                    (p.surface, p.foreground, p.edge)
                }
            }
            "text" => {
                shadows = Rc::clone(&self.empty_shadows);
                border_width = px(0.0);
                if state.disabled {
                    (TRANSPARENT, p.foreground, TRANSPARENT)
                } else if state.selected {
                    (p.primary_subtle, p.primary_foreground, TRANSPARENT)
                } else if state.pressed {
                    (
                        color_with_alpha(p.foreground, 0.11),
                        p.foreground,
                        TRANSPARENT,
                    )
                } else if state.hovered {
                    (
                        color_with_alpha(p.foreground, 0.06),
                        p.foreground,
                        TRANSPARENT,
                    )
                } else {
                    (TRANSPARENT, p.foreground, TRANSPARENT)
                }
            }
            "link" => {
                shadows = Rc::clone(&self.empty_shadows);
                border_width = px(0.0);
                let link_fg = if state.disabled {
                    p.primary_foreground
                } else if state.pressed {
                    color_mix(p.primary_foreground, p.foreground, 0.24)
                } else if state.hovered {
                    color_mix(p.primary_foreground, p.foreground, 0.12)
                } else {
                    p.primary_foreground
                };
                (TRANSPARENT, link_fg, TRANSPARENT)
            }
            "tonal" => {
                shadows = Rc::clone(&self.empty_shadows);
                border_width = px(0.0);
                let bg = if state.disabled {
                    p.primary_subtle
                } else if state.pressed {
                    color_mix(p.primary_subtle, p.primary_foreground, 0.12)
                } else if state.hovered {
                    color_mix(p.primary_subtle, p.primary_foreground, 0.06)
                } else {
                    p.primary_subtle
                };
                (bg, p.primary_foreground, TRANSPARENT)
            }
            _ => {
                // "secondary", "outlined", "elevated", etc.
                if state.disabled {
                    (p.surface, p.foreground, p.edge)
                } else if state.selected {
                    (p.primary_subtle, p.primary_foreground, p.primary_edge)
                } else if state.pressed {
                    (p.fill_pressed, p.foreground, p.edge_strong)
                } else if state.hovered {
                    (p.fill_hover, p.foreground, p.edge_strong)
                } else {
                    (p.surface, p.foreground, p.edge)
                }
            }
        };

        if state.disabled {
            shadows = Rc::clone(&self.empty_shadows);
        }

        ButtonStyle {
            width: if spec.full_width {
                percent(100.0)
            } else {
                Length::Auto
            },
            height: height.into(),
            min_width: Length::Auto,
            min_height: Length::Auto,
            padding: Edges {
                top: px(0.0),
                right: pad_x,
                bottom: px(0.0),
                left: pad_x,
            },
            gap,
            radius: Corners::all(radius),
            bg: Fill::Solid(bg),
            backdrop: None,
            border_width,
            border_style,
            border_fill: Fill::Solid(border_color),
            shadows,
            opacity: if state.disabled { 0.45 } else { 1.0 },
            transform: if state.pressed && !state.disabled {
                Rc::clone(&self.pressed_scale)
            } else {
                Rc::clone(&self.empty_transforms)
            },
            focus_ring: if state.focused && !state.disabled {
                FocusRingStyle::solid(p.focus, px(2.0), px(2.0))
            } else {
                FocusRingStyle::NONE
            },
            cursor: if state.disabled {
                Cursor::NotAllowed
            } else {
                Cursor::Pointer
            },
            label_color: fg,
            label_size: font_size,
            label_weight: 500,
            icon_color: fg,
            icon_size: px(16.0),
            feedback: Default::default(),
            shape_transition: None,
        }
    }

    fn card_style(&self, spec: CardSpec<'_>, state: CardState) -> CardStyle {
        let p = &self.palette;
        let variant = spec.variant.unwrap_or("outlined");
        let (mut bg, border_width, mut border_color, shadows) = match variant {
            "elevated" => (
                p.surface_raised,
                px(1.0),
                p.edge_subtle,
                Rc::clone(&self.card_shadow),
            ),
            "filled" => (
                p.muted_surface,
                px(0.0),
                TRANSPARENT,
                Rc::clone(&self.empty_shadows),
            ),
            _ => (p.surface, px(1.0), p.edge, Rc::clone(&self.empty_shadows)),
        };
        if state.interactive && !state.disabled {
            if state.pressed {
                bg = p.fill_pressed;
            } else if state.hovered && border_width > px(0.0) {
                border_color = p.edge_strong;
            }
        }
        CardStyle {
            padding: Edges::all(px(16.0)),
            gap: px(10.0),
            radius: Corners::all(px(12.0)),
            bg: Fill::Solid(bg),
            backdrop: None,
            fg: p.foreground,
            border_width,
            border_style: BorderStyle::Solid,
            border_fill: Fill::Solid(border_color),
            shadows,
            opacity: if state.disabled { 0.5 } else { 1.0 },
            focus_ring: if state.interactive && state.focused && !state.disabled {
                FocusRingStyle::solid(p.focus, px(2.0), px(2.0))
            } else {
                FocusRingStyle::NONE
            },
            cursor: if !state.interactive {
                Cursor::Default
            } else if state.disabled {
                Cursor::NotAllowed
            } else {
                Cursor::Pointer
            },
            title_color: p.foreground,
            title_size: px(15.0),
            title_weight: 600,
            subtitle_color: p.foreground_secondary,
            subtitle_size: px(14.0),
            subtitle_weight: 400,
            feedback: Default::default(),
        }
    }

    fn list_item_style(&self, _spec: ListItemSpec<'_>, state: ListItemState) -> ListItemStyle {
        let p = &self.palette;
        let bg = if state.disabled {
            TRANSPARENT
        } else if state.selected {
            p.primary_subtle
        } else if state.interactive && state.pressed {
            p.fill_pressed
        } else if state.interactive && state.hovered {
            p.fill_hover
        } else {
            TRANSPARENT
        };
        let fg = if state.selected {
            p.primary_foreground
        } else {
            p.foreground
        };
        ListItemStyle {
            min_height: px(44.0),
            padding: Edges {
                top: px(8.0),
                right: px(12.0),
                bottom: px(8.0),
                left: px(12.0),
            },
            gap: px(12.0),
            radius: Corners::all(px(8.0)),
            bg: Fill::Solid(bg),
            fg,
            opacity: if state.disabled { 0.45 } else { 1.0 },
            focus_ring: if state.interactive && state.focused && !state.disabled {
                FocusRingStyle::solid(p.focus, px(2.0), px(2.0))
            } else {
                FocusRingStyle::NONE
            },
            cursor: if !state.interactive {
                Cursor::Default
            } else if state.disabled {
                Cursor::NotAllowed
            } else {
                Cursor::Pointer
            },
            overline_color: p.foreground_muted,
            overline_size: px(11.0),
            overline_weight: 500,
            headline_color: fg,
            headline_size: px(14.0),
            headline_weight: 500,
            supporting_color: p.foreground_secondary,
            supporting_size: px(12.0),
            supporting_weight: 400,
            feedback: Default::default(),
        }
    }

    fn checkbox_style(&self, spec: CheckboxSpec<'_>, state: CheckboxState) -> CheckboxStyle {
        let p = &self.palette;
        let (box_size, mark_size, gap, font_size, radius) = match spec.size {
            ControlSize::Sm => (px(16.0), px(10.0), px(6.0), px(12.5), px(4.5)),
            ControlSize::Md => (px(18.0), px(12.0), px(8.0), px(14.0), px(5.0)),
            ControlSize::Lg => (px(22.0), px(14.0), px(10.0), px(15.5), px(6.0)),
        };
        let active = !matches!(state.checked, Checked::Unchecked);
        let invalid = state.invalid || spec.variant == Some("invalid");

        let (bg, border) = if state.disabled {
            if active {
                (p.fill_disabled, p.fill_disabled)
            } else {
                (p.surface_disabled, p.edge)
            }
        } else if active {
            let color = if state.pressed {
                p.primary_pressed
            } else if state.hovered {
                p.primary_hover
            } else {
                p.primary
            };
            (color, if invalid { p.error } else { color })
        } else {
            let border = if invalid {
                if state.hovered {
                    p.error_hover
                } else {
                    p.error
                }
            } else if state.pressed {
                p.primary_pressed
            } else if state.hovered {
                p.primary_hover
            } else {
                p.edge_strong
            };
            (p.surface, border)
        };

        let focus_color = if invalid {
            color_with_alpha(p.error, 0.35)
        } else {
            p.focus
        };

        CheckboxStyle {
            gap,
            padding_y: px(2.0),
            opacity: if state.disabled { 0.6 } else { 1.0 },
            cursor: if state.disabled {
                Cursor::NotAllowed
            } else {
                Cursor::Pointer
            },
            indicator_width: box_size,
            indicator_height: box_size,
            indicator_radius: radius,
            indicator_bg: Fill::Solid(bg),
            cap_backdrop: None,
            indicator_border_width: px(1.5),
            indicator_border_style: BorderStyle::Solid,
            indicator_border_color: border,
            indicator_shadows: Rc::clone(&self.empty_shadows),
            focus_ring: if state.focused && !state.disabled {
                FocusRingStyle::solid(focus_color, px(2.0), px(2.0))
            } else {
                FocusRingStyle::NONE
            },
            mark_size,
            mark_color: if state.disabled {
                p.foreground_disabled
            } else {
                p.on_primary
            },
            label_color: if state.disabled {
                p.foreground_disabled
            } else {
                p.foreground
            },
            label_size: font_size,
            label_weight: 400,
            feedback: Default::default(),
        }
    }

    fn switch_style(&self, spec: SwitchSpec<'_>, state: SwitchState) -> SwitchStyle {
        let p = &self.palette;
        let (track_w, track_h, gap, font_size, thumb_font) = match spec.size {
            ControlSize::Sm => (px(36.0), px(20.0), px(6.0), px(12.5), px(9.5)),
            ControlSize::Md => (px(44.0), px(24.0), px(8.0), px(14.0), px(11.0)),
            ControlSize::Lg => (px(52.0), px(28.0), px(10.0), px(15.5), px(12.5)),
        };
        let invalid = state.invalid || spec.variant == Some("invalid");
        let track_bg = if state.checked {
            if state.disabled {
                p.primary
            } else if state.pressed {
                p.primary_pressed
            } else if state.hovered {
                p.primary_hover
            } else {
                p.primary
            }
        } else if !state.disabled && state.hovered {
            p.edge_strong
        } else {
            p.edge
        };
        let focus_color = if invalid {
            color_with_alpha(p.error, 0.35)
        } else {
            p.focus
        };

        SwitchStyle {
            gap,
            opacity: if state.disabled { 0.45 } else { 1.0 },
            cursor: if state.disabled {
                Cursor::NotAllowed
            } else {
                Cursor::Pointer
            },
            track_width: track_w,
            track_height: track_h,
            track_padding_x: px(2.0),
            track_padding_y: px(2.0),
            track_radius: px(999.0),
            track_bg: Fill::Solid(track_bg),
            track_backdrop: None,
            track_border_width: px(1.0),
            track_border_style: BorderStyle::Solid,
            track_border_color: if invalid { p.error } else { TRANSPARENT },
            track_shadows: Rc::clone(&self.empty_shadows),
            focus_ring: if state.focused && !state.disabled {
                FocusRingStyle::solid(focus_color, px(2.0), px(2.0))
            } else {
                FocusRingStyle::NONE
            },
            thumb_width: None,
            thumb_height: None,
            thumb_bg: Fill::Solid(p.surface_contrast),
            thumb_backdrop: None,
            thumb_lens_backdrop: None,
            thumb_border_width: px(0.0),
            thumb_border_style: BorderStyle::None,
            thumb_border_color: TRANSPARENT,
            thumb_shadows: if state.disabled {
                Rc::clone(&self.empty_shadows)
            } else {
                Rc::clone(&self.handle_shadow)
            },
            thumb_fg: if state.disabled {
                p.foreground_disabled
            } else if state.checked {
                p.primary
            } else {
                p.foreground_secondary
            },
            thumb_font_size: thumb_font,
            thumb_font_weight: 600,
            label_color: if state.disabled {
                p.foreground_disabled
            } else {
                p.foreground
            },
            label_size: font_size,
            label_weight: 400,
            thumb_transition: None,
        }
    }

    fn input_style(&self, spec: InputSpec<'_>, state: InputState) -> InputStyle {
        let p = &self.palette;
        let (height, pad_x, gap, font_size, radius) = control_size_metrics(spec.size);
        let variant = spec.variant.unwrap_or("outlined");
        let is_search = variant == "search_bar";
        let is_filled = variant == "filled";
        let is_subtle = variant == "subtle";
        let invalid = state.invalid || variant == "invalid";
        let active_focus = !state.disabled && (state.focused || state.focus_visible);

        let bg = if state.disabled {
            p.surface_disabled
        } else if is_subtle {
            if state.hovered {
                p.fill_hover
            } else {
                TRANSPARENT
            }
        } else if is_filled {
            if state.hovered {
                p.fill_hover
            } else {
                p.muted_surface
            }
        } else {
            p.surface
        };

        let border_color = if state.disabled {
            p.edge_subtle
        } else if invalid {
            if state.hovered && !active_focus {
                p.error_hover
            } else {
                p.error
            }
        } else if active_focus {
            p.primary
        } else if is_subtle {
            TRANSPARENT
        } else if state.hovered {
            p.edge_strong
        } else if is_filled {
            p.edge_subtle
        } else {
            p.edge
        };

        let focus_color = if invalid {
            color_with_alpha(p.error, 0.35)
        } else {
            p.focus
        };
        let line_height = px((font_size.get() * 1.45).round());

        let width = if spec.full_width {
            percent(100.0)
        } else if spec.multiline {
            px(320.0).into()
        } else {
            px(240.0).into()
        };
        let frame_h = if spec.multiline {
            Length::Auto
        } else if is_search {
            px(40.0).into()
        } else {
            height.into()
        };
        let pad_x_eff = if spec.multiline || spec.size == ControlSize::Md {
            px(12.0)
        } else {
            pad_x
        };
        let pad_y = if spec.multiline { px(8.0) } else { px(0.0) };

        InputStyle {
            width,
            height: frame_h,
            min_width: px(120.0).into(),
            min_height: Length::Auto,
            padding: Edges {
                top: pad_y,
                right: pad_x_eff,
                bottom: pad_y,
                left: pad_x_eff,
            },
            gap,
            radius: Corners::all(radius),
            bg: Fill::Solid(bg),
            backdrop: None,
            border_width: px(1.0),
            border_style: BorderStyle::Solid,
            border_fill: Fill::Solid(border_color),
            shadows: Rc::clone(&self.empty_shadows),
            opacity: if state.disabled {
                if is_search { 0.55 } else { 0.65 }
            } else {
                1.0
            },
            focus_ring: if active_focus {
                FocusRingStyle::solid(focus_color, px(2.0), px(1.0))
            } else {
                FocusRingStyle::NONE
            },
            text_color: if state.disabled {
                p.foreground_disabled
            } else {
                p.foreground
            },
            font_size,
            line_height,
            font_weight: 400,
            placeholder_color: p.foreground_muted,
            selection_bg: p.primary_subtle,
            caret_color: p.primary,
            caret_width: px(1.5),
            action_fg: if is_search {
                p.foreground_secondary
            } else {
                p.foreground_muted
            },
            action_hover_fg: p.foreground,
            action_hover_bg: p.fill_hover,
            action_radius: if is_search { px(999.0) } else { px(4.0) },
            resize_fg: color_with_alpha(p.foreground_muted, 0.75),
            resize_active_fg: p.primary,
            scrollbar_thumb: color_with_alpha(p.foreground_muted, 0.45),
            scrollbar_thumb_hover: color_with_alpha(p.foreground_muted, 0.75),
            scrollbar_thumb_drag: color_with_alpha(p.primary, 0.85),
            scrollbar_track_hover: color_with_alpha(p.fill_hover, 0.5),
            chrome: FieldChrome::Outlined,
            label_placement: LabelPlacement::Outside,
            label_color: if state.disabled {
                p.foreground_disabled
            } else if invalid {
                p.error
            } else {
                p.foreground_secondary
            },
            label_size: px(12.5),
            label_weight: 500,
            label_bg: p.surface,
            indicator_height: px(0.0),
            indicator_color: TRANSPARENT,
        }
    }

    fn divider_style(&self, spec: DividerSpec<'_>) -> DividerStyle {
        let p = &self.palette;
        let (line_color, line_style) = match spec.variant {
            Some("subtle") => (color_mix(p.edge_subtle, p.canvas, 0.35), BorderStyle::Solid),
            Some("strong") => (p.edge_strong, BorderStyle::Solid),
            Some("dashed") => (p.edge_subtle, BorderStyle::Dashed),
            Some("dotted") => (p.edge_subtle, BorderStyle::Dotted),
            _ => (p.edge_subtle, BorderStyle::Solid),
        };
        DividerStyle {
            gap: px(12.0),
            opacity: 1.0,
            line_thickness: px(1.0),
            line_color,
            line_style,
            label_color: p.foreground_muted,
            label_size: px(12.0),
            label_weight: 500,
            padding: Edges::all(px(0.0)),
            length: None,
        }
    }

    fn alert_style(&self, spec: AlertSpec<'_>) -> AlertStyle {
        let mut style = AlertStyle::from_palette(self.palette(), self.mode, spec);
        let p = &self.palette;
        let tone = spec.variant.unwrap_or(match spec.kind {
            AlertKind::Neutral => "neutral",
            AlertKind::Info => "info",
            AlertKind::Success => "success",
            AlertKind::Warning => "warning",
            AlertKind::Error => "error",
        });
        if tone == "neutral" {
            style.bg = Fill::Solid(p.muted_surface);
            style.border_fill = Fill::Solid(p.edge);
        }
        style.close_hover_bg = p.fill_hover;
        style.close_press_bg = p.fill_pressed;
        style
    }

    fn tag_style(&self, spec: TagSpec<'_>, state: TagState) -> TagStyle {
        let mut style = TagStyle::from_palette(self.palette(), self.mode, spec, state);
        let p = &self.palette;
        if (spec.variant.is_none() || spec.variant == Some("neutral"))
            && !state.selected
            && !state.disabled
        {
            let bg = if state.pressed {
                p.fill_pressed
            } else if state.hovered {
                p.fill_hover
            } else {
                p.muted_surface
            };
            style.bg = Fill::Solid(bg);
            style.border_fill = Fill::Solid(p.edge_subtle);
        }
        style
    }

    fn badge_style(&self, spec: BadgeSpec<'_>) -> BadgeStyle {
        let mut style = BadgeStyle::from_palette(self.palette(), self.mode, spec);
        if spec.variant.is_none() {
            style.bg = Fill::Solid(self.palette.primary);
            style.label_color = self.palette.on_primary;
        }
        style
    }

    fn radio_style(&self, spec: RadioSpec<'_>, state: RadioState) -> RadioStyle {
        let p = &self.palette;
        let (indicator_size, dot_size, label_size) = match spec.size {
            ControlSize::Sm => (px(16.0), px(6.0), px(12.5)),
            ControlSize::Md => (px(18.0), px(7.0), px(14.0)),
            ControlSize::Lg => (px(20.0), px(8.0), px(15.5)),
        };
        let accent = if state.invalid { p.error } else { p.primary };
        let accent_hover = if state.invalid {
            p.error_hover
        } else {
            p.primary_hover
        };
        let (bg, border, dot) = if state.disabled {
            (p.surface_disabled, p.edge, p.foreground_disabled)
        } else if state.selected {
            let fill = if state.pressed {
                if state.invalid {
                    p.error_pressed
                } else {
                    p.primary_pressed
                }
            } else if state.hovered {
                accent_hover
            } else {
                accent
            };
            (fill, fill, p.on_primary)
        } else {
            let border = if state.invalid {
                p.error
            } else if state.hovered {
                p.edge_strong
            } else {
                p.edge
            };
            (p.surface, border, p.on_primary)
        };
        RadioStyle {
            group_gap: px(10.0),
            item_gap: px(8.0),
            item_padding_y: px(2.0),
            opacity: if state.disabled { 0.55 } else { 1.0 },
            cursor: if state.disabled {
                Cursor::NotAllowed
            } else {
                Cursor::Pointer
            },
            indicator_size,
            indicator_radius: px(999.0),
            indicator_bg: Fill::Solid(bg),
            cap_backdrop: None,
            indicator_border_width: px(1.5),
            indicator_border_style: BorderStyle::Solid,
            indicator_border_color: border,
            indicator_shadows: Rc::clone(&self.empty_shadows),
            focus_ring: if state.focused && !state.disabled {
                FocusRingStyle::solid(
                    if state.invalid { p.error } else { p.focus },
                    px(2.0),
                    px(2.0),
                )
            } else {
                FocusRingStyle::NONE
            },
            dot_size,
            dot_bg: Fill::Solid(dot),
            label_color: if state.disabled {
                p.foreground_disabled
            } else {
                p.foreground
            },
            label_size,
            label_weight: 400,
            feedback: FeedbackSpec::default(),
        }
    }

    fn slider_style(&self, spec: SliderSpec<'_>, state: SliderState) -> SliderStyle {
        let p = &self.palette;
        let (height, track_h, thumb_d) = match spec.size {
            ControlSize::Sm => (px(28.0), px(4.0), px(16.0)),
            ControlSize::Md => (px(36.0), px(6.0), px(20.0)),
            ControlSize::Lg => (px(44.0), px(8.0), px(24.0)),
        };
        let accent = if state.invalid { p.error } else { p.primary };
        let thumb_border = if state.disabled {
            p.fill_disabled
        } else if state.pressed {
            if state.invalid {
                p.error_pressed
            } else {
                p.primary_pressed
            }
        } else if state.hovered {
            if state.invalid {
                p.error_hover
            } else {
                p.primary_hover
            }
        } else {
            accent
        };
        SliderStyle {
            width: percent(100.0),
            height: height.into(),
            opacity: if state.disabled { 0.55 } else { 1.0 },
            track_height: track_h,
            track_radius: px(999.0),
            track_bg: Fill::Solid(p.surface_sunken),
            track_gap: px(0.0),
            track_end_dot: false,
            inset_thumb: false,
            fill_bg: Fill::Solid(if state.disabled {
                p.fill_disabled
            } else {
                accent
            }),
            thumb_width: thumb_d,
            thumb_height: thumb_d,
            thumb_radius: px(999.0),
            thumb_bg: Fill::Solid(p.surface_contrast),
            thumb_backdrop: None,
            thumb_lens_backdrop: None,
            thumb_border_width: px(2.0),
            thumb_border_color: thumb_border,
            thumb_shadows: if state.disabled {
                Rc::clone(&self.empty_shadows)
            } else {
                Rc::clone(&self.handle_shadow)
            },
            focus_ring_color: (state.focused && !state.disabled).then_some(if state.invalid {
                p.error
            } else {
                p.focus
            }),
            cursor: if state.disabled {
                Cursor::NotAllowed
            } else if state.pressed {
                Cursor::Grabbing
            } else {
                Cursor::Pointer
            },
        }
    }

    fn progress_style(&self, spec: ProgressSpec<'_>, state: ProgressState) -> ProgressStyle {
        let mut style = ProgressStyle::from_palette(self.palette(), self.mode, spec, state);
        let p = &self.palette;
        style.track_color = p.surface_sunken;
        style.track_fill = Fill::Solid(p.surface_sunken);
        if matches!(spec.shape, ProgressShape::Ring | ProgressShape::WavyRing) {
            style.label_color = p.foreground;
        }
        style
    }

    fn tabs_style(&self, spec: TabsSpec<'_>) -> TabsStyle {
        let p = &self.palette;
        let _ = spec;
        TabsStyle {
            root_gap: px(12.0),
            list_gap: px(4.0),
            list_divider: p.edge_subtle,
            panel_padding: px(16.0),
            panel_radius: px(8.0),
            panel_bg: Fill::Solid(p.surface),
            panel_border_width: px(1.0),
            panel_border_style: BorderStyle::Solid,
            panel_border_color: p.edge_subtle,
            panel_fg: p.foreground,
            panel_font_size: px(14.0),
            list_padding_x: px(0.0),
            list_padding_y: px(0.0),
            list_radius: px(0.0),
            list_bg: Fill::Solid(Rgba::new(0, 0, 0, 0)),
            list_shadows: Rc::from([]),
            list_backdrop: None,
            sliding_indicator: false,
            indicator_bg: Fill::Solid(Rgba::new(0, 0, 0, 0)),
            indicator_radius: px(0.0),
            indicator_shadows: Rc::from([]),
            indicator_lens_backdrop: None,
        }
    }

    fn tab_item_style(&self, spec: TabsSpec<'_>, state: TabItemState) -> TabItemStyle {
        let mut style = TabItemStyle::from_palette(self.palette(), self.mode, spec, state);
        let p = &self.palette;
        if !state.disabled && !state.selected {
            if state.pressed {
                style.bg = Fill::Solid(p.fill_pressed);
            } else if state.hovered {
                style.bg = Fill::Solid(p.fill_hover);
            }
        }
        style
    }

    fn segmented_style(&self, spec: SegmentedSpec<'_>, disabled: bool) -> SegmentedStyle {
        let p = &self.palette;
        let height = match spec.size {
            ControlSize::Sm => px(32.0),
            ControlSize::Md => px(38.0),
            ControlSize::Lg => px(44.0),
        };
        SegmentedStyle {
            width: if spec.full_width {
                percent(100.0)
            } else {
                px(300.0).into()
            },
            height: height.into(),
            padding_x: px(4.0),
            padding_y: px(4.0),
            radius: px(999.0),
            bg: Fill::Solid(p.surface_sunken),
            backdrop: None,
            border_width: px(0.0),
            border_style: BorderStyle::None,
            border_color: TRANSPARENT,
            divider_width: px(0.0),
            opacity: if disabled { 0.55 } else { 1.0 },
            indicator_bg: Fill::Solid(p.surface_raised),
            indicator_backdrop: None,
            indicator_lens_backdrop: None,
            indicator_radius: px(999.0),
            indicator_shadows: if disabled {
                Rc::clone(&self.empty_shadows)
            } else {
                Rc::clone(&self.control_shadow)
            },
            sliding_indicator: true,
        }
    }

    fn segment_item_style(&self, spec: SegmentedSpec<'_>, state: SegmentState) -> SegmentItemStyle {
        let mut style = SegmentItemStyle::from_palette(self.palette(), self.mode, spec, state);
        style.radius = Corners::all(px(999.0));
        if !state.disabled && !state.selected && state.hovered {
            style.bg = color_with_alpha(self.palette.foreground, 0.04);
        }
        style
    }

    fn button_group_chrome(&self) -> ButtonGroupChrome {
        ButtonGroupChrome {
            gap: px(0.0),
            padding: Edges::all(px(0.0)),
            radius: px(0.0),
            bg: Fill::Solid(TRANSPARENT),
            shadows: Rc::clone(&self.empty_shadows),
            backdrop: None,
            separator_height: px(0.0),
            separator_color: TRANSPARENT,
            divider_width: px(1.0),
            divider_color: color_with_alpha(self.palette.on_primary, 0.28),
        }
    }

    fn button_group_item_style(
        &self,
        spec: ButtonGroupSpec<'_>,
        state: ButtonGroupState,
    ) -> ButtonGroupItemStyle {
        let p = &self.palette;
        let (height, pad_x, font_size) = match spec.size {
            ControlSize::Sm => (px(28.0), px(10.0), px(12.5)),
            ControlSize::Md => (px(34.0), px(14.0), px(14.0)),
            ControlSize::Lg => (px(42.0), px(18.0), px(15.5)),
        };
        let is_primary = spec.variant == Some("primary")
            || spec.variant == Some("filled")
            || (!spec.connected_group && spec.variant.is_none());
        let is_destructive = spec.variant == Some("destructive");

        let (bg, fg, border_w, border_color) = if state.disabled {
            (p.surface_disabled, p.foreground_disabled, px(1.0), p.edge)
        } else if is_primary || (spec.connected_group && state.selected) {
            let (base, hover, press, fg) = if is_destructive {
                (p.error, p.error_hover, p.error_pressed, p.on_error)
            } else {
                (p.primary, p.primary_hover, p.primary_pressed, p.on_primary)
            };
            let bg = if state.pressed {
                press
            } else if state.hovered {
                hover
            } else {
                base
            };
            if spec.connected_group {
                (bg, fg, px(1.0), bg)
            } else {
                (bg, fg, px(1.0), TRANSPARENT)
            }
        } else {
            let bg = if state.pressed {
                p.fill_pressed
            } else if state.hovered {
                p.fill_hover
            } else {
                p.surface
            };
            (bg, p.foreground, px(1.0), p.edge)
        };

        let outer = px(8.0);
        let inner = px(0.0);
        let radius = match spec.slot {
            ButtonGroupSlot::Single => Corners::all(outer),
            ButtonGroupSlot::First => Corners {
                top_left: outer,
                bottom_left: outer,
                top_right: inner,
                bottom_right: inner,
            },
            ButtonGroupSlot::Middle => Corners::all(inner),
            ButtonGroupSlot::Last => Corners {
                top_left: inner,
                bottom_left: inner,
                top_right: outer,
                bottom_right: outer,
            },
        };
        let collapse_offset =
            if matches!(spec.slot, ButtonGroupSlot::Middle | ButtonGroupSlot::Last)
                && border_w.get() > 0.0
            {
                px(-border_w.get())
            } else {
                px(0.0)
            };
        let z_index = if state.focused {
            3
        } else if state.selected {
            2
        } else if state.hovered || state.pressed {
            1
        } else {
            0
        };
        let show_inner_divider =
            !spec.connected_group && spec.slot == ButtonGroupSlot::Last && border_color.alpha == 0;

        ButtonGroupItemStyle {
            height,
            trigger_width: height,
            padding_x: pad_x,
            gap: px(6.0),
            bg: Fill::Solid(bg),
            fg,
            font_size,
            font_weight: 500,
            border_width: border_w,
            border_style: BorderStyle::Solid,
            border_color,
            shadows: Rc::clone(&self.empty_shadows),
            opacity: if state.disabled { 0.55 } else { 1.0 },
            focus_ring: if state.focused && !state.disabled {
                FocusRingStyle::solid(p.focus, px(2.0), px(2.0))
            } else {
                FocusRingStyle::NONE
            },
            radius,
            collapse_offset,
            z_index,
            show_inner_divider,
            divider_width: px(1.0),
            divider_color: color_with_alpha(p.on_primary, 0.28),
            feedback: FeedbackSpec::default(),
            shape_transition: None,
        }
    }

    fn app_bar_style(&self, _spec: AppBarSpec<'_>, state: AppBarState) -> AppBarStyle {
        let p = &self.palette;
        AppBarStyle {
            height: px(52.0),
            padding_x: px(14.0),
            gap: px(12.0),
            radius: px(12.0),
            bg: Fill::Solid(if state.scrolled {
                p.surface_raised
            } else {
                p.surface
            }),
            backdrop: None,
            fg: p.foreground,
            border_width: px(1.0),
            border_color: p.edge,
            shadows: if state.scrolled {
                Rc::clone(&self.card_shadow)
            } else {
                Rc::clone(&self.empty_shadows)
            },
            title_color: p.foreground,
            title_size: px(16.0),
            title_weight: 600,
        }
    }

    fn navigation_bar_style(&self) -> NavigationBarStyle {
        let p = &self.palette;
        NavigationBarStyle {
            height: px(60.0),
            padding_x: px(8.0),
            padding_y: px(0.0),
            gap: px(4.0),
            radius: px(12.0),
            bg: Fill::Solid(p.surface),
            backdrop: None,
            border_width: px(1.0),
            border_color: p.edge,
            sliding_indicator: false,
            indicator_bg: Fill::Solid(TRANSPARENT),
            indicator_radius: px(999.0),
            indicator_shadows: Rc::clone(&self.empty_shadows),
            indicator_lens_backdrop: None,
        }
    }

    fn navigation_bar_item_style(&self, state: NavigationItemState) -> NavigationBarItemStyle {
        let mut style = NavigationBarItemStyle::from_palette(self.palette(), state);
        let p = &self.palette;
        if !state.disabled && !state.selected {
            if state.pressed {
                style.bg = Fill::Solid(p.fill_pressed);
            } else if state.hovered {
                style.bg = Fill::Solid(p.fill_hover);
            }
        }
        style
    }

    fn navigation_rail_style(&self) -> NavigationRailStyle {
        let p = &self.palette;
        NavigationRailStyle {
            width: px(200.0),
            padding: px(10.0),
            gap: px(4.0),
            radius: px(12.0),
            bg: Fill::Solid(p.surface),
            border_width: px(1.0),
            border_color: p.edge,
        }
    }

    fn navigation_rail_item_style(&self, state: NavigationItemState) -> NavigationRailItemStyle {
        let mut style = NavigationRailItemStyle::from_palette(self.palette(), state);
        let p = &self.palette;
        if !state.disabled && !state.selected {
            if state.pressed {
                style.bg = Fill::Solid(p.fill_pressed);
            } else if state.hovered {
                style.bg = Fill::Solid(p.fill_hover);
            }
        }
        style
    }

    fn floating_toolbar_style(&self) -> FloatingToolbarStyle {
        let p = &self.palette;
        FloatingToolbarStyle {
            padding: px(5.0),
            gap: px(4.0),
            radius: px(12.0),
            bg: Fill::Solid(p.surface_raised),
            backdrop: None,
            border_width: px(1.0),
            border_color: p.edge,
            shadows: Rc::clone(&self.card_shadow),
        }
    }

    fn floating_toolbar_item_style(&self, state: NavigationItemState) -> FloatingToolbarItemStyle {
        let mut style = FloatingToolbarItemStyle::from_palette(self.palette(), state);
        let p = &self.palette;
        if !state.disabled && !state.selected {
            if state.pressed {
                style.bg = Fill::Solid(p.fill_pressed);
            } else if state.hovered {
                style.bg = Fill::Solid(p.fill_hover);
            }
        }
        style
    }

    fn tooltip_style(&self, spec: TooltipSpec<'_>) -> TooltipStyle {
        let p = &self.palette;
        let (bg, fg, border) = match (self.mode, spec.variant) {
            (_, Some("subtle")) => (p.surface_raised, p.foreground, p.edge),
            (ThemeMode::Light, _) => (
                Rgba::new(24, 26, 32, 245),
                Rgba::new(255, 255, 255, 255),
                Rgba::new(24, 26, 32, 255),
            ),
            (ThemeMode::Dark, _) => (p.surface_raised, p.foreground, p.edge_strong),
        };
        TooltipStyle {
            padding: Edges {
                top: px(6.0),
                right: px(10.0),
                bottom: px(6.0),
                left: px(10.0),
            },
            gap: px(10.0),
            radius: px(6.0),
            bg: Fill::Solid(bg),
            border_width: px(1.0),
            border_style: BorderStyle::Solid,
            border_color: border,
            shadows: Rc::clone(&self.card_shadow),
            text_color: fg,
            font_size: px(12.5),
            font_weight: 400,
            shortcut_color: color_with_alpha(fg, 0.72),
            shortcut_font_size: px(11.5),
            shortcut_font_weight: 400,
            opacity: 1.0,
            backdrop: None,
        }
    }

    fn popover_style(&self, spec: PopoverSpec<'_>) -> PopoverStyle {
        let p = &self.palette;
        let (min_w, pad) = match spec.size {
            ControlSize::Sm => (px(200.0), px(12.0)),
            ControlSize::Md => (px(240.0), px(14.0)),
            ControlSize::Lg => (px(300.0), px(18.0)),
        };
        PopoverStyle {
            min_width: min_w.into(),
            padding: Edges::all(pad),
            gap: px(10.0),
            radius: px(10.0),
            bg: Fill::Solid(p.surface_raised),
            backdrop: None,
            spring_motion: false,
            border_width: px(1.0),
            border_style: BorderStyle::Solid,
            border_color: p.edge,
            shadows: Rc::clone(&self.overlay_shadow),
            focus_ring: FocusRingStyle::solid(p.focus, px(2.0), px(1.0)),
            header_gap: px(2.0),
            title_color: p.foreground,
            title_size: px(14.5),
            title_weight: 600,
            description_color: p.foreground_secondary,
            description_size: px(12.5),
            description_weight: 400,
            body_gap: px(8.0),
            body_color: p.foreground,
            close_size: px(24.0),
            close_radius: px(6.0),
            close_bg: TRANSPARENT,
            close_hover_bg: p.fill_hover,
            close_press_bg: p.fill_pressed,
            close_fg: p.foreground_secondary,
            close_hover_fg: p.foreground,
            close_focus_ring: FocusRingStyle::solid(p.focus, px(2.0), px(1.0)),
        }
    }

    fn menu_style(&self, spec: MenuSpec<'_>) -> MenuStyle {
        let p = &self.palette;
        let compact = spec.variant == Some("compact");
        let (min_w, item_h) = match spec.size {
            ControlSize::Sm => (px(164.0), px(28.0)),
            ControlSize::Md => (px(184.0), if compact { px(28.0) } else { px(32.0) }),
            ControlSize::Lg => (px(212.0), px(38.0)),
        };
        MenuStyle {
            min_width: min_w.into(),
            padding: Edges::all(px(4.0)),
            gap: px(2.0),
            radius: px(8.0),
            bg: Fill::Solid(p.surface_raised),
            backdrop: None,
            opening_mode: if spec.variant == Some("menu") {
                MenuOpeningMode::Grow
            } else {
                MenuOpeningMode::Stretch
            },
            spring_motion: false,
            border_width: px(1.0),
            border_style: BorderStyle::Solid,
            border_color: p.edge,
            shadows: Rc::clone(&self.overlay_shadow),
            focus_ring: FocusRingStyle::solid(p.focus, px(2.0), px(1.0)),
            separator_height: px(1.0),
            separator_py: px(4.0),
            separator_px: px(6.0),
            separator_color: p.edge_subtle,
            section_px: px(10.0),
            section_pt: px(6.0),
            section_pb: px(3.0),
            section_font_size: px(11.0),
            section_font_weight: 600,
            section_fg: p.foreground_muted,
            item_min_height: item_h,
        }
    }

    fn menu_item_style(&self, spec: MenuSpec<'_>, state: MenuItemState) -> MenuItemStyle {
        let p = &self.palette;
        let compact = spec.variant == Some("compact");
        let (min_h, pad_x, font_size) = match spec.size {
            ControlSize::Sm => (px(28.0), px(8.0), px(12.5)),
            ControlSize::Md => (
                if compact { px(28.0) } else { px(32.0) },
                px(10.0),
                px(13.5),
            ),
            ControlSize::Lg => (px(38.0), px(12.0), px(14.5)),
        };
        let active = state.highlighted || state.hovered || state.focused;
        let (bg, fg, icon_fg, shortcut_fg) = if state.disabled {
            (
                TRANSPARENT,
                p.foreground_disabled,
                p.foreground_disabled,
                p.foreground_disabled,
            )
        } else if state.destructive {
            let bg = if state.pressed {
                color_with_alpha(p.error, 0.14)
            } else if active {
                color_with_alpha(p.error, 0.08)
            } else {
                TRANSPARENT
            };
            (bg, p.error, p.error, p.foreground_muted)
        } else if state.selected {
            let bg = if state.pressed {
                color_mix(p.primary_subtle, p.primary, 0.16)
            } else if active {
                color_mix(p.primary_subtle, p.primary, 0.08)
            } else {
                p.primary_subtle
            };
            (
                bg,
                p.primary_foreground,
                p.primary_foreground,
                color_with_alpha(p.primary_foreground, 0.78),
            )
        } else if state.pressed {
            (
                p.fill_pressed,
                p.foreground,
                p.foreground_secondary,
                p.foreground_muted,
            )
        } else if active {
            (
                p.fill_hover,
                p.foreground,
                p.foreground_secondary,
                p.foreground_muted,
            )
        } else {
            (
                TRANSPARENT,
                p.foreground,
                p.foreground_secondary,
                p.foreground_muted,
            )
        };
        MenuItemStyle {
            min_height: min_h,
            padding_x: pad_x,
            padding_y: px(5.0),
            gap: px(8.0),
            radius: px(6.0),
            bg: Fill::Solid(bg),
            fg,
            font_size,
            font_weight: if state.selected { 500 } else { 400 },
            shortcut_fg,
            shortcut_font_size: px(12.0),
            icon_size: px(15.0),
            icon_fg,
            indicator_size: px(14.0),
            indicator_fg: if state.disabled {
                p.foreground_disabled
            } else if state.destructive {
                p.error
            } else if state.selected {
                p.primary_foreground
            } else {
                p.primary
            },
            chevron_size: px(13.0),
            chevron_fg: if state.disabled {
                p.foreground_disabled
            } else {
                p.foreground_muted
            },
            opacity: 1.0,
            cursor: if state.disabled {
                Cursor::NotAllowed
            } else {
                Cursor::Pointer
            },
            feedback: FeedbackSpec::default(),
        }
    }

    fn select_trigger_style(
        &self,
        spec: SelectSpec<'_>,
        state: SelectTriggerState,
    ) -> SelectTriggerStyle {
        let p = &self.palette;
        let (height, pad_x, gap, font_size, radius) = control_size_metrics(spec.size);
        let is_filled = spec.variant == Some("filled");
        let is_subtle = spec.variant == Some("subtle");
        let invalid = state.invalid || spec.variant == Some("invalid");
        let active = !state.disabled && (state.open || state.focused);

        let bg = if state.disabled {
            p.surface_disabled
        } else if is_subtle {
            if state.pressed {
                p.fill_pressed
            } else if state.hovered || state.open {
                p.fill_hover
            } else {
                TRANSPARENT
            }
        } else if is_filled {
            if state.hovered {
                p.fill_hover
            } else {
                p.muted_surface
            }
        } else if state.pressed {
            p.fill_pressed
        } else if state.hovered {
            p.surface_raised
        } else {
            p.surface
        };

        let border_color = if state.disabled {
            p.edge_subtle
        } else if invalid {
            p.error
        } else if active {
            p.primary
        } else if is_subtle {
            TRANSPARENT
        } else if state.hovered {
            p.edge_strong
        } else if is_filled {
            p.edge_subtle
        } else {
            p.edge
        };

        let shadows = if !state.disabled && !is_subtle && !is_filled {
            Rc::clone(&self.control_shadow)
        } else {
            Rc::clone(&self.empty_shadows)
        };

        SelectTriggerStyle {
            width: if spec.full_width {
                percent(100.0)
            } else {
                px(240.0).into()
            },
            min_width: px(120.0).into(),
            height,
            padding_x: pad_x,
            gap,
            radius,
            bg: Fill::Solid(bg),
            border_width: px(1.0),
            border_style: BorderStyle::Solid,
            border_color,
            shadows,
            opacity: if state.disabled { 0.65 } else { 1.0 },
            value_fg: if state.disabled {
                p.foreground_disabled
            } else {
                p.foreground
            },
            placeholder_fg: if state.disabled {
                p.foreground_disabled
            } else {
                p.foreground_muted
            },
            font_size,
            font_weight: 400,
            icon_size: px(15.0),
            icon_fg: if state.disabled {
                p.foreground_disabled
            } else {
                p.foreground_secondary
            },
            chevron_size: px(14.0),
            chevron_fg: if state.disabled {
                p.foreground_disabled
            } else {
                p.foreground_muted
            },
            focus_ring: if active {
                FocusRingStyle::solid(
                    if invalid {
                        color_with_alpha(p.error, 0.35)
                    } else {
                        p.focus
                    },
                    px(2.0),
                    px(1.0),
                )
            } else {
                FocusRingStyle::NONE
            },
            cursor: if state.disabled {
                Cursor::NotAllowed
            } else {
                Cursor::Pointer
            },
            backdrop: None,
        }
    }

    fn select_popup_style(&self, _spec: SelectSpec<'_>) -> SelectPopupStyle {
        let p = &self.palette;
        SelectPopupStyle {
            min_width: px(140.0).into(),
            padding: Edges::all(px(4.0)),
            gap: px(2.0),
            radius: px(8.0),
            bg: Fill::Solid(p.surface_raised),
            border_width: px(1.0),
            border_style: BorderStyle::Solid,
            border_color: p.edge,
            shadows: Rc::clone(&self.overlay_shadow),
            empty_px: px(10.0),
            empty_py: px(12.0),
            empty_fg: p.foreground_muted,
            empty_font_size: px(13.0),
            row_stride_plain: 34.0,
            row_stride_desc: 48.0,
            backdrop: None,
            spring_motion: false,
        }
    }

    fn select_option_style(
        &self,
        spec: SelectSpec<'_>,
        state: SelectOptionState,
    ) -> SelectOptionStyle {
        let p = &self.palette;
        let (min_h, pad_x, font_size) = match spec.size {
            ControlSize::Sm => (px(30.0), px(8.0), px(12.5)),
            ControlSize::Md => (px(34.0), px(10.0), px(13.5)),
            ControlSize::Lg => (px(40.0), px(12.0), px(14.5)),
        };
        let active = state.highlighted || state.hovered;
        let (bg, fg, desc_fg) = if state.disabled {
            (TRANSPARENT, p.foreground_disabled, p.foreground_disabled)
        } else if state.selected {
            let bg = if state.pressed {
                color_mix(p.primary_subtle, p.primary, 0.16)
            } else if active {
                color_mix(p.primary_subtle, p.primary, 0.08)
            } else {
                p.primary_subtle
            };
            (
                bg,
                p.primary_foreground,
                color_with_alpha(p.primary_foreground, 0.80),
            )
        } else if state.pressed {
            (p.fill_pressed, p.foreground, p.foreground_secondary)
        } else if active {
            (p.fill_hover, p.foreground, p.foreground_secondary)
        } else {
            (TRANSPARENT, p.foreground, p.foreground_muted)
        };
        SelectOptionStyle {
            min_height: min_h,
            padding_x: pad_x,
            padding_y: px(6.0),
            gap: px(8.0),
            radius: px(6.0),
            bg: Fill::Solid(bg),
            opacity: if state.disabled { 0.55 } else { 1.0 },
            fg,
            font_size,
            font_weight: if state.selected { 500 } else { 400 },
            description_fg: desc_fg,
            description_font_size: px(12.0),
            check_size: px(14.0),
            check_fg: fg,
            icon_size: px(15.0),
            icon_fg: if state.selected {
                fg
            } else if state.disabled {
                p.foreground_disabled
            } else {
                p.foreground_secondary
            },
            cursor: if state.disabled {
                Cursor::NotAllowed
            } else {
                Cursor::Pointer
            },
            feedback: FeedbackSpec::default(),
        }
    }

    fn dialog_style(&self, spec: DialogSpec<'_>) -> DialogStyle {
        let p = &self.palette;
        let (width, pad) = match spec.size {
            ControlSize::Sm => (px(360.0), px(20.0)),
            ControlSize::Md => (px(440.0), px(24.0)),
            ControlSize::Lg => (px(560.0), px(28.0)),
        };
        DialogStyle {
            backdrop_bg: Fill::Solid(p.scrim),
            surface_width: width.into(),
            surface_min_width: px(280.0).into(),
            surface_padding: Edges::all(pad),
            surface_gap: px(16.0),
            surface_radius: px(12.0),
            surface_bg: Fill::Solid(p.surface_raised),
            surface_backdrop: None,
            spring_motion: false,
            surface_border_width: px(1.0),
            surface_border_style: BorderStyle::Solid,
            surface_border_color: p.edge,
            surface_shadows: Rc::clone(&self.overlay_shadow),
            focus_ring: FocusRingStyle::solid(p.focus, px(2.0), px(2.0)),
            header_gap: px(4.0),
            title_color: p.foreground,
            title_size: px(18.0),
            title_weight: 600,
            description_color: p.foreground_secondary,
            description_size: px(13.5),
            description_weight: 400,
            body_padding: Edges {
                top: px(6.0),
                right: px(0.0),
                bottom: px(6.0),
                left: px(0.0),
            },
            body_gap: px(12.0),
            body_color: p.foreground,
            footer_gap: px(8.0),
            close_size: px(28.0),
            close_radius: px(6.0),
            close_bg: TRANSPARENT,
            close_hover_bg: p.fill_hover,
            close_press_bg: p.fill_pressed,
            close_fg: p.foreground_secondary,
            close_hover_fg: p.foreground,
            close_focus_ring: FocusRingStyle::solid(p.focus, px(2.0), px(1.0)),
        }
    }

    fn drawer_style(&self, spec: DrawerSpec<'_>) -> DrawerStyle {
        let p = &self.palette;
        let horizontal = matches!(spec.side, DrawerSide::Left | DrawerSide::Right);
        let floating = spec.variant == Some("floating");
        let (default_extent, pad) = match (horizontal, spec.size) {
            (true, ControlSize::Sm) => (px(320.0), px(16.0)),
            (true, ControlSize::Md) => (px(420.0), px(20.0)),
            (true, ControlSize::Lg) => (px(560.0), px(24.0)),
            (false, ControlSize::Sm) => (px(240.0), px(16.0)),
            (false, ControlSize::Md) => (px(320.0), px(20.0)),
            (false, ControlSize::Lg) => (px(440.0), px(24.0)),
        };
        DrawerStyle {
            backdrop_bg: p.scrim,
            backdrop_padding: if floating { px(12.0) } else { px(0.0) },
            floating,
            default_extent,
            surface_padding: Edges::all(pad),
            surface_gap: px(16.0),
            surface_radius: if floating { px(12.0) } else { px(0.0) },
            surface_bg: Fill::Solid(p.surface_raised),
            surface_border_width: px(1.0),
            surface_border_style: BorderStyle::Solid,
            surface_border_color: p.edge,
            surface_shadows: Rc::clone(&self.overlay_shadow),
            focus_ring: FocusRingStyle::solid(p.focus, px(2.0), px(2.0)),
            header_gap: px(4.0),
            title_color: p.foreground,
            title_size: px(17.0),
            title_weight: 600,
            description_color: p.foreground_secondary,
            description_size: px(13.0),
            description_weight: 400,
            body_padding: Edges {
                top: px(6.0),
                right: px(0.0),
                bottom: px(6.0),
                left: px(0.0),
            },
            body_gap: px(12.0),
            body_color: p.foreground,
            footer_gap: px(8.0),
            close_size: px(28.0),
            close_radius: px(6.0),
            close_bg: TRANSPARENT,
            close_hover_bg: p.fill_hover,
            close_press_bg: p.fill_pressed,
            close_fg: p.foreground_secondary,
            close_hover_fg: p.foreground,
            close_focus_ring: FocusRingStyle::solid(p.focus, px(2.0), px(1.0)),
            resize_handle_thickness: px(4.0),
            resize_handle_bg: TRANSPARENT,
            resize_handle_hover_bg: color_with_alpha(p.primary, 0.35),
            resize_handle_active_bg: p.primary,
        }
    }

    fn bottom_sheet_style(&self, _spec: BottomSheetSpec<'_>) -> BottomSheetStyle {
        let p = &self.palette;
        BottomSheetStyle {
            padding: px(20.0),
            gap: px(12.0),
            top_radius: px(16.0),
            max_width: px(640.0),
            bg: p.surface_raised,
            fg: p.foreground,
            border_width: px(1.0),
            border_color: p.edge,
            shadows: Rc::clone(&self.overlay_shadow),
            backdrop_bg: p.scrim,
            handle_width: px(36.0),
            handle_height: px(4.0),
            handle_radius: px(999.0),
            handle_bg: p.edge_strong,
            title_fg: p.foreground,
            title_size: px(18.0),
            title_weight: 600,
            description_fg: p.foreground_secondary,
            description_size: px(13.0),
            description_weight: 400,
            close_fg: p.foreground_secondary,
            close_hover_fg: p.foreground,
            close_hover_bg: p.fill_hover,
            close_radius: px(8.0),
        }
    }

    fn toast_style(&self, spec: ToastSpec<'_>) -> ToastStyle {
        let p = &self.palette;
        let (width, pad) = match spec.size {
            ControlSize::Sm => (px(300.0), px(12.0)),
            ControlSize::Md => (px(360.0), px(14.0)),
            ControlSize::Lg => (px(420.0), px(16.0)),
        };
        let tone = spec.variant.unwrap_or(match spec.kind {
            ToastKind::Info => "info",
            ToastKind::Success => "success",
            ToastKind::Warning => "warning",
            ToastKind::Error => "error",
            ToastKind::Loading => "loading",
        });
        let icon_fg = match tone {
            "success" => p.success,
            "warning" => p.warning,
            "error" => p.error,
            "info" | "loading" => p.primary,
            _ => p.foreground_secondary,
        };
        ToastStyle {
            width: width.into(),
            min_height: px(48.0),
            padding: Edges::all(pad),
            gap: px(12.0),
            radius: px(12.0),
            bg: Fill::Solid(p.surface_raised),
            border_width: px(1.0),
            border_style: BorderStyle::Solid,
            border_color: p.edge,
            shadows: Rc::clone(&self.overlay_shadow),
            message_fg: p.foreground,
            message_size: px(14.0),
            message_weight: 500,
            description_fg: p.foreground_secondary,
            description_size: px(12.5),
            description_weight: 400,
            icon_size: px(18.0),
            icon_fg,
            close_size: px(24.0),
            close_radius: px(6.0),
            close_fg: p.foreground_secondary,
            close_hover_bg: Fill::Solid(p.fill_hover),
            close_hover_fg: p.foreground,
            close_press_bg: Fill::Solid(p.fill_pressed),
            close_focus_ring: FocusRingStyle::solid(p.focus, px(2.0), px(1.0)),
            backdrop: None,
        }
    }

    fn calendar_style(&self, spec: CalendarSpec<'_>) -> CalendarStyle {
        let p = &self.palette;
        let mut style = CalendarStyle {
            width: px(304.0),
            padding: Edges::all(px(12.0)),
            gap: px(8.0),
            radius: px(12.0),
            bg: Fill::Solid(p.surface),
            border_width: px(1.0),
            border_style: BorderStyle::Solid,
            border_color: p.edge,
            shadows: Rc::clone(&self.empty_shadows),
            header_gap: px(4.0),
            header_fg: p.foreground,
            header_font_size: px(14.0),
            header_font_weight: 600,
            nav_size: px(28.0),
            nav_radius: px(8.0),
            nav_bg: Fill::Solid(TRANSPARENT),
            nav_hover_bg: Fill::Solid(p.fill_hover),
            nav_pressed_bg: Fill::Solid(p.fill_pressed),
            nav_fg: p.foreground_muted,
            nav_hover_fg: p.foreground,
            weekday_fg: p.foreground_muted,
            weekday_font_size: px(11.0),
            weekday_font_weight: 500,
            cell_height: px(34.0),
            cell_radius: px(8.0),
            cell_bg: Fill::Solid(TRANSPARENT),
            cell_hover_bg: Fill::Solid(p.fill_hover),
            cell_selected_bg: Fill::Solid(p.primary),
            cell_range_bg: Fill::Solid(color_with_alpha(p.primary, 0.14)),
            cell_fg: p.foreground,
            cell_outside_fg: p.foreground_muted,
            cell_outside_opacity: 0.62,
            cell_selected_fg: p.on_primary,
            cell_range_fg: p.foreground,
            cell_disabled_fg: p.foreground_disabled,
            cell_disabled_opacity: 0.45,
            cell_today_ring: p.primary,
            cell_today_border_width: px(1.5),
            cell_font_size: px(13.0),
            cell_font_weight: 500,
            day_label_fg: p.foreground_muted,
            day_label_font_size: px(9.0),
            footer_gap: px(8.0),
            footer_border: p.edge,
            footer_action_fg: p.primary,
            focus_ring: FocusRingStyle::solid(p.focus, px(2.0), px(1.0)),
        };

        match spec.variant {
            Some("plain") => {
                style.bg = Fill::Solid(TRANSPARENT);
                style.border_width = px(0.0);
                style.border_style = BorderStyle::None;
                style.border_color = TRANSPARENT;
                style.radius = px(0.0);
                style.padding = Edges::all(px(0.0));
            }
            Some("compact") => {
                style.width = px(288.0);
                style.padding = Edges::all(px(8.0));
                style.gap = px(6.0);
                style.cell_height = px(32.0);
            }
            _ => {}
        }

        style
    }

    fn date_picker_style(
        &self,
        spec: DatePickerSpec<'_>,
        state: DatePickerState,
    ) -> DatePickerStyle {
        let p = &self.palette;
        let (height, pad_x, font_size) = match spec.size {
            ControlSize::Sm => (px(28.0), px(8.0), px(12.5)),
            ControlSize::Md => (px(34.0), px(10.0), px(13.5)),
            ControlSize::Lg => (px(40.0), px(12.0), px(14.5)),
        };

        let (mut bg, mut border_color) = match spec.variant {
            Some("ghost") => (TRANSPARENT, TRANSPARENT),
            Some("subtle") | Some("filled") => (p.muted_surface, p.edge_subtle),
            _ => (p.surface, p.edge),
        };
        let mut value_color = p.foreground;
        let mut placeholder_color = p.foreground_muted;
        let mut icon_color = p.foreground_muted;
        let mut opacity = 1.0_f32;
        let mut cursor = Cursor::Pointer;

        if state.disabled {
            bg = p.surface_disabled;
            border_color = p.edge_subtle;
            value_color = p.foreground_disabled;
            placeholder_color = p.foreground_disabled;
            icon_color = p.foreground_disabled;
            opacity = 0.6;
            cursor = Cursor::Default;
        } else {
            if state.hovered {
                bg = p.fill_hover;
                if spec.variant != Some("ghost") {
                    border_color = p.edge_strong;
                }
            }
            if state.open || state.focused {
                border_color = p.primary;
            }
            if state.invalid {
                border_color = p.error;
            }
        }

        DatePickerStyle {
            min_width: px(120.0),
            height,
            padding: Edges {
                top: px(0.0),
                right: pad_x,
                bottom: px(0.0),
                left: pad_x,
            },
            gap: px(8.0),
            radius: px(8.0),
            bg: Fill::Solid(bg),
            border_width: px(1.0),
            border_style: BorderStyle::Solid,
            border_color,
            shadows: Rc::clone(&self.empty_shadows),
            opacity,
            cursor,
            focus_ring: FocusRingStyle::solid(p.focus, px(2.0), px(1.0)),
            value_color,
            value_font_size: font_size,
            value_font_weight: 400,
            placeholder_color,
            icon_color,
            icon_size: px(14.0),
            clear_radius: px(4.0),
            clear_bg: Fill::Solid(TRANSPARENT),
            clear_hover_bg: Fill::Solid(p.fill_hover),
            clear_fg: p.foreground_muted,
            clear_hover_fg: p.foreground,
            popup_padding: Edges::all(px(12.0)),
            popup_radius: px(12.0),
            popup_bg: Fill::Solid(p.surface_raised),
            popup_border_width: px(1.0),
            popup_border_style: BorderStyle::Solid,
            popup_border_color: p.edge_subtle,
            popup_shadows: Rc::clone(&self.overlay_shadow),
            transition_duration: solor_widgets::appearance::DEFAULT_TRANSITION_DURATION,
        }
    }

    fn year_calendar_style(&self, spec: YearCalendarSpec<'_>) -> YearCalendarStyle {
        let p = &self.palette;
        let mut style = YearCalendarStyle {
            padding: Edges::all(px(16.0)),
            gap: px(12.0),
            radius: px(12.0),
            bg: Fill::Solid(p.surface),
            border_width: px(1.0),
            border_style: BorderStyle::Solid,
            border_color: p.edge,
            text_color: p.foreground,
            header_gap: px(8.0),
            header_fg: p.foreground,
            header_font_size: px(18.0),
            header_font_weight: 700,
            nav_size: px(28.0),
            nav_radius: px(8.0),
            nav_bg: Fill::Solid(TRANSPARENT),
            nav_hover_bg: Fill::Solid(p.fill_hover),
            nav_pressed_bg: Fill::Solid(p.fill_pressed),
            nav_fg: p.foreground_muted,
            nav_hover_fg: p.foreground,
            card_padding: Edges::all(px(12.0)),
            card_radius: px(12.0),
            card_border_width: px(1.0),
            card_border_style: BorderStyle::Solid,
            card_border_color: p.edge,
            card_hover_border_color: p.edge_strong,
            card_bg: Fill::Solid(p.surface),
            card_hover_bg: Fill::Solid(p.surface_raised),
            month_header_fg: p.foreground,
            month_header_hover_fg: p.primary,
            month_header_font_size: px(13.0),
            month_header_font_weight: 600,
            weekday_fg: p.foreground_muted,
            weekday_font_size: px(10.0),
            weekday_font_weight: 500,
            cell_height: px(22.0),
            cell_height_with_dots: px(26.0),
            cell_gap: px(1.0),
            cell_radius: px(6.0),
            cell_bg: TRANSPARENT,
            cell_hover_bg: p.fill_hover,
            cell_selected_bg: p.primary,
            cell_range_bg: color_with_alpha(p.primary, 0.14),
            cell_fg: p.foreground,
            cell_selected_fg: p.on_primary,
            cell_range_fg: p.foreground,
            cell_disabled_fg: p.foreground_disabled,
            cell_disabled_opacity: 0.45,
            cell_today_ring: p.primary,
            cell_today_border_width: px(1.25),
            cell_font_size: px(11.0),
            cell_font_weight: 500,
            event_dot_color: p.primary,
            event_dot_size: px(3.5),
            focus_ring: FocusRingStyle::solid(p.focus, px(2.0), px(1.0)),
        };

        match spec.variant {
            Some("plain") => {
                style.bg = Fill::Solid(TRANSPARENT);
                style.border_width = px(0.0);
                style.border_style = BorderStyle::None;
                style.border_color = TRANSPARENT;
                style.radius = px(0.0);
                style.padding = Edges::all(px(0.0));
            }
            Some("compact") => {
                style.padding = Edges::all(px(10.0));
                style.gap = px(8.0);
                style.card_padding = Edges::all(px(8.0));
                style.card_radius = px(10.0);
            }
            _ => {}
        }

        style
    }

    fn avatar_style(&self, spec: AvatarSpec<'_>) -> AvatarStyle {
        let p = &self.palette;
        let (side, fallback_font_size, status_size, overflow_font_size) = match spec.size {
            ControlSize::Sm => (px(26.0), px(10.5), px(8.0), px(10.0)),
            ControlSize::Md => (px(34.0), px(13.0), px(10.0), px(12.0)),
            ControlSize::Lg => (px(44.0), px(16.0), px(12.0), px(13.5)),
        };
        let radius = match spec.shape {
            AvatarShape::Circle => px(999.0),
            AvatarShape::Rounded => px((side.get() * 0.24).clamp(6.0, 14.0)),
        };
        let icon_size = px((side.get() * 0.48).clamp(12.0, 24.0));

        let (bg, border_width, border_color, fallback_fg) = match spec.variant {
            Some("subtle") => (
                p.surface_sunken,
                px(1.0),
                p.edge_subtle,
                p.foreground_secondary,
            ),
            Some("primary") => (
                p.primary_subtle,
                px(1.0),
                p.primary_edge,
                p.primary_foreground,
            ),
            Some("accent") => (
                color_with_alpha(p.accent, 0.16),
                px(1.0),
                color_with_alpha(p.accent, 0.35),
                p.accent,
            ),
            Some("bordered") => (p.surface, px(1.5), p.edge_strong, p.foreground),
            _ => (p.fill_hover, px(1.0), TRANSPARENT, p.foreground_secondary),
        };

        AvatarStyle {
            size: side,
            radius,
            bg: Fill::Solid(bg),
            border_width,
            border_style: if border_width.get() > 0.0 && border_color.alpha > 0 {
                BorderStyle::Solid
            } else {
                BorderStyle::None
            },
            border_color,
            opacity: 1.0,
            fallback_fg,
            fallback_font_size,
            fallback_font_weight: 600,
            icon_size,
            image_opacity: 1.0,
            status_size,
            status_ring_width: px(2.0),
            status_ring_color: p.surface,
            status_online: p.success,
            status_busy: p.error,
            status_away: p.warning,
            status_offline: p.foreground_muted,
            overflow_bg: Fill::Solid(p.muted_surface),
            overflow_fg: p.foreground_secondary,
            overflow_font_size,
            overflow_font_weight: 600,
            group_ring_width: px(2.0),
            group_ring_color: p.surface,
        }
    }

    fn skeleton_style(&self, spec: SkeletonSpec<'_>) -> SkeletonStyle {
        let p = &self.palette;
        let (gap, line_height, line_radius) = match spec.size {
            ControlSize::Sm => (px(6.0), px(10.0), px(5.0)),
            ControlSize::Md => (px(8.0), px(13.0), px(6.0)),
            ControlSize::Lg => (px(10.0), px(16.0), px(7.0)),
        };
        let (base_color, highlight_color) = match spec.variant {
            Some("subtle") => (p.surface_sunken, p.fill_hover),
            _ => (p.fill_hover, p.surface_raised),
        };
        SkeletonStyle {
            gap,
            block_radius: px(8.0),
            line_height,
            line_radius,
            base_color,
            highlight_color,
            opacity: 1.0,
        }
    }

    fn empty_state_style(&self, spec: EmptyStateSpec<'_>) -> EmptyStateStyle {
        let p = &self.palette;
        let (pad_x, pad_y, gap, icon_box, title_size, desc_size) = match spec.size {
            ControlSize::Sm => (px(18.0), px(20.0), px(10.0), px(36.0), px(14.0), px(12.0)),
            ControlSize::Md => (px(28.0), px(32.0), px(14.0), px(48.0), px(15.0), px(13.0)),
            ControlSize::Lg => (px(36.0), px(42.0), px(16.0), px(58.0), px(16.5), px(13.5)),
        };
        let (bg, border_width, border_style, border_color) = match spec.variant {
            Some("card") => (p.surface, px(1.0), BorderStyle::Solid, p.edge),
            Some("dashed") => (
                p.surface_sunken,
                px(1.0),
                BorderStyle::Dashed,
                p.edge_strong,
            ),
            _ => (TRANSPARENT, px(0.0), BorderStyle::None, TRANSPARENT),
        };
        EmptyStateStyle {
            padding: Edges {
                top: pad_y,
                right: pad_x,
                bottom: pad_y,
                left: pad_x,
            },
            gap,
            radius: px(12.0),
            bg: Fill::Solid(bg),
            border_width,
            border_style,
            border_color,
            opacity: 1.0,
            icon_box_size: icon_box,
            icon_radius: px(icon_box.get() * 0.5),
            icon_bg: Fill::Solid(p.muted_surface),
            icon_border_width: px(1.0),
            icon_border_color: p.edge_subtle,
            icon_fg: p.foreground_secondary,
            icon_glyph_size: px((icon_box.get() * 0.45).clamp(16.0, 28.0)),
            title_fg: p.foreground,
            title_font_size: title_size,
            title_font_weight: 600,
            description_fg: p.foreground_secondary,
            description_font_size: desc_size,
            description_font_weight: 400,
            actions_gap: px(8.0),
        }
    }

    fn breadcrumb_style(&self, spec: BreadcrumbSpec<'_>) -> BreadcrumbStyle {
        let p = &self.palette;
        let (gap, separator_size, icon_size) = match spec.size {
            ControlSize::Sm => (px(2.0), px(11.0), px(12.0)),
            ControlSize::Md => (px(4.0), px(12.0), px(14.0)),
            ControlSize::Lg => (px(6.0), px(13.5), px(16.0)),
        };
        BreadcrumbStyle {
            gap,
            opacity: 1.0,
            separator_size,
            separator_fg: p.foreground_muted,
            icon_size,
            transition_duration: Duration::from_millis(120),
        }
    }

    fn breadcrumb_item_style(
        &self,
        spec: BreadcrumbSpec<'_>,
        state: BreadcrumbItemState,
    ) -> BreadcrumbItemStyle {
        let p = &self.palette;
        let (height, padding_x, font_size, ellipsis_font) = match spec.size {
            ControlSize::Sm => (px(22.0), px(5.0), px(12.0), px(12.0)),
            ControlSize::Md => (px(26.0), px(6.0), px(13.5), px(13.0)),
            ControlSize::Lg => (px(30.0), px(8.0), px(14.5), px(14.0)),
        };
        let subtle = spec.variant == Some("subtle");
        let (bg, fg, font_weight, opacity) = if state.current {
            (TRANSPARENT, p.foreground, 600, 1.0)
        } else if state.disabled {
            (TRANSPARENT, p.foreground_disabled, 400, 0.6)
        } else if state.pressed {
            (
                p.fill_pressed,
                p.foreground,
                if state.ellipsis { 500 } else { 400 },
                1.0,
            )
        } else if state.hovered {
            (
                p.fill_hover,
                p.foreground,
                if state.ellipsis { 500 } else { 400 },
                1.0,
            )
        } else {
            let rest_fg = if subtle && !state.ellipsis {
                p.foreground_muted
            } else {
                p.foreground_secondary
            };
            (
                TRANSPARENT,
                rest_fg,
                if state.ellipsis { 500 } else { 400 },
                1.0,
            )
        };

        BreadcrumbItemStyle {
            height,
            min_width: state.ellipsis.then_some(height),
            padding_x,
            gap: px(5.0),
            radius: px(6.0),
            bg: Fill::Solid(bg),
            fg,
            font_size: if state.ellipsis {
                ellipsis_font
            } else {
                font_size
            },
            font_weight,
            opacity,
            focus_ring: if state.focused && !state.disabled {
                FocusRingStyle::solid(p.focus, px(2.0), px(2.0))
            } else {
                FocusRingStyle::NONE
            },
        }
    }

    fn disclosure_style(
        &self,
        spec: DisclosureSpec<'_>,
        state: DisclosureState,
    ) -> DisclosureStyle {
        let p = &self.palette;
        let (trigger_h, trigger_px, trigger_gap, icon_sz, title_sz, content_p) = match spec.size {
            ControlSize::Sm => (px(32.0), px(10.0), px(6.0), px(14.0), px(13.0), px(10.0)),
            ControlSize::Md => (px(40.0), px(12.0), px(8.0), px(16.0), px(14.0), px(12.0)),
            ControlSize::Lg => (px(50.0), px(18.0), px(10.0), px(18.0), px(15.0), px(16.0)),
        };

        let (root_bg, root_bw, root_bc, divider_color, shadows) = match spec.variant {
            Some("ghost") => (
                TRANSPARENT,
                px(0.0),
                TRANSPARENT,
                TRANSPARENT,
                Rc::clone(&self.empty_shadows),
            ),
            Some("card") => (
                p.surface_raised,
                px(1.0),
                p.edge,
                p.edge_subtle,
                Rc::clone(&self.control_shadow),
            ),
            _ => (
                p.surface,
                px(1.0),
                p.edge,
                p.edge_subtle,
                Rc::clone(&self.empty_shadows),
            ),
        };

        let trigger_bg = if state.disabled {
            TRANSPARENT
        } else if state.pressed {
            p.fill_pressed
        } else if state.hovered {
            p.fill_hover
        } else {
            TRANSPARENT
        };

        DisclosureStyle {
            root_radius: px(8.0),
            root_bg: Fill::Solid(root_bg),
            root_backdrop: None,
            root_border_width: root_bw,
            root_border_style: if root_bw.get() > 0.0 {
                BorderStyle::Solid
            } else {
                BorderStyle::None
            },
            root_border_color: root_bc,
            root_gap: px(0.0),
            root_shadows: shadows,
            trigger_height: trigger_h,
            trigger_padding_x: trigger_px,
            trigger_gap,
            trigger_radius: px(8.0),
            flatten_trigger_bottom_when_open: spec.variant != Some("ghost"),
            trigger_bg: Fill::Solid(trigger_bg),
            trigger_opacity: if state.disabled { 0.45 } else { 1.0 },
            trigger_cursor: if state.disabled {
                Cursor::NotAllowed
            } else {
                Cursor::Pointer
            },
            focus_ring: if state.focused && !state.disabled {
                FocusRingStyle::solid(p.focus, px(2.0), px(2.0))
            } else {
                FocusRingStyle::NONE
            },
            chevron_size: icon_sz,
            chevron_fg: if !state.disabled && (state.hovered || state.open) {
                p.foreground
            } else {
                p.foreground_muted
            },
            icon_size: icon_sz,
            icon_fg: p.foreground_secondary,
            title_fg: p.foreground,
            title_font_size: title_sz,
            title_font_weight: 500,
            content_padding_x: content_p,
            content_padding_y: content_p,
            content_bg: Fill::Solid(TRANSPARENT),
            content_divider_color: divider_color,
            content_fg: p.foreground_secondary,
            content_font_size: title_sz,
        }
    }

    fn accordion_style(&self, spec: AccordionSpec<'_>) -> AccordionStyle {
        let p = &self.palette;
        match spec.variant {
            Some("bordered") => AccordionStyle {
                gap: px(0.0),
                radius: px(8.0),
                bg: Fill::Solid(p.surface),
                backdrop: None,
                border_width: px(1.0),
                border_style: BorderStyle::Solid,
                border_color: p.edge,
                hide_last_divider: true,
            },
            Some("card") => AccordionStyle {
                gap: px(8.0),
                radius: px(0.0),
                bg: Fill::Solid(TRANSPARENT),
                backdrop: None,
                border_width: px(0.0),
                border_style: BorderStyle::None,
                border_color: TRANSPARENT,
                hide_last_divider: false,
            },
            Some("ghost") => AccordionStyle {
                gap: px(2.0),
                radius: px(0.0),
                bg: Fill::Solid(TRANSPARENT),
                backdrop: None,
                border_width: px(0.0),
                border_style: BorderStyle::None,
                border_color: TRANSPARENT,
                hide_last_divider: false,
            },
            _ => AccordionStyle {
                gap: px(0.0),
                radius: px(0.0),
                bg: Fill::Solid(TRANSPARENT),
                backdrop: None,
                border_width: px(0.0),
                border_style: BorderStyle::None,
                border_color: TRANSPARENT,
                hide_last_divider: false,
            },
        }
    }

    fn accordion_item_style(
        &self,
        spec: AccordionSpec<'_>,
        state: DisclosureState,
    ) -> AccordionItemStyle {
        let p = &self.palette;
        let (trigger_h, trigger_px, trigger_gap, icon_sz, title_sz, content_px, content_py) =
            match spec.size {
                ControlSize::Sm => (
                    px(34.0),
                    px(12.0),
                    px(8.0),
                    px(14.0),
                    px(13.0),
                    px(12.0),
                    px(8.0),
                ),
                ControlSize::Md => (
                    px(44.0),
                    px(16.0),
                    px(10.0),
                    px(16.0),
                    px(14.0),
                    px(16.0),
                    px(12.0),
                ),
                ControlSize::Lg => (
                    px(52.0),
                    px(20.0),
                    px(12.0),
                    px(18.0),
                    px(15.0),
                    px(20.0),
                    px(14.0),
                ),
            };

        let (item_radius, item_bg, item_bw, item_bc, item_divider_w, trigger_radius, shadows) =
            match spec.variant {
                Some("card") => (
                    px(8.0),
                    p.surface_raised,
                    px(1.0),
                    p.edge,
                    px(0.0),
                    px(8.0),
                    Rc::clone(&self.control_shadow),
                ),
                Some("ghost") => (
                    px(8.0),
                    TRANSPARENT,
                    px(0.0),
                    TRANSPARENT,
                    px(0.0),
                    px(8.0),
                    Rc::clone(&self.empty_shadows),
                ),
                _ => (
                    px(0.0),
                    TRANSPARENT,
                    px(0.0),
                    p.edge_subtle,
                    px(1.0),
                    px(0.0),
                    Rc::clone(&self.empty_shadows),
                ),
            };

        let trigger_bg = if state.disabled {
            TRANSPARENT
        } else if state.pressed {
            p.fill_pressed
        } else if state.hovered {
            p.fill_hover
        } else {
            TRANSPARENT
        };

        AccordionItemStyle {
            item_radius,
            item_bg: Fill::Solid(item_bg),
            item_backdrop: None,
            item_border_width: item_bw,
            item_border_style: if item_bw.get() > 0.0 {
                BorderStyle::Solid
            } else {
                BorderStyle::None
            },
            item_border_color: item_bc,
            item_divider_width: item_divider_w,
            item_shadows: shadows,
            trigger_height: trigger_h,
            trigger_padding_x: trigger_px,
            trigger_gap,
            trigger_radius,
            flatten_trigger_bottom_when_open: spec.variant == Some("card"),
            trigger_bg: Fill::Solid(trigger_bg),
            trigger_opacity: if state.disabled { 0.45 } else { 1.0 },
            trigger_cursor: if state.disabled {
                Cursor::NotAllowed
            } else {
                Cursor::Pointer
            },
            focus_ring: if state.focused && !state.disabled {
                FocusRingStyle::solid(p.focus, px(2.0), px(2.0))
            } else {
                FocusRingStyle::NONE
            },
            chevron_size: icon_sz,
            chevron_fg: if !state.disabled && (state.hovered || state.open) {
                p.foreground
            } else {
                p.foreground_muted
            },
            icon_size: icon_sz,
            icon_fg: p.foreground_secondary,
            title_fg: p.foreground,
            title_font_size: title_sz,
            title_font_weight: 500,
            content_padding_x: content_px,
            content_padding_y: content_py,
            content_bg: Fill::Solid(TRANSPARENT),
            content_fg: p.foreground_secondary,
            content_font_size: title_sz,
        }
    }

    fn pagination_style(&self, spec: PaginationSpec<'_>) -> PaginationStyle {
        let p = &self.palette;
        let (gap, control_height, summary_font_size, icon_size) = match spec.size {
            ControlSize::Sm => (px(4.0), px(24.0), px(12.0), px(13.0)),
            ControlSize::Md => (px(6.0), px(30.0), px(12.5), px(14.0)),
            ControlSize::Lg => (px(8.0), px(36.0), px(13.5), px(15.0)),
        };
        PaginationStyle {
            gap,
            icon_size,
            summary_fg: p.foreground_secondary,
            summary_disabled_fg: p.foreground_disabled,
            summary_font_size,
            control_height,
            opacity: 1.0,
            transition_duration: Duration::from_millis(120),
        }
    }

    fn pagination_item_style(
        &self,
        spec: PaginationSpec<'_>,
        kind: PaginationItemKind,
        state: PaginationItemState,
    ) -> PaginationItemStyle {
        let p = &self.palette;
        let (dim, pad_x, font_size, ellipsis_min_w) = match spec.size {
            ControlSize::Sm => (px(24.0), px(6.0), px(12.0), px(22.0)),
            ControlSize::Md => (px(30.0), px(8.0), px(13.0), px(28.0)),
            ControlSize::Lg => (px(36.0), px(10.0), px(14.0), px(32.0)),
        };
        let radius = if spec.variant == Some("pill") {
            px(999.0)
        } else {
            px(6.0)
        };
        let is_outlined = spec.variant == Some("outlined");
        let is_ghost = spec.variant == Some("ghost");

        let (bg, fg, border_color, font_weight, opacity) = match kind {
            PaginationItemKind::ActivePage => {
                let (base_bg, base_fg, base_bc, hov_bg, hov_bc) = if is_outlined {
                    (
                        p.primary_subtle,
                        p.primary_foreground,
                        p.primary,
                        p.primary_subtle,
                        p.primary_hover,
                    )
                } else if is_ghost {
                    (
                        p.primary_subtle,
                        p.primary_foreground,
                        TRANSPARENT,
                        p.primary_subtle,
                        TRANSPARENT,
                    )
                } else {
                    (
                        p.primary,
                        p.on_primary,
                        p.primary,
                        p.primary_hover,
                        p.primary_hover,
                    )
                };
                if state.disabled {
                    (base_bg, base_fg, base_bc, 600, 0.6)
                } else if state.hovered || state.pressed {
                    (hov_bg, base_fg, hov_bc, 600, 1.0)
                } else {
                    (base_bg, base_fg, base_bc, 600, 1.0)
                }
            }
            PaginationItemKind::NavButton => {
                let rest_bg = if is_outlined { p.surface } else { TRANSPARENT };
                let rest_bc = if is_ghost {
                    TRANSPARENT
                } else if is_outlined {
                    p.edge
                } else {
                    p.edge_subtle
                };
                if state.disabled {
                    (rest_bg, p.foreground_disabled, rest_bc, 500, 0.45)
                } else if state.pressed {
                    (p.fill_pressed, p.foreground, p.edge, 500, 1.0)
                } else if state.hovered {
                    (
                        p.fill_hover,
                        p.foreground,
                        if is_ghost { TRANSPARENT } else { p.edge },
                        500,
                        1.0,
                    )
                } else {
                    (rest_bg, p.foreground_secondary, rest_bc, 500, 1.0)
                }
            }
            PaginationItemKind::Ellipsis => {
                if state.disabled {
                    (TRANSPARENT, p.foreground_disabled, TRANSPARENT, 500, 0.5)
                } else if state.pressed {
                    (p.fill_pressed, p.foreground, TRANSPARENT, 500, 1.0)
                } else if state.hovered {
                    (p.fill_hover, p.foreground, TRANSPARENT, 500, 1.0)
                } else {
                    (TRANSPARENT, p.foreground_muted, TRANSPARENT, 500, 1.0)
                }
            }
            PaginationItemKind::Page => {
                let rest_bg = if is_outlined { p.surface } else { TRANSPARENT };
                let rest_bc = if is_outlined { p.edge } else { TRANSPARENT };
                if state.disabled {
                    (rest_bg, p.foreground_disabled, rest_bc, 500, 0.55)
                } else if state.pressed {
                    (p.fill_pressed, p.foreground, rest_bc, 500, 1.0)
                } else if state.hovered {
                    (p.fill_hover, p.foreground, rest_bc, 500, 1.0)
                } else {
                    (rest_bg, p.foreground_secondary, rest_bc, 500, 1.0)
                }
            }
        };

        let is_ellipsis = kind == PaginationItemKind::Ellipsis;
        let is_nav = kind == PaginationItemKind::NavButton;
        let border_width = if is_ellipsis { px(0.0) } else { px(1.0) };

        PaginationItemStyle {
            width: is_nav.then_some(dim),
            min_width: if is_ellipsis { ellipsis_min_w } else { dim },
            height: dim,
            padding_x: if is_nav {
                px(0.0)
            } else if is_ellipsis {
                px(4.0)
            } else {
                pad_x
            },
            radius,
            border_width,
            border_style: if border_width.get() > 0.0 && border_color.alpha > 0 {
                BorderStyle::Solid
            } else {
                BorderStyle::None
            },
            border_color,
            bg: Fill::Solid(bg),
            fg,
            font_size,
            font_weight,
            opacity,
            focus_ring: if state.focused && !state.disabled {
                FocusRingStyle::solid(p.focus, px(2.0), px(2.0))
            } else {
                FocusRingStyle::NONE
            },
        }
    }

    fn scroll_area_style(&self, spec: ScrollAreaSpec<'_>) -> ScrollAreaStyle {
        let p = &self.palette;
        let mut style = ScrollAreaStyle {
            shell_bg: Fill::Solid(TRANSPARENT),
            shell_border_width: px(0.0),
            shell_border_style: BorderStyle::None,
            shell_border_color: TRANSPARENT,
            shell_radius: px(0.0),
            viewport_padding: Edges::all(px(0.0)),
            track_size: px(10.0),
            track_padding: px(2.0),
            track_radius: px(5.0),
            track_bg: TRANSPARENT,
            track_hover_bg: color_with_alpha(p.fill_hover, 0.55),
            thumb_width_rest: px(4.0),
            thumb_width_active: px(6.0),
            thumb_min_length: px(24.0),
            thumb_radius: px(4.0),
            thumb_bg_rest: color_with_alpha(p.foreground_muted, 0.42),
            thumb_bg_hover: color_with_alpha(p.foreground_muted, 0.72),
            thumb_bg_drag: color_with_alpha(p.primary, 0.85),
            corner_bg: TRANSPARENT,
        };

        match spec.size {
            ControlSize::Sm => {
                style.track_size = px(8.0);
                style.track_padding = px(1.5);
                style.track_radius = px(4.0);
                style.thumb_width_rest = px(3.0);
                style.thumb_width_active = px(5.0);
                style.thumb_min_length = px(20.0);
                style.thumb_radius = px(3.0);
            }
            ControlSize::Md => {}
            ControlSize::Lg => {
                style.track_size = px(12.0);
                style.track_padding = px(2.0);
                style.track_radius = px(6.0);
                style.thumb_width_rest = px(5.0);
                style.thumb_width_active = px(8.0);
                style.thumb_min_length = px(28.0);
                style.thumb_radius = px(5.0);
            }
        }

        match spec.variant {
            Some("thin") => {
                style.track_size = px(8.0);
                style.track_padding = px(1.5);
                style.track_radius = px(4.0);
                style.thumb_width_rest = px(3.0);
                style.thumb_width_active = px(5.0);
                style.thumb_min_length = px(20.0);
                style.thumb_radius = px(3.0);
            }
            Some("classic") => {
                style.track_size = px(12.0);
                style.track_padding = px(2.0);
                style.track_radius = px(6.0);
                style.track_bg = color_with_alpha(p.fill_hover, 0.45);
                style.track_hover_bg = color_with_alpha(p.fill_hover, 0.85);
                style.thumb_width_rest = px(6.0);
                style.thumb_width_active = px(8.0);
                style.thumb_min_length = px(28.0);
            }
            _ => {}
        }

        style
    }

    fn split_pane_style(&self, spec: SplitPaneSpec<'_>) -> SplitPaneStyle {
        let p = &self.palette;
        let mut style = SplitPaneStyle {
            root_bg: Fill::Solid(TRANSPARENT),
            first_bg: Fill::Solid(TRANSPARENT),
            second_bg: Fill::Solid(TRANSPARENT),
            handle_thickness: px(1.0),
            handle_active_thickness: px(3.0),
            handle_rest_bg: p.edge,
            handle_hover_bg: p.primary,
            handle_pressed_bg: p.primary_pressed,
            handle_focus_bg: p.focus,
            handle_focus_ring: p.focus,
            handle_disabled_opacity: 0.45,
            show_grip: false,
            grip_thickness: px(4.0),
            grip_length: px(28.0),
            grip_radius: px(2.0),
            grip_rest_bg: p.edge_strong,
            grip_hover_bg: p.primary,
            grip_pressed_bg: p.primary_pressed,
        };

        match spec.variant {
            Some("ghost") => {
                style.handle_rest_bg = TRANSPARENT;
            }
            Some("grip") => {
                style.show_grip = true;
                style.handle_thickness = px(6.0);
                style.handle_active_thickness = px(6.0);
                style.handle_rest_bg = p.canvas;
                style.handle_hover_bg = p.fill_hover;
                style.handle_pressed_bg = p.fill_pressed;
            }
            _ => {}
        }

        style
    }

    fn title_bar_style(&self, spec: TitleBarSpec<'_>) -> TitleBarStyle {
        let p = &self.palette;
        let is_compact = spec.variant == Some("compact") || spec.size == ControlSize::Sm;
        let is_lg = spec.size == ControlSize::Lg && spec.variant != Some("compact");
        let is_transparent = spec.variant == Some("transparent");
        let is_windows = spec.platform == TitleBarPlatform::Windows;

        let (height, pad_x, gap, title_size, btn_dim) = if is_compact {
            (px(34.0), px(6.0), px(6.0), px(12.0), px(24.0))
        } else if is_lg {
            (px(48.0), px(12.0), px(10.0), px(14.0), px(32.0))
        } else {
            (px(40.0), px(8.0), px(8.0), px(13.0), px(28.0))
        };

        let (bg, border_width, border_style, border_color) = if is_transparent {
            (TRANSPARENT, px(0.0), BorderStyle::None, TRANSPARENT)
        } else {
            (p.surface, px(1.0), BorderStyle::Solid, p.edge_subtle)
        };

        let (btn_w, btn_h, btn_r, controls_px, controls_gap) = if is_windows {
            (
                px(46.0),
                px((height.get() - border_width.get()).max(0.0)),
                px(0.0),
                px(0.0),
                px(0.0),
            )
        } else {
            (btn_dim, btn_dim, px(6.0), px(4.0), px(4.0))
        };

        TitleBarStyle {
            height,
            bg: Fill::Solid(bg),
            border_width,
            border_style,
            border_color,
            padding_left: pad_x,
            padding_right: pad_x,
            gap,
            leading_padding_x: px(2.0),
            leading_gap: px(6.0),
            center_padding_x: px(4.0),
            center_gap: px(6.0),
            title_fg: p.foreground,
            title_muted_fg: p.foreground_muted,
            title_font_size: title_size,
            title_font_weight: 600,
            trailing_padding_x: px(2.0),
            trailing_gap: px(6.0),
            controls_padding_x: controls_px,
            controls_gap,
            control_button: TitleBarButtonStyle {
                width: btn_w,
                height: btn_h,
                radius: btn_r,
                bg_rest: Fill::Solid(TRANSPARENT),
                fg_rest: p.foreground,
                bg_hover: Fill::Solid(p.fill_hover),
                fg_hover: p.foreground,
                bg_pressed: Fill::Solid(p.fill_pressed),
                fg_pressed: p.foreground,
            },
            close_button: TitleBarButtonStyle {
                width: btn_w,
                height: btn_h,
                radius: btn_r,
                bg_rest: Fill::Solid(TRANSPARENT),
                fg_rest: p.foreground,
                bg_hover: Fill::Solid(p.error),
                fg_hover: p.on_error,
                bg_pressed: Fill::Solid(p.error_pressed),
                fg_pressed: p.on_error,
            },
        }
    }

    fn zoom_view_style(&self, spec: ZoomViewSpec<'_>) -> ZoomViewStyle {
        let p = &self.palette;
        let mut style = ZoomViewStyle {
            radius: px(12.0),
            bg: Fill::Solid(p.surface_sunken),
            border_width: px(1.0),
            border_style: BorderStyle::Solid,
            border_color: p.edge,
            opacity: 1.0,
            focus_ring: FocusRingStyle::solid(p.focus, px(2.0), px(2.0)),
        };

        if spec.variant == Some("plain") {
            style.radius = px(0.0);
            style.bg = Fill::Solid(TRANSPARENT);
            style.border_width = px(0.0);
            style.border_style = BorderStyle::None;
            style.border_color = TRANSPARENT;
        }

        style
    }

    fn number_input_style(
        &self,
        spec: NumberInputSpec<'_>,
        state: NumberInputState,
    ) -> NumberInputStyle {
        let p = &self.palette;
        let (height, pad_x, _gap, font_size, radius) = control_size_metrics(spec.size);
        let is_filled = spec.variant == Some("filled");
        let is_subtle = spec.variant == Some("subtle");
        let invalid = state.invalid || spec.variant == Some("invalid");
        let active = !state.disabled && state.focused;

        let bg = if state.disabled {
            p.surface_disabled
        } else if is_subtle {
            if state.hovered || state.focused {
                p.fill_hover
            } else {
                TRANSPARENT
            }
        } else if is_filled {
            if state.focused {
                p.surface
            } else if state.hovered {
                p.fill_hover
            } else {
                p.muted_surface
            }
        } else {
            p.surface
        };

        let border_color = if state.disabled {
            p.edge_subtle
        } else if invalid {
            p.error
        } else if active {
            p.primary
        } else if is_subtle {
            TRANSPARENT
        } else if state.hovered {
            p.edge_strong
        } else if is_filled {
            p.edge_subtle
        } else {
            p.edge
        };

        let stepper_btn = |hovered: bool, pressed: bool, enabled: bool| -> (Rgba, Rgba, f32) {
            if state.disabled || !enabled {
                (TRANSPARENT, p.foreground_disabled, 0.45)
            } else if pressed {
                (p.fill_pressed, p.foreground, 1.0)
            } else if hovered {
                (p.fill_hover, p.foreground, 1.0)
            } else {
                (TRANSPARENT, p.foreground_secondary, 1.0)
            }
        };
        let (inc_bg, inc_fg, inc_opacity) =
            stepper_btn(state.inc_hovered, state.inc_pressed, state.can_inc);
        let (dec_bg, dec_fg, dec_opacity) =
            stepper_btn(state.dec_hovered, state.dec_pressed, state.can_dec);

        let prefix_fg = if state.disabled {
            p.foreground_disabled
        } else if state.prefix_scrubbing {
            p.primary
        } else if state.prefix_hovered {
            p.foreground
        } else {
            p.foreground_muted
        };

        let affix_size = px((font_size.get() - 1.0).max(11.0));
        NumberInputStyle {
            width: if spec.full_width {
                percent(100.0)
            } else {
                px(160.0).into()
            },
            min_width: px(96.0),
            height,
            radius,
            bg: Fill::Solid(bg),
            border_width: px(1.0),
            border_style: BorderStyle::Solid,
            border_color,
            opacity: if state.disabled { 0.65 } else { 1.0 },
            focus_ring: if state.focus_visible && !state.disabled {
                FocusRingStyle::solid(
                    if invalid {
                        color_with_alpha(p.error, 0.35)
                    } else {
                        p.focus
                    },
                    px(2.0),
                    px(1.0),
                )
            } else {
                FocusRingStyle::NONE
            },
            input_padding_x: pad_x,
            input_fg: if state.disabled {
                p.foreground_disabled
            } else {
                p.foreground
            },
            input_font_size: font_size,
            input_font_weight: 400,
            placeholder_fg: if state.disabled {
                p.foreground_disabled
            } else {
                p.foreground_muted
            },
            caret_fg: if invalid { p.error } else { p.primary },
            caret_width: px(1.5),
            selection_bg: color_with_alpha(p.primary, 0.22),
            prefix_padding_left: px(10.0),
            prefix_padding_right: px(4.0),
            prefix_fg,
            prefix_font_size: affix_size,
            prefix_font_weight: 500,
            suffix_padding_left: px(4.0),
            suffix_padding_right: px(8.0),
            suffix_fg: if state.disabled {
                p.foreground_disabled
            } else {
                p.foreground_muted
            },
            suffix_font_size: affix_size,
            suffix_font_weight: 400,
            stepper_width: match spec.size {
                ControlSize::Sm => px(22.0),
                ControlSize::Md => px(24.0),
                ControlSize::Lg => px(28.0),
            },
            stepper_border_color: p.edge_subtle,
            stepper_bg: Fill::Solid(p.surface_sunken),
            inc_bg: Fill::Solid(inc_bg),
            inc_fg,
            inc_opacity,
            dec_bg: Fill::Solid(dec_bg),
            dec_fg,
            dec_opacity,
            transition_duration: Duration::from_millis(120),
        }
    }

    fn combobox_style(&self, spec: ComboboxSpec<'_>, disabled: bool) -> ComboboxStyle {
        let p = &self.palette;
        let option_min_height = match spec.size {
            ControlSize::Sm => px(28.0),
            ControlSize::Md => px(32.0),
            ControlSize::Lg => px(38.0),
        };
        ComboboxStyle {
            width: if spec.full_width {
                percent(100.0)
            } else {
                px(260.0).into()
            },
            min_width: px(140.0),
            chevron_size: px(14.0),
            chevron_fg: if disabled {
                p.foreground_disabled
            } else {
                p.foreground_muted
            },
            popup_padding_x: px(4.0),
            popup_padding_y: px(4.0),
            popup_radius: px(8.0),
            popup_border_width: px(1.0),
            popup_border_style: BorderStyle::Solid,
            popup_border_color: p.edge,
            popup_bg: Fill::Solid(p.surface_raised),
            popup_shadows: Rc::clone(&self.overlay_shadow),
            group_min_height: px(22.0),
            group_padding: Edges {
                top: px(6.0),
                right: px(10.0),
                bottom: px(2.0),
                left: px(10.0),
            },
            group_font_size: px(11.0),
            group_font_weight: 600,
            group_fg: p.foreground_muted,
            empty_padding_x: px(12.0),
            empty_padding_y: px(10.0),
            empty_font_size: px(12.5),
            empty_fg: p.foreground_muted,
            option_min_height,
        }
    }

    fn combobox_option_style(
        &self,
        spec: ComboboxSpec<'_>,
        state: ComboboxOptionState,
    ) -> ComboboxOptionStyle {
        let p = &self.palette;
        let (min_h, pad_x, font_size) = match spec.size {
            ControlSize::Sm => (px(28.0), px(8.0), px(12.5)),
            ControlSize::Md => (px(32.0), px(10.0), px(13.5)),
            ControlSize::Lg => (px(38.0), px(12.0), px(14.5)),
        };
        let (bg, fg, desc_fg, icon_fg, check_fg) = if state.disabled {
            (
                TRANSPARENT,
                p.foreground_disabled,
                p.foreground_disabled,
                p.foreground_disabled,
                p.foreground_disabled,
            )
        } else if state.selected {
            let bg = if state.highlighted {
                color_mix(p.primary_subtle, p.primary, 0.10)
            } else {
                p.primary_subtle
            };
            (
                bg,
                p.primary_foreground,
                color_with_alpha(p.primary_foreground, 0.76),
                p.primary_foreground,
                p.primary_foreground,
            )
        } else if state.highlighted {
            (
                p.fill_hover,
                p.foreground,
                p.foreground_muted,
                p.foreground_secondary,
                p.primary,
            )
        } else {
            (
                TRANSPARENT,
                p.foreground,
                p.foreground_muted,
                p.foreground_secondary,
                p.primary,
            )
        };
        ComboboxOptionStyle {
            min_height: min_h,
            padding_x: pad_x,
            padding_y: px(5.0),
            gap: px(8.0),
            radius: px(6.0),
            bg: Fill::Solid(bg),
            opacity: 1.0,
            fg,
            font_size,
            font_weight: if state.selected { 500 } else { 400 },
            description_fg: desc_fg,
            description_font_size: px(12.0),
            check_size: px(14.0),
            check_fg,
            icon_size: px(15.0),
            icon_fg,
            cursor: if state.disabled {
                Cursor::NotAllowed
            } else {
                Cursor::Pointer
            },
        }
    }

    fn command_palette_style(&self, spec: CommandPaletteSpec<'_>) -> CommandPaletteStyle {
        let p = &self.palette;
        let compact = spec.variant == Some("compact");
        CommandPaletteStyle {
            backdrop_bg: Fill::Solid(if self.mode.is_dark() {
                Rgba::new(0, 0, 0, 155)
            } else {
                Rgba::new(15, 23, 42, 96)
            }),
            surface_width: if compact { px(480.0) } else { px(560.0) },
            surface_min_width: px(320.0),
            surface_radius: px(12.0),
            surface_border_width: px(1.0),
            surface_border_style: BorderStyle::Solid,
            surface_border_color: p.edge,
            surface_bg: Fill::Solid(p.surface_raised),
            surface_shadows: Rc::clone(&self.overlay_shadow),
            search_height: if compact { px(42.0) } else { px(48.0) },
            search_padding_x: px(14.0),
            search_font_size: if compact { px(14.0) } else { px(15.0) },
            search_fg: p.foreground,
            separator_height: px(1.0),
            separator_bg: Fill::Solid(p.edge_subtle),
            group_min_height: px(24.0),
            group_padding: Edges {
                top: px(8.0),
                right: px(12.0),
                bottom: px(4.0),
                left: px(12.0),
            },
            group_font_size: px(11.0),
            group_font_weight: 600,
            group_fg: p.foreground_muted,
            empty_min_height: px(72.0),
            empty_padding_x: px(16.0),
            empty_padding_y: px(24.0),
            empty_font_size: px(13.0),
            empty_fg: p.foreground_muted,
            footer_padding_x: px(14.0),
            footer_padding_y: px(8.0),
            footer_gap: px(12.0),
            footer_bg: Fill::Solid(p.surface_sunken),
            footer_font_size: px(11.5),
            footer_fg: p.foreground_muted,
            item_min_height: if compact { px(32.0) } else { px(38.0) },
        }
    }

    fn command_item_style(
        &self,
        spec: CommandPaletteSpec<'_>,
        state: CommandItemState,
    ) -> CommandItemStyle {
        let p = &self.palette;
        let compact = spec.variant == Some("compact");
        let (bg, fg, desc_fg, icon_fg, sc_bg, sc_border, sc_fg) = if state.disabled {
            (
                TRANSPARENT,
                p.foreground_disabled,
                p.foreground_disabled,
                p.foreground_disabled,
                p.surface_disabled,
                p.edge_subtle,
                p.foreground_disabled,
            )
        } else if state.active {
            (
                p.primary_subtle,
                p.primary_foreground,
                color_with_alpha(p.primary_foreground, 0.78),
                p.primary_foreground,
                color_with_alpha(p.primary, 0.14),
                color_with_alpha(p.primary, 0.30),
                p.primary_foreground,
            )
        } else {
            (
                TRANSPARENT,
                p.foreground,
                p.foreground_muted,
                p.foreground_secondary,
                p.muted_surface,
                p.edge,
                p.foreground_secondary,
            )
        };
        CommandItemStyle {
            min_height: if compact { px(32.0) } else { px(38.0) },
            padding_x: px(10.0),
            padding_y: if compact { px(5.0) } else { px(7.0) },
            gap: px(10.0),
            radius: px(8.0),
            bg: Fill::Solid(bg),
            fg,
            font_size: if compact { px(13.0) } else { px(13.5) },
            font_weight: if state.active { 500 } else { 400 },
            opacity: 1.0,
            cursor: if state.disabled {
                Cursor::NotAllowed
            } else {
                Cursor::Pointer
            },
            description_fg: desc_fg,
            description_font_size: px(12.0),
            icon_size: px(15.0),
            icon_fg,
            shortcut_padding_x: px(6.0),
            shortcut_padding_y: px(2.0),
            shortcut_radius: px(5.0),
            shortcut_border_width: px(1.0),
            shortcut_border_color: sc_border,
            shortcut_bg: Fill::Solid(sc_bg),
            shortcut_font_size: px(11.0),
            shortcut_font_weight: 500,
            shortcut_fg: sc_fg,
        }
    }

    fn color_picker_style(&self, spec: ColorPickerSpec<'_>, disabled: bool) -> ColorPickerStyle {
        let p = &self.palette;
        let plain = spec.variant == Some("plain");
        let (width, padding, gap, area_h, hue_t, alpha_h, marker) = match spec.size {
            ControlSize::Sm => (
                px(216.0),
                px(8.0),
                px(8.0),
                px(120.0),
                px(16.0),
                px(14.0),
                px(12.0),
            ),
            ControlSize::Md => (
                px(256.0),
                px(12.0),
                px(10.0),
                px(160.0),
                px(20.0),
                px(16.0),
                px(14.0),
            ),
            ControlSize::Lg => (
                px(304.0),
                px(14.0),
                px(12.0),
                px(200.0),
                px(24.0),
                px(18.0),
                px(16.0),
            ),
        };
        ColorPickerStyle {
            width,
            padding: if plain { px(0.0) } else { padding },
            gap,
            radius: if plain { px(0.0) } else { px(10.0) },
            bg: Fill::Solid(if plain { TRANSPARENT } else { p.surface_raised }),
            border_width: if plain { px(0.0) } else { px(1.0) },
            border_style: if plain {
                BorderStyle::None
            } else {
                BorderStyle::Solid
            },
            border_color: if plain { TRANSPARENT } else { p.edge },
            opacity: if disabled { 0.55 } else { 1.0 },
            area_height: area_h,
            area_radius: px(8.0),
            hue_thickness: hue_t,
            hue_radius: px(hue_t.get() * 0.5),
            marker_size: marker,
            marker_color: rgb(0xffffff),
            alpha_width: percent(100.0),
            alpha_height: alpha_h,
            alpha_radius: px(alpha_h.get() * 0.5),
            checker_color: if self.mode.is_dark() {
                Rgba::new(255, 255, 255, 42)
            } else {
                Rgba::new(120, 128, 140, 68)
            },
            focus_ring: FocusRingStyle::solid(p.focus, px(2.0), px(2.0)),
        }
    }

    fn color_picker_trigger_style(
        &self,
        spec: ColorPickerSpec<'_>,
        state: ColorPickerTriggerState,
    ) -> ColorPickerTriggerStyle {
        let p = &self.palette;
        let (height, pad_l, pad_r, gap, font_size, swatch) = match spec.size {
            ControlSize::Sm => (px(28.0), px(6.0), px(8.0), px(6.0), px(12.0), px(16.0)),
            ControlSize::Md => (px(36.0), px(8.0), px(10.0), px(8.0), px(13.0), px(20.0)),
            ControlSize::Lg => (px(44.0), px(10.0), px(12.0), px(10.0), px(14.0), px(24.0)),
        };
        let bg = if state.disabled {
            p.surface_disabled
        } else if state.pressed {
            p.fill_pressed
        } else if state.hovered {
            p.fill_hover
        } else if state.active {
            p.primary_subtle
        } else {
            p.surface
        };
        let border_color = if state.disabled {
            p.edge_subtle
        } else if state.active || state.focused {
            p.primary
        } else if state.hovered {
            p.edge_strong
        } else {
            p.edge
        };
        ColorPickerTriggerStyle {
            height,
            padding_left: pad_l,
            padding_right: pad_r,
            gap,
            radius: px(8.0),
            bg: Fill::Solid(bg),
            fg: if state.disabled {
                p.foreground_disabled
            } else {
                p.foreground
            },
            font_size,
            font_weight: 500,
            border_width: px(1.0),
            border_style: BorderStyle::Solid,
            border_color,
            opacity: if state.disabled { 0.6 } else { 1.0 },
            focus_ring: if state.focused && !state.disabled {
                FocusRingStyle::solid(p.focus, px(2.0), px(1.0))
            } else {
                FocusRingStyle::NONE
            },
            swatch_size: swatch,
            swatch_radius: px(4.0),
            swatch_border_color: p.edge,
            checker_color: if self.mode.is_dark() {
                Rgba::new(255, 255, 255, 52)
            } else {
                Rgba::new(120, 128, 140, 80)
            },
        }
    }

    fn tags_input_style(
        &self,
        spec: TagsInputSpec<'_>,
        state: TagsInputFrameState,
    ) -> TagsInputStyle {
        let p = &self.palette;
        let (min_h, chip_h, font_size, pad_x, pad_y, gap, opt_h) = match spec.size {
            ControlSize::Sm => (
                px(30.0),
                px(20.0),
                px(12.5),
                px(6.0),
                px(3.0),
                px(4.0),
                px(28.0),
            ),
            ControlSize::Md => (
                px(36.0),
                px(24.0),
                px(13.5),
                px(8.0),
                px(4.0),
                px(6.0),
                px(32.0),
            ),
            ControlSize::Lg => (
                px(42.0),
                px(28.0),
                px(14.5),
                px(10.0),
                px(5.0),
                px(6.0),
                px(38.0),
            ),
        };
        let is_filled = spec.variant == Some("filled");
        let is_subtle = spec.variant == Some("subtle");
        let invalid = state.invalid || spec.variant == Some("invalid");
        let active = !state.disabled && state.focused;

        let bg = if state.disabled {
            p.surface_disabled
        } else if is_subtle {
            if state.hovered || state.focused {
                p.fill_hover
            } else {
                TRANSPARENT
            }
        } else if is_filled {
            if state.focused {
                p.surface
            } else if state.hovered {
                p.fill_hover
            } else {
                p.muted_surface
            }
        } else {
            p.surface
        };
        let border_color = if state.disabled {
            p.edge_subtle
        } else if invalid {
            p.error
        } else if active {
            p.primary
        } else if is_subtle {
            TRANSPARENT
        } else if state.hovered {
            p.edge_strong
        } else if is_filled {
            p.edge_subtle
        } else {
            p.edge
        };
        let (clear_bg, clear_fg) = if state.disabled {
            (TRANSPARENT, p.foreground_disabled)
        } else if state.clear_pressed {
            (p.fill_pressed, p.foreground)
        } else if state.clear_hovered {
            (p.fill_hover, p.foreground)
        } else {
            (TRANSPARENT, p.foreground_muted)
        };

        TagsInputStyle {
            width: if spec.full_width {
                percent(100.0)
            } else {
                px(320.0).into()
            },
            min_width: px(160.0),
            min_height: min_h,
            padding: Edges {
                top: pad_y,
                right: pad_x,
                bottom: pad_y,
                left: pad_x,
            },
            gap,
            radius: px(8.0),
            bg: Fill::Solid(bg),
            fg: if state.disabled {
                p.foreground_disabled
            } else {
                p.foreground
            },
            border_width: px(1.0),
            border_style: BorderStyle::Solid,
            border_color,
            opacity: if state.disabled { 0.65 } else { 1.0 },
            focus_ring: if state.focus_visible && !state.disabled {
                FocusRingStyle::solid(
                    if invalid {
                        color_with_alpha(p.error, 0.35)
                    } else {
                        p.focus
                    },
                    px(2.0),
                    px(1.0),
                )
            } else {
                FocusRingStyle::NONE
            },
            input_min_width: px(72.0),
            input_font_size: font_size,
            input_font_weight: 400,
            input_fg: if state.disabled {
                p.foreground_disabled
            } else {
                p.foreground
            },
            placeholder_fg: if state.disabled {
                p.foreground_disabled
            } else {
                p.foreground_muted
            },
            caret_fg: if invalid { p.error } else { p.primary },
            caret_width: px(1.5),
            selection_bg: color_with_alpha(p.primary, 0.22),
            chip_height: chip_h,
            clear_size: px(20.0),
            clear_radius: px(999.0),
            clear_bg: Fill::Solid(clear_bg),
            clear_fg,
            popup_padding_x: px(4.0),
            popup_padding_y: px(4.0),
            popup_radius: px(8.0),
            popup_border_width: px(1.0),
            popup_border_style: BorderStyle::Solid,
            popup_border_color: p.edge,
            popup_bg: Fill::Solid(p.surface_raised),
            popup_shadows: Rc::clone(&self.overlay_shadow),
            group_min_height: px(22.0),
            group_padding: Edges {
                top: px(6.0),
                right: px(10.0),
                bottom: px(2.0),
                left: px(10.0),
            },
            group_font_size: px(11.0),
            group_font_weight: 600,
            group_fg: p.foreground_muted,
            empty_padding_x: px(12.0),
            empty_padding_y: px(10.0),
            empty_font_size: px(12.5),
            empty_fg: p.foreground_muted,
            option_min_height: opt_h,
        }
    }

    fn tag_chip_style(&self, spec: TagsInputSpec<'_>, state: TagChipState) -> TagChipStyle {
        let p = &self.palette;
        let (height, pad_l, pad_r, font_size, rm_size) = match spec.size {
            ControlSize::Sm => (px(20.0), px(7.0), px(4.0), px(11.5), px(14.0)),
            ControlSize::Md => (px(24.0), px(8.0), px(5.0), px(12.5), px(16.0)),
            ControlSize::Lg => (px(28.0), px(10.0), px(6.0), px(13.5), px(18.0)),
        };
        let (bg, border_color, fg) = if state.disabled {
            (p.surface_disabled, p.edge_subtle, p.foreground_disabled)
        } else if state.selected {
            (p.primary_subtle, p.primary_edge, p.primary_foreground)
        } else if state.hovered {
            (p.fill_hover, p.edge_strong, p.foreground)
        } else {
            (p.muted_surface, p.edge, p.foreground)
        };
        let (rm_bg, rm_fg) = if state.disabled {
            (TRANSPARENT, p.foreground_disabled)
        } else if state.remove_pressed {
            (color_with_alpha(fg, 0.22), fg)
        } else if state.remove_hovered {
            (color_with_alpha(fg, 0.12), fg)
        } else {
            (TRANSPARENT, color_with_alpha(fg, 0.72))
        };
        TagChipStyle {
            height,
            padding_left: pad_l,
            padding_right: pad_r,
            gap: px(4.0),
            radius: if spec.pill_tags { px(999.0) } else { px(6.0) },
            bg: Fill::Solid(bg),
            border_width: px(1.0),
            border_style: BorderStyle::Solid,
            border_color,
            opacity: if state.disabled { 0.6 } else { 1.0 },
            label_fg: fg,
            label_size: font_size,
            label_weight: 500,
            remove_size: rm_size,
            remove_radius: px(999.0),
            remove_bg: Fill::Solid(rm_bg),
            remove_fg: rm_fg,
        }
    }

    fn tag_suggestion_style(
        &self,
        spec: TagsInputSpec<'_>,
        state: TagSuggestionState,
    ) -> TagSuggestionStyle {
        let p = &self.palette;
        let (min_h, pad_x, font_size) = match spec.size {
            ControlSize::Sm => (px(28.0), px(8.0), px(12.5)),
            ControlSize::Md => (px(32.0), px(10.0), px(13.5)),
            ControlSize::Lg => (px(38.0), px(12.0), px(14.5)),
        };
        let (bg, fg, desc_fg, icon_fg) = if state.disabled {
            (
                TRANSPARENT,
                p.foreground_disabled,
                p.foreground_disabled,
                p.foreground_disabled,
            )
        } else if state.highlighted {
            (
                p.fill_hover,
                p.foreground,
                p.foreground_muted,
                p.foreground_secondary,
            )
        } else {
            (
                TRANSPARENT,
                p.foreground,
                p.foreground_muted,
                p.foreground_secondary,
            )
        };
        TagSuggestionStyle {
            min_height: min_h,
            padding_x: pad_x,
            padding_y: px(5.0),
            gap: px(8.0),
            radius: px(6.0),
            bg: Fill::Solid(bg),
            opacity: 1.0,
            fg,
            font_size,
            font_weight: 400,
            description_fg: desc_fg,
            description_font_size: px(12.0),
            icon_size: px(15.0),
            icon_fg,
            cursor: if state.disabled {
                Cursor::NotAllowed
            } else {
                Cursor::Pointer
            },
        }
    }

    fn reorderable_list_style(
        &self,
        spec: ReorderableListSpec<'_>,
        state: ReorderRowState,
    ) -> ReorderableListStyle {
        let p = &self.palette;
        let plain = spec.variant == Some("plain");
        let compact = spec.variant == Some("compact");
        let (row_bg, row_border, row_shadows) = if state.dragging {
            (p.surface_raised, p.primary, Rc::clone(&self.card_shadow))
        } else {
            (p.surface, p.edge, Rc::clone(&self.empty_shadows))
        };
        let (handle_bg, handle_fg) = if state.dragging {
            (p.primary_subtle, p.primary_foreground)
        } else if state.handle_hovered {
            (p.fill_hover, p.foreground)
        } else {
            (TRANSPARENT, p.foreground_muted)
        };
        ReorderableListStyle {
            viewport_radius: if plain { px(0.0) } else { px(10.0) },
            viewport_bg: Fill::Solid(if plain { TRANSPARENT } else { p.surface_sunken }),
            viewport_padding: if plain {
                px(0.0)
            } else if compact {
                px(4.0)
            } else {
                px(6.0)
            },
            viewport_gap: if compact { px(4.0) } else { px(6.0) },
            row_radius: px(8.0),
            row_bg: Fill::Solid(row_bg),
            row_border_width: px(1.0),
            row_border_style: BorderStyle::Solid,
            row_border_color: row_border,
            row_shadows,
            row_focus_ring: if state.focused {
                FocusRingStyle::solid(p.focus, px(2.0), px(1.0))
            } else {
                FocusRingStyle::NONE
            },
            handle_padding: px(4.0),
            handle_radius: px(6.0),
            handle_bg: Fill::Solid(handle_bg),
            handle_fg,
        }
    }

    fn tab_strip_style(&self, spec: TabStripSpec<'_>) -> TabStripStyle {
        let p = &self.palette;
        let compact = spec.variant == Some("compact") || spec.size == ControlSize::Sm;
        let (height, tab_h, tab_px, font_size) = if compact {
            (px(34.0), px(28.0), px(8.0), px(12.0))
        } else if spec.size == ControlSize::Lg {
            (px(44.0), px(36.0), px(12.0), px(13.5))
        } else {
            (px(40.0), px(32.0), px(10.0), px(12.5))
        };
        TabStripStyle {
            height,
            root_bg: Fill::Solid(p.surface_sunken),
            root_gap: px(4.0),
            root_padding_x: px(6.0),
            track_padding_x: px(4.0),
            track_gap: px(2.0),
            tab_height: tab_h,
            tab_padding_x: tab_px,
            tab_gap: px(6.0),
            tab_radius: px(8.0),
            chrome_wings: !matches!(spec.variant, Some("pill" | "compact")),
            tab_rest: TabStripTabPaint {
                bg: Fill::Solid(TRANSPARENT),
                fg: p.foreground_secondary,
                opacity: 1.0,
            },
            tab_hover: TabStripTabPaint {
                bg: Fill::Solid(p.fill_hover),
                fg: p.foreground,
                opacity: 1.0,
            },
            tab_selected: TabStripTabPaint {
                bg: Fill::Solid(p.surface),
                fg: p.foreground,
                opacity: 1.0,
            },
            tab_disabled_opacity: 0.45,
            label_font_size: font_size,
            label_font_weight: 500,
            close_size: px(18.0),
            close_radius: px(999.0),
            close_rest: TabStripButtonPaint {
                bg: Fill::Solid(TRANSPARENT),
                fg: p.foreground_muted,
            },
            close_hover: TabStripButtonPaint {
                bg: Fill::Solid(p.fill_hover),
                fg: p.foreground,
            },
            divider_width: px(1.0),
            divider_height: px(16.0),
            divider_bg: p.edge,
            add_size: px(26.0),
            add_radius: px(999.0),
            add_rest: TabStripButtonPaint {
                bg: Fill::Solid(TRANSPARENT),
                fg: p.foreground_secondary,
            },
            add_hover: TabStripButtonPaint {
                bg: Fill::Solid(p.fill_hover),
                fg: p.foreground,
            },
            add_pressed: TabStripButtonPaint {
                bg: Fill::Solid(p.fill_pressed),
                fg: p.foreground,
            },
            drop_bg: color_with_alpha(p.primary, 0.12),
            drop_border_width: px(1.5),
            drop_border_style: BorderStyle::Dashed,
            drop_border_color: p.primary,
            drop_radius: px(8.0),
            preview_width: px(256.0),
            preview_padding: px(12.0),
            preview_gap: px(4.0),
            preview_radius: px(10.0),
            preview_bg: Fill::Solid(p.surface_raised),
            preview_border_width: px(1.0),
            preview_border_color: p.edge,
            preview_fg: p.foreground,
            preview_muted_fg: p.foreground_muted,
            preview_shadows: Rc::clone(&self.overlay_shadow),
        }
    }

    fn table_style(&self, spec: TableSpec<'_>, focused: bool, disabled: bool) -> TableStyle {
        let p = &self.palette;
        let compact = spec.variant == Some("compact") || spec.size == ControlSize::Sm;
        let comfortable =
            spec.variant == Some("comfortable") || (spec.size == ControlSize::Lg && !compact);
        let plain = spec.variant == Some("plain");
        let (header_h, row_h, cell_px, cell_size) = if compact {
            (px(30.0), px(26.0), px(8.0), px(12.5))
        } else if comfortable {
            (px(42.0), px(42.0), px(14.0), px(14.0))
        } else {
            (px(36.0), px(34.0), px(12.0), px(13.5))
        };
        TableStyle {
            width: px(640.0),
            height: px(320.0),
            min_width: px(200.0),
            min_height: px(120.0),
            radius: if plain { px(0.0) } else { px(8.0) },
            bg: Fill::Solid(if plain { TRANSPARENT } else { p.surface }),
            border_width: if plain { px(0.0) } else { px(1.0) },
            border_style: if plain {
                BorderStyle::None
            } else {
                BorderStyle::Solid
            },
            border_color: if plain { TRANSPARENT } else { p.edge },
            opacity: if disabled { 0.6 } else { 1.0 },
            focus_ring: if focused && !disabled {
                FocusRingStyle::solid(p.focus, px(2.0), px(1.0))
            } else {
                FocusRingStyle::NONE
            },
            header_height: header_h,
            header_bg: Fill::Solid(p.surface_sunken),
            header_border_color: p.edge_subtle,
            resize_handle_width: px(6.0),
            resize_border_fg: p.edge,
            resize_handle_fg: p.primary,
            row_height: row_h,
            row_border_color: p.edge_subtle,
            striped_bg: if self.mode.is_dark() {
                Rgba::new(255, 255, 255, 8)
            } else {
                Rgba::new(16, 24, 40, 8)
            },
            cell_padding_x: cell_px,
            cell_font_size: cell_size,
            cell_font_weight: 400,
            empty_padding_x: px(16.0),
            empty_padding_y: px(28.0),
            empty_font_size: px(13.0),
            empty_fg: p.foreground_muted,
            transition_duration: Duration::from_millis(120),
        }
    }

    fn table_header_cell_style(
        &self,
        spec: TableSpec<'_>,
        state: TableHeaderState,
    ) -> TableHeaderCellStyle {
        let p = &self.palette;
        let compact = spec.variant == Some("compact") || spec.size == ControlSize::Sm;
        let (bg, fg) = if state.disabled {
            (TRANSPARENT, p.foreground_disabled)
        } else if state.pressed {
            (p.fill_pressed, p.foreground)
        } else if state.hovered {
            (p.fill_hover, p.foreground)
        } else {
            (TRANSPARENT, p.foreground_secondary)
        };
        TableHeaderCellStyle {
            padding_x: if compact { px(8.0) } else { px(12.0) },
            gap: px(6.0),
            bg: Fill::Solid(bg),
            fg,
            font_size: if compact { px(11.5) } else { px(12.5) },
            font_weight: 600,
        }
    }

    fn table_row_style(&self, _spec: TableSpec<'_>, state: TableRowState) -> TableRowStyle {
        let p = &self.palette;
        let striped_bg = if self.mode.is_dark() {
            Rgba::new(255, 255, 255, 8)
        } else {
            Rgba::new(16, 24, 40, 8)
        };
        let (bg, fg, opacity) = if state.disabled {
            (TRANSPARENT, p.foreground_disabled, 0.5)
        } else if state.selected {
            (p.primary_subtle, p.primary_foreground, 1.0)
        } else if state.hovered {
            (p.fill_hover, p.foreground, 1.0)
        } else if state.striped {
            (striped_bg, p.foreground, 1.0)
        } else {
            (TRANSPARENT, p.foreground, 1.0)
        };
        TableRowStyle {
            bg: Fill::Solid(bg),
            fg,
            opacity,
            focus_ring: if state.focused && !state.disabled {
                FocusRingStyle::solid(p.focus, px(1.5), px(-2.0))
            } else {
                FocusRingStyle::NONE
            },
        }
    }

    fn table_checkbox_style(
        &self,
        _spec: TableSpec<'_>,
        state: TableCheckboxState,
    ) -> TableCheckboxStyle {
        let p = &self.palette;
        let active = matches!(state.checked, Checked::Checked | Checked::Mixed);
        let (bg, border_color) = if active {
            (p.primary, p.primary)
        } else if state.hovered && !state.disabled {
            (p.surface, p.primary)
        } else {
            (p.surface, p.edge_strong)
        };
        TableCheckboxStyle {
            size: px(15.0),
            radius: px(4.0),
            border_width: px(1.0),
            border_color,
            bg: Fill::Solid(bg),
            fg: p.on_primary,
            opacity: if state.disabled { 0.55 } else { 1.0 },
        }
    }

    fn tree_view_style(
        &self,
        spec: TreeViewSpec<'_>,
        focused: bool,
        disabled: bool,
    ) -> TreeViewStyle {
        let p = &self.palette;
        let compact = spec.variant == Some("compact") || spec.size == ControlSize::Sm;
        let comfortable =
            spec.variant == Some("comfortable") || (spec.size == ControlSize::Lg && !compact);
        let plain = spec.variant == Some("plain");
        let default_row_height = if compact {
            px(24.0)
        } else if comfortable {
            px(34.0)
        } else {
            px(28.0)
        };
        TreeViewStyle {
            width: px(260.0),
            min_width: px(160.0),
            height: px(280.0),
            padding: Edges::all(if plain { px(0.0) } else { px(4.0) }),
            radius: if plain { px(0.0) } else { px(8.0) },
            border_width: if plain { px(0.0) } else { px(1.0) },
            border_style: if plain {
                BorderStyle::None
            } else {
                BorderStyle::Solid
            },
            border_color: if plain { TRANSPARENT } else { p.edge_subtle },
            bg: Fill::Solid(if plain { TRANSPARENT } else { p.surface }),
            opacity: if disabled { 0.65 } else { 1.0 },
            focus_ring: if focused && !disabled {
                FocusRingStyle::solid(p.focus, px(2.0), px(1.0))
            } else {
                FocusRingStyle::NONE
            },
            guide_width: px(1.0),
            guide_bg: p.edge_subtle,
            drop_height: px(2.0),
            drop_bg: p.primary,
            drop_border_color: p.primary,
            empty_padding_x: px(12.0),
            empty_padding_y: px(20.0),
            empty_font_size: px(13.0),
            empty_fg: p.foreground_muted,
            default_row_height,
        }
    }

    fn tree_row_style(&self, spec: TreeViewSpec<'_>, state: TreeRowState) -> TreeRowStyle {
        let p = &self.palette;
        let compact = spec.variant == Some("compact") || spec.size == ControlSize::Sm;
        let comfortable =
            spec.variant == Some("comfortable") || (spec.size == ControlSize::Lg && !compact);
        let (min_h, pad_x, gap, font_size) = if compact {
            (px(24.0), px(6.0), px(5.0), px(12.5))
        } else if comfortable {
            (px(34.0), px(10.0), px(8.0), px(14.0))
        } else {
            (px(28.0), px(8.0), px(6.0), px(13.5))
        };
        let (bg, label_fg, chevron_fg, icon_fg, badge_fg, font_weight, opacity) = if state.disabled
        {
            (
                TRANSPARENT,
                p.foreground_disabled,
                p.foreground_disabled,
                p.foreground_disabled,
                p.foreground_disabled,
                400,
                0.55,
            )
        } else if state.selected {
            (
                p.primary_subtle,
                p.primary_foreground,
                p.primary_foreground,
                p.primary_foreground,
                p.primary_foreground,
                500,
                1.0,
            )
        } else if state.highlighted {
            (
                p.fill_hover,
                p.foreground,
                p.foreground,
                p.foreground_secondary,
                p.foreground_muted,
                400,
                1.0,
            )
        } else {
            (
                TRANSPARENT,
                p.foreground,
                p.foreground_muted,
                p.foreground_secondary,
                p.foreground_muted,
                400,
                1.0,
            )
        };
        TreeRowStyle {
            min_height: min_h,
            padding_left: pad_x,
            padding_right: pad_x,
            gap,
            radius: px(6.0),
            bg: Fill::Solid(bg),
            opacity,
            cursor: if state.disabled {
                Cursor::NotAllowed
            } else {
                Cursor::Pointer
            },
            focus_ring_color: p.focus,
            chevron_size: px(14.0),
            chevron_fg,
            icon_size: px(15.0),
            icon_fg,
            label_fg,
            label_font_size: font_size,
            label_font_weight: font_weight,
            badge_fg,
            badge_font_size: px(11.5),
            badge_font_weight: 500,
        }
    }

    fn tree_checkbox_style(
        &self,
        _spec: TreeViewSpec<'_>,
        state: TreeCheckboxState,
    ) -> TreeCheckboxStyle {
        let p = &self.palette;
        let active = matches!(state.checked, Checked::Checked | Checked::Mixed);
        let (bg, border_color) = if active {
            (p.primary, p.primary)
        } else if state.hovered && !state.disabled {
            (p.surface, p.primary)
        } else {
            (p.surface, p.edge_strong)
        };
        TreeCheckboxStyle {
            size: px(15.0),
            radius: px(4.0),
            border_width: px(1.0),
            border_style: BorderStyle::Solid,
            border_color,
            bg: Fill::Solid(bg),
            fg: p.on_primary,
            opacity: if state.disabled { 0.55 } else { 1.0 },
        }
    }

    fn chart_style(&self, spec: ChartSpec<'_>) -> ChartStyle {
        let mut style = ChartStyle::from_palette(self.palette(), self.mode(), spec);
        if spec.variant != Some("plain") {
            style.border_color = self.palette.edge;
            style.radius = px(12.0);
        }
        style
    }
}
