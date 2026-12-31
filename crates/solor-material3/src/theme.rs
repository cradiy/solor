//! Allocation-free typed [`WidgetTheme`] implementation for Material 3 Expressive.
use std::{rc::Rc, time::Duration};

use solor::{
    Edges, Fill, Length, Rgba, Transition, percent, px,
    style::{BorderStyle, BoxShadow, Corners, Cursor},
};
use solor_widgets::{
    AccordionItemStyle, AccordionSpec, AccordionStyle, AlertKind, AlertSpec, AlertStyle,
    AppBarSpec, AppBarState, AppBarStyle, AvatarShape, AvatarSpec, AvatarStyle, BadgeSpec,
    BadgeStyle, BottomSheetSpec, BottomSheetStyle, BreadcrumbItemState, BreadcrumbItemStyle,
    BreadcrumbSpec, BreadcrumbStyle, ButtonGroupChrome, ButtonGroupItemStyle, ButtonGroupSlot,
    ButtonGroupSpec, ButtonGroupState, ButtonSpec, ButtonState, ButtonStyle, CalendarSpec,
    CalendarStyle, CardSpec, CardState, CardStyle, ChartSpec, ChartStyle, CheckboxSpec,
    CheckboxState, CheckboxStyle, Checked, ColorPickerSpec, ColorPickerStyle,
    ColorPickerTriggerState, ColorPickerTriggerStyle, ComboboxOptionState, ComboboxOptionStyle,
    ComboboxSpec, ComboboxStyle, CommandItemState, CommandItemStyle, CommandPaletteSpec,
    CommandPaletteStyle, ControlSize, DatePickerSpec, DatePickerState, DatePickerStyle, DialogSpec,
    DialogStyle, DisclosureSpec, DisclosureState, DisclosureStyle, DividerSpec, DividerStyle,
    DrawerSide, DrawerSpec, DrawerStyle, EmptyStateSpec, EmptyStateStyle, FeedbackSpec,
    FieldChrome, FloatingToolbarItemStyle, FloatingToolbarStyle, FocusRingStyle, InputSpec,
    InputState, InputStyle, LabelPlacement, ListItemSpec, ListItemState, ListItemStyle,
    MenuItemState, MenuItemStyle, MenuOpeningMode, MenuSpec, MenuStyle, NavigationBarItemStyle,
    NavigationBarStyle, NavigationItemState, NavigationRailItemStyle, NavigationRailStyle,
    NumberInputSpec, NumberInputState, NumberInputStyle, PaginationItemKind, PaginationItemState,
    PaginationItemStyle, PaginationSpec, PaginationStyle, PopoverSpec, PopoverStyle, ProgressShape,
    ProgressSpec, ProgressState, ProgressStyle, RadioSpec, RadioState, RadioStyle, ReorderRowState,
    ReorderableListSpec, ReorderableListStyle, RippleMode, ScrollAreaSpec, ScrollAreaStyle,
    SegmentItemStyle, SegmentState, SegmentedSpec, SegmentedStyle, SelectOptionState,
    SelectOptionStyle, SelectPopupStyle, SelectSpec, SelectTriggerState, SelectTriggerStyle,
    SkeletonSpec, SkeletonStyle, SliderSpec, SliderState, SliderStyle, SplitPaneSpec,
    SplitPaneStyle, SwitchSpec, SwitchState, SwitchStyle, TabItemState, TabItemStyle,
    TabStripButtonPaint, TabStripSpec, TabStripStyle, TabStripTabPaint, TableCheckboxState,
    TableCheckboxStyle, TableHeaderCellStyle, TableHeaderState, TableRowState, TableRowStyle,
    TableSpec, TableStyle, TabsSpec, TabsStyle, TagChipState, TagChipStyle, TagSpec, TagState,
    TagStyle, TagSuggestionState, TagSuggestionStyle, TagsInputFrameState, TagsInputSpec,
    TagsInputStyle, ThemeMode, ThemePalette, TitleBarButtonStyle, TitleBarPlatform, TitleBarSpec,
    TitleBarStyle, ToastKind, ToastSpec, ToastStyle, TooltipSpec, TooltipStyle, TreeCheckboxState,
    TreeCheckboxStyle, TreeRowState, TreeRowStyle, TreeViewSpec, TreeViewStyle, WidgetTheme,
    YearCalendarSpec, YearCalendarStyle, ZoomViewSpec, ZoomViewStyle, color_mix, color_with_alpha,
};

use crate::{
    Elevation, M3ColorRoles, MotionScheme, SchemeOptions, ShapeScale, TypeRole,
    color::resolve_color_roles,
};

const TRANSPARENT: Rgba = Rgba::new(0, 0, 0, 0);
const STATE_HOVER: f32 = 0.08;
const STATE_FOCUS: f32 = 0.10;
const STATE_PRESSED: f32 = 0.10;
const DISABLED_CONTAINER: f32 = 0.12;
const DISABLED_CONTENT: f32 = 0.38;

/// Pre-resolved Material 3 Expressive theme implementing [`WidgetTheme`].
///
/// Holds a flat `Copy` [`M3ColorRoles`] table and pre-allocated elevation shadow slices so widget
/// style resolution allocates zero heap memory and runs in direct Rust without token lookups.
#[derive(Clone, Debug)]
pub struct Material3Theme {
    options: SchemeOptions,
    mode: ThemeMode,
    motion: MotionScheme,
    roles: M3ColorRoles,
    empty_shadows: Rc<[BoxShadow]>,
    level1: Rc<[BoxShadow]>,
    level2: Rc<[BoxShadow]>,
    level3: Rc<[BoxShadow]>,
    level4: Rc<[BoxShadow]>,
}

impl Material3Theme {
    /// Creates a Material 3 Expressive theme for `options` and `mode`.
    pub fn new(options: SchemeOptions, mode: ThemeMode) -> Self {
        let dark = matches!(mode, ThemeMode::Dark);
        let roles = resolve_color_roles(&options, dark);
        let s = roles.shadow;
        Self {
            options,
            mode,
            motion: MotionScheme::Expressive,
            roles,
            empty_shadows: Rc::from([]),
            level1: Elevation::Level1.box_shadows(s),
            level2: Elevation::Level2.box_shadows(s),
            level3: Elevation::Level3.box_shadows(s),
            level4: Elevation::Level4.box_shadows(s),
        }
    }

    /// Default light Material 3 Expressive theme (purple baseline seed, `TonalSpot`, `Spec2025`).
    pub fn light() -> Self {
        Self::new(SchemeOptions::default(), ThemeMode::Light)
    }

    /// Default dark Material 3 Expressive theme (purple baseline seed, `TonalSpot`, `Spec2025`).
    pub fn dark() -> Self {
        Self::new(SchemeOptions::default(), ThemeMode::Dark)
    }

    /// Configures the spring [`MotionScheme`] (`Expressive` or `Standard`).
    pub fn with_motion(mut self, motion: MotionScheme) -> Self {
        self.motion = motion;
        self
    }

    /// Returns the [`SchemeOptions`] that generated this theme's dynamic color roles.
    pub const fn options(&self) -> SchemeOptions {
        self.options
    }

    /// Returns the active [`MotionScheme`].
    pub const fn motion(&self) -> MotionScheme {
        self.motion
    }

    /// Returns the resolved flat [`M3ColorRoles`] for direct use in custom widgets or `.style_with`.
    pub const fn roles(&self) -> &M3ColorRoles {
        &self.roles
    }

    fn shadows(&self, level: Elevation) -> Rc<[BoxShadow]> {
        match level {
            Elevation::Level0 => Rc::clone(&self.empty_shadows),
            Elevation::Level1 => Rc::clone(&self.level1),
            Elevation::Level2 => Rc::clone(&self.level2),
            Elevation::Level3 => Rc::clone(&self.level3),
            Elevation::Level4 | Elevation::Level5 => Rc::clone(&self.level4),
        }
    }

    fn focus_ring(&self, active: bool, invalid: bool) -> FocusRingStyle {
        if active {
            FocusRingStyle::solid(
                if invalid {
                    self.roles.error
                } else {
                    self.roles.secondary
                },
                px(3.0),
                px(2.0),
            )
        } else {
            FocusRingStyle::NONE
        }
    }
}

fn state_layer_opacity(hovered: bool, focused: bool, pressed: bool) -> f32 {
    if pressed {
        STATE_PRESSED
    } else if focused {
        STATE_FOCUS
    } else if hovered {
        STATE_HOVER
    } else {
        0.0
    }
}

impl WidgetTheme for Material3Theme {
    fn name(&self) -> &'static str {
        "material3"
    }

    fn mode(&self) -> ThemeMode {
        self.mode
    }

    fn palette(&self) -> ThemePalette {
        let r = &self.roles;
        ThemePalette {
            canvas: r.surface,
            surface: r.surface_container_low,
            surface_raised: r.surface_container,
            surface_sunken: r.surface_container_highest,
            foreground: r.on_surface,
            foreground_secondary: r.on_surface_variant,
            foreground_muted: color_mix(r.on_surface_variant, r.surface, 0.2),
            foreground_disabled: color_with_alpha(r.on_surface, DISABLED_CONTENT),
            border: r.outline_variant,
            border_strong: r.outline,
            divider: r.outline_variant,
            primary: r.primary,
            on_primary: r.on_primary,
            primary_subtle: r.secondary_container,
            accent: r.tertiary,
            on_accent: r.on_tertiary,
            success: r.success,
            warning: r.warning,
            error: r.error,
            on_error: r.on_error,
            focus_ring: r.secondary,
            selection: r.secondary_container,
            on_selection: r.on_secondary_container,
            scrim: color_with_alpha(r.scrim, 0.32),
            shadow: r.shadow,
        }
    }

    fn button_style(&self, spec: ButtonSpec<'_>, state: ButtonState) -> ButtonStyle {
        let r = &self.roles;
        let variant = spec.variant.unwrap_or("filled");
        let disabled_container = color_with_alpha(r.on_surface, DISABLED_CONTAINER);
        let disabled_content = color_with_alpha(r.on_surface, DISABLED_CONTENT);
        let label_large = TypeRole::LabelLarge.style();

        let (mut height, mut pad_x, mut gap, mut font_size) = match spec.size {
            ControlSize::Sm => (px(32.0), px(12.0), px(4.0), px(14.0)),
            ControlSize::Md => (px(40.0), px(24.0), px(8.0), label_large.size),
            ControlSize::Lg => (px(56.0), px(24.0), px(8.0), px(16.0)),
        };
        let mut width = if spec.full_width {
            solor::percent(100.0)
        } else {
            Length::Auto
        };
        let mut min_width = Length::Auto;
        let mut icon_size = px(18.0);
        let mut border_width = px(0.0);
        let mut border_style = BorderStyle::Solid;
        let mut border_color = TRANSPARENT;
        let mut ripple_mode = RippleMode::Bounded;

        let (mut bg, mut fg, mut layer_color, mut shadows) = match variant {
            "tonal" => (
                r.secondary_container,
                r.on_secondary_container,
                r.on_secondary_container,
                if state.hovered && !state.pressed && !state.disabled {
                    self.shadows(Elevation::Level1)
                } else {
                    self.shadows(Elevation::Level0)
                },
            ),
            "elevated" => (
                r.surface_container_low,
                r.primary,
                r.primary,
                if state.disabled {
                    self.shadows(Elevation::Level0)
                } else if state.hovered && !state.pressed {
                    self.shadows(Elevation::Level2)
                } else {
                    self.shadows(Elevation::Level1)
                },
            ),
            "outlined" | "secondary" => {
                border_width = px(1.0);
                border_color = r.outline_variant;
                (
                    TRANSPARENT,
                    r.primary,
                    r.primary,
                    self.shadows(Elevation::Level0),
                )
            }
            "dashed" => {
                border_width = px(1.0);
                border_style = BorderStyle::Dashed;
                border_color = r.outline;
                (
                    TRANSPARENT,
                    r.primary,
                    r.primary,
                    self.shadows(Elevation::Level0),
                )
            }
            "text" | "link" => {
                if spec.size == ControlSize::Md {
                    pad_x = px(12.0);
                }
                (
                    TRANSPARENT,
                    r.primary,
                    r.primary,
                    self.shadows(Elevation::Level0),
                )
            }
            "destructive" => (
                r.error,
                r.on_error,
                r.on_error,
                if state.hovered && !state.pressed && !state.disabled {
                    self.shadows(Elevation::Level1)
                } else {
                    self.shadows(Elevation::Level0)
                },
            ),
            "fab" => {
                height = px(56.0);
                min_width = px(56.0).into();
                pad_x = px(16.0);
                icon_size = px(24.0);
                (
                    r.primary_container,
                    r.on_primary_container,
                    r.on_primary_container,
                    if state.disabled {
                        self.shadows(Elevation::Level0)
                    } else if state.hovered && !state.pressed {
                        self.shadows(Elevation::Level4)
                    } else {
                        self.shadows(Elevation::Level3)
                    },
                )
            }
            "icon" => {
                width = px(40.0).into();
                height = px(40.0);
                pad_x = px(0.0);
                gap = px(0.0);
                font_size = label_large.size;
                ripple_mode = RippleMode::Unbounded;
                (
                    TRANSPARENT,
                    r.on_surface_variant,
                    r.on_surface_variant,
                    self.shadows(Elevation::Level0),
                )
            }
            _ => (
                r.primary,
                r.on_primary,
                r.on_primary,
                if state.hovered && !state.pressed && !state.disabled {
                    self.shadows(Elevation::Level1)
                } else {
                    self.shadows(Elevation::Level0)
                },
            ),
        };

        // Selected toggle override (M3 Expressive).
        if state.selected && !state.disabled {
            bg = r.secondary_container;
            fg = r.on_secondary_container;
            layer_color = r.on_secondary_container;
        }

        // Disabled overrides.
        if state.disabled {
            let transparent_disabled = matches!(
                variant,
                "outlined" | "secondary" | "dashed" | "text" | "link" | "icon"
            );
            bg = if transparent_disabled {
                TRANSPARENT
            } else {
                disabled_container
            };
            fg = disabled_content;
            if border_width.get() > 0.0 {
                border_color = disabled_container;
            }
            shadows = self.shadows(Elevation::Level0);
        }

        let radius = if variant == "fab" {
            if state.pressed && !state.disabled {
                ShapeScale::Medium.radius()
            } else {
                ShapeScale::Large.radius()
            }
        } else if state.pressed && !state.disabled {
            ShapeScale::Small.radius()
        } else if state.selected && !state.disabled {
            ShapeScale::Medium.radius()
        } else {
            ShapeScale::Full.radius()
        };

        let feedback = if state.disabled {
            FeedbackSpec::default()
        } else {
            FeedbackSpec {
                color: layer_color,
                state_opacity: state_layer_opacity(state.hovered, state.focused, state.pressed),
                ripple: Some(ripple_mode),
                radius: radius.into(),
                animations_enabled: true,
            }
        };

        let shape_transition = Some(match self.motion {
            MotionScheme::Expressive => Transition::spring(800.0, 0.7),
            MotionScheme::Standard => Transition::spring(1400.0, 0.9),
        });

        ButtonStyle {
            width,
            height: height.into(),
            min_width,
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
            opacity: 1.0,
            transform: Rc::from([]),
            focus_ring: self.focus_ring(state.focused && !state.disabled, false),
            cursor: if state.disabled {
                Cursor::NotAllowed
            } else {
                Cursor::Pointer
            },
            label_color: fg,
            label_size: font_size,
            label_weight: label_large.weight,
            icon_color: fg,
            icon_size,
            feedback,
            shape_transition,
        }
    }

    fn card_style(&self, spec: CardSpec<'_>, state: CardState) -> CardStyle {
        let r = &self.roles;
        let title = TypeRole::TitleMedium.style();
        let body = TypeRole::BodyMedium.style();
        let variant = spec.variant.unwrap_or("outlined");

        let (bg, border_width, border_color, shadows) = match variant {
            "elevated" => (
                r.surface_container_low,
                px(0.0),
                TRANSPARENT,
                if spec.interactive && state.hovered {
                    self.shadows(Elevation::Level2)
                } else {
                    self.shadows(Elevation::Level1)
                },
            ),
            "filled" => (
                r.surface_container_highest,
                px(0.0),
                TRANSPARENT,
                self.shadows(Elevation::Level0),
            ),
            _ => (
                r.surface,
                px(1.0),
                r.outline_variant,
                self.shadows(Elevation::Level0),
            ),
        };

        let radius = ShapeScale::Medium.radius();
        let feedback = if spec.interactive {
            FeedbackSpec {
                color: r.on_surface,
                state_opacity: if state.pressed {
                    STATE_PRESSED
                } else if state.hovered || state.focused {
                    STATE_HOVER
                } else {
                    0.0
                },
                ripple: Some(RippleMode::Bounded),
                radius: radius.into(),
                animations_enabled: true,
            }
        } else {
            FeedbackSpec::default()
        };

        CardStyle {
            padding: Edges::all(px(16.0)),
            gap: px(10.0),
            radius: Corners::all(radius),
            bg: Fill::Solid(bg),
            backdrop: None,
            fg: r.on_surface,
            border_width,
            border_style: BorderStyle::Solid,
            border_fill: Fill::Solid(border_color),
            shadows,
            opacity: if state.disabled {
                DISABLED_CONTENT
            } else {
                1.0
            },
            focus_ring: self.focus_ring(spec.interactive && state.focused, false),
            cursor: if spec.interactive {
                Cursor::Pointer
            } else {
                Cursor::Default
            },
            title_color: r.on_surface,
            title_size: title.size,
            title_weight: title.weight,
            subtitle_color: r.on_surface_variant,
            subtitle_size: body.size,
            subtitle_weight: body.weight,
            feedback,
        }
    }

    fn list_item_style(&self, spec: ListItemSpec<'_>, state: ListItemState) -> ListItemStyle {
        let r = &self.roles;
        let overline = TypeRole::LabelSmall.style();
        let headline = TypeRole::BodyLarge.style();
        let supporting = TypeRole::BodyMedium.style();

        let (bg, fg, layer_color) = if state.selected {
            (
                r.secondary_container,
                r.on_secondary_container,
                r.on_secondary_container,
            )
        } else {
            (TRANSPARENT, r.on_surface, r.on_surface)
        };

        let radius = ShapeScale::Medium.radius();
        let feedback = if spec.interactive && !state.disabled {
            FeedbackSpec {
                color: layer_color,
                state_opacity: if state.pressed {
                    STATE_PRESSED
                } else if state.hovered || state.focused {
                    STATE_HOVER
                } else {
                    0.0
                },
                ripple: Some(RippleMode::Bounded),
                radius: radius.into(),
                animations_enabled: true,
            }
        } else {
            FeedbackSpec::default()
        };

        ListItemStyle {
            min_height: px(56.0),
            padding: Edges {
                top: px(8.0),
                right: px(16.0),
                bottom: px(8.0),
                left: px(16.0),
            },
            gap: px(16.0),
            radius: Corners::all(ShapeScale::Medium.radius()),
            bg: Fill::Solid(bg),
            fg,
            opacity: if state.disabled {
                DISABLED_CONTENT
            } else {
                1.0
            },
            focus_ring: self
                .focus_ring(spec.interactive && state.focused && !state.disabled, false),
            cursor: if !spec.interactive {
                Cursor::Default
            } else if state.disabled {
                Cursor::NotAllowed
            } else {
                Cursor::Pointer
            },
            overline_color: if state.selected {
                color_with_alpha(r.on_secondary_container, 0.80)
            } else {
                r.on_surface_variant
            },
            overline_size: overline.size,
            overline_weight: overline.weight,
            headline_color: fg,
            headline_size: headline.size,
            headline_weight: headline.weight,
            supporting_color: if state.selected {
                color_with_alpha(r.on_secondary_container, 0.80)
            } else {
                r.on_surface_variant
            },
            supporting_size: supporting.size,
            supporting_weight: supporting.weight,
            feedback,
        }
    }

    fn checkbox_style(&self, spec: CheckboxSpec<'_>, state: CheckboxState) -> CheckboxStyle {
        let r = &self.roles;
        let body = TypeRole::BodyMedium.style();
        let disabled_ink = color_with_alpha(r.on_surface, DISABLED_CONTENT);
        let active = !matches!(state.checked, Checked::Unchecked);
        let accent = if state.invalid { r.error } else { r.primary };

        let (box_size, mark_size) = match spec.size {
            ControlSize::Sm => (px(16.0), px(10.0)),
            ControlSize::Md => (px(18.0), px(12.0)),
            ControlSize::Lg => (px(22.0), px(14.0)),
        };

        let (indicator_bg, indicator_border, mark_color, layer_color) = if state.disabled {
            if active {
                (disabled_ink, TRANSPARENT, r.surface, TRANSPARENT)
            } else {
                (TRANSPARENT, disabled_ink, r.surface, TRANSPARENT)
            }
        } else if active {
            let mark = if state.invalid {
                r.on_error
            } else {
                r.on_primary
            };
            (accent, accent, mark, accent)
        } else {
            let border = if state.invalid {
                r.error
            } else if state.hovered {
                r.on_surface
            } else {
                r.on_surface_variant
            };
            let layer = if state.invalid { r.error } else { r.on_surface };
            (TRANSPARENT, border, r.on_primary, layer)
        };

        let feedback = if state.disabled {
            FeedbackSpec::default()
        } else {
            FeedbackSpec {
                color: layer_color,
                state_opacity: state_layer_opacity(state.hovered, state.focused, state.pressed),
                ripple: Some(RippleMode::Unbounded),
                radius: ShapeScale::Full.radius().into(),
                animations_enabled: true,
            }
        };

        CheckboxStyle {
            gap: px(12.0),
            padding_y: px(4.0),
            opacity: 1.0,
            cursor: if state.disabled {
                Cursor::NotAllowed
            } else {
                Cursor::Pointer
            },
            indicator_width: box_size,
            indicator_height: box_size,
            indicator_radius: px(2.0),
            indicator_bg: Fill::Solid(indicator_bg),
            cap_backdrop: None,
            indicator_border_width: px(2.0),
            indicator_border_style: BorderStyle::Solid,
            indicator_border_color: indicator_border,
            indicator_shadows: self.shadows(Elevation::Level0),
            focus_ring: self.focus_ring(state.focused && !state.disabled, state.invalid),
            mark_size,
            mark_color,
            label_color: if state.disabled {
                disabled_ink
            } else {
                r.on_surface
            },
            label_size: body.size,
            label_weight: body.weight,
            feedback,
        }
    }

    fn switch_style(&self, spec: SwitchSpec<'_>, state: SwitchState) -> SwitchStyle {
        let r = &self.roles;
        let body = TypeRole::BodyMedium.style();
        let disabled_track = color_with_alpha(r.surface_container_highest, DISABLED_CONTAINER);
        let disabled_on_surface_12 = color_with_alpha(r.on_surface, DISABLED_CONTAINER);
        let disabled_ink = color_with_alpha(r.on_surface, DISABLED_CONTENT);
        let accent = if state.invalid { r.error } else { r.primary };

        let (track_w, track_h) = match spec.size {
            ControlSize::Sm => (px(44.0), px(28.0)),
            ControlSize::Md => (px(52.0), px(32.0)),
            ControlSize::Lg => (px(60.0), px(36.0)),
        };

        let (track_bg, track_border_w, track_border_color, track_px) = if state.disabled {
            if state.checked {
                (disabled_on_surface_12, px(0.0), TRANSPARENT, px(4.0))
            } else {
                (disabled_track, px(2.0), disabled_on_surface_12, px(6.0))
            }
        } else if state.checked {
            (
                accent,
                px(0.0),
                TRANSPARENT,
                if state.pressed { px(2.0) } else { px(4.0) },
            )
        } else {
            (
                r.surface_container_highest,
                px(2.0),
                if state.invalid { r.error } else { r.outline },
                if state.pressed { px(0.0) } else { px(6.0) },
            )
        };

        // M3 Expressive switch thumb morph: 16dp (off) -> 24dp (on) -> 28dp (pressed).
        let thumb_extent = if !state.disabled && state.pressed {
            px(28.0)
        } else if state.checked {
            px(24.0)
        } else {
            px(16.0)
        };

        let (thumb_bg, thumb_fg) = if state.disabled {
            if state.checked {
                (r.surface, disabled_ink)
            } else {
                (disabled_ink, r.surface_container_highest)
            }
        } else if state.checked {
            let bg = if state.pressed || state.hovered {
                r.primary_container
            } else {
                r.on_primary
            };
            (bg, r.on_primary_container)
        } else {
            let bg = if state.pressed || state.hovered {
                r.on_surface_variant
            } else {
                r.outline
            };
            (bg, r.surface_container_highest)
        };

        SwitchStyle {
            gap: px(12.0),
            opacity: 1.0,
            cursor: if state.disabled {
                Cursor::NotAllowed
            } else {
                Cursor::Pointer
            },
            track_width: track_w,
            track_height: track_h,
            track_padding_x: track_px,
            track_padding_y: px(4.0),
            track_radius: ShapeScale::Full.radius(),
            track_bg: Fill::Solid(track_bg),
            track_backdrop: None,
            track_border_width: track_border_w,
            track_border_style: BorderStyle::Solid,
            track_border_color,
            track_shadows: self.shadows(Elevation::Level0),
            focus_ring: self.focus_ring(state.focused && !state.disabled, state.invalid),
            thumb_width: Some(thumb_extent),
            thumb_height: Some(thumb_extent),
            thumb_bg: Fill::Solid(thumb_bg),
            thumb_backdrop: None,
            thumb_lens_backdrop: None,
            thumb_border_width: px(0.0),
            thumb_border_style: BorderStyle::None,
            thumb_border_color: TRANSPARENT,
            thumb_shadows: self.shadows(Elevation::Level0),
            thumb_fg,
            thumb_font_size: px(11.0),
            thumb_font_weight: 600,
            label_color: if state.disabled {
                disabled_ink
            } else {
                r.on_surface
            },
            label_size: body.size,
            label_weight: body.weight,
            thumb_transition: Some(Transition::spring(1400.0, 0.85)),
        }
    }

    fn input_style(&self, spec: InputSpec<'_>, state: InputState) -> InputStyle {
        let r = &self.roles;
        let body = TypeRole::BodyLarge.style();
        let disabled_bg = color_with_alpha(r.on_surface, 0.04);
        let disabled_ink = color_with_alpha(r.on_surface, DISABLED_CONTENT);
        let disabled_border = color_with_alpha(r.on_surface, DISABLED_CONTAINER);
        let active_focus = !state.disabled && (state.focused || state.focus_visible);
        let variant = spec.variant.unwrap_or("filled");

        let width = if spec.full_width {
            solor::percent(100.0)
        } else if spec.multiline {
            px(320.0).into()
        } else {
            px(240.0).into()
        };

        let common_caret = if state.invalid { r.error } else { r.primary };
        let common_selection = color_with_alpha(r.primary, 0.24);
        let common_action_hover_bg = color_with_alpha(r.on_surface_variant, STATE_HOVER);

        if variant == "search_bar" {
            let bg = if state.hovered && !state.disabled {
                color_mix(r.surface_container_high, r.on_surface, 0.06)
            } else {
                r.surface_container_high
            };
            return InputStyle {
                width,
                height: px(56.0).into(),
                min_width: px(120.0).into(),
                min_height: Length::Auto,
                padding: Edges {
                    top: px(0.0),
                    right: px(16.0),
                    bottom: px(0.0),
                    left: px(16.0),
                },
                gap: px(12.0),
                radius: Corners::all(ShapeScale::Full.radius()),
                bg: Fill::Solid(bg),
                backdrop: None,
                border_width: px(0.0),
                border_style: BorderStyle::Solid,
                border_fill: Fill::Solid(TRANSPARENT),
                shadows: self.shadows(Elevation::Level0),
                opacity: if state.disabled {
                    DISABLED_CONTENT
                } else {
                    1.0
                },
                focus_ring: self.focus_ring(active_focus, state.invalid),
                text_color: r.on_surface,
                font_size: body.size,
                line_height: body.line_height,
                font_weight: body.weight,
                placeholder_color: r.on_surface_variant,
                selection_bg: common_selection,
                caret_color: common_caret,
                caret_width: px(2.0),
                action_fg: r.on_surface_variant,
                action_hover_fg: r.on_surface,
                action_hover_bg: common_action_hover_bg,
                action_radius: ShapeScale::Full.radius(),
                resize_fg: r.on_surface_variant,
                resize_active_fg: r.primary,
                scrollbar_thumb: color_with_alpha(r.on_surface_variant, 0.45),
                scrollbar_thumb_hover: color_with_alpha(r.on_surface_variant, 0.75),
                scrollbar_thumb_drag: r.primary,
                scrollbar_track_hover: color_with_alpha(r.on_surface, STATE_HOVER),
                chrome: FieldChrome::Outlined,
                label_placement: LabelPlacement::Outside,
                label_color: r.on_surface_variant,
                label_size: px(12.0),
                label_weight: 500,
                label_bg: r.surface,
                indicator_height: px(0.0),
                indicator_color: TRANSPARENT,
            };
        }

        let (single_h, pad_x, font_size) = match spec.size {
            ControlSize::Sm => (px(40.0), px(12.0), px(14.0)),
            ControlSize::Md => (px(56.0), px(16.0), body.size),
            ControlSize::Lg => (px(64.0), px(16.0), body.size),
        };
        let line_height = px((font_size.get() * 1.5).round());
        let height = if spec.multiline {
            Length::Auto
        } else {
            single_h.into()
        };
        let pad_y = if spec.multiline { px(12.0) } else { px(0.0) };

        let label_color = if state.disabled {
            disabled_ink
        } else if state.invalid {
            r.error
        } else if active_focus {
            r.primary
        } else {
            r.on_surface_variant
        };

        let (
            chrome,
            bg,
            border_width,
            border_color,
            radius,
            label_bg,
            indicator_height,
            indicator_color,
        ) = match variant {
            "outlined" => {
                let (bw, bc) = if state.disabled {
                    (px(1.0), disabled_border)
                } else if state.invalid {
                    (if active_focus { px(2.0) } else { px(1.0) }, r.error)
                } else if active_focus {
                    (px(2.0), r.primary)
                } else if state.hovered {
                    (px(1.0), r.on_surface)
                } else {
                    (px(1.0), r.outline)
                };
                (
                    FieldChrome::Outlined,
                    TRANSPARENT,
                    bw,
                    bc,
                    Corners::all(ShapeScale::ExtraSmall.radius()),
                    r.surface,
                    px(0.0),
                    TRANSPARENT,
                )
            }
            "subtle" => {
                let bg = if state.disabled {
                    TRANSPARENT
                } else if state.hovered {
                    color_with_alpha(r.on_surface, STATE_HOVER)
                } else {
                    TRANSPARENT
                };
                (
                    FieldChrome::Outlined,
                    bg,
                    px(0.0),
                    TRANSPARENT,
                    Corners::all(ShapeScale::ExtraSmall.radius()),
                    r.surface,
                    px(0.0),
                    TRANSPARENT,
                )
            }
            _ => {
                let bg = if state.disabled {
                    disabled_bg
                } else if state.hovered {
                    color_mix(r.surface_container_highest, r.on_surface, STATE_HOVER)
                } else {
                    r.surface_container_highest
                };
                let (ind_h, ind_c) = if state.disabled {
                    (px(1.0), disabled_ink)
                } else if state.invalid {
                    (if active_focus { px(2.0) } else { px(1.0) }, r.error)
                } else if active_focus {
                    (px(2.0), r.primary)
                } else if state.hovered {
                    (px(1.0), r.on_surface)
                } else {
                    (px(1.0), r.on_surface_variant)
                };
                let top = ShapeScale::ExtraSmall.radius();
                (
                    FieldChrome::Filled,
                    bg,
                    px(0.0),
                    TRANSPARENT,
                    Corners {
                        top_left: top,
                        top_right: top,
                        bottom_right: px(0.0),
                        bottom_left: px(0.0),
                    },
                    TRANSPARENT,
                    ind_h,
                    ind_c,
                )
            }
        };

        InputStyle {
            width,
            height,
            min_width: px(120.0).into(),
            min_height: Length::Auto,
            padding: Edges {
                top: pad_y,
                right: pad_x,
                bottom: pad_y,
                left: pad_x,
            },
            gap: px(12.0),
            radius,
            bg: Fill::Solid(bg),
            backdrop: None,
            border_width,
            border_style: BorderStyle::Solid,
            border_fill: Fill::Solid(border_color),
            shadows: self.shadows(Elevation::Level0),
            opacity: 1.0,
            focus_ring: FocusRingStyle::NONE,
            text_color: if state.disabled {
                disabled_ink
            } else {
                r.on_surface
            },
            font_size,
            line_height,
            font_weight: body.weight,
            placeholder_color: if state.disabled {
                disabled_ink
            } else {
                r.on_surface_variant
            },
            selection_bg: common_selection,
            caret_color: common_caret,
            caret_width: px(2.0),
            action_fg: r.on_surface_variant,
            action_hover_fg: r.on_surface,
            action_hover_bg: common_action_hover_bg,
            action_radius: ShapeScale::Full.radius(),
            resize_fg: r.on_surface_variant,
            resize_active_fg: r.primary,
            scrollbar_thumb: color_with_alpha(r.on_surface_variant, 0.45),
            scrollbar_thumb_hover: color_with_alpha(r.on_surface_variant, 0.75),
            scrollbar_thumb_drag: r.primary,
            scrollbar_track_hover: color_with_alpha(r.on_surface, STATE_HOVER),
            chrome,
            label_placement: LabelPlacement::Floating,
            label_color,
            label_size: px(12.0),
            label_weight: 500,
            label_bg,
            indicator_height,
            indicator_color,
        }
    }

    fn divider_style(&self, spec: DividerSpec<'_>) -> DividerStyle {
        let r = &self.roles;
        let (line_color, line_style) = match spec.variant {
            Some("subtle") => (
                color_with_alpha(r.outline_variant, 0.55),
                BorderStyle::Solid,
            ),
            Some("strong") => (r.outline, BorderStyle::Solid),
            Some("dashed") => (r.outline_variant, BorderStyle::Dashed),
            Some("dotted") => (r.outline_variant, BorderStyle::Dotted),
            _ => (r.outline_variant, BorderStyle::Solid),
        };
        let label = TypeRole::LabelMedium.style();
        DividerStyle {
            gap: px(12.0),
            opacity: 1.0,
            line_thickness: px(1.0),
            line_color,
            line_style,
            label_color: r.on_surface_variant,
            label_size: label.size,
            label_weight: label.weight,
            padding: Edges::all(px(0.0)),
            length: None,
        }
    }

    fn alert_style(&self, spec: AlertSpec<'_>) -> AlertStyle {
        let r = &self.roles;
        let title = TypeRole::TitleSmall.style();
        let body = TypeRole::BodyMedium.style();
        let (pad_y, pad_x, icon_size) = match spec.size {
            ControlSize::Sm => (px(10.0), px(12.0), px(18.0)),
            ControlSize::Md => (px(16.0), px(16.0), px(20.0)),
            ControlSize::Lg => (px(18.0), px(20.0), px(22.0)),
        };
        let tone = spec.variant.unwrap_or(match spec.kind {
            AlertKind::Neutral => "neutral",
            AlertKind::Info => "info",
            AlertKind::Success => "success",
            AlertKind::Warning => "warning",
            AlertKind::Error => "error",
        });
        let (bg, fg, desc_fg, icon_color) = match tone {
            "info" => (
                r.info_container,
                r.on_info_container,
                r.on_info_container,
                r.info,
            ),
            "success" => (
                r.success_container,
                r.on_success_container,
                r.on_success_container,
                r.success,
            ),
            "warning" => (
                r.warning_container,
                r.on_warning_container,
                r.on_warning_container,
                r.warning,
            ),
            "error" => (
                r.error_container,
                r.on_error_container,
                r.on_error_container,
                r.error,
            ),
            "solid" => (
                r.inverse_surface,
                r.inverse_on_surface,
                r.inverse_on_surface,
                r.inverse_primary,
            ),
            _ => (
                r.surface_container_high,
                r.on_surface,
                r.on_surface_variant,
                r.on_surface_variant,
            ),
        };
        let close_fg = if tone == "solid" {
            r.inverse_on_surface
        } else {
            r.on_surface_variant
        };
        AlertStyle {
            width: Length::Auto,
            padding: Edges {
                top: pad_y,
                right: pad_x,
                bottom: pad_y,
                left: pad_x,
            },
            gap: px(12.0),
            radius: ShapeScale::Medium.radius(),
            bg: Fill::Solid(bg),
            border_width: px(0.0),
            border_style: BorderStyle::None,
            border_fill: Fill::Solid(TRANSPARENT),
            opacity: 1.0,
            icon_size,
            icon_color,
            title_color: fg,
            title_size: title.size,
            title_weight: title.weight,
            description_color: desc_fg,
            description_size: body.size,
            description_weight: body.weight,
            actions_gap: px(8.0),
            close_size: px(28.0),
            close_radius: ShapeScale::Full.radius(),
            close_bg: TRANSPARENT,
            close_hover_bg: color_with_alpha(close_fg, STATE_HOVER),
            close_press_bg: color_with_alpha(close_fg, STATE_PRESSED),
            close_fg,
            close_hover_fg: fg,
            close_focus_ring: self.focus_ring(true, false),
        }
    }

    fn tag_style(&self, spec: TagSpec<'_>, state: TagState) -> TagStyle {
        let r = &self.roles;
        let label = TypeRole::LabelLarge.style();
        let disabled_ink = color_with_alpha(r.on_surface, DISABLED_CONTENT);
        let disabled_border = color_with_alpha(r.on_surface, DISABLED_CONTAINER);
        let (height, pad_x, icon_size) = match spec.size {
            ControlSize::Sm => (px(26.0), px(10.0), px(15.0)),
            ControlSize::Md => (px(32.0), px(12.0), px(18.0)),
            ControlSize::Lg => (px(36.0), px(14.0), px(20.0)),
        };

        let is_filter = spec.variant == Some("filter");
        let is_elevated = spec.variant == Some("elevated");
        let (mut bg, mut fg, mut border_w, mut border_color, mut shadows) = if is_elevated {
            (
                r.surface_container_low,
                r.on_surface_variant,
                px(0.0),
                TRANSPARENT,
                self.shadows(Elevation::Level1),
            )
        } else if is_filter || state.selected {
            (
                r.secondary_container,
                r.on_secondary_container,
                px(0.0),
                TRANSPARENT,
                self.shadows(Elevation::Level0),
            )
        } else {
            match spec.variant {
                Some("primary") => (
                    r.primary_container,
                    r.on_primary_container,
                    px(0.0),
                    TRANSPARENT,
                    self.shadows(Elevation::Level0),
                ),
                Some("accent") => (
                    r.tertiary_container,
                    r.on_tertiary_container,
                    px(0.0),
                    TRANSPARENT,
                    self.shadows(Elevation::Level0),
                ),
                Some("success") => (
                    r.success_container,
                    r.on_success_container,
                    px(0.0),
                    TRANSPARENT,
                    self.shadows(Elevation::Level0),
                ),
                Some("warning") => (
                    r.warning_container,
                    r.on_warning_container,
                    px(0.0),
                    TRANSPARENT,
                    self.shadows(Elevation::Level0),
                ),
                Some("error") => (
                    r.error_container,
                    r.on_error_container,
                    px(0.0),
                    TRANSPARENT,
                    self.shadows(Elevation::Level0),
                ),
                Some("info") => (
                    r.info_container,
                    r.on_info_container,
                    px(0.0),
                    TRANSPARENT,
                    self.shadows(Elevation::Level0),
                ),
                _ => (
                    TRANSPARENT,
                    r.on_surface_variant,
                    px(1.0),
                    r.outline_variant,
                    self.shadows(Elevation::Level0),
                ),
            }
        };

        let icon_color = if state.disabled {
            disabled_ink
        } else if state.selected || is_filter {
            r.on_secondary_container
        } else {
            r.primary
        };

        if state.disabled {
            bg = if border_w.get() > 0.0 {
                TRANSPARENT
            } else {
                color_with_alpha(r.on_surface, DISABLED_CONTAINER)
            };
            fg = disabled_ink;
            border_color = if border_w.get() > 0.0 {
                disabled_border
            } else {
                TRANSPARENT
            };
            shadows = self.shadows(Elevation::Level0);
        } else if spec.interactive {
            if state.pressed {
                bg = if bg.alpha == 0 {
                    color_with_alpha(fg, STATE_PRESSED)
                } else {
                    color_mix(bg, fg, STATE_PRESSED)
                };
            } else if state.hovered {
                bg = if bg.alpha == 0 {
                    color_with_alpha(fg, STATE_HOVER)
                } else {
                    color_mix(bg, fg, STATE_HOVER)
                };
            }
        }
        if state.selected && !state.disabled {
            border_w = px(0.0);
            border_color = TRANSPARENT;
        }

        let close_bg = if state.disabled {
            TRANSPARENT
        } else if state.close_pressed {
            color_with_alpha(fg, 0.16)
        } else if state.close_hovered {
            color_with_alpha(fg, 0.12)
        } else {
            TRANSPARENT
        };

        TagStyle {
            height: height.into(),
            min_width: Length::Auto,
            padding: Edges {
                top: px(0.0),
                right: pad_x,
                bottom: px(0.0),
                left: pad_x,
            },
            gap: px(8.0),
            radius: if spec.pill {
                ShapeScale::Full.radius()
            } else {
                ShapeScale::Small.radius()
            },
            bg: Fill::Solid(bg),
            border_width: border_w,
            border_style: BorderStyle::Solid,
            border_fill: Fill::Solid(border_color),
            shadows,
            opacity: 1.0,
            focus_ring: self
                .focus_ring(spec.interactive && state.focused && !state.disabled, false),
            label_color: fg,
            label_size: label.size,
            label_weight: label.weight,
            icon_size,
            icon_color,
            close_size: px(18.0),
            close_radius: ShapeScale::Full.radius(),
            close_bg: Fill::Solid(close_bg),
            close_fg: fg,
            close_focus_ring: self.focus_ring(state.close_focused && !state.disabled, false),
        }
    }

    fn badge_style(&self, spec: BadgeSpec<'_>) -> BadgeStyle {
        let r = &self.roles;
        let label = TypeRole::LabelSmall.style();
        let (min_w, height, dot_size, pad_x, font_size) = match spec.size {
            ControlSize::Sm => (px(14.0), px(14.0), px(6.0), px(3.0), px(10.0)),
            ControlSize::Md => (px(16.0), px(16.0), px(6.0), px(4.0), label.size),
            ControlSize::Lg => (px(20.0), px(20.0), px(8.0), px(6.0), px(12.0)),
        };
        let (bg, fg) = match spec.variant {
            Some("primary") => (r.primary, r.on_primary),
            Some("accent") => (r.tertiary, r.on_tertiary),
            Some("success") => (r.success, r.on_success),
            Some("warning") => (r.warning, r.on_warning),
            Some("info") => (r.info, r.on_info),
            Some("neutral") => (r.surface_container_highest, r.on_surface),
            _ => (r.error, r.on_error),
        };
        BadgeStyle {
            min_width: min_w.into(),
            height,
            dot_size,
            padding_x: pad_x,
            radius: ShapeScale::Full.radius(),
            bg: Fill::Solid(bg),
            backdrop: None,
            shadows: self.shadows(Elevation::Level0),
            border_width: px(0.0),
            border_style: BorderStyle::None,
            border_fill: Fill::Solid(TRANSPARENT),
            label_color: fg,
            font_size,
            font_weight: label.weight,
        }
    }

    fn radio_style(&self, spec: RadioSpec<'_>, state: RadioState) -> RadioStyle {
        let r = &self.roles;
        let body = TypeRole::BodyMedium.style();
        let disabled_ink = color_with_alpha(r.on_surface, DISABLED_CONTENT);
        let (indicator_size, dot_size) = match spec.size {
            ControlSize::Sm => (px(18.0), px(8.0)),
            ControlSize::Md => (px(20.0), px(10.0)),
            ControlSize::Lg => (px(24.0), px(12.0)),
        };
        let accent = if state.invalid { r.error } else { r.primary };
        let border_color = if state.disabled {
            disabled_ink
        } else if state.selected || state.invalid {
            accent
        } else if state.hovered {
            r.on_surface
        } else {
            r.on_surface_variant
        };
        let layer_color = if state.invalid {
            r.error
        } else if state.selected {
            r.primary
        } else {
            r.on_surface
        };
        let layer_opacity = if state.disabled {
            0.0
        } else if state.pressed {
            STATE_PRESSED
        } else if state.focused {
            STATE_FOCUS
        } else if state.hovered {
            STATE_HOVER
        } else {
            0.0
        };

        RadioStyle {
            group_gap: px(12.0),
            item_gap: px(12.0),
            item_padding_y: px(4.0),
            opacity: 1.0,
            cursor: if state.disabled {
                Cursor::NotAllowed
            } else {
                Cursor::Pointer
            },
            indicator_size,
            indicator_radius: ShapeScale::Full.radius(),
            indicator_bg: Fill::Solid(TRANSPARENT),
            cap_backdrop: None,
            indicator_border_width: px(2.0),
            indicator_border_style: BorderStyle::Solid,
            indicator_border_color: border_color,
            indicator_shadows: self.shadows(Elevation::Level0),
            focus_ring: self.focus_ring(state.focused && !state.disabled, state.invalid),
            dot_size,
            dot_bg: Fill::Solid(if state.disabled { disabled_ink } else { accent }),
            label_color: if state.disabled {
                disabled_ink
            } else {
                r.on_surface
            },
            label_size: body.size,
            label_weight: body.weight,
            feedback: FeedbackSpec {
                color: layer_color,
                state_opacity: layer_opacity,
                ripple: if state.disabled {
                    None
                } else {
                    Some(RippleMode::Unbounded)
                },
                radius: ShapeScale::Full.radius().into(),
                animations_enabled: !state.disabled,
            },
        }
    }

    fn slider_style(&self, spec: SliderSpec<'_>, state: SliderState) -> SliderStyle {
        let r = &self.roles;
        let disabled_track = color_with_alpha(r.on_surface, DISABLED_CONTAINER);
        let disabled_fill = color_with_alpha(r.on_surface, DISABLED_CONTENT);
        // M3 Expressive Slider: 16dp track with 4x44dp vertical bar handle (narrows to 2dp on press).
        let (height, track_h, thumb_h) = match spec.size {
            ControlSize::Sm => (px(36.0), px(12.0), px(36.0)),
            ControlSize::Md => (px(44.0), px(16.0), px(44.0)),
            ControlSize::Lg => (px(52.0), px(24.0), px(52.0)),
        };
        let thumb_w = if state.pressed && !state.disabled {
            px(2.0)
        } else {
            px(4.0)
        };
        let (track_color, fill_color, ring_color) = if state.disabled {
            (disabled_track, disabled_fill, None)
        } else if state.invalid {
            (r.error_container, r.error, state.focused.then_some(r.error))
        } else {
            (
                r.secondary_container,
                r.primary,
                state.focused.then_some(r.secondary),
            )
        };
        SliderStyle {
            width: percent(100.0),
            height: height.into(),
            opacity: 1.0,
            track_height: track_h,
            track_radius: ShapeScale::Full.radius(),
            track_bg: Fill::Solid(track_color),
            track_gap: px(6.0),
            track_end_dot: true,
            inset_thumb: false,
            fill_bg: Fill::Solid(fill_color),
            thumb_width: thumb_w,
            thumb_height: if spec.wavy {
                thumb_h.min(px(28.0))
            } else {
                thumb_h
            },
            thumb_radius: ShapeScale::Full.radius(),
            thumb_bg: Fill::Solid(fill_color),
            thumb_backdrop: None,
            thumb_lens_backdrop: None,
            thumb_border_width: px(0.0),
            thumb_border_color: TRANSPARENT,
            thumb_shadows: self.shadows(Elevation::Level0),
            focus_ring_color: ring_color,
            cursor: if state.disabled {
                Cursor::NotAllowed
            } else if state.pressed {
                Cursor::Grabbing
            } else {
                Cursor::Pointer
            },
        }
    }

    fn progress_style(&self, spec: ProgressSpec<'_>, _state: ProgressState) -> ProgressStyle {
        let r = &self.roles;
        let label = TypeRole::LabelMedium.style();
        let is_ring = matches!(spec.shape, ProgressShape::Ring | ProgressShape::WavyRing);
        let is_wavy = spec.shape == ProgressShape::Wavy;

        let (graphic_width, graphic_height, thickness) = if is_ring {
            match spec.size {
                ControlSize::Sm => (px(36.0).into(), px(36.0).into(), px(4.0)),
                ControlSize::Md => (px(48.0).into(), px(48.0).into(), px(4.0)),
                ControlSize::Lg => (px(64.0).into(), px(64.0).into(), px(5.0)),
            }
        } else {
            let (h, thick) = match spec.size {
                ControlSize::Sm => (px(if is_wavy { 12.0 } else { 4.0 }), px(4.0)),
                ControlSize::Md => (px(if is_wavy { 16.0 } else { 4.0 }), px(4.0)),
                ControlSize::Lg => (px(if is_wavy { 20.0 } else { 8.0 }), px(8.0)),
            };
            (percent(100.0), h.into(), thick)
        };

        let fill_color = match spec.variant {
            Some("success") => r.success,
            Some("warning") => r.warning,
            Some("error") => r.error,
            Some("accent") => r.tertiary,
            Some("info") => r.info,
            _ => r.primary,
        };
        let track_color = r.secondary_container;

        ProgressStyle {
            graphic_width,
            graphic_height,
            gap: px(10.0),
            opacity: 1.0,
            thickness,
            track_radius: ShapeScale::Full.radius(),
            track_fill: Fill::Solid(track_color),
            track_gap: if is_wavy { px(6.0) } else { px(0.0) },
            track_end_dot: is_wavy,
            track_color,
            fill_fill: Fill::Solid(fill_color),
            fill_color,
            label_color: r.on_surface_variant,
            label_size: label.size,
            label_weight: label.weight,
        }
    }

    fn tabs_style(&self, _spec: TabsSpec<'_>) -> TabsStyle {
        let r = &self.roles;
        let body = TypeRole::BodyMedium.style();
        TabsStyle {
            root_gap: px(16.0),
            list_gap: px(0.0),
            list_divider: r.outline_variant,
            panel_padding: px(16.0),
            panel_radius: ShapeScale::Medium.radius(),
            panel_bg: Fill::Solid(r.surface),
            panel_border_width: px(0.0),
            panel_border_style: BorderStyle::None,
            panel_border_color: TRANSPARENT,
            panel_fg: r.on_surface,
            panel_font_size: body.size,
            list_padding_x: px(0.0),
            list_padding_y: px(0.0),
            list_radius: px(0.0),
            list_bg: Fill::Solid(TRANSPARENT),
            list_shadows: Rc::from([]),
            list_backdrop: None,
            sliding_indicator: false,
            indicator_bg: Fill::Solid(TRANSPARENT),
            indicator_radius: px(0.0),
            indicator_shadows: Rc::from([]),
            indicator_lens_backdrop: None,
        }
    }

    fn tab_item_style(&self, spec: TabsSpec<'_>, state: TabItemState) -> TabItemStyle {
        let r = &self.roles;
        let label = TypeRole::TitleSmall.style();
        let disabled_ink = color_with_alpha(r.on_surface, DISABLED_CONTENT);
        let is_pill = spec.variant == Some("pill");
        let height = match spec.size {
            ControlSize::Sm => px(40.0),
            ControlSize::Md => px(48.0),
            ControlSize::Lg => px(56.0),
        };
        let fg = if state.disabled {
            disabled_ink
        } else if state.selected {
            r.primary
        } else if state.hovered {
            r.on_surface
        } else {
            r.on_surface_variant
        };
        let layer_color = if state.selected {
            r.primary
        } else {
            r.on_surface
        };
        let layer_opacity = if state.disabled {
            0.0
        } else if state.pressed {
            STATE_PRESSED
        } else if state.focused {
            STATE_FOCUS
        } else if state.hovered {
            STATE_HOVER
        } else {
            0.0
        };
        let radius = if is_pill {
            ShapeScale::Full.radius()
        } else {
            ShapeScale::None.radius()
        };
        let bg = if is_pill && state.selected && !state.disabled {
            r.secondary_container
        } else {
            TRANSPARENT
        };

        TabItemStyle {
            height: height.into(),
            padding_x: px(16.0),
            gap: px(8.0),
            radius,
            bg: Fill::Solid(bg),
            fg: if is_pill && state.selected && !state.disabled {
                r.on_secondary_container
            } else {
                fg
            },
            font_size: label.size,
            font_weight: label.weight,
            icon_size: px(20.0),
            icon_color: if is_pill && state.selected && !state.disabled {
                r.on_secondary_container
            } else {
                fg
            },
            indicator_height: if is_pill { px(0.0) } else { px(3.0) },
            indicator_color: if !is_pill && state.selected {
                if state.disabled {
                    disabled_ink
                } else {
                    r.primary
                }
            } else {
                TRANSPARENT
            },
            indicator_radius: px(3.0),
            opacity: 1.0,
            focus_ring: self.focus_ring(state.focused && !state.disabled, false),
            cursor: if state.disabled {
                Cursor::NotAllowed
            } else {
                Cursor::Pointer
            },
            feedback: FeedbackSpec {
                color: layer_color,
                state_opacity: layer_opacity,
                ripple: if state.disabled {
                    None
                } else {
                    Some(RippleMode::Bounded)
                },
                radius: radius.into(),
                animations_enabled: !state.disabled,
            },
        }
    }

    fn segmented_style(&self, spec: SegmentedSpec<'_>, disabled: bool) -> SegmentedStyle {
        let r = &self.roles;
        let height = match spec.size {
            ControlSize::Sm => px(34.0),
            ControlSize::Md => px(40.0),
            ControlSize::Lg => px(48.0),
        };
        let disabled_border = color_with_alpha(r.on_surface, DISABLED_CONTAINER);
        SegmentedStyle {
            width: if spec.full_width {
                percent(100.0)
            } else {
                px(300.0).into()
            },
            height: height.into(),
            padding_x: px(0.0),
            padding_y: px(0.0),
            radius: ShapeScale::Full.radius(),
            bg: Fill::Solid(TRANSPARENT),
            backdrop: None,
            border_width: px(1.0),
            border_style: BorderStyle::Solid,
            border_color: if disabled { disabled_border } else { r.outline },
            divider_width: px(1.0),
            opacity: 1.0,
            indicator_bg: Fill::Solid(if disabled {
                disabled_border
            } else {
                r.secondary_container
            }),
            indicator_backdrop: None,
            indicator_lens_backdrop: None,
            indicator_radius: ShapeScale::Full.radius(),
            indicator_shadows: self.shadows(Elevation::Level0),
            sliding_indicator: false,
        }
    }

    fn segment_item_style(
        &self,
        _spec: SegmentedSpec<'_>,
        state: SegmentState,
    ) -> SegmentItemStyle {
        let r = &self.roles;
        let label = TypeRole::LabelLarge.style();
        let disabled_border = color_with_alpha(r.on_surface, DISABLED_CONTAINER);
        let disabled_ink = color_with_alpha(r.on_surface, DISABLED_CONTENT);
        let fg = if state.disabled {
            disabled_ink
        } else if state.selected {
            r.on_secondary_container
        } else {
            r.on_surface
        };
        let bg = if state.disabled {
            if state.selected {
                disabled_border
            } else {
                TRANSPARENT
            }
        } else if state.selected {
            r.secondary_container
        } else {
            TRANSPARENT
        };
        let layer_opacity = if state.disabled {
            0.0
        } else if state.pressed {
            STATE_PRESSED
        } else if state.focused {
            STATE_FOCUS
        } else if state.hovered {
            STATE_HOVER
        } else {
            0.0
        };
        let full = ShapeScale::Full.radius();
        let zero = px(0.0);
        let left_r = if state.is_first { full } else { zero };
        let right_r = if state.is_last { full } else { zero };
        SegmentItemStyle {
            padding_x: px(12.0),
            gap: px(8.0),
            radius: Corners {
                top_left: left_r,
                top_right: right_r,
                bottom_right: right_r,
                bottom_left: left_r,
            },
            bg,
            fg,
            font_size: label.size,
            font_weight: label.weight,
            icon_size: px(18.0),
            icon_color: fg,
            focus_ring: self.focus_ring(state.focused && !state.disabled, false),
            cursor: if state.disabled {
                Cursor::NotAllowed
            } else {
                Cursor::Pointer
            },
            feedback: FeedbackSpec {
                color: fg,
                state_opacity: layer_opacity,
                ripple: if state.disabled {
                    None
                } else {
                    Some(RippleMode::Bounded)
                },
                radius: px(0.0).into(),
                animations_enabled: !state.disabled,
            },
        }
    }

    fn button_group_chrome(&self) -> ButtonGroupChrome {
        ButtonGroupChrome {
            gap: px(2.0),
            padding: Edges::all(px(0.0)),
            radius: px(0.0),
            bg: Fill::Solid(TRANSPARENT),
            shadows: self.shadows(Elevation::Level0),
            backdrop: None,
            separator_height: px(0.0),
            separator_color: TRANSPARENT,
            divider_width: px(0.0),
            divider_color: TRANSPARENT,
        }
    }

    fn button_group_item_style(
        &self,
        spec: ButtonGroupSpec<'_>,
        state: ButtonGroupState,
    ) -> ButtonGroupItemStyle {
        let r = &self.roles;
        let label = TypeRole::LabelLarge.style();
        let disabled_bg = color_with_alpha(r.on_surface, DISABLED_CONTAINER);
        let disabled_fg = color_with_alpha(r.on_surface, DISABLED_CONTENT);
        let (height, pad_x) = match spec.size {
            ControlSize::Sm => (px(32.0), px(12.0)),
            ControlSize::Md => (px(40.0), px(16.0)),
            ControlSize::Lg => (px(48.0), px(20.0)),
        };

        let (bg, fg, border_w, border_color) = if state.disabled {
            (disabled_bg, disabled_fg, px(0.0), TRANSPARENT)
        } else if spec.connected_group {
            if state.selected {
                match spec.variant {
                    Some("destructive") => (r.error, r.on_error, px(0.0), TRANSPARENT),
                    Some("tonal") => (
                        r.secondary_container,
                        r.on_secondary_container,
                        px(0.0),
                        TRANSPARENT,
                    ),
                    _ => (r.primary, r.on_primary, px(0.0), TRANSPARENT),
                }
            } else {
                match spec.variant {
                    Some("outlined" | "outline") => (TRANSPARENT, r.primary, px(1.0), r.outline),
                    Some("primary" | "filled") => (r.primary, r.on_primary, px(0.0), TRANSPARENT),
                    _ => (
                        r.secondary_container,
                        r.on_secondary_container,
                        px(0.0),
                        TRANSPARENT,
                    ),
                }
            }
        } else {
            match spec.variant {
                Some("destructive") => (r.error, r.on_error, px(0.0), TRANSPARENT),
                Some("tonal" | "secondary") => (
                    r.secondary_container,
                    r.on_secondary_container,
                    px(0.0),
                    TRANSPARENT,
                ),
                Some("outlined" | "outline") => (TRANSPARENT, r.primary, px(1.0), r.outline),
                _ => (r.primary, r.on_primary, px(0.0), TRANSPARENT),
            }
        };

        let outer_r = ShapeScale::Full.radius();
        let inner_r = if state.selected && state.pressed {
            px(12.0)
        } else if state.selected {
            ShapeScale::Full.radius()
        } else if state.pressed {
            px(8.0)
        } else {
            px(4.0)
        };
        let radius = match spec.slot {
            ButtonGroupSlot::Single => Corners::all(outer_r),
            ButtonGroupSlot::First => {
                let out = if state.selected { inner_r } else { outer_r };
                Corners {
                    top_left: out,
                    bottom_left: out,
                    top_right: inner_r,
                    bottom_right: inner_r,
                }
            }
            ButtonGroupSlot::Middle => Corners::all(inner_r),
            ButtonGroupSlot::Last => {
                let out = if state.selected { inner_r } else { outer_r };
                Corners {
                    top_left: inner_r,
                    bottom_left: inner_r,
                    top_right: out,
                    bottom_right: out,
                }
            }
        };

        let layer_opacity = if state.disabled {
            0.0
        } else if state.pressed {
            STATE_PRESSED
        } else if state.focused {
            STATE_FOCUS
        } else if state.hovered {
            STATE_HOVER
        } else {
            0.0
        };
        let shadows = if !state.disabled && state.hovered && !state.pressed {
            self.shadows(Elevation::Level1)
        } else {
            self.shadows(Elevation::Level0)
        };

        ButtonGroupItemStyle {
            height,
            trigger_width: height + px(4.0),
            padding_x: pad_x,
            gap: px(8.0),
            bg: Fill::Solid(bg),
            fg,
            font_size: label.size,
            font_weight: label.weight,
            border_width: border_w,
            border_style: BorderStyle::Solid,
            border_color,
            shadows,
            opacity: 1.0,
            focus_ring: self.focus_ring(state.focused && !state.disabled, false),
            radius,
            collapse_offset: px(0.0),
            z_index: if state.focused {
                3
            } else if state.selected {
                2
            } else if state.hovered || state.pressed {
                1
            } else {
                0
            },
            show_inner_divider: false,
            divider_width: px(0.0),
            divider_color: TRANSPARENT,
            feedback: FeedbackSpec {
                color: fg,
                state_opacity: layer_opacity,
                ripple: if state.disabled {
                    None
                } else {
                    Some(RippleMode::Bounded)
                },
                radius: inner_r.into(),
                animations_enabled: !state.disabled,
            },
            shape_transition: Some(match self.motion {
                MotionScheme::Expressive => Transition::spring(800.0, 0.7),
                MotionScheme::Standard => Transition::spring(1400.0, 0.9),
            }),
        }
    }

    fn app_bar_style(&self, _spec: AppBarSpec<'_>, state: AppBarState) -> AppBarStyle {
        let r = &self.roles;
        let title = TypeRole::TitleLarge.style();
        AppBarStyle {
            height: px(64.0),
            padding_x: px(16.0),
            gap: px(16.0),
            radius: ShapeScale::Large.radius(),
            bg: Fill::Solid(if state.scrolled {
                r.surface_container
            } else {
                r.surface
            }),
            backdrop: None,
            fg: r.on_surface,
            border_width: px(0.0),
            border_color: TRANSPARENT,
            shadows: if state.scrolled {
                self.shadows(Elevation::Level2)
            } else {
                self.shadows(Elevation::Level0)
            },
            title_color: r.on_surface,
            title_size: title.size,
            title_weight: title.weight,
        }
    }

    fn navigation_bar_style(&self) -> NavigationBarStyle {
        let r = &self.roles;
        NavigationBarStyle {
            height: px(76.0),
            padding_x: px(12.0),
            padding_y: px(0.0),
            gap: px(8.0),
            radius: ShapeScale::Large.radius(),
            bg: Fill::Solid(r.surface_container),
            backdrop: None,
            border_width: px(0.0),
            border_color: TRANSPARENT,
            sliding_indicator: false,
            indicator_bg: Fill::Solid(TRANSPARENT),
            indicator_radius: px(999.0),
            indicator_shadows: Rc::from([]),
            indicator_lens_backdrop: None,
        }
    }

    fn navigation_bar_item_style(&self, state: NavigationItemState) -> NavigationBarItemStyle {
        let r = &self.roles;
        let label = TypeRole::LabelMedium.style();
        let layer_color = if state.selected {
            r.on_secondary_container
        } else {
            r.on_surface
        };
        let layer_opacity = if state.disabled {
            0.0
        } else if state.pressed {
            STATE_PRESSED
        } else if state.focused || state.hovered {
            STATE_HOVER
        } else {
            0.0
        };
        NavigationBarItemStyle {
            padding_x: px(12.0),
            padding_y: px(8.0),
            gap: px(4.0),
            radius: ShapeScale::Large.radius(),
            bg: Fill::Solid(TRANSPARENT),
            fg: if state.selected {
                r.on_surface
            } else {
                r.on_surface_variant
            },
            icon_color: if state.selected {
                r.on_secondary_container
            } else {
                r.on_surface_variant
            },
            icon_size: px(20.0),
            font_size: label.size,
            font_weight: if state.selected { 600 } else { 500 },
            opacity: if state.disabled {
                DISABLED_CONTENT
            } else {
                1.0
            },
            indicator_width: px(64.0),
            indicator_height: px(32.0),
            indicator_radius: ShapeScale::Full.radius(),
            indicator_bg: Fill::Solid(r.secondary_container),
            indicator_active: state.selected,
            focus_ring: self.focus_ring(state.focused && !state.disabled, false),
            feedback: FeedbackSpec {
                color: layer_color,
                state_opacity: layer_opacity,
                ripple: if state.disabled {
                    None
                } else {
                    Some(RippleMode::Bounded)
                },
                radius: ShapeScale::Full.radius().into(),
                animations_enabled: !state.disabled,
            },
        }
    }

    fn navigation_rail_style(&self) -> NavigationRailStyle {
        let r = &self.roles;
        NavigationRailStyle {
            width: px(210.0),
            padding: px(12.0),
            gap: px(6.0),
            radius: px(20.0),
            bg: Fill::Solid(r.surface_container_low),
            border_width: px(1.0),
            border_color: r.outline_variant,
        }
    }

    fn navigation_rail_item_style(&self, state: NavigationItemState) -> NavigationRailItemStyle {
        let r = &self.roles;
        let label = TypeRole::LabelLarge.style();
        let layer_color = if state.selected {
            r.on_secondary_container
        } else {
            r.on_surface
        };
        let layer_opacity = if state.disabled {
            0.0
        } else if state.pressed {
            STATE_PRESSED
        } else if state.focused || state.hovered {
            STATE_HOVER
        } else {
            0.0
        };
        NavigationRailItemStyle {
            height: px(48.0),
            padding_x: px(16.0),
            gap: px(12.0),
            radius: ShapeScale::Full.radius(),
            bg: Fill::Solid(TRANSPARENT),
            indicator_bg: Fill::Solid(r.secondary_container),
            indicator_active: state.selected,
            fg: if state.selected {
                r.on_secondary_container
            } else {
                r.on_surface_variant
            },
            font_size: label.size,
            font_weight: if state.selected { 600 } else { 500 },
            opacity: if state.disabled {
                DISABLED_CONTENT
            } else {
                1.0
            },
            focus_ring: self.focus_ring(state.focused && !state.disabled, false),
            feedback: FeedbackSpec {
                color: layer_color,
                state_opacity: layer_opacity,
                ripple: if state.disabled {
                    None
                } else {
                    Some(RippleMode::Bounded)
                },
                radius: ShapeScale::Full.radius().into(),
                animations_enabled: !state.disabled,
            },
        }
    }

    fn floating_toolbar_style(&self) -> FloatingToolbarStyle {
        let r = &self.roles;
        FloatingToolbarStyle {
            padding: px(6.0),
            gap: px(4.0),
            radius: ShapeScale::Full.radius(),
            bg: Fill::Solid(r.surface_container_high),
            backdrop: None,
            border_width: px(1.0),
            border_color: r.outline_variant,
            shadows: self.shadows(Elevation::Level3),
        }
    }

    fn floating_toolbar_item_style(&self, state: NavigationItemState) -> FloatingToolbarItemStyle {
        let r = &self.roles;
        let label = TypeRole::LabelLarge.style();
        let radius = if state.pressed && !state.disabled {
            px(12.0)
        } else {
            ShapeScale::Full.radius()
        };
        let layer_color = if state.selected {
            r.on_primary
        } else {
            r.on_surface
        };
        let layer_opacity = if state.disabled {
            0.0
        } else if state.pressed {
            STATE_PRESSED
        } else if state.focused || state.hovered {
            STATE_HOVER
        } else {
            0.0
        };
        FloatingToolbarItemStyle {
            height: px(40.0),
            padding_x: if state.selected { px(18.0) } else { px(12.0) },
            gap: px(6.0),
            radius,
            bg: Fill::Solid(if state.selected {
                r.primary
            } else {
                TRANSPARENT
            }),
            fg: if state.selected {
                r.on_primary
            } else {
                r.on_surface_variant
            },
            font_size: label.size,
            font_weight: 500,
            opacity: if state.disabled {
                DISABLED_CONTENT
            } else {
                1.0
            },
            focus_ring: self.focus_ring(state.focused && !state.disabled, false),
            feedback: FeedbackSpec {
                color: layer_color,
                state_opacity: layer_opacity,
                ripple: if state.disabled {
                    None
                } else {
                    Some(RippleMode::Bounded)
                },
                radius: radius.into(),
                animations_enabled: !state.disabled,
            },
        }
    }

    fn tooltip_style(&self, spec: TooltipSpec<'_>) -> TooltipStyle {
        let r = &self.roles;
        if spec.variant == Some("rich") {
            let body = TypeRole::BodyMedium.style();
            let label = TypeRole::LabelSmall.style();
            return TooltipStyle {
                padding: Edges {
                    top: px(10.0),
                    right: px(16.0),
                    bottom: px(10.0),
                    left: px(16.0),
                },
                gap: px(10.0),
                radius: ShapeScale::Medium.radius(),
                bg: Fill::Solid(r.surface_container),
                border_width: px(0.0),
                border_style: BorderStyle::None,
                border_color: TRANSPARENT,
                shadows: self.shadows(Elevation::Level2),
                text_color: r.on_surface_variant,
                font_size: body.size,
                font_weight: body.weight,
                shortcut_color: color_with_alpha(r.on_surface_variant, 0.80),
                shortcut_font_size: label.size,
                shortcut_font_weight: label.weight,
                opacity: 1.0,
                backdrop: None,
            };
        }
        // Official M3 Plain Tooltip: ExtraSmall (4dp), inverse_surface / inverse_on_surface, BodySmall.
        let body = TypeRole::BodySmall.style();
        TooltipStyle {
            padding: Edges {
                top: px(4.0),
                right: px(8.0),
                bottom: px(4.0),
                left: px(8.0),
            },
            gap: px(8.0),
            radius: ShapeScale::ExtraSmall.radius(),
            bg: Fill::Solid(r.inverse_surface),
            border_width: px(0.0),
            border_style: BorderStyle::None,
            border_color: TRANSPARENT,
            shadows: self.shadows(Elevation::Level0),
            text_color: r.inverse_on_surface,
            font_size: body.size,
            font_weight: body.weight,
            shortcut_color: color_with_alpha(r.inverse_on_surface, 0.78),
            shortcut_font_size: px(11.0),
            shortcut_font_weight: 500,
            opacity: 1.0,
            backdrop: None,
        }
    }

    fn popover_style(&self, spec: PopoverSpec<'_>) -> PopoverStyle {
        let r = &self.roles;
        let title = TypeRole::TitleMedium.style();
        let body = TypeRole::BodyMedium.style();
        let (min_w, pad) = match spec.size {
            ControlSize::Sm => (px(216.0), px(12.0)),
            ControlSize::Md => (px(256.0), px(16.0)),
            ControlSize::Lg => (px(320.0), px(20.0)),
        };
        PopoverStyle {
            min_width: min_w.into(),
            padding: Edges::all(pad),
            gap: px(12.0),
            radius: ShapeScale::Medium.radius(),
            bg: Fill::Solid(r.surface_container),
            backdrop: None,
            spring_motion: false,
            border_width: px(0.0),
            border_style: BorderStyle::None,
            border_color: TRANSPARENT,
            shadows: self.shadows(Elevation::Level2),
            focus_ring: self.focus_ring(true, false),
            header_gap: px(4.0),
            title_color: r.on_surface,
            title_size: title.size,
            title_weight: title.weight,
            description_color: r.on_surface_variant,
            description_size: body.size,
            description_weight: body.weight,
            body_gap: px(10.0),
            body_color: r.on_surface,
            close_size: px(28.0),
            close_radius: ShapeScale::Full.radius(),
            close_bg: TRANSPARENT,
            close_hover_bg: color_with_alpha(r.on_surface_variant, STATE_HOVER),
            close_press_bg: color_with_alpha(r.on_surface_variant, STATE_PRESSED),
            close_fg: r.on_surface_variant,
            close_hover_fg: r.on_surface,
            close_focus_ring: self.focus_ring(true, false),
        }
    }

    fn menu_style(&self, spec: MenuSpec<'_>) -> MenuStyle {
        let r = &self.roles;
        let vibrant = spec.variant == Some("vibrant");
        let compact = spec.variant == Some("compact");
        let section_type = TypeRole::LabelMedium.style();
        let (min_w, item_h) = match spec.size {
            ControlSize::Sm => (px(176.0), px(36.0)),
            ControlSize::Md => (px(200.0), if compact { px(36.0) } else { px(44.0) }),
            ControlSize::Lg => (px(236.0), px(48.0)),
        };
        MenuStyle {
            min_width: min_w.into(),
            padding: Edges {
                top: px(8.0),
                right: px(4.0),
                bottom: px(8.0),
                left: px(4.0),
            },
            gap: px(2.0),
            radius: if vibrant {
                ShapeScale::Large.radius()
            } else {
                ShapeScale::Medium.radius()
            },
            bg: Fill::Solid(if vibrant {
                r.tertiary_container
            } else {
                r.surface_container
            }),
            backdrop: None,
            opening_mode: if spec.variant == Some("menu") {
                MenuOpeningMode::Grow
            } else {
                MenuOpeningMode::Stretch
            },
            spring_motion: false,
            border_width: px(0.0),
            border_style: BorderStyle::None,
            border_color: TRANSPARENT,
            shadows: self.shadows(Elevation::Level2),
            focus_ring: self.focus_ring(true, false),
            separator_height: px(1.0),
            separator_py: px(6.0),
            separator_px: px(12.0),
            separator_color: r.outline_variant,
            section_px: px(12.0),
            section_pt: px(8.0),
            section_pb: px(4.0),
            section_font_size: section_type.size,
            section_font_weight: section_type.weight,
            section_fg: if vibrant {
                r.on_tertiary_container
            } else {
                r.on_surface_variant
            },
            item_min_height: item_h,
        }
    }

    fn menu_item_style(&self, spec: MenuSpec<'_>, state: MenuItemState) -> MenuItemStyle {
        let r = &self.roles;
        let vibrant = spec.variant == Some("vibrant");
        let compact = spec.variant == Some("compact");
        let label_type = TypeRole::LabelLarge.style();
        let shortcut_type = TypeRole::LabelMedium.style();
        let disabled_ink = color_with_alpha(r.on_surface, DISABLED_CONTENT);
        let (min_h, pad_x) = match spec.size {
            ControlSize::Sm => (px(36.0), px(10.0)),
            ControlSize::Md => (if compact { px(36.0) } else { px(44.0) }, px(12.0)),
            ControlSize::Lg => (px(48.0), px(14.0)),
        };
        let active = state.highlighted || state.hovered || state.focused;
        let (bg, fg, icon_fg, shortcut_fg, indicator_fg, layer_color) = if state.disabled {
            (
                TRANSPARENT,
                disabled_ink,
                disabled_ink,
                disabled_ink,
                disabled_ink,
                r.on_surface,
            )
        } else if state.destructive {
            let bg = if state.highlighted && !state.hovered {
                color_with_alpha(r.error, STATE_HOVER)
            } else {
                TRANSPARENT
            };
            (
                bg,
                r.error,
                r.error,
                color_with_alpha(r.error, 0.78),
                r.error,
                r.error,
            )
        } else if state.selected {
            let (sel_bg, sel_fg) = if vibrant {
                (r.tertiary, r.on_tertiary)
            } else {
                (r.secondary_container, r.on_secondary_container)
            };
            (
                sel_bg,
                sel_fg,
                sel_fg,
                color_with_alpha(sel_fg, 0.80),
                sel_fg,
                sel_fg,
            )
        } else {
            let base_fg = if vibrant {
                r.on_tertiary_container
            } else {
                r.on_surface
            };
            let sub_fg = if vibrant {
                color_with_alpha(r.on_tertiary_container, 0.82)
            } else {
                r.on_surface_variant
            };
            let bg = if state.highlighted && !state.hovered {
                color_with_alpha(base_fg, STATE_HOVER)
            } else {
                TRANSPARENT
            };
            (bg, base_fg, sub_fg, sub_fg, r.primary, base_fg)
        };

        let layer_opacity = if state.disabled {
            0.0
        } else if state.pressed {
            STATE_PRESSED
        } else if state.focused {
            STATE_FOCUS
        } else if state.hovered {
            STATE_HOVER
        } else {
            0.0
        };
        // M3 Expressive vertical menu items use 8dp (12dp when selected) rounded highlight rows.
        let radius = if state.selected {
            ShapeScale::Medium.radius()
        } else {
            ShapeScale::Small.radius()
        };
        MenuItemStyle {
            min_height: min_h,
            padding_x: pad_x,
            padding_y: px(6.0),
            gap: px(12.0),
            radius,
            bg: Fill::Solid(bg),
            fg,
            font_size: label_type.size,
            font_weight: if state.selected {
                600
            } else {
                label_type.weight
            },
            shortcut_fg,
            shortcut_font_size: shortcut_type.size,
            icon_size: px(18.0),
            icon_fg,
            indicator_size: px(16.0),
            indicator_fg,
            chevron_size: px(16.0),
            chevron_fg: if state.disabled {
                disabled_ink
            } else if state.selected {
                fg
            } else if active {
                r.on_surface
            } else {
                r.on_surface_variant
            },
            opacity: 1.0,
            cursor: if state.disabled {
                Cursor::NotAllowed
            } else {
                Cursor::Pointer
            },
            feedback: FeedbackSpec {
                color: layer_color,
                state_opacity: layer_opacity,
                ripple: if state.disabled {
                    None
                } else {
                    Some(RippleMode::Bounded)
                },
                radius: radius.into(),
                animations_enabled: !state.disabled,
            },
        }
    }

    fn select_trigger_style(
        &self,
        spec: SelectSpec<'_>,
        state: SelectTriggerState,
    ) -> SelectTriggerStyle {
        let r = &self.roles;
        let body = TypeRole::BodyLarge.style();
        let disabled_ink = color_with_alpha(r.on_surface, DISABLED_CONTENT);
        let disabled_border = color_with_alpha(r.on_surface, DISABLED_CONTAINER);
        let (height, pad_x, font_size) = match spec.size {
            ControlSize::Sm => (px(38.0), px(12.0), px(14.0)),
            ControlSize::Md => (px(48.0), px(16.0), body.size),
            ControlSize::Lg => (px(56.0), px(16.0), body.size),
        };
        let is_filled = spec.variant == Some("filled");
        let is_subtle = spec.variant == Some("subtle");
        let invalid = state.invalid || spec.variant == Some("invalid");
        let active = !state.disabled && (state.open || state.focused);

        let (bg, border_width, border_color) = if state.disabled {
            (
                if is_filled {
                    color_with_alpha(r.on_surface, 0.04)
                } else {
                    TRANSPARENT
                },
                if is_subtle { px(0.0) } else { px(1.0) },
                disabled_border,
            )
        } else if is_filled {
            let fill = if state.hovered {
                color_mix(r.surface_container_highest, r.on_surface, STATE_HOVER)
            } else {
                r.surface_container_highest
            };
            let bc = if invalid {
                r.error
            } else if active {
                r.primary
            } else {
                r.on_surface_variant
            };
            (fill, if active { px(2.0) } else { px(1.0) }, bc)
        } else if is_subtle {
            let fill = if state.pressed {
                color_with_alpha(r.on_surface, STATE_PRESSED)
            } else if state.hovered || state.open {
                color_with_alpha(r.on_surface, STATE_HOVER)
            } else {
                TRANSPARENT
            };
            (fill, px(0.0), TRANSPARENT)
        } else {
            // M3 Outlined Exposed Dropdown Menu field.
            let bw = if active { px(2.0) } else { px(1.0) };
            let bc = if invalid {
                r.error
            } else if active {
                r.primary
            } else if state.hovered {
                r.on_surface
            } else {
                r.outline
            };
            (r.surface, bw, bc)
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
            gap: px(10.0),
            radius: ShapeScale::ExtraSmall.radius(),
            bg: Fill::Solid(bg),
            border_width,
            border_style: if border_width.get() > 0.0 {
                BorderStyle::Solid
            } else {
                BorderStyle::None
            },
            border_color,
            shadows: self.shadows(Elevation::Level0),
            opacity: 1.0,
            value_fg: if state.disabled {
                disabled_ink
            } else {
                r.on_surface
            },
            placeholder_fg: if state.disabled {
                disabled_ink
            } else {
                r.on_surface_variant
            },
            font_size,
            font_weight: body.weight,
            icon_size: px(18.0),
            icon_fg: if state.disabled {
                disabled_ink
            } else {
                r.on_surface_variant
            },
            chevron_size: px(18.0),
            chevron_fg: if state.disabled {
                disabled_ink
            } else if invalid {
                r.error
            } else if active {
                r.primary
            } else {
                r.on_surface_variant
            },
            focus_ring: self.focus_ring(state.focused && !state.disabled, invalid),
            cursor: if state.disabled {
                Cursor::NotAllowed
            } else {
                Cursor::Pointer
            },
            backdrop: None,
        }
    }

    fn select_popup_style(&self, _spec: SelectSpec<'_>) -> SelectPopupStyle {
        let r = &self.roles;
        let body = TypeRole::BodyMedium.style();
        SelectPopupStyle {
            min_width: px(140.0).into(),
            padding: Edges {
                top: px(8.0),
                right: px(4.0),
                bottom: px(8.0),
                left: px(4.0),
            },
            gap: px(2.0),
            radius: ShapeScale::Medium.radius(),
            bg: Fill::Solid(r.surface_container),
            border_width: px(0.0),
            border_style: BorderStyle::None,
            border_color: TRANSPARENT,
            shadows: self.shadows(Elevation::Level2),
            empty_px: px(16.0),
            empty_py: px(14.0),
            empty_fg: r.on_surface_variant,
            empty_font_size: body.size,
            row_stride_plain: 44.0,
            row_stride_desc: 60.0,
            backdrop: None,
            spring_motion: false,
        }
    }

    fn select_option_style(
        &self,
        spec: SelectSpec<'_>,
        state: SelectOptionState,
    ) -> SelectOptionStyle {
        let r = &self.roles;
        let label = TypeRole::BodyLarge.style();
        let desc = TypeRole::BodySmall.style();
        let disabled_ink = color_with_alpha(r.on_surface, DISABLED_CONTENT);
        let (min_h, pad_x, font_size) = match spec.size {
            ControlSize::Sm => (px(36.0), px(10.0), px(13.5)),
            ControlSize::Md => (px(44.0), px(12.0), label.size),
            ControlSize::Lg => (px(48.0), px(14.0), label.size),
        };
        let (bg, fg, desc_fg, layer_color) = if state.disabled {
            (TRANSPARENT, disabled_ink, disabled_ink, r.on_surface)
        } else if state.selected {
            (
                r.secondary_container,
                r.on_secondary_container,
                color_with_alpha(r.on_secondary_container, 0.82),
                r.on_secondary_container,
            )
        } else {
            let bg = if state.highlighted && !state.hovered {
                color_with_alpha(r.on_surface, STATE_HOVER)
            } else {
                TRANSPARENT
            };
            (bg, r.on_surface, r.on_surface_variant, r.on_surface)
        };
        let layer_opacity = if state.disabled {
            0.0
        } else if state.pressed {
            STATE_PRESSED
        } else if state.hovered {
            STATE_HOVER
        } else {
            0.0
        };
        let radius = ShapeScale::Small.radius();
        SelectOptionStyle {
            min_height: min_h,
            padding_x: pad_x,
            padding_y: px(8.0),
            gap: px(12.0),
            radius,
            bg: Fill::Solid(bg),
            opacity: 1.0,
            fg,
            font_size,
            font_weight: if state.selected { 600 } else { label.weight },
            description_fg: desc_fg,
            description_font_size: desc.size,
            check_size: px(16.0),
            check_fg: fg,
            icon_size: px(18.0),
            icon_fg: if state.disabled {
                disabled_ink
            } else if state.selected {
                fg
            } else {
                r.on_surface_variant
            },
            cursor: if state.disabled {
                Cursor::NotAllowed
            } else {
                Cursor::Pointer
            },
            feedback: FeedbackSpec {
                color: layer_color,
                state_opacity: layer_opacity,
                ripple: if state.disabled {
                    None
                } else {
                    Some(RippleMode::Bounded)
                },
                radius: radius.into(),
                animations_enabled: !state.disabled,
            },
        }
    }

    fn dialog_style(&self, spec: DialogSpec<'_>) -> DialogStyle {
        let r = &self.roles;
        let title = TypeRole::HeadlineSmall.style();
        let body = TypeRole::BodyMedium.style();
        let (width, pad) = match spec.size {
            ControlSize::Sm => (px(312.0), px(24.0)),
            ControlSize::Md => (px(440.0), px(24.0)),
            ControlSize::Lg => (px(560.0), px(28.0)),
        };
        // Official M3 Basic Dialog: 28dp ExtraLarge shape, surface_container_high, Level 3, 24dp padding.
        DialogStyle {
            backdrop_bg: Fill::Solid(color_with_alpha(r.scrim, 0.32)),
            surface_width: width.into(),
            surface_min_width: px(280.0).into(),
            surface_padding: Edges::all(pad),
            surface_gap: px(16.0),
            surface_radius: ShapeScale::ExtraLarge.radius(),
            surface_bg: Fill::Solid(r.surface_container_high),
            surface_backdrop: None,
            spring_motion: false,
            surface_border_width: px(0.0),
            surface_border_style: BorderStyle::None,
            surface_border_color: TRANSPARENT,
            surface_shadows: self.shadows(Elevation::Level3),
            focus_ring: self.focus_ring(true, false),
            header_gap: px(16.0),
            title_color: r.on_surface,
            title_size: title.size,
            title_weight: title.weight,
            description_color: r.on_surface_variant,
            description_size: body.size,
            description_weight: body.weight,
            body_padding: Edges {
                top: px(6.0),
                right: px(0.0),
                bottom: px(6.0),
                left: px(0.0),
            },
            body_gap: px(12.0),
            body_color: r.on_surface,
            footer_gap: px(8.0),
            close_size: px(32.0),
            close_radius: ShapeScale::Full.radius(),
            close_bg: TRANSPARENT,
            close_hover_bg: color_with_alpha(r.on_surface_variant, STATE_HOVER),
            close_press_bg: color_with_alpha(r.on_surface_variant, STATE_PRESSED),
            close_fg: r.on_surface_variant,
            close_hover_fg: r.on_surface,
            close_focus_ring: self.focus_ring(true, false),
        }
    }

    fn drawer_style(&self, spec: DrawerSpec<'_>) -> DrawerStyle {
        let r = &self.roles;
        let title = TypeRole::TitleLarge.style();
        let body = TypeRole::BodyMedium.style();
        let horizontal = matches!(spec.side, DrawerSide::Left | DrawerSide::Right);
        let floating = spec.variant == Some("floating");
        let (default_extent, pad) = match (horizontal, spec.size) {
            (true, ControlSize::Sm) => (px(300.0), px(20.0)),
            (true, ControlSize::Md) => (px(360.0), px(24.0)),
            (true, ControlSize::Lg) => (px(440.0), px(24.0)),
            (false, ControlSize::Sm) => (px(240.0), px(20.0)),
            (false, ControlSize::Md) => (px(320.0), px(24.0)),
            (false, ControlSize::Lg) => (px(420.0), px(24.0)),
        };
        // Official M3 Side Sheet / Navigation Drawer: 16dp Large shape, surface_container_low, Level 1.
        DrawerStyle {
            backdrop_bg: color_with_alpha(r.scrim, 0.32),
            backdrop_padding: if floating { px(12.0) } else { px(0.0) },
            floating,
            default_extent,
            surface_padding: Edges::all(pad),
            surface_gap: px(16.0),
            surface_radius: ShapeScale::Large.radius(),
            surface_bg: Fill::Solid(r.surface_container_low),
            surface_border_width: px(0.0),
            surface_border_style: BorderStyle::None,
            surface_border_color: TRANSPARENT,
            surface_shadows: self.shadows(Elevation::Level1),
            focus_ring: self.focus_ring(true, false),
            header_gap: px(6.0),
            title_color: r.on_surface,
            title_size: title.size,
            title_weight: title.weight,
            description_color: r.on_surface_variant,
            description_size: body.size,
            description_weight: body.weight,
            body_padding: Edges {
                top: px(6.0),
                right: px(0.0),
                bottom: px(6.0),
                left: px(0.0),
            },
            body_gap: px(12.0),
            body_color: r.on_surface,
            footer_gap: px(8.0),
            close_size: px(32.0),
            close_radius: ShapeScale::Full.radius(),
            close_bg: TRANSPARENT,
            close_hover_bg: color_with_alpha(r.on_surface_variant, STATE_HOVER),
            close_press_bg: color_with_alpha(r.on_surface_variant, STATE_PRESSED),
            close_fg: r.on_surface_variant,
            close_hover_fg: r.on_surface,
            close_focus_ring: self.focus_ring(true, false),
            resize_handle_thickness: px(4.0),
            resize_handle_bg: TRANSPARENT,
            resize_handle_hover_bg: color_with_alpha(r.primary, 0.28),
            resize_handle_active_bg: r.primary,
        }
    }

    fn bottom_sheet_style(&self, _spec: BottomSheetSpec<'_>) -> BottomSheetStyle {
        let r = &self.roles;
        let title = TypeRole::TitleLarge.style();
        let body = TypeRole::BodyMedium.style();
        // Official M3 Modal Bottom Sheet: 28dp ExtraLarge top corners, 640dp max width,
        // surface_container_low, Level 1, 32x4dp drag handle at 40% on_surface_variant.
        BottomSheetStyle {
            padding: px(24.0),
            gap: px(14.0),
            top_radius: ShapeScale::ExtraLarge.radius(),
            max_width: px(640.0),
            bg: r.surface_container_low,
            fg: r.on_surface,
            border_width: px(0.0),
            border_color: TRANSPARENT,
            shadows: self.shadows(Elevation::Level1),
            backdrop_bg: color_with_alpha(r.scrim, 0.32),
            handle_width: px(32.0),
            handle_height: px(4.0),
            handle_radius: ShapeScale::Full.radius(),
            handle_bg: color_with_alpha(r.on_surface_variant, 0.40),
            title_fg: r.on_surface,
            title_size: title.size,
            title_weight: title.weight,
            description_fg: r.on_surface_variant,
            description_size: body.size,
            description_weight: body.weight,
            close_fg: r.on_surface_variant,
            close_hover_fg: r.on_surface,
            close_hover_bg: color_with_alpha(r.on_surface_variant, STATE_HOVER),
            close_radius: ShapeScale::Full.radius(),
        }
    }

    fn toast_style(&self, spec: ToastSpec<'_>) -> ToastStyle {
        let r = &self.roles;
        let msg = TypeRole::BodyMedium.style();
        let desc = TypeRole::BodySmall.style();
        let width = match spec.size {
            ControlSize::Sm => px(300.0),
            ControlSize::Md => px(360.0),
            ControlSize::Lg => px(420.0),
        };
        let tone = spec.variant.unwrap_or(match spec.kind {
            ToastKind::Info => "info",
            ToastKind::Success => "success",
            ToastKind::Warning => "warning",
            ToastKind::Error => "error",
            ToastKind::Loading => "loading",
        });
        // Official M3 Snackbar: ExtraSmall (4dp), inverse_surface / inverse_on_surface, Level 3.
        let icon_fg = match tone {
            "success" => color_mix(r.success, r.inverse_on_surface, 0.35),
            "warning" => color_mix(r.warning, r.inverse_on_surface, 0.35),
            "error" => color_mix(r.error, r.inverse_on_surface, 0.35),
            _ => r.inverse_primary,
        };
        ToastStyle {
            width: width.into(),
            min_height: px(48.0),
            padding: Edges {
                top: px(12.0),
                right: px(16.0),
                bottom: px(12.0),
                left: px(16.0),
            },
            gap: px(12.0),
            radius: ShapeScale::ExtraSmall.radius(),
            bg: Fill::Solid(r.inverse_surface),
            border_width: px(0.0),
            border_style: BorderStyle::None,
            border_color: TRANSPARENT,
            shadows: self.shadows(Elevation::Level3),
            message_fg: r.inverse_on_surface,
            message_size: msg.size,
            message_weight: 500,
            description_fg: color_with_alpha(r.inverse_on_surface, 0.80),
            description_size: desc.size,
            description_weight: desc.weight,
            icon_size: px(18.0),
            icon_fg,
            close_size: px(28.0),
            close_radius: ShapeScale::Full.radius(),
            close_fg: r.inverse_on_surface,
            close_hover_bg: Fill::Solid(color_with_alpha(r.inverse_on_surface, STATE_HOVER)),
            close_hover_fg: r.inverse_on_surface,
            close_press_bg: Fill::Solid(color_with_alpha(r.inverse_on_surface, STATE_PRESSED)),
            close_focus_ring: FocusRingStyle::solid(r.inverse_primary, px(2.0), px(2.0)),
            backdrop: None,
        }
    }

    fn calendar_style(&self, spec: CalendarSpec<'_>) -> CalendarStyle {
        let r = &self.roles;
        let disabled_ink = color_with_alpha(r.on_surface, DISABLED_CONTENT);
        let nav_hover = color_mix(r.surface_container_high, r.on_surface, STATE_HOVER);
        let nav_pressed = color_mix(r.surface_container_high, r.on_surface, STATE_PRESSED);

        // Official M3 Docked Date Picker Calendar: 328dp surface_container_high, 28dp ExtraLarge,
        // 40dp full-circle day cells, primary selected day, secondary_container range fill,
        // 1dp primary today ring.
        let mut style = CalendarStyle {
            width: px(328.0),
            padding: Edges::all(px(16.0)),
            gap: px(10.0),
            radius: ShapeScale::ExtraLarge.radius(),
            bg: Fill::Solid(r.surface_container_high),
            border_width: px(0.0),
            border_style: BorderStyle::None,
            border_color: TRANSPARENT,
            shadows: self.shadows(Elevation::Level0),
            header_gap: px(4.0),
            header_fg: r.on_surface_variant,
            header_font_size: px(14.0),
            header_font_weight: 600,
            nav_size: px(36.0),
            nav_radius: ShapeScale::Full.radius(),
            nav_bg: Fill::Solid(TRANSPARENT),
            nav_hover_bg: Fill::Solid(nav_hover),
            nav_pressed_bg: Fill::Solid(nav_pressed),
            nav_fg: r.on_surface_variant,
            nav_hover_fg: r.on_surface,
            weekday_fg: r.on_surface_variant,
            weekday_font_size: px(12.0),
            weekday_font_weight: 500,
            cell_height: px(40.0),
            cell_radius: ShapeScale::Full.radius(),
            cell_bg: Fill::Solid(TRANSPARENT),
            cell_hover_bg: Fill::Solid(nav_hover),
            cell_selected_bg: Fill::Solid(r.primary),
            cell_range_bg: Fill::Solid(r.secondary_container),
            cell_fg: r.on_surface,
            cell_outside_fg: r.on_surface_variant,
            cell_outside_opacity: 0.62,
            cell_selected_fg: r.on_primary,
            cell_range_fg: r.on_secondary_container,
            cell_disabled_fg: disabled_ink,
            cell_disabled_opacity: 1.0,
            cell_today_ring: r.primary,
            cell_today_border_width: px(1.0),
            cell_font_size: px(14.0),
            cell_font_weight: 500,
            day_label_fg: r.on_surface_variant,
            day_label_font_size: px(9.0),
            footer_gap: px(8.0),
            footer_border: r.outline_variant,
            footer_action_fg: r.primary,
            focus_ring: self.focus_ring(true, false),
        };

        match spec.variant {
            Some("plain") => {
                style.width = px(296.0);
                style.bg = Fill::Solid(TRANSPARENT);
                style.border_width = px(0.0);
                style.border_style = BorderStyle::None;
                style.border_color = TRANSPARENT;
                style.radius = px(0.0);
                style.padding = Edges::all(px(0.0));
                style.shadows = self.shadows(Elevation::Level0);
            }
            Some("compact") => {
                style.width = px(288.0);
                style.padding = Edges::all(px(12.0));
                style.gap = px(6.0);
                style.radius = ShapeScale::Large.radius();
                style.cell_height = px(36.0);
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
        let r = &self.roles;
        let body = TypeRole::BodyLarge.style();
        let disabled_ink = color_with_alpha(r.on_surface, DISABLED_CONTENT);
        let disabled_border = color_with_alpha(r.on_surface, DISABLED_CONTAINER);

        let (height, pad_x) = match spec.size {
            ControlSize::Sm => (px(40.0), px(12.0)),
            ControlSize::Md => (px(48.0), px(16.0)),
            ControlSize::Lg => (px(56.0), px(16.0)),
        };

        let is_filled = matches!(spec.variant, Some("filled" | "subtle"));
        let is_ghost = spec.variant == Some("ghost");

        let (mut bg, mut border_width, mut border_color) = if is_filled {
            (r.surface_container_highest, px(0.0), TRANSPARENT)
        } else if is_ghost {
            (TRANSPARENT, px(0.0), TRANSPARENT)
        } else {
            (TRANSPARENT, px(1.0), r.outline)
        };

        let mut value_color = r.on_surface;
        let mut placeholder_color = r.on_surface_variant;
        let mut icon_color = r.on_surface_variant;
        let mut cursor = Cursor::Pointer;

        if state.disabled {
            bg = if is_filled {
                color_with_alpha(r.on_surface, 0.04)
            } else {
                TRANSPARENT
            };
            border_color = if is_filled || is_ghost {
                TRANSPARENT
            } else {
                disabled_border
            };
            value_color = disabled_ink;
            placeholder_color = disabled_ink;
            icon_color = disabled_ink;
            cursor = Cursor::Default;
        } else {
            if state.hovered {
                if is_filled {
                    bg = color_mix(r.surface_container_highest, r.on_surface, STATE_HOVER);
                } else if is_ghost {
                    bg = color_mix(r.surface, r.on_surface, STATE_HOVER);
                } else {
                    border_color = r.on_surface;
                }
            }
            if (state.open || state.focused) && !is_filled && !is_ghost {
                border_width = px(2.0);
                border_color = r.primary;
            }
            if state.invalid && !is_filled && !is_ghost {
                border_color = r.error;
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
            radius: ShapeScale::ExtraSmall.radius(),
            bg: Fill::Solid(bg),
            border_width,
            border_style: if border_width.get() > 0.0 {
                BorderStyle::Solid
            } else {
                BorderStyle::None
            },
            border_color,
            shadows: self.shadows(Elevation::Level0),
            opacity: 1.0,
            cursor,
            focus_ring: self.focus_ring(true, false),
            value_color,
            value_font_size: body.size,
            value_font_weight: body.weight,
            placeholder_color,
            icon_color,
            icon_size: px(16.0),
            clear_radius: ShapeScale::Full.radius(),
            clear_bg: Fill::Solid(TRANSPARENT),
            clear_hover_bg: Fill::Solid(color_mix(r.surface, r.on_surface, STATE_HOVER)),
            clear_fg: r.on_surface_variant,
            clear_hover_fg: r.on_surface,
            popup_padding: Edges::all(px(16.0)),
            popup_radius: ShapeScale::ExtraLarge.radius(),
            popup_bg: Fill::Solid(r.surface_container_high),
            popup_border_width: px(0.0),
            popup_border_style: BorderStyle::None,
            popup_border_color: TRANSPARENT,
            popup_shadows: self.shadows(Elevation::Level3),
            transition_duration: solor_widgets::appearance::DEFAULT_TRANSITION_DURATION,
        }
    }

    fn year_calendar_style(&self, spec: YearCalendarSpec<'_>) -> YearCalendarStyle {
        let r = &self.roles;
        let disabled_ink = color_with_alpha(r.on_surface, DISABLED_CONTENT);
        let nav_hover = color_mix(r.surface_container_low, r.on_surface, STATE_HOVER);
        let nav_pressed = color_mix(r.surface_container_low, r.on_surface, STATE_PRESSED);
        let cell_hover = color_mix(r.surface_container, r.on_surface, STATE_HOVER);

        let mut style = YearCalendarStyle {
            padding: Edges::all(px(20.0)),
            gap: px(16.0),
            radius: ShapeScale::ExtraLarge.radius(),
            bg: Fill::Solid(r.surface_container_low),
            border_width: px(0.0),
            border_style: BorderStyle::None,
            border_color: TRANSPARENT,
            text_color: r.on_surface,
            header_gap: px(8.0),
            header_fg: r.on_surface,
            header_font_size: px(20.0),
            header_font_weight: 600,
            nav_size: px(36.0),
            nav_radius: ShapeScale::Full.radius(),
            nav_bg: Fill::Solid(TRANSPARENT),
            nav_hover_bg: Fill::Solid(nav_hover),
            nav_pressed_bg: Fill::Solid(nav_pressed),
            nav_fg: r.on_surface_variant,
            nav_hover_fg: r.on_surface,
            card_padding: Edges::all(px(12.0)),
            card_radius: ShapeScale::Large.radius(),
            card_border_width: px(0.0),
            card_border_style: BorderStyle::None,
            card_border_color: TRANSPARENT,
            card_hover_border_color: TRANSPARENT,
            card_bg: Fill::Solid(r.surface_container),
            card_hover_bg: Fill::Solid(r.surface_container_high),
            month_header_fg: r.on_surface,
            month_header_hover_fg: r.primary,
            month_header_font_size: px(13.0),
            month_header_font_weight: 600,
            weekday_fg: r.on_surface_variant,
            weekday_font_size: px(10.0),
            weekday_font_weight: 500,
            cell_height: px(24.0),
            cell_height_with_dots: px(28.0),
            cell_gap: px(1.0),
            cell_radius: ShapeScale::Full.radius(),
            cell_bg: TRANSPARENT,
            cell_hover_bg: cell_hover,
            cell_selected_bg: r.primary,
            cell_range_bg: r.secondary_container,
            cell_fg: r.on_surface,
            cell_selected_fg: r.on_primary,
            cell_range_fg: r.on_secondary_container,
            cell_disabled_fg: disabled_ink,
            cell_disabled_opacity: 1.0,
            cell_today_ring: r.primary,
            cell_today_border_width: px(1.0),
            cell_font_size: px(11.0),
            cell_font_weight: 500,
            event_dot_color: r.primary,
            event_dot_size: px(3.5),
            focus_ring: self.focus_ring(true, false),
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
                style.padding = Edges::all(px(12.0));
                style.gap = px(10.0);
                style.card_padding = Edges::all(px(8.0));
                style.card_radius = ShapeScale::Medium.radius();
            }
            _ => {}
        }

        style
    }

    fn avatar_style(&self, spec: AvatarSpec<'_>) -> AvatarStyle {
        let r = &self.roles;
        let (side, fallback_font_size, status_size, overflow_font_size) = match spec.size {
            ControlSize::Sm => (px(28.0), px(11.0), px(8.0), px(10.5)),
            ControlSize::Md => (px(36.0), px(14.0), px(10.0), px(12.0)),
            ControlSize::Lg => (px(48.0), px(17.0), px(12.0), px(14.0)),
        };
        let radius = match spec.shape {
            AvatarShape::Circle => ShapeScale::Full.radius(),
            AvatarShape::Rounded => ShapeScale::Medium.radius(),
        };
        let icon_size = px((side.get() * 0.48).clamp(13.0, 24.0));

        let (bg, border_width, border_color, fallback_fg) = match spec.variant {
            Some("primary") => (
                r.primary_container,
                px(0.0),
                TRANSPARENT,
                r.on_primary_container,
            ),
            Some("accent") => (
                r.tertiary_container,
                px(0.0),
                TRANSPARENT,
                r.on_tertiary_container,
            ),
            Some("subtle") => (
                r.surface_container_high,
                px(0.0),
                TRANSPARENT,
                r.on_surface_variant,
            ),
            Some("bordered") => (r.surface_container_low, px(1.5), r.outline, r.on_surface),
            _ => (
                r.secondary_container,
                px(0.0),
                TRANSPARENT,
                r.on_secondary_container,
            ),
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
            status_ring_color: r.surface,
            status_online: r.success,
            status_busy: r.error,
            status_away: r.warning,
            status_offline: r.outline,
            overflow_bg: Fill::Solid(r.surface_container_highest),
            overflow_fg: r.on_surface_variant,
            overflow_font_size,
            overflow_font_weight: 600,
            group_ring_width: px(2.0),
            group_ring_color: r.surface,
        }
    }

    fn skeleton_style(&self, spec: SkeletonSpec<'_>) -> SkeletonStyle {
        let r = &self.roles;
        let (gap, line_height) = match spec.size {
            ControlSize::Sm => (px(6.0), px(10.0)),
            ControlSize::Md => (px(8.0), px(13.0)),
            ControlSize::Lg => (px(10.0), px(16.0)),
        };
        let (base_color, highlight_color) = match spec.variant {
            Some("subtle") => (r.surface_container_high, r.surface_container_highest),
            _ => (r.surface_container_highest, r.surface_container_low),
        };
        SkeletonStyle {
            gap,
            block_radius: ShapeScale::Medium.radius(),
            line_height,
            line_radius: ShapeScale::Full.radius(),
            base_color,
            highlight_color,
            opacity: 1.0,
        }
    }

    fn empty_state_style(&self, spec: EmptyStateSpec<'_>) -> EmptyStateStyle {
        let r = &self.roles;
        let title_type = TypeRole::TitleMedium.style();
        let body_type = TypeRole::BodyMedium.style();
        let (pad_x, pad_y, gap, icon_box, title_size, desc_size) = match spec.size {
            ControlSize::Sm => (px(20.0), px(24.0), px(12.0), px(40.0), px(14.5), px(12.5)),
            ControlSize::Md => (
                px(28.0),
                px(32.0),
                px(14.0),
                px(52.0),
                title_type.size,
                body_type.size,
            ),
            ControlSize::Lg => (px(36.0), px(44.0), px(16.0), px(64.0), px(18.0), px(14.5)),
        };
        let (bg, border_width, border_style, border_color) = match spec.variant {
            Some("card") => (r.surface_container, px(0.0), BorderStyle::None, TRANSPARENT),
            Some("dashed") => (
                r.surface_container_low,
                px(1.0),
                BorderStyle::Dashed,
                r.outline,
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
            radius: ShapeScale::Large.radius(),
            bg: Fill::Solid(bg),
            border_width,
            border_style,
            border_color,
            opacity: 1.0,
            icon_box_size: icon_box,
            icon_radius: ShapeScale::Full.radius(),
            icon_bg: Fill::Solid(r.secondary_container),
            icon_border_width: px(0.0),
            icon_border_color: TRANSPARENT,
            icon_fg: r.on_secondary_container,
            icon_glyph_size: px((icon_box.get() * 0.46).clamp(18.0, 28.0)),
            title_fg: r.on_surface,
            title_font_size: title_size,
            title_font_weight: 600,
            description_fg: r.on_surface_variant,
            description_font_size: desc_size,
            description_font_weight: body_type.weight,
            actions_gap: px(10.0),
        }
    }

    fn breadcrumb_style(&self, spec: BreadcrumbSpec<'_>) -> BreadcrumbStyle {
        let r = &self.roles;
        let (gap, separator_size, icon_size) = match spec.size {
            ControlSize::Sm => (px(2.0), px(11.0), px(13.0)),
            ControlSize::Md => (px(4.0), px(12.5), px(15.0)),
            ControlSize::Lg => (px(6.0), px(14.0), px(17.0)),
        };
        BreadcrumbStyle {
            gap,
            opacity: 1.0,
            separator_size,
            separator_fg: r.outline,
            icon_size,
            transition_duration: Duration::from_millis(120),
        }
    }

    fn breadcrumb_item_style(
        &self,
        spec: BreadcrumbSpec<'_>,
        state: BreadcrumbItemState,
    ) -> BreadcrumbItemStyle {
        let r = &self.roles;
        let label_type = TypeRole::LabelLarge.style();
        let disabled_ink = color_with_alpha(r.on_surface, DISABLED_CONTENT);
        let (height, padding_x, font_size, ellipsis_font) = match spec.size {
            ControlSize::Sm => (px(26.0), px(8.0), px(12.5), px(12.5)),
            ControlSize::Md => (px(30.0), px(10.0), label_type.size, px(13.5)),
            ControlSize::Lg => (px(34.0), px(12.0), px(15.0), px(14.5)),
        };

        let subtle = spec.variant == Some("subtle");
        let (bg, fg, font_weight) = if state.current {
            (TRANSPARENT, r.on_surface, 600)
        } else if state.disabled {
            (TRANSPARENT, disabled_ink, 500)
        } else if state.pressed {
            (
                color_with_alpha(r.on_surface, STATE_PRESSED),
                r.on_surface,
                500,
            )
        } else if state.hovered {
            (
                color_with_alpha(r.on_surface, STATE_HOVER),
                r.on_surface,
                500,
            )
        } else {
            let rest_fg = if subtle && !state.ellipsis {
                r.outline
            } else {
                r.on_surface_variant
            };
            (TRANSPARENT, rest_fg, 500)
        };

        BreadcrumbItemStyle {
            height,
            min_width: state.ellipsis.then_some(height),
            padding_x,
            gap: px(6.0),
            radius: ShapeScale::Full.radius(),
            bg: Fill::Solid(bg),
            fg,
            font_size: if state.ellipsis {
                ellipsis_font
            } else {
                font_size
            },
            font_weight,
            opacity: 1.0,
            focus_ring: self.focus_ring(state.focused && !state.disabled, false),
        }
    }

    fn disclosure_style(
        &self,
        spec: DisclosureSpec<'_>,
        state: DisclosureState,
    ) -> DisclosureStyle {
        let r = &self.roles;
        let title_type = TypeRole::TitleSmall.style();
        let body_type = TypeRole::BodyMedium.style();
        let disabled_ink = color_with_alpha(r.on_surface, DISABLED_CONTENT);
        let (trigger_h, trigger_px, trigger_gap, icon_sz, title_sz, content_p) = match spec.size {
            ControlSize::Sm => (px(36.0), px(12.0), px(8.0), px(16.0), px(13.5), px(12.0)),
            ControlSize::Md => (
                px(46.0),
                px(16.0),
                px(10.0),
                px(18.0),
                title_type.size,
                px(16.0),
            ),
            ControlSize::Lg => (px(54.0), px(20.0), px(12.0), px(20.0), px(15.5), px(20.0)),
        };

        let (root_radius, root_bg, root_bw, root_bc, divider_color, shadows) = match spec.variant {
            Some("ghost") => (
                ShapeScale::Medium.radius(),
                TRANSPARENT,
                px(0.0),
                TRANSPARENT,
                TRANSPARENT,
                self.shadows(Elevation::Level0),
            ),
            Some("card") => (
                ShapeScale::Large.radius(),
                r.surface_container,
                px(0.0),
                TRANSPARENT,
                r.outline_variant,
                self.shadows(Elevation::Level1),
            ),
            _ => (
                ShapeScale::Large.radius(),
                r.surface_container_low,
                px(1.0),
                r.outline_variant,
                r.outline_variant,
                self.shadows(Elevation::Level0),
            ),
        };

        let trigger_bg = if state.disabled {
            TRANSPARENT
        } else if state.pressed {
            color_with_alpha(r.on_surface, STATE_PRESSED)
        } else if state.hovered {
            color_with_alpha(r.on_surface, STATE_HOVER)
        } else {
            TRANSPARENT
        };

        let chevron_fg = if state.disabled {
            disabled_ink
        } else if state.open {
            r.primary
        } else if state.hovered {
            r.on_surface
        } else {
            r.on_surface_variant
        };

        DisclosureStyle {
            root_radius,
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
            trigger_radius: root_radius,
            flatten_trigger_bottom_when_open: spec.variant != Some("ghost"),
            trigger_bg: Fill::Solid(trigger_bg),
            trigger_opacity: 1.0,
            trigger_cursor: if state.disabled {
                Cursor::NotAllowed
            } else {
                Cursor::Pointer
            },
            focus_ring: self.focus_ring(state.focused && !state.disabled, false),
            chevron_size: icon_sz,
            chevron_fg,
            icon_size: icon_sz,
            icon_fg: if state.disabled {
                disabled_ink
            } else {
                r.on_surface_variant
            },
            title_fg: if state.disabled {
                disabled_ink
            } else {
                r.on_surface
            },
            title_font_size: title_sz,
            title_font_weight: 600,
            content_padding_x: content_p,
            content_padding_y: content_p,
            content_bg: Fill::Solid(TRANSPARENT),
            content_divider_color: divider_color,
            content_fg: r.on_surface_variant,
            content_font_size: body_type.size,
        }
    }

    fn accordion_style(&self, spec: AccordionSpec<'_>) -> AccordionStyle {
        let r = &self.roles;
        match spec.variant {
            Some("bordered") => AccordionStyle {
                gap: px(0.0),
                radius: ShapeScale::Large.radius(),
                bg: Fill::Solid(r.surface_container_low),
                backdrop: None,
                border_width: px(1.0),
                border_style: BorderStyle::Solid,
                border_color: r.outline_variant,
                hide_last_divider: true,
            },
            Some("card") => AccordionStyle {
                gap: px(10.0),
                radius: px(0.0),
                bg: Fill::Solid(TRANSPARENT),
                backdrop: None,
                border_width: px(0.0),
                border_style: BorderStyle::None,
                border_color: TRANSPARENT,
                hide_last_divider: false,
            },
            Some("ghost") => AccordionStyle {
                gap: px(4.0),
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
        let r = &self.roles;
        let title_type = TypeRole::TitleSmall.style();
        let body_type = TypeRole::BodyMedium.style();
        let disabled_ink = color_with_alpha(r.on_surface, DISABLED_CONTENT);
        let (trigger_h, trigger_px, trigger_gap, icon_sz, title_sz, content_px, content_py) =
            match spec.size {
                ControlSize::Sm => (
                    px(38.0),
                    px(14.0),
                    px(8.0),
                    px(16.0),
                    px(13.5),
                    px(14.0),
                    px(10.0),
                ),
                ControlSize::Md => (
                    px(48.0),
                    px(16.0),
                    px(10.0),
                    px(18.0),
                    title_type.size,
                    px(16.0),
                    px(14.0),
                ),
                ControlSize::Lg => (
                    px(56.0),
                    px(20.0),
                    px(12.0),
                    px(20.0),
                    px(15.5),
                    px(20.0),
                    px(16.0),
                ),
            };

        let (item_radius, item_bg, item_bw, item_bc, item_divider_w, trigger_radius, shadows) =
            match spec.variant {
                Some("card") => (
                    ShapeScale::Large.radius(),
                    r.surface_container,
                    px(0.0),
                    TRANSPARENT,
                    px(0.0),
                    ShapeScale::Large.radius(),
                    self.shadows(Elevation::Level1),
                ),
                Some("ghost") => (
                    ShapeScale::Medium.radius(),
                    TRANSPARENT,
                    px(0.0),
                    TRANSPARENT,
                    px(0.0),
                    ShapeScale::Medium.radius(),
                    self.shadows(Elevation::Level0),
                ),
                _ => (
                    px(0.0),
                    TRANSPARENT,
                    px(0.0),
                    r.outline_variant,
                    px(1.0),
                    px(0.0),
                    self.shadows(Elevation::Level0),
                ),
            };

        let trigger_bg = if state.disabled {
            TRANSPARENT
        } else if state.pressed {
            color_with_alpha(r.on_surface, STATE_PRESSED)
        } else if state.hovered {
            color_with_alpha(r.on_surface, STATE_HOVER)
        } else {
            TRANSPARENT
        };

        let chevron_fg = if state.disabled {
            disabled_ink
        } else if state.open {
            r.primary
        } else if state.hovered {
            r.on_surface
        } else {
            r.on_surface_variant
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
            trigger_opacity: 1.0,
            trigger_cursor: if state.disabled {
                Cursor::NotAllowed
            } else {
                Cursor::Pointer
            },
            focus_ring: self.focus_ring(state.focused && !state.disabled, false),
            chevron_size: icon_sz,
            chevron_fg,
            icon_size: icon_sz,
            icon_fg: if state.disabled {
                disabled_ink
            } else {
                r.on_surface_variant
            },
            title_fg: if state.disabled {
                disabled_ink
            } else {
                r.on_surface
            },
            title_font_size: title_sz,
            title_font_weight: 600,
            content_padding_x: content_px,
            content_padding_y: content_py,
            content_bg: Fill::Solid(TRANSPARENT),
            content_fg: r.on_surface_variant,
            content_font_size: body_type.size,
        }
    }

    fn pagination_style(&self, spec: PaginationSpec<'_>) -> PaginationStyle {
        let r = &self.roles;
        let disabled_ink = color_with_alpha(r.on_surface, DISABLED_CONTENT);
        let (gap, control_height, summary_font_size, icon_size) = match spec.size {
            ControlSize::Sm => (px(4.0), px(28.0), px(12.0), px(14.0)),
            ControlSize::Md => (px(6.0), px(34.0), px(13.0), px(16.0)),
            ControlSize::Lg => (px(8.0), px(40.0), px(14.0), px(18.0)),
        };
        PaginationStyle {
            gap,
            icon_size,
            summary_fg: r.on_surface_variant,
            summary_disabled_fg: disabled_ink,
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
        let r = &self.roles;
        let disabled_ink = color_with_alpha(r.on_surface, DISABLED_CONTENT);
        let disabled_bg = color_with_alpha(r.on_surface, DISABLED_CONTAINER);
        let hover_bg = color_with_alpha(r.on_surface, STATE_HOVER);
        let pressed_bg = color_with_alpha(r.on_surface, STATE_PRESSED);

        let (dim, pad_x, font_size, ellipsis_min_w) = match spec.size {
            ControlSize::Sm => (px(28.0), px(8.0), px(12.5), px(24.0)),
            ControlSize::Md => (px(34.0), px(10.0), px(13.5), px(30.0)),
            ControlSize::Lg => (px(40.0), px(12.0), px(14.5), px(34.0)),
        };

        let is_outlined = spec.variant == Some("outlined");
        let is_ghost = spec.variant == Some("ghost");
        let radius = if is_outlined {
            ShapeScale::Small.radius()
        } else {
            ShapeScale::Full.radius()
        };

        let (bg, fg, border_color, font_weight) = match kind {
            PaginationItemKind::ActivePage => {
                if state.disabled {
                    (disabled_bg, disabled_ink, TRANSPARENT, 600)
                } else if is_outlined {
                    let bg = if state.pressed {
                        color_mix(
                            r.secondary_container,
                            r.on_secondary_container,
                            STATE_PRESSED,
                        )
                    } else if state.hovered {
                        color_mix(r.secondary_container, r.on_secondary_container, STATE_HOVER)
                    } else {
                        r.secondary_container
                    };
                    (bg, r.on_secondary_container, r.primary, 600)
                } else if is_ghost {
                    let bg = if state.pressed {
                        color_mix(
                            r.secondary_container,
                            r.on_secondary_container,
                            STATE_PRESSED,
                        )
                    } else if state.hovered {
                        color_mix(r.secondary_container, r.on_secondary_container, STATE_HOVER)
                    } else {
                        r.secondary_container
                    };
                    (bg, r.on_secondary_container, TRANSPARENT, 600)
                } else {
                    let bg = if state.pressed {
                        color_mix(r.primary, r.on_primary, STATE_PRESSED)
                    } else if state.hovered {
                        color_mix(r.primary, r.on_primary, STATE_HOVER)
                    } else {
                        r.primary
                    };
                    (bg, r.on_primary, TRANSPARENT, 600)
                }
            }
            PaginationItemKind::NavButton => {
                let rest_bg = if is_ghost {
                    TRANSPARENT
                } else if is_outlined {
                    r.surface
                } else {
                    r.surface_container_low
                };
                let rest_bc = if is_ghost {
                    TRANSPARENT
                } else {
                    r.outline_variant
                };
                if state.disabled {
                    (TRANSPARENT, disabled_ink, rest_bc, 500)
                } else if state.pressed {
                    (
                        color_mix(rest_bg, r.on_surface, STATE_PRESSED),
                        r.on_surface,
                        if is_ghost { TRANSPARENT } else { r.outline },
                        500,
                    )
                } else if state.hovered {
                    (
                        color_mix(rest_bg, r.on_surface, STATE_HOVER),
                        r.on_surface,
                        if is_ghost { TRANSPARENT } else { r.outline },
                        500,
                    )
                } else {
                    (rest_bg, r.on_surface_variant, rest_bc, 500)
                }
            }
            PaginationItemKind::Ellipsis => {
                if state.disabled {
                    (TRANSPARENT, disabled_ink, TRANSPARENT, 500)
                } else if state.pressed {
                    (pressed_bg, r.on_surface, TRANSPARENT, 500)
                } else if state.hovered {
                    (hover_bg, r.on_surface, TRANSPARENT, 500)
                } else {
                    (TRANSPARENT, r.on_surface_variant, TRANSPARENT, 500)
                }
            }
            PaginationItemKind::Page => {
                let rest_bg = if is_outlined { r.surface } else { TRANSPARENT };
                let rest_bc = if is_outlined {
                    r.outline_variant
                } else {
                    TRANSPARENT
                };
                if state.disabled {
                    (TRANSPARENT, disabled_ink, rest_bc, 500)
                } else if state.pressed {
                    (pressed_bg, r.on_surface, rest_bc, 500)
                } else if state.hovered {
                    (hover_bg, r.on_surface, rest_bc, 500)
                } else {
                    (rest_bg, r.on_surface_variant, rest_bc, 500)
                }
            }
        };

        let is_ellipsis = kind == PaginationItemKind::Ellipsis;
        let is_nav = kind == PaginationItemKind::NavButton;
        let border_width = if border_color.alpha > 0 {
            px(1.0)
        } else {
            px(0.0)
        };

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
            border_style: if border_width.get() > 0.0 {
                BorderStyle::Solid
            } else {
                BorderStyle::None
            },
            border_color,
            bg: Fill::Solid(bg),
            fg,
            font_size,
            font_weight,
            opacity: 1.0,
            focus_ring: self.focus_ring(state.focused && !state.disabled, false),
        }
    }

    fn scroll_area_style(&self, spec: ScrollAreaSpec<'_>) -> ScrollAreaStyle {
        let r = &self.roles;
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
            track_hover_bg: color_with_alpha(r.on_surface, STATE_HOVER),
            thumb_width_rest: px(4.0),
            thumb_width_active: px(6.0),
            thumb_min_length: px(24.0),
            thumb_radius: px(4.0),
            thumb_bg_rest: color_with_alpha(r.on_surface_variant, 0.45),
            thumb_bg_hover: color_with_alpha(r.on_surface_variant, 0.72),
            thumb_bg_drag: color_with_alpha(r.primary, 0.88),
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
                style.track_bg = color_with_alpha(r.surface_container_highest, 0.55);
                style.track_hover_bg = color_with_alpha(r.surface_container_highest, 0.90);
                style.thumb_width_rest = px(6.0);
                style.thumb_width_active = px(8.0);
                style.thumb_min_length = px(28.0);
            }
            _ => {}
        }

        style
    }

    fn split_pane_style(&self, spec: SplitPaneSpec<'_>) -> SplitPaneStyle {
        let r = &self.roles;
        let mut style = SplitPaneStyle {
            root_bg: Fill::Solid(TRANSPARENT),
            first_bg: Fill::Solid(TRANSPARENT),
            second_bg: Fill::Solid(TRANSPARENT),
            handle_thickness: px(1.0),
            handle_active_thickness: px(3.0),
            handle_rest_bg: r.outline_variant,
            handle_hover_bg: r.primary,
            handle_pressed_bg: r.primary,
            handle_focus_bg: r.secondary,
            handle_focus_ring: r.secondary,
            handle_disabled_opacity: DISABLED_CONTENT,
            show_grip: false,
            grip_thickness: px(4.0),
            grip_length: px(32.0),
            grip_radius: ShapeScale::Full.radius(),
            grip_rest_bg: r.outline,
            grip_hover_bg: r.primary,
            grip_pressed_bg: r.primary,
        };

        match spec.variant {
            Some("ghost") => {
                style.handle_rest_bg = TRANSPARENT;
            }
            Some("grip") => {
                style.show_grip = true;
                style.handle_thickness = px(6.0);
                style.handle_active_thickness = px(6.0);
                style.handle_rest_bg = r.surface_container_high;
                style.handle_hover_bg = r.surface_container_highest;
                style.handle_pressed_bg = r.surface_container_highest;
            }
            _ => {}
        }

        style
    }

    fn title_bar_style(&self, spec: TitleBarSpec<'_>) -> TitleBarStyle {
        let r = &self.roles;
        let is_compact = spec.variant == Some("compact") || spec.size == ControlSize::Sm;
        let is_lg = spec.size == ControlSize::Lg && spec.variant != Some("compact");
        let is_transparent = spec.variant == Some("transparent");
        let is_windows = spec.platform == TitleBarPlatform::Windows;

        let (height, pad_x, gap, title_size, btn_dim) = if is_compact {
            (px(34.0), px(6.0), px(6.0), px(12.5), px(26.0))
        } else if is_lg {
            (px(48.0), px(12.0), px(10.0), px(15.0), px(34.0))
        } else {
            (px(40.0), px(8.0), px(8.0), px(13.5), px(28.0))
        };

        let (bg, border_width, border_style, border_color) = if is_transparent {
            (TRANSPARENT, px(0.0), BorderStyle::None, TRANSPARENT)
        } else {
            (
                r.surface_container_low,
                px(1.0),
                BorderStyle::Solid,
                r.outline_variant,
            )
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
            (
                btn_dim,
                btn_dim,
                ShapeScale::Full.radius(),
                px(4.0),
                px(4.0),
            )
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
            title_fg: r.on_surface,
            title_muted_fg: r.on_surface_variant,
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
                fg_rest: r.on_surface,
                bg_hover: Fill::Solid(color_with_alpha(r.on_surface, STATE_HOVER)),
                fg_hover: r.on_surface,
                bg_pressed: Fill::Solid(color_with_alpha(r.on_surface, STATE_PRESSED)),
                fg_pressed: r.on_surface,
            },
            close_button: TitleBarButtonStyle {
                width: btn_w,
                height: btn_h,
                radius: btn_r,
                bg_rest: Fill::Solid(TRANSPARENT),
                fg_rest: r.on_surface,
                bg_hover: Fill::Solid(r.error),
                fg_hover: r.on_error,
                bg_pressed: Fill::Solid(color_mix(r.error, r.on_error, 0.14)),
                fg_pressed: r.on_error,
            },
        }
    }

    fn zoom_view_style(&self, spec: ZoomViewSpec<'_>) -> ZoomViewStyle {
        let r = &self.roles;
        let mut style = ZoomViewStyle {
            radius: ShapeScale::Large.radius(),
            bg: Fill::Solid(r.surface_container_low),
            border_width: px(1.0),
            border_style: BorderStyle::Solid,
            border_color: r.outline_variant,
            opacity: 1.0,
            focus_ring: self.focus_ring(true, false),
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
        let r = &self.roles;
        let body = TypeRole::BodyLarge.style();
        let label = TypeRole::LabelMedium.style();
        let disabled_ink = color_with_alpha(r.on_surface, DISABLED_CONTENT);
        let disabled_border = color_with_alpha(r.on_surface, DISABLED_CONTAINER);
        let (height, pad_x, font_size, stepper_w) = match spec.size {
            ControlSize::Sm => (px(34.0), px(10.0), px(13.5), px(24.0)),
            ControlSize::Md => (px(40.0), px(12.0), body.size, px(28.0)),
            ControlSize::Lg => (px(48.0), px(14.0), body.size, px(32.0)),
        };
        let is_filled = spec.variant == Some("filled");
        let is_subtle = spec.variant == Some("subtle");
        let invalid = state.invalid || spec.variant == Some("invalid");
        let active = !state.disabled && state.focused;

        let (bg, border_width, border_color) = if state.disabled {
            (
                if is_filled {
                    color_with_alpha(r.on_surface, 0.04)
                } else {
                    TRANSPARENT
                },
                if is_subtle { px(0.0) } else { px(1.0) },
                disabled_border,
            )
        } else if is_filled {
            let fill = if state.hovered {
                color_mix(r.surface_container_highest, r.on_surface, STATE_HOVER)
            } else {
                r.surface_container_highest
            };
            let bc = if invalid {
                r.error
            } else if active {
                r.primary
            } else {
                r.outline_variant
            };
            (fill, if active { px(2.0) } else { px(1.0) }, bc)
        } else if is_subtle {
            let fill = if state.hovered || state.focused {
                color_with_alpha(r.on_surface, STATE_HOVER)
            } else {
                TRANSPARENT
            };
            let bc = if invalid {
                r.error
            } else if active {
                r.primary
            } else {
                TRANSPARENT
            };
            (fill, if active || invalid { px(1.5) } else { px(0.0) }, bc)
        } else {
            // M3 Outlined numeric field.
            let bc = if invalid {
                r.error
            } else if active {
                r.primary
            } else if state.hovered {
                r.on_surface
            } else {
                r.outline
            };
            (r.surface, if active { px(2.0) } else { px(1.0) }, bc)
        };

        let stepper_btn = |hovered: bool, pressed: bool, enabled: bool| -> (Rgba, Rgba, f32) {
            if state.disabled || !enabled {
                (TRANSPARENT, disabled_ink, 0.5)
            } else if pressed {
                (
                    color_with_alpha(r.on_surface, STATE_PRESSED),
                    r.on_surface,
                    1.0,
                )
            } else if hovered {
                (
                    color_with_alpha(r.on_surface, STATE_HOVER),
                    r.on_surface,
                    1.0,
                )
            } else {
                (TRANSPARENT, r.on_surface_variant, 1.0)
            }
        };
        let (inc_bg, inc_fg, inc_opacity) =
            stepper_btn(state.inc_hovered, state.inc_pressed, state.can_inc);
        let (dec_bg, dec_fg, dec_opacity) =
            stepper_btn(state.dec_hovered, state.dec_pressed, state.can_dec);

        let prefix_fg = if state.disabled {
            disabled_ink
        } else if state.prefix_scrubbing {
            r.primary
        } else if state.prefix_hovered {
            r.on_surface
        } else {
            r.on_surface_variant
        };

        NumberInputStyle {
            width: if spec.full_width {
                percent(100.0)
            } else {
                px(168.0).into()
            },
            min_width: px(100.0),
            height,
            radius: ShapeScale::ExtraSmall.radius(),
            bg: Fill::Solid(bg),
            border_width,
            border_style: if border_width.get() > 0.0 {
                BorderStyle::Solid
            } else {
                BorderStyle::None
            },
            border_color,
            opacity: 1.0,
            focus_ring: self.focus_ring(state.focus_visible && !state.disabled, invalid),
            input_padding_x: pad_x,
            input_fg: if state.disabled {
                disabled_ink
            } else {
                r.on_surface
            },
            input_font_size: font_size,
            input_font_weight: body.weight,
            placeholder_fg: if state.disabled {
                disabled_ink
            } else {
                r.on_surface_variant
            },
            caret_fg: if invalid { r.error } else { r.primary },
            caret_width: px(1.5),
            selection_bg: color_with_alpha(r.primary, 0.24),
            prefix_padding_left: px(12.0),
            prefix_padding_right: px(4.0),
            prefix_fg,
            prefix_font_size: label.size,
            prefix_font_weight: label.weight,
            suffix_padding_left: px(4.0),
            suffix_padding_right: px(10.0),
            suffix_fg: if state.disabled {
                disabled_ink
            } else {
                r.on_surface_variant
            },
            suffix_font_size: label.size,
            suffix_font_weight: 400,
            stepper_width: stepper_w,
            stepper_border_color: r.outline_variant,
            stepper_bg: Fill::Solid(r.surface_container_low),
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
        let r = &self.roles;
        let section = TypeRole::LabelMedium.style();
        let empty = TypeRole::BodyMedium.style();
        let disabled_ink = color_with_alpha(r.on_surface, DISABLED_CONTENT);
        let option_min_height = match spec.size {
            ControlSize::Sm => px(36.0),
            ControlSize::Md => px(42.0),
            ControlSize::Lg => px(48.0),
        };
        ComboboxStyle {
            width: if spec.full_width {
                percent(100.0)
            } else {
                px(268.0).into()
            },
            min_width: px(140.0),
            chevron_size: px(16.0),
            chevron_fg: if disabled {
                disabled_ink
            } else {
                r.on_surface_variant
            },
            popup_padding_x: px(4.0),
            popup_padding_y: px(6.0),
            popup_radius: ShapeScale::Medium.radius(),
            popup_border_width: px(0.0),
            popup_border_style: BorderStyle::None,
            popup_border_color: TRANSPARENT,
            popup_bg: Fill::Solid(r.surface_container),
            popup_shadows: self.shadows(Elevation::Level2),
            group_min_height: px(26.0),
            group_padding: Edges {
                top: px(8.0),
                right: px(12.0),
                bottom: px(4.0),
                left: px(12.0),
            },
            group_font_size: section.size,
            group_font_weight: section.weight,
            group_fg: r.on_surface_variant,
            empty_padding_x: px(16.0),
            empty_padding_y: px(12.0),
            empty_font_size: empty.size,
            empty_fg: r.on_surface_variant,
            option_min_height,
        }
    }

    fn combobox_option_style(
        &self,
        spec: ComboboxSpec<'_>,
        state: ComboboxOptionState,
    ) -> ComboboxOptionStyle {
        let r = &self.roles;
        let label = TypeRole::BodyLarge.style();
        let desc = TypeRole::BodySmall.style();
        let disabled_ink = color_with_alpha(r.on_surface, DISABLED_CONTENT);
        let (min_h, pad_x, font_size) = match spec.size {
            ControlSize::Sm => (px(36.0), px(10.0), px(13.5)),
            ControlSize::Md => (px(42.0), px(12.0), label.size),
            ControlSize::Lg => (px(48.0), px(14.0), label.size),
        };
        let (bg, fg, desc_fg, icon_fg, check_fg) = if state.disabled {
            (
                TRANSPARENT,
                disabled_ink,
                disabled_ink,
                disabled_ink,
                disabled_ink,
            )
        } else if state.selected {
            let bg = if state.highlighted {
                color_mix(r.secondary_container, r.on_secondary_container, STATE_HOVER)
            } else {
                r.secondary_container
            };
            (
                bg,
                r.on_secondary_container,
                color_with_alpha(r.on_secondary_container, 0.80),
                r.on_secondary_container,
                r.on_secondary_container,
            )
        } else if state.highlighted {
            (
                color_with_alpha(r.on_surface, STATE_HOVER),
                r.on_surface,
                r.on_surface_variant,
                r.on_surface_variant,
                r.primary,
            )
        } else {
            (
                TRANSPARENT,
                r.on_surface,
                r.on_surface_variant,
                r.on_surface_variant,
                r.primary,
            )
        };
        ComboboxOptionStyle {
            min_height: min_h,
            padding_x: pad_x,
            padding_y: px(6.0),
            gap: px(12.0),
            radius: if state.selected {
                ShapeScale::Medium.radius()
            } else {
                ShapeScale::Small.radius()
            },
            bg: Fill::Solid(bg),
            opacity: 1.0,
            fg,
            font_size,
            font_weight: if state.selected { 600 } else { label.weight },
            description_fg: desc_fg,
            description_font_size: desc.size,
            check_size: px(16.0),
            check_fg,
            icon_size: px(18.0),
            icon_fg,
            cursor: if state.disabled {
                Cursor::NotAllowed
            } else {
                Cursor::Pointer
            },
        }
    }

    fn command_palette_style(&self, spec: CommandPaletteSpec<'_>) -> CommandPaletteStyle {
        let r = &self.roles;
        let compact = spec.variant == Some("compact");
        let search_type = TypeRole::BodyLarge.style();
        let section_type = TypeRole::LabelMedium.style();
        let body_type = TypeRole::BodyMedium.style();
        // M3 Search View / Modal Dialog surface: surface_container_high, ExtraLarge (28dp) / Large (16dp), Level 3.
        CommandPaletteStyle {
            backdrop_bg: Fill::Solid(color_with_alpha(r.scrim, 0.36)),
            surface_width: if compact { px(480.0) } else { px(580.0) },
            surface_min_width: px(320.0),
            surface_radius: if compact {
                ShapeScale::Large.radius()
            } else {
                ShapeScale::ExtraLarge.radius()
            },
            surface_border_width: px(0.0),
            surface_border_style: BorderStyle::None,
            surface_border_color: TRANSPARENT,
            surface_bg: Fill::Solid(r.surface_container_high),
            surface_shadows: self.shadows(Elevation::Level3),
            search_height: if compact { px(46.0) } else { px(56.0) },
            search_padding_x: px(18.0),
            search_font_size: search_type.size,
            search_fg: r.on_surface,
            separator_height: px(1.0),
            separator_bg: Fill::Solid(r.outline_variant),
            group_min_height: px(28.0),
            group_padding: Edges {
                top: px(10.0),
                right: px(16.0),
                bottom: px(4.0),
                left: px(16.0),
            },
            group_font_size: section_type.size,
            group_font_weight: section_type.weight,
            group_fg: r.on_surface_variant,
            empty_min_height: px(76.0),
            empty_padding_x: px(20.0),
            empty_padding_y: px(24.0),
            empty_font_size: body_type.size,
            empty_fg: r.on_surface_variant,
            footer_padding_x: px(18.0),
            footer_padding_y: px(10.0),
            footer_gap: px(14.0),
            footer_bg: Fill::Solid(r.surface_container),
            footer_font_size: section_type.size,
            footer_fg: r.on_surface_variant,
            item_min_height: if compact { px(38.0) } else { px(44.0) },
        }
    }

    fn command_item_style(
        &self,
        spec: CommandPaletteSpec<'_>,
        state: CommandItemState,
    ) -> CommandItemStyle {
        let r = &self.roles;
        let compact = spec.variant == Some("compact");
        let label_type = TypeRole::BodyLarge.style();
        let desc_type = TypeRole::BodySmall.style();
        let keycap_type = TypeRole::LabelSmall.style();
        let disabled_ink = color_with_alpha(r.on_surface, DISABLED_CONTENT);
        let (bg, fg, desc_fg, icon_fg, sc_bg, sc_border, sc_fg) = if state.disabled {
            (
                TRANSPARENT,
                disabled_ink,
                disabled_ink,
                disabled_ink,
                color_with_alpha(r.on_surface, 0.04),
                color_with_alpha(r.on_surface, DISABLED_CONTAINER),
                disabled_ink,
            )
        } else if state.active {
            (
                r.secondary_container,
                r.on_secondary_container,
                color_with_alpha(r.on_secondary_container, 0.80),
                r.on_secondary_container,
                color_with_alpha(r.on_secondary_container, 0.12),
                color_with_alpha(r.on_secondary_container, 0.28),
                r.on_secondary_container,
            )
        } else {
            (
                TRANSPARENT,
                r.on_surface,
                r.on_surface_variant,
                r.on_surface_variant,
                r.surface_container_highest,
                r.outline_variant,
                r.on_surface_variant,
            )
        };
        CommandItemStyle {
            min_height: if compact { px(38.0) } else { px(44.0) },
            padding_x: px(12.0),
            padding_y: if compact { px(6.0) } else { px(8.0) },
            gap: px(12.0),
            radius: ShapeScale::Medium.radius(),
            bg: Fill::Solid(bg),
            fg,
            font_size: if compact { px(13.5) } else { label_type.size },
            font_weight: if state.active { 600 } else { label_type.weight },
            opacity: 1.0,
            cursor: if state.disabled {
                Cursor::NotAllowed
            } else {
                Cursor::Pointer
            },
            description_fg: desc_fg,
            description_font_size: desc_type.size,
            icon_size: px(18.0),
            icon_fg,
            shortcut_padding_x: px(7.0),
            shortcut_padding_y: px(2.0),
            shortcut_radius: ShapeScale::Small.radius(),
            shortcut_border_width: px(1.0),
            shortcut_border_color: sc_border,
            shortcut_bg: Fill::Solid(sc_bg),
            shortcut_font_size: keycap_type.size,
            shortcut_font_weight: keycap_type.weight,
            shortcut_fg: sc_fg,
        }
    }

    fn color_picker_style(&self, spec: ColorPickerSpec<'_>, disabled: bool) -> ColorPickerStyle {
        let r = &self.roles;
        let plain = spec.variant == Some("plain");
        let (width, padding, gap, area_h, hue_t, alpha_h, marker) = match spec.size {
            ControlSize::Sm => (
                px(220.0),
                px(10.0),
                px(10.0),
                px(124.0),
                px(16.0),
                px(14.0),
                px(12.0),
            ),
            ControlSize::Md => (
                px(264.0),
                px(14.0),
                px(12.0),
                px(164.0),
                px(20.0),
                px(16.0),
                px(14.0),
            ),
            ControlSize::Lg => (
                px(312.0),
                px(16.0),
                px(14.0),
                px(204.0),
                px(24.0),
                px(18.0),
                px(16.0),
            ),
        };
        ColorPickerStyle {
            width,
            padding: if plain { px(0.0) } else { padding },
            gap,
            radius: if plain {
                px(0.0)
            } else {
                ShapeScale::Large.radius()
            },
            bg: Fill::Solid(if plain {
                TRANSPARENT
            } else {
                r.surface_container_low
            }),
            border_width: if plain { px(0.0) } else { px(1.0) },
            border_style: if plain {
                BorderStyle::None
            } else {
                BorderStyle::Solid
            },
            border_color: if plain {
                TRANSPARENT
            } else {
                r.outline_variant
            },
            opacity: if disabled { 0.55 } else { 1.0 },
            area_height: area_h,
            area_radius: ShapeScale::Medium.radius(),
            hue_thickness: hue_t,
            hue_radius: px(hue_t.get() * 0.5),
            marker_size: marker,
            marker_color: solor::rgb(0xffffff),
            alpha_width: percent(100.0),
            alpha_height: alpha_h,
            alpha_radius: px(alpha_h.get() * 0.5),
            checker_color: if self.mode.is_dark() {
                Rgba::new(255, 255, 255, 44)
            } else {
                Rgba::new(120, 128, 140, 68)
            },
            focus_ring: self.focus_ring(true, false),
        }
    }

    fn color_picker_trigger_style(
        &self,
        spec: ColorPickerSpec<'_>,
        state: ColorPickerTriggerState,
    ) -> ColorPickerTriggerStyle {
        let r = &self.roles;
        let disabled_ink = color_with_alpha(r.on_surface, DISABLED_CONTENT);
        let disabled_border = color_with_alpha(r.on_surface, DISABLED_CONTAINER);
        // Preserve exact 28 / 36 / 44px trigger heights across Sm / Md / Lg.
        let (height, pad_l, pad_r, gap, font_size, swatch) = match spec.size {
            ControlSize::Sm => (px(28.0), px(6.0), px(10.0), px(6.0), px(12.0), px(16.0)),
            ControlSize::Md => (px(36.0), px(8.0), px(12.0), px(8.0), px(13.0), px(20.0)),
            ControlSize::Lg => (px(44.0), px(10.0), px(14.0), px(10.0), px(14.0), px(24.0)),
        };
        let (bg, fg, border_color) = if state.disabled {
            (
                color_with_alpha(r.on_surface, 0.04),
                disabled_ink,
                disabled_border,
            )
        } else if state.active {
            let bg = if state.pressed {
                color_mix(
                    r.secondary_container,
                    r.on_secondary_container,
                    STATE_PRESSED,
                )
            } else if state.hovered {
                color_mix(r.secondary_container, r.on_secondary_container, STATE_HOVER)
            } else {
                r.secondary_container
            };
            (bg, r.on_secondary_container, r.primary)
        } else if state.pressed {
            (
                color_mix(r.surface_container_low, r.on_surface, STATE_PRESSED),
                r.on_surface,
                r.on_surface,
            )
        } else if state.hovered {
            (
                color_mix(r.surface_container_low, r.on_surface, STATE_HOVER),
                r.on_surface,
                r.on_surface,
            )
        } else {
            (r.surface_container_low, r.on_surface, r.outline)
        };
        ColorPickerTriggerStyle {
            height,
            padding_left: pad_l,
            padding_right: pad_r,
            gap,
            radius: ShapeScale::Small.radius(),
            bg: Fill::Solid(bg),
            fg,
            font_size,
            font_weight: 500,
            border_width: px(1.0),
            border_style: BorderStyle::Solid,
            border_color: if !state.disabled && state.focused {
                r.primary
            } else {
                border_color
            },
            opacity: 1.0,
            focus_ring: self.focus_ring(state.focused && !state.disabled, false),
            swatch_size: swatch,
            swatch_radius: ShapeScale::ExtraSmall.radius(),
            swatch_border_color: r.outline_variant,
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
        let r = &self.roles;
        let body = TypeRole::BodyLarge.style();
        let section = TypeRole::LabelMedium.style();
        let empty = TypeRole::BodyMedium.style();
        let disabled_ink = color_with_alpha(r.on_surface, DISABLED_CONTENT);
        let disabled_border = color_with_alpha(r.on_surface, DISABLED_CONTAINER);
        let (min_h, chip_h, font_size, pad_x, pad_y, gap, opt_h) = match spec.size {
            ControlSize::Sm => (
                px(34.0),
                px(24.0),
                px(13.0),
                px(8.0),
                px(4.0),
                px(5.0),
                px(36.0),
            ),
            ControlSize::Md => (
                px(42.0),
                px(28.0),
                body.size,
                px(10.0),
                px(6.0),
                px(6.0),
                px(42.0),
            ),
            ControlSize::Lg => (
                px(48.0),
                px(32.0),
                body.size,
                px(12.0),
                px(7.0),
                px(8.0),
                px(48.0),
            ),
        };
        let is_filled = spec.variant == Some("filled");
        let is_subtle = spec.variant == Some("subtle");
        let invalid = state.invalid || spec.variant == Some("invalid");
        let active = !state.disabled && state.focused;

        let (bg, border_width, border_color) = if state.disabled {
            (
                if is_filled {
                    color_with_alpha(r.on_surface, 0.04)
                } else {
                    TRANSPARENT
                },
                if is_subtle { px(0.0) } else { px(1.0) },
                disabled_border,
            )
        } else if is_filled {
            let fill = if state.hovered {
                color_mix(r.surface_container_highest, r.on_surface, STATE_HOVER)
            } else {
                r.surface_container_highest
            };
            let bc = if invalid {
                r.error
            } else if active {
                r.primary
            } else {
                r.outline_variant
            };
            (fill, if active { px(2.0) } else { px(1.0) }, bc)
        } else if is_subtle {
            let fill = if state.hovered || state.focused {
                color_with_alpha(r.on_surface, STATE_HOVER)
            } else {
                TRANSPARENT
            };
            let bc = if invalid {
                r.error
            } else if active {
                r.primary
            } else {
                TRANSPARENT
            };
            (fill, if active || invalid { px(1.5) } else { px(0.0) }, bc)
        } else {
            let bc = if invalid {
                r.error
            } else if active {
                r.primary
            } else if state.hovered {
                r.on_surface
            } else {
                r.outline
            };
            (r.surface, if active { px(2.0) } else { px(1.0) }, bc)
        };

        let (clear_bg, clear_fg) = if state.disabled {
            (TRANSPARENT, disabled_ink)
        } else if state.clear_pressed {
            (color_with_alpha(r.on_surface, STATE_PRESSED), r.on_surface)
        } else if state.clear_hovered {
            (color_with_alpha(r.on_surface, STATE_HOVER), r.on_surface)
        } else {
            (TRANSPARENT, r.on_surface_variant)
        };

        TagsInputStyle {
            width: if spec.full_width {
                percent(100.0)
            } else {
                px(340.0).into()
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
            radius: ShapeScale::Small.radius(),
            bg: Fill::Solid(bg),
            fg: if state.disabled {
                disabled_ink
            } else {
                r.on_surface
            },
            border_width,
            border_style: if border_width.get() > 0.0 {
                BorderStyle::Solid
            } else {
                BorderStyle::None
            },
            border_color,
            opacity: 1.0,
            focus_ring: self.focus_ring(state.focus_visible && !state.disabled, invalid),
            input_min_width: px(76.0),
            input_font_size: font_size,
            input_font_weight: body.weight,
            input_fg: if state.disabled {
                disabled_ink
            } else {
                r.on_surface
            },
            placeholder_fg: if state.disabled {
                disabled_ink
            } else {
                r.on_surface_variant
            },
            caret_fg: if invalid { r.error } else { r.primary },
            caret_width: px(1.5),
            selection_bg: color_with_alpha(r.primary, 0.24),
            chip_height: chip_h,
            clear_size: px(22.0),
            clear_radius: ShapeScale::Full.radius(),
            clear_bg: Fill::Solid(clear_bg),
            clear_fg,
            popup_padding_x: px(4.0),
            popup_padding_y: px(6.0),
            popup_radius: ShapeScale::Medium.radius(),
            popup_border_width: px(0.0),
            popup_border_style: BorderStyle::None,
            popup_border_color: TRANSPARENT,
            popup_bg: Fill::Solid(r.surface_container),
            popup_shadows: self.shadows(Elevation::Level2),
            group_min_height: px(26.0),
            group_padding: Edges {
                top: px(8.0),
                right: px(12.0),
                bottom: px(4.0),
                left: px(12.0),
            },
            group_font_size: section.size,
            group_font_weight: section.weight,
            group_fg: r.on_surface_variant,
            empty_padding_x: px(16.0),
            empty_padding_y: px(12.0),
            empty_font_size: empty.size,
            empty_fg: r.on_surface_variant,
            option_min_height: opt_h,
        }
    }

    fn tag_chip_style(&self, spec: TagsInputSpec<'_>, state: TagChipState) -> TagChipStyle {
        let r = &self.roles;
        let label = TypeRole::LabelLarge.style();
        let disabled_ink = color_with_alpha(r.on_surface, DISABLED_CONTENT);
        let (height, pad_l, pad_r, font_size, rm_size) = match spec.size {
            ControlSize::Sm => (px(24.0), px(8.0), px(5.0), px(12.0), px(16.0)),
            ControlSize::Md => (px(28.0), px(10.0), px(6.0), px(13.0), px(18.0)),
            ControlSize::Lg => (px(32.0), px(12.0), px(8.0), label.size, px(20.0)),
        };
        // M3 Input Chip: surface_container_low/high + outline_variant rest; secondary_container selected.
        let (bg, border_color, fg) = if state.disabled {
            (
                color_with_alpha(r.on_surface, DISABLED_CONTAINER),
                TRANSPARENT,
                disabled_ink,
            )
        } else if state.selected {
            let bg = if state.hovered {
                color_mix(r.secondary_container, r.on_secondary_container, STATE_HOVER)
            } else {
                r.secondary_container
            };
            (bg, r.secondary_container, r.on_secondary_container)
        } else if state.hovered {
            (
                color_mix(r.surface_container_high, r.on_surface, STATE_HOVER),
                r.outline,
                r.on_surface,
            )
        } else {
            (r.surface_container_high, r.outline_variant, r.on_surface)
        };
        let (rm_bg, rm_fg) = if state.disabled {
            (TRANSPARENT, disabled_ink)
        } else if state.remove_pressed {
            (color_with_alpha(fg, STATE_PRESSED + 0.08), fg)
        } else if state.remove_hovered {
            (color_with_alpha(fg, STATE_HOVER + 0.04), fg)
        } else {
            (TRANSPARENT, color_with_alpha(fg, 0.78))
        };
        TagChipStyle {
            height,
            padding_left: pad_l,
            padding_right: pad_r,
            gap: px(6.0),
            radius: if spec.pill_tags {
                ShapeScale::Full.radius()
            } else {
                ShapeScale::Small.radius()
            },
            bg: Fill::Solid(bg),
            border_width: px(1.0),
            border_style: BorderStyle::Solid,
            border_color,
            opacity: 1.0,
            label_fg: fg,
            label_size: font_size,
            label_weight: label.weight,
            remove_size: rm_size,
            remove_radius: ShapeScale::Full.radius(),
            remove_bg: Fill::Solid(rm_bg),
            remove_fg: rm_fg,
        }
    }

    fn tag_suggestion_style(
        &self,
        spec: TagsInputSpec<'_>,
        state: TagSuggestionState,
    ) -> TagSuggestionStyle {
        let r = &self.roles;
        let label = TypeRole::BodyLarge.style();
        let desc = TypeRole::BodySmall.style();
        let disabled_ink = color_with_alpha(r.on_surface, DISABLED_CONTENT);
        let (min_h, pad_x, font_size) = match spec.size {
            ControlSize::Sm => (px(36.0), px(10.0), px(13.5)),
            ControlSize::Md => (px(42.0), px(12.0), label.size),
            ControlSize::Lg => (px(48.0), px(14.0), label.size),
        };
        let (bg, fg, desc_fg, icon_fg) = if state.disabled {
            (TRANSPARENT, disabled_ink, disabled_ink, disabled_ink)
        } else if state.highlighted {
            (
                color_with_alpha(r.on_surface, STATE_HOVER),
                r.on_surface,
                r.on_surface_variant,
                r.on_surface_variant,
            )
        } else {
            (
                TRANSPARENT,
                r.on_surface,
                r.on_surface_variant,
                r.on_surface_variant,
            )
        };
        TagSuggestionStyle {
            min_height: min_h,
            padding_x: pad_x,
            padding_y: px(6.0),
            gap: px(12.0),
            radius: ShapeScale::Small.radius(),
            bg: Fill::Solid(bg),
            opacity: 1.0,
            fg,
            font_size,
            font_weight: label.weight,
            description_fg: desc_fg,
            description_font_size: desc.size,
            icon_size: px(18.0),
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
        let r = &self.roles;
        let plain = spec.variant == Some("plain");
        let compact = spec.variant == Some("compact");
        // Keep exact 1px row border to preserve measured outer row height invariants.
        let (row_bg, row_border, row_shadows) = if state.dragging {
            (
                r.primary_container,
                r.primary,
                self.shadows(Elevation::Level2),
            )
        } else {
            (
                r.surface_container_low,
                r.outline_variant,
                self.shadows(Elevation::Level0),
            )
        };
        let (handle_bg, handle_fg) = if state.dragging {
            (
                color_with_alpha(r.on_primary_container, STATE_HOVER),
                r.on_primary_container,
            )
        } else if state.handle_hovered {
            (color_with_alpha(r.on_surface, STATE_HOVER), r.on_surface)
        } else {
            (TRANSPARENT, r.on_surface_variant)
        };
        ReorderableListStyle {
            viewport_radius: if plain {
                px(0.0)
            } else {
                ShapeScale::Large.radius()
            },
            viewport_bg: Fill::Solid(if plain {
                TRANSPARENT
            } else {
                r.surface_container_lowest
            }),
            viewport_padding: if plain {
                px(0.0)
            } else if compact {
                px(4.0)
            } else {
                px(6.0)
            },
            viewport_gap: if compact { px(4.0) } else { px(6.0) },
            row_radius: ShapeScale::Medium.radius(),
            row_bg: Fill::Solid(row_bg),
            row_border_width: px(1.0),
            row_border_style: BorderStyle::Solid,
            row_border_color: row_border,
            row_shadows,
            row_focus_ring: if state.focused {
                FocusRingStyle::solid(r.secondary, px(2.0), px(1.0))
            } else {
                FocusRingStyle::NONE
            },
            handle_padding: px(4.0),
            handle_radius: ShapeScale::Small.radius(),
            handle_bg: Fill::Solid(handle_bg),
            handle_fg,
        }
    }

    fn tab_strip_style(&self, spec: TabStripSpec<'_>) -> TabStripStyle {
        let r = &self.roles;
        let label = TypeRole::LabelLarge.style();
        let compact = spec.variant == Some("compact") || spec.size == ControlSize::Sm;
        let (height, tab_h, tab_px, font_size) = if compact {
            (px(36.0), px(28.0), px(8.0), px(12.5))
        } else if spec.size == ControlSize::Lg {
            (px(46.0), px(38.0), px(14.0), label.size)
        } else {
            (px(42.0), px(34.0), px(12.0), px(13.0))
        };
        // M3 Tonal TabStrip: surface_container track, elevated surface_container_low active tab,
        // surface_container_high preview card (256px width, 1px hairline border).
        TabStripStyle {
            height,
            root_bg: Fill::Solid(r.surface_container),
            root_gap: px(4.0),
            root_padding_x: px(6.0),
            track_padding_x: px(4.0),
            track_gap: px(2.0),
            tab_height: tab_h,
            tab_padding_x: tab_px,
            tab_gap: px(8.0),
            tab_radius: if compact {
                ShapeScale::Small.radius()
            } else {
                ShapeScale::Medium.radius()
            },
            chrome_wings: !matches!(spec.variant, Some("pill" | "compact")),
            tab_rest: TabStripTabPaint {
                bg: Fill::Solid(TRANSPARENT),
                fg: r.on_surface_variant,
                opacity: 1.0,
            },
            tab_hover: TabStripTabPaint {
                bg: Fill::Solid(color_with_alpha(r.on_surface, STATE_HOVER)),
                fg: r.on_surface,
                opacity: 1.0,
            },
            tab_selected: TabStripTabPaint {
                bg: Fill::Solid(r.surface_container_low),
                fg: r.on_surface,
                opacity: 1.0,
            },
            tab_disabled_opacity: DISABLED_CONTENT,
            label_font_size: font_size,
            label_font_weight: label.weight,
            close_size: px(20.0),
            close_radius: ShapeScale::Full.radius(),
            close_rest: TabStripButtonPaint {
                bg: Fill::Solid(TRANSPARENT),
                fg: r.on_surface_variant,
            },
            close_hover: TabStripButtonPaint {
                bg: Fill::Solid(color_with_alpha(r.on_surface, STATE_HOVER)),
                fg: r.on_surface,
            },
            divider_width: px(1.0),
            divider_height: px(16.0),
            divider_bg: r.outline_variant,
            add_size: px(28.0),
            add_radius: ShapeScale::Full.radius(),
            add_rest: TabStripButtonPaint {
                bg: Fill::Solid(TRANSPARENT),
                fg: r.on_surface_variant,
            },
            add_hover: TabStripButtonPaint {
                bg: Fill::Solid(color_with_alpha(r.on_surface, STATE_HOVER)),
                fg: r.on_surface,
            },
            add_pressed: TabStripButtonPaint {
                bg: Fill::Solid(color_with_alpha(r.on_surface, STATE_PRESSED)),
                fg: r.on_surface,
            },
            drop_bg: color_with_alpha(r.primary, 0.14),
            drop_border_width: px(2.0),
            drop_border_style: BorderStyle::Dashed,
            drop_border_color: r.primary,
            drop_radius: ShapeScale::Medium.radius(),
            preview_width: px(256.0),
            preview_padding: px(14.0),
            preview_gap: px(4.0),
            preview_radius: ShapeScale::Large.radius(),
            preview_bg: Fill::Solid(r.surface_container_high),
            preview_border_width: px(1.0),
            preview_border_color: r.outline_variant,
            preview_fg: r.on_surface,
            preview_muted_fg: r.on_surface_variant,
            preview_shadows: self.shadows(Elevation::Level3),
        }
    }

    fn table_style(&self, spec: TableSpec<'_>, focused: bool, disabled: bool) -> TableStyle {
        let r = &self.roles;
        let body = TypeRole::BodyMedium.style();
        let compact = spec.variant == Some("compact") || spec.size == ControlSize::Sm;
        let comfortable =
            spec.variant == Some("comfortable") || (spec.size == ControlSize::Lg && !compact);
        let plain = spec.variant == Some("plain");
        let (header_h, row_h, cell_px, cell_size) = if compact {
            (px(32.0), px(28.0), px(10.0), px(12.5))
        } else if comfortable {
            (px(48.0), px(48.0), px(16.0), px(14.5))
        } else {
            (px(40.0), px(38.0), px(14.0), body.size)
        };
        TableStyle {
            width: px(640.0),
            height: px(320.0),
            min_width: px(200.0),
            min_height: px(120.0),
            radius: if plain {
                px(0.0)
            } else {
                ShapeScale::Medium.radius()
            },
            bg: Fill::Solid(if plain {
                TRANSPARENT
            } else {
                r.surface_container_low
            }),
            border_width: if plain { px(0.0) } else { px(1.0) },
            border_style: if plain {
                BorderStyle::None
            } else {
                BorderStyle::Solid
            },
            border_color: if plain {
                TRANSPARENT
            } else {
                r.outline_variant
            },
            opacity: if disabled { 0.65 } else { 1.0 },
            focus_ring: self.focus_ring(focused && !disabled, false),
            header_height: header_h,
            header_bg: Fill::Solid(r.surface_container),
            header_border_color: r.outline_variant,
            resize_handle_width: px(6.0),
            resize_border_fg: r.outline_variant,
            resize_handle_fg: r.primary,
            row_height: row_h,
            row_border_color: r.outline_variant,
            striped_bg: color_with_alpha(r.on_surface, 0.03),
            cell_padding_x: cell_px,
            cell_font_size: cell_size,
            cell_font_weight: body.weight,
            empty_padding_x: px(16.0),
            empty_padding_y: px(28.0),
            empty_font_size: body.size,
            empty_fg: r.on_surface_variant,
            transition_duration: Duration::from_millis(140),
        }
    }

    fn table_header_cell_style(
        &self,
        spec: TableSpec<'_>,
        state: TableHeaderState,
    ) -> TableHeaderCellStyle {
        let r = &self.roles;
        let label = TypeRole::LabelLarge.style();
        let compact = spec.variant == Some("compact") || spec.size == ControlSize::Sm;
        let disabled_ink = color_with_alpha(r.on_surface, DISABLED_CONTENT);
        let (bg, fg) = if state.disabled {
            (TRANSPARENT, disabled_ink)
        } else if state.pressed {
            (color_with_alpha(r.on_surface, STATE_PRESSED), r.on_surface)
        } else if state.hovered {
            (color_with_alpha(r.on_surface, STATE_HOVER), r.on_surface)
        } else {
            (TRANSPARENT, r.on_surface_variant)
        };
        TableHeaderCellStyle {
            padding_x: if compact { px(10.0) } else { px(14.0) },
            gap: px(6.0),
            bg: Fill::Solid(bg),
            fg,
            font_size: if compact { px(12.0) } else { px(13.0) },
            font_weight: label.weight,
        }
    }

    fn table_row_style(&self, _spec: TableSpec<'_>, state: TableRowState) -> TableRowStyle {
        let r = &self.roles;
        let disabled_ink = color_with_alpha(r.on_surface, DISABLED_CONTENT);
        let (bg, fg, opacity) = if state.disabled {
            (TRANSPARENT, disabled_ink, 0.55)
        } else if state.selected {
            let bg = if state.hovered {
                color_mix(r.secondary_container, r.on_secondary_container, STATE_HOVER)
            } else {
                r.secondary_container
            };
            (bg, r.on_secondary_container, 1.0)
        } else if state.hovered {
            (
                color_with_alpha(r.on_surface, STATE_HOVER),
                r.on_surface,
                1.0,
            )
        } else if state.striped {
            (color_with_alpha(r.on_surface, 0.03), r.on_surface, 1.0)
        } else {
            (TRANSPARENT, r.on_surface, 1.0)
        };
        TableRowStyle {
            bg: Fill::Solid(bg),
            fg,
            opacity,
            focus_ring: if state.focused && !state.disabled {
                FocusRingStyle::solid(r.secondary, px(1.5), px(-2.0))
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
        let r = &self.roles;
        let active = matches!(state.checked, Checked::Checked | Checked::Mixed);
        let (bg, border_color, fg) = if state.disabled {
            if active {
                (
                    color_with_alpha(r.on_surface, DISABLED_CONTENT),
                    TRANSPARENT,
                    r.surface,
                )
            } else {
                (
                    TRANSPARENT,
                    color_with_alpha(r.on_surface, DISABLED_CONTENT),
                    r.surface,
                )
            }
        } else if active {
            (r.primary, r.primary, r.on_primary)
        } else if state.hovered {
            (TRANSPARENT, r.on_surface, r.on_primary)
        } else {
            (TRANSPARENT, r.on_surface_variant, r.on_primary)
        };
        TableCheckboxStyle {
            size: px(16.0),
            radius: px(2.0),
            border_width: px(1.5),
            border_color,
            bg: Fill::Solid(bg),
            fg,
            opacity: 1.0,
        }
    }

    fn tree_view_style(
        &self,
        spec: TreeViewSpec<'_>,
        focused: bool,
        disabled: bool,
    ) -> TreeViewStyle {
        let r = &self.roles;
        let body = TypeRole::BodyMedium.style();
        let compact = spec.variant == Some("compact") || spec.size == ControlSize::Sm;
        let comfortable =
            spec.variant == Some("comfortable") || (spec.size == ControlSize::Lg && !compact);
        let plain = spec.variant == Some("plain");
        let default_row_height = if compact {
            px(26.0)
        } else if comfortable {
            px(36.0)
        } else {
            px(30.0)
        };
        TreeViewStyle {
            width: px(260.0),
            min_width: px(160.0),
            height: px(280.0),
            padding: Edges::all(if plain { px(0.0) } else { px(6.0) }),
            radius: if plain {
                px(0.0)
            } else {
                ShapeScale::Medium.radius()
            },
            border_width: if plain { px(0.0) } else { px(1.0) },
            border_style: if plain {
                BorderStyle::None
            } else {
                BorderStyle::Solid
            },
            border_color: if plain {
                TRANSPARENT
            } else {
                r.outline_variant
            },
            bg: Fill::Solid(if plain {
                TRANSPARENT
            } else {
                r.surface_container_low
            }),
            opacity: if disabled { 0.65 } else { 1.0 },
            focus_ring: self.focus_ring(focused && !disabled, false),
            guide_width: px(1.0),
            guide_bg: r.outline_variant,
            drop_height: px(2.0),
            drop_bg: r.primary,
            drop_border_color: r.primary,
            empty_padding_x: px(12.0),
            empty_padding_y: px(20.0),
            empty_font_size: body.size,
            empty_fg: r.on_surface_variant,
            default_row_height,
        }
    }

    fn tree_row_style(&self, spec: TreeViewSpec<'_>, state: TreeRowState) -> TreeRowStyle {
        let r = &self.roles;
        let body = TypeRole::BodyMedium.style();
        let badge = TypeRole::LabelSmall.style();
        let disabled_ink = color_with_alpha(r.on_surface, DISABLED_CONTENT);
        let compact = spec.variant == Some("compact") || spec.size == ControlSize::Sm;
        let comfortable =
            spec.variant == Some("comfortable") || (spec.size == ControlSize::Lg && !compact);
        // Preserve 8px padding_left and 6px gap on default Md for exact chevron/checkbox alignment.
        let (min_h, pad_x, gap, font_size) = if compact {
            (px(26.0), px(6.0), px(5.0), px(12.5))
        } else if comfortable {
            (px(36.0), px(10.0), px(8.0), px(14.5))
        } else {
            (px(30.0), px(8.0), px(6.0), body.size)
        };
        let (bg, label_fg, chevron_fg, icon_fg, badge_fg, font_weight, opacity) = if state.disabled
        {
            (
                TRANSPARENT,
                disabled_ink,
                disabled_ink,
                disabled_ink,
                disabled_ink,
                body.weight,
                0.6,
            )
        } else if state.selected {
            let bg = if state.highlighted {
                color_mix(r.secondary_container, r.on_secondary_container, STATE_HOVER)
            } else {
                r.secondary_container
            };
            (
                bg,
                r.on_secondary_container,
                r.on_secondary_container,
                r.on_secondary_container,
                r.on_secondary_container,
                600,
                1.0,
            )
        } else if state.highlighted {
            (
                color_with_alpha(r.on_surface, STATE_HOVER),
                r.on_surface,
                r.on_surface,
                r.on_surface_variant,
                r.on_surface_variant,
                body.weight,
                1.0,
            )
        } else {
            (
                TRANSPARENT,
                r.on_surface,
                r.on_surface_variant,
                r.on_surface_variant,
                r.on_surface_variant,
                body.weight,
                1.0,
            )
        };
        TreeRowStyle {
            min_height: min_h,
            padding_left: pad_x,
            padding_right: pad_x,
            gap,
            radius: ShapeScale::Small.radius(),
            bg: Fill::Solid(bg),
            opacity,
            cursor: if state.disabled {
                Cursor::NotAllowed
            } else {
                Cursor::Pointer
            },
            focus_ring_color: r.secondary,
            chevron_size: px(14.0),
            chevron_fg,
            icon_size: px(15.0),
            icon_fg,
            label_fg,
            label_font_size: font_size,
            label_font_weight: font_weight,
            badge_fg,
            badge_font_size: badge.size,
            badge_font_weight: badge.weight,
        }
    }

    fn tree_checkbox_style(
        &self,
        _spec: TreeViewSpec<'_>,
        state: TreeCheckboxState,
    ) -> TreeCheckboxStyle {
        let r = &self.roles;
        let active = matches!(state.checked, Checked::Checked | Checked::Mixed);
        let (bg, border_color, fg) = if state.disabled {
            if active {
                (
                    color_with_alpha(r.on_surface, DISABLED_CONTENT),
                    TRANSPARENT,
                    r.surface,
                )
            } else {
                (
                    TRANSPARENT,
                    color_with_alpha(r.on_surface, DISABLED_CONTENT),
                    r.surface,
                )
            }
        } else if active {
            (r.primary, r.primary, r.on_primary)
        } else if state.hovered {
            (TRANSPARENT, r.on_surface, r.on_primary)
        } else {
            (TRANSPARENT, r.on_surface_variant, r.on_primary)
        };
        TreeCheckboxStyle {
            size: px(15.0),
            radius: px(2.0),
            border_width: px(1.5),
            border_style: BorderStyle::Solid,
            border_color,
            bg: Fill::Solid(bg),
            fg,
            opacity: 1.0,
        }
    }

    fn chart_style(&self, spec: ChartSpec<'_>) -> ChartStyle {
        let r = &self.roles;
        let mut style = ChartStyle::from_palette(self.palette(), self.mode(), spec);
        if spec.variant != Some("plain") {
            style.bg = Fill::Solid(if spec.variant == Some("card") {
                r.surface_container_low
            } else {
                r.surface_container_lowest
            });
            style.border_color = r.outline_variant;
            style.radius = ShapeScale::Large.radius();
        }
        style.series_colors = [
            r.primary,
            r.tertiary,
            r.success,
            r.warning,
            r.info,
            r.secondary,
            r.error,
            color_mix(r.primary, r.tertiary, 0.5),
        ];
        style.focus_ring = self.focus_ring(true, false);
        style.tooltip_bg = Fill::Solid(r.surface_container_high);
        style.tooltip_border = r.outline_variant;
        style.tooltip_shadows = self.shadows(Elevation::Level2);
        style.grid_color = color_with_alpha(r.outline_variant, 0.65);
        style.axis_color = r.outline_variant;
        style
    }
}
