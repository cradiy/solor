use solor::Rgba;
use std::{
    env,
    io::{self, Write},
};

/// Color encoding for terminal text and background cells.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ColorMode {
    /// Direct 24-bit RGB.
    #[default]
    TrueColor,
    /// Maps RGB to the xterm color cube and grayscale ramp.
    Ansi256,
    /// Uses the terminal's normal and bright palette entries.
    Ansi16,
    /// Keeps text attributes such as bold and underline.
    Monochrome,
}

impl ColorMode {
    /// Infers color support from NO_COLOR, COLORTERM and TERM without querying the terminal.
    pub fn detect() -> Self {
        let term = env::var("TERM").unwrap_or_default();
        if env::var_os("NO_COLOR").is_some_and(|s| !s.is_empty())
            || matches!(term.as_str(), "dumb" | "vt100")
        {
            Self::Monochrome
        } else if matches!(env::var("COLORTERM").as_deref(), Ok("truecolor" | "24bit"))
            || term.contains("direct")
            || term.contains("truecolor")
        {
            Self::TrueColor
        } else if term.contains("256color") {
            Self::Ansi256
        } else if matches!(term.as_str(), "linux" | "xterm" | "screen" | "ansi")
            || term.ends_with("-16color")
        {
            Self::Ansi16
        } else {
            Self::TrueColor
        }
    }

    pub(super) fn write(self, out: &mut impl Write, kind: u8, color: Rgba) -> io::Result<()> {
        let rgb = [color.red, color.green, color.blue];
        match self {
            Self::TrueColor => write!(
                out,
                ";{kind};2;{};{};{}",
                color.red, color.green, color.blue
            ),
            Self::Ansi256 => write!(out, ";{kind};5;{}", ansi256(rgb)),
            Self::Ansi16 if kind != 58 => {
                let index = ansi16(rgb);
                let base = match (kind, index < 8) {
                    (38, true) => 30,
                    (38, false) => 90,
                    (_, true) => 40,
                    (_, false) => 100,
                };
                write!(out, ";{}", base + index % 8)
            }
            Self::Ansi16 | Self::Monochrome => Ok(()),
        }
    }
}

fn distance(a: [u8; 3], b: [u8; 3]) -> u32 {
    a.into_iter()
        .zip(b)
        .map(|(a, b)| u32::from(a.abs_diff(b)).pow(2))
        .sum()
}

fn ansi16(rgb: [u8; 3]) -> u8 {
    const PALETTE: [[u8; 3]; 16] = [
        [0; 3],
        [128, 0, 0],
        [0, 128, 0],
        [128, 128, 0],
        [0, 0, 128],
        [128, 0, 128],
        [0, 128, 128],
        [192; 3],
        [128; 3],
        [255, 0, 0],
        [0, 255, 0],
        [255, 255, 0],
        [0, 0, 255],
        [255, 0, 255],
        [0, 255, 255],
        [255; 3],
    ];
    (0..16)
        .min_by_key(|&i| distance(rgb, PALETTE[i as usize]))
        .unwrap()
}

fn ansi256(rgb: [u8; 3]) -> u8 {
    // Compare the nearest point in the 6x6x6 cube with the nearest gray.
    const LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];
    let cube = rgb.map(|c| {
        if c < 48 {
            0
        } else {
            1 + c.saturating_sub(75) / 40
        }
    });
    let mean = (rgb.map(u16::from).into_iter().sum::<u16>() + 1) / 3;
    let gray = (mean.saturating_sub(3) / 10).min(23) as u8;
    if distance(rgb, [8 + 10 * gray; 3]) < distance(rgb, cube.map(|v| LEVELS[v as usize])) {
        232 + gray
    } else {
        16 + 36 * cube[0] + 6 * cube[1] + cube[2]
    }
}
