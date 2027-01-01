/// Straight (unpremultiplied) 8-bit sRGB channels with linear alpha.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Rgba {
    /// Red sRGB channel.
    pub red: u8,
    /// Green sRGB channel.
    pub green: u8,
    /// Blue sRGB channel.
    pub blue: u8,
    /// Linear opacity, from transparent at zero to opaque at 255.
    pub alpha: u8,
}

impl Rgba {
    /// Creates a color from straight sRGB channels and linear alpha.
    #[inline]
    pub const fn new(red: u8, green: u8, blue: u8, alpha: u8) -> Self {
        Self {
            red,
            green,
            blue,
            alpha,
        }
    }
}

impl From<[u8; 4]> for Rgba {
    fn from([red, green, blue, alpha]: [u8; 4]) -> Self {
        Self::new(red, green, blue, alpha)
    }
}

/// Reads packed red, green and blue bytes with full opacity.
pub const fn rgb(hex: u32) -> Rgba {
    Rgba::new((hex >> 16) as u8, (hex >> 8) as u8, hex as u8, 255)
}
/// Reads packed red, green, blue and alpha bytes, with alpha last.
pub const fn rgba(hex: u32) -> Rgba {
    Rgba::new(
        (hex >> 24) as u8,
        (hex >> 16) as u8,
        (hex >> 8) as u8,
        hex as u8,
    )
}
