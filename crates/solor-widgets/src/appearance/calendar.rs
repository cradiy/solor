//! Typed visual appearance specs, states, and styles for calendar & date picker widgets
//! (`Calendar`, `DatePicker`, `YearCalendar`).
use std::{rc::Rc, time::Duration};

use solor::{
    Edges, Fill, Pixels, Rgba, px,
    style::{BorderStyle, BoxShadow, Cursor},
};

use super::{
    DEFAULT_TRANSITION_DURATION, FocusRingStyle, SurfaceBackdrop, ThemeMode, ThemePalette,
    color_mix, color_with_alpha,
};
use crate::ControlSize;

const TRANSPARENT: Rgba = Rgba::new(0, 0, 0, 0);

// ============================================================================
// Calendar
// ============================================================================

/// Immutable configuration passed to [`super::WidgetTheme::calendar_style`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CalendarSpec<'a> {
    /// Optional named variant (`"default"`, `"plain"`, `"compact"`).
    pub variant: Option<&'a str>,
}

/// Resolved visual style for a [`crate::Calendar`] panel.
#[derive(Clone, Debug, PartialEq)]
pub struct CalendarStyle {
    /// Outer panel width.
    pub width: Pixels,
    /// Outer panel padding.
    pub padding: Edges<Pixels>,
    /// Vertical gap between header, grid, and footer.
    pub gap: Pixels,
    /// Outer corner radius.
    pub radius: Pixels,
    /// Outer container background.
    pub bg: Fill,
    /// Outer border thickness.
    pub border_width: Pixels,
    /// Outer border stroke style.
    pub border_style: BorderStyle,
    /// Outer border color.
    pub border_color: Rgba,
    /// Outer container shadows.
    pub shadows: Rc<[BoxShadow]>,
    /// Horizontal gap between header pills.
    pub header_gap: Pixels,
    /// Header title foreground color.
    pub header_fg: Rgba,
    /// Header title font size.
    pub header_font_size: Pixels,
    /// Header title font weight.
    pub header_font_weight: u16,
    /// Navigation icon button width & height.
    pub nav_size: Pixels,
    /// Navigation button corner radius.
    pub nav_radius: Pixels,
    /// Resting navigation button background.
    pub nav_bg: Fill,
    /// Hovered navigation button background.
    pub nav_hover_bg: Fill,
    /// Pressed navigation button background.
    pub nav_pressed_bg: Fill,
    /// Resting navigation icon color.
    pub nav_fg: Rgba,
    /// Hovered/pressed navigation icon color.
    pub nav_hover_fg: Rgba,
    /// Weekday column header foreground color.
    pub weekday_fg: Rgba,
    /// Weekday column header font size.
    pub weekday_font_size: Pixels,
    /// Weekday column header font weight.
    pub weekday_font_weight: u16,
    /// Standard day cell height (without day sub-labels).
    pub cell_height: Pixels,
    /// Day cell corner radius.
    pub cell_radius: Pixels,
    /// Resting day cell background.
    pub cell_bg: Fill,
    /// Hovered day cell background.
    pub cell_hover_bg: Fill,
    /// Selected day / range endpoint background.
    pub cell_selected_bg: Fill,
    /// In-range intermediate day background.
    pub cell_range_bg: Fill,
    /// Resting in-month day number color.
    pub cell_fg: Rgba,
    /// Outside-month day number color.
    pub cell_outside_fg: Rgba,
    /// Outside-month cell opacity.
    pub cell_outside_opacity: f32,
    /// Selected day number color.
    pub cell_selected_fg: Rgba,
    /// In-range intermediate day number color.
    pub cell_range_fg: Rgba,
    /// Disabled day number color.
    pub cell_disabled_fg: Rgba,
    /// Disabled day cell opacity.
    pub cell_disabled_opacity: f32,
    /// Today indicator ring color.
    pub cell_today_ring: Rgba,
    /// Today indicator border thickness.
    pub cell_today_border_width: Pixels,
    /// Day number font size.
    pub cell_font_size: Pixels,
    /// Day number font weight.
    pub cell_font_weight: u16,
    /// Default color for per-day secondary sub-labels.
    pub day_label_fg: Rgba,
    /// Font size for per-day secondary sub-labels.
    pub day_label_font_size: Pixels,
    /// Gap between footer buttons.
    pub footer_gap: Pixels,
    /// Hairline border color above the footer bar.
    pub footer_border: Rgba,
    /// Footer action button text color.
    pub footer_action_fg: Rgba,
    /// Keyboard focus ring style.
    pub focus_ring: FocusRingStyle,
}

impl CalendarStyle {
    /// Derives default [`CalendarStyle`] from `palette`.
    pub fn from_palette(palette: ThemePalette, _mode: ThemeMode, spec: CalendarSpec<'_>) -> Self {
        let hover_bg = color_mix(palette.surface, palette.foreground, 0.06);
        let pressed_bg = color_mix(palette.surface, palette.foreground, 0.11);
        let range_bg = color_with_alpha(palette.primary, 0.14);

        let mut style = Self {
            width: px(304.0),
            padding: Edges::all(px(12.0)),
            gap: px(8.0),
            radius: px(10.0),
            bg: Fill::Solid(palette.surface),
            border_width: px(1.0),
            border_style: BorderStyle::Solid,
            border_color: palette.border,
            shadows: Rc::from([]),
            header_gap: px(4.0),
            header_fg: palette.foreground,
            header_font_size: px(14.0),
            header_font_weight: 600,
            nav_size: px(28.0),
            nav_radius: px(6.0),
            nav_bg: Fill::Solid(TRANSPARENT),
            nav_hover_bg: Fill::Solid(hover_bg),
            nav_pressed_bg: Fill::Solid(pressed_bg),
            nav_fg: palette.foreground_muted,
            nav_hover_fg: palette.foreground,
            weekday_fg: palette.foreground_muted,
            weekday_font_size: px(11.0),
            weekday_font_weight: 500,
            cell_height: px(34.0),
            cell_radius: px(6.0),
            cell_bg: Fill::Solid(TRANSPARENT),
            cell_hover_bg: Fill::Solid(hover_bg),
            cell_selected_bg: Fill::Solid(palette.primary),
            cell_range_bg: Fill::Solid(range_bg),
            cell_fg: palette.foreground,
            cell_outside_fg: palette.foreground_muted,
            cell_outside_opacity: 0.62,
            cell_selected_fg: palette.on_primary,
            cell_range_fg: palette.foreground,
            cell_disabled_fg: palette.foreground_disabled,
            cell_disabled_opacity: 0.45,
            cell_today_ring: palette.primary,
            cell_today_border_width: px(1.5),
            cell_font_size: px(13.0),
            cell_font_weight: 500,
            day_label_fg: palette.foreground_muted,
            day_label_font_size: px(9.0),
            footer_gap: px(8.0),
            footer_border: palette.divider,
            footer_action_fg: palette.primary,
            focus_ring: FocusRingStyle::solid(palette.focus_ring, px(2.0), px(1.0)),
        };

        match spec.variant {
            Some("plain") => {
                style.bg = Fill::Solid(TRANSPARENT);
                style.border_width = px(0.0);
                style.border_style = BorderStyle::None;
                style.border_color = TRANSPARENT;
                style.radius = px(0.0);
                style.padding = Edges::all(px(0.0));
                style.shadows = Rc::from([]);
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
}

// ============================================================================
// DatePicker
// ============================================================================

/// Immutable configuration passed to [`super::WidgetTheme::date_picker_style`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DatePickerSpec<'a> {
    /// Optional named variant (`"default"`, `"outlined"`, `"filled"`, `"subtle"`, `"ghost"`).
    pub variant: Option<&'a str>,
    /// Control size tier.
    pub size: ControlSize,
}

/// Interactive state passed to [`super::WidgetTheme::date_picker_style`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DatePickerState {
    /// Whether the calendar popover is currently open.
    pub open: bool,
    /// Whether the pointer is hovering over the trigger.
    pub hovered: bool,
    /// Whether the trigger is actively pressed.
    pub pressed: bool,
    /// Whether keyboard focus-visible is active on the trigger.
    pub focused: bool,
    /// Whether the picker is disabled.
    pub disabled: bool,
    /// Whether the picker is in an invalid validation state.
    pub invalid: bool,
}

/// Resolved visual style for a [`crate::DatePicker`] trigger and calendar popup.
#[derive(Clone, Debug, PartialEq)]
pub struct DatePickerStyle {
    /// Trigger minimum width.
    pub min_width: Pixels,
    /// Trigger height.
    pub height: Pixels,
    /// Trigger inner padding.
    pub padding: Edges<Pixels>,
    /// Gap between trigger text, clear button, and icon.
    pub gap: Pixels,
    /// Trigger corner radius.
    pub radius: Pixels,
    /// Trigger background fill.
    pub bg: Fill,
    /// Trigger border thickness.
    pub border_width: Pixels,
    /// Trigger border stroke style.
    pub border_style: BorderStyle,
    /// Trigger border color.
    pub border_color: Rgba,
    /// Trigger elevation shadows.
    pub shadows: Rc<[BoxShadow]>,
    /// Trigger overall opacity.
    pub opacity: f32,
    /// Trigger cursor.
    pub cursor: Cursor,
    /// Trigger keyboard focus ring.
    pub focus_ring: FocusRingStyle,
    /// Formatted date text color.
    pub value_color: Rgba,
    /// Formatted date & placeholder font size.
    pub value_font_size: Pixels,
    /// Formatted date & placeholder font weight.
    pub value_font_weight: u16,
    /// Placeholder text color when no date is selected.
    pub placeholder_color: Rgba,
    /// Trailing calendar icon color.
    pub icon_color: Rgba,
    /// Trailing calendar icon size.
    pub icon_size: Pixels,
    /// Inline clear button corner radius.
    pub clear_radius: Pixels,
    /// Inline clear button resting background.
    pub clear_bg: Fill,
    /// Inline clear button hovered background.
    pub clear_hover_bg: Fill,
    /// Inline clear button resting icon color.
    pub clear_fg: Rgba,
    /// Inline clear button hovered icon color.
    pub clear_hover_fg: Rgba,
    /// Popup container padding around the embedded calendar.
    pub popup_padding: Edges<Pixels>,
    /// Popup container corner radius.
    pub popup_radius: Pixels,
    /// Popup container background fill.
    pub popup_bg: Fill,
    /// Popup container border thickness.
    pub popup_border_width: Pixels,
    /// Popup container border style.
    pub popup_border_style: BorderStyle,
    /// Popup container border color.
    pub popup_border_color: Rgba,
    /// Popup container shadows.
    pub popup_shadows: Rc<[BoxShadow]>,
    /// Popover open/close animation duration.
    pub transition_duration: Duration,
}

impl DatePickerStyle {
    /// Derives default [`DatePickerStyle`] from `palette`.
    pub fn from_palette(
        palette: ThemePalette,
        _mode: ThemeMode,
        spec: DatePickerSpec<'_>,
        state: DatePickerState,
    ) -> Self {
        let (height, pad_x, font_size) = match spec.size {
            ControlSize::Sm => (px(28.0), px(8.0), px(12.5)),
            ControlSize::Md => (px(34.0), px(10.0), px(13.5)),
            ControlSize::Lg => (px(40.0), px(12.0), px(14.5)),
        };

        let hover_bg = color_mix(palette.surface, palette.foreground, 0.05);
        let (mut bg, mut border_color, mut border_width) = match spec.variant {
            Some("ghost") => (TRANSPARENT, TRANSPARENT, px(1.0)),
            Some("subtle") | Some("filled") => (palette.surface_sunken, palette.divider, px(1.0)),
            _ => (palette.surface, palette.border, px(1.0)),
        };

        let mut value_color = palette.foreground;
        let mut placeholder_color = palette.foreground_muted;
        let mut icon_color = palette.foreground_muted;
        let mut opacity = 1.0_f32;
        let mut cursor = Cursor::Pointer;

        if state.disabled {
            bg = palette.surface_sunken;
            border_color = palette.divider;
            value_color = palette.foreground_disabled;
            placeholder_color = palette.foreground_disabled;
            icon_color = palette.foreground_disabled;
            opacity = 0.6;
            cursor = Cursor::Default;
        } else {
            if state.hovered {
                bg = hover_bg;
                if spec.variant != Some("ghost") {
                    border_color = palette.border_strong;
                }
            }
            if state.open || state.focused {
                border_color = palette.primary;
            }
            if state.invalid {
                border_color = palette.error;
                border_width = px(1.0);
            }
        }

        Self {
            min_width: px(120.0),
            height,
            padding: Edges {
                top: px(0.0),
                right: pad_x,
                bottom: px(0.0),
                left: pad_x,
            },
            gap: px(8.0),
            radius: px(6.0),
            bg: Fill::Solid(bg),
            border_width,
            border_style: if border_width.get() > 0.0 {
                BorderStyle::Solid
            } else {
                BorderStyle::None
            },
            border_color,
            shadows: Rc::from([]),
            opacity,
            cursor,
            focus_ring: FocusRingStyle::solid(palette.focus_ring, px(2.0), px(1.0)),
            value_color,
            value_font_size: font_size,
            value_font_weight: 400,
            placeholder_color,
            icon_color,
            icon_size: px(14.0),
            clear_radius: px(4.0),
            clear_bg: Fill::Solid(TRANSPARENT),
            clear_hover_bg: Fill::Solid(hover_bg),
            clear_fg: palette.foreground_muted,
            clear_hover_fg: palette.foreground,
            popup_padding: Edges::all(px(12.0)),
            popup_radius: px(10.0),
            popup_bg: Fill::Solid(palette.surface_raised),
            popup_border_width: px(1.0),
            popup_border_style: BorderStyle::Solid,
            popup_border_color: palette.divider,
            popup_shadows: Rc::from([]),
            transition_duration: DEFAULT_TRANSITION_DURATION,
        }
    }
}

// ============================================================================
// YearCalendar
// ============================================================================

/// Immutable configuration passed to [`super::WidgetTheme::year_calendar_style`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct YearCalendarSpec<'a> {
    /// Optional named variant (`"default"`, `"plain"`, `"compact"`).
    pub variant: Option<&'a str>,
}

/// Resolved visual style for a 12-month [`crate::YearCalendar`] overview.
#[derive(Clone, Debug, PartialEq)]
pub struct YearCalendarStyle {
    /// Root container padding.
    pub padding: Edges<Pixels>,
    /// Gap between header and month grid, and between month cards.
    pub gap: Pixels,
    /// Root corner radius.
    pub radius: Pixels,
    /// Root container background.
    pub bg: Fill,
    /// Root border thickness.
    pub border_width: Pixels,
    /// Root border style.
    pub border_style: BorderStyle,
    /// Root border color.
    pub border_color: Rgba,
    /// Root inherited foreground color.
    pub text_color: Rgba,
    /// Header gap between navigation controls and year title.
    pub header_gap: Pixels,
    /// Year heading text color.
    pub header_fg: Rgba,
    /// Year heading font size.
    pub header_font_size: Pixels,
    /// Year heading font weight.
    pub header_font_weight: u16,
    /// Navigation icon button size.
    pub nav_size: Pixels,
    /// Navigation button corner radius.
    pub nav_radius: Pixels,
    /// Navigation button resting background.
    pub nav_bg: Fill,
    /// Navigation button hovered background.
    pub nav_hover_bg: Fill,
    /// Navigation button pressed background.
    pub nav_pressed_bg: Fill,
    /// Navigation icon resting color.
    pub nav_fg: Rgba,
    /// Navigation icon hovered/pressed color.
    pub nav_hover_fg: Rgba,
    /// Month card inner padding.
    pub card_padding: Edges<Pixels>,
    /// Month card corner radius.
    pub card_radius: Pixels,
    /// Month card border thickness.
    pub card_border_width: Pixels,
    /// Month card border style.
    pub card_border_style: BorderStyle,
    /// Month card resting border color.
    pub card_border_color: Rgba,
    /// Month card hovered border color.
    pub card_hover_border_color: Rgba,
    /// Month card resting background.
    pub card_bg: Fill,
    /// Month card hovered background.
    pub card_hover_bg: Fill,
    /// Month card title resting color.
    pub month_header_fg: Rgba,
    /// Month card title hovered color.
    pub month_header_hover_fg: Rgba,
    /// Month card title font size.
    pub month_header_font_size: Pixels,
    /// Month card title font weight.
    pub month_header_font_weight: u16,
    /// Mini weekday header foreground color.
    pub weekday_fg: Rgba,
    /// Mini weekday header font size.
    pub weekday_font_size: Pixels,
    /// Mini weekday header font weight.
    pub weekday_font_weight: u16,
    /// Mini day cell height when no event dot provider is attached.
    pub cell_height: Pixels,
    /// Mini day cell height when an event dot provider is attached.
    pub cell_height_with_dots: Pixels,
    /// Gap between mini day cells.
    pub cell_gap: Pixels,
    /// Mini day cell corner radius.
    pub cell_radius: Pixels,
    /// Resting mini day cell fill.
    pub cell_bg: Rgba,
    /// Hovered mini day cell fill.
    pub cell_hover_bg: Rgba,
    /// Selected mini day / range endpoint fill.
    pub cell_selected_bg: Rgba,
    /// In-range intermediate mini day fill.
    pub cell_range_bg: Rgba,
    /// Resting mini day text color.
    pub cell_fg: Rgba,
    /// Selected mini day text color.
    pub cell_selected_fg: Rgba,
    /// In-range intermediate mini day text color.
    pub cell_range_fg: Rgba,
    /// Disabled mini day text color.
    pub cell_disabled_fg: Rgba,
    /// Disabled mini day opacity.
    pub cell_disabled_opacity: f32,
    /// Today outline color in mini day grid.
    pub cell_today_ring: Rgba,
    /// Today outline stroke width.
    pub cell_today_border_width: Pixels,
    /// Mini day number font size.
    pub cell_font_size: Pixels,
    /// Mini day number font weight.
    pub cell_font_weight: u16,
    /// Default event dot color when custom color is not overridden.
    pub event_dot_color: Rgba,
    /// Event dot diameter.
    pub event_dot_size: Pixels,
    /// Keyboard focus ring style.
    pub focus_ring: FocusRingStyle,
}

impl YearCalendarStyle {
    /// Derives default [`YearCalendarStyle`] from `palette`.
    pub fn from_palette(
        palette: ThemePalette,
        _mode: ThemeMode,
        spec: YearCalendarSpec<'_>,
    ) -> Self {
        let hover_bg = color_mix(palette.surface, palette.foreground, 0.06);
        let pressed_bg = color_mix(palette.surface, palette.foreground, 0.11);
        let range_bg = color_with_alpha(palette.primary, 0.14);

        let mut style = Self {
            padding: Edges::all(px(16.0)),
            gap: px(12.0),
            radius: px(12.0),
            bg: Fill::Solid(palette.surface),
            border_width: px(1.0),
            border_style: BorderStyle::Solid,
            border_color: palette.border,
            text_color: palette.foreground,
            header_gap: px(8.0),
            header_fg: palette.foreground,
            header_font_size: px(18.0),
            header_font_weight: 700,
            nav_size: px(28.0),
            nav_radius: px(8.0),
            nav_bg: Fill::Solid(TRANSPARENT),
            nav_hover_bg: Fill::Solid(hover_bg),
            nav_pressed_bg: Fill::Solid(pressed_bg),
            nav_fg: palette.foreground_muted,
            nav_hover_fg: palette.foreground,
            card_padding: Edges::all(px(12.0)),
            card_radius: px(10.0),
            card_border_width: px(1.0),
            card_border_style: BorderStyle::Solid,
            card_border_color: palette.border,
            card_hover_border_color: palette.border_strong,
            card_bg: Fill::Solid(palette.surface),
            card_hover_bg: Fill::Solid(palette.surface_raised),
            month_header_fg: palette.foreground,
            month_header_hover_fg: palette.primary,
            month_header_font_size: px(13.0),
            month_header_font_weight: 600,
            weekday_fg: palette.foreground_muted,
            weekday_font_size: px(10.0),
            weekday_font_weight: 500,
            cell_height: px(22.0),
            cell_height_with_dots: px(26.0),
            cell_gap: px(1.0),
            cell_radius: px(6.0),
            cell_bg: TRANSPARENT,
            cell_hover_bg: hover_bg,
            cell_selected_bg: palette.primary,
            cell_range_bg: range_bg,
            cell_fg: palette.foreground,
            cell_selected_fg: palette.on_primary,
            cell_range_fg: palette.foreground,
            cell_disabled_fg: palette.foreground_disabled,
            cell_disabled_opacity: 0.45,
            cell_today_ring: palette.primary,
            cell_today_border_width: px(1.25),
            cell_font_size: px(11.0),
            cell_font_weight: 500,
            event_dot_color: palette.primary,
            event_dot_size: px(3.5),
            focus_ring: FocusRingStyle::solid(palette.focus_ring, px(2.0), px(1.0)),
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
                style.card_radius = px(8.0);
            }
            _ => {}
        }

        style
    }
}

// ============================================================================
// DateReel
// ============================================================================

/// Immutable configuration passed to [`super::WidgetTheme::date_reel_style`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DateReelSpec<'a> {
    /// Optional visual variant.
    pub variant: Option<&'a str>,
}

/// Resolved visual style for a [`crate::DateReel`] cylindrical wheel picker.
#[derive(Clone, Debug, PartialEq)]
pub struct DateReelStyle {
    /// Single slot row height along the drum face.
    pub row_height: Pixels,
    /// Number of visible rows across the drum viewport.
    pub visible_rows: usize,
    /// Wheel item font size.
    pub font_size: Pixels,
    /// Selected center row font weight (`100..=900`).
    pub font_weight: u16,
    /// Outer container corner radius.
    pub radius: Pixels,
    /// Container background fill when no `backdrop` overrides it.
    pub bg: Fill,
    /// Container border thickness.
    pub border_width: Pixels,
    /// Container border color.
    pub border_color: Rgba,
    /// Optional optical backdrop applied behind the wheel housing.
    pub backdrop: Option<SurfaceBackdrop>,
    /// Container shadows.
    pub shadows: Rc<[BoxShadow]>,
    /// Center selection band fill when no `band_backdrop` overrides it.
    pub band_bg: Fill,
    /// Center selection band hairline border color.
    pub band_border_color: Rgba,
    /// Center selection band corner radius.
    pub band_radius: Pixels,
    /// Optional optical backdrop inside the unified center selection band.
    pub band_backdrop: Option<SurfaceBackdrop>,
    /// Selected row foreground color.
    pub text_color: Rgba,
    /// Secondary (adjacent wheel slot) text color.
    pub muted_text_color: Rgba,
    /// Divider / colon separator text color.
    pub separator_color: Rgba,
    /// Focus-visible outline ring on an active wheel column.
    pub focus_ring: FocusRingStyle,
}

impl DateReelStyle {
    /// Derives default neutral [`DateReelStyle`] from `palette`.
    pub fn from_palette(palette: ThemePalette, _mode: ThemeMode, _spec: DateReelSpec<'_>) -> Self {
        Self {
            row_height: px(36.0),
            visible_rows: 5,
            font_size: px(16.0),
            font_weight: 600,
            radius: px(16.0),
            bg: Fill::Solid(palette.surface),
            border_width: px(1.0),
            border_color: palette.border,
            backdrop: None,
            shadows: Rc::from([BoxShadow::new(px(0.0), px(4.0), palette.shadow).blur(px(14.0))]),
            band_bg: Fill::Solid(color_with_alpha(palette.surface_sunken, 0.85)),
            band_border_color: color_with_alpha(palette.border_strong, 0.45),
            band_radius: px(10.0),
            band_backdrop: None,
            text_color: palette.foreground,
            muted_text_color: palette.foreground_secondary,
            separator_color: palette.foreground_muted,
            focus_ring: FocusRingStyle::solid(palette.focus_ring, px(2.0), px(1.0)),
        }
    }

    /// Minimal unstyled fallback used when no [`super::WidgetTheme`] is provided.
    pub fn unstyled(spec: DateReelSpec<'_>) -> Self {
        Self::from_palette(ThemePalette::default(), ThemeMode::Light, spec)
    }
}
