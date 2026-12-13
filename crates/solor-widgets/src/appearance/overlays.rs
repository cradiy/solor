//! Typed visual appearance specs, states, and styles for overlay, menu, dialog, sheet, and toast
//! widgets (`Tooltip`, `Popover`, `DropdownMenu`/`ContextMenu`, `Select`, `Dialog`/`AlertDialog`,
//! `Drawer`, `BottomSheet`, `Toast`/`ToastHost`).
use std::rc::Rc;

use solor::{
    Edges, Fill, Length, Pixels, Rgba, percent, px,
    style::{BorderStyle, BoxShadow, Cursor},
};

use super::{FocusRingStyle, SurfaceBackdrop, ThemeMode, ThemePalette, color_with_alpha};
use crate::{ControlSize, DrawerSide, FeedbackSpec, ToastKind};

const TRANSPARENT: Rgba = Rgba::new(0, 0, 0, 0);

// ============================================================================
// Tooltip
// ============================================================================

/// Immutable configuration passed to [`super::WidgetTheme::tooltip_style`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TooltipSpec<'a> {
    /// Optional named variant (e.g. `"rich"`, `"subtle"`).
    pub variant: Option<&'a str>,
}

/// Resolved visual style for a [`crate::Tooltip`] bubble.
#[derive(Clone, Debug, PartialEq)]
pub struct TooltipStyle {
    /// Bubble padding.
    pub padding: Edges<Pixels>,
    /// Gap between label and shortcut hint.
    pub gap: Pixels,
    /// Corner radius.
    pub radius: Pixels,
    /// Bubble background fill.
    pub bg: Fill,
    /// Border thickness.
    pub border_width: Pixels,
    /// Border stroke style.
    pub border_style: BorderStyle,
    /// Border color.
    pub border_color: Rgba,
    /// Elevation shadows.
    pub shadows: Rc<[BoxShadow]>,
    /// Primary tooltip text color.
    pub text_color: Rgba,
    /// Primary tooltip font size.
    pub font_size: Pixels,
    /// Primary tooltip font weight.
    pub font_weight: u16,
    /// Optional shortcut hint text color.
    pub shortcut_color: Rgba,
    /// Optional shortcut hint font size.
    pub shortcut_font_size: Pixels,
    /// Optional shortcut hint font weight.
    pub shortcut_font_weight: u16,
    /// Bubble opacity.
    pub opacity: f32,
    /// Optional backdrop effect (e.g. liquid glass) painted behind tooltip content.
    pub backdrop: Option<SurfaceBackdrop>,
}

impl TooltipStyle {
    /// Derives default [`TooltipStyle`] from `palette`.
    pub fn from_palette(palette: ThemePalette, mode: ThemeMode, _spec: TooltipSpec<'_>) -> Self {
        let (bg, fg, border) = match mode {
            ThemeMode::Light => (
                Rgba::new(32, 33, 38, 245),
                Rgba::new(255, 255, 255, 255),
                Rgba::new(32, 33, 38, 255),
            ),
            ThemeMode::Dark => (
                palette.surface_raised,
                palette.foreground,
                palette.border_strong,
            ),
        };
        Self {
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
            shadows: Rc::from([]),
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

    /// Minimal unstyled fallback used when no [`super::WidgetTheme`] is provided.
    pub fn unstyled(spec: TooltipSpec<'_>) -> Self {
        Self::from_palette(ThemePalette::default(), ThemeMode::Light, spec)
    }
}

// ============================================================================
// Popover
// ============================================================================

/// Immutable configuration passed to [`super::WidgetTheme::popover_style`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PopoverSpec<'a> {
    /// Optional named variant.
    pub variant: Option<&'a str>,
    /// Preset size scale.
    pub size: ControlSize,
}

/// Resolved visual style for a [`crate::Popover`] floating card.
#[derive(Clone, Debug, PartialEq)]
pub struct PopoverStyle {
    /// Minimum popup width.
    pub min_width: Length,
    /// Card padding.
    pub padding: Edges<Pixels>,
    /// Vertical gap between header and body.
    pub gap: Pixels,
    /// Card corner radius.
    pub radius: Pixels,
    /// Card background fill.
    pub bg: Fill,
    /// Optional GPU/CPU optical backdrop effect painted behind popover content.
    pub backdrop: Option<SurfaceBackdrop>,
    /// Whether popup open/close uses spring morph motion instead of linear entrance fade/slide.
    pub spring_motion: bool,
    /// Border thickness.
    pub border_width: Pixels,
    /// Border stroke style.
    pub border_style: BorderStyle,
    /// Border color.
    pub border_color: Rgba,
    /// Elevation shadows.
    pub shadows: Rc<[BoxShadow]>,
    /// Focus-visible outline ring on the popup surface.
    pub focus_ring: FocusRingStyle,
    /// Vertical gap between title and description.
    pub header_gap: Pixels,
    /// Title text color.
    pub title_color: Rgba,
    /// Title font size.
    pub title_size: Pixels,
    /// Title font weight.
    pub title_weight: u16,
    /// Description text color.
    pub description_color: Rgba,
    /// Description font size.
    pub description_size: Pixels,
    /// Description font weight.
    pub description_weight: u16,
    /// Vertical gap between body children.
    pub body_gap: Pixels,
    /// Default body foreground color.
    pub body_color: Rgba,
    /// Close button square extent.
    pub close_size: Pixels,
    /// Close button corner radius.
    pub close_radius: Pixels,
    /// Resting close button background.
    pub close_bg: Rgba,
    /// Hovered close button background.
    pub close_hover_bg: Rgba,
    /// Pressed close button background.
    pub close_press_bg: Rgba,
    /// Resting close button icon color.
    pub close_fg: Rgba,
    /// Hovered close button icon color.
    pub close_hover_fg: Rgba,
    /// Focus-visible ring on the close button.
    pub close_focus_ring: FocusRingStyle,
}

impl PopoverStyle {
    /// Derives default [`PopoverStyle`] from `palette`.
    pub fn from_palette(palette: ThemePalette, _mode: ThemeMode, spec: PopoverSpec<'_>) -> Self {
        let (min_w, pad) = match spec.size {
            ControlSize::Sm => (px(200.0), px(12.0)),
            ControlSize::Md => (px(240.0), px(14.0)),
            ControlSize::Lg => (px(300.0), px(18.0)),
        };
        Self {
            min_width: min_w.into(),
            padding: Edges::all(pad),
            gap: px(10.0),
            radius: px(10.0),
            bg: Fill::Solid(palette.surface_raised),
            backdrop: None,
            spring_motion: false,
            border_width: px(1.0),
            border_style: BorderStyle::Solid,
            border_color: palette.border,
            shadows: Rc::from([]),
            focus_ring: FocusRingStyle::solid(palette.focus_ring, px(2.0), px(1.0)),
            header_gap: px(2.0),
            title_color: palette.foreground,
            title_size: px(14.5),
            title_weight: 600,
            description_color: palette.foreground_secondary,
            description_size: px(12.5),
            description_weight: 400,
            body_gap: px(8.0),
            body_color: palette.foreground,
            close_size: px(24.0),
            close_radius: px(6.0),
            close_bg: TRANSPARENT,
            close_hover_bg: color_with_alpha(palette.foreground, 0.06),
            close_press_bg: color_with_alpha(palette.foreground, 0.12),
            close_fg: palette.foreground_secondary,
            close_hover_fg: palette.foreground,
            close_focus_ring: FocusRingStyle::solid(palette.focus_ring, px(2.0), px(1.0)),
        }
    }

    /// Minimal unstyled fallback used when no [`super::WidgetTheme`] is provided.
    pub fn unstyled(spec: PopoverSpec<'_>) -> Self {
        Self::from_palette(ThemePalette::default(), ThemeMode::Light, spec)
    }
}

// ============================================================================
// Menu (DropdownMenu / ContextMenu)
// ============================================================================

/// Immutable configuration passed to [`super::WidgetTheme::menu_style`] and
/// [`super::WidgetTheme::menu_item_style`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MenuSpec<'a> {
    /// Optional named variant (e.g. `"vibrant"`).
    pub variant: Option<&'a str>,
    /// Preset control size.
    pub size: ControlSize,
}

/// Live interaction state for a single item inside [`crate::DropdownMenu`] or
/// [`crate::ContextMenu`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MenuItemState {
    /// Item represents a checked or selected choice.
    pub selected: bool,
    /// Item is currently keyboard-highlighted or hovered as the active row.
    pub highlighted: bool,
    /// Pointer is hovering this item.
    pub hovered: bool,
    /// Item is being pressed.
    pub pressed: bool,
    /// Item has keyboard focus-visible state.
    pub focused: bool,
    /// Item is non-interactive.
    pub disabled: bool,
    /// Item is marked destructive / dangerous.
    pub destructive: bool,
}

/// Entrance geometry animation mode used when a menu opens with spring motion.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MenuOpeningMode {
    /// Expands vertically from the anchor edge while keeping width near full panel width.
    #[default]
    Stretch,
    /// Grows from a small corner/anchor origin (typical of compact floating context/pill menus).
    Grow,
}

/// Resolved panel style for [`crate::DropdownMenu`] and [`crate::ContextMenu`].
#[derive(Clone, Debug, PartialEq)]
pub struct MenuStyle {
    /// Minimum menu panel width.
    pub min_width: Length,
    /// Inner panel padding.
    pub padding: Edges<Pixels>,
    /// Vertical gap between menu rows.
    pub gap: Pixels,
    /// Panel corner radius.
    pub radius: Pixels,
    /// Panel background fill.
    pub bg: Fill,
    /// Optional GPU/CPU optical backdrop effect painted behind menu items.
    pub backdrop: Option<SurfaceBackdrop>,
    /// Opening animation mode used when [`Self::spring_motion`] is enabled.
    pub opening_mode: MenuOpeningMode,
    /// Whether panel open/close uses spring morph motion instead of linear entrance fade/slide.
    pub spring_motion: bool,
    /// Panel border thickness.
    pub border_width: Pixels,
    /// Panel border stroke style.
    pub border_style: BorderStyle,
    /// Panel border color.
    pub border_color: Rgba,
    /// Elevation shadows.
    pub shadows: Rc<[BoxShadow]>,
    /// Focus-visible outline ring on the menu panel.
    pub focus_ring: FocusRingStyle,
    /// Separator line thickness.
    pub separator_height: Pixels,
    /// Vertical padding around a separator line.
    pub separator_py: Pixels,
    /// Horizontal padding around a separator line.
    pub separator_px: Pixels,
    /// Separator line color.
    pub separator_color: Rgba,
    /// Section header horizontal padding.
    pub section_px: Pixels,
    /// Section header top padding.
    pub section_pt: Pixels,
    /// Section header bottom padding.
    pub section_pb: Pixels,
    /// Section header font size.
    pub section_font_size: Pixels,
    /// Section header font weight.
    pub section_font_weight: u16,
    /// Section header text color.
    pub section_fg: Rgba,
    /// Nominal row min-height used for scroll-reveal calculations.
    pub item_min_height: Pixels,
}

impl MenuStyle {
    /// Derives default [`MenuStyle`] from `palette`.
    pub fn from_palette(palette: ThemePalette, _mode: ThemeMode, spec: MenuSpec<'_>) -> Self {
        let (min_w, item_h) = match spec.size {
            ControlSize::Sm => (px(164.0), px(28.0)),
            ControlSize::Md => (px(184.0), px(32.0)),
            ControlSize::Lg => (px(212.0), px(38.0)),
        };
        Self {
            min_width: min_w.into(),
            padding: Edges::all(px(4.0)),
            gap: px(2.0),
            radius: px(8.0),
            bg: Fill::Solid(palette.surface_raised),
            backdrop: None,
            opening_mode: if spec.variant == Some("menu") {
                MenuOpeningMode::Grow
            } else {
                MenuOpeningMode::Stretch
            },
            spring_motion: false,
            border_width: px(1.0),
            border_style: BorderStyle::Solid,
            border_color: palette.border,
            shadows: Rc::from([]),
            focus_ring: FocusRingStyle::solid(palette.focus_ring, px(2.0), px(1.0)),
            separator_height: px(1.0),
            separator_py: px(4.0),
            separator_px: px(6.0),
            separator_color: palette.divider,
            section_px: px(10.0),
            section_pt: px(6.0),
            section_pb: px(3.0),
            section_font_size: px(11.0),
            section_font_weight: 600,
            section_fg: palette.foreground_muted,
            item_min_height: item_h,
        }
    }

    /// Minimal unstyled fallback used when no [`super::WidgetTheme`] is provided.
    pub fn unstyled(spec: MenuSpec<'_>) -> Self {
        Self::from_palette(ThemePalette::default(), ThemeMode::Light, spec)
    }
}

/// Resolved item style for a row inside [`crate::DropdownMenu`] or [`crate::ContextMenu`].
#[derive(Clone, Debug, PartialEq)]
pub struct MenuItemStyle {
    /// Row minimum height.
    pub min_height: Pixels,
    /// Row horizontal padding.
    pub padding_x: Pixels,
    /// Row vertical padding.
    pub padding_y: Pixels,
    /// Gap between indicator, icon, label, and shortcut/chevron.
    pub gap: Pixels,
    /// Row corner radius.
    pub radius: Pixels,
    /// Row background fill.
    pub bg: Fill,
    /// Label foreground color.
    pub fg: Rgba,
    /// Label font size.
    pub font_size: Pixels,
    /// Label font weight.
    pub font_weight: u16,
    /// Shortcut hint foreground color.
    pub shortcut_fg: Rgba,
    /// Shortcut hint font size.
    pub shortcut_font_size: Pixels,
    /// Leading icon extent.
    pub icon_size: Pixels,
    /// Leading icon tint.
    pub icon_fg: Rgba,
    /// Checkbox/radio indicator icon extent.
    pub indicator_size: Pixels,
    /// Checkbox/radio indicator icon tint.
    pub indicator_fg: Rgba,
    /// Submenu chevron icon extent.
    pub chevron_size: Pixels,
    /// Submenu chevron icon tint.
    pub chevron_fg: Rgba,
    /// Row opacity.
    pub opacity: f32,
    /// Pointer cursor.
    pub cursor: Cursor,
    /// Optional state-layer / ink-ripple specification.
    pub feedback: FeedbackSpec,
}

impl MenuItemStyle {
    /// Derives default [`MenuItemStyle`] from `palette`.
    pub fn from_palette(
        palette: ThemePalette,
        _mode: ThemeMode,
        spec: MenuSpec<'_>,
        state: MenuItemState,
    ) -> Self {
        let (min_h, pad_x, font_size) = match spec.size {
            ControlSize::Sm => (px(28.0), px(8.0), px(12.5)),
            ControlSize::Md => (px(32.0), px(10.0), px(13.5)),
            ControlSize::Lg => (px(38.0), px(12.0), px(14.5)),
        };
        let active = state.highlighted || state.hovered || state.focused;
        let (bg, fg, icon_fg, shortcut_fg) = if state.disabled {
            (
                TRANSPARENT,
                palette.foreground_disabled,
                palette.foreground_disabled,
                palette.foreground_disabled,
            )
        } else if state.destructive {
            let bg = if state.pressed {
                color_with_alpha(palette.error, 0.14)
            } else if active {
                color_with_alpha(palette.error, 0.08)
            } else {
                TRANSPARENT
            };
            (bg, palette.error, palette.error, palette.foreground_muted)
        } else if state.selected && !active {
            (
                palette.selection,
                palette.on_selection,
                palette.on_selection,
                color_with_alpha(palette.on_selection, 0.78),
            )
        } else if state.pressed {
            (
                color_with_alpha(palette.foreground, 0.10),
                palette.foreground,
                palette.foreground_secondary,
                palette.foreground_muted,
            )
        } else if active {
            (
                color_with_alpha(palette.foreground, 0.06),
                palette.foreground,
                palette.foreground_secondary,
                palette.foreground_muted,
            )
        } else {
            (
                TRANSPARENT,
                palette.foreground,
                palette.foreground_secondary,
                palette.foreground_muted,
            )
        };
        Self {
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
                palette.foreground_disabled
            } else if state.destructive {
                palette.error
            } else {
                palette.primary
            },
            chevron_size: px(13.0),
            chevron_fg: if state.disabled {
                palette.foreground_disabled
            } else {
                palette.foreground_muted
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

    /// Minimal unstyled fallback used when no [`super::WidgetTheme`] is provided.
    pub fn unstyled(spec: MenuSpec<'_>, state: MenuItemState) -> Self {
        Self::from_palette(ThemePalette::default(), ThemeMode::Light, spec, state)
    }
}

// ============================================================================
// Select
// ============================================================================

/// Immutable configuration passed to [`super::WidgetTheme::select_trigger_style`],
/// [`super::WidgetTheme::select_popup_style`], and [`super::WidgetTheme::select_option_style`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SelectSpec<'a> {
    /// Optional named variant (`"filled"`, `"outline"`, etc.).
    pub variant: Option<&'a str>,
    /// Preset control size.
    pub size: ControlSize,
    /// Whether the trigger fills `100%` of its parent width.
    pub full_width: bool,
}

/// Live interaction state for a [`crate::Select`] trigger button.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SelectTriggerState {
    /// Popup dropdown is currently open.
    pub open: bool,
    /// Pointer is hovering the trigger.
    pub hovered: bool,
    /// Trigger is being pressed.
    pub pressed: bool,
    /// Trigger has keyboard focus-visible state.
    pub focused: bool,
    /// Select control is disabled.
    pub disabled: bool,
    /// Select control is marked invalid.
    pub invalid: bool,
}

/// Live interaction state for an option row inside [`crate::Select`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SelectOptionState {
    /// Option matches the active selection.
    pub selected: bool,
    /// Option is currently keyboard-highlighted.
    pub highlighted: bool,
    /// Pointer is hovering this option.
    pub hovered: bool,
    /// Option is being pressed.
    pub pressed: bool,
    /// Option is disabled.
    pub disabled: bool,
}

/// Resolved trigger style for [`crate::Select`].
#[derive(Clone, Debug, PartialEq)]
pub struct SelectTriggerStyle {
    /// Trigger width.
    pub width: Length,
    /// Trigger minimum width.
    pub min_width: Length,
    /// Trigger height.
    pub height: Pixels,
    /// Horizontal inner padding.
    pub padding_x: Pixels,
    /// Gap between icon, value/placeholder, and chevron.
    pub gap: Pixels,
    /// Trigger corner radius.
    pub radius: Pixels,
    /// Trigger background fill.
    pub bg: Fill,
    /// Border thickness.
    pub border_width: Pixels,
    /// Border stroke style.
    pub border_style: BorderStyle,
    /// Border color.
    pub border_color: Rgba,
    /// Elevation shadows.
    pub shadows: Rc<[BoxShadow]>,
    /// Trigger opacity.
    pub opacity: f32,
    /// Selected value text color.
    pub value_fg: Rgba,
    /// Placeholder text color.
    pub placeholder_fg: Rgba,
    /// Value/placeholder font size.
    pub font_size: Pixels,
    /// Value/placeholder font weight.
    pub font_weight: u16,
    /// Leading option icon extent.
    pub icon_size: Pixels,
    /// Leading option icon tint.
    pub icon_fg: Rgba,
    /// Trailing chevron icon extent.
    pub chevron_size: Pixels,
    /// Trailing chevron icon tint.
    pub chevron_fg: Rgba,
    /// Focus-visible outline ring.
    pub focus_ring: FocusRingStyle,
    /// Pointer cursor.
    pub cursor: Cursor,
    /// Optional backdrop effect (e.g. liquid glass) painted behind trigger content.
    pub backdrop: Option<SurfaceBackdrop>,
}

impl SelectTriggerStyle {
    /// Derives default [`SelectTriggerStyle`] from `palette`.
    pub fn from_palette(
        palette: ThemePalette,
        _mode: ThemeMode,
        spec: SelectSpec<'_>,
        state: SelectTriggerState,
    ) -> Self {
        let (height, pad_x, font_size) = match spec.size {
            ControlSize::Sm => (px(28.0), px(10.0), px(12.5)),
            ControlSize::Md => (px(34.0), px(12.0), px(14.0)),
            ControlSize::Lg => (px(42.0), px(14.0), px(15.0)),
        };
        let border_color = if state.disabled {
            palette.border
        } else if state.invalid {
            palette.error
        } else if state.open || state.focused {
            palette.primary
        } else if state.hovered {
            palette.border_strong
        } else {
            palette.border
        };
        let bg = if state.disabled || spec.variant == Some("filled") {
            palette.surface_sunken
        } else {
            palette.surface
        };
        let active_ring = (state.focused || state.open) && !state.disabled;
        Self {
            width: if spec.full_width {
                percent(100.0)
            } else {
                px(240.0).into()
            },
            min_width: px(120.0).into(),
            height,
            padding_x: pad_x,
            gap: px(8.0),
            radius: px(8.0),
            bg: Fill::Solid(bg),
            border_width: px(1.0),
            border_style: BorderStyle::Solid,
            border_color,
            shadows: Rc::from([]),
            opacity: if state.disabled { 0.60 } else { 1.0 },
            value_fg: if state.disabled {
                palette.foreground_disabled
            } else {
                palette.foreground
            },
            placeholder_fg: if state.disabled {
                palette.foreground_disabled
            } else {
                palette.foreground_muted
            },
            font_size,
            font_weight: 400,
            icon_size: px(15.0),
            icon_fg: if state.disabled {
                palette.foreground_disabled
            } else {
                palette.foreground_secondary
            },
            chevron_size: px(14.0),
            chevron_fg: if state.disabled {
                palette.foreground_disabled
            } else {
                palette.foreground_muted
            },
            focus_ring: if active_ring {
                FocusRingStyle::solid(
                    if state.invalid {
                        palette.error
                    } else {
                        palette.focus_ring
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

    /// Minimal unstyled fallback used when no [`super::WidgetTheme`] is provided.
    pub fn unstyled(spec: SelectSpec<'_>, state: SelectTriggerState) -> Self {
        Self::from_palette(ThemePalette::default(), ThemeMode::Light, spec, state)
    }
}

/// Resolved popup container style for [`crate::Select`].
#[derive(Clone, Debug, PartialEq)]
pub struct SelectPopupStyle {
    /// Minimum popup width.
    pub min_width: Length,
    /// Popup inner padding.
    pub padding: Edges<Pixels>,
    /// Vertical gap between option rows.
    pub gap: Pixels,
    /// Popup corner radius.
    pub radius: Pixels,
    /// Popup background fill.
    pub bg: Fill,
    /// Popup border thickness.
    pub border_width: Pixels,
    /// Popup border stroke style.
    pub border_style: BorderStyle,
    /// Popup border color.
    pub border_color: Rgba,
    /// Elevation shadows.
    pub shadows: Rc<[BoxShadow]>,
    /// Empty-state horizontal padding.
    pub empty_px: Pixels,
    /// Empty-state vertical padding.
    pub empty_py: Pixels,
    /// Empty-state text color.
    pub empty_fg: Rgba,
    /// Empty-state font size.
    pub empty_font_size: Pixels,
    /// Estimated row height without description for keyboard scroll-reveal.
    pub row_stride_plain: f32,
    /// Estimated row height with description for keyboard scroll-reveal.
    pub row_stride_desc: f32,
    /// Optional backdrop effect (e.g. liquid glass) painted behind popup options.
    pub backdrop: Option<SurfaceBackdrop>,
    /// Whether popup open/close uses spring stretch motion instead of linear entrance fade/slide.
    pub spring_motion: bool,
}

impl SelectPopupStyle {
    /// Derives default [`SelectPopupStyle`] from `palette`.
    pub fn from_palette(palette: ThemePalette, _mode: ThemeMode, _spec: SelectSpec<'_>) -> Self {
        Self {
            min_width: px(140.0).into(),
            padding: Edges::all(px(4.0)),
            gap: px(2.0),
            radius: px(8.0),
            bg: Fill::Solid(palette.surface_raised),
            border_width: px(1.0),
            border_style: BorderStyle::Solid,
            border_color: palette.border,
            shadows: Rc::from([]),
            empty_px: px(10.0),
            empty_py: px(12.0),
            empty_fg: palette.foreground_muted,
            empty_font_size: px(13.0),
            row_stride_plain: 34.0,
            row_stride_desc: 48.0,
            backdrop: None,
            spring_motion: false,
        }
    }

    /// Minimal unstyled fallback used when no [`super::WidgetTheme`] is provided.
    pub fn unstyled(spec: SelectSpec<'_>) -> Self {
        Self::from_palette(ThemePalette::default(), ThemeMode::Light, spec)
    }
}

/// Resolved option row style for [`crate::Select`].
#[derive(Clone, Debug, PartialEq)]
pub struct SelectOptionStyle {
    /// Row minimum height.
    pub min_height: Pixels,
    /// Row horizontal padding.
    pub padding_x: Pixels,
    /// Row vertical padding.
    pub padding_y: Pixels,
    /// Gap between check, icon, and text column.
    pub gap: Pixels,
    /// Row corner radius.
    pub radius: Pixels,
    /// Row background fill.
    pub bg: Fill,
    /// Row opacity.
    pub opacity: f32,
    /// Option label color.
    pub fg: Rgba,
    /// Option label font size.
    pub font_size: Pixels,
    /// Option label font weight.
    pub font_weight: u16,
    /// Secondary option description text color.
    pub description_fg: Rgba,
    /// Secondary option description font size.
    pub description_font_size: Pixels,
    /// Selected check icon extent.
    pub check_size: Pixels,
    /// Selected check icon tint.
    pub check_fg: Rgba,
    /// Leading option icon extent.
    pub icon_size: Pixels,
    /// Leading option icon tint.
    pub icon_fg: Rgba,
    /// Pointer cursor.
    pub cursor: Cursor,
    /// Optional state-layer / ink-ripple specification.
    pub feedback: FeedbackSpec,
}

impl SelectOptionStyle {
    /// Derives default [`SelectOptionStyle`] from `palette`.
    pub fn from_palette(
        palette: ThemePalette,
        _mode: ThemeMode,
        spec: SelectSpec<'_>,
        state: SelectOptionState,
    ) -> Self {
        let (min_h, pad_x, font_size) = match spec.size {
            ControlSize::Sm => (px(30.0), px(8.0), px(12.5)),
            ControlSize::Md => (px(34.0), px(10.0), px(13.5)),
            ControlSize::Lg => (px(40.0), px(12.0), px(14.5)),
        };
        let active = state.highlighted || state.hovered;
        let (bg, fg, desc_fg, check_fg) = if state.disabled {
            (
                TRANSPARENT,
                palette.foreground_disabled,
                palette.foreground_disabled,
                palette.foreground_disabled,
            )
        } else if state.selected {
            (
                palette.selection,
                palette.on_selection,
                color_with_alpha(palette.on_selection, 0.80),
                palette.on_selection,
            )
        } else if state.pressed {
            (
                color_with_alpha(palette.foreground, 0.10),
                palette.foreground,
                palette.foreground_muted,
                palette.primary,
            )
        } else if active {
            (
                color_with_alpha(palette.foreground, 0.06),
                palette.foreground,
                palette.foreground_muted,
                palette.primary,
            )
        } else {
            (
                TRANSPARENT,
                palette.foreground,
                palette.foreground_muted,
                palette.primary,
            )
        };
        Self {
            min_height: min_h,
            padding_x: pad_x,
            padding_y: px(6.0),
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
            icon_fg: if state.disabled {
                palette.foreground_disabled
            } else if state.selected {
                palette.on_selection
            } else {
                palette.foreground_secondary
            },
            cursor: if state.disabled {
                Cursor::NotAllowed
            } else {
                Cursor::Pointer
            },
            feedback: FeedbackSpec::default(),
        }
    }

    /// Minimal unstyled fallback used when no [`super::WidgetTheme`] is provided.
    pub fn unstyled(spec: SelectSpec<'_>, state: SelectOptionState) -> Self {
        Self::from_palette(ThemePalette::default(), ThemeMode::Light, spec, state)
    }
}

// ============================================================================
// Dialog & AlertDialog
// ============================================================================

/// Immutable configuration passed to [`super::WidgetTheme::dialog_style`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DialogSpec<'a> {
    /// Optional named variant (e.g. `"alert"`, `"destructive"`).
    pub variant: Option<&'a str>,
    /// Preset width scale.
    pub size: ControlSize,
}

/// Resolved visual style for [`crate::Dialog`] and [`crate::AlertDialog`].
#[derive(Clone, Debug, PartialEq)]
pub struct DialogStyle {
    /// Full-viewport modal backdrop scrim fill.
    pub backdrop_bg: Fill,
    /// Preferred dialog surface width.
    pub surface_width: Length,
    /// Minimum dialog surface width.
    pub surface_min_width: Length,
    /// Dialog surface padding.
    pub surface_padding: Edges<Pixels>,
    /// Vertical gap between header, body, and footer.
    pub surface_gap: Pixels,
    /// Dialog surface corner radius.
    pub surface_radius: Pixels,
    /// Dialog surface background fill.
    pub surface_bg: Fill,
    /// Optional GPU/CPU optical backdrop effect painted behind dialog surface content.
    pub surface_backdrop: Option<SurfaceBackdrop>,
    /// Whether dialog open/close uses spring scale motion instead of linear entrance fade/slide.
    pub spring_motion: bool,
    /// Dialog surface border thickness.
    pub surface_border_width: Pixels,
    /// Dialog surface border stroke style.
    pub surface_border_style: BorderStyle,
    /// Dialog surface border color.
    pub surface_border_color: Rgba,
    /// Dialog surface elevation shadows.
    pub surface_shadows: Rc<[BoxShadow]>,
    /// Focus-visible outline ring on the dialog surface.
    pub focus_ring: FocusRingStyle,
    /// Gap between title and description.
    pub header_gap: Pixels,
    /// Title text color.
    pub title_color: Rgba,
    /// Title font size.
    pub title_size: Pixels,
    /// Title font weight.
    pub title_weight: u16,
    /// Description text color.
    pub description_color: Rgba,
    /// Description font size.
    pub description_size: Pixels,
    /// Description font weight.
    pub description_weight: u16,
    /// Inner body scroll viewport padding (reserves room for focus rings).
    pub body_padding: Edges<Pixels>,
    /// Gap between body children.
    pub body_gap: Pixels,
    /// Default body foreground color.
    pub body_color: Rgba,
    /// Gap between footer action buttons.
    pub footer_gap: Pixels,
    /// Close button square extent.
    pub close_size: Pixels,
    /// Close button corner radius.
    pub close_radius: Pixels,
    /// Resting close button background.
    pub close_bg: Rgba,
    /// Hovered close button background.
    pub close_hover_bg: Rgba,
    /// Pressed close button background.
    pub close_press_bg: Rgba,
    /// Resting close button icon color.
    pub close_fg: Rgba,
    /// Hovered close button icon color.
    pub close_hover_fg: Rgba,
    /// Focus-visible ring on the close button.
    pub close_focus_ring: FocusRingStyle,
}

impl DialogStyle {
    /// Derives default [`DialogStyle`] from `palette`.
    pub fn from_palette(palette: ThemePalette, _mode: ThemeMode, spec: DialogSpec<'_>) -> Self {
        let width = match spec.size {
            ControlSize::Sm => px(360.0),
            ControlSize::Md => px(460.0),
            ControlSize::Lg => px(600.0),
        };
        Self {
            backdrop_bg: Fill::Solid(palette.scrim),
            surface_width: width.into(),
            surface_min_width: px(280.0).into(),
            surface_padding: Edges::all(px(20.0)),
            surface_gap: px(16.0),
            surface_radius: px(12.0),
            surface_bg: Fill::Solid(palette.surface_raised),
            surface_backdrop: None,
            spring_motion: false,
            surface_border_width: px(1.0),
            surface_border_style: BorderStyle::Solid,
            surface_border_color: palette.border,
            surface_shadows: Rc::from([]),
            focus_ring: FocusRingStyle::solid(palette.focus_ring, px(2.0), px(1.0)),
            header_gap: px(4.0),
            title_color: palette.foreground,
            title_size: px(17.0),
            title_weight: 600,
            description_color: palette.foreground_secondary,
            description_size: px(13.5),
            description_weight: 400,
            body_padding: Edges {
                top: px(6.0),
                right: px(0.0),
                bottom: px(6.0),
                left: px(0.0),
            },
            body_gap: px(12.0),
            body_color: palette.foreground,
            footer_gap: px(8.0),
            close_size: px(28.0),
            close_radius: px(6.0),
            close_bg: TRANSPARENT,
            close_hover_bg: color_with_alpha(palette.foreground, 0.06),
            close_press_bg: color_with_alpha(palette.foreground, 0.12),
            close_fg: palette.foreground_secondary,
            close_hover_fg: palette.foreground,
            close_focus_ring: FocusRingStyle::solid(palette.focus_ring, px(2.0), px(1.0)),
        }
    }

    /// Minimal unstyled fallback used when no [`super::WidgetTheme`] is provided.
    pub fn unstyled(spec: DialogSpec<'_>) -> Self {
        Self::from_palette(ThemePalette::default(), ThemeMode::Light, spec)
    }
}

// ============================================================================
// Drawer
// ============================================================================

/// Immutable configuration passed to [`super::WidgetTheme::drawer_style`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DrawerSpec<'a> {
    /// Optional named variant.
    pub variant: Option<&'a str>,
    /// Preset extent scale.
    pub size: ControlSize,
    /// Edge from which the drawer slides in.
    pub side: DrawerSide,
}

/// Resolved visual style for a [`crate::Drawer`] panel.
#[derive(Clone, Debug, PartialEq)]
pub struct DrawerStyle {
    /// Backdrop scrim color.
    pub backdrop_bg: Rgba,
    /// Optional floating inset around the drawer backdrop (`0px` for edge-docked drawers).
    pub backdrop_padding: Pixels,
    /// Whether the drawer floats detached from viewport edges (`true` paints all 4 surface borders and all-edge insets).
    pub floating: bool,
    /// Default width (left/right) or height (top/bottom) when no explicit extent is set.
    pub default_extent: Pixels,
    /// Drawer surface inner padding.
    pub surface_padding: Edges<Pixels>,
    /// Vertical gap between header, body, and footer.
    pub surface_gap: Pixels,
    /// Corner radius applied to the inner-facing corners (or all corners when inset).
    pub surface_radius: Pixels,
    /// Drawer surface background fill.
    pub surface_bg: Fill,
    /// Drawer surface border thickness.
    pub surface_border_width: Pixels,
    /// Drawer surface border stroke style.
    pub surface_border_style: BorderStyle,
    /// Drawer surface border color.
    pub surface_border_color: Rgba,
    /// Elevation shadows.
    pub surface_shadows: Rc<[BoxShadow]>,
    /// Focus-visible outline ring on the drawer surface.
    pub focus_ring: FocusRingStyle,
    /// Gap between title and description.
    pub header_gap: Pixels,
    /// Title text color.
    pub title_color: Rgba,
    /// Title font size.
    pub title_size: Pixels,
    /// Title font weight.
    pub title_weight: u16,
    /// Description text color.
    pub description_color: Rgba,
    /// Description font size.
    pub description_size: Pixels,
    /// Description font weight.
    pub description_weight: u16,
    /// Inner body scroll viewport padding.
    pub body_padding: Edges<Pixels>,
    /// Gap between body children.
    pub body_gap: Pixels,
    /// Default body foreground color.
    pub body_color: Rgba,
    /// Gap between footer buttons.
    pub footer_gap: Pixels,
    /// Close button square extent.
    pub close_size: Pixels,
    /// Close button corner radius.
    pub close_radius: Pixels,
    /// Resting close button background.
    pub close_bg: Rgba,
    /// Hovered close button background.
    pub close_hover_bg: Rgba,
    /// Pressed close button background.
    pub close_press_bg: Rgba,
    /// Resting close button icon color.
    pub close_fg: Rgba,
    /// Hovered close button icon color.
    pub close_hover_fg: Rgba,
    /// Focus-visible ring on the close button.
    pub close_focus_ring: FocusRingStyle,
    /// Interactive resize handle thickness.
    pub resize_handle_thickness: Pixels,
    /// Resting resize handle color.
    pub resize_handle_bg: Rgba,
    /// Hovered resize handle color.
    pub resize_handle_hover_bg: Rgba,
    /// Dragged/active resize handle color.
    pub resize_handle_active_bg: Rgba,
}

impl DrawerStyle {
    /// Derives default [`DrawerStyle`] from `palette`.
    pub fn from_palette(palette: ThemePalette, _mode: ThemeMode, spec: DrawerSpec<'_>) -> Self {
        let horizontal = matches!(spec.side, DrawerSide::Left | DrawerSide::Right);
        let floating = spec.variant == Some("floating");
        let default_extent = match (horizontal, spec.size) {
            (true, ControlSize::Sm) => px(320.0),
            (true, ControlSize::Md) => px(420.0),
            (true, ControlSize::Lg) => px(560.0),
            (false, ControlSize::Sm) => px(240.0),
            (false, ControlSize::Md) => px(320.0),
            (false, ControlSize::Lg) => px(440.0),
        };
        Self {
            backdrop_bg: palette.scrim,
            backdrop_padding: if floating { px(12.0) } else { px(0.0) },
            floating,
            default_extent,
            surface_padding: Edges::all(px(20.0)),
            surface_gap: px(16.0),
            surface_radius: if floating { px(12.0) } else { px(0.0) },
            surface_bg: Fill::Solid(palette.surface_raised),
            surface_border_width: px(1.0),
            surface_border_style: BorderStyle::Solid,
            surface_border_color: palette.border,
            surface_shadows: Rc::from([]),
            focus_ring: FocusRingStyle::solid(palette.focus_ring, px(2.0), px(1.0)),
            header_gap: px(4.0),
            title_color: palette.foreground,
            title_size: px(17.0),
            title_weight: 600,
            description_color: palette.foreground_secondary,
            description_size: px(13.5),
            description_weight: 400,
            body_padding: Edges {
                top: px(6.0),
                right: px(0.0),
                bottom: px(6.0),
                left: px(0.0),
            },
            body_gap: px(12.0),
            body_color: palette.foreground,
            footer_gap: px(8.0),
            close_size: px(28.0),
            close_radius: px(6.0),
            close_bg: TRANSPARENT,
            close_hover_bg: color_with_alpha(palette.foreground, 0.06),
            close_press_bg: color_with_alpha(palette.foreground, 0.12),
            close_fg: palette.foreground_secondary,
            close_hover_fg: palette.foreground,
            close_focus_ring: FocusRingStyle::solid(palette.focus_ring, px(2.0), px(1.0)),
            resize_handle_thickness: px(4.0),
            resize_handle_bg: TRANSPARENT,
            resize_handle_hover_bg: color_with_alpha(palette.primary, 0.45),
            resize_handle_active_bg: palette.primary,
        }
    }

    /// Minimal unstyled fallback used when no [`super::WidgetTheme`] is provided.
    pub fn unstyled(spec: DrawerSpec<'_>) -> Self {
        Self::from_palette(ThemePalette::default(), ThemeMode::Light, spec)
    }
}

// ============================================================================
// BottomSheet
// ============================================================================

/// Immutable configuration passed to [`super::WidgetTheme::bottom_sheet_style`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BottomSheetSpec<'a> {
    /// Optional named variant.
    pub variant: Option<&'a str>,
}

/// Resolved visual style for a [`crate::BottomSheet`].
#[derive(Clone, Debug, PartialEq)]
pub struct BottomSheetStyle {
    /// Content padding inside the sheet.
    pub padding: Pixels,
    /// Vertical gap between header, body, and footer.
    pub gap: Pixels,
    /// Top-left and top-right corner radius.
    pub top_radius: Pixels,
    /// Maximum sheet width on wide viewports (Material 3 spec: `640dp`).
    pub max_width: Pixels,
    /// Sheet surface background color.
    pub bg: Rgba,
    /// Default sheet foreground color.
    pub fg: Rgba,
    /// Sheet top/side border thickness.
    pub border_width: Pixels,
    /// Sheet border color.
    pub border_color: Rgba,
    /// Sheet elevation shadows.
    pub shadows: Rc<[BoxShadow]>,
    /// Modal scrim color behind the sheet.
    pub backdrop_bg: Rgba,
    /// Drag handle pill width.
    pub handle_width: Pixels,
    /// Drag handle pill height.
    pub handle_height: Pixels,
    /// Drag handle pill corner radius.
    pub handle_radius: Pixels,
    /// Drag handle pill color.
    pub handle_bg: Rgba,
    /// Title text color.
    pub title_fg: Rgba,
    /// Title font size.
    pub title_size: Pixels,
    /// Title font weight.
    pub title_weight: u16,
    /// Description text color.
    pub description_fg: Rgba,
    /// Description font size.
    pub description_size: Pixels,
    /// Description font weight.
    pub description_weight: u16,
    /// Resting close button icon color.
    pub close_fg: Rgba,
    /// Hovered close button icon color.
    pub close_hover_fg: Rgba,
    /// Hovered close button background color.
    pub close_hover_bg: Rgba,
    /// Close button corner radius.
    pub close_radius: Pixels,
}

impl BottomSheetStyle {
    /// Derives default [`BottomSheetStyle`] from `palette`.
    pub fn from_palette(
        palette: ThemePalette,
        _mode: ThemeMode,
        _spec: BottomSheetSpec<'_>,
    ) -> Self {
        Self {
            padding: px(20.0),
            gap: px(12.0),
            top_radius: px(16.0),
            max_width: px(640.0),
            bg: palette.surface_raised,
            fg: palette.foreground,
            border_width: px(1.0),
            border_color: palette.border,
            shadows: Rc::from([]),
            backdrop_bg: palette.scrim,
            handle_width: px(36.0),
            handle_height: px(4.0),
            handle_radius: px(999.0),
            handle_bg: color_with_alpha(palette.foreground_muted, 0.45),
            title_fg: palette.foreground,
            title_size: px(18.0),
            title_weight: 600,
            description_fg: palette.foreground_secondary,
            description_size: px(13.0),
            description_weight: 400,
            close_fg: palette.foreground_secondary,
            close_hover_fg: palette.foreground,
            close_hover_bg: color_with_alpha(palette.foreground, 0.08),
            close_radius: px(8.0),
        }
    }

    /// Minimal unstyled fallback used when no [`super::WidgetTheme`] is provided.
    pub fn unstyled(spec: BottomSheetSpec<'_>) -> Self {
        Self::from_palette(ThemePalette::default(), ThemeMode::Light, spec)
    }
}

// ============================================================================
// Toast & ToastHost
// ============================================================================

/// Immutable configuration passed to [`super::WidgetTheme::toast_style`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToastSpec<'a> {
    /// Optional named variant overriding the semantic [`ToastKind`].
    pub variant: Option<&'a str>,
    /// Semantic notification kind.
    pub kind: ToastKind,
    /// Preset toast card size.
    pub size: ControlSize,
}

/// Resolved card style for a notification inside [`crate::ToastHost`].
#[derive(Clone, Debug, PartialEq)]
pub struct ToastStyle {
    /// Preferred card width.
    pub width: Length,
    /// Minimum card height.
    pub min_height: Pixels,
    /// Card padding.
    pub padding: Edges<Pixels>,
    /// Gap between leading icon, content column, and close button.
    pub gap: Pixels,
    /// Card corner radius.
    pub radius: Pixels,
    /// Card background fill.
    pub bg: Fill,
    /// Card border thickness.
    pub border_width: Pixels,
    /// Card border stroke style.
    pub border_style: BorderStyle,
    /// Card border color.
    pub border_color: Rgba,
    /// Elevation shadows.
    pub shadows: Rc<[BoxShadow]>,
    /// Message text color.
    pub message_fg: Rgba,
    /// Message font size.
    pub message_size: Pixels,
    /// Message font weight.
    pub message_weight: u16,
    /// Secondary description text color.
    pub description_fg: Rgba,
    /// Secondary description font size.
    pub description_size: Pixels,
    /// Secondary description font weight.
    pub description_weight: u16,
    /// Leading status icon extent.
    pub icon_size: Pixels,
    /// Leading status icon tint.
    pub icon_fg: Rgba,
    /// Close button square extent.
    pub close_size: Pixels,
    /// Close button corner radius.
    pub close_radius: Pixels,
    /// Resting close button icon color.
    pub close_fg: Rgba,
    /// Hovered close button background fill.
    pub close_hover_bg: Fill,
    /// Hovered close button icon color.
    pub close_hover_fg: Rgba,
    /// Pressed close button background fill.
    pub close_press_bg: Fill,
    /// Focus-visible ring on the close button.
    pub close_focus_ring: FocusRingStyle,
    /// Optional backdrop effect (e.g. liquid glass) painted behind toast content.
    pub backdrop: Option<SurfaceBackdrop>,
}

impl ToastStyle {
    /// Derives default [`ToastStyle`] from `palette`.
    pub fn from_palette(palette: ThemePalette, _mode: ThemeMode, spec: ToastSpec<'_>) -> Self {
        let (width, pad) = match spec.size {
            ControlSize::Sm => (px(300.0), px(12.0)),
            ControlSize::Md => (px(360.0), px(14.0)),
            ControlSize::Lg => (px(420.0), px(16.0)),
        };
        let icon_fg = match spec.variant.unwrap_or(match spec.kind {
            ToastKind::Info => "info",
            ToastKind::Success => "success",
            ToastKind::Warning => "warning",
            ToastKind::Error => "error",
            ToastKind::Loading => "loading",
        }) {
            "success" => palette.success,
            "warning" => palette.warning,
            "error" => palette.error,
            "info" | "loading" => palette.primary,
            _ => palette.foreground_secondary,
        };
        Self {
            width: width.into(),
            min_height: px(48.0),
            padding: Edges::all(pad),
            gap: px(12.0),
            radius: px(12.0),
            bg: Fill::Solid(palette.surface_raised),
            border_width: px(1.0),
            border_style: BorderStyle::Solid,
            border_color: palette.border,
            shadows: Rc::from([]),
            message_fg: palette.foreground,
            message_size: px(14.0),
            message_weight: 500,
            description_fg: palette.foreground_secondary,
            description_size: px(12.5),
            description_weight: 400,
            icon_size: px(18.0),
            icon_fg,
            close_size: px(24.0),
            close_radius: px(6.0),
            close_fg: palette.foreground_secondary,
            close_hover_bg: Fill::Solid(color_with_alpha(palette.foreground, 0.08)),
            close_hover_fg: palette.foreground,
            close_press_bg: Fill::Solid(color_with_alpha(palette.foreground, 0.14)),
            close_focus_ring: FocusRingStyle::solid(palette.focus_ring, px(2.0), px(1.0)),
            backdrop: None,
        }
    }

    /// Minimal unstyled fallback used when no [`super::WidgetTheme`] is provided.
    pub fn unstyled(spec: ToastSpec<'_>) -> Self {
        Self::from_palette(ThemePalette::default(), ThemeMode::Light, spec)
    }
}
