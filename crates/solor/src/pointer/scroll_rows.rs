//! Scroll-time culling for vertically ordered rows in an overflow viewport.
use std::{collections::HashMap, collections::hash_map::Entry, ops::Range, sync::Arc};

use anyhow::Context as _;

use crate::{
    Instance, NodeId, Pixels, Result,
    element::{FramePaint, MountedNode},
    layout::{Origin, Size},
    platform::SurfaceRect,
    styled_body::{ContentInsets, StyledBody},
    text::Text,
};

#[derive(Default)]
pub(super) struct ScrollRows {
    containers: HashMap<NodeId, Option<RowBounds>>,
    indexed: usize,
}

impl ScrollRows {
    pub(super) fn is_indexed(&self, owner: NodeId) -> bool {
        matches!(self.containers.get(&owner), Some(Some(_)))
    }

    pub(super) fn note_scroll(&mut self, owner: NodeId, delta: Pixels) -> bool {
        let Some(Some(rows)) = self.containers.get_mut(&owner) else {
            return false;
        };
        rows.last_step = delta;
        true
    }

    pub(super) fn indexed(&self) -> usize {
        self.indexed
    }

    pub(super) fn layout(
        &mut self,
        instance: &Instance,
        owner: NodeId,
    ) -> Result<Option<&RowBounds>> {
        let rows = match self.containers.entry(owner) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => {
                let rows = RowBounds::from_layout(instance, owner)?;
                if let Some(rows) = &rows {
                    self.indexed += rows.nodes;
                }
                entry.insert(rows)
            }
        };
        Ok(rows.as_ref())
    }
}

#[derive(Default)]
pub(super) struct RowBounds {
    targets: Option<Arc<[RowTarget]>>,
    len: usize,
    nodes: usize,
    movable: bool,
    last_step: Pixels,
    extents: RowExtents,
}

#[derive(Clone, Copy, Default)]
struct RowExtents {
    min_child_y: Pixels,
    max_child_y: Pixels,
    min_content_y: Pixels,
    max_content_y: Pixels,
    max_height: Pixels,
}

// The nearest excluded rows bound how far this snapshot can travel.
pub(super) struct RowWindow {
    before: Option<Pixels>,
    after: Option<Pixels>,
    clip: Range<Pixels>,
    extents: RowExtents,
}

impl RowWindow {
    pub(super) fn covers(&self, origin: Pixels) -> bool {
        self.before
            .is_none_or(|y| self.extents.above(origin + y, self.clip.start))
            && self
                .after
                .is_none_or(|y| !self.extents.starts_before(origin + y, self.clip.end))
    }
}

impl RowExtents {
    fn starts_before(self, top: Pixels, end: Pixels) -> bool {
        top + self.min_child_y + self.min_content_y < end
    }

    fn above(self, top: Pixels, start: Pixels) -> bool {
        f64::from(start) - f64::from(top + self.max_child_y + self.max_content_y)
            >= f64::from(self.max_height)
    }
}

impl RowBounds {
    fn from_layout(instance: &Instance, owner: NodeId) -> Result<Option<Self>> {
        let mut rows = Self {
            movable: true,
            ..Self::default()
        };
        let children = instance.scene.children(owner)?;
        rows.len = children.len();
        let mut previous = None;
        let mut targets = Vec::new();
        for id in children {
            let node = &instance.bodies[&id];
            if !can_cull(instance, node) {
                return Ok(None);
            }
            let Some(layout) = instance.scene.geometry(id) else {
                return Ok(None);
            };
            if previous.is_some_and(|last| last > layout.origin.y) {
                return Ok(None);
            }
            let padding = node
                .handlers
                .as_deref()
                .filter(|_| node.hit_testable)
                .map(|h| h.padding);
            if padding.is_some() || node.focusable {
                targets.push(RowTarget {
                    node: id,
                    bounds: SurfaceRect {
                        origin: layout.origin,
                        size: layout.metrics.size,
                    },
                    padding,
                });
            }
            previous = Some(layout.origin.y);
            rows.include_box(instance, node, layout.metrics.size)?;
            let contents = instance.scene.children(id)?;
            if contents.len() > 0 && node.scroll_axes != Default::default() {
                return Ok(None);
            }
            for child in contents {
                let leaf = &instance.bodies[&child];
                if !can_cull(instance, leaf)
                    || leaf.handlers.is_some()
                    || leaf.focusable
                    || instance.scene.children(child)?.len() != 0
                {
                    return Ok(None);
                }
                let Some(layout) = instance.scene.geometry(child) else {
                    return Ok(None);
                };
                rows.extents.min_child_y = rows.extents.min_child_y.min(layout.origin.y);
                rows.extents.max_child_y = rows.extents.max_child_y.max(layout.origin.y);
                rows.include_box(instance, leaf, layout.metrics.size)?;
            }
        }
        if !targets.is_empty() {
            targets.sort_unstable_by_key(|target| target.node.sort_key());
            rows.targets = Some(targets.into());
        }
        Ok(Some(rows))
    }

    fn include_box(&mut self, instance: &Instance, node: &MountedNode, size: Size) -> Result<()> {
        self.nodes += 1;
        self.movable &= !node.is_group()
            && node.scroll_axes == Default::default()
            && node.handlers.as_deref().is_none_or(|h| {
                h.touch_min_size.is_none() && h.touch_hit_slop == Default::default()
            });
        self.extents.max_height = self.extents.max_height.max(size.height);
        if node.frame_paint == FramePaint::FixedLabel {
            let label = instance.scene.body::<StyledBody<Text>>(node.id)?;
            let y = label.origin().y;
            self.extents.min_content_y = self.extents.min_content_y.min(y);
            self.extents.max_content_y = self.extents.max_content_y.max(y);
            self.extents.max_height = self.extents.max_height.max(label.content_size(size).height);
        }
        Ok(())
    }

    pub(super) fn retain_neighbors(&self, viewport: Pixels) -> bool {
        self.movable && self.last_step.get().abs() < viewport.get()
    }

    pub(super) fn targets_at(
        &self,
        origin: Origin,
        slot: Option<usize>,
    ) -> Option<PlacedRowTargets> {
        Some(PlacedRowTargets {
            origin,
            slot,
            targets: self.targets.as_ref()?.clone(),
        })
    }

    pub(super) fn visible(
        &self,
        instance: &Instance,
        owner: NodeId,
        origin: Pixels,
        clip: &Range<Pixels>,
        retain: bool,
    ) -> Result<(Range<usize>, Option<RowWindow>)> {
        let row_y = |index| -> Result<Pixels> {
            let row = instance
                .scene
                .children(owner)?
                .nth(index)
                .context("missing scroll row")?;
            Ok(instance
                .scene
                .geometry(row)
                .context("missing scroll row geometry")?
                .origin
                .y)
        };
        let partition = |mut end: usize, before: &dyn Fn(Pixels) -> bool| -> Result<usize> {
            let mut start = 0;
            while start < end {
                let mid = start + (end - start) / 2;
                if before(origin + row_y(mid)?) {
                    start = mid + 1;
                } else {
                    end = mid;
                }
            }
            Ok(start)
        };
        // Use the same additions as painting for fractional origins and padded labels.
        let end = partition(self.len, &|top| self.extents.starts_before(top, clip.end))?;
        let start = partition(end, &|top| self.extents.above(top, clip.start))?;
        if !retain || start == end {
            return Ok((start..end, None));
        }
        let margin = end - start;
        let range = start.saturating_sub(margin)..end.saturating_add(margin).min(self.len);
        let window = RowWindow {
            before: range.start.checked_sub(1).map(row_y).transpose()?,
            after: (range.end < self.len)
                .then(|| row_y(range.end))
                .transpose()?,
            clip: clip.clone(),
            extents: self.extents,
        };
        Ok((range, Some(window)))
    }
}

fn can_cull(instance: &Instance, node: &MountedNode) -> bool {
    node.visible
        && node.frame_paint != FramePaint::Recorded
        && !instance.frame_handlers.contains_key(&node.id)
}

struct RowTarget {
    node: NodeId,
    bounds: SurfaceRect,
    padding: Option<ContentInsets>,
}

// A submitted frame owns the translation; pure scrolling shares the local boxes.
pub(super) struct PlacedRowTargets {
    origin: Origin,
    slot: Option<usize>,
    targets: Arc<[RowTarget]>,
}

impl PlacedRowTargets {
    pub(super) fn get(
        &self,
        node: NodeId,
        boxes: &[SurfaceRect],
    ) -> Option<(SurfaceRect, Option<ContentInsets>)> {
        let index = self
            .targets
            .binary_search_by_key(&node.sort_key(), |target| target.node.sort_key())
            .ok()?;
        let target = &self.targets[index];
        let bounds = SurfaceRect {
            origin: self
                .slot
                .map_or(self.origin, |slot| boxes[slot].origin)
                .checked_add(target.bounds.origin)?,
            ..target.bounds
        };
        Some((bounds, target.padding))
    }
}
