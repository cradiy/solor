use anyhow::Result;
use solor::{ImageAsset, ImageSampling};
use solor_game::SpriteAtlas;

pub const GRASS: usize = 0;
pub const ROCK: usize = 1;
pub const PLANK: usize = 2;
pub const MEADOW: usize = 3;
pub const FLAG: usize = 4;
pub const LIT_FLAG: usize = 5;
pub const GATE: usize = 6;
pub const LEFT: usize = 7;
pub const RIGHT: usize = 8;
pub const UP: usize = 9;
pub const DOWN: usize = 10;
pub const PRESSED: usize = 4;
const CAT: usize = DOWN + PRESSED + 1;

const COURIER: [&str; 16] = [
    "    ##     ##   ",
    "    #W#   #W#   ",
    "    #WR###RW#   ",
    "   #WWWWWWWWW#  ",
    "   #WWWWWWWWWW# ",
    "   #SWW#######S#",
    "   #SW##T##T####",
    "   #SS##T##T### ",
    "    #SSSWWWWW#  ",
    " RR#RRRRRRRR#   ",
    "RYYRRYYYYYYR#   ",
    " RR #SSWWW#S#   ",
    "   #WW#SSS#W#   ",
    "    ##SSSS##    ",
    "     #WW##WW#   ",
    "     #######    ",
];

const FLOWERS: [&str; 8] = [
    "                ",
    "      W         ",
    "     WYW    R   ",
    "  G   W    RYR  ",
    "  GG  g     R   ",
    " GggG gG  G g G ",
    "  ggGgg  GgggGG ",
    "GggggggGgggggggG",
];

const ARCH: [&str; 16] = [
    "       YW       ",
    "      YWWY      ",
    "    YYRYYRYY    ",
    "   YR######RY   ",
    "  YR##TTTT##RY  ",
    "  Y##TBBBBT##Y  ",
    "  R#TBBAAAAT#R  ",
    "  R#TBAWWAAT#R  ",
    " YWYTAWWWWATYWY ",
    "  Y#TAAWWAAT#Y  ",
    "  R#TAABBBAA#R  ",
    "  R#TABBBBAA#R  ",
    "  R#TBBBBBBA#R  ",
    " YYYTBBBBBBTYYY ",
    " RRRYYYYYYYYRRR ",
    "################",
];

fn arrow(tile: usize, x: usize, y: usize) -> u8 {
    let pressed = tile > DOWN;
    let direction = if pressed { tile - PRESSED } else { tile };
    let (u, v) = match direction {
        LEFT => (y, x),
        RIGHT => (y, 15 - x),
        UP => (x, y),
        _ => (x, 15 - y),
    };
    let dx = u.abs_diff(7).min(u.abs_diff(8));
    if (dx <= 4 && (3 + dx..=5 + dx).contains(&v)) || (dx <= 1 && (6..=11).contains(&v)) {
        return if pressed { b'#' } else { b'W' };
    }
    let corner = x.min(15 - x) + y.min(15 - y);
    match (x, y) {
        _ if corner < 3 => b' ',
        (0 | 15, _) | (_, 0 | 15) => b'#',
        _ if corner == 3 => b'#',
        (_, 1) if pressed => b'W',
        (_, 1) => b'A',
        (_, 13..=14) if pressed => b'O',
        (_, 13..=14) => b'P',
        _ if pressed => b'Y',
        _ => b'H',
    }
}

fn symbol(tile: usize, x: usize, y: usize) -> u8 {
    match tile {
        GRASS | ROCK => {
            let z = (x * 13 + y * 7) % 17;
            match y {
                0 if tile == GRASS => b'L',
                1..=2 if tile == GRASS => b'G',
                3..=6 if tile == GRASS && y <= 3 + (x / 2 * 7 % 4) => b'g',
                3..=7 if tile == GRASS => b'#',
                _ if ((x + y / 2) / 5 + y / 6).is_multiple_of(3) => b'P',
                _ if z < 2 => b'p',
                _ => b'V',
            }
        }
        PLANK => match (x, y) {
            (0 | 15, 0..=5) | (_, 5) => b'#',
            (_, 0) => b'W',
            (2 | 13, 2) => b'#',
            (_, 1..=2) => b'Y',
            (_, 3..=4) => b'O',
            (2..=3 | 12..=13, 6..=8) => b'P',
            (4..=11, 6..=10) if x.abs_diff(7) + y == 10 => b'O',
            _ => b' ',
        },
        MEADOW if y < 8 => b' ',
        MEADOW => FLOWERS[y - 8].as_bytes()[x],
        FLAG | LIT_FLAG => match (x, y) {
            (2..=4, 0..=2) => b'Y',
            (3, _) => b'#',
            (4..=14, 3..=9) if x + 2 < 16 + y.abs_diff(6) => {
                if x.abs_diff(8) + y.abs_diff(6) <= 1 {
                    b'W'
                } else if tile == FLAG {
                    b'P'
                } else {
                    b'R'
                }
            }
            _ => b' ',
        },
        GATE => ARCH[y].as_bytes()[x],
        LEFT..CAT => arrow(tile, x, y),
        _ => {
            let x = if tile >= CAT + 3 { 15 - x } else { x };
            match ((tile - CAT) % 3, y) {
                (1, 14) => b"  #WW#     #WW# "[x],
                (1, 15) => b"  ###       ### "[x],
                (2, 14) => b"   ##     ##    "[x],
                (2, 15) => b' ',
                _ => COURIER[y].as_bytes()[x],
            }
        }
    }
}

pub fn terrain() -> Result<SpriteAtlas> {
    Ok(atlas(0..CAT, 1)?.with_sampling(ImageSampling::Nearest))
}

pub fn courier() -> Result<SpriteAtlas> {
    // Filter only a narrow band at each pixel-art edge as the courier moves between pixels.
    atlas(CAT..CAT + 6, 4)
}

fn atlas(tiles: std::ops::Range<usize>, scale: usize) -> Result<SpriteAtlas> {
    let side = 16 * scale;
    let width = side * tiles.len();
    let mut pixels = Vec::with_capacity(width * side * 4);
    for y in 0..side {
        for x in 0..width {
            let rgb: u32 = match symbol(tiles.start + x / side, x % side / scale, y / scale) {
                b'H' => {
                    pixels.extend_from_slice(&[0x21, 0x18, 0x37, 196]);
                    continue;
                }
                b'#' => 0x211837,
                b'P' => 0x49315d,
                b'V' => 0x392654,
                b'p' => 0x64406b,
                b'L' => 0xf9f693,
                b'G' => 0x95de85,
                b'g' => 0x389885,
                b'Y' => 0xffc544,
                b'O' => 0xbf5945,
                b'R' => 0xf3435e,
                b'W' => 0xfffbe2,
                b'S' => 0xc5bce4,
                b'T' => 0x5afaea,
                b'B' => 0x4546a4,
                b'A' => 0x8570e8,
                _ => {
                    pixels.extend_from_slice(&[0; 4]);
                    continue;
                }
            };
            pixels.extend_from_slice(&((rgb << 8) | 255).to_be_bytes());
        }
    }
    SpriteAtlas::grid(
        ImageAsset::from_rgba8(width as u32, side as u32, pixels)?,
        tiles.len() as u32,
        1,
    )
}
