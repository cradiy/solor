use crate::{
    pixels::Surface,
    view::{RepairIndex, RepairSeed, ViewCaches, common_prefix_len, draw_bounds},
};
use anyhow::Result;
use solor::{
    ViewFrame,
    layout::Size,
    platform::{UiWindow, ViewRenderer, WindowBackground},
    raster::{Clip, Damage, DeviceSize, RasterFrame, RasterScale, Rgba8},
};

/// A mounted window rendered into retained RGBA8 pixels.
pub type CpuWindow = UiWindow<CpuRenderer>;

/// Retained CPU pixels, damage index and resource caches for one window.
pub struct CpuRenderer {
    clear_byte: u8,
    retained: Option<RetainedView>,
    prefix_spare: Option<Vec<u8>>,
    caches: ViewCaches,
}
struct RetainedView {
    logical: Size,
    scale: RasterScale,
    surface: Surface,
    frame: ViewFrame,
    index: RepairIndex,
    prefix_cache: Option<PrefixSnapshot>,
}
struct PrefixSnapshot {
    count: usize,
    surface: Surface,
}

fn can_cache_prefix(physical: DeviceSize, pixel_budget: Option<u64>) -> bool {
    match pixel_budget {
        None => true,
        Some(budget) => 2 * u64::from(physical.width) * u64::from(physical.height) <= budget,
    }
}

fn clip_area(clip: Clip) -> u64 {
    if clip.empty() {
        0
    } else {
        (clip.right - clip.left) as u64 * (clip.bottom - clip.top) as u64
    }
}

fn damage_area(damage: &Damage) -> u64 {
    damage.rects().iter().copied().map(clip_area).sum()
}

fn clone_surface_reusing(src: &Surface, spare: &mut Option<Vec<u8>>) -> Surface {
    let mut rgba = spare.take().unwrap_or_default();
    rgba.clear();
    rgba.extend_from_slice(&src.rgba);
    Surface {
        size: src.size,
        rgba,
    }
}

fn recycle_prefix_cache(prefix_cache: &mut Option<PrefixSnapshot>, spare: &mut Option<Vec<u8>>) {
    if let Some(snap) = prefix_cache.take() {
        *spare = Some(snap.surface.rgba);
    }
}

impl From<WindowBackground> for CpuRenderer {
    fn from(background: WindowBackground) -> Self {
        Self::new(background, Some(solor::raster::DEFAULT_CPU_PIXEL_BUDGET))
    }
}

impl CpuRenderer {
    /// Creates a window renderer with a device-pixel budget per raster surface.
    pub fn new(background: WindowBackground, pixel_budget: Option<u64>) -> Self {
        Self {
            clear_byte: if background == WindowBackground::Opaque {
                255
            } else {
                0
            },
            retained: None,
            prefix_spare: None,
            caches: ViewCaches::new(pixel_budget, 512 * 1024),
        }
    }

    /// Align text origins to half device pixels at 2x density and above.
    /// This bounds vertical mask variants during scrolling without changing layout.
    pub fn with_half_pixel_text(mut self) -> Self {
        self.caches.rasterizer = self.caches.rasterizer.with_half_pixel_text();
        self
    }

    /// Drops transient snapshot, prefix, backdrop, file-decode, and outline caches while keeping
    /// the retained surface for incremental damage repair on the next repaint.
    pub fn trim_idle_caches(&mut self) {
        if let Some(retained) = &mut self.retained {
            retained.prefix_cache = None;
        }
        self.prefix_spare = None;
        self.caches.clear_idle_caches();
    }

    /// Drops the retained framebuffer and all rebuildable raster caches while a window is hidden.
    pub fn trim_hidden_caches(&mut self) {
        self.retained = None;
        self.prefix_spare = None;
        self.caches.clear_hidden_caches();
    }
}
impl ViewRenderer for CpuRenderer {
    type Target = Rgba8;

    fn has_svg_raster(&self, raster: &solor::raster::svg::SvgRaster, mask: bool) -> bool {
        self.caches.svgs.contains(raster, mask)
    }

    fn render(
        &mut self,
        frame: ViewFrame,
        size: Size,
        scale: RasterScale,
        reset: bool,
    ) -> Result<RasterFrame<'_>> {
        if reset {
            self.retained = None;
            self.prefix_spare = None;
            self.caches.clear_backdrop_cache();
        }
        self.caches.begin_frame(&frame);
        let result = self.render_surface(frame, size, scale);
        self.caches.end_frame();
        let (surface, damage) = result?;
        let retained = self.retained.insert(surface);
        Ok(RasterFrame {
            size: retained.surface.size,
            rgba: &retained.surface.rgba,
            request_callback: retained.frame.requests_animation_frame() || !damage.is_empty(),
            damage,
        })
    }

    fn trim_idle(&mut self) {
        self.trim_idle_caches();
    }

    fn trim_hidden(&mut self) {
        self.trim_hidden_caches();
    }
}

impl CpuRenderer {
    fn render_surface(
        &mut self,
        frame: ViewFrame,
        size: Size,
        scale: RasterScale,
    ) -> Result<(RetainedView, Damage)> {
        let physical = scale.buffer_size(size)?;
        let canvas = Clip::canvas(physical);
        // Take ownership before mutating pixels. On a raster error, retry from a clean image.
        let (surface, damage, index, prefix_cache) = match self.retained.take() {
            Some(mut old) if old.logical == size && old.scale == scale => {
                if let Some(pair_idx) = frame.draws().iter().position(|d| {
                    matches!(
                        d,
                        solor::Draw::LayerPair {
                            snapshot_key: Some(_),
                            ..
                        }
                    )
                }) && pair_idx + 1 == frame.draws().len()
                    && let solor::Draw::LayerPair {
                        origin,
                        size: pair_size,
                        inputs,
                        snapshot_key: Some(key),
                        ..
                    } = &frame.draws()[pair_idx]
                    && scale.bounds(*origin, *pair_size).intersect(canvas) == canvas
                    && old.frame.draws().len() == pair_idx + inputs[0].len()
                    && old.frame.draws()[..pair_idx] == frame.draws()[..pair_idx]
                    && old.frame.draws()[pair_idx..] == inputs[0][..]
                {
                    self.caches.preseed_snapshot_first(
                        *key,
                        canvas,
                        scale,
                        Surface {
                            size: old.surface.size,
                            rgba: old.surface.rgba.clone(),
                        },
                    );
                }
                let (hint_prefix, _) = frame.common_draw_edges(&old.frame);
                let unchanged_prefix =
                    common_prefix_len(old.frame.draws(), frame.draws(), hint_prefix);
                if old
                    .prefix_cache
                    .as_ref()
                    .is_some_and(|snap| snap.count > unchanged_prefix)
                {
                    recycle_prefix_cache(&mut old.prefix_cache, &mut self.prefix_spare);
                }
                if unchanged_prefix == old.frame.draws().len()
                    && frame.draws().len() > unchanged_prefix
                    && unchanged_prefix > 0
                    && old.prefix_cache.is_none()
                    && can_cache_prefix(physical, self.caches.pixel_budget)
                {
                    old.prefix_cache = Some(PrefixSnapshot {
                        count: unchanged_prefix,
                        surface: clone_surface_reusing(&old.surface, &mut self.prefix_spare),
                    });
                }
                let repaired = (|| -> Result<Damage> {
                    let raw_damage = old.index.raw_damage(&old.frame, &frame, scale, canvas)?;
                    let snap_count = old.prefix_cache.as_ref().map_or(0, |s| s.count);
                    if !raw_damage.is_empty()
                        && unchanged_prefix > snap_count
                        && can_cache_prefix(physical, self.caches.pixel_budget)
                        && old.index.prefix_worth_caching(
                            unchanged_prefix,
                            &raw_damage,
                            frame.draws(),
                            scale,
                        )
                    {
                        let budget_area = damage_area(&raw_damage).saturating_mul(3).max(256 * 256);
                        if let Some(snap) = old.prefix_cache.as_mut() {
                            let promo_bounds =
                                draw_bounds(&frame.draws()[snap.count..unchanged_prefix], scale)
                                    .intersect(canvas);
                            let old_tail_bounds =
                                draw_bounds(&old.frame.draws()[unchanged_prefix..], scale)
                                    .intersect(canvas);
                            if old_tail_bounds.empty() {
                                snap.surface.rgba.clear();
                                snap.surface.rgba.extend_from_slice(&old.surface.rgba);
                                snap.count = unchanged_prefix;
                            } else if clip_area(old_tail_bounds) < clip_area(promo_bounds) {
                                snap.surface.rgba.clear();
                                snap.surface.rgba.extend_from_slice(&old.surface.rgba);
                                let tail_damage = old.index.expand_backdrop_damage_before(
                                    Damage::from_rect(old_tail_bounds),
                                    unchanged_prefix,
                                );
                                for &area in tail_damage.rects() {
                                    snap.surface.clear_region(area, [self.clear_byte; 4]);
                                    snap.surface.replay(
                                        &frame.draws()[..unchanged_prefix],
                                        scale,
                                        area,
                                        &mut self.caches,
                                    );
                                }
                                snap.count = unchanged_prefix;
                            } else if clip_area(promo_bounds) <= budget_area {
                                if !promo_bounds.empty() {
                                    snap.surface.replay(
                                        &frame.draws()[snap.count..unchanged_prefix],
                                        scale,
                                        promo_bounds,
                                        &mut self.caches,
                                    );
                                }
                                snap.count = unchanged_prefix;
                            }
                        } else {
                            let tail_bounds =
                                draw_bounds(&old.frame.draws()[unchanged_prefix..], scale)
                                    .intersect(canvas);
                            if clip_area(tail_bounds) <= budget_area {
                                let mut surf =
                                    clone_surface_reusing(&old.surface, &mut self.prefix_spare);
                                if !tail_bounds.empty() {
                                    let tail_damage = old.index.expand_backdrop_damage_before(
                                        Damage::from_rect(tail_bounds),
                                        unchanged_prefix,
                                    );
                                    for &area in tail_damage.rects() {
                                        surf.clear_region(area, [self.clear_byte; 4]);
                                        surf.replay(
                                            &frame.draws()[..unchanged_prefix],
                                            scale,
                                            area,
                                            &mut self.caches,
                                        );
                                    }
                                }
                                old.prefix_cache = Some(PrefixSnapshot {
                                    count: unchanged_prefix,
                                    surface: surf,
                                });
                            }
                        }
                    }
                    let min_idx = old.prefix_cache.as_ref().map_or(0, |s| s.count);
                    let damage = old.index.expand_backdrop_damage(raw_damage, min_idx);
                    let seed = RepairSeed {
                        clear_byte: self.clear_byte,
                        prefix_snapshot: old.prefix_cache.as_ref().map(|s| (s.count, &s.surface)),
                    };
                    for &area in damage.rects() {
                        old.index.repair(
                            &mut old.surface,
                            frame.draws(),
                            scale,
                            area,
                            seed,
                            &mut self.caches,
                        )?;
                    }
                    Ok(damage)
                })();
                match repaired {
                    Ok(damage) => (old.surface, damage, old.index, old.prefix_cache),
                    Err(error) => {
                        log::warn!("repairing CPU frame: {error}");
                        self.prefix_spare = None;
                        old.surface.reset(
                            physical,
                            scale,
                            self.clear_byte,
                            self.caches.pixel_budget,
                        )?;
                        old.surface
                            .replay(frame.draws(), scale, canvas, &mut self.caches);
                        (
                            old.surface,
                            Damage::from_rect(canvas),
                            RepairIndex::new(frame.draws(), scale, canvas),
                            None,
                        )
                    }
                }
            }
            Some(mut old) => {
                self.caches.clear_backdrop_cache();
                self.prefix_spare = None;
                old.surface
                    .reset(physical, scale, self.clear_byte, self.caches.pixel_budget)?;
                old.surface
                    .replay(frame.draws(), scale, canvas, &mut self.caches);
                (
                    old.surface,
                    Damage::from_rect(canvas),
                    RepairIndex::new(frame.draws(), scale, canvas),
                    None,
                )
            }
            None => (
                Surface::raster_view(&frame, physical, scale, self.clear_byte, &mut self.caches)?,
                Damage::from_rect(canvas),
                RepairIndex::new(frame.draws(), scale, canvas),
                None,
            ),
        };
        Ok((
            RetainedView {
                logical: size,
                scale,
                surface,
                frame,
                index,
                prefix_cache,
            },
            damage,
        ))
    }
}
