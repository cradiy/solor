use super::{
    Clip, Damage, Draw, RasterScale, Result, Surface, ViewCaches, draw_bounds, include_changes,
    opaque_cover,
};

const BLOCK_SIZE: usize = 64;

#[derive(Clone, Copy)]
enum Block {
    Changed,
    Unmeasured,
    Measured(Clip),
}

#[derive(Default)]
pub(crate) struct RepairIndex {
    // The final block is always scanned first when looking for an opaque cover.
    blocks: Vec<Block>,
    backdrop_inputs: std::collections::BTreeMap<usize, Clip>,
}

#[derive(Clone, Copy)]
pub(crate) struct RepairSeed<'a> {
    pub(crate) clear_byte: u8,
    pub(crate) prefix_snapshot: Option<(usize, &'a Surface)>,
}

impl RepairIndex {
    pub(crate) fn new(draws: &[Draw], scale: RasterScale, canvas: Clip) -> Self {
        let mut index = Self::default();
        for (i, draw) in draws.iter().enumerate() {
            if let Some(input) = super::backdrop::footprint(draw, scale, canvas) {
                index.backdrop_inputs.insert(i, input);
            }
        }
        index
    }

    pub(crate) fn raw_damage(
        &mut self,
        previous: &solor::ViewFrame,
        current: &solor::ViewFrame,
        scale: RasterScale,
        canvas: Clip,
    ) -> Result<Damage> {
        let (old, new) = (previous.draws(), current.draws());
        let (prefix, suffix) = current.common_draw_edges(previous);
        let before = &old[prefix..old.len() - suffix];
        let after = &new[prefix..new.len() - suffix];
        let mut damage = Damage::default();
        let inputs = &mut self.backdrop_inputs;
        let mut compare = |offset, before: &[Draw], after: &[Draw], damage: &mut Damage| {
            include_changes(before, after, scale, canvas, damage, &mut |i, draw| {
                if let Some(input) = super::backdrop::footprint(draw, scale, canvas) {
                    inputs.insert(offset + i, input);
                } else if !inputs.is_empty() {
                    inputs.remove(&(offset + i));
                }
                Ok(())
            })
        };
        if old.len() != new.len() {
            *self = Self::new(new, scale, canvas);
            include_changes(
                before,
                after,
                scale,
                canvas,
                &mut damage,
                &mut |_, _| Ok(()),
            )?;
        } else if self.blocks.is_empty() {
            compare(prefix, before, after, &mut damage)?;
            if new.len() >= 2 * BLOCK_SIZE && !damage.is_empty() {
                self.blocks
                    .resize(new.len().div_ceil(BLOCK_SIZE) - 1, Block::Unmeasured);
            }
        } else if !after.is_empty() {
            for (i, (before, after)) in old
                .chunks(BLOCK_SIZE)
                .zip(new.chunks(BLOCK_SIZE))
                .enumerate()
                .take((new.len() - suffix).div_ceil(BLOCK_SIZE))
                .skip(prefix / BLOCK_SIZE)
            {
                let changed = compare(i * BLOCK_SIZE, before, after, &mut damage)?;
                if let Some(block) = self.blocks.get_mut(i) {
                    if changed {
                        *block = Block::Changed;
                    } else if matches!(block, Block::Changed) {
                        *block = Block::Unmeasured;
                    }
                }
            }
        }
        Ok(damage)
    }

    pub(crate) fn has_backdrop_before(&self, prefix: usize, damage: &Damage) -> bool {
        self.backdrop_inputs.range(..prefix).any(|(_, &input)| {
            damage
                .rects()
                .iter()
                .any(|rect| !rect.intersect(input).empty())
        })
    }

    pub(crate) fn prefix_worth_caching(
        &self,
        prefix: usize,
        damage: &Damage,
        draws: &[Draw],
        scale: RasterScale,
    ) -> bool {
        if self.has_backdrop_before(prefix, damage) {
            return true;
        }
        let limit = prefix.min(draws.len());
        let mut intersecting = 0usize;
        for draw in draws[..limit].iter().rev() {
            if !damage.rects().is_empty()
                && damage
                    .rects()
                    .iter()
                    .all(|&rect| matches!(opaque_cover(draw, scale, rect), Ok(Some(_))))
            {
                break;
            }
            let Ok(bounds) = super::device_bounds(draw, scale) else {
                return true;
            };
            if bounds.empty()
                || !damage
                    .rects()
                    .iter()
                    .any(|rect| !rect.intersect(bounds).empty())
            {
                continue;
            }
            let non_trivial = match draw {
                Draw::Fill { fill, .. } => !matches!(fill, solor::Fill::Solid(_)),
                Draw::ImageBatch { .. }
                | Draw::Polygon { .. }
                | Draw::Polyline { .. }
                | Draw::Shadow { .. }
                | Draw::Svg { .. }
                | Draw::LayerPair { .. }
                | Draw::Group { .. }
                | Draw::Masked { .. }
                | Draw::BackdropBlur { .. }
                | Draw::BackdropEffect { .. } => true,
                _ => false,
            };
            if non_trivial {
                return true;
            }
            intersecting += 1;
            if intersecting >= 4 {
                return true;
            }
        }
        false
    }

    pub(crate) fn expand_backdrop_damage(&self, mut damage: Damage, min_index: usize) -> Damage {
        // A repair that intersects a filter >= min_index must reconstruct its source pixels.
        // Backdrops strictly below min_index are already preserved in the prefix snapshot.
        while self.backdrop_inputs.range(min_index..).any(|(_, &input)| {
            damage
                .rects()
                .iter()
                .any(|rect| !rect.intersect(input).empty() && rect.union(input) != *rect)
        }) {
            let mut expanded = Damage::default();
            for &rect in damage.rects() {
                let area =
                    self.backdrop_inputs
                        .range(min_index..)
                        .fold(rect, |area, (_, &input)| {
                            if area.intersect(input).empty() {
                                area
                            } else {
                                area.union(input)
                            }
                        });
                expanded.include(area);
            }
            damage = expanded;
        }
        damage
    }

    pub(crate) fn expand_backdrop_damage_before(
        &self,
        mut damage: Damage,
        max_index: usize,
    ) -> Damage {
        while self.backdrop_inputs.range(..max_index).any(|(_, &input)| {
            damage
                .rects()
                .iter()
                .any(|rect| !rect.intersect(input).empty() && rect.union(input) != *rect)
        }) {
            let mut expanded = Damage::default();
            for &rect in damage.rects() {
                let area =
                    self.backdrop_inputs
                        .range(..max_index)
                        .fold(rect, |area, (_, &input)| {
                            if area.intersect(input).empty() {
                                area
                            } else {
                                area.union(input)
                            }
                        });
                expanded.include(area);
            }
            damage = expanded;
        }
        damage
    }

    pub(crate) fn repair(
        &mut self,
        surface: &mut Surface,
        draws: &[Draw],
        scale: RasterScale,
        clip: Clip,
        seed: RepairSeed<'_>,
        caches: &mut ViewCaches,
    ) -> Result<()> {
        let step = if self.blocks.is_empty() {
            draws.len().max(1)
        } else {
            BLOCK_SIZE
        };
        let snap_count = seed.prefix_snapshot.map_or(0, |(c, _)| c);
        let mut background = [seed.clear_byte; 4];
        let mut start = snap_count;
        let mut found_cover = false;
        'search: for (i, block) in draws.chunks(step).enumerate().rev() {
            let block_start = i * step;
            let block_end = block_start + block.len();
            if block_end <= snap_count {
                break;
            }
            if let Some(slot) = self.blocks.get_mut(i) {
                if matches!(slot, Block::Unmeasured) {
                    *slot = Block::Measured(draw_bounds(block, scale));
                }
                if let Block::Measured(bounds) = slot
                    && bounds.intersect(clip).empty()
                {
                    continue;
                }
            }
            let min_offset = snap_count.saturating_sub(block_start);
            for (offset, draw) in block.iter().enumerate().skip(min_offset).rev() {
                if let Some(color) = opaque_cover(draw, scale, clip)? {
                    background = [color.red, color.green, color.blue, 255];
                    start = block_start + offset + 1;
                    found_cover = true;
                    break 'search;
                }
            }
        }
        if !found_cover
            && let Some((count, snap_surface)) = seed.prefix_snapshot.filter(|(c, _)| *c > 0)
        {
            surface.copy_region(snap_surface, clip);
            start = count;
        } else if self.backdrop_inputs.is_empty() && self.blocks.is_empty() {
            surface.clear_uncovered_rows(clip, background, &draws[start..], scale)?;
        } else {
            surface.clear_region(clip, background);
        }
        let mut replay = caches.replay(scale);
        for (i, block) in draws.chunks(step).enumerate().skip(start / step) {
            if let Some(Block::Measured(bounds)) = self.blocks.get(i)
                && bounds.intersect(clip).empty()
            {
                continue;
            }
            surface.replay_commands(
                &block[start.saturating_sub(i * step)..],
                scale,
                clip,
                &mut replay,
            );
        }
        Ok(())
    }
}

impl Surface {
    // Without backdrop sampling, opaque fills can initialize whole scanlines
    // during replay. Only the gaps and fractional edges need a separate clear.
    fn clear_uncovered_rows(
        &mut self,
        mut remaining: Clip,
        background: [u8; 4],
        draws: &[Draw],
        scale: RasterScale,
    ) -> Result<()> {
        for draw in draws {
            let Draw::Fill { origin, size, .. } = draw else {
                continue;
            };
            let top = f64::from(origin.y) * scale.0;
            let bottom = top + f64::from(size.height) * scale.0;
            let clipped = super::clip_to_content(remaining, draw.content_clip(), scale);
            let band = Clip {
                top: clipped.top.max(top.ceil() as i64),
                bottom: clipped.bottom.min(bottom.floor() as i64),
                ..remaining
            };
            if band.empty() || opaque_cover(draw, scale, band)?.is_none() {
                continue;
            }
            if remaining.top < band.top {
                self.clear_region(
                    Clip {
                        bottom: band.top,
                        ..remaining
                    },
                    background,
                );
            }
            remaining.top = band.bottom;
            if remaining.empty() {
                return Ok(());
            }
        }
        self.clear_region(remaining, background);
        Ok(())
    }

    pub(crate) fn clear_region(&mut self, clip: Clip, background: [u8; 4]) {
        let stride = self.size.width as usize * 4;
        let start = clip.top as usize * stride + clip.left as usize * 4;
        let row = start..start + (clip.right - clip.left) as usize * 4;
        self.rgba[row.clone()]
            .as_chunks_mut::<4>()
            .0
            .fill(background);
        for y in 1..(clip.bottom - clip.top) as usize {
            self.rgba.copy_within(row.clone(), start + y * stride);
        }
    }
}
