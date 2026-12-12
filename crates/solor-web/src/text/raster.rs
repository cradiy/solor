use super::{BrowserFont, BrowserResult, PositionedLine};
use solor::{
    layout::Origin,
    raster::{Clip, RasterScale},
    text::{TextMaskSink, TextMaskSource},
};
use std::{cell::RefCell, collections::VecDeque, io, rc::Rc};
use wasm_bindgen::{JsCast, JsError, JsValue};
use web_sys::{CanvasRenderingContext2d, Document, HtmlCanvasElement};

const TILE_WIDTH: usize = 2048;
const TILE_HEIGHT: usize = 256;
const CACHE_BYTES: usize = 2 * 1024 * 1024;
const CACHE_ENTRIES: usize = 256;
const PHASES: i64 = 64;

pub(super) struct TextCanvas {
    surface: HtmlCanvasElement,
    pub context: CanvasRenderingContext2d,
    cache: RefCell<MaskCache>,
}

impl TextCanvas {
    pub fn new(document: &Document) -> BrowserResult<Self> {
        let surface: HtmlCanvasElement = document.create_element("canvas")?.dyn_into()?;
        surface.set_width(1);
        surface.set_height(1);
        let options = js_sys::Object::new();
        js_sys::Reflect::set(
            &options,
            &JsValue::from_str("willReadFrequently"),
            &JsValue::TRUE,
        )?;
        let context = surface
            .get_context_with_context_options("2d", &options)?
            .ok_or_else(|| JsError::new("browser text canvas unavailable"))?
            .dyn_into()?;
        Ok(Self {
            surface,
            context,
            cache: RefCell::default(),
        })
    }

    fn mask(
        &self,
        key: MaskKey,
        fonts: &[BrowserFont],
        line: &PositionedLine,
    ) -> io::Result<Rc<[u8]>> {
        if let Some(entry) = self
            .cache
            .borrow()
            .entries
            .iter()
            .find(|entry| entry.key == key)
        {
            return Ok(entry.mask.clone());
        }
        let bounds = key.bounds;
        let width = (bounds.right - bounds.left) as u32;
        let height = (bounds.bottom - bounds.top) as u32;
        if self.surface.width() != width {
            self.surface.set_width(width);
        }
        if self.surface.height() != height {
            self.surface.set_height(height);
        }
        let ctx = &self.context;
        ctx.set_transform(1.0, 0.0, 0.0, 1.0, 0.0, 0.0)
            .map_err(io_error)?;
        ctx.clear_rect(0.0, 0.0, f64::from(width), f64::from(height));
        let scale = f64::from_bits(key.scale);
        ctx.set_transform(
            scale,
            0.0,
            0.0,
            scale,
            f64::from(key.x_phase) / PHASES as f64 - bounds.left as f64,
            f64::from(key.y_phase) / PHASES as f64 - bounds.top as f64,
        )
        .map_err(io_error)?;
        if line.runs.is_empty() {
            fonts[0].apply(ctx, line.rtl, line.word_spacing);
            ctx.fill_text(&line.text, 0.0, 0.0).map_err(io_error)?;
        } else {
            for run in &line.runs {
                fonts[run.font_index].apply(ctx, line.rtl, line.word_spacing);
                ctx.fill_text(&run.text, f64::from(run.x_offset), f64::from(run.y_offset))
                    .map_err(io_error)?;
            }
        }
        let image = ctx
            .get_image_data(0.0, 0.0, f64::from(width), f64::from(height))
            .map_err(io_error)?;
        let mask: Rc<[u8]> = image
            .data()
            .0
            .as_chunks::<4>()
            .0
            .iter()
            .map(|pixel| pixel[3])
            .collect();
        let mut cache = self.cache.borrow_mut();
        while cache.entries.len() >= CACHE_ENTRIES || cache.bytes + mask.len() > CACHE_BYTES {
            let Some(entry) = cache.entries.pop_front() else {
                break;
            };
            cache.bytes -= entry.mask.len();
        }
        cache.bytes += mask.len();
        cache.entries.push_back(MaskEntry {
            key,
            mask: mask.clone(),
        });
        Ok(mask)
    }
}

fn io_error(error: JsValue) -> io::Error {
    io::Error::other(format!("browser text rasterization: {error:?}"))
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct MaskKey {
    layout: u64,
    line: usize,
    scale: u64,
    x_phase: u8,
    y_phase: u8,
    bounds: Clip,
}

struct MaskEntry {
    key: MaskKey,
    mask: Rc<[u8]>,
}

#[derive(Default)]
struct MaskCache {
    entries: VecDeque<MaskEntry>,
    bytes: usize,
}

pub(super) struct ParagraphRaster {
    pub canvas: Rc<TextCanvas>,
    pub fonts: Vec<BrowserFont>,
    pub lines: Vec<PositionedLine>,
    pub id: u64,
}

impl TextMaskSource for ParagraphRaster {
    fn rasterize(
        &self,
        origin: Origin,
        scale: RasterScale,
        clip: Clip,
        sink: &mut TextMaskSink<'_>,
    ) -> io::Result<()> {
        for (index, line) in self.lines.iter().enumerate() {
            let [left, top, right, bottom] = line.ink;
            if left >= right || top >= bottom {
                continue;
            }
            let phase = |logical: f64| {
                let fixed = (logical * scale.0 * PHASES as f64).round() as i64;
                (fixed.div_euclid(PHASES), fixed.rem_euclid(PHASES) as u8)
            };
            let (x, x_phase) = phase(f64::from(origin.x) + f64::from(line.x));
            let (y, y_phase) = phase(f64::from(origin.y) + f64::from(line.baseline));
            let min = |value: f64| (value * scale.0).floor() as i64 - 2;
            let max = |value: f64| (value * scale.0).ceil() as i64 + 2;
            let bounds = clip.intersect(Clip {
                left: x.saturating_add(min(left)),
                right: x.saturating_add(max(right)),
                top: y.saturating_add(min(top)),
                bottom: y.saturating_add(max(bottom)),
            });
            if bounds.empty() {
                continue;
            }
            for top in (bounds.top..bounds.bottom).step_by(TILE_HEIGHT) {
                for left in (bounds.left..bounds.right).step_by(TILE_WIDTH) {
                    let tile = Clip {
                        left,
                        top,
                        right: (left + TILE_WIDTH as i64).min(bounds.right),
                        bottom: (top + TILE_HEIGHT as i64).min(bounds.bottom),
                    };
                    let key = MaskKey {
                        layout: self.id,
                        line: index,
                        scale: scale.0.to_bits(),
                        x_phase,
                        y_phase,
                        bounds: Clip {
                            left: tile.left - x,
                            right: tile.right - x,
                            top: tile.top - y,
                            bottom: tile.bottom - y,
                        },
                    };
                    let mask = self.canvas.mask(key, &self.fonts, line)?;
                    sink(tile, &mask)?;
                }
            }
        }
        Ok(())
    }
}
