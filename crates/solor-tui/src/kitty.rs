use crate::grid::Rect;
use base64::{Engine, engine::general_purpose::STANDARD};
use solor::{ImageAsset, raster::Clip};
use std::{
    collections::HashMap,
    io::{self, Write},
    sync::atomic::{AtomicU32, Ordering},
};

pub(super) fn detected() -> bool {
    use std::env::{var, var_os};
    if var_os("TMUX").is_some() || var_os("STY").is_some() {
        return false;
    }
    var_os("KITTY_WINDOW_ID").is_some()
        || matches!(var("TERM").as_deref(), Ok("xterm-kitty" | "xterm-ghostty"))
        || matches!(
            var("TERM_PROGRAM").as_deref(),
            Ok("Lune" | "WezTerm" | "ghostty" | "kitty")
        )
}

#[derive(PartialEq)]
pub(super) struct Picture {
    pub asset: ImageAsset,
    pub source: Clip,
    pub rect: Rect,
}

#[derive(Default)]
pub(super) struct Graphics {
    ids: HashMap<ImageAsset, u32>,
    visible: Vec<Picture>,
}

impl Graphics {
    pub fn sync(
        &mut self,
        out: &mut impl Write,
        pictures: &mut Vec<Picture>,
        reset: bool,
    ) -> io::Result<bool> {
        if !reset && self.visible == *pictures {
            return Ok(false);
        }
        // A single transfer can serve multiple cropped placements of the same asset.
        let mut next = HashMap::with_capacity(self.ids.len());
        for picture in pictures.iter() {
            if let Some(id) = self.ids.get(&picture.asset) {
                next.insert(picture.asset.clone(), *id);
            }
        }
        for (asset, id) in &self.ids {
            let kind = if next.contains_key(asset) { 'i' } else { 'I' };
            write!(out, "\x1b_Ga=d,d={kind},i={id},q=2;\x1b\\")?;
        }
        for picture in pictures.iter() {
            let id = match next.get(&picture.asset) {
                Some(id) => *id,
                None => {
                    static NEXT: AtomicU32 = AtomicU32::new(1);
                    let id = NEXT.fetch_add(1, Ordering::Relaxed);
                    if id == 0 {
                        return Err(io::Error::other("Kitty image identifiers exhausted"));
                    }
                    upload(out, id, &picture.asset)?;
                    next.insert(picture.asset.clone(), id);
                    id
                }
            };
            let r = picture.rect;
            let s = picture.source;
            write!(
                out,
                "\x1b[{};{}H\x1b_Ga=p,i={id},q=2,C=1,z=-1,c={},r={},x={},y={},w={},h={};\x1b\\",
                r.y + 1,
                r.x + 1,
                r.right - r.x,
                r.bottom - r.y,
                s.left,
                s.top,
                s.right - s.left,
                s.bottom - s.top
            )?;
        }
        self.ids = next;
        std::mem::swap(&mut self.visible, pictures);
        pictures.clear();
        Ok(true)
    }
}

fn upload(out: &mut impl Write, id: u32, asset: &ImageAsset) -> io::Result<()> {
    let size = asset.dimensions();
    let mut raw = [0u8; 3072];
    let mut encoded = [0u8; 4096];
    let mut chunks = asset.pixels().chunks(raw.len() / 4);
    write!(
        out,
        "\x1b_Ga=t,f=32,i={id},s={},v={},",
        size.width, size.height
    )?;
    while let Some(chunk) = chunks.next() {
        for (&[r, g, b, a], dst) in chunk.iter().zip(raw.as_chunks_mut::<4>().0) {
            let straight = |v: u8| {
                if a == 0 {
                    0
                } else {
                    ((u32::from(v) * 255 + u32::from(a) / 2) / u32::from(a)).min(255) as u8
                }
            };
            dst.copy_from_slice(&[straight(r), straight(g), straight(b), a]);
        }
        let len = STANDARD
            .encode_slice(&raw[..chunk.len() * 4], &mut encoded)
            .map_err(io::Error::other)?;
        let more = chunks.len() != 0;
        write!(out, "q=2,m={};", u8::from(more))?;
        out.write_all(&encoded[..len])?;
        out.write_all(b"\x1b\\")?;
        if more {
            out.write_all(b"\x1b_G")?;
        }
    }
    Ok(())
}
