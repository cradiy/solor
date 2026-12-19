mod command;
mod placeholder;

use crate::{TerminalArea, grid::Rect};
pub use command::{Action, Command, Reply, Value};
pub use placeholder::write_placeholders;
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
    pub fn clear(&mut self, out: &mut impl Write) -> io::Result<()> {
        for id in self.ids.values() {
            delete(out, *id, true)?;
        }
        self.ids.clear();
        self.visible.clear();
        Ok(())
    }

    pub fn sync(
        &mut self,
        out: &mut impl Write,
        pictures: &mut Vec<Picture>,
        area: TerminalArea,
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
            delete(out, *id, !next.contains_key(asset))?;
        }
        for picture in pictures.iter() {
            let id = match next.get(&picture.asset) {
                Some(id) => *id,
                None => {
                    let id = next_id()?;
                    upload(out, id, &picture.asset)?;
                    next.insert(picture.asset.clone(), id);
                    id
                }
            };
            let r = picture.rect;
            let s = picture.source;
            area.move_to(out, r.x, r.y)?;
            Command::new(Action::Place)
                .set('i', id)
                .set('q', 2)
                .set('C', 1)
                .set('z', -1)
                .set('c', (r.right - r.x) as u32)
                .set('r', (r.bottom - r.y) as u32)
                .set('x', s.left as u32)
                .set('y', s.top as u32)
                .set('w', (s.right - s.left) as u32)
                .set('h', (s.bottom - s.top) as u32)
                .write_to(out, &[])?;
        }
        self.ids = next;
        std::mem::swap(&mut self.visible, pictures);
        pictures.clear();
        Ok(true)
    }
}

/// Allocates a process-local image ID shared with Solor's terminal views.
pub fn next_id() -> io::Result<u32> {
    static NEXT: AtomicU32 = AtomicU32::new(1);
    NEXT.try_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
        .map_err(|_| io::Error::other("Kitty image identifiers exhausted"))
}

pub(super) fn straight_alpha(bytes: &mut [u8]) {
    for [r, g, b, a] in bytes.as_chunks_mut::<4>().0 {
        if *a != 255 && *a != 0 {
            let alpha = u32::from(*a);
            for v in [r, g, b] {
                *v = ((u32::from(*v) * 255 + alpha / 2) / alpha).min(255) as u8;
            }
        }
    }
}

fn upload(out: &mut impl Write, id: u32, asset: &ImageAsset) -> io::Result<()> {
    let size = asset.dimensions();
    Command::new(Action::Transmit)
        .set('f', 32)
        .set('i', id)
        .set('s', size.width)
        .set('v', size.height)
        .set('q', 2)
        .encode(out, asset.pixels().as_flattened(), true)
}

pub(super) fn delete(out: &mut impl Write, id: u32, free: bool) -> io::Result<()> {
    Command::new(Action::Delete)
        .set('d', if free { 'I' } else { 'i' })
        .set('i', id)
        .set('q', 2)
        .write_to(out, &[])
}
