use solor::{Rgba, rgb, rgba};
use solor_neutral::NeutralPalette;
use solor_widgets::{color_mix, color_with_alpha};

pub(crate) const TRANSPARENT: Rgba = Rgba::new(0, 0, 0, 0);
pub(crate) const DEFAULT_LIGHT_ACCENT: Rgba = rgb(0x007aff);
pub(crate) const DEFAULT_DARK_ACCENT: Rgba = rgb(0x0a84ff);

/// Cross-platform Apple-inspired Light palette tuned for Liquid Glass surfaces.
pub fn light_palette(accent: Rgba) -> NeutralPalette {
    NeutralPalette {
        canvas: rgb(0xf2f3f7),
        surface: rgb(0xffffff),
        surface_raised: rgb(0xf9f9fb),
        muted_surface: rgb(0xeaeaef),
        surface_sunken: rgb(0xe4e5ec),
        foreground: rgb(0x14171f),
        foreground_secondary: rgb(0x3a3d47),
        foreground_muted: rgb(0x525663),
        edge: rgb(0xd8dbe4),
        edge_subtle: rgb(0xe6e8ef),
        edge_strong: rgb(0x989eaa),
        primary: accent,
        primary_hover: color_mix(accent, rgb(0xffffff), 0.14),
        primary_pressed: color_mix(accent, rgb(0x000000), 0.16),
        primary_subtle: color_mix(rgb(0xffffff), accent, 0.14),
        primary_foreground: vibrant_selected_accent(accent, false),
        primary_edge: color_mix(rgb(0xffffff), accent, 0.42),
        accent,
        focus: accent,
        shadow: rgba(0x0f172a1a),
        ..NeutralPalette::light()
    }
}

/// Cross-platform Apple-inspired neutral graphite Dark palette tuned for Liquid Glass surfaces.
pub fn dark_palette(accent: Rgba) -> NeutralPalette {
    NeutralPalette {
        canvas: rgb(0x0b0c10),
        surface: rgb(0x18191e),
        surface_raised: rgb(0x202228),
        muted_surface: rgb(0x282a32),
        surface_sunken: rgb(0x07080b),
        foreground: rgb(0xf5f5f7),
        foreground_secondary: rgb(0xc7c7cc),
        foreground_muted: rgb(0x98989f),
        edge: rgb(0x343640),
        edge_subtle: rgb(0x262830),
        edge_strong: rgb(0x585a66),
        primary: accent,
        primary_hover: color_mix(accent, rgb(0xffffff), 0.16),
        primary_pressed: color_mix(accent, rgb(0x000000), 0.16),
        primary_subtle: color_mix(rgb(0x18191e), accent, 0.26),
        primary_foreground: vibrant_selected_accent(accent, true),
        primary_edge: color_mix(rgb(0x18191e), accent, 0.55),
        accent,
        focus: accent,
        shadow: rgba(0x00000066),
        ..NeutralPalette::dark()
    }
}

pub(crate) fn vibrant_selected_accent(accent: Rgba, is_dark: bool) -> Rgba {
    if !is_dark {
        return accent;
    }
    // Lift cool/blue accents toward saturated Apple Dark cyan-blue (#209eff) rather than
    // diluting with 50% pure white into chalky pastel periwinkle (#85bfff).
    let cyan_lift = accent.blue.saturating_sub(accent.green) / 3;
    let shifted = Rgba::new(
        accent.red,
        accent.green.saturating_add(cyan_lift),
        accent.blue,
        accent.alpha,
    );
    color_mix(shifted, rgb(0xffffff), 0.12)
}

pub(crate) fn vibrant_button_accent(accent: Rgba, is_dark: bool) -> Rgba {
    let cyan_lift = accent.blue.saturating_sub(accent.green) / if is_dark { 5 } else { 7 };
    let red_trim = if accent.blue > 200 && accent.red <= 16 {
        accent.red
    } else {
        0
    };
    Rgba::new(
        accent.red.saturating_sub(red_trim),
        accent.green.saturating_add(cyan_lift),
        accent.blue,
        accent.alpha,
    )
}

pub(crate) const fn pill_surface_tint(is_dark: bool) -> Rgba {
    if is_dark {
        Rgba::new(236, 242, 255, 42)
    } else {
        Rgba::new(255, 255, 255, 88)
    }
}

pub(crate) const fn pill_indicator_fill(is_dark: bool) -> Rgba {
    rgba(if is_dark { 0xffffff38 } else { 0xffffffd8 })
}

pub(crate) const fn nav_indicator_fill(is_dark: bool) -> Rgba {
    rgba(if is_dark { 0x00000044 } else { 0x0000000e })
}

pub(crate) fn flat_button_colors(p: &NeutralPalette) -> [(Rgba, Rgba); 3] {
    [
        TRANSPARENT,
        color_with_alpha(p.foreground, 0.08),
        color_with_alpha(p.foreground, 0.14),
    ]
    .map(|overlay| {
        let bg = over(overlay, p.canvas);
        (overlay, link_foreground(p.primary_foreground, bg))
    })
}

fn over(color: Rgba, base: Rgba) -> Rgba {
    color_mix(base, color, f32::from(color.alpha) / 255.)
}

fn luminance(color: Rgba) -> f64 {
    let linear = |value: u8| {
        let x = f64::from(value) / 255.;
        if x <= 0.04045 {
            x / 12.92
        } else {
            ((x + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(color.red) + 0.7152 * linear(color.green) + 0.0722 * linear(color.blue)
}

fn link_foreground(color: Rgba, background: Rgba) -> Rgba {
    let bg = luminance(background) + 0.05;
    let readable = |candidate| {
        let fg = luminance(over(candidate, background)) + 0.05;
        fg.max(bg) >= 4.5 * fg.min(bg)
    };
    if readable(color) {
        return color;
    }

    // Find the smallest 8-bit tint or shade that still passes after rounding.
    let target = if bg >= 4.5 * 0.05 {
        rgb(0)
    } else {
        rgb(0xffffff)
    };
    let mix = |step| color_mix(color, target, f32::from(step) / 255.);
    let (mut low, mut high) = (0u8, 255u8);
    while high - low > 1 {
        let mid = low.midpoint(high);
        if readable(mix(mid)) {
            high = mid;
        } else {
            low = mid;
        }
    }
    mix(high)
}
