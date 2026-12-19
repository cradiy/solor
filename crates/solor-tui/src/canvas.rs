use crate::{
    TerminalArea,
    kitty::{self, Action, Command},
};
use flate2::{Compress, Compression, FlushCompress, Status};
use solor::{
    ViewFrame,
    layout::Size,
    platform::{ViewRenderer, WindowBackground},
    raster::{Clip, DeviceSize, RasterScale},
};
use solor_render_cpu::CpuRenderer;
use std::io::{self, Write};

// Placements start and end on whole cells even with a fractional display scale.
const TILE_COLS: u32 = 24;
const TILE_ROWS: u32 = 10;

pub(super) struct Canvas {
    passthrough: crate::Passthrough,
    renderer: CpuRenderer,
    extent: Option<(DeviceSize, u16, u16)>,
    images: Vec<u32>,
    pixels: Vec<u8>,
    compressed: Vec<u8>,
    compressor: Compress,
}

impl Canvas {
    pub fn new(passthrough: crate::Passthrough) -> Self {
        Self {
            passthrough,
            renderer: WindowBackground::Transparent.into(),
            extent: None,
            images: Vec::new(),
            pixels: Vec::new(),
            compressed: Vec::new(),
            compressor: Compress::new(Compression::fast(), true),
        }
    }

    pub fn clear(&mut self, out: &mut impl Write) -> io::Result<()> {
        for id in &self.images {
            kitty::delete(out, *id, None, self.passthrough)?;
        }
        self.images.clear();
        self.extent = None;
        Ok(())
    }

    pub fn present(
        &mut self,
        out: &mut impl Write,
        frame: ViewFrame,
        size: Size,
        scale: RasterScale,
        area: TerminalArea,
        reset: bool,
    ) -> anyhow::Result<bool> {
        let physical = scale.buffer_size(size)?;
        let extent = (physical, area.columns, area.rows);
        let reset = reset || self.extent != Some(extent);
        if reset {
            self.clear(out)?;
        }
        let frame = self.renderer.render(frame, size, scale, reset)?;
        if !reset && frame.damage.is_empty() {
            return Ok(false);
        }

        let cols = u32::from(area.columns);
        let rows = u32::from(area.rows);
        let x = |c| u64::from(physical.width) * u64::from(c) / u64::from(cols);
        let y = |r| u64::from(physical.height) * u64::from(r) / u64::from(rows);
        let stride = physical.width as usize * 4;
        let mut index = 0;
        for row in (0..rows).step_by(TILE_ROWS as usize) {
            let h = TILE_ROWS.min(rows - row);
            for col in (0..cols).step_by(TILE_COLS as usize) {
                let w = TILE_COLS.min(cols - col);
                let tile = Clip {
                    left: x(col) as i64,
                    right: x(col + w) as i64,
                    top: y(row) as i64,
                    bottom: y(row + h) as i64,
                };
                if reset {
                    self.images.push(kitty::next_id()?);
                }
                let id = self.images[index];
                index += 1;
                if !reset
                    && !frame
                        .damage
                        .rects()
                        .iter()
                        .any(|r| !r.intersect(tile).empty())
                {
                    continue;
                }
                self.pixels.clear();
                for line in tile.top..tile.bottom {
                    let start = line as usize * stride;
                    let bytes = &frame.rgba
                        [start + tile.left as usize * 4..start + tile.right as usize * 4];
                    self.pixels.extend_from_slice(bytes);
                }
                kitty::straight_alpha(&mut self.pixels);
                self.compressed.resize(self.pixels.len(), 0);
                self.compressor.reset();
                let status = self.compressor.compress(
                    &self.pixels,
                    &mut self.compressed,
                    FlushCompress::Finish,
                )?;
                let command = Command::new(Action::Display)
                    .passthrough(self.passthrough)
                    .set('i', id)
                    .set('C', 1)
                    .set('z', -1)
                    .set('c', w)
                    .set('r', h)
                    .set('f', 32)
                    .set('s', (tile.right - tile.left) as u32)
                    .set('v', (tile.bottom - tile.top) as u32)
                    .set('q', 2);
                area.move_to(out, col as usize, row as usize)?;
                if status == Status::StreamEnd {
                    command.set('o', 'z').write_to(
                        out,
                        &self.compressed[..self.compressor.total_out() as usize],
                    )?;
                } else {
                    command.write_to(out, &self.pixels)?;
                }
            }
        }
        self.extent = Some(extent);
        Ok(true)
    }
}
