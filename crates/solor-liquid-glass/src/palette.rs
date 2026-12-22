use solor::{Rgba, rgb, rgba};
use solor_neutral::NeutralPalette;
use solor_widgets::color_mix;

pub(crate) const TRANSPARENT: Rgba = Rgba::new(0, 0, 0, 0);
pub(crate) const DEFAULT_LIGHT_ACCENT: Rgba = rgb(0x007aff);
pub(crate) const DEFAULT_DARK_ACCENT: Rgba = rgb(0x0a84ff);

/// Cross-platform Apple-inspired Light palette tuned for Liquid Glass surfaces.
pub fn light_palette(accent: Rgba) -> NeutralPalette {
    NeutralPalette {
        canvas: rgb(0xf2f4f8),
        surface: rgb(0xffffff),
        surface_raised: rgb(0xf9fafc),
        muted_surface: rgb(0xeaeef5),
        surface_sunken: rgb(0xe4e9f2),
        foreground: rgb(0x0f172a),
        foreground_secondary: rgb(0x334155),
        foreground_muted: rgb(0x475569),
        edge: rgb(0xd7deea),
        edge_subtle: rgb(0xe5eaf2),
        edge_strong: rgb(0x94a3b8),
        primary: accent,
        primary_hover: color_mix(accent, rgb(0xffffff), 0.14),
        primary_pressed: color_mix(accent, rgb(0x000000), 0.16),
        primary_subtle: color_mix(rgb(0xffffff), accent, 0.12),
        primary_foreground: color_mix(accent, rgb(0x000000), 0.22),
        primary_edge: color_mix(rgb(0xffffff), accent, 0.42),
        accent,
        focus: accent,
        shadow: rgba(0x0f172a1c),
        ..NeutralPalette::light()
    }
}

/// Cross-platform Apple-inspired Dark palette tuned for Liquid Glass surfaces.
pub fn dark_palette(accent: Rgba) -> NeutralPalette {
    NeutralPalette {
        canvas: rgb(0x0b101b),
        surface: rgb(0x141b28),
        surface_raised: rgb(0x1c2536),
        muted_surface: rgb(0x212c3f),
        surface_sunken: rgb(0x090d16),
        foreground: rgb(0xf8fafc),
        foreground_secondary: rgb(0xcbd5e1),
        foreground_muted: rgb(0x9fb0c7),
        edge: rgb(0x2d3a4f),
        edge_subtle: rgb(0x232d3f),
        edge_strong: rgb(0x566885),
        primary: accent,
        primary_hover: color_mix(accent, rgb(0xffffff), 0.16),
        primary_pressed: color_mix(accent, rgb(0x000000), 0.16),
        primary_subtle: color_mix(rgb(0x141b28), accent, 0.24),
        primary_foreground: color_mix(accent, rgb(0xffffff), 0.52),
        primary_edge: color_mix(rgb(0x141b28), accent, 0.55),
        accent,
        focus: accent,
        shadow: rgba(0x00000066),
        ..NeutralPalette::dark()
    }
}

pub(crate) const fn pill_surface_tint(is_dark: bool) -> Rgba {
    if is_dark {
        Rgba::new(36, 44, 58, 214)
    } else {
        Rgba::new(255, 255, 255, 218)
    }
}

pub(crate) const fn pill_indicator_fill(is_dark: bool) -> Rgba {
    rgba(if is_dark { 0xffffff2c } else { 0xffffff7a })
}
