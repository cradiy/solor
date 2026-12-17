use anyhow::Result;
use solor::{ImageAsset, ImageSampling};
use solor_game::SpriteAtlas;

use super::SIDE;

pub(super) const BOAT: usize = 257;
pub(super) const BRACKETS: usize = 260;
pub(super) const FOAM: usize = 261;
pub(super) const SUBDIVISIONS: u32 = 8;
const BEACH: f32 = 1.62;

// Sample the same coast as the artwork at two-world-pixel intervals.
pub(super) fn land(x: u32, y: u32) -> bool {
    let tile = cell(x / SUBDIVISIONS, y / SUBDIVISIONS);
    is_land(tile, x, y)
}

fn is_land(tile: usize, x: u32, y: u32) -> bool {
    let local = |n| ((n % SUBDIVISIONS) as f32 + 0.5) / SUBDIVISIONS as f32;
    elevation(tile as u32, local(x), local(y)) >= BEACH
}

// One bit per coastal cell, shared by all hull tests on the same chart tile.
#[derive(Default)]
pub(super) struct CoastCache(std::collections::HashMap<(u32, u32), u64>);

impl CoastCache {
    pub(super) fn land(&mut self, x: u32, y: u32) -> bool {
        let key = (x / SUBDIVISIONS, y / SUBDIVISIONS);
        let bits = self.0.entry(key).or_insert_with(|| {
            let tile = cell(key.0, key.1);
            let mut bits = 0;
            for i in 0..SUBDIVISIONS * SUBDIVISIONS {
                if is_land(tile, i % SUBDIVISIONS, i / SUBDIVISIONS) {
                    bits |= 1 << i;
                }
            }
            bits
        });
        *bits & (1 << ((y % SUBDIVISIONS) * SUBDIVISIONS + x % SUBDIVISIONS)) != 0
    }
}

// Two bits of elevation at each corner select one of 256 matching coast tiles.
pub(super) fn cell(col: u32, row: u32) -> usize {
    let x = col as f32 - (SIDE / 2) as f32;
    let y = row as f32 - (SIDE / 2) as f32;
    let height = |x: f32, y: f32| {
        let wave = (x * 0.41 + y * 0.22).sin()
            + (y * 0.52 - x * 0.15).cos()
            + (x * 0.76 - y * 0.55).sin() * 0.52
            + (x * 1.2 + y * 1.49).cos() * 0.24;
        (wave * 1.25 + 1.55).clamp(0., 3.) as usize
    };
    height(x, y) | height(x + 1., y) << 2 | height(x, y + 1.) << 4 | height(x + 1., y + 1.) << 6
}

pub(super) fn atlas() -> Result<SpriteAtlas> {
    let mut pixels = Vec::with_capacity(256 * 272 * 4);
    for y in 0..256 {
        for x in 0..256 {
            let tile = (y / 16) * 16 + x / 16;
            let color = texel(tile, x % 16, y % 16);
            pixels.extend_from_slice(&((color << 8) | 255).to_be_bytes());
        }
    }
    for y in 0..16 {
        for x in 0..256 {
            let color = decoration(x / 16, x % 16, y);
            pixels.extend_from_slice(&color.to_be_bytes());
        }
    }
    Ok(
        SpriteAtlas::grid(ImageAsset::from_rgba8(256, 272, pixels)?, 16, 17)?
            .with_sampling(ImageSampling::Nearest),
    )
}

fn elevation(tile: u32, x: f32, y: f32) -> f32 {
    let smooth = |t: f32| t * t * (3. - 2. * t);
    let u = smooth(x);
    let v = smooth(y);
    let row = |bits: u32| (bits & 3) as f32 * (1. - u) + (bits >> 2 & 3) as f32 * u;
    row(tile) * (1. - v) + row(tile >> 4) * v
}

fn texel(tile: u32, x: u32, y: u32) -> u32 {
    let local = |n| (n as f32 + 0.5) / 16.;
    let h = elevation(tile, local(x), local(y));
    let grain = (x * 53 + y * 137 + x * y * 17 + tile * 23) % 101;
    match h {
        ..0.45 => 0x195c83,
        ..0.85 => 0x197e9d,
        ..1.15 => 0x20a4b1,
        ..1.37 => 0x48c7bf,
        ..1.52 => 0x88e2cc,
        ..BEACH => 0xe0fff1,
        ..1.79 => 0xffecac,
        ..1.91 => 0xe9b96d,
        ..2.12 => 0xb9d867,
        ..2.63 if grain < 8 => 0xc6e271,
        ..2.63 => 0x83c45c,
        ..2.82 => 0x54ad62,
        _ if grain < 12 => 0x41995a,
        _ => 0x368858,
    }
}

// Sparse transparent details share the last row of the terrain atlas.
pub(super) fn details(x: u32, y: u32) -> Option<usize> {
    let seed = x.wrapping_mul(0x9e3779b9) ^ y.wrapping_mul(0x85ebca6b);
    let roll = (seed ^ (seed >> 16)) % 100;
    match cell(x, y) {
        255 if roll < 60 => Some(256),
        0 | 85 if roll < 3 => Some(BOAT),
        0 | 85 if roll < 38 => Some(258 + (roll % 2) as usize),
        _ => None,
    }
}

fn decoration(sprite: usize, x: usize, y: usize) -> u32 {
    let art = match sprite {
        0 => [
            "       h        ",
            "      hhm       ",
            "      hhm       ",
            "     hhmmm      ",
            "    hhmmmdm     ",
            "     hmmmd      ",
            "    hhmmmdd     ",
            "   hhmmdmddd    ",
            "    hmmdddd     ",
            "   hhmmmdddd    ",
            "  hhmmdmddddd   ",
            "   mddddddds    ",
            "    sswWssssss  ",
            "     swWssssss  ",
            "       sssss    ",
            "                ",
        ],
        1 => [
            "                ",
            "        rr      ",
            "       w        ",
            "      ow o      ",
            "     oow oo     ",
            "    ooow ooo    ",
            "   oooow ooo    ",
            "  oooopw ooop   ",
            "  oppppw ppppp  ",
            "       w        ",
            " rrrrrrrrrrrrrr ",
            "  wwwwwwwwwwww  ",
            "   WWWWWWWWWW   ",
            "  ~~sssssssss~  ",
            "        ~~~     ",
            "                ",
        ],
        2 if y == 4 && (2..=6).contains(&x) || y == 6 && (6..=8).contains(&x) => return 0x78e3e88c,
        3 if y == 11 && (9..=12).contains(&x) => return 0x78e3e870,
        4 => {
            let (x, y) = (x.min(15 - x), y.min(15 - y));
            return match (x, y) {
                (0, 0..=3) | (0..=3, 0) => 0xffee9dff,
                (1, 1..=3) | (1..=3, 1) => 0x102c43b0,
                _ => 0,
            };
        }
        5..=12 => return 0xdafff800 | ((13 - sprite as u32) * 28),
        _ => return 0,
    };
    match art[y].as_bytes()[x] {
        b'h' => 0x94d859ff,
        b'm' => 0x3eb365ff,
        b'd' => 0x146357ff,
        b's' => 0x09233960,
        b'w' => 0xae5841ff,
        b'W' => 0x563643ff,
        b'r' => 0xff6145ff,
        b'o' => 0xfff9daff,
        b'p' => 0xfbcc8bff,
        b'~' => 0xadfffac0,
        _ => 0,
    }
}
