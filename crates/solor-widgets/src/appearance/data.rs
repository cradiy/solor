//! Typed visual appearance specs, states, and styles for composite and data widgets
//! (`NumberInput`, `Combobox`, `CommandPalette`, `ColorPicker`/`AlphaSlider`/`ColorPickerTrigger`,
//! `TagsInput`, `ReorderableList`, `TabStrip`, `Table`, `TreeView`).
use std::{rc::Rc, time::Duration};

use solor::{
    Checked, Edges, Fill, Length, Pixels, Rgba, percent, px, rgb,
    style::{BorderStyle, BoxShadow, Cursor},
};

use super::{FocusRingStyle, ThemeMode, ThemePalette, color_mix, color_with_alpha};
use crate::style::ControlSize;

const TRANSPARENT: Rgba = Rgba::new(0, 0, 0, 0);

fn default_popover_shadows(mode: ThemeMode) -> Rc<[BoxShadow]> {
    let tint = if mode.is_dark() {
        Rgba::new(0, 0, 0, 128)
    } else {
        Rgba::new(15, 23, 42, 34)
    };
    Rc::from([
        BoxShadow {
            x: px(0.0).into(),
            y: px(8.0).into(),
            blur: px(22.0).into(),
            spread: px(0.0).into(),
            color: tint,
            inset: false,
        },
        BoxShadow {
            x: px(0.0).into(),
            y: px(2.0).into(),
            blur: px(6.0).into(),
            spread: px(0.0).into(),
            color: color_with_alpha(tint, 0.5),
            inset: false,
        },
    ])
}

fn default_drag_shadows(mode: ThemeMode) -> Rc<[BoxShadow]> {
    let tint = if mode.is_dark() {
        Rgba::new(0, 0, 0, 140)
    } else {
        Rgba::new(15, 23, 42, 36)
    };
    Rc::from([BoxShadow {
        x: px(0.0).into(),
        y: px(4.0).into(),
        blur: px(12.0).into(),
        spread: px(0.0).into(),
        color: tint,
        inset: false,
    }])
}

// ============================================================================
// NumberInput
// ============================================================================

/// Immutable configuration passed to [`super::WidgetTheme::number_input_style`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NumberInputSpec<'a> {
    /// Optional named variant (`"default"`, `"filled"`, `"invalid"`).
    pub variant: Option<&'a str>,
    /// Control size tier.
    pub size: ControlSize,
    /// Whether the input expands to `100%` of its parent width.
    pub full_width: bool,
}

/// Interactive state passed to [`super::WidgetTheme::number_input_style`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NumberInputState {
    /// Whether the input currently holds focus.
    pub focused: bool,
    /// Whether keyboard focus-visible is active.
    pub focus_visible: bool,
    /// Whether the pointer hovers the input container.
    pub hovered: bool,
    /// Whether the input is disabled.
    pub disabled: bool,
    /// Whether validation marks the input invalid.
    pub invalid: bool,
    /// Whether the scrubbable prefix is hovered.
    pub prefix_hovered: bool,
    /// Whether the prefix is actively dragging/scrubbing.
    pub prefix_scrubbing: bool,
    /// Whether the increment stepper button is hovered.
    pub inc_hovered: bool,
    /// Whether the increment stepper button is pressed.
    pub inc_pressed: bool,
    /// Whether incrementing is currently allowed (below `max`).
    pub can_inc: bool,
    /// Whether the decrement stepper button is hovered.
    pub dec_hovered: bool,
    /// Whether the decrement stepper button is pressed.
    pub dec_pressed: bool,
    /// Whether decrementing is currently allowed (above `min`).
    pub can_dec: bool,
}

/// Resolved visual style for a [`crate::NumberInput`].
#[derive(Clone, Debug, PartialEq)]
pub struct NumberInputStyle {
    /// Outer container width.
    pub width: Length,
    /// Minimum container width.
    pub min_width: Pixels,
    /// Outer container height.
    pub height: Pixels,
    /// Outer corner radius.
    pub radius: Pixels,
    /// Outer background fill.
    pub bg: Fill,
    /// Outer border thickness.
    pub border_width: Pixels,
    /// Outer border style.
    pub border_style: BorderStyle,
    /// Outer border color.
    pub border_color: Rgba,
    /// Overall container opacity.
    pub opacity: f32,
    /// Keyboard focus ring.
    pub focus_ring: FocusRingStyle,
    /// Horizontal padding inside the numeric text area.
    pub input_padding_x: Pixels,
    /// Numeric text foreground color.
    pub input_fg: Rgba,
    /// Numeric text font size.
    pub input_font_size: Pixels,
    /// Numeric text font weight.
    pub input_font_weight: u16,
    /// Placeholder text color.
    pub placeholder_fg: Rgba,
    /// Caret color.
    pub caret_fg: Rgba,
    /// Caret thickness.
    pub caret_width: Pixels,
    /// Text selection highlight fill.
    pub selection_bg: Rgba,
    /// Prefix leading padding.
    pub prefix_padding_left: Pixels,
    /// Prefix trailing padding.
    pub prefix_padding_right: Pixels,
    /// Prefix ink color.
    pub prefix_fg: Rgba,
    /// Prefix font size.
    pub prefix_font_size: Pixels,
    /// Prefix font weight.
    pub prefix_font_weight: u16,
    /// Suffix leading padding.
    pub suffix_padding_left: Pixels,
    /// Suffix trailing padding.
    pub suffix_padding_right: Pixels,
    /// Suffix ink color.
    pub suffix_fg: Rgba,
    /// Suffix font size.
    pub suffix_font_size: Pixels,
    /// Suffix font weight.
    pub suffix_font_weight: u16,
    /// Stepper column / split button width.
    pub stepper_width: Pixels,
    /// Stepper divider border color.
    pub stepper_border_color: Rgba,
    /// Stepper container background fill.
    pub stepper_bg: Fill,
    /// Increment button background fill.
    pub inc_bg: Fill,
    /// Increment glyph foreground color.
    pub inc_fg: Rgba,
    /// Increment button opacity.
    pub inc_opacity: f32,
    /// Decrement button background fill.
    pub dec_bg: Fill,
    /// Decrement glyph foreground color.
    pub dec_fg: Rgba,
    /// Decrement button opacity.
    pub dec_opacity: f32,
    /// Transition duration for frame state changes.
    pub transition_duration: Duration,
}

impl NumberInputStyle {
    /// Derives default [`NumberInputStyle`] from `palette`.
    pub fn from_palette(
        palette: ThemePalette,
        _mode: ThemeMode,
        spec: NumberInputSpec<'_>,
        state: NumberInputState,
    ) -> Self {
        let (height, input_px, font_size, affix_px, affix_size, stepper_w) = match spec.size {
            ControlSize::Sm => (px(28.0), px(8.0), px(12.5), px(6.0), px(11.5), px(22.0)),
            ControlSize::Md => (px(34.0), px(10.0), px(13.5), px(8.0), px(12.5), px(24.0)),
            ControlSize::Lg => (px(40.0), px(12.0), px(15.0), px(10.0), px(13.5), px(28.0)),
        };

        let hover_bg = color_mix(palette.surface, palette.foreground, 0.06);
        let pressed_bg = color_mix(palette.surface, palette.foreground, 0.12);
        let filled = spec.variant == Some("filled");
        let invalid = state.invalid || spec.variant == Some("invalid");
        let active_focus = state.focused || state.focus_visible;

        let (bg, border_color, opacity) = if state.disabled {
            (palette.surface_sunken, palette.divider, 0.65)
        } else if invalid {
            let base_bg = if filled {
                palette.surface_sunken
            } else {
                palette.surface
            };
            (base_bg, palette.error, 1.0)
        } else if active_focus {
            (palette.surface, palette.primary, 1.0)
        } else if state.hovered {
            (
                if filled { hover_bg } else { palette.surface },
                palette.border_strong,
                1.0,
            )
        } else {
            (
                if filled {
                    palette.surface_sunken
                } else {
                    palette.surface
                },
                if filled {
                    palette.divider
                } else {
                    palette.border
                },
                1.0,
            )
        };

        let focus_ring = if state.focus_visible && !state.disabled {
            let color = if invalid {
                color_with_alpha(palette.error, 0.35)
            } else {
                palette.focus_ring
            };
            FocusRingStyle::solid(color, px(2.0), px(1.0))
        } else {
            FocusRingStyle::NONE
        };

        let step_btn = |enabled: bool, hov: bool, press: bool| -> (Fill, Rgba, f32) {
            if !enabled {
                (Fill::Solid(TRANSPARENT), palette.foreground_disabled, 0.45)
            } else if press {
                (Fill::Solid(pressed_bg), palette.foreground, 1.0)
            } else if hov {
                (Fill::Solid(hover_bg), palette.foreground, 1.0)
            } else {
                (Fill::Solid(TRANSPARENT), palette.foreground_secondary, 1.0)
            }
        };
        let (inc_bg, inc_fg, inc_opacity) = step_btn(
            !state.disabled && state.can_inc,
            state.inc_hovered,
            state.inc_pressed,
        );
        let (dec_bg, dec_fg, dec_opacity) = step_btn(
            !state.disabled && state.can_dec,
            state.dec_hovered,
            state.dec_pressed,
        );

        let prefix_fg = if state.disabled {
            palette.foreground_disabled
        } else if state.prefix_hovered || state.prefix_scrubbing {
            palette.foreground
        } else {
            palette.foreground_muted
        };

        Self {
            width: if spec.full_width {
                percent(100.0)
            } else {
                px(160.0).into()
            },
            min_width: px(88.0),
            height,
            radius: px(8.0),
            bg: Fill::Solid(bg),
            border_width: px(1.0),
            border_style: BorderStyle::Solid,
            border_color,
            opacity,
            focus_ring,
            input_padding_x: input_px,
            input_fg: if state.disabled {
                palette.foreground_disabled
            } else {
                palette.foreground
            },
            input_font_size: font_size,
            input_font_weight: 400,
            placeholder_fg: palette.foreground_muted,
            caret_fg: palette.primary,
            caret_width: px(1.5),
            selection_bg: color_with_alpha(palette.primary, 0.22),
            prefix_padding_left: affix_px,
            prefix_padding_right: px(4.0),
            prefix_fg,
            prefix_font_size: affix_size,
            prefix_font_weight: 500,
            suffix_padding_left: px(4.0),
            suffix_padding_right: affix_px,
            suffix_fg: if state.disabled {
                palette.foreground_disabled
            } else {
                palette.foreground_muted
            },
            suffix_font_size: affix_size,
            suffix_font_weight: 400,
            stepper_width: stepper_w,
            stepper_border_color: palette.divider,
            stepper_bg: Fill::Solid(palette.surface),
            inc_bg,
            inc_fg,
            inc_opacity,
            dec_bg,
            dec_fg,
            dec_opacity,
            transition_duration: Duration::from_millis(140),
        }
    }
}

// ============================================================================
// Combobox
// ============================================================================

/// Immutable configuration passed to [`super::WidgetTheme::combobox_style`] and
/// [`super::WidgetTheme::combobox_option_style`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ComboboxSpec<'a> {
    /// Optional named variant (`"outline"`, `"filled"`, `"subtle"`, `"invalid"`, `"outlined"`).
    pub variant: Option<&'a str>,
    /// Control size tier.
    pub size: ControlSize,
    /// Whether the combobox fills `100%` of its parent width.
    pub full_width: bool,
}

/// Interactive state for an option row inside [`crate::Combobox`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ComboboxOptionState {
    /// Whether this option is currently selected.
    pub selected: bool,
    /// Whether keyboard navigation or hover highlights this option.
    pub highlighted: bool,
    /// Whether this option is disabled.
    pub disabled: bool,
}

/// Resolved container & popup chrome style for a [`crate::Combobox`].
#[derive(Clone, Debug, PartialEq)]
pub struct ComboboxStyle {
    /// Root container width.
    pub width: Length,
    /// Minimum container width.
    pub min_width: Pixels,
    /// Trailing chevron icon size.
    pub chevron_size: Pixels,
    /// Trailing chevron icon color.
    pub chevron_fg: Rgba,
    /// Popup horizontal padding.
    pub popup_padding_x: Pixels,
    /// Popup vertical padding.
    pub popup_padding_y: Pixels,
    /// Popup corner radius.
    pub popup_radius: Pixels,
    /// Popup border thickness.
    pub popup_border_width: Pixels,
    /// Popup border stroke style.
    pub popup_border_style: BorderStyle,
    /// Popup border color.
    pub popup_border_color: Rgba,
    /// Popup surface fill.
    pub popup_bg: Fill,
    /// Popup elevation shadows.
    pub popup_shadows: Rc<[BoxShadow]>,
    /// Group header minimum row height.
    pub group_min_height: Pixels,
    /// Group header padding.
    pub group_padding: Edges<Pixels>,
    /// Group header font size.
    pub group_font_size: Pixels,
    /// Group header font weight.
    pub group_font_weight: u16,
    /// Group header text color.
    pub group_fg: Rgba,
    /// Empty-state horizontal padding.
    pub empty_padding_x: Pixels,
    /// Empty-state vertical padding.
    pub empty_padding_y: Pixels,
    /// Empty-state font size.
    pub empty_font_size: Pixels,
    /// Empty-state text color.
    pub empty_fg: Rgba,
    /// Minimum option row height used for popup sizing.
    pub option_min_height: Pixels,
}

impl ComboboxStyle {
    /// Derives default [`ComboboxStyle`] from `palette`.
    pub fn from_palette(
        palette: ThemePalette,
        mode: ThemeMode,
        spec: ComboboxSpec<'_>,
        disabled: bool,
    ) -> Self {
        Self {
            width: if spec.full_width {
                percent(100.0)
            } else {
                px(240.0).into()
            },
            min_width: px(140.0),
            chevron_size: px(14.0),
            chevron_fg: if disabled {
                palette.foreground_disabled
            } else {
                palette.foreground_muted
            },
            popup_padding_x: px(4.0),
            popup_padding_y: px(4.0),
            popup_radius: px(8.0),
            popup_border_width: px(1.0),
            popup_border_style: BorderStyle::Solid,
            popup_border_color: palette.divider,
            popup_bg: Fill::Solid(palette.surface_raised),
            popup_shadows: default_popover_shadows(mode),
            group_min_height: px(24.0),
            group_padding: Edges {
                top: px(6.0),
                right: px(10.0),
                bottom: px(3.0),
                left: px(10.0),
            },
            group_font_size: px(11.5),
            group_font_weight: 600,
            group_fg: palette.foreground_muted,
            empty_padding_x: px(12.0),
            empty_padding_y: px(14.0),
            empty_font_size: px(13.0),
            empty_fg: palette.foreground_muted,
            option_min_height: px(32.0),
        }
    }
}

/// Resolved visual style for an option row inside [`crate::Combobox`].
#[derive(Clone, Debug, PartialEq)]
pub struct ComboboxOptionStyle {
    /// Minimum row height.
    pub min_height: Pixels,
    /// Horizontal padding.
    pub padding_x: Pixels,
    /// Vertical padding.
    pub padding_y: Pixels,
    /// Gap between icon, label stack, and checkmark.
    pub gap: Pixels,
    /// Row corner radius.
    pub radius: Pixels,
    /// Row background fill.
    pub bg: Fill,
    /// Row opacity.
    pub opacity: f32,
    /// Primary label foreground color.
    pub fg: Rgba,
    /// Label font size.
    pub font_size: Pixels,
    /// Label font weight.
    pub font_weight: u16,
    /// Description text color.
    pub description_fg: Rgba,
    /// Description font size.
    pub description_font_size: Pixels,
    /// Selection checkmark icon size.
    pub check_size: Pixels,
    /// Selection checkmark icon color.
    pub check_fg: Rgba,
    /// Leading option icon size.
    pub icon_size: Pixels,
    /// Leading option icon color.
    pub icon_fg: Rgba,
    /// Pointer cursor.
    pub cursor: Cursor,
}

impl ComboboxOptionStyle {
    /// Derives default [`ComboboxOptionStyle`] from `palette`.
    pub fn from_palette(
        palette: ThemePalette,
        _mode: ThemeMode,
        _spec: ComboboxSpec<'_>,
        state: ComboboxOptionState,
    ) -> Self {
        let hover_bg = color_mix(palette.surface, palette.foreground, 0.06);
        let (bg, fg, desc_fg, icon_fg, font_weight, opacity) = if state.disabled {
            (
                TRANSPARENT,
                palette.foreground_disabled,
                palette.foreground_disabled,
                palette.foreground_disabled,
                400,
                0.55,
            )
        } else if state.selected {
            (
                palette.primary_subtle,
                palette.primary,
                color_with_alpha(palette.primary, 0.8),
                palette.primary,
                500,
                1.0,
            )
        } else if state.highlighted {
            (
                hover_bg,
                palette.foreground,
                palette.foreground_muted,
                palette.foreground_secondary,
                400,
                1.0,
            )
        } else {
            (
                TRANSPARENT,
                palette.foreground,
                palette.foreground_muted,
                palette.foreground_secondary,
                400,
                1.0,
            )
        };

        Self {
            min_height: px(32.0),
            padding_x: px(10.0),
            padding_y: px(6.0),
            gap: px(8.0),
            radius: px(6.0),
            bg: Fill::Solid(bg),
            opacity,
            fg,
            font_size: px(13.5),
            font_weight,
            description_fg: desc_fg,
            description_font_size: px(12.0),
            check_size: px(14.0),
            check_fg: if state.disabled {
                palette.foreground_disabled
            } else {
                fg
            },
            icon_size: px(15.0),
            icon_fg,
            cursor: if state.disabled {
                Cursor::NotAllowed
            } else {
                Cursor::Pointer
            },
        }
    }
}

// ============================================================================
// CommandPalette
// ============================================================================

/// Immutable configuration passed to [`super::WidgetTheme::command_palette_style`] and
/// [`super::WidgetTheme::command_item_style`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommandPaletteSpec<'a> {
    /// Optional named variant (`"default"`, `"compact"`, `"wide"`).
    pub variant: Option<&'a str>,
}

/// Interactive state for a command row inside [`crate::CommandPalette`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CommandItemState {
    /// Whether this command row is currently active (highlighted/hovered).
    pub active: bool,
    /// Whether this command item is disabled.
    pub disabled: bool,
}

/// Resolved visual style for a [`crate::CommandPalette`] dialog surface.
#[derive(Clone, Debug, PartialEq)]
pub struct CommandPaletteStyle {
    /// Modal backdrop overlay fill.
    pub backdrop_bg: Fill,
    /// Palette surface width.
    pub surface_width: Pixels,
    /// Palette surface minimum width.
    pub surface_min_width: Pixels,
    /// Palette surface corner radius.
    pub surface_radius: Pixels,
    /// Palette surface border thickness.
    pub surface_border_width: Pixels,
    /// Palette surface border stroke style.
    pub surface_border_style: BorderStyle,
    /// Palette surface border color.
    pub surface_border_color: Rgba,
    /// Palette surface background fill.
    pub surface_bg: Fill,
    /// Palette elevation shadows.
    pub surface_shadows: Rc<[BoxShadow]>,
    /// Search input height.
    pub search_height: Pixels,
    /// Search input horizontal padding.
    pub search_padding_x: Pixels,
    /// Search input font size.
    pub search_font_size: Pixels,
    /// Search input foreground color.
    pub search_fg: Rgba,
    /// Hairline separator height.
    pub separator_height: Pixels,
    /// Hairline separator fill.
    pub separator_bg: Fill,
    /// Group header minimum height.
    pub group_min_height: Pixels,
    /// Group header padding.
    pub group_padding: Edges<Pixels>,
    /// Group header font size.
    pub group_font_size: Pixels,
    /// Group header font weight.
    pub group_font_weight: u16,
    /// Group header text color.
    pub group_fg: Rgba,
    /// Empty-state minimum height.
    pub empty_min_height: Pixels,
    /// Empty-state horizontal padding.
    pub empty_padding_x: Pixels,
    /// Empty-state vertical padding.
    pub empty_padding_y: Pixels,
    /// Empty-state font size.
    pub empty_font_size: Pixels,
    /// Empty-state text color.
    pub empty_fg: Rgba,
    /// Footer horizontal padding.
    pub footer_padding_x: Pixels,
    /// Footer vertical padding.
    pub footer_padding_y: Pixels,
    /// Footer item gap.
    pub footer_gap: Pixels,
    /// Footer background fill.
    pub footer_bg: Fill,
    /// Footer font size.
    pub footer_font_size: Pixels,
    /// Footer text color.
    pub footer_fg: Rgba,
    /// Minimum command item height used for list height calculation.
    pub item_min_height: Pixels,
}

impl CommandPaletteStyle {
    /// Derives default [`CommandPaletteStyle`] from `palette`.
    pub fn from_palette(
        palette: ThemePalette,
        mode: ThemeMode,
        spec: CommandPaletteSpec<'_>,
    ) -> Self {
        let compact = spec.variant == Some("compact");
        let wide = spec.variant == Some("wide");
        Self {
            backdrop_bg: Fill::Solid(Rgba::new(
                15,
                23,
                42,
                if mode.is_dark() { 160 } else { 104 },
            )),
            surface_width: if compact {
                px(480.0)
            } else if wide {
                px(680.0)
            } else {
                px(560.0)
            },
            surface_min_width: px(320.0),
            surface_radius: px(12.0),
            surface_border_width: px(1.0),
            surface_border_style: BorderStyle::Solid,
            surface_border_color: palette.divider,
            surface_bg: Fill::Solid(palette.surface_raised),
            surface_shadows: default_popover_shadows(mode),
            search_height: if compact { px(40.0) } else { px(46.0) },
            search_padding_x: if compact { px(12.0) } else { px(14.0) },
            search_font_size: px(14.5),
            search_fg: palette.foreground,
            separator_height: px(1.0),
            separator_bg: Fill::Solid(palette.divider),
            group_min_height: if compact { px(22.0) } else { px(26.0) },
            group_padding: Edges {
                top: if compact { px(6.0) } else { px(8.0) },
                right: if compact { px(12.0) } else { px(14.0) },
                bottom: if compact { px(3.0) } else { px(4.0) },
                left: if compact { px(12.0) } else { px(14.0) },
            },
            group_font_size: px(11.5),
            group_font_weight: 600,
            group_fg: palette.foreground_muted,
            empty_min_height: px(88.0),
            empty_padding_x: px(16.0),
            empty_padding_y: px(24.0),
            empty_font_size: px(13.5),
            empty_fg: palette.foreground_muted,
            footer_padding_x: px(14.0),
            footer_padding_y: px(8.0),
            footer_gap: px(12.0),
            footer_bg: Fill::Solid(palette.surface),
            footer_font_size: px(11.5),
            footer_fg: palette.foreground_muted,
            item_min_height: if compact { px(30.0) } else { px(36.0) },
        }
    }
}

/// Resolved visual style for a command row inside [`crate::CommandPalette`].
#[derive(Clone, Debug, PartialEq)]
pub struct CommandItemStyle {
    /// Row minimum height.
    pub min_height: Pixels,
    /// Horizontal padding.
    pub padding_x: Pixels,
    /// Vertical padding.
    pub padding_y: Pixels,
    /// Gap between icon, label stack, and shortcut badge.
    pub gap: Pixels,
    /// Row corner radius.
    pub radius: Pixels,
    /// Row background fill.
    pub bg: Fill,
    /// Primary title foreground color.
    pub fg: Rgba,
    /// Title font size.
    pub font_size: Pixels,
    /// Title font weight.
    pub font_weight: u16,
    /// Row opacity.
    pub opacity: f32,
    /// Pointer cursor.
    pub cursor: Cursor,
    /// Description text color.
    pub description_fg: Rgba,
    /// Description font size.
    pub description_font_size: Pixels,
    /// Leading icon size.
    pub icon_size: Pixels,
    /// Leading icon color.
    pub icon_fg: Rgba,
    /// Shortcut badge horizontal padding.
    pub shortcut_padding_x: Pixels,
    /// Shortcut badge vertical padding.
    pub shortcut_padding_y: Pixels,
    /// Shortcut badge corner radius.
    pub shortcut_radius: Pixels,
    /// Shortcut badge border thickness.
    pub shortcut_border_width: Pixels,
    /// Shortcut badge border color.
    pub shortcut_border_color: Rgba,
    /// Shortcut badge background fill.
    pub shortcut_bg: Fill,
    /// Shortcut badge font size.
    pub shortcut_font_size: Pixels,
    /// Shortcut badge font weight.
    pub shortcut_font_weight: u16,
    /// Shortcut badge text color.
    pub shortcut_fg: Rgba,
}

impl CommandItemStyle {
    /// Derives default [`CommandItemStyle`] from `palette`.
    pub fn from_palette(
        palette: ThemePalette,
        _mode: ThemeMode,
        spec: CommandPaletteSpec<'_>,
        state: CommandItemState,
    ) -> Self {
        let compact = spec.variant == Some("compact");
        let (bg, fg, desc_fg, icon_fg, sc_bg, sc_border, sc_fg, opacity) = if state.disabled {
            (
                TRANSPARENT,
                palette.foreground_disabled,
                palette.foreground_disabled,
                palette.foreground_disabled,
                palette.surface,
                palette.divider,
                palette.foreground_disabled,
                0.5,
            )
        } else if state.active {
            (
                palette.primary_subtle,
                palette.primary,
                color_with_alpha(palette.primary, 0.8),
                palette.primary,
                palette.primary_subtle,
                color_with_alpha(palette.primary, 0.35),
                palette.primary,
                1.0,
            )
        } else {
            (
                TRANSPARENT,
                palette.foreground,
                palette.foreground_muted,
                palette.foreground_muted,
                palette.surface,
                palette.border,
                palette.foreground_muted,
                1.0,
            )
        };

        Self {
            min_height: if compact { px(30.0) } else { px(36.0) },
            padding_x: if compact { px(8.0) } else { px(10.0) },
            padding_y: if compact { px(5.0) } else { px(7.0) },
            gap: if compact { px(8.0) } else { px(10.0) },
            radius: px(8.0),
            bg: Fill::Solid(bg),
            fg,
            font_size: px(13.5),
            font_weight: 500,
            opacity,
            cursor: if state.disabled {
                Cursor::NotAllowed
            } else {
                Cursor::Pointer
            },
            description_fg: desc_fg,
            description_font_size: px(12.0),
            icon_size: px(16.0),
            icon_fg,
            shortcut_padding_x: px(6.0),
            shortcut_padding_y: px(2.0),
            shortcut_radius: px(5.0),
            shortcut_border_width: px(1.0),
            shortcut_border_color: sc_border,
            shortcut_bg: Fill::Solid(sc_bg),
            shortcut_font_size: px(11.5),
            shortcut_font_weight: 500,
            shortcut_fg: sc_fg,
        }
    }
}

// ============================================================================
// ColorPicker, AlphaSlider, ColorPickerTrigger
// ============================================================================

/// Immutable configuration passed to [`super::WidgetTheme::color_picker_style`] and
/// [`super::WidgetTheme::color_picker_trigger_style`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ColorPickerSpec<'a> {
    /// Optional named variant (`"default"`, `"plain"`).
    pub variant: Option<&'a str>,
    /// Control size tier.
    pub size: ControlSize,
}

/// Interactive state for a [`crate::ColorPickerTrigger`] swatch button.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ColorPickerTriggerState {
    /// Whether the pointer hovers the trigger.
    pub hovered: bool,
    /// Whether the trigger is pressed.
    pub pressed: bool,
    /// Whether keyboard focus-visible is active.
    pub focused: bool,
    /// Whether the associated picker popup is open/active.
    pub active: bool,
    /// Whether the trigger is disabled.
    pub disabled: bool,
}

/// Resolved visual style for [`crate::ColorPicker`] and [`crate::AlphaSlider`].
#[derive(Clone, Debug, PartialEq)]
pub struct ColorPickerStyle {
    /// Root container width.
    pub width: Pixels,
    /// Root container padding.
    pub padding: Pixels,
    /// Gap between SV canvas, hue track, and alpha track.
    pub gap: Pixels,
    /// Root container corner radius.
    pub radius: Pixels,
    /// Root container background fill.
    pub bg: Fill,
    /// Root container border thickness.
    pub border_width: Pixels,
    /// Root container border stroke style.
    pub border_style: BorderStyle,
    /// Root container border color.
    pub border_color: Rgba,
    /// Overall widget opacity.
    pub opacity: f32,
    /// SV canvas height.
    pub area_height: Pixels,
    /// SV canvas corner radius.
    pub area_radius: Pixels,
    /// Hue slider track thickness.
    pub hue_thickness: Pixels,
    /// Hue slider corner radius.
    pub hue_radius: Pixels,
    /// Marker/thumb diameter.
    pub marker_size: Pixels,
    /// Marker/thumb ring color.
    pub marker_color: Rgba,
    /// Alpha slider width (`Auto` fills `100%`).
    pub alpha_width: Length,
    /// Alpha slider height.
    pub alpha_height: Pixels,
    /// Alpha slider corner radius.
    pub alpha_radius: Pixels,
    /// Transparency checkerboard dark tile color.
    pub checker_color: Rgba,
    /// Keyboard focus ring applied to focusable SV/hue/alpha tracks (`2px` default).
    pub focus_ring: FocusRingStyle,
}

impl ColorPickerStyle {
    /// Derives default [`ColorPickerStyle`] from `palette`.
    pub fn from_palette(
        palette: ThemePalette,
        mode: ThemeMode,
        spec: ColorPickerSpec<'_>,
        disabled: bool,
    ) -> Self {
        let (width, padding, gap, area_h, hue_t, marker_sz, alpha_h, alpha_r) = match spec.size {
            ControlSize::Sm => (
                px(236.0),
                px(10.0),
                px(10.0),
                px(168.0),
                px(20.0),
                px(14.0),
                px(14.0),
                px(7.0),
            ),
            ControlSize::Md => (
                px(296.0),
                px(14.0),
                px(12.0),
                px(220.0),
                px(24.0),
                px(16.0),
                px(18.0),
                px(9.0),
            ),
            ControlSize::Lg => (
                px(344.0),
                px(16.0),
                px(14.0),
                px(264.0),
                px(28.0),
                px(18.0),
                px(22.0),
                px(11.0),
            ),
        };

        let plain = spec.variant == Some("plain");
        Self {
            width,
            padding: if plain { px(0.0) } else { padding },
            gap,
            radius: if plain { px(0.0) } else { px(12.0) },
            bg: Fill::Solid(if plain { TRANSPARENT } else { palette.surface }),
            border_width: if plain { px(0.0) } else { px(1.0) },
            border_style: if plain {
                BorderStyle::None
            } else {
                BorderStyle::Solid
            },
            border_color: if plain { TRANSPARENT } else { palette.border },
            opacity: if disabled { 0.55 } else { 1.0 },
            area_height: area_h,
            area_radius: px(8.0),
            hue_thickness: hue_t,
            hue_radius: px(hue_t.get() * 0.5),
            marker_size: marker_sz,
            marker_color: rgb(0xffffff),
            alpha_width: Length::Auto,
            alpha_height: alpha_h,
            alpha_radius: alpha_r,
            checker_color: if mode.is_dark() {
                Rgba::new(255, 255, 255, 42)
            } else {
                Rgba::new(120, 128, 140, 68)
            },
            focus_ring: FocusRingStyle::solid(palette.focus_ring, px(2.0), px(2.0)),
        }
    }
}

/// Resolved visual style for a [`crate::ColorPickerTrigger`] swatch button.
#[derive(Clone, Debug, PartialEq)]
pub struct ColorPickerTriggerStyle {
    /// Button height (`Sm=28px`, `Md=36px`, `Lg=44px` default).
    pub height: Pixels,
    /// Leading horizontal padding.
    pub padding_left: Pixels,
    /// Trailing horizontal padding when a label is displayed.
    pub padding_right: Pixels,
    /// Gap between swatch and label.
    pub gap: Pixels,
    /// Trigger corner radius.
    pub radius: Pixels,
    /// Trigger background fill.
    pub bg: Fill,
    /// Label foreground color.
    pub fg: Rgba,
    /// Label font size.
    pub font_size: Pixels,
    /// Label font weight.
    pub font_weight: u16,
    /// Trigger border thickness.
    pub border_width: Pixels,
    /// Trigger border stroke style.
    pub border_style: BorderStyle,
    /// Trigger border color.
    pub border_color: Rgba,
    /// Trigger opacity.
    pub opacity: f32,
    /// Keyboard focus ring.
    pub focus_ring: FocusRingStyle,
    /// Color swatch square side length.
    pub swatch_size: Pixels,
    /// Color swatch corner radius.
    pub swatch_radius: Pixels,
    /// Color swatch border color.
    pub swatch_border_color: Rgba,
    /// Transparency checkerboard color inside the swatch.
    pub checker_color: Rgba,
}

impl ColorPickerTriggerStyle {
    /// Derives default [`ColorPickerTriggerStyle`] from `palette`.
    pub fn from_palette(
        palette: ThemePalette,
        mode: ThemeMode,
        spec: ColorPickerSpec<'_>,
        state: ColorPickerTriggerState,
    ) -> Self {
        let (height, pl, pr, gap, radius, font_size, swatch_size, swatch_r) = match spec.size {
            ControlSize::Sm => (
                px(28.0),
                px(4.0),
                px(8.0),
                px(6.0),
                px(6.0),
                px(12.5),
                px(18.0),
                px(4.0),
            ),
            ControlSize::Md => (
                px(36.0),
                px(6.0),
                px(10.0),
                px(8.0),
                px(8.0),
                px(13.5),
                px(24.0),
                px(6.0),
            ),
            ControlSize::Lg => (
                px(44.0),
                px(6.0),
                px(10.0),
                px(10.0),
                px(9.0),
                px(15.0),
                px(32.0),
                px(7.0),
            ),
        };

        let border_color = if state.disabled {
            palette.divider
        } else if state.active {
            palette.primary
        } else if state.hovered || state.pressed {
            palette.border_strong
        } else {
            palette.border
        };

        Self {
            height,
            padding_left: pl,
            padding_right: pr,
            gap,
            radius,
            bg: Fill::Solid(palette.surface),
            fg: if state.disabled {
                palette.foreground_disabled
            } else {
                palette.foreground
            },
            font_size,
            font_weight: 500,
            border_width: px(1.0),
            border_style: BorderStyle::Solid,
            border_color,
            opacity: if state.disabled { 0.5 } else { 1.0 },
            focus_ring: if state.focused && !state.disabled {
                FocusRingStyle::solid(palette.focus_ring, px(2.0), px(2.0))
            } else {
                FocusRingStyle::NONE
            },
            swatch_size,
            swatch_radius: swatch_r,
            swatch_border_color: palette.divider,
            checker_color: if mode.is_dark() {
                Rgba::new(255, 255, 255, 52)
            } else {
                Rgba::new(120, 128, 140, 80)
            },
        }
    }
}

// ============================================================================
// TagsInput
// ============================================================================

/// Immutable configuration passed to [`super::WidgetTheme::tags_input_style`],
/// [`super::WidgetTheme::tag_chip_style`], and [`super::WidgetTheme::tag_suggestion_style`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TagsInputSpec<'a> {
    /// Optional named variant (`"outline"`, `"filled"`, `"subtle"`, `"invalid"`).
    pub variant: Option<&'a str>,
    /// Control size tier.
    pub size: ControlSize,
    /// Whether the input expands to `100%` width.
    pub full_width: bool,
    /// Whether tag chips render with pill (`999px`) corners.
    pub pill_tags: bool,
}

/// Interactive frame state for [`crate::TagsInput`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TagsInputFrameState {
    /// Whether the pointer hovers the input frame.
    pub hovered: bool,
    /// Whether the inline editor or chip holds focus.
    pub focused: bool,
    /// Whether keyboard focus-visible is active.
    pub focus_visible: bool,
    /// Whether the widget is disabled.
    pub disabled: bool,
    /// Whether validation or an active error marks the frame invalid.
    pub invalid: bool,
    /// Whether the clear-all button is hovered.
    pub clear_hovered: bool,
    /// Whether the clear-all button is pressed.
    pub clear_pressed: bool,
}

/// Interactive state for an individual chip inside [`crate::TagsInput`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TagChipState {
    /// Whether the pointer hovers the chip.
    pub hovered: bool,
    /// Whether this chip is selected via keyboard navigation.
    pub selected: bool,
    /// Whether the widget is disabled.
    pub disabled: bool,
    /// Whether the chip's remove `×` button is hovered.
    pub remove_hovered: bool,
    /// Whether the chip's remove `×` button is pressed.
    pub remove_pressed: bool,
}

/// Interactive state for a suggestion row in the [`crate::TagsInput`] autocomplete popup.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TagSuggestionState {
    /// Whether this suggestion row is highlighted/hovered.
    pub highlighted: bool,
    /// Whether this suggestion row is disabled.
    pub disabled: bool,
}

/// Resolved frame, editor, clear button, and popup chrome style for [`crate::TagsInput`].
#[derive(Clone, Debug, PartialEq)]
pub struct TagsInputStyle {
    /// Outer container width.
    pub width: Length,
    /// Minimum container width.
    pub min_width: Pixels,
    /// Minimum container height.
    pub min_height: Pixels,
    /// Inner frame padding.
    pub padding: Edges<Pixels>,
    /// Gap between chips and inline editor.
    pub gap: Pixels,
    /// Frame corner radius.
    pub radius: Pixels,
    /// Frame background fill.
    pub bg: Fill,
    /// Frame default foreground color.
    pub fg: Rgba,
    /// Frame border thickness.
    pub border_width: Pixels,
    /// Frame border stroke style.
    pub border_style: BorderStyle,
    /// Frame border color.
    pub border_color: Rgba,
    /// Overall frame opacity.
    pub opacity: f32,
    /// Keyboard focus ring.
    pub focus_ring: FocusRingStyle,
    /// Inline editor minimum width.
    pub input_min_width: Pixels,
    /// Inline editor font size.
    pub input_font_size: Pixels,
    /// Inline editor font weight.
    pub input_font_weight: u16,
    /// Inline editor text color.
    pub input_fg: Rgba,
    /// Inline editor placeholder text color.
    pub placeholder_fg: Rgba,
    /// Inline editor caret color.
    pub caret_fg: Rgba,
    /// Inline editor caret thickness.
    pub caret_width: Pixels,
    /// Inline editor selection fill.
    pub selection_bg: Rgba,
    /// Target chip / editor row height.
    pub chip_height: Pixels,
    /// Clear-all button square size.
    pub clear_size: Pixels,
    /// Clear-all button corner radius.
    pub clear_radius: Pixels,
    /// Clear-all button background fill.
    pub clear_bg: Fill,
    /// Clear-all / prefix icon foreground color.
    pub clear_fg: Rgba,
    /// Suggestions popup horizontal padding.
    pub popup_padding_x: Pixels,
    /// Suggestions popup vertical padding.
    pub popup_padding_y: Pixels,
    /// Suggestions popup corner radius.
    pub popup_radius: Pixels,
    /// Suggestions popup border thickness.
    pub popup_border_width: Pixels,
    /// Suggestions popup border stroke style.
    pub popup_border_style: BorderStyle,
    /// Suggestions popup border color.
    pub popup_border_color: Rgba,
    /// Suggestions popup surface fill.
    pub popup_bg: Fill,
    /// Suggestions popup elevation shadows.
    pub popup_shadows: Rc<[BoxShadow]>,
    /// Group header minimum height.
    pub group_min_height: Pixels,
    /// Group header padding.
    pub group_padding: Edges<Pixels>,
    /// Group header font size.
    pub group_font_size: Pixels,
    /// Group header font weight.
    pub group_font_weight: u16,
    /// Group header foreground color.
    pub group_fg: Rgba,
    /// Empty-state horizontal padding.
    pub empty_padding_x: Pixels,
    /// Empty-state vertical padding.
    pub empty_padding_y: Pixels,
    /// Empty-state font size.
    pub empty_font_size: Pixels,
    /// Empty-state foreground color.
    pub empty_fg: Rgba,
    /// Minimum suggestion row height used for popup sizing.
    pub option_min_height: Pixels,
}

impl TagsInputStyle {
    /// Derives default [`TagsInputStyle`] from `palette`.
    pub fn from_palette(
        palette: ThemePalette,
        mode: ThemeMode,
        spec: TagsInputSpec<'_>,
        state: TagsInputFrameState,
    ) -> Self {
        let (min_h, px_pad, py_pad, gap, chip_h, input_sz, clear_sz) = match spec.size {
            ControlSize::Sm => (
                px(28.0),
                px(7.0),
                px(3.0),
                px(4.0),
                px(20.0),
                px(12.5),
                px(18.0),
            ),
            ControlSize::Md => (
                px(36.0),
                px(8.0),
                px(4.0),
                px(6.0),
                px(24.0),
                px(13.5),
                px(20.0),
            ),
            ControlSize::Lg => (
                px(44.0),
                px(10.0),
                px(6.0),
                px(8.0),
                px(28.0),
                px(14.5),
                px(22.0),
            ),
        };

        let hover_bg = color_mix(palette.surface, palette.foreground, 0.06);
        let pressed_bg = color_mix(palette.surface, palette.foreground, 0.12);
        let filled = spec.variant == Some("filled");
        let subtle = spec.variant == Some("subtle");
        let invalid = state.invalid || spec.variant == Some("invalid");

        let (bg, border_color, opacity) = if state.disabled {
            (palette.surface_sunken, palette.divider, 0.65)
        } else if invalid {
            let base = if filled {
                palette.surface_sunken
            } else if subtle {
                TRANSPARENT
            } else {
                palette.surface
            };
            (base, palette.error, 1.0)
        } else if state.focused || state.focus_visible {
            if subtle {
                (hover_bg, palette.border, 1.0)
            } else {
                (palette.surface, palette.primary, 1.0)
            }
        } else if state.hovered {
            if subtle {
                (hover_bg, TRANSPARENT, 1.0)
            } else if filled {
                (hover_bg, palette.border_strong, 1.0)
            } else {
                (palette.surface, palette.border_strong, 1.0)
            }
        } else if subtle {
            (TRANSPARENT, TRANSPARENT, 1.0)
        } else if filled {
            (palette.surface_sunken, palette.divider, 1.0)
        } else {
            (palette.surface, palette.border, 1.0)
        };

        let (clear_bg, clear_fg) = if state.disabled {
            (TRANSPARENT, palette.foreground_disabled)
        } else if state.clear_pressed {
            (pressed_bg, palette.foreground)
        } else if state.clear_hovered {
            (hover_bg, palette.foreground)
        } else {
            (TRANSPARENT, palette.foreground_muted)
        };

        let focus_ring = if state.focus_visible && !state.disabled {
            FocusRingStyle::solid(
                if invalid {
                    color_with_alpha(palette.error, 0.35)
                } else {
                    palette.focus_ring
                },
                px(2.0),
                px(1.0),
            )
        } else {
            FocusRingStyle::NONE
        };

        Self {
            width: if spec.full_width {
                percent(100.0)
            } else {
                px(320.0).into()
            },
            min_width: px(160.0),
            min_height: min_h,
            padding: Edges {
                top: py_pad,
                right: px_pad,
                bottom: py_pad,
                left: px_pad,
            },
            gap,
            radius: px(8.0),
            bg: Fill::Solid(bg),
            fg: if state.disabled {
                palette.foreground_disabled
            } else {
                palette.foreground
            },
            border_width: px(1.0),
            border_style: BorderStyle::Solid,
            border_color,
            opacity,
            focus_ring,
            input_min_width: px(88.0),
            input_font_size: input_sz,
            input_font_weight: 400,
            input_fg: if state.disabled {
                palette.foreground_disabled
            } else {
                palette.foreground
            },
            placeholder_fg: palette.foreground_muted,
            caret_fg: palette.primary,
            caret_width: px(1.5),
            selection_bg: color_with_alpha(palette.primary, 0.22),
            chip_height: chip_h,
            clear_size: clear_sz,
            clear_radius: px(4.0),
            clear_bg: Fill::Solid(clear_bg),
            clear_fg,
            popup_padding_x: px(4.0),
            popup_padding_y: px(4.0),
            popup_radius: px(8.0),
            popup_border_width: px(1.0),
            popup_border_style: BorderStyle::Solid,
            popup_border_color: palette.divider,
            popup_bg: Fill::Solid(palette.surface_raised),
            popup_shadows: default_popover_shadows(mode),
            group_min_height: px(24.0),
            group_padding: Edges {
                top: px(6.0),
                right: px(10.0),
                bottom: px(3.0),
                left: px(10.0),
            },
            group_font_size: px(11.5),
            group_font_weight: 600,
            group_fg: palette.foreground_muted,
            empty_padding_x: px(12.0),
            empty_padding_y: px(14.0),
            empty_font_size: px(13.0),
            empty_fg: palette.foreground_muted,
            option_min_height: px(32.0),
        }
    }
}

/// Resolved visual style for an individual chip inside [`crate::TagsInput`].
#[derive(Clone, Debug, PartialEq)]
pub struct TagChipStyle {
    /// Chip height.
    pub height: Pixels,
    /// Leading horizontal padding.
    pub padding_left: Pixels,
    /// Trailing horizontal padding.
    pub padding_right: Pixels,
    /// Gap between label and remove button.
    pub gap: Pixels,
    /// Chip corner radius (`999px` when `pill_tags` is set).
    pub radius: Pixels,
    /// Chip background fill.
    pub bg: Fill,
    /// Chip border thickness.
    pub border_width: Pixels,
    /// Chip border stroke style.
    pub border_style: BorderStyle,
    /// Chip border color.
    pub border_color: Rgba,
    /// Chip opacity.
    pub opacity: f32,
    /// Chip label color.
    pub label_fg: Rgba,
    /// Chip label font size.
    pub label_size: Pixels,
    /// Chip label font weight.
    pub label_weight: u16,
    /// Remove button square size.
    pub remove_size: Pixels,
    /// Remove button corner radius.
    pub remove_radius: Pixels,
    /// Remove button background fill.
    pub remove_bg: Fill,
    /// Remove icon foreground color.
    pub remove_fg: Rgba,
}

impl TagChipStyle {
    /// Derives default [`TagChipStyle`] from `palette`.
    pub fn from_palette(
        palette: ThemePalette,
        _mode: ThemeMode,
        spec: TagsInputSpec<'_>,
        state: TagChipState,
    ) -> Self {
        let (h, pl, pr, gap, label_sz, remove_sz) = match spec.size {
            ControlSize::Sm => (px(20.0), px(6.0), px(3.0), px(3.0), px(11.5), px(14.0)),
            ControlSize::Md => (px(24.0), px(8.0), px(4.0), px(4.0), px(12.5), px(16.0)),
            ControlSize::Lg => (px(28.0), px(10.0), px(5.0), px(5.0), px(13.5), px(18.0)),
        };

        let hover_bg = color_mix(palette.surface, palette.foreground, 0.08);
        let pressed_bg = color_mix(palette.surface, palette.foreground, 0.14);

        let (bg, border_color, label_fg, opacity) = if state.disabled {
            (
                palette.surface_sunken,
                palette.divider,
                palette.foreground_disabled,
                0.6,
            )
        } else if state.selected {
            (
                palette.primary_subtle,
                color_with_alpha(palette.primary, 0.4),
                palette.primary,
                1.0,
            )
        } else if state.hovered {
            (hover_bg, palette.border, palette.foreground, 1.0)
        } else {
            (
                palette.surface_sunken,
                palette.divider,
                palette.foreground,
                1.0,
            )
        };

        let (remove_bg, remove_fg) = if state.disabled {
            (TRANSPARENT, palette.foreground_disabled)
        } else if state.remove_hovered || state.remove_pressed {
            (
                pressed_bg,
                if state.selected {
                    palette.primary
                } else {
                    palette.foreground
                },
            )
        } else if state.selected {
            (TRANSPARENT, palette.primary)
        } else {
            (TRANSPARENT, palette.foreground_muted)
        };

        Self {
            height: h,
            padding_left: pl,
            padding_right: pr,
            gap,
            radius: if spec.pill_tags { px(999.0) } else { px(6.0) },
            bg: Fill::Solid(bg),
            border_width: px(1.0),
            border_style: BorderStyle::Solid,
            border_color,
            opacity,
            label_fg,
            label_size: label_sz,
            label_weight: 500,
            remove_size: remove_sz,
            remove_radius: px(4.0),
            remove_bg: Fill::Solid(remove_bg),
            remove_fg,
        }
    }
}

/// Resolved visual style for a suggestion row inside [`crate::TagsInput`].
#[derive(Clone, Debug, PartialEq)]
pub struct TagSuggestionStyle {
    /// Minimum row height.
    pub min_height: Pixels,
    /// Horizontal padding.
    pub padding_x: Pixels,
    /// Vertical padding.
    pub padding_y: Pixels,
    /// Gap between icon and text stack.
    pub gap: Pixels,
    /// Row corner radius.
    pub radius: Pixels,
    /// Row background fill.
    pub bg: Fill,
    /// Row opacity.
    pub opacity: f32,
    /// Label text color.
    pub fg: Rgba,
    /// Label font size.
    pub font_size: Pixels,
    /// Label font weight.
    pub font_weight: u16,
    /// Description text color.
    pub description_fg: Rgba,
    /// Description font size.
    pub description_font_size: Pixels,
    /// Leading icon size.
    pub icon_size: Pixels,
    /// Leading icon color.
    pub icon_fg: Rgba,
    /// Pointer cursor.
    pub cursor: Cursor,
}

impl TagSuggestionStyle {
    /// Derives default [`TagSuggestionStyle`] from `palette`.
    pub fn from_palette(
        palette: ThemePalette,
        _mode: ThemeMode,
        _spec: TagsInputSpec<'_>,
        state: TagSuggestionState,
    ) -> Self {
        let hover_bg = color_mix(palette.surface, palette.foreground, 0.06);
        let (bg, fg, desc_fg, opacity) = if state.disabled {
            (
                TRANSPARENT,
                palette.foreground_disabled,
                palette.foreground_disabled,
                0.55,
            )
        } else if state.highlighted {
            (hover_bg, palette.foreground, palette.foreground_muted, 1.0)
        } else {
            (
                TRANSPARENT,
                palette.foreground,
                palette.foreground_muted,
                1.0,
            )
        };

        Self {
            min_height: px(32.0),
            padding_x: px(10.0),
            padding_y: px(6.0),
            gap: px(8.0),
            radius: px(6.0),
            bg: Fill::Solid(bg),
            opacity,
            fg,
            font_size: px(13.5),
            font_weight: 400,
            description_fg: desc_fg,
            description_font_size: px(12.0),
            icon_size: px(15.0),
            icon_fg: fg,
            cursor: if state.disabled {
                Cursor::NotAllowed
            } else {
                Cursor::Pointer
            },
        }
    }
}

// ============================================================================
// ReorderableList
// ============================================================================

/// Immutable configuration passed to [`super::WidgetTheme::reorderable_list_style`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReorderableListSpec<'a> {
    /// Optional named variant (`"default"`, `"plain"`).
    pub variant: Option<&'a str>,
}

/// Interactive state for a row inside [`crate::ReorderableList`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReorderRowState {
    /// Whether this row is actively being dragged.
    pub dragging: bool,
    /// Whether keyboard focus-visible is active on this row.
    pub focused: bool,
    /// Whether the pointer hovers the drag handle.
    pub handle_hovered: bool,
}

/// Resolved visual style for a [`crate::ReorderableList`] viewport, row card, and drag handle.
#[derive(Clone, Debug, PartialEq)]
pub struct ReorderableListStyle {
    /// Outer viewport corner radius.
    pub viewport_radius: Pixels,
    /// Outer viewport background fill.
    pub viewport_bg: Fill,
    /// Track inner padding.
    pub viewport_padding: Pixels,
    /// Vertical gap between rows (`8px` default).
    pub viewport_gap: Pixels,
    /// Row card corner radius.
    pub row_radius: Pixels,
    /// Row card background fill.
    pub row_bg: Fill,
    /// Row card border thickness (`1px` default, `0px` for `"plain"`).
    pub row_border_width: Pixels,
    /// Row card border stroke style.
    pub row_border_style: BorderStyle,
    /// Row card border color.
    pub row_border_color: Rgba,
    /// Row elevation shadows (elevated while dragging).
    pub row_shadows: Rc<[BoxShadow]>,
    /// Keyboard focus ring applied to the outer row shell (`2px` when `focused`).
    pub row_focus_ring: FocusRingStyle,
    /// Default 6-dot handle inner padding.
    pub handle_padding: Pixels,
    /// Default 6-dot handle corner radius.
    pub handle_radius: Pixels,
    /// Default 6-dot handle background fill.
    pub handle_bg: Fill,
    /// Default 6-dot handle glyph color.
    pub handle_fg: Rgba,
}

impl ReorderableListStyle {
    /// Derives default [`ReorderableListStyle`] from `palette`.
    pub fn from_palette(
        palette: ThemePalette,
        mode: ThemeMode,
        spec: ReorderableListSpec<'_>,
        state: ReorderRowState,
    ) -> Self {
        let plain = spec.variant == Some("plain");
        let hover_bg = color_mix(palette.surface, palette.foreground, 0.06);

        let (row_bg, row_bw, row_bs, row_bc, row_shadows) = if state.dragging {
            (
                palette.primary_subtle,
                px(1.0),
                BorderStyle::Solid,
                palette.primary,
                default_drag_shadows(mode),
            )
        } else if plain {
            (
                TRANSPARENT,
                px(0.0),
                BorderStyle::None,
                TRANSPARENT,
                Rc::from([]),
            )
        } else {
            (
                palette.surface,
                px(1.0),
                BorderStyle::Solid,
                palette.border,
                Rc::from([]),
            )
        };

        Self {
            viewport_radius: px(10.0),
            viewport_bg: Fill::Solid(TRANSPARENT),
            viewport_padding: px(4.0),
            viewport_gap: px(8.0),
            row_radius: if plain { px(8.0) } else { px(10.0) },
            row_bg: Fill::Solid(row_bg),
            row_border_width: row_bw,
            row_border_style: row_bs,
            row_border_color: row_bc,
            row_shadows,
            row_focus_ring: if state.focused {
                FocusRingStyle::solid(palette.focus_ring, px(2.0), px(2.0))
            } else {
                FocusRingStyle::NONE
            },
            handle_padding: px(6.0),
            handle_radius: px(6.0),
            handle_bg: Fill::Solid(if state.handle_hovered {
                hover_bg
            } else {
                TRANSPARENT
            }),
            handle_fg: if state.handle_hovered {
                palette.foreground
            } else {
                palette.foreground_secondary
            },
        }
    }
}

// ============================================================================
// TabStrip
// ============================================================================

/// Immutable configuration passed to [`super::WidgetTheme::tab_strip_style`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TabStripSpec<'a> {
    /// Optional named variant (`"chrome"`, `"default"`, `"pill"`, `"compact"`).
    pub variant: Option<&'a str>,
    /// Control size tier.
    pub size: ControlSize,
}

/// Fill/ink pair for interactive chrome buttons inside [`crate::TabStrip`].
#[derive(Clone, Debug, PartialEq)]
pub struct TabStripButtonPaint {
    /// Button background fill.
    pub bg: Fill,
    /// Icon foreground color.
    pub fg: Rgba,
}

/// Fill/ink/opacity tuple for resting, hovered, or selected tabs inside [`crate::TabStrip`].
#[derive(Clone, Debug, PartialEq)]
pub struct TabStripTabPaint {
    /// Tab background fill.
    pub bg: Fill,
    /// Tab title & icon ink color.
    pub fg: Rgba,
    /// Tab opacity.
    pub opacity: f32,
}

/// Resolved visual style for a [`crate::TabStrip`] bar, tabs, drop indicator, and hover preview card.
#[derive(Clone, Debug, PartialEq)]
pub struct TabStripStyle {
    /// Total strip height.
    pub height: Pixels,
    /// Strip background fill.
    pub root_bg: Fill,
    /// Gap between tab track and add button.
    pub root_gap: Pixels,
    /// Outer strip horizontal padding.
    pub root_padding_x: Pixels,
    /// Inner tab track horizontal padding.
    pub track_padding_x: Pixels,
    /// Gap between adjacent tabs.
    pub track_gap: Pixels,
    /// Individual tab height.
    pub tab_height: Pixels,
    /// Individual tab horizontal padding.
    pub tab_padding_x: Pixels,
    /// Gap inside a tab between icon, title, and close button.
    pub tab_gap: Pixels,
    /// Tab corner radius (top corners when using chrome wings, all corners otherwise).
    pub tab_radius: Pixels,
    /// Whether tabs render concave bottom chrome wings (`false` renders standalone pill/rounded tabs).
    pub chrome_wings: bool,
    /// Resting inactive tab paint.
    pub tab_rest: TabStripTabPaint,
    /// Hovered inactive tab paint.
    pub tab_hover: TabStripTabPaint,
    /// Active/selected tab paint.
    pub tab_selected: TabStripTabPaint,
    /// Opacity multiplier for disabled tabs.
    pub tab_disabled_opacity: f32,
    /// Tab label font size.
    pub label_font_size: Pixels,
    /// Tab label font weight.
    pub label_font_weight: u16,
    /// Close button square size.
    pub close_size: Pixels,
    /// Close button corner radius.
    pub close_radius: Pixels,
    /// Resting close button paint.
    pub close_rest: TabStripButtonPaint,
    /// Hovered close button paint.
    pub close_hover: TabStripButtonPaint,
    /// Inter-tab vertical divider width.
    pub divider_width: Pixels,
    /// Inter-tab vertical divider height.
    pub divider_height: Pixels,
    /// Inter-tab vertical divider color.
    pub divider_bg: Rgba,
    /// Add-tab (`+`) button square size.
    pub add_size: Pixels,
    /// Add-tab (`+`) button corner radius.
    pub add_radius: Pixels,
    /// Resting add-tab button paint.
    pub add_rest: TabStripButtonPaint,
    /// Hovered add-tab button paint.
    pub add_hover: TabStripButtonPaint,
    /// Pressed add-tab button paint.
    pub add_pressed: TabStripButtonPaint,
    /// External drag drop-indicator background fill.
    pub drop_bg: Rgba,
    /// External drag drop-indicator border thickness.
    pub drop_border_width: Pixels,
    /// External drag drop-indicator border stroke style.
    pub drop_border_style: BorderStyle,
    /// External drag drop-indicator border and center pill color.
    pub drop_border_color: Rgba,
    /// External drag drop-indicator corner radius.
    pub drop_radius: Pixels,
    /// Hover preview card width (`256px` default).
    pub preview_width: Pixels,
    /// Hover preview card padding.
    pub preview_padding: Pixels,
    /// Hover preview card vertical gap.
    pub preview_gap: Pixels,
    /// Hover preview card corner radius.
    pub preview_radius: Pixels,
    /// Hover preview card surface fill.
    pub preview_bg: Fill,
    /// Hover preview card border thickness.
    pub preview_border_width: Pixels,
    /// Hover preview card border color.
    pub preview_border_color: Rgba,
    /// Hover preview card title ink.
    pub preview_fg: Rgba,
    /// Hover preview card subtitle/metadata ink.
    pub preview_muted_fg: Rgba,
    /// Hover preview card elevation shadows.
    pub preview_shadows: Rc<[BoxShadow]>,
}

impl TabStripStyle {
    /// Derives default [`TabStripStyle`] from `palette`.
    pub fn from_palette(palette: ThemePalette, mode: ThemeMode, spec: TabStripSpec<'_>) -> Self {
        let hover_bg = color_mix(palette.surface, palette.foreground, 0.06);
        let pressed_bg = color_mix(palette.surface, palette.foreground, 0.12);

        let mut style = Self {
            height: px(38.0),
            root_bg: Fill::Solid(TRANSPARENT),
            root_gap: px(4.0),
            root_padding_x: px(4.0),
            track_padding_x: px(8.0),
            track_gap: px(1.0),
            tab_height: px(32.0),
            tab_padding_x: px(10.0),
            tab_gap: px(8.0),
            tab_radius: px(10.0),
            chrome_wings: !matches!(spec.variant, Some("pill" | "compact")),
            tab_rest: TabStripTabPaint {
                bg: Fill::Solid(TRANSPARENT),
                fg: palette.foreground_muted,
                opacity: 1.0,
            },
            tab_hover: TabStripTabPaint {
                bg: Fill::Solid(hover_bg),
                fg: palette.foreground,
                opacity: 1.0,
            },
            tab_selected: TabStripTabPaint {
                bg: Fill::Solid(palette.surface),
                fg: palette.foreground,
                opacity: 1.0,
            },
            tab_disabled_opacity: 0.45,
            label_font_size: px(13.0),
            label_font_weight: 500,
            close_size: px(18.0),
            close_radius: px(9.0),
            close_rest: TabStripButtonPaint {
                bg: Fill::Solid(TRANSPARENT),
                fg: palette.foreground_muted,
            },
            close_hover: TabStripButtonPaint {
                bg: Fill::Solid(pressed_bg),
                fg: palette.foreground,
            },
            divider_width: px(1.0),
            divider_height: px(16.0),
            divider_bg: palette.border,
            add_size: px(26.0),
            add_radius: px(13.0),
            add_rest: TabStripButtonPaint {
                bg: Fill::Solid(TRANSPARENT),
                fg: palette.foreground_muted,
            },
            add_hover: TabStripButtonPaint {
                bg: Fill::Solid(hover_bg),
                fg: palette.foreground,
            },
            add_pressed: TabStripButtonPaint {
                bg: Fill::Solid(pressed_bg),
                fg: palette.foreground,
            },
            drop_bg: color_with_alpha(palette.primary, 0.20),
            drop_border_width: px(1.5),
            drop_border_style: BorderStyle::Dashed,
            drop_border_color: palette.primary,
            drop_radius: px(8.0),
            preview_width: px(256.0),
            preview_padding: px(12.0),
            preview_gap: px(4.0),
            preview_radius: px(12.0),
            preview_bg: Fill::Solid(palette.surface_raised),
            preview_border_width: px(1.0),
            preview_border_color: palette.divider,
            preview_fg: palette.foreground,
            preview_muted_fg: palette.foreground_muted,
            preview_shadows: default_popover_shadows(mode),
        };

        match spec.size {
            ControlSize::Sm => {
                style.height = px(30.0);
                style.tab_height = px(26.0);
                style.tab_padding_x = px(8.0);
                style.tab_gap = px(6.0);
                style.tab_radius = px(6.0);
                style.label_font_size = px(12.0);
                style.close_size = px(16.0);
                style.close_radius = px(8.0);
                style.add_size = px(22.0);
                style.add_radius = px(11.0);
            }
            ControlSize::Md => {}
            ControlSize::Lg => {
                style.height = px(44.0);
                style.tab_height = px(36.0);
                style.tab_padding_x = px(12.0);
                style.tab_gap = px(8.0);
                style.tab_radius = px(11.0);
                style.label_font_size = px(14.0);
                style.close_size = px(20.0);
                style.close_radius = px(10.0);
                style.add_size = px(30.0);
                style.add_radius = px(15.0);
            }
        }

        match spec.variant {
            Some("pill") => {
                style.height = px(36.0);
                style.track_gap = px(4.0);
                style.track_padding_x = px(4.0);
                style.tab_height = px(28.0);
                style.tab_radius = px(8.0);
            }
            Some("compact") => {
                style.height = px(30.0);
                style.tab_height = px(26.0);
                style.tab_padding_x = px(8.0);
                style.tab_gap = px(6.0);
                style.tab_radius = px(6.0);
                style.label_font_size = px(12.0);
                style.close_size = px(16.0);
                style.close_radius = px(8.0);
                style.add_size = px(22.0);
                style.add_radius = px(11.0);
            }
            _ => {}
        }

        style
    }
}

// ============================================================================
// Table
// ============================================================================

/// Immutable configuration passed to [`super::WidgetTheme::table_style`],
/// [`super::WidgetTheme::table_header_cell_style`], [`super::WidgetTheme::table_row_style`],
/// and [`super::WidgetTheme::table_checkbox_style`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TableSpec<'a> {
    /// Optional named variant (`"default"`, `"plain"`, `"compact"`, `"comfortable"`).
    pub variant: Option<&'a str>,
    /// Control size tier.
    pub size: ControlSize,
}

/// Interactive state for a sortable/clickable column header cell inside [`crate::Table`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TableHeaderState {
    /// Whether the pointer hovers the header cell.
    pub hovered: bool,
    /// Whether the header cell is pressed.
    pub pressed: bool,
    /// Whether the table is disabled.
    pub disabled: bool,
}

/// Interactive state for a data row inside [`crate::Table`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TableRowState {
    /// Whether the pointer hovers the row.
    pub hovered: bool,
    /// Whether the row is selected.
    pub selected: bool,
    /// Whether keyboard focus-visible highlights this row.
    pub focused: bool,
    /// Whether zebra striping applies to this row (odd display index when `.striped(true)`).
    pub striped: bool,
    /// Whether this row or the table is disabled.
    pub disabled: bool,
}

/// Interactive state for an inline selection checkbox inside [`crate::Table`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TableCheckboxState {
    /// Checkbox tri-state (`Unchecked`, `Checked`, `Mixed`).
    pub checked: Checked,
    /// Whether the pointer hovers the checkbox.
    pub hovered: bool,
    /// Whether the checkbox is disabled.
    pub disabled: bool,
}

impl Default for TableCheckboxState {
    fn default() -> Self {
        Self {
            checked: Checked::Unchecked,
            hovered: false,
            disabled: false,
        }
    }
}

/// Resolved table container, header bar, resize handle, row metrics, and empty-state style.
#[derive(Clone, Debug, PartialEq)]
pub struct TableStyle {
    /// Default outer width.
    pub width: Pixels,
    /// Default outer height.
    pub height: Pixels,
    /// Minimum outer width.
    pub min_width: Pixels,
    /// Minimum outer height.
    pub min_height: Pixels,
    /// Outer corner radius.
    pub radius: Pixels,
    /// Outer surface background fill.
    pub bg: Fill,
    /// Outer border thickness.
    pub border_width: Pixels,
    /// Outer border stroke style.
    pub border_style: BorderStyle,
    /// Outer border color.
    pub border_color: Rgba,
    /// Table opacity.
    pub opacity: f32,
    /// Keyboard focus ring when the table container is focused with no active row.
    pub focus_ring: FocusRingStyle,
    /// Header bar height.
    pub header_height: Pixels,
    /// Header bar background fill.
    pub header_bg: Fill,
    /// Header bar bottom / column divider color.
    pub header_border_color: Rgba,
    /// Column resize hit-strip width (`>= 4px`).
    pub resize_handle_width: Pixels,
    /// Resting hairline column resize separator color.
    pub resize_border_fg: Rgba,
    /// Active/hovered resize handle bar color.
    pub resize_handle_fg: Rgba,
    /// Default data row height.
    pub row_height: Pixels,
    /// Row bottom / column divider color.
    pub row_border_color: Rgba,
    /// Zebra-stripe tint applied to alternating rows when `.striped(true)`.
    pub striped_bg: Rgba,
    /// Data cell horizontal padding.
    pub cell_padding_x: Pixels,
    /// Data cell font size.
    pub cell_font_size: Pixels,
    /// Data cell font weight.
    pub cell_font_weight: u16,
    /// Empty-state horizontal padding.
    pub empty_padding_x: Pixels,
    /// Empty-state vertical padding.
    pub empty_padding_y: Pixels,
    /// Empty-state font size.
    pub empty_font_size: Pixels,
    /// Empty-state text color.
    pub empty_fg: Rgba,
    /// Transition duration for inline checkbox state changes.
    pub transition_duration: Duration,
}

impl TableStyle {
    /// Derives default [`TableStyle`] from `palette`.
    pub fn from_palette(
        palette: ThemePalette,
        mode: ThemeMode,
        spec: TableSpec<'_>,
        focused: bool,
        disabled: bool,
    ) -> Self {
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

        Self {
            width: px(640.0),
            height: px(320.0),
            min_width: px(200.0),
            min_height: px(120.0),
            radius: if plain { px(0.0) } else { px(8.0) },
            bg: Fill::Solid(if plain { TRANSPARENT } else { palette.surface }),
            border_width: if plain { px(0.0) } else { px(1.0) },
            border_style: if plain {
                BorderStyle::None
            } else {
                BorderStyle::Solid
            },
            border_color: if plain { TRANSPARENT } else { palette.border },
            opacity: if disabled { 0.6 } else { 1.0 },
            focus_ring: if focused && !disabled {
                FocusRingStyle::solid(palette.focus_ring, px(2.0), px(1.0))
            } else {
                FocusRingStyle::NONE
            },
            header_height: header_h,
            header_bg: Fill::Solid(palette.surface_sunken),
            header_border_color: palette.divider,
            resize_handle_width: px(6.0),
            resize_border_fg: palette.border,
            resize_handle_fg: palette.primary,
            row_height: row_h,
            row_border_color: palette.divider,
            striped_bg: if mode.is_dark() {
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
            empty_fg: palette.foreground_muted,
            transition_duration: Duration::from_millis(120),
        }
    }
}

/// Resolved visual style for a column header cell inside [`crate::Table`].
#[derive(Clone, Debug, PartialEq)]
pub struct TableHeaderCellStyle {
    /// Horizontal cell padding.
    pub padding_x: Pixels,
    /// Gap between header label and sort chevron.
    pub gap: Pixels,
    /// Header cell background fill.
    pub bg: Fill,
    /// Header text & sort chevron color.
    pub fg: Rgba,
    /// Header font size.
    pub font_size: Pixels,
    /// Header font weight.
    pub font_weight: u16,
}

impl TableHeaderCellStyle {
    /// Derives default [`TableHeaderCellStyle`] from `palette`.
    pub fn from_palette(
        palette: ThemePalette,
        _mode: ThemeMode,
        spec: TableSpec<'_>,
        state: TableHeaderState,
    ) -> Self {
        let compact = spec.variant == Some("compact") || spec.size == ControlSize::Sm;
        let hover_bg = color_mix(palette.surface_sunken, palette.foreground, 0.06);
        let pressed_bg = color_mix(palette.surface_sunken, palette.foreground, 0.12);

        let (bg, fg) = if state.disabled {
            (TRANSPARENT, palette.foreground_disabled)
        } else if state.pressed {
            (pressed_bg, palette.foreground)
        } else if state.hovered {
            (hover_bg, palette.foreground)
        } else {
            (TRANSPARENT, palette.foreground_secondary)
        };

        Self {
            padding_x: if compact { px(8.0) } else { px(12.0) },
            gap: px(6.0),
            bg: Fill::Solid(bg),
            fg,
            font_size: if compact { px(11.5) } else { px(12.5) },
            font_weight: 600,
        }
    }
}

/// Resolved visual style for a single data row inside [`crate::Table`].
#[derive(Clone, Debug, PartialEq)]
pub struct TableRowStyle {
    /// Row background fill.
    pub bg: Fill,
    /// Cell text foreground color.
    pub fg: Rgba,
    /// Row opacity.
    pub opacity: f32,
    /// Inset keyboard focus ring (`1.5px` width, `-2px` offset when `focused`).
    pub focus_ring: FocusRingStyle,
}

impl TableRowStyle {
    /// Derives default [`TableRowStyle`] from `palette`.
    pub fn from_palette(
        palette: ThemePalette,
        mode: ThemeMode,
        _spec: TableSpec<'_>,
        state: TableRowState,
    ) -> Self {
        let hover_bg = color_mix(palette.surface, palette.foreground, 0.05);
        let striped_bg = if mode.is_dark() {
            Rgba::new(255, 255, 255, 8)
        } else {
            Rgba::new(16, 24, 40, 8)
        };

        let (bg, fg, opacity) = if state.disabled {
            (TRANSPARENT, palette.foreground_disabled, 0.5)
        } else if state.selected {
            (palette.primary_subtle, palette.primary, 1.0)
        } else if state.hovered {
            (hover_bg, palette.foreground, 1.0)
        } else if state.striped {
            (striped_bg, palette.foreground, 1.0)
        } else {
            (TRANSPARENT, palette.foreground, 1.0)
        };

        Self {
            bg: Fill::Solid(bg),
            fg,
            opacity,
            focus_ring: if state.focused && !state.disabled {
                FocusRingStyle::solid(palette.focus_ring, px(1.5), px(-2.0))
            } else {
                FocusRingStyle::NONE
            },
        }
    }
}

/// Resolved visual style for an inline selection checkbox inside [`crate::Table`].
#[derive(Clone, Debug, PartialEq)]
pub struct TableCheckboxStyle {
    /// Checkbox square side length.
    pub size: Pixels,
    /// Checkbox corner radius.
    pub radius: Pixels,
    /// Checkbox border thickness.
    pub border_width: Pixels,
    /// Checkbox border color.
    pub border_color: Rgba,
    /// Checkbox fill color.
    pub bg: Fill,
    /// Checkmark / indeterminate bar foreground color.
    pub fg: Rgba,
    /// Checkbox opacity.
    pub opacity: f32,
}

impl TableCheckboxStyle {
    /// Derives default [`TableCheckboxStyle`] from `palette`.
    pub fn from_palette(
        palette: ThemePalette,
        _mode: ThemeMode,
        _spec: TableSpec<'_>,
        state: TableCheckboxState,
    ) -> Self {
        let active = matches!(state.checked, Checked::Checked | Checked::Mixed);
        let (bg, border_color) = if active {
            (palette.primary, palette.primary)
        } else if state.hovered && !state.disabled {
            (palette.surface, palette.primary)
        } else {
            (palette.surface, palette.border_strong)
        };

        Self {
            size: px(15.0),
            radius: px(4.0),
            border_width: px(1.0),
            border_color,
            bg: Fill::Solid(bg),
            fg: palette.on_primary,
            opacity: if state.disabled { 0.55 } else { 1.0 },
        }
    }
}

// ============================================================================
// TreeView
// ============================================================================

/// Immutable configuration passed to [`super::WidgetTheme::tree_view_style`],
/// [`super::WidgetTheme::tree_row_style`], and [`super::WidgetTheme::tree_checkbox_style`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TreeViewSpec<'a> {
    /// Optional named variant (`"default"`, `"plain"`, `"compact"`, `"comfortable"`).
    pub variant: Option<&'a str>,
    /// Control size tier.
    pub size: ControlSize,
}

/// Interactive state for a tree node row inside [`crate::TreeView`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TreeRowState {
    /// Whether the pointer hovers or active navigation highlights this row.
    pub highlighted: bool,
    /// Whether this node is selected.
    pub selected: bool,
    /// Whether keyboard focus-visible is active on this row.
    pub focused: bool,
    /// Whether this node or the tree is disabled.
    pub disabled: bool,
}

/// Interactive state for an inline node checkbox inside [`crate::TreeView`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TreeCheckboxState {
    /// Checkbox tri-state (`Unchecked`, `Checked`, `Mixed`).
    pub checked: Checked,
    /// Whether the pointer hovers the checkbox.
    pub hovered: bool,
    /// Whether the node or tree is disabled.
    pub disabled: bool,
}

impl Default for TreeCheckboxState {
    fn default() -> Self {
        Self {
            checked: Checked::Unchecked,
            hovered: false,
            disabled: false,
        }
    }
}

/// Resolved container, indent guide, drop indicator, and empty-state style for [`crate::TreeView`].
#[derive(Clone, Debug, PartialEq)]
pub struct TreeViewStyle {
    /// Default outer width.
    pub width: Pixels,
    /// Minimum outer width.
    pub min_width: Pixels,
    /// Default outer height.
    pub height: Pixels,
    /// Inner container padding.
    pub padding: Edges<Pixels>,
    /// Outer corner radius.
    pub radius: Pixels,
    /// Outer border thickness.
    pub border_width: Pixels,
    /// Outer border stroke style.
    pub border_style: BorderStyle,
    /// Outer border color.
    pub border_color: Rgba,
    /// Outer surface background fill.
    pub bg: Fill,
    /// Overall tree opacity.
    pub opacity: f32,
    /// Keyboard focus ring on the tree container.
    pub focus_ring: FocusRingStyle,
    /// Vertical indent guide line width.
    pub guide_width: Pixels,
    /// Vertical indent guide line color.
    pub guide_bg: Rgba,
    /// Drag-and-drop insertion bar height.
    pub drop_height: Pixels,
    /// Drag-and-drop insertion bar fill color.
    pub drop_bg: Rgba,
    /// Drag-and-drop `Inside` target outline color.
    pub drop_border_color: Rgba,
    /// Empty-state horizontal padding.
    pub empty_padding_x: Pixels,
    /// Empty-state vertical padding.
    pub empty_padding_y: Pixels,
    /// Empty-state font size.
    pub empty_font_size: Pixels,
    /// Empty-state text color.
    pub empty_fg: Rgba,
    /// Default row height used for virtualized list layout.
    pub default_row_height: Pixels,
}

impl TreeViewStyle {
    /// Derives default [`TreeViewStyle`] from `palette`.
    pub fn from_palette(
        palette: ThemePalette,
        _mode: ThemeMode,
        spec: TreeViewSpec<'_>,
        focused: bool,
        disabled: bool,
    ) -> Self {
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

        Self {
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
            border_color: if plain { TRANSPARENT } else { palette.divider },
            bg: Fill::Solid(if plain { TRANSPARENT } else { palette.surface }),
            opacity: if disabled { 0.65 } else { 1.0 },
            focus_ring: if focused && !disabled {
                FocusRingStyle::solid(palette.focus_ring, px(2.0), px(1.0))
            } else {
                FocusRingStyle::NONE
            },
            guide_width: px(1.0),
            guide_bg: palette.divider,
            drop_height: px(2.0),
            drop_bg: palette.primary,
            drop_border_color: palette.primary,
            empty_padding_x: px(12.0),
            empty_padding_y: px(20.0),
            empty_font_size: px(13.0),
            empty_fg: palette.foreground_muted,
            default_row_height,
        }
    }
}

/// Resolved visual style for a single node row inside [`crate::TreeView`].
#[derive(Clone, Debug, PartialEq)]
pub struct TreeRowStyle {
    /// Row minimum height.
    pub min_height: Pixels,
    /// Leading horizontal padding (`8px` default — preserves chevron/checkbox geometry).
    pub padding_left: Pixels,
    /// Trailing horizontal padding.
    pub padding_right: Pixels,
    /// Gap between chevron, checkbox, icon, label, and badge (`6px` default).
    pub gap: Pixels,
    /// Row corner radius.
    pub radius: Pixels,
    /// Row background fill.
    pub bg: Fill,
    /// Row opacity.
    pub opacity: f32,
    /// Pointer cursor.
    pub cursor: Cursor,
    /// Border focus highlight color applied when this row is keyboard-focused.
    pub focus_ring_color: Rgba,
    /// Expand/collapse chevron size.
    pub chevron_size: Pixels,
    /// Expand/collapse chevron color.
    pub chevron_fg: Rgba,
    /// Node icon size.
    pub icon_size: Pixels,
    /// Node icon color.
    pub icon_fg: Rgba,
    /// Node label color.
    pub label_fg: Rgba,
    /// Node label font size.
    pub label_font_size: Pixels,
    /// Node label font weight.
    pub label_font_weight: u16,
    /// Trailing badge color.
    pub badge_fg: Rgba,
    /// Trailing badge font size.
    pub badge_font_size: Pixels,
    /// Trailing badge font weight.
    pub badge_font_weight: u16,
}

impl TreeRowStyle {
    /// Derives default [`TreeRowStyle`] from `palette`.
    pub fn from_palette(
        palette: ThemePalette,
        _mode: ThemeMode,
        spec: TreeViewSpec<'_>,
        state: TreeRowState,
    ) -> Self {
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

        let hover_bg = color_mix(palette.surface, palette.foreground, 0.06);
        let (bg, label_fg, chevron_fg, icon_fg, badge_fg, font_weight, opacity) = if state.disabled
        {
            (
                TRANSPARENT,
                palette.foreground_disabled,
                palette.foreground_disabled,
                palette.foreground_disabled,
                palette.foreground_disabled,
                400,
                0.55,
            )
        } else if state.selected {
            (
                palette.primary_subtle,
                palette.primary,
                palette.primary,
                palette.primary,
                palette.primary,
                500,
                1.0,
            )
        } else if state.highlighted {
            (
                hover_bg,
                palette.foreground,
                palette.foreground,
                palette.foreground_secondary,
                palette.foreground_muted,
                400,
                1.0,
            )
        } else {
            (
                TRANSPARENT,
                palette.foreground,
                palette.foreground_muted,
                palette.foreground_secondary,
                palette.foreground_muted,
                400,
                1.0,
            )
        };

        Self {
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
            focus_ring_color: palette.focus_ring,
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
}

/// Resolved visual style for an inline node checkbox inside [`crate::TreeView`].
#[derive(Clone, Debug, PartialEq)]
pub struct TreeCheckboxStyle {
    /// Checkbox square side length (`15px` default).
    pub size: Pixels,
    /// Checkbox corner radius.
    pub radius: Pixels,
    /// Checkbox border thickness.
    pub border_width: Pixels,
    /// Checkbox border stroke style.
    pub border_style: BorderStyle,
    /// Checkbox border color.
    pub border_color: Rgba,
    /// Checkbox background fill.
    pub bg: Fill,
    /// Checkmark / indeterminate glyph color.
    pub fg: Rgba,
    /// Checkbox opacity.
    pub opacity: f32,
}

impl TreeCheckboxStyle {
    /// Derives default [`TreeCheckboxStyle`] from `palette`.
    pub fn from_palette(
        palette: ThemePalette,
        _mode: ThemeMode,
        _spec: TreeViewSpec<'_>,
        state: TreeCheckboxState,
    ) -> Self {
        let active = matches!(state.checked, Checked::Checked | Checked::Mixed);
        let (bg, border_color) = if active {
            (palette.primary, palette.primary)
        } else if state.hovered && !state.disabled {
            (palette.surface, palette.primary)
        } else {
            (palette.surface, palette.border_strong)
        };

        Self {
            size: px(15.0),
            radius: px(4.0),
            border_width: px(1.0),
            border_style: BorderStyle::Solid,
            border_color,
            bg: Fill::Solid(bg),
            fg: palette.on_primary,
            opacity: if state.disabled { 0.55 } else { 1.0 },
        }
    }
}
