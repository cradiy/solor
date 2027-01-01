//! Typed specifications, live states, and resolved style structs for M3a interactive,
//! feedback, and navigation controls (`Divider`, `Alert`, `Tag`, `Badge`, `RadioGroup`,
//! `Slider`, `Progress`, `Tabs`, `Segmented`, `ButtonGroup`/`SplitButton`, `AppBar`,
//! `NavigationBar`, `NavigationRail`, `FloatingToolbar`).
use std::rc::Rc;

use solor::{
    Edges, Fill, Length, Pixels, Rgba, Transition, percent, px,
    style::{BorderStyle, BoxShadow, Corners, Cursor},
};

use super::{
    FocusRingStyle, SurfaceBackdrop, ThemeMode, ThemePalette, color_mix, color_with_alpha,
};
use crate::{
    components::{
        alert::AlertKind, divider::DividerOrientation, interaction::FeedbackSpec,
        progress::ProgressShape,
    },
    style::ControlSize,
};

const TRANSPARENT: Rgba = Rgba::new(0, 0, 0, 0);

// ============================================================================
// Divider
// ============================================================================

/// Immutable specification passed to [`super::WidgetTheme::divider_style`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DividerSpec<'a> {
    /// Optional variant name (`"subtle"`, `"strong"`, `"dashed"`, `"dotted"`, or custom).
    pub variant: Option<&'a str>,
    /// Horizontal or vertical layout axis.
    pub orientation: DividerOrientation,
}

/// Complete resolved visual style for a [`crate::Divider`].
#[derive(Clone, Debug, PartialEq)]
pub struct DividerStyle {
    /// Gap between line segments and optional embedded label.
    pub gap: Pixels,
    /// Whole-divider opacity.
    pub opacity: f32,
    /// Stroke thickness in logical pixels.
    pub line_thickness: Pixels,
    /// Line stroke color.
    pub line_color: Rgba,
    /// Line stroke pattern (`Solid`, `Dashed`, or `Dotted`).
    pub line_style: BorderStyle,
    /// Embedded label text color.
    pub label_color: Rgba,
    /// Embedded label font size.
    pub label_size: Pixels,
    /// Embedded label font weight.
    pub label_weight: u16,
    /// Outer padding around the divider container.
    pub padding: Edges<Pixels>,
    /// Optional explicit span along the divider's primary axis.
    pub length: Option<Length>,
}

impl DividerStyle {
    /// Derives a clean default [`DividerStyle`] from `palette`.
    pub fn from_palette(palette: ThemePalette, _mode: ThemeMode, spec: DividerSpec<'_>) -> Self {
        let (line_color, line_style) = match spec.variant {
            Some("subtle") => (
                color_mix(palette.divider, palette.canvas, 0.35),
                BorderStyle::Solid,
            ),
            Some("strong") => (palette.border_strong, BorderStyle::Solid),
            Some("dashed") => (palette.divider, BorderStyle::Dashed),
            Some("dotted") => (palette.divider, BorderStyle::Dotted),
            _ => (palette.divider, BorderStyle::Solid),
        };
        Self {
            gap: px(12.0),
            opacity: 1.0,
            line_thickness: px(1.0),
            line_color,
            line_style,
            label_color: palette.foreground_muted,
            label_size: px(12.0),
            label_weight: 500,
            padding: Edges::all(px(0.0)),
            length: None,
        }
    }

    /// Minimal unstyled fallback used when no [`super::WidgetTheme`] is provided.
    pub fn unstyled(spec: DividerSpec<'_>) -> Self {
        Self::from_palette(ThemePalette::default(), ThemeMode::Light, spec)
    }
}

// ============================================================================
// Alert
// ============================================================================

/// Immutable specification passed to [`super::WidgetTheme::alert_style`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AlertSpec<'a> {
    /// Semantic tone (`Neutral`, `Info`, `Success`, `Warning`, `Error`).
    pub kind: AlertKind,
    /// Optional explicit variant override (for example `"solid"` or custom).
    pub variant: Option<&'a str>,
    /// Control density preset.
    pub size: ControlSize,
}

/// Complete resolved visual style for an [`crate::Alert`] banner and its dismiss button.
#[derive(Clone, Debug, PartialEq)]
pub struct AlertStyle {
    /// Banner width (`Length::Auto` or `percent(100.0)`).
    pub width: Length,
    /// Inner container padding.
    pub padding: Edges<Pixels>,
    /// Horizontal gap between icon, text column, and close button.
    pub gap: Pixels,
    /// Corner radius.
    pub radius: Pixels,
    /// Container fill.
    pub bg: Fill,
    /// Border thickness.
    pub border_width: Pixels,
    /// Border stroke style.
    pub border_style: BorderStyle,
    /// Border fill.
    pub border_fill: Fill,
    /// Whole-banner opacity.
    pub opacity: f32,
    /// Leading status icon extent.
    pub icon_size: Pixels,
    /// Leading status icon tint.
    pub icon_color: Rgba,
    /// Primary title text color.
    pub title_color: Rgba,
    /// Primary title font size.
    pub title_size: Pixels,
    /// Primary title font weight.
    pub title_weight: u16,
    /// Supporting description text color.
    pub description_color: Rgba,
    /// Supporting description font size.
    pub description_size: Pixels,
    /// Supporting description font weight.
    pub description_weight: u16,
    /// Gap between items inside the actions row.
    pub actions_gap: Pixels,
    /// Dismiss button box width & height.
    pub close_size: Pixels,
    /// Dismiss button corner radius.
    pub close_radius: Pixels,
    /// Dismiss button resting background.
    pub close_bg: Rgba,
    /// Dismiss button hovered background.
    pub close_hover_bg: Rgba,
    /// Dismiss button pressed background.
    pub close_press_bg: Rgba,
    /// Dismiss button resting icon color.
    pub close_fg: Rgba,
    /// Dismiss button hovered icon color.
    pub close_hover_fg: Rgba,
    /// Dismiss button focus-visible ring.
    pub close_focus_ring: FocusRingStyle,
}

impl AlertStyle {
    /// Derives a semantic [`AlertStyle`] from `palette` and `mode`.
    pub fn from_palette(palette: ThemePalette, mode: ThemeMode, spec: AlertSpec<'_>) -> Self {
        let dark = mode.is_dark();
        let (pad_y, pad_x, icon_size, title_size, desc_size) = match spec.size {
            ControlSize::Sm => (px(8.0), px(10.0), px(16.0), px(12.5), px(12.0)),
            ControlSize::Md => (px(12.0), px(14.0), px(18.0), px(13.5), px(13.0)),
            ControlSize::Lg => (px(16.0), px(18.0), px(20.0), px(15.0), px(14.0)),
        };

        let tone = spec.variant.unwrap_or(match spec.kind {
            AlertKind::Neutral => "neutral",
            AlertKind::Info => "info",
            AlertKind::Success => "success",
            AlertKind::Warning => "warning",
            AlertKind::Error => "error",
        });

        let tint = |accent: Rgba| {
            let bg = color_mix(palette.surface, accent, if dark { 0.18 } else { 0.09 });
            let border = color_mix(palette.border, accent, if dark { 0.42 } else { 0.35 });
            (bg, border, accent)
        };

        let (bg, border_color, icon_color, title_color, desc_color) = match tone {
            "solid" => (
                palette.primary,
                palette.primary,
                palette.on_primary,
                palette.on_primary,
                color_with_alpha(palette.on_primary, 0.88),
            ),
            "neutral" => (
                palette.surface_sunken,
                palette.border,
                palette.foreground_secondary,
                palette.foreground,
                palette.foreground_secondary,
            ),
            "success" => {
                let (bg, border, ic) = tint(palette.success);
                (
                    bg,
                    border,
                    ic,
                    palette.foreground,
                    palette.foreground_secondary,
                )
            }
            "warning" => {
                let (bg, border, ic) = tint(palette.warning);
                (
                    bg,
                    border,
                    ic,
                    palette.foreground,
                    palette.foreground_secondary,
                )
            }
            "error" => {
                let (bg, border, ic) = tint(palette.error);
                (
                    bg,
                    border,
                    ic,
                    palette.foreground,
                    palette.foreground_secondary,
                )
            }
            _ => {
                let (bg, border, ic) = tint(palette.primary);
                (
                    bg,
                    border,
                    ic,
                    palette.foreground,
                    palette.foreground_secondary,
                )
            }
        };

        let close_fg = if tone == "solid" {
            color_with_alpha(palette.on_primary, 0.85)
        } else {
            palette.foreground_secondary
        };
        let close_hover_fg = if tone == "solid" {
            palette.on_primary
        } else {
            palette.foreground
        };
        let close_hover_bg = color_with_alpha(close_hover_fg, 0.10);
        let close_press_bg = color_with_alpha(close_hover_fg, 0.16);

        Self {
            width: Length::Auto,
            padding: Edges {
                top: pad_y,
                right: pad_x,
                bottom: pad_y,
                left: pad_x,
            },
            gap: px(12.0),
            radius: px(10.0),
            bg: Fill::Solid(bg),
            border_width: px(1.0),
            border_style: BorderStyle::Solid,
            border_fill: Fill::Solid(border_color),
            opacity: 1.0,
            icon_size,
            icon_color,
            title_color,
            title_size,
            title_weight: 600,
            description_color: desc_color,
            description_size: desc_size,
            description_weight: 400,
            actions_gap: px(8.0),
            close_size: px(24.0),
            close_radius: px(6.0),
            close_bg: TRANSPARENT,
            close_hover_bg,
            close_press_bg,
            close_fg,
            close_hover_fg,
            close_focus_ring: FocusRingStyle::solid(palette.focus_ring, px(2.0), px(2.0)),
        }
    }

    /// Minimal unstyled fallback used when no [`super::WidgetTheme`] is provided.
    pub fn unstyled(spec: AlertSpec<'_>) -> Self {
        Self::from_palette(ThemePalette::default(), ThemeMode::Light, spec)
    }
}

// ============================================================================
// Tag
// ============================================================================

/// Immutable specification passed to [`super::WidgetTheme::tag_style`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TagSpec<'a> {
    /// Optional variant name (`"neutral"`, `"outline"`, `"primary"`, `"accent"`, `"success"`,
    /// `"warning"`, `"error"`, `"info"`, or M3 `"assist"`, `"filter"`, `"input"`, `"suggestion"`, `"elevated"`).
    pub variant: Option<&'a str>,
    /// Control size preset.
    pub size: ControlSize,
    /// Whether the tag body is clickable or selectable.
    pub interactive: bool,
    /// Whether full pill corner radius is requested.
    pub pill: bool,
}

/// Live interaction state of a [`crate::Tag`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TagState {
    /// Pointer is hovering the tag body.
    pub hovered: bool,
    /// Primary press is active on the tag body.
    pub pressed: bool,
    /// Keyboard focus-visible indicator is active on the tag body.
    pub focused: bool,
    /// Selectable tag is currently selected.
    pub selected: bool,
    /// Tag is disabled.
    pub disabled: bool,
    /// Pointer is hovering the close button.
    pub close_hovered: bool,
    /// Close button is pressed.
    pub close_pressed: bool,
    /// Close button has keyboard focus-visible.
    pub close_focused: bool,
}

/// Complete resolved visual style for a [`crate::Tag`] chip and its close button.
#[derive(Clone, Debug, PartialEq)]
pub struct TagStyle {
    /// Chip height.
    pub height: Length,
    /// Minimum width constraint.
    pub min_width: Length,
    /// Inner chip padding.
    pub padding: Edges<Pixels>,
    /// Spacing between icon, label, and close button.
    pub gap: Pixels,
    /// Corner radius.
    pub radius: Pixels,
    /// Container fill.
    pub bg: Fill,
    /// Border thickness.
    pub border_width: Pixels,
    /// Border stroke style.
    pub border_style: BorderStyle,
    /// Border fill.
    pub border_fill: Fill,
    /// Optional chip shadows.
    pub shadows: Rc<[BoxShadow]>,
    /// Whole-chip opacity.
    pub opacity: f32,
    /// Body focus-visible outline ring.
    pub focus_ring: FocusRingStyle,
    /// Label text color.
    pub label_color: Rgba,
    /// Label font size.
    pub label_size: Pixels,
    /// Label font weight.
    pub label_weight: u16,
    /// Leading icon extent.
    pub icon_size: Pixels,
    /// Leading icon tint.
    pub icon_color: Rgba,
    /// Close button extent.
    pub close_size: Pixels,
    /// Close button corner radius.
    pub close_radius: Pixels,
    /// Close button background fill.
    pub close_bg: Fill,
    /// Close button glyph tint.
    pub close_fg: Rgba,
    /// Close button focus-visible outline ring.
    pub close_focus_ring: FocusRingStyle,
}

impl TagStyle {
    /// Derives a default [`TagStyle`] from `palette` and `mode`.
    pub fn from_palette(
        palette: ThemePalette,
        mode: ThemeMode,
        spec: TagSpec<'_>,
        state: TagState,
    ) -> Self {
        let dark = mode.is_dark();
        let (height, pad_x, gap, font_size, icon_size, close_size) = match spec.size {
            ControlSize::Sm => (px(22.0), px(7.0), px(4.0), px(11.5), px(12.0), px(14.0)),
            ControlSize::Md => (px(26.0), px(9.0), px(5.0), px(12.5), px(13.0), px(16.0)),
            ControlSize::Lg => (px(32.0), px(12.0), px(6.0), px(14.0), px(15.0), px(18.0)),
        };

        let tint = |accent: Rgba| {
            let bg = color_mix(palette.surface, accent, if dark { 0.22 } else { 0.12 });
            let border = color_mix(palette.border, accent, 0.35);
            (bg, accent, border)
        };

        let (mut bg, mut fg, mut border) = match spec.variant {
            Some("outline") => (TRANSPARENT, palette.foreground, palette.border),
            Some("primary") => tint(palette.primary),
            Some("accent") => tint(palette.accent),
            Some("success") => tint(palette.success),
            Some("warning") => tint(palette.warning),
            Some("error") => tint(palette.error),
            Some("info") => tint(palette.primary),
            _ => (palette.surface_sunken, palette.foreground, palette.border),
        };

        if state.selected && !state.disabled {
            bg = palette.selection;
            fg = palette.on_selection;
            border = palette.primary;
        } else if spec.interactive && !state.disabled {
            if state.pressed {
                bg = color_mix(bg, palette.foreground, 0.12);
            } else if state.hovered {
                bg = color_mix(bg, palette.foreground, 0.06);
            }
        }

        let close_bg = if state.disabled {
            TRANSPARENT
        } else if state.close_pressed {
            color_with_alpha(fg, 0.18)
        } else if state.close_hovered {
            color_with_alpha(fg, 0.10)
        } else {
            TRANSPARENT
        };

        Self {
            height: height.into(),
            min_width: Length::Auto,
            padding: Edges {
                top: px(0.0),
                right: pad_x,
                bottom: px(0.0),
                left: pad_x,
            },
            gap,
            radius: if spec.pill { px(999.0) } else { px(6.0) },
            bg: Fill::Solid(bg),
            border_width: px(1.0),
            border_style: BorderStyle::Solid,
            border_fill: Fill::Solid(border),
            shadows: Rc::from([]),
            opacity: if state.disabled { 0.45 } else { 1.0 },
            focus_ring: if spec.interactive && state.focused && !state.disabled {
                FocusRingStyle::solid(palette.focus_ring, px(2.0), px(2.0))
            } else {
                FocusRingStyle::NONE
            },
            label_color: fg,
            label_size: font_size,
            label_weight: 500,
            icon_size,
            icon_color: fg,
            close_size,
            close_radius: if spec.pill { px(999.0) } else { px(4.0) },
            close_bg: Fill::Solid(close_bg),
            close_fg: fg,
            close_focus_ring: if state.close_focused && !state.disabled {
                FocusRingStyle::solid(palette.focus_ring, px(2.0), px(1.0))
            } else {
                FocusRingStyle::NONE
            },
        }
    }

    /// Minimal unstyled fallback used when no [`super::WidgetTheme`] is provided.
    pub fn unstyled(spec: TagSpec<'_>, state: TagState) -> Self {
        Self::from_palette(ThemePalette::default(), ThemeMode::Light, spec, state)
    }
}

// ============================================================================
// Badge
// ============================================================================

/// Immutable specification passed to [`super::WidgetTheme::badge_style`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BadgeSpec<'a> {
    /// Optional semantic variant (`"error"`, `"primary"`, `"accent"`, `"success"`, `"warning"`, `"info"`, `"neutral"`).
    pub variant: Option<&'a str>,
    /// Control size preset.
    pub size: ControlSize,
}

/// Complete resolved visual style for a [`crate::Badge`].
#[derive(Clone, Debug, PartialEq)]
pub struct BadgeStyle {
    /// Minimum width for count/text badges.
    pub min_width: Length,
    /// Height for count/text badges.
    pub height: Pixels,
    /// Diameter of `BadgeContent::Dot` badges.
    pub dot_size: Pixels,
    /// Horizontal padding for count/text badges.
    pub padding_x: Pixels,
    /// Corner radius.
    pub radius: Pixels,
    /// Badge fill.
    pub bg: Fill,
    /// Optional GPU/CPU optical backdrop effect painted behind badge content.
    pub backdrop: Option<SurfaceBackdrop>,
    /// Badge elevation shadows.
    pub shadows: Rc<[BoxShadow]>,
    /// Border thickness.
    pub border_width: Pixels,
    /// Border stroke style.
    pub border_style: BorderStyle,
    /// Border fill.
    pub border_fill: Fill,
    /// Label text color.
    pub label_color: Rgba,
    /// Label font size.
    pub font_size: Pixels,
    /// Label font weight.
    pub font_weight: u16,
}

impl BadgeStyle {
    /// Derives a default [`BadgeStyle`] from `palette`.
    pub fn from_palette(palette: ThemePalette, _mode: ThemeMode, spec: BadgeSpec<'_>) -> Self {
        let (min_w, height, dot_size, pad_x, font_size) = match spec.size {
            ControlSize::Sm => (px(16.0), px(16.0), px(7.0), px(4.0), px(10.0)),
            ControlSize::Md => (px(18.0), px(18.0), px(8.0), px(5.0), px(11.0)),
            ControlSize::Lg => (px(22.0), px(22.0), px(10.0), px(7.0), px(12.0)),
        };

        let (bg, fg) = match spec.variant {
            Some("primary") => (palette.primary, palette.on_primary),
            Some("accent") => (palette.accent, palette.on_accent),
            Some("success") => (palette.success, palette.on_primary),
            Some("warning") => (palette.warning, palette.on_primary),
            Some("info") => (palette.primary, palette.on_primary),
            Some("neutral") => (palette.surface_sunken, palette.foreground),
            _ => (palette.error, palette.on_error),
        };

        Self {
            min_width: min_w.into(),
            height,
            dot_size,
            padding_x: pad_x,
            radius: px(999.0),
            bg: Fill::Solid(bg),
            backdrop: None,
            shadows: Rc::from([]),
            border_width: px(0.0),
            border_style: BorderStyle::Solid,
            border_fill: Fill::Solid(TRANSPARENT),
            label_color: fg,
            font_size,
            font_weight: 600,
        }
    }

    /// Minimal unstyled fallback used when no [`super::WidgetTheme`] is provided.
    pub fn unstyled(spec: BadgeSpec<'_>) -> Self {
        Self::from_palette(ThemePalette::default(), ThemeMode::Light, spec)
    }
}

// ============================================================================
// RadioGroup
// ============================================================================

/// Immutable specification passed to [`super::WidgetTheme::radio_style`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RadioSpec<'a> {
    /// Optional variant name (for example `"invalid"` or custom).
    pub variant: Option<&'a str>,
    /// Control size preset.
    pub size: ControlSize,
}

/// Live interaction state of an individual option inside [`crate::RadioGroup`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RadioState {
    /// Option is currently selected.
    pub selected: bool,
    /// Pointer is hovering the option row.
    pub hovered: bool,
    /// Primary press is active on the option row.
    pub pressed: bool,
    /// Keyboard focus-visible indicator is active.
    pub focused: bool,
    /// Validation error state.
    pub invalid: bool,
    /// Option or group is disabled.
    pub disabled: bool,
}

/// Complete resolved visual style for a [`crate::RadioGroup`] option.
#[derive(Clone, Debug, PartialEq)]
pub struct RadioStyle {
    /// Gap between options in the radio group.
    pub group_gap: Pixels,
    /// Gap between indicator circle and option label.
    pub item_gap: Pixels,
    /// Vertical padding around each option row.
    pub item_padding_y: Pixels,
    /// Whole-option opacity.
    pub opacity: f32,
    /// Pointer cursor.
    pub cursor: Cursor,
    /// Outer indicator circle diameter.
    pub indicator_size: Pixels,
    /// Indicator corner radius (circle = `999px`).
    pub indicator_radius: Pixels,
    /// Indicator background fill.
    pub indicator_bg: Fill,
    /// Optional clear overhanging optical backdrop cap painted above the well and active dot.
    pub cap_backdrop: Option<SurfaceBackdrop>,
    /// Indicator border thickness.
    pub indicator_border_width: Pixels,
    /// Indicator border stroke style.
    pub indicator_border_style: BorderStyle,
    /// Indicator border color.
    pub indicator_border_color: Rgba,
    /// Indicator shadows.
    pub indicator_shadows: Rc<[BoxShadow]>,
    /// Focus-visible outline ring around the indicator.
    pub focus_ring: FocusRingStyle,
    /// Inner active dot diameter.
    pub dot_size: Pixels,
    /// Inner active dot fill.
    pub dot_bg: Fill,
    /// Label text color.
    pub label_color: Rgba,
    /// Label font size.
    pub label_size: Pixels,
    /// Label font weight.
    pub label_weight: u16,
    /// Optional state-layer / ink-ripple specification attached to the indicator.
    pub feedback: FeedbackSpec,
}

impl RadioStyle {
    /// Derives a default [`RadioStyle`] from `palette`.
    pub fn from_palette(
        palette: ThemePalette,
        _mode: ThemeMode,
        spec: RadioSpec<'_>,
        state: RadioState,
    ) -> Self {
        let (indicator_size, dot_size, label_size) = match spec.size {
            ControlSize::Sm => (px(16.0), px(7.0), px(12.5)),
            ControlSize::Md => (px(18.0), px(8.0), px(14.0)),
            ControlSize::Lg => (px(22.0), px(10.0), px(15.5)),
        };
        let accent = if state.invalid {
            palette.error
        } else {
            palette.primary
        };
        let (bg, border, dot) = if state.disabled {
            (
                palette.surface_sunken,
                palette.border,
                palette.foreground_disabled,
            )
        } else if state.selected {
            (palette.surface, accent, accent)
        } else {
            let border = if state.invalid {
                palette.error
            } else if state.hovered {
                palette.border_strong
            } else {
                palette.border
            };
            (palette.surface, border, accent)
        };

        Self {
            group_gap: px(10.0),
            item_gap: px(8.0),
            item_padding_y: px(2.0),
            opacity: if state.disabled { 0.50 } else { 1.0 },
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
            indicator_shadows: Rc::from([]),
            focus_ring: if state.focused && !state.disabled {
                FocusRingStyle::solid(accent, px(2.0), px(2.0))
            } else {
                FocusRingStyle::NONE
            },
            dot_size,
            dot_bg: Fill::Solid(dot),
            label_color: if state.disabled {
                palette.foreground_disabled
            } else {
                palette.foreground
            },
            label_size,
            label_weight: 400,
            feedback: FeedbackSpec::default(),
        }
    }

    /// Minimal unstyled fallback used when no [`super::WidgetTheme`] is provided.
    pub fn unstyled(spec: RadioSpec<'_>, state: RadioState) -> Self {
        Self::from_palette(ThemePalette::default(), ThemeMode::Light, spec, state)
    }
}

// ============================================================================
// Slider
// ============================================================================

/// Immutable specification passed to [`super::WidgetTheme::slider_style`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SliderSpec<'a> {
    /// Optional variant name (for example `"invalid"` or custom).
    pub variant: Option<&'a str>,
    /// Control size preset.
    pub size: ControlSize,
    /// Whether the slider renders in wavy scrubber mode.
    pub wavy: bool,
}

/// Live interaction state of a [`crate::Slider`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SliderState {
    /// Pointer is hovering the slider.
    pub hovered: bool,
    /// Pointer is dragging or pressing the slider.
    pub pressed: bool,
    /// Keyboard focus-visible indicator is active.
    pub focused: bool,
    /// Validation error state.
    pub invalid: bool,
    /// Slider is disabled.
    pub disabled: bool,
}

/// Complete resolved visual style for a [`crate::Slider`].
#[derive(Clone, Debug, PartialEq)]
pub struct SliderStyle {
    /// Preferred slider width.
    pub width: Length,
    /// Preferred slider height.
    pub height: Length,
    /// Whole-slider opacity.
    pub opacity: f32,
    /// Track thickness.
    pub track_height: Pixels,
    /// Track corner radius.
    pub track_radius: Pixels,
    /// Inactive track fill.
    pub track_bg: Fill,
    /// Gap on each side of the thumb when splitting active and inactive track segments
    /// (`px(0.0)` renders a continuous track behind the active fill).
    pub track_gap: Pixels,
    /// Draws an end-stop indicator dot on the inactive track segment when `track_gap > px(0.0)`.
    pub track_end_dot: bool,
    /// Keeps the track full-width and clamps the resting thumb flush inside both ends; near the
    /// ends only the inner fill continues moving.
    pub inset_thumb: bool,
    /// Active progress fill.
    pub fill_bg: Fill,
    /// Thumb handle width.
    pub thumb_width: Pixels,
    /// Thumb handle height.
    pub thumb_height: Pixels,
    /// Thumb corner radius.
    pub thumb_radius: Pixels,
    /// Thumb fill.
    pub thumb_bg: Fill,
    /// Optional GPU/CPU optical backdrop effect painted behind the slider thumb.
    pub thumb_backdrop: Option<SurfaceBackdrop>,
    /// Optional spring-animated clear glass lens painted while pressing or dragging the slider.
    pub thumb_lens_backdrop: Option<SurfaceBackdrop>,
    /// Thumb border width.
    pub thumb_border_width: Pixels,
    /// Thumb border color.
    pub thumb_border_color: Rgba,
    /// Thumb shadows.
    pub thumb_shadows: Rc<[BoxShadow]>,
    /// Optional focus-visible halo color around the thumb.
    pub focus_ring_color: Option<Rgba>,
    /// Pointer cursor.
    pub cursor: Cursor,
}

impl SliderStyle {
    /// Derives a default [`SliderStyle`] from `palette`.
    pub fn from_palette(
        palette: ThemePalette,
        _mode: ThemeMode,
        spec: SliderSpec<'_>,
        state: SliderState,
    ) -> Self {
        let (height, track_h, thumb_d) = match spec.size {
            ControlSize::Sm => (px(28.0), px(4.0), px(16.0)),
            ControlSize::Md => (px(36.0), px(6.0), px(20.0)),
            ControlSize::Lg => (px(44.0), px(8.0), px(24.0)),
        };
        let accent = if state.invalid {
            palette.error
        } else {
            palette.primary
        };
        Self {
            width: percent(100.0),
            height: height.into(),
            opacity: if state.disabled { 0.45 } else { 1.0 },
            track_height: track_h,
            track_radius: px(999.0),
            track_bg: Fill::Solid(palette.border),
            track_gap: px(0.0),
            track_end_dot: false,
            inset_thumb: false,
            fill_bg: Fill::Solid(if state.disabled {
                palette.foreground_disabled
            } else {
                accent
            }),
            thumb_width: thumb_d,
            thumb_height: thumb_d,
            thumb_radius: px(999.0),
            thumb_bg: Fill::Solid(palette.surface),
            thumb_backdrop: None,
            thumb_lens_backdrop: None,
            thumb_border_width: px(2.0),
            thumb_border_color: if state.disabled {
                palette.foreground_disabled
            } else {
                accent
            },
            thumb_shadows: Rc::from([]),
            focus_ring_color: (state.focused && !state.disabled).then_some(accent),
            cursor: if state.disabled {
                Cursor::NotAllowed
            } else if state.pressed {
                Cursor::Grabbing
            } else {
                Cursor::Pointer
            },
        }
    }

    /// Minimal unstyled fallback used when no [`super::WidgetTheme`] is provided.
    pub fn unstyled(spec: SliderSpec<'_>, state: SliderState) -> Self {
        Self::from_palette(ThemePalette::default(), ThemeMode::Light, spec, state)
    }
}

// ============================================================================
// Progress
// ============================================================================

/// Immutable specification passed to [`super::WidgetTheme::progress_style`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProgressSpec<'a> {
    /// Optional semantic variant (`"success"`, `"warning"`, `"error"`, `"info"`, `"accent"`, or custom).
    pub variant: Option<&'a str>,
    /// Control size preset.
    pub size: ControlSize,
    /// Visual shape (`Bar`, `Ring`, `Wavy`, `WavyRing`).
    pub shape: ProgressShape,
}

/// Live state of a [`crate::Progress`] indicator.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProgressState {
    /// `true` when progress has no determinate numeric value.
    pub indeterminate: bool,
}

/// Complete resolved visual style for a [`crate::Progress`] bar or ring.
#[derive(Clone, Debug, PartialEq)]
pub struct ProgressStyle {
    /// Graphic box width.
    pub graphic_width: Length,
    /// Graphic box height.
    pub graphic_height: Length,
    /// Gap between bar and percentage label.
    pub gap: Pixels,
    /// Whole-control opacity.
    pub opacity: f32,
    /// Stroke or bar thickness.
    pub thickness: Pixels,
    /// Track corner radius.
    pub track_radius: Pixels,
    /// Track fill (used for linear bars).
    pub track_fill: Fill,
    /// Clear gap inserted between active fill and inactive track on split-track/wavy bars (`0px` disables gap).
    pub track_gap: Pixels,
    /// Whether determinate wavy bars draw an end-stop dot at the inactive track tail.
    pub track_end_dot: bool,
    /// Track solid color (used for ring/wavy strokes).
    pub track_color: Rgba,
    /// Active fill (used for linear bars).
    pub fill_fill: Fill,
    /// Active solid color (used for ring/wavy strokes).
    pub fill_color: Rgba,
    /// Optional percentage label color.
    pub label_color: Rgba,
    /// Optional percentage label font size.
    pub label_size: Pixels,
    /// Optional percentage label font weight.
    pub label_weight: u16,
}

impl ProgressStyle {
    /// Derives a default [`ProgressStyle`] from `palette`.
    pub fn from_palette(
        palette: ThemePalette,
        _mode: ThemeMode,
        spec: ProgressSpec<'_>,
        _state: ProgressState,
    ) -> Self {
        let is_ring = matches!(spec.shape, ProgressShape::Ring | ProgressShape::WavyRing);
        let is_wavy = spec.shape == ProgressShape::Wavy;

        let (graphic_width, graphic_height, thickness, label_size) = if is_ring {
            match spec.size {
                ControlSize::Sm => (px(36.0).into(), px(36.0).into(), px(4.0), px(10.5)),
                ControlSize::Md => (px(52.0).into(), px(52.0).into(), px(5.0), px(12.5)),
                ControlSize::Lg => (px(68.0).into(), px(68.0).into(), px(6.0), px(14.5)),
            }
        } else {
            let (h, thick, lbl) = match spec.size {
                ControlSize::Sm => (px(if is_wavy { 12.0 } else { 6.0 }), px(4.0), px(11.5)),
                ControlSize::Md => (px(if is_wavy { 16.0 } else { 8.0 }), px(6.0), px(12.5)),
                ControlSize::Lg => (px(if is_wavy { 20.0 } else { 12.0 }), px(8.0), px(14.0)),
            };
            (percent(100.0), h.into(), thick, lbl)
        };

        let fill_color = match spec.variant {
            Some("success") => palette.success,
            Some("warning") => palette.warning,
            Some("error") => palette.error,
            Some("accent") => palette.accent,
            _ => palette.primary,
        };
        let track_color = palette.border;

        Self {
            graphic_width,
            graphic_height,
            gap: px(10.0),
            opacity: 1.0,
            thickness,
            track_radius: px(999.0),
            track_fill: Fill::Solid(track_color),
            track_gap: if is_wavy { px(6.0) } else { px(0.0) },
            track_end_dot: is_wavy,
            track_color,
            fill_fill: Fill::Solid(fill_color),
            fill_color,
            label_color: palette.foreground_secondary,
            label_size,
            label_weight: 500,
        }
    }

    /// Minimal unstyled fallback used when no [`super::WidgetTheme`] is provided.
    pub fn unstyled(spec: ProgressSpec<'_>, state: ProgressState) -> Self {
        Self::from_palette(ThemePalette::default(), ThemeMode::Light, spec, state)
    }
}

// ============================================================================
// Tabs
// ============================================================================

/// Immutable specification passed to [`super::WidgetTheme::tabs_style`] and [`super::WidgetTheme::tab_item_style`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TabsSpec<'a> {
    /// Optional variant name (`"underline"`, `"pill"`, or custom).
    pub variant: Option<&'a str>,
    /// Control size preset.
    pub size: ControlSize,
}

/// Live interaction state of a single tab trigger inside [`crate::Tabs`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TabItemState {
    /// Tab is currently selected.
    pub selected: bool,
    /// Pointer is hovering the tab trigger.
    pub hovered: bool,
    /// Tab trigger is pressed.
    pub pressed: bool,
    /// Tab trigger displays keyboard focus-visible indicator.
    pub focused: bool,
    /// Tab trigger is disabled.
    pub disabled: bool,
}

/// Chrome styles for [`crate::Tabs`] (root spacing, tab list divider, and content panel).
#[derive(Clone, Debug, PartialEq)]
pub struct TabsStyle {
    /// Vertical gap between tab bar and content panel.
    pub root_gap: Pixels,
    /// Horizontal gap between adjacent tab triggers.
    pub list_gap: Pixels,
    /// Bottom hairline divider color under the tab list.
    pub list_divider: Rgba,
    /// Inner padding of each tab panel.
    pub panel_padding: Pixels,
    /// Corner radius of each tab panel.
    pub panel_radius: Pixels,
    /// Background fill of each tab panel.
    pub panel_bg: Fill,
    /// Border thickness of each tab panel.
    pub panel_border_width: Pixels,
    /// Border stroke style of each tab panel.
    pub panel_border_style: BorderStyle,
    /// Border color of each tab panel.
    pub panel_border_color: Rgba,
    /// Default text color inside tab panels.
    pub panel_fg: Rgba,
    /// Default font size inside tab panels.
    pub panel_font_size: Pixels,
    /// List padding horizontal inside the optional glass/pill capsule.
    pub list_padding_x: Pixels,
    /// List padding vertical inside the optional glass/pill capsule.
    pub list_padding_y: Pixels,
    /// Corner radius of the tab list container.
    pub list_radius: Pixels,
    /// Optional background fill of the tab list container.
    pub list_bg: Fill,
    /// Optional elevation shadows under the tab list container.
    pub list_shadows: Rc<[BoxShadow]>,
    /// Optional backdrop effect under the tab list container.
    pub list_backdrop: Option<SurfaceBackdrop>,
    /// Whether to render a spring-animated floating capsule indicator behind the active tab.
    pub sliding_indicator: bool,
    /// Fill for the active pill indicator when `sliding_indicator` is enabled.
    pub indicator_bg: Fill,
    /// Corner radius for the active pill indicator when `sliding_indicator` is enabled.
    pub indicator_radius: Pixels,
    /// Shadows for the active pill indicator when `sliding_indicator` is enabled.
    pub indicator_shadows: Rc<[BoxShadow]>,
    /// Optional optical lens backdrop rendered inside the sliding pill indicator.
    pub indicator_lens_backdrop: Option<SurfaceBackdrop>,
}

impl TabsStyle {
    /// Derives default [`TabsStyle`] chrome from `palette`.
    pub fn from_palette(palette: ThemePalette, _mode: ThemeMode, _spec: TabsSpec<'_>) -> Self {
        Self {
            root_gap: px(12.0),
            list_gap: px(4.0),
            list_divider: palette.divider,
            panel_padding: px(16.0),
            panel_radius: px(8.0),
            panel_bg: Fill::Solid(palette.surface),
            panel_border_width: px(1.0),
            panel_border_style: BorderStyle::Solid,
            panel_border_color: palette.divider,
            panel_fg: palette.foreground,
            panel_font_size: px(14.0),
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

    /// Minimal unstyled fallback used when no [`super::WidgetTheme`] is provided.
    pub fn unstyled(spec: TabsSpec<'_>) -> Self {
        Self::from_palette(ThemePalette::default(), ThemeMode::Light, spec)
    }
}

/// Resolved visual style for an individual [`crate::Tab`] trigger.
#[derive(Clone, Debug, PartialEq)]
pub struct TabItemStyle {
    /// Trigger height.
    pub height: Length,
    /// Horizontal padding inside the trigger.
    pub padding_x: Pixels,
    /// Gap between icon and label.
    pub gap: Pixels,
    /// Trigger corner radius.
    pub radius: Pixels,
    /// Trigger fill.
    pub bg: Fill,
    /// Label text color.
    pub fg: Rgba,
    /// Label font size.
    pub font_size: Pixels,
    /// Label font weight.
    pub font_weight: u16,
    /// Leading icon extent.
    pub icon_size: Pixels,
    /// Leading icon color.
    pub icon_color: Rgba,
    /// Active underline indicator height (`0px` hides underline).
    pub indicator_height: Pixels,
    /// Active underline indicator color.
    pub indicator_color: Rgba,
    /// Active underline indicator corner radius.
    pub indicator_radius: Pixels,
    /// Trigger opacity.
    pub opacity: f32,
    /// Keyboard focus-visible outline ring.
    pub focus_ring: FocusRingStyle,
    /// Pointer cursor.
    pub cursor: Cursor,
    /// Optional state-layer / ink-ripple specification.
    pub feedback: FeedbackSpec,
}

impl TabItemStyle {
    /// Derives default [`TabItemStyle`] from `palette`.
    pub fn from_palette(
        palette: ThemePalette,
        _mode: ThemeMode,
        spec: TabsSpec<'_>,
        state: TabItemState,
    ) -> Self {
        let (height, pad_x, font_size, icon_size) = match spec.size {
            ControlSize::Sm => (px(32.0), px(10.0), px(12.5), px(14.0)),
            ControlSize::Md => (px(38.0), px(14.0), px(14.0), px(16.0)),
            ControlSize::Lg => (px(44.0), px(18.0), px(15.0), px(18.0)),
        };
        let is_pill = spec.variant == Some("pill");
        let (bg, fg, weight) = if state.disabled {
            (TRANSPARENT, palette.foreground_disabled, 500)
        } else if state.selected {
            if is_pill {
                (palette.selection, palette.on_selection, 600)
            } else {
                (TRANSPARENT, palette.primary, 600)
            }
        } else if state.pressed {
            (
                color_with_alpha(palette.foreground, 0.08),
                palette.foreground,
                500,
            )
        } else if state.hovered {
            (
                color_with_alpha(palette.foreground, 0.04),
                palette.foreground,
                500,
            )
        } else {
            (TRANSPARENT, palette.foreground_secondary, 500)
        };

        Self {
            height: height.into(),
            padding_x: pad_x,
            gap: px(6.0),
            radius: if is_pill { px(999.0) } else { px(6.0) },
            bg: Fill::Solid(bg),
            fg,
            font_size,
            font_weight: weight,
            icon_size,
            icon_color: fg,
            indicator_height: if !is_pill { px(2.0) } else { px(0.0) },
            indicator_color: if !is_pill && state.selected {
                palette.primary
            } else {
                TRANSPARENT
            },
            indicator_radius: px(2.0),
            opacity: if state.disabled { 0.45 } else { 1.0 },
            focus_ring: if state.focused && !state.disabled {
                FocusRingStyle::solid(palette.focus_ring, px(2.0), px(2.0))
            } else {
                FocusRingStyle::NONE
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
    pub fn unstyled(spec: TabsSpec<'_>, state: TabItemState) -> Self {
        Self::from_palette(ThemePalette::default(), ThemeMode::Light, spec, state)
    }
}

// ============================================================================
// Segmented
// ============================================================================

/// Immutable specification passed to [`super::WidgetTheme::segmented_style`] and
/// [`super::WidgetTheme::segment_item_style`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SegmentedSpec<'a> {
    /// Optional variant name.
    pub variant: Option<&'a str>,
    /// Control size preset.
    pub size: ControlSize,
    /// Whether the control stretches to `100%` of its container width.
    pub full_width: bool,
}

/// Live interaction state of one segment inside [`crate::Segmented`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SegmentState {
    /// Segment is currently selected.
    pub selected: bool,
    /// Pointer is hovering the segment.
    pub hovered: bool,
    /// Segment is pressed.
    pub pressed: bool,
    /// Keyboard focus-visible indicator is active.
    pub focused: bool,
    /// Segment or control is disabled.
    pub disabled: bool,
    /// Whether this segment is the first item in the row.
    pub is_first: bool,
    /// Whether this segment is the last item in the row.
    pub is_last: bool,
}

/// Track and sliding indicator visual style for [`crate::Segmented`].
#[derive(Clone, Debug, PartialEq)]
pub struct SegmentedStyle {
    /// Preferred outer width.
    pub width: Length,
    /// Preferred outer height.
    pub height: Length,
    /// Horizontal inner track padding.
    pub padding_x: Pixels,
    /// Vertical inner track padding.
    pub padding_y: Pixels,
    /// Outer track corner radius.
    pub radius: Pixels,
    /// Track fill.
    pub bg: Fill,
    /// Optional GPU/CPU optical backdrop effect painted behind the segmented track.
    pub backdrop: Option<SurfaceBackdrop>,
    /// Outer track border thickness.
    pub border_width: Pixels,
    /// Outer track border stroke style.
    pub border_style: BorderStyle,
    /// Outer track border color.
    pub border_color: Rgba,
    /// Internal hairline divider width between segments (`0px` hides dividers).
    pub divider_width: Pixels,
    /// Whole-control opacity.
    pub opacity: f32,
    /// Active sliding indicator fill.
    pub indicator_bg: Fill,
    /// Optional GPU/CPU optical backdrop effect painted inside the sliding indicator.
    pub indicator_backdrop: Option<SurfaceBackdrop>,
    /// Optional spring-animated clear glass lens painted above segment labels while pressing,
    /// dragging, or gliding across options.
    pub indicator_lens_backdrop: Option<SurfaceBackdrop>,
    /// Active sliding indicator corner radius (`0px` uses pill track clips).
    pub indicator_radius: Pixels,
    /// Active sliding indicator shadows.
    pub indicator_shadows: Rc<[BoxShadow]>,
    /// Whether the active indicator slides across slots (`true` for floating pill tracks,
    /// `false` when segments highlight in-place via [`SegmentItemStyle::bg`]).
    pub sliding_indicator: bool,
}

impl SegmentedStyle {
    /// Derives default [`SegmentedStyle`] from `palette`.
    pub fn from_palette(
        palette: ThemePalette,
        _mode: ThemeMode,
        spec: SegmentedSpec<'_>,
        disabled: bool,
    ) -> Self {
        let height = match spec.size {
            ControlSize::Sm => px(30.0),
            ControlSize::Md => px(36.0),
            ControlSize::Lg => px(42.0),
        };
        Self {
            width: if spec.full_width {
                percent(100.0)
            } else {
                px(300.0).into()
            },
            height: height.into(),
            padding_x: px(3.0),
            padding_y: px(3.0),
            radius: px(8.0),
            bg: Fill::Solid(palette.surface_sunken),
            backdrop: None,
            border_width: px(1.0),
            border_style: BorderStyle::Solid,
            border_color: palette.border,
            divider_width: px(0.0),
            opacity: if disabled { 0.50 } else { 1.0 },
            indicator_bg: Fill::Solid(palette.surface),
            indicator_backdrop: None,
            indicator_lens_backdrop: None,
            indicator_radius: px(6.0),
            indicator_shadows: Rc::from([]),
            sliding_indicator: true,
        }
    }

    /// Minimal unstyled fallback used when no [`super::WidgetTheme`] is provided.
    pub fn unstyled(spec: SegmentedSpec<'_>, disabled: bool) -> Self {
        Self::from_palette(ThemePalette::default(), ThemeMode::Light, spec, disabled)
    }
}

/// Visual style for an individual item inside [`crate::Segmented`].
#[derive(Clone, Debug, PartialEq)]
pub struct SegmentItemStyle {
    /// Horizontal padding inside the segment.
    pub padding_x: Pixels,
    /// Gap between icon and label.
    pub gap: Pixels,
    /// Segment corner radii.
    pub radius: Corners<Pixels>,
    /// Segment overlay background color.
    pub bg: Rgba,
    /// Label text color.
    pub fg: Rgba,
    /// Label font size.
    pub font_size: Pixels,
    /// Label font weight.
    pub font_weight: u16,
    /// Optional icon extent.
    pub icon_size: Pixels,
    /// Optional icon color.
    pub icon_color: Rgba,
    /// Focus-visible outline ring.
    pub focus_ring: FocusRingStyle,
    /// Pointer cursor.
    pub cursor: Cursor,
    /// Optional state-layer / ink-ripple specification.
    pub feedback: FeedbackSpec,
}

impl SegmentItemStyle {
    /// Derives default [`SegmentItemStyle`] from `palette`.
    pub fn from_palette(
        palette: ThemePalette,
        _mode: ThemeMode,
        spec: SegmentedSpec<'_>,
        state: SegmentState,
    ) -> Self {
        let (pad_x, font_size, icon_size) = match spec.size {
            ControlSize::Sm => (px(8.0), px(12.5), px(14.0)),
            ControlSize::Md => (px(12.0), px(13.5), px(15.0)),
            ControlSize::Lg => (px(16.0), px(14.5), px(16.0)),
        };
        let fg = if state.disabled {
            palette.foreground_disabled
        } else if state.selected || state.hovered {
            palette.foreground
        } else {
            palette.foreground_secondary
        };
        let bg = if !state.disabled && !state.selected && state.hovered {
            color_with_alpha(palette.foreground, 0.04)
        } else {
            TRANSPARENT
        };
        Self {
            padding_x: pad_x,
            gap: px(6.0),
            radius: Corners::all(px(6.0)),
            bg,
            fg,
            font_size,
            font_weight: if state.selected { 600 } else { 500 },
            icon_size,
            icon_color: fg,
            focus_ring: if state.focused && !state.disabled {
                FocusRingStyle::solid(palette.focus_ring, px(2.0), px(1.0))
            } else {
                FocusRingStyle::NONE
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
    pub fn unstyled(spec: SegmentedSpec<'_>, state: SegmentState) -> Self {
        Self::from_palette(ThemePalette::default(), ThemeMode::Light, spec, state)
    }
}

// ============================================================================
// ButtonGroup & SplitButton
// ============================================================================

/// Positional slot of a segment within a connected [`crate::ButtonGroup`] or [`crate::SplitButton`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonGroupSlot {
    /// Standalone single segment.
    Single,
    /// Leading segment of a multi-item row.
    First,
    /// Interior segment of a multi-item row.
    Middle,
    /// Trailing segment of a multi-item row.
    Last,
}

/// Immutable specification passed to [`super::WidgetTheme::button_group_item_style`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ButtonGroupSpec<'a> {
    /// Optional button variant (e.g. `"primary"`, `"secondary"`, `"filled"`, `"tonal"`).
    pub variant: Option<&'a str>,
    /// Control size preset.
    pub size: ControlSize,
    /// `true` for [`crate::ButtonGroup`] segments, `false` for [`crate::SplitButton`] halves.
    pub connected_group: bool,
    /// Position of this segment within the row.
    pub slot: ButtonGroupSlot,
}

/// Live interaction state of one segment inside [`crate::ButtonGroup`] or [`crate::SplitButton`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ButtonGroupState {
    /// Segment is selected (or split menu is open).
    pub selected: bool,
    /// Pointer is hovering the segment.
    pub hovered: bool,
    /// Segment is pressed.
    pub pressed: bool,
    /// Keyboard focus-visible indicator is active.
    pub focused: bool,
    /// Segment is disabled.
    pub disabled: bool,
}

/// Container-level chrome for [`crate::ButtonGroup`] and [`crate::SplitButton`].
#[derive(Clone, Debug, PartialEq)]
pub struct ButtonGroupChrome {
    /// Gap between adjacent segments (`0px` for flush joined groups, `2px` for M3 expressive).
    pub gap: Pixels,
    /// Inner container padding around the group row.
    pub padding: Edges<Pixels>,
    /// Outer container corner radius.
    pub radius: Pixels,
    /// Outer container background fill.
    pub bg: Fill,
    /// Outer container shadows.
    pub shadows: Rc<[BoxShadow]>,
    /// Optional shared GPU/CPU optical backdrop effect painted behind the unified group body.
    pub backdrop: Option<SurfaceBackdrop>,
    /// Optional vertical hairline height rendered between adjacent segments (`0px` disables).
    pub separator_height: Pixels,
    /// Color of the vertical hairline separator between segments.
    pub separator_color: Rgba,
    /// Divider line thickness between split-button primary and dropdown halves.
    pub divider_width: Pixels,
    /// Divider line color.
    pub divider_color: Rgba,
}

impl ButtonGroupChrome {
    /// Derives default flush-joined chrome from `palette`.
    pub fn from_palette(palette: ThemePalette) -> Self {
        Self {
            gap: px(0.0),
            padding: Edges::all(px(0.0)),
            radius: px(0.0),
            bg: Fill::Solid(TRANSPARENT),
            shadows: Rc::from([]),
            backdrop: None,
            separator_height: px(0.0),
            separator_color: TRANSPARENT,
            divider_width: px(1.0),
            divider_color: color_with_alpha(palette.on_primary, 0.28),
        }
    }

    /// Minimal unstyled fallback used when no [`super::WidgetTheme`] is provided.
    pub fn unstyled() -> Self {
        Self::from_palette(ThemePalette::default())
    }
}

/// Resolved visual style for one segment of a [`crate::ButtonGroup`] or [`crate::SplitButton`].
#[derive(Clone, Debug, PartialEq)]
pub struct ButtonGroupItemStyle {
    /// Segment height.
    pub height: Pixels,
    /// Fixed width for the split-button dropdown chevron trigger.
    pub trigger_width: Pixels,
    /// Horizontal content padding.
    pub padding_x: Pixels,
    /// Gap between icon and label.
    pub gap: Pixels,
    /// Segment fill.
    pub bg: Fill,
    /// Label & icon foreground color.
    pub fg: Rgba,
    /// Label font size.
    pub font_size: Pixels,
    /// Label font weight.
    pub font_weight: u16,
    /// Border thickness.
    pub border_width: Pixels,
    /// Border stroke style.
    pub border_style: BorderStyle,
    /// Border color.
    pub border_color: Rgba,
    /// Segment shadows.
    pub shadows: Rc<[BoxShadow]>,
    /// Segment opacity.
    pub opacity: f32,
    /// Focus-visible outline ring.
    pub focus_ring: FocusRingStyle,
    /// Corner radii (outer vs inner corners).
    pub radius: Corners<Pixels>,
    /// Negative left margin to collapse adjacent 1px borders (`0px` when `gap > 0`).
    pub collapse_offset: Pixels,
    /// Stacking z-index so selected/focused/hovered borders paint cleanly above neighbors.
    pub z_index: i32,
    /// Whether to draw an internal hairline divider on the leading edge of a split trigger.
    pub show_inner_divider: bool,
    /// Internal hairline divider thickness.
    pub divider_width: Pixels,
    /// Internal hairline divider color.
    pub divider_color: Rgba,
    /// Optional state-layer / ink-ripple specification.
    pub feedback: FeedbackSpec,
    /// Optional custom corner-radius transition (e.g. M3 Expressive spring morph).
    pub shape_transition: Option<Transition>,
}

impl ButtonGroupItemStyle {
    /// Derives default flush-joined segment style from `palette`.
    pub fn from_palette(
        palette: ThemePalette,
        _mode: ThemeMode,
        spec: ButtonGroupSpec<'_>,
        state: ButtonGroupState,
    ) -> Self {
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
            (
                palette.surface_sunken,
                palette.foreground_disabled,
                px(1.0),
                palette.border,
            )
        } else if is_primary || (spec.connected_group && state.selected) {
            let base = if is_destructive {
                palette.error
            } else {
                palette.primary
            };
            let bg = if state.pressed {
                color_mix(base, palette.foreground, 0.14)
            } else if state.hovered {
                color_mix(base, palette.surface, 0.10)
            } else {
                base
            };
            let fg = if is_destructive {
                palette.on_error
            } else {
                palette.on_primary
            };
            if spec.connected_group {
                (bg, fg, px(1.0), bg)
            } else {
                (bg, fg, px(1.0), TRANSPARENT)
            }
        } else {
            let bg = if state.pressed {
                color_mix(palette.surface, palette.foreground, 0.08)
            } else if state.hovered {
                palette.surface_sunken
            } else {
                palette.surface
            };
            (bg, palette.foreground, px(1.0), palette.border)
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

        Self {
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
            shadows: Rc::from([]),
            opacity: if state.disabled { 0.45 } else { 1.0 },
            focus_ring: if state.focused && !state.disabled {
                FocusRingStyle::solid(palette.focus_ring, px(2.0), px(2.0))
            } else {
                FocusRingStyle::NONE
            },
            radius,
            collapse_offset,
            z_index,
            show_inner_divider,
            divider_width: px(1.0),
            divider_color: color_with_alpha(palette.on_primary, 0.28),
            feedback: FeedbackSpec::default(),
            shape_transition: None,
        }
    }

    /// Minimal unstyled fallback used when no [`super::WidgetTheme`] is provided.
    pub fn unstyled(spec: ButtonGroupSpec<'_>, state: ButtonGroupState) -> Self {
        Self::from_palette(ThemePalette::default(), ThemeMode::Light, spec, state)
    }
}

// ============================================================================
// AppBar
// ============================================================================

/// Immutable specification passed to [`super::WidgetTheme::app_bar_style`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AppBarSpec<'a> {
    /// Optional custom variant name.
    pub variant: Option<&'a str>,
}

/// Live state of a [`crate::AppBar`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AppBarState {
    /// Whether content beneath the app bar is scrolled.
    pub scrolled: bool,
}

/// Resolved visual style for a [`crate::AppBar`].
#[derive(Clone, Debug, PartialEq)]
pub struct AppBarStyle {
    /// Bar height (excluding optional safe-area top inset).
    pub height: Pixels,
    /// Horizontal content padding.
    pub padding_x: Pixels,
    /// Gap between leading slot, title, and actions.
    pub gap: Pixels,
    /// Corner radius.
    pub radius: Pixels,
    /// Bar fill.
    pub bg: Fill,
    /// Optional GPU/CPU optical backdrop effect painted behind bar content.
    pub backdrop: Option<SurfaceBackdrop>,
    /// Inherited foreground color.
    pub fg: Rgba,
    /// Border thickness.
    pub border_width: Pixels,
    /// Border color.
    pub border_color: Rgba,
    /// Elevation shadows.
    pub shadows: Rc<[BoxShadow]>,
    /// Title text color.
    pub title_color: Rgba,
    /// Title font size.
    pub title_size: Pixels,
    /// Title font weight.
    pub title_weight: u16,
}

impl AppBarStyle {
    /// Derives default [`AppBarStyle`] from `palette`.
    pub fn from_palette(
        palette: ThemePalette,
        _mode: ThemeMode,
        _spec: AppBarSpec<'_>,
        state: AppBarState,
    ) -> Self {
        Self {
            height: px(52.0),
            padding_x: px(14.0),
            gap: px(12.0),
            radius: px(12.0),
            bg: Fill::Solid(if state.scrolled {
                palette.surface_raised
            } else {
                palette.surface
            }),
            backdrop: None,
            fg: palette.foreground,
            border_width: px(1.0),
            border_color: palette.border,
            shadows: Rc::from([]),
            title_color: palette.foreground,
            title_size: px(16.0),
            title_weight: 600,
        }
    }

    /// Minimal unstyled fallback used when no [`super::WidgetTheme`] is provided.
    pub fn unstyled(spec: AppBarSpec<'_>, state: AppBarState) -> Self {
        Self::from_palette(ThemePalette::default(), ThemeMode::Light, spec, state)
    }
}

// ============================================================================
// NavigationBar / NavigationRail / FloatingToolbar
// ============================================================================

/// Shared live interaction state for items in [`crate::NavigationBar`],
/// [`crate::NavigationRail`], and [`crate::FloatingToolbar`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NavigationItemState {
    /// Item is currently selected/active.
    pub selected: bool,
    /// Pointer is hovering the item.
    pub hovered: bool,
    /// Item is pressed.
    pub pressed: bool,
    /// Item displays keyboard focus-visible indicator.
    pub focused: bool,
    /// Item is disabled.
    pub disabled: bool,
}

/// Container style for [`crate::NavigationBar`].
#[derive(Clone, Debug, PartialEq)]
pub struct NavigationBarStyle {
    /// Bar height (excluding optional safe-area bottom inset).
    pub height: Pixels,
    /// Horizontal padding.
    pub padding_x: Pixels,
    /// Vertical padding around destination items.
    pub padding_y: Pixels,
    /// Gap between destination items.
    pub gap: Pixels,
    /// Outer corner radius.
    pub radius: Pixels,
    /// Container fill.
    pub bg: Fill,
    /// Optional GPU/CPU optical backdrop effect painted behind the navigation bar.
    pub backdrop: Option<SurfaceBackdrop>,
    /// Border thickness.
    pub border_width: Pixels,
    /// Border color.
    pub border_color: Rgba,
    /// Whether the active item highlight slides across destinations behind labels.
    pub sliding_indicator: bool,
    /// Fill of the sliding active pill when [`Self::sliding_indicator`] is `true`.
    pub indicator_bg: Fill,
    /// Corner radius of the sliding active pill.
    pub indicator_radius: Pixels,
    /// Shadows painted around the sliding active pill.
    pub indicator_shadows: Rc<[BoxShadow]>,
    /// Optional optical lens painted *above* icons/labels while pressing, dragging, or sliding.
    pub indicator_lens_backdrop: Option<SurfaceBackdrop>,
}

impl NavigationBarStyle {
    /// Derives default [`NavigationBarStyle`] from `palette`.
    pub fn from_palette(palette: ThemePalette) -> Self {
        Self {
            height: px(60.0),
            padding_x: px(8.0),
            padding_y: px(0.0),
            gap: px(4.0),
            radius: px(12.0),
            bg: Fill::Solid(palette.surface),
            backdrop: None,
            border_width: px(1.0),
            border_color: palette.border,
            sliding_indicator: false,
            indicator_bg: Fill::Solid(Rgba::new(0, 0, 0, 0)),
            indicator_radius: px(999.0),
            indicator_shadows: Rc::from([]),
            indicator_lens_backdrop: None,
        }
    }

    /// Minimal unstyled fallback used when no [`super::WidgetTheme`] is provided.
    pub fn unstyled() -> Self {
        Self::from_palette(ThemePalette::default())
    }
}

/// Destination item style for [`crate::NavigationBar`].
#[derive(Clone, Debug, PartialEq)]
pub struct NavigationBarItemStyle {
    /// Horizontal item padding.
    pub padding_x: Pixels,
    /// Vertical item padding.
    pub padding_y: Pixels,
    /// Gap between icon/indicator and label.
    pub gap: Pixels,
    /// Item container corner radius.
    pub radius: Pixels,
    /// Item container fill.
    pub bg: Fill,
    /// Label foreground color.
    pub fg: Rgba,
    /// Icon or glyph foreground color inside the indicator.
    pub icon_color: Rgba,
    /// Icon size inside the destination indicator (`20px` by default).
    pub icon_size: Pixels,
    /// Label font size.
    pub font_size: Pixels,
    /// Label font weight.
    pub font_weight: u16,
    /// Item opacity.
    pub opacity: f32,
    /// Active indicator pill width (`0px` disables separate indicator pill).
    pub indicator_width: Pixels,
    /// Active indicator pill height (`0px` disables separate indicator pill).
    pub indicator_height: Pixels,
    /// Active indicator pill corner radius.
    pub indicator_radius: Pixels,
    /// Active indicator pill fill.
    pub indicator_bg: Fill,
    /// Whether the active indicator pill is expanded (`true` when selected).
    pub indicator_active: bool,
    /// Focus-visible outline ring.
    pub focus_ring: FocusRingStyle,
    /// Optional state-layer / ink-ripple specification.
    pub feedback: FeedbackSpec,
}

impl NavigationBarItemStyle {
    /// Derives default [`NavigationBarItemStyle`] from `palette`.
    pub fn from_palette(palette: ThemePalette, state: NavigationItemState) -> Self {
        let (bg, fg, weight) = if state.disabled {
            (TRANSPARENT, palette.foreground_disabled, 500)
        } else if state.selected {
            (palette.selection, palette.on_selection, 600)
        } else if state.pressed {
            (
                color_with_alpha(palette.foreground, 0.08),
                palette.foreground,
                500,
            )
        } else if state.hovered {
            (
                color_with_alpha(palette.foreground, 0.04),
                palette.foreground,
                500,
            )
        } else {
            (TRANSPARENT, palette.foreground_secondary, 500)
        };
        Self {
            padding_x: px(12.0),
            padding_y: px(6.0),
            gap: px(4.0),
            radius: px(8.0),
            bg: Fill::Solid(bg),
            fg,
            icon_color: fg,
            icon_size: px(20.0),
            font_size: px(12.0),
            font_weight: weight,
            opacity: if state.disabled { 0.45 } else { 1.0 },
            indicator_width: px(0.0),
            indicator_height: px(0.0),
            indicator_radius: px(999.0),
            indicator_bg: Fill::Solid(TRANSPARENT),
            indicator_active: false,
            focus_ring: if state.focused && !state.disabled {
                FocusRingStyle::solid(palette.focus_ring, px(2.0), px(2.0))
            } else {
                FocusRingStyle::NONE
            },
            feedback: FeedbackSpec::default(),
        }
    }

    /// Minimal unstyled fallback used when no [`super::WidgetTheme`] is provided.
    pub fn unstyled(state: NavigationItemState) -> Self {
        Self::from_palette(ThemePalette::default(), state)
    }
}

/// Container style for [`crate::NavigationRail`].
#[derive(Clone, Debug, PartialEq)]
pub struct NavigationRailStyle {
    /// Rail width.
    pub width: Pixels,
    /// Inner rail padding.
    pub padding: Pixels,
    /// Vertical gap between destinations.
    pub gap: Pixels,
    /// Outer corner radius.
    pub radius: Pixels,
    /// Container fill.
    pub bg: Fill,
    /// Border thickness.
    pub border_width: Pixels,
    /// Border color.
    pub border_color: Rgba,
}

impl NavigationRailStyle {
    /// Derives default [`NavigationRailStyle`] from `palette`.
    pub fn from_palette(palette: ThemePalette) -> Self {
        Self {
            width: px(200.0),
            padding: px(10.0),
            gap: px(4.0),
            radius: px(12.0),
            bg: Fill::Solid(palette.surface),
            border_width: px(1.0),
            border_color: palette.border,
        }
    }

    /// Minimal unstyled fallback used when no [`super::WidgetTheme`] is provided.
    pub fn unstyled() -> Self {
        Self::from_palette(ThemePalette::default())
    }
}

/// Destination item style for [`crate::NavigationRail`].
#[derive(Clone, Debug, PartialEq)]
pub struct NavigationRailItemStyle {
    /// Row height.
    pub height: Pixels,
    /// Horizontal row padding.
    pub padding_x: Pixels,
    /// Gap between icon and label.
    pub gap: Pixels,
    /// Row corner radius.
    pub radius: Pixels,
    /// Row fill.
    pub bg: Fill,
    /// Active indicator pill fill (animated with single-axis horizontal center unfold when
    /// `indicator_active` is used by the active theme, e.g. Material 3).
    pub indicator_bg: Fill,
    /// Whether the active indicator pill is currently expanded (`true` when selected in themes
    /// using an animated indicator pill; `false` when the theme styles `bg` directly).
    pub indicator_active: bool,
    /// Label & icon foreground color.
    pub fg: Rgba,
    /// Label font size.
    pub font_size: Pixels,
    /// Label font weight.
    pub font_weight: u16,
    /// Row opacity.
    pub opacity: f32,
    /// Focus-visible outline ring.
    pub focus_ring: FocusRingStyle,
    /// Optional state-layer / ink-ripple specification.
    pub feedback: FeedbackSpec,
}

impl NavigationRailItemStyle {
    /// Derives default [`NavigationRailItemStyle`] from `palette`.
    pub fn from_palette(palette: ThemePalette, state: NavigationItemState) -> Self {
        let (bg, fg, weight) = if state.disabled {
            (TRANSPARENT, palette.foreground_disabled, 500)
        } else if state.selected {
            (palette.selection, palette.on_selection, 600)
        } else if state.pressed {
            (
                color_with_alpha(palette.foreground, 0.08),
                palette.foreground,
                500,
            )
        } else if state.hovered {
            (
                color_with_alpha(palette.foreground, 0.04),
                palette.foreground,
                500,
            )
        } else {
            (TRANSPARENT, palette.foreground_secondary, 500)
        };
        Self {
            height: px(38.0),
            padding_x: px(12.0),
            gap: px(10.0),
            radius: px(8.0),
            bg: Fill::Solid(bg),
            indicator_bg: Fill::Solid(TRANSPARENT),
            indicator_active: false,
            fg,
            font_size: px(14.0),
            font_weight: weight,
            opacity: if state.disabled { 0.45 } else { 1.0 },
            focus_ring: if state.focused && !state.disabled {
                FocusRingStyle::solid(palette.focus_ring, px(2.0), px(2.0))
            } else {
                FocusRingStyle::NONE
            },
            feedback: FeedbackSpec::default(),
        }
    }

    /// Minimal unstyled fallback used when no [`super::WidgetTheme`] is provided.
    pub fn unstyled(state: NavigationItemState) -> Self {
        Self::from_palette(ThemePalette::default(), state)
    }
}

/// Container style for [`crate::FloatingToolbar`].
#[derive(Clone, Debug, PartialEq)]
pub struct FloatingToolbarStyle {
    /// Inner bar padding.
    pub padding: Pixels,
    /// Gap between toolbar items.
    pub gap: Pixels,
    /// Outer corner radius.
    pub radius: Pixels,
    /// Bar fill.
    pub bg: Fill,
    /// Optional GPU/CPU optical backdrop effect painted behind the floating toolbar.
    pub backdrop: Option<SurfaceBackdrop>,
    /// Border thickness.
    pub border_width: Pixels,
    /// Border color.
    pub border_color: Rgba,
    /// Elevation shadows.
    pub shadows: Rc<[BoxShadow]>,
}

impl FloatingToolbarStyle {
    /// Derives default [`FloatingToolbarStyle`] from `palette`.
    pub fn from_palette(palette: ThemePalette) -> Self {
        Self {
            padding: px(5.0),
            gap: px(4.0),
            radius: px(12.0),
            bg: Fill::Solid(palette.surface_raised),
            backdrop: None,
            border_width: px(1.0),
            border_color: palette.border,
            shadows: Rc::from([]),
        }
    }

    /// Minimal unstyled fallback used when no [`super::WidgetTheme`] is provided.
    pub fn unstyled() -> Self {
        Self::from_palette(ThemePalette::default())
    }
}

/// Action item style for [`crate::FloatingToolbar`].
#[derive(Clone, Debug, PartialEq)]
pub struct FloatingToolbarItemStyle {
    /// Item height.
    pub height: Pixels,
    /// Horizontal item padding.
    pub padding_x: Pixels,
    /// Gap between icon and label.
    pub gap: Pixels,
    /// Item corner radius.
    pub radius: Pixels,
    /// Item fill.
    pub bg: Fill,
    /// Label & icon foreground color.
    pub fg: Rgba,
    /// Label font size.
    pub font_size: Pixels,
    /// Label font weight.
    pub font_weight: u16,
    /// Item opacity.
    pub opacity: f32,
    /// Focus-visible outline ring.
    pub focus_ring: FocusRingStyle,
    /// Optional state-layer / ink-ripple specification.
    pub feedback: FeedbackSpec,
}

impl FloatingToolbarItemStyle {
    /// Derives default [`FloatingToolbarItemStyle`] from `palette`.
    pub fn from_palette(palette: ThemePalette, state: NavigationItemState) -> Self {
        let (bg, fg, weight) = if state.disabled {
            (TRANSPARENT, palette.foreground_disabled, 500)
        } else if state.selected {
            (palette.selection, palette.on_selection, 600)
        } else if state.pressed {
            (
                color_with_alpha(palette.foreground, 0.08),
                palette.foreground,
                500,
            )
        } else if state.hovered {
            (
                color_with_alpha(palette.foreground, 0.04),
                palette.foreground,
                500,
            )
        } else {
            (TRANSPARENT, palette.foreground_secondary, 500)
        };
        Self {
            height: px(34.0),
            padding_x: px(12.0),
            gap: px(6.0),
            radius: px(8.0),
            bg: Fill::Solid(bg),
            fg,
            font_size: px(13.0),
            font_weight: weight,
            opacity: if state.disabled { 0.45 } else { 1.0 },
            focus_ring: if state.focused && !state.disabled {
                FocusRingStyle::solid(palette.focus_ring, px(2.0), px(2.0))
            } else {
                FocusRingStyle::NONE
            },
            feedback: FeedbackSpec::default(),
        }
    }

    /// Minimal unstyled fallback used when no [`super::WidgetTheme`] is provided.
    pub fn unstyled(state: NavigationItemState) -> Self {
        Self::from_palette(ThemePalette::default(), state)
    }
}

// ============================================================================
// ActionButton
// ============================================================================

/// Lifecycle phase of an [`crate::ActionButton`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ActionButtonPhase {
    /// Detached action droplet waiting for user activation.
    #[default]
    Idle,
    /// Trailing droplet merged into the button pill while an operation runs.
    Pending,
    /// Completed state showing a checkmark confirmation indicator.
    Success,
}

/// Immutable configuration passed to [`super::WidgetTheme::action_button_style`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActionButtonSpec<'a> {
    /// Optional visual variant (`"primary"`, `"tinted"`, `"clear"`, or `None` for default).
    pub variant: Option<&'a str>,
    /// Size tier (`Sm`, `Md`, `Lg`).
    pub size: ControlSize,
}

/// Live interaction & lifecycle state passed to [`super::WidgetTheme::action_button_style`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ActionButtonState {
    /// Current workflow phase.
    pub phase: ActionButtonPhase,
    /// Pointer is hovering the control.
    pub hovered: bool,
    /// Pointer or keyboard press is active.
    pub pressed: bool,
    /// Focus-visible outline is active.
    pub focused: bool,
    /// Control is disabled.
    pub disabled: bool,
}

/// Resolved visual style for an [`crate::ActionButton`].
#[derive(Clone, Debug, PartialEq)]
pub struct ActionButtonStyle {
    /// Overall control height and trailing circular droplet diameter.
    pub height: Pixels,
    /// Leading label horizontal padding.
    pub padding_left: Pixels,
    /// Trailing label padding while the droplet is separated (`Idle`).
    pub padding_right_idle: Pixels,
    /// Trailing spacing between label and merged icon slot (`Pending` / `Success`).
    pub padding_right_merged: Pixels,
    /// Gap between the main pill and the trailing droplet while `Idle`.
    pub droplet_gap: Pixels,
    /// Label font size.
    pub font_size: Pixels,
    /// Icon glyph size inside the droplet / confirmation slot.
    pub icon_size: Pixels,
    /// Pill corner radius.
    pub radius: Pixels,
    /// Main pill background fill when no `pill_backdrop` overrides it.
    pub bg: Fill,
    /// Detached droplet background fill when no `droplet_backdrop` overrides it.
    pub droplet_bg: Fill,
    /// Merged container fill when no `merged_backdrop` overrides it.
    pub merged_bg: Fill,
    /// Label and icon foreground ink.
    pub fg: Rgba,
    /// Border thickness for solid/neutral themes.
    pub border_width: Pixels,
    /// Border color for solid/neutral themes.
    pub border_color: Rgba,
    /// Elevation shadows applied to pills/droplet.
    pub shadows: Rc<[BoxShadow]>,
    /// Keyboard focus-visible outline ring.
    pub focus_ring: FocusRingStyle,
    /// Optional optical backdrop for the separated leading pill.
    pub pill_backdrop: Option<SurfaceBackdrop>,
    /// Optional optical backdrop for the separated trailing droplet.
    pub droplet_backdrop: Option<SurfaceBackdrop>,
    /// Optional optical backdrop for the unified merged pill.
    pub merged_backdrop: Option<SurfaceBackdrop>,
}

impl ActionButtonStyle {
    /// Derives default neutral [`ActionButtonStyle`] from `palette`.
    pub fn from_palette(
        palette: ThemePalette,
        _mode: ThemeMode,
        spec: ActionButtonSpec<'_>,
        state: ActionButtonState,
    ) -> Self {
        let (
            height,
            padding_left,
            padding_right_idle,
            padding_right_merged,
            droplet_gap,
            font_size,
            icon_size,
        ) = match spec.size {
            ControlSize::Sm => (
                px(32.0),
                px(14.0),
                px(14.0),
                px(8.0),
                px(6.0),
                px(12.5),
                px(13.0),
            ),
            ControlSize::Md => (
                px(40.0),
                px(18.0),
                px(18.0),
                px(10.0),
                px(8.0),
                px(13.5),
                px(15.0),
            ),
            ControlSize::Lg => (
                px(48.0),
                px(22.0),
                px(22.0),
                px(12.0),
                px(10.0),
                px(15.0),
                px(17.0),
            ),
        };

        let is_primary = matches!(spec.variant, Some("primary" | "tinted" | "filled"));
        let (base_bg, fg, border_color) = if state.disabled {
            (
                color_mix(palette.surface_sunken, palette.surface, 0.5),
                palette.foreground_disabled,
                palette.border,
            )
        } else if state.phase == ActionButtonPhase::Success && !is_primary {
            (palette.success, palette.on_primary, palette.success)
        } else if is_primary {
            let fill = if state.pressed {
                color_mix(palette.primary, Rgba::new(0, 0, 0, 255), 0.16)
            } else if state.hovered {
                color_mix(palette.primary, Rgba::new(255, 255, 255, 255), 0.10)
            } else {
                palette.primary
            };
            (fill, palette.on_primary, fill)
        } else {
            let fill = if state.pressed {
                color_mix(palette.surface_sunken, palette.foreground, 0.08)
            } else if state.hovered {
                palette.surface_raised
            } else {
                palette.surface
            };
            (
                fill,
                palette.foreground,
                if state.hovered {
                    palette.border_strong
                } else {
                    palette.border
                },
            )
        };

        let shadows: Rc<[BoxShadow]> = if state.disabled {
            Rc::from([])
        } else {
            Rc::from([BoxShadow::new(px(0.0), px(2.0), palette.shadow).blur(px(8.0))])
        };

        Self {
            height,
            padding_left,
            padding_right_idle,
            padding_right_merged,
            droplet_gap,
            font_size,
            icon_size,
            radius: px(999.0),
            bg: Fill::Solid(base_bg),
            droplet_bg: Fill::Solid(base_bg),
            merged_bg: Fill::Solid(base_bg),
            fg,
            border_width: if is_primary { px(0.0) } else { px(1.0) },
            border_color,
            shadows,
            focus_ring: if state.focused && !state.disabled {
                FocusRingStyle::solid(palette.focus_ring, px(2.0), px(2.0))
            } else {
                FocusRingStyle::NONE
            },
            pill_backdrop: None,
            droplet_backdrop: None,
            merged_backdrop: None,
        }
    }

    /// Minimal unstyled fallback used when no [`super::WidgetTheme`] is provided.
    pub fn unstyled(spec: ActionButtonSpec<'_>, state: ActionButtonState) -> Self {
        Self::from_palette(ThemePalette::default(), ThemeMode::Light, spec, state)
    }
}

// ============================================================================
// SlideToConfirm
// ============================================================================

/// Lifecycle phase of a [`crate::SlideToConfirm`] control.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SlideToConfirmPhase {
    /// Draggable thumb resting at the start edge.
    #[default]
    Idle,
    /// Thumb locked at the completion end while an operation runs.
    Pending,
    /// Completed state showing a checkmark confirmation thumb.
    Success,
}

/// Immutable configuration passed to [`super::WidgetTheme::slide_to_confirm_style`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SlideToConfirmSpec<'a> {
    /// Optional visual variant.
    pub variant: Option<&'a str>,
    /// Size tier (`Sm`, `Md`, `Lg`).
    pub size: ControlSize,
}

/// Live interaction & lifecycle state passed to [`super::WidgetTheme::slide_to_confirm_style`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SlideToConfirmState {
    /// Current workflow phase.
    pub phase: SlideToConfirmPhase,
    /// Pointer drag is active.
    pub dragging: bool,
    /// Pointer is hovering the control or thumb.
    pub hovered: bool,
    /// Keyboard focus-visible outline is active.
    pub focused: bool,
    /// Control is disabled.
    pub disabled: bool,
}

/// Resolved visual style for a [`crate::SlideToConfirm`] control.
#[derive(Clone, Debug, PartialEq)]
pub struct SlideToConfirmStyle {
    /// Track height in logical pixels.
    pub height: Pixels,
    /// Minimum track width.
    pub min_width: Pixels,
    /// Inner track inset padding around the thumb.
    pub pad: Pixels,
    /// Label font size.
    pub font_size: Pixels,
    /// Thumb icon glyph size.
    pub icon_size: Pixels,
    /// Pill corner radius.
    pub radius: Pixels,
    /// Track background fill when no `track_backdrop` overrides it.
    pub track_bg: Fill,
    /// Track border width.
    pub track_border_width: Pixels,
    /// Track border color.
    pub track_border_color: Rgba,
    /// Optional optical backdrop behind the track.
    pub track_backdrop: Option<SurfaceBackdrop>,
    /// Shadows under the outer track.
    pub track_shadows: Rc<[BoxShadow]>,
    /// Trailing progress fill color behind the dragged/locked thumb.
    pub fill_color: Rgba,
    /// Base track label ink.
    pub label_color: Rgba,
    /// Track label ink while dragging/pending/success.
    pub label_active_color: Rgba,
    /// External status label ink displayed beside the collapsed ring.
    pub status_color: Rgba,
    /// Thumb fill when no optical backdrop overrides it.
    pub thumb_bg: Fill,
    /// Resting thumb glyph/spinner color.
    pub thumb_fg: Rgba,
    /// Thumb glyph ink while clear lens is traveling over a bare track.
    pub thumb_traveling_fg: Rgba,
    /// Confirmed thumb fill when no optical backdrop overrides it.
    pub thumb_success_bg: Fill,
    /// Checkmark ink once confirmed.
    pub thumb_success_fg: Rgba,
    /// Shadows beneath the draggable thumb.
    pub thumb_shadows: Rc<[BoxShadow]>,
    /// Optional resting optical backdrop for the idle thumb.
    pub thumb_resting_backdrop: Option<SurfaceBackdrop>,
    /// Optional optical lens backdrop faded in while dragging.
    pub thumb_lens_backdrop: Option<SurfaceBackdrop>,
    /// Optional optical backdrop shown once confirmed (`Success`).
    pub thumb_success_backdrop: Option<SurfaceBackdrop>,
    /// Keyboard focus-visible outline ring.
    pub focus_ring: FocusRingStyle,
}

impl SlideToConfirmStyle {
    /// Derives default neutral [`SlideToConfirmStyle`] from `palette`.
    pub fn from_palette(
        palette: ThemePalette,
        _mode: ThemeMode,
        spec: SlideToConfirmSpec<'_>,
        state: SlideToConfirmState,
    ) -> Self {
        let (height, min_width, pad, font_size, icon_size) = match spec.size {
            ControlSize::Sm => (px(40.0), px(220.0), px(4.0), px(12.5), px(14.0)),
            ControlSize::Md => (px(48.0), px(268.0), px(4.0), px(13.5), px(16.0)),
            ControlSize::Lg => (px(56.0), px(312.0), px(5.0), px(14.5), px(18.0)),
        };

        let is_success = state.phase == SlideToConfirmPhase::Success;
        let is_neutral = spec.variant == Some("neutral");
        let thumb_fg = if state.disabled {
            palette.foreground_disabled
        } else {
            palette.foreground
        };
        let thumb_success_color = if state.disabled {
            palette.surface_raised
        } else if is_neutral {
            palette.foreground
        } else {
            palette.success
        };
        let thumb_success_fg = if state.disabled {
            palette.foreground_disabled
        } else if is_neutral {
            palette.surface
        } else {
            palette.on_primary
        };

        Self {
            height,
            min_width,
            pad,
            font_size,
            icon_size,
            radius: px(999.0),
            track_bg: Fill::Solid(if state.disabled {
                color_mix(palette.surface_sunken, palette.surface, 0.4)
            } else {
                palette.surface_sunken
            }),
            track_border_width: px(1.0),
            track_border_color: if state.focused && !state.disabled {
                palette.focus_ring
            } else if state.hovered && !state.disabled {
                palette.border_strong
            } else {
                palette.border
            },
            track_backdrop: None,
            track_shadows: Rc::from([]),
            fill_color: if is_success {
                color_with_alpha(palette.success, 0.24)
            } else {
                color_with_alpha(palette.primary, 0.22)
            },
            label_color: palette.foreground_secondary,
            label_active_color: palette.foreground,
            status_color: if state.disabled {
                palette.foreground_disabled
            } else {
                palette.foreground
            },
            thumb_bg: Fill::Solid(palette.surface_raised),
            thumb_fg,
            thumb_traveling_fg: palette.on_primary,
            thumb_success_bg: Fill::Solid(thumb_success_color),
            thumb_success_fg,
            thumb_shadows: if state.disabled {
                Rc::from([])
            } else {
                Rc::from([BoxShadow::new(px(0.0), px(2.0), palette.shadow).blur(px(8.0))])
            },
            thumb_resting_backdrop: None,
            thumb_lens_backdrop: None,
            thumb_success_backdrop: None,
            focus_ring: if state.focused && !state.disabled {
                FocusRingStyle::solid(palette.focus_ring, px(2.0), px(2.0))
            } else {
                FocusRingStyle::NONE
            },
        }
    }

    /// Minimal unstyled fallback used when no [`super::WidgetTheme`] is provided.
    pub fn unstyled(spec: SlideToConfirmSpec<'_>, state: SlideToConfirmState) -> Self {
        Self::from_palette(ThemePalette::default(), ThemeMode::Light, spec, state)
    }
}

// ============================================================================
// Counter
// ============================================================================

/// Immutable configuration passed to [`super::WidgetTheme::counter_style`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CounterSpec<'a> {
    /// Optional visual variant.
    pub variant: Option<&'a str>,
}

/// Resolved visual style for a [`crate::Counter`] numeric drum readout.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CounterStyle {
    /// Ink color of rolling digits and affixes.
    pub text_color: Rgba,
    /// Default logical font size when the widget does not override it.
    pub font_size: Pixels,
    /// Font weight (`100..=900`).
    pub font_weight: u16,
}

impl CounterStyle {
    /// Derives default [`CounterStyle`] from `palette`.
    pub fn from_palette(palette: ThemePalette, _mode: ThemeMode, _spec: CounterSpec<'_>) -> Self {
        Self {
            text_color: palette.foreground,
            font_size: px(28.0),
            font_weight: 600,
        }
    }

    /// Minimal unstyled fallback used when no [`super::WidgetTheme`] is provided.
    pub fn unstyled(spec: CounterSpec<'_>) -> Self {
        Self::from_palette(ThemePalette::default(), ThemeMode::Light, spec)
    }
}
