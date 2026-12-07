//! Color-space conversions, hue-preserving HSVA math, and Hex/RGB/HSL formatting helpers.
use solor::{Rgba, SharedString};

/// Normalized `[0.0..=1.0]` HSVA color representation used internally by [`super::ColorPicker`]
/// so hue remains stable when adjusting grays, white, or black.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hsva {
    /// Hue turn in `0.0..=1.0` (`0.0` = red, `1/3` = green, `2/3` = blue).
    pub h: f32,
    /// Saturation in `0.0..=1.0`.
    pub s: f32,
    /// Brightness value in `0.0..=1.0`.
    pub v: f32,
    /// Opacity alpha in `0.0..=1.0`.
    pub a: f32,
}

impl Default for Hsva {
    fn default() -> Self {
        Self {
            h: 0.0,
            s: 0.0,
            v: 0.0,
            a: 1.0,
        }
    }
}

impl Hsva {
    /// Constructs a normalized [`Hsva`] value with all components clamped to `0.0..=1.0`.
    pub fn new(h: f32, s: f32, v: f32, a: f32) -> Self {
        let clamp = |x: f32| {
            if x.is_finite() {
                x.clamp(0.0, 1.0)
            } else {
                0.0
            }
        };
        Self {
            h: clamp(h),
            s: clamp(s),
            v: clamp(v),
            a: clamp(a),
        }
    }

    /// Converts an 8-bit `Rgba` color into [`Hsva`], keeping `fallback_hue` for achromatic grays.
    pub fn from_rgba_preserving_hue(color: Rgba, fallback_hue: f32) -> Self {
        let r = f32::from(color.red) / 255.0;
        let g = f32::from(color.green) / 255.0;
        let b = f32::from(color.blue) / 255.0;
        let a = f32::from(color.alpha) / 255.0;

        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let delta = max - min;
        let saturation = if max <= f32::EPSILON {
            0.0
        } else {
            delta / max
        };
        let hue = if delta <= f32::EPSILON {
            if fallback_hue.is_finite() {
                fallback_hue.clamp(0.0, 1.0)
            } else {
                0.0
            }
        } else if (max - r).abs() <= f32::EPSILON {
            ((g - b) / delta).rem_euclid(6.0) / 6.0
        } else if (max - g).abs() <= f32::EPSILON {
            ((b - r) / delta + 2.0) / 6.0
        } else {
            ((r - g) / delta + 4.0) / 6.0
        };

        Self::new(hue, saturation, max, a)
    }

    /// Converts this [`Hsva`] color into an 8-bit `Rgba` value.
    pub fn to_rgba(self) -> Rgba {
        let hue = if self.h.is_finite() {
            self.h.rem_euclid(1.0) * 6.0
        } else {
            0.0
        };
        let s = self.s.clamp(0.0, 1.0);
        let v = self.v.clamp(0.0, 1.0);
        let a = self.a.clamp(0.0, 1.0);

        let chroma = v * s;
        let x = chroma * (1.0 - (hue.rem_euclid(2.0) - 1.0).abs());
        let (r, g, b) = match hue.floor() as u8 {
            0 | 6 => (chroma, x, 0.0),
            1 => (x, chroma, 0.0),
            2 => (0.0, chroma, x),
            3 => (0.0, x, chroma),
            4 => (x, 0.0, chroma),
            _ => (chroma, 0.0, x),
        };
        let m = v - chroma;
        let byte = |c: f32| (c.clamp(0.0, 1.0) * 255.0).round() as u8;
        Rgba::new(byte(r + m), byte(g + m), byte(b + m), byte(a))
    }

    /// Returns the saturated opaque hue base color (`s = 1.0, v = 1.0, a = 1.0`).
    pub fn pure_hue_rgba(self) -> Rgba {
        Self::new(self.h, 1.0, 1.0, 1.0).to_rgba()
    }
}

impl From<Rgba> for Hsva {
    fn from(value: Rgba) -> Self {
        Self::from_rgba_preserving_hue(value, 0.0)
    }
}

impl From<Hsva> for Rgba {
    fn from(value: Hsva) -> Self {
        value.to_rgba()
    }
}

/// Formats `color` as uppercase `#RRGGBB` when opaque or `#RRGGBBAA` when translucent.
pub fn format_hex_color(color: Rgba) -> SharedString {
    if color.alpha == u8::MAX {
        SharedString::from(format!(
            "#{:02X}{:02X}{:02X}",
            color.red, color.green, color.blue
        ))
    } else {
        SharedString::from(format!(
            "#{:02X}{:02X}{:02X}{:02X}",
            color.red, color.green, color.blue, color.alpha
        ))
    }
}

/// Parses `#RGB`, `#RGBA`, `#RRGGBB`, or `#RRGGBBAA` (with optional leading `#`),
/// falling back to `default_alpha` when the input omits an alpha component.
pub fn parse_hex_color(input: &str, default_alpha: u8) -> Option<Rgba> {
    let hex = input.trim().strip_prefix('#').unwrap_or(input.trim());
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let expand_nibble = |ch: u8| -> Option<u8> {
        let digit = match ch {
            b'0'..=b'9' => ch - b'0',
            b'a'..=b'f' => ch - b'a' + 10,
            b'A'..=b'F' => ch - b'A' + 10,
            _ => return None,
        };
        Some(digit * 17)
    };
    let bytes = hex.as_bytes();
    match bytes.len() {
        3 => Some(Rgba::new(
            expand_nibble(bytes[0])?,
            expand_nibble(bytes[1])?,
            expand_nibble(bytes[2])?,
            default_alpha,
        )),
        4 => Some(Rgba::new(
            expand_nibble(bytes[0])?,
            expand_nibble(bytes[1])?,
            expand_nibble(bytes[2])?,
            expand_nibble(bytes[3])?,
        )),
        6 => Some(Rgba::new(
            u8::from_str_radix(&hex[0..2], 16).ok()?,
            u8::from_str_radix(&hex[2..4], 16).ok()?,
            u8::from_str_radix(&hex[4..6], 16).ok()?,
            default_alpha,
        )),
        8 => Some(Rgba::new(
            u8::from_str_radix(&hex[0..2], 16).ok()?,
            u8::from_str_radix(&hex[2..4], 16).ok()?,
            u8::from_str_radix(&hex[4..6], 16).ok()?,
            u8::from_str_radix(&hex[6..8], 16).ok()?,
        )),
        _ => None,
    }
}

/// Formats `color` as `rgb(r, g, b)` or `rgba(r, g, b, a%)`.
pub fn format_rgb_color(color: Rgba) -> SharedString {
    if color.alpha == u8::MAX {
        SharedString::from(format!(
            "rgb({}, {}, {})",
            color.red, color.green, color.blue
        ))
    } else {
        let pct = (f32::from(color.alpha) / 255.0 * 100.0).round() as u8;
        SharedString::from(format!(
            "rgba({}, {}, {}, {}%)",
            color.red, color.green, color.blue, pct
        ))
    }
}

/// Formats `hsva` as `hsv(deg, s%, v%)` or `hsva(deg, s%, v%, a%)`.
pub fn format_hsv_color(hsva: Hsva) -> SharedString {
    let h = (hsva.h.rem_euclid(1.0) * 360.0).round() as u16;
    let s = (hsva.s.clamp(0.0, 1.0) * 100.0).round() as u8;
    let v = (hsva.v.clamp(0.0, 1.0) * 100.0).round() as u8;
    if (hsva.a - 1.0).abs() <= 0.004 {
        SharedString::from(format!("hsv({h}, {s}%, {v}%)"))
    } else {
        let a = (hsva.a.clamp(0.0, 1.0) * 100.0).round() as u8;
        SharedString::from(format!("hsva({h}, {s}%, {v}%, {a}%)"))
    }
}

/// Formats `hsva` as `hsl(deg, s%, l%)` or `hsla(deg, s%, l%, a%)`.
pub fn format_hsl_color(hsva: Hsva) -> SharedString {
    let h = (hsva.h.rem_euclid(1.0) * 360.0).round() as u16;
    let v = hsva.v.clamp(0.0, 1.0);
    let s = hsva.s.clamp(0.0, 1.0);
    let l = v * (1.0 - s * 0.5);
    let hsl_s = if l <= f32::EPSILON || (1.0 - l) <= f32::EPSILON {
        0.0
    } else {
        (v - l) / l.min(1.0 - l)
    };
    let s_pct = (hsl_s.clamp(0.0, 1.0) * 100.0).round() as u8;
    let l_pct = (l.clamp(0.0, 1.0) * 100.0).round() as u8;
    if (hsva.a - 1.0).abs() <= 0.004 {
        SharedString::from(format!("hsl({h}, {s_pct}%, {l_pct}%)"))
    } else {
        let a = (hsva.a.clamp(0.0, 1.0) * 100.0).round() as u8;
        SharedString::from(format!("hsla({h}, {s_pct}%, {l_pct}%, {a}%)"))
    }
}

#[cfg(test)]
mod tests {
    use solor::{Rgba, rgb};

    use super::{Hsva, format_hex_color, parse_hex_color};

    #[test]
    fn primary_and_translucent_colors_round_trip_through_hsva() {
        for color in [
            rgb(0xff0000),
            Rgba::new(0, 255, 0, 128),
            Rgba::new(0, 0, 255, 64),
            rgb(0x1677ff),
        ] {
            let actual = Hsva::from(color).to_rgba();
            assert_eq!(actual, color);
        }
    }

    #[test]
    fn achromatic_colors_preserve_previous_hue() {
        let gray = Rgba::new(102, 102, 102, 255);
        let hsva = Hsva::from_rgba_preserving_hue(gray, 0.625);
        assert!((hsva.h - 0.625).abs() < 1e-5);
        assert_eq!(hsva.s, 0.0);
        assert!((hsva.v - 102.0 / 255.0).abs() < 1e-5);
    }

    #[test]
    fn hex_format_and_parse_support_short_full_and_alpha() {
        assert_eq!(format_hex_color(rgb(0x1677ff)).as_str(), "#1677FF");
        assert_eq!(
            format_hex_color(Rgba::new(0x16, 0x77, 0xff, 0x80)).as_str(),
            "#1677FF80"
        );
        assert_eq!(
            parse_hex_color("#0f8", 255),
            Some(Rgba::new(0, 255, 136, 255))
        );
        assert_eq!(
            parse_hex_color("1677ff80", 255),
            Some(Rgba::new(0x16, 0x77, 0xff, 0x80))
        );
        assert_eq!(parse_hex_color("xyz", 255), None);
    }
}
