use super::{CullingBounds, Instance, InstanceData, Viewport, channels};
use crate::{Aabb, Frustum, Mat4};
use anyhow::{Context, Result, ensure};
use std::{
    cell::RefCell,
    ops::{Deref, Index, IndexMut, Range},
};

/// An ordered list that retains its GPU buffer between frames. Assign through
/// `list[index]` to update individual instances. Meshes and materials are borrowed.
pub struct InstanceList<'a> {
    items: Vec<Instance<'a>>,
    cache: RefCell<Cache>,
}

impl<'a> InstanceList<'a> {
    /// Takes ownership of the instances. The first draw allocates the GPU buffer.
    pub fn new(items: Vec<Instance<'a>>) -> Self {
        Self {
            items,
            cache: RefCell::default(),
        }
    }

    /// Edits the entire list, including insertion, removal and reordering.
    /// The next draw uploads the full visible list.
    pub fn edit(&mut self) -> &mut Vec<Instance<'a>> {
        let cache = self.cache.get_mut();
        cache.projection = None;
        cache.blocks.clear();
        cache.upload.invalidate();
        &mut self.items
    }
}

impl<'a> Deref for InstanceList<'a> {
    type Target = [Instance<'a>];

    fn deref(&self) -> &Self::Target {
        &self.items
    }
}

impl<'a, I: std::slice::SliceIndex<[Instance<'a>]>> Index<I> for InstanceList<'a> {
    type Output = I::Output;

    fn index(&self, i: I) -> &Self::Output {
        &self.items[i]
    }
}

impl IndexMut<usize> for InstanceList<'_> {
    fn index_mut(&mut self, i: usize) -> &mut Self::Output {
        let item = &mut self.items[i];
        let cache = self.cache.get_mut();
        if let Some(block) = cache.blocks.get_mut(i / BLOCK_SIZE) {
            *block = Block::Edited;
        }
        if cache.projection.is_some() || cache.upload.uploaded_samples.is_some() {
            cache.upload.mark(i);
        }
        item
    }
}

/// Frame input borrowed from a slice, array, vector or retained [InstanceList].
pub struct Instances<'a> {
    pub(super) items: &'a [Instance<'a>],
    pub(super) cache: Option<&'a RefCell<Cache>>,
}

impl<'a> From<&'a InstanceList<'a>> for Instances<'a> {
    fn from(list: &'a InstanceList<'a>) -> Self {
        Self {
            items: &list.items,
            cache: Some(&list.cache),
        }
    }
}

impl<'a> From<&'a [Instance<'a>]> for Instances<'a> {
    fn from(items: &'a [Instance<'a>]) -> Self {
        Self { items, cache: None }
    }
}

impl<'a, const N: usize> From<&'a [Instance<'a>; N]> for Instances<'a> {
    fn from(items: &'a [Instance<'a>; N]) -> Self {
        items.as_slice().into()
    }
}

impl<'a> From<&'a Vec<Instance<'a>>> for Instances<'a> {
    fn from(items: &'a Vec<Instance<'a>>) -> Self {
        items.as_slice().into()
    }
}

impl Instance<'_> {
    fn world_bounds(&self) -> Option<Aabb> {
        let bounds = match self.material.map(|m| m.culling) {
            None | Some(CullingBounds::Mesh) => self.mesh.bounds,
            Some(CullingBounds::Custom(bounds)) => bounds,
            Some(CullingBounds::AlwaysVisible) => return None,
        };
        (self.transform.row(3) == glam::Vec4::W).then(|| bounds.transformed(self.transform))
    }

    fn visible(&self, frustum: &Frustum) -> bool {
        self.world_bounds()
            .is_none_or(|bounds| frustum.intersects_aabb(bounds))
    }
}

// Group consecutive instances so culling never changes draw order.
const BLOCK_SIZE: usize = 32;

#[derive(Clone, Copy)]
enum Block {
    Edited,
    Unindexed,
    Unbounded,
    Bounded(Aabb),
}

impl Block {
    // Return a common visibility only if every instance can use it.
    fn visibility(&mut self, items: &[Instance<'_>], frustum: &Frustum) -> Option<bool> {
        // Wait for a pass without edits before rebuilding a moving block.
        match self {
            Self::Edited => *self = Self::Unindexed,
            Self::Unindexed => *self = Self::fit(items),
            _ => {}
        }
        let Self::Bounded(bounds) = *self else {
            return None;
        };
        if !frustum.intersects_aabb(bounds) {
            return Some(false);
        }
        frustum.contains_aabb(bounds).then_some(true)
    }

    fn fit(items: &[Instance<'_>]) -> Self {
        let mut bounds = Aabb::EMPTY;
        for item in items {
            let Some(b) = item.world_bounds() else {
                return Self::Unbounded;
            };
            if !b.min.is_finite() || !b.max.is_finite() {
                return Self::Unbounded;
            }
            bounds.include(b.min);
            bounds.include(b.max);
        }
        Self::Bounded(bounds)
    }
}

pub(super) fn cull(
    frustum: &Frustum,
    instances: &[Instance<'_>],
    visible: &mut Vec<usize>,
) -> bool {
    visible.clear();
    cull_range(frustum, instances, 0, visible, false)
}

fn cull_range(
    frustum: &Frustum,
    instances: &[Instance<'_>],
    start: usize,
    visible: &mut Vec<usize>,
    filtered: bool,
) -> bool {
    let mut candidates = instances.iter().enumerate();
    if !filtered {
        let Some((first, _)) = candidates.find(|(_, instance)| !instance.visible(frustum)) else {
            return false;
        };
        visible.extend(0..start + first);
    }
    for (i, instance) in candidates {
        if instance.visible(frustum) {
            visible.push(start + i);
        }
    }
    true
}

#[derive(Default)]
pub(super) struct Cache {
    projection: Option<Mat4>,
    filtered: bool,
    blocks: Vec<Block>,
    visible: Vec<usize>,
    upload: Upload,
}

impl Cache {
    // None selects the entire list. An empty slice means every instance was culled.
    pub(super) fn select(
        &mut self,
        view: &Viewport,
        projection: Option<Mat4>,
        instances: &[Instance<'_>],
    ) -> (Option<&[usize]>, &mut Upload) {
        if let Some(matrix) = projection {
            if self.projection != projection || !self.visibility_unchanged(matrix, instances) {
                let mut scratch = view.visible.borrow_mut();
                let filtered = self.cull(&Frustum::from_matrix(matrix), instances, &mut scratch);
                if filtered != self.filtered || *scratch != self.visible {
                    self.upload.invalidate();
                    self.visible.clone_from(&scratch);
                    self.filtered = filtered;
                }
            }
        } else if self.filtered {
            self.upload.invalidate();
            self.visible.clear();
            self.filtered = false;
        }
        self.projection = projection;
        (self.filtered.then_some(&self.visible), &mut self.upload)
    }

    fn cull(
        &mut self,
        frustum: &Frustum,
        items: &[Instance<'_>],
        visible: &mut Vec<usize>,
    ) -> bool {
        // Defer indexing until a list needs a second visibility pass.
        if self.projection.is_none() || items.len() <= BLOCK_SIZE {
            return cull(frustum, items, visible);
        }
        let chunks = items.chunks(BLOCK_SIZE);
        self.blocks.resize(chunks.len(), Block::Unindexed);
        visible.clear();
        let mut filtered = false;
        let mut pending = 0;
        for (i, (block, chunk)) in self.blocks.iter_mut().zip(chunks).enumerate() {
            let Some(inside) = block.visibility(chunk, frustum) else {
                // Scan adjacent partial blocks together.
                continue;
            };
            let start = i * BLOCK_SIZE;
            if pending < start {
                filtered = cull_range(frustum, &items[pending..start], pending, visible, filtered);
            }
            pending = start + chunk.len();
            if inside && filtered {
                visible.extend(start..pending);
            } else if !inside && !filtered {
                visible.extend(0..start);
                filtered = true;
            }
        }
        cull_range(frustum, &items[pending..], pending, visible, filtered)
    }

    fn visibility_unchanged(&self, matrix: Mat4, instances: &[Instance<'_>]) -> bool {
        if self.upload.changes.is_empty() {
            return true;
        }
        let frustum = Frustum::from_matrix(matrix);
        for range in &self.upload.changes {
            let mut slot = self.visible.partition_point(|&i| i < range.start);
            for i in range.clone() {
                let was_visible = !self.filtered || self.visible.get(slot) == Some(&i);
                if was_visible != instances[i].visible(&frustum) {
                    return false;
                }
                slot += usize::from(was_visible);
            }
        }
        true
    }
}

#[derive(Default)]
pub(super) struct Upload {
    buffer: Option<wgpu::Buffer>,
    device: Option<wgpu::Device>,
    uploaded_samples: Option<u32>,
    changes: Vec<Range<usize>>,
}

impl Upload {
    fn invalidate(&mut self) {
        self.uploaded_samples = None;
        self.changes.clear();
    }

    fn mark(&mut self, i: usize) {
        // Bound staging allocations even when the whole list changes in random order.
        const MAX_WRITES: usize = 16;
        let pos = self.changes.partition_point(|range| range.end < i);
        if let Some(range) = self.changes.get_mut(pos)
            && range.start <= i + 1
        {
            range.start = range.start.min(i);
            range.end = range.end.max(i + 1);
            if let Some(next) = self.changes.get(pos + 1)
                && next.start == i + 1
            {
                self.changes[pos].end = self.changes.remove(pos + 1).end;
            }
        } else if self.changes.len() < MAX_WRITES {
            self.changes.insert(pos, i..i + 1);
        } else {
            let start = self.changes[0].start.min(i);
            let end = self.changes[MAX_WRITES - 1].end.max(i + 1);
            self.changes.truncate(1);
            self.changes[0] = start..end;
        }
    }

    pub(super) fn stage<'a>(
        &mut self,
        view: &Viewport,
        samples: u32,
        visible: &[usize],
        instances: impl ExactSizeIterator<Item = &'a Instance<'a>> + Clone,
    ) -> Result<Option<&wgpu::Buffer>> {
        if instances.len() == 0 {
            self.changes.clear();
            return Ok(None);
        }
        if self.device.as_ref() != Some(&view.device) {
            self.buffer = None;
            self.device = Some(view.device.clone());
            self.invalidate();
        }
        if self.uploaded_samples != Some(samples) {
            self.invalidate();
            view.stage_instances(instances, &mut self.buffer, samples)?;
            self.uploaded_samples = Some(samples);
        } else if let Some(buffer) = &self.buffer {
            // Changes use source indices. The vertex buffer uses compacted draw order.
            let slot = |i| {
                if visible.is_empty() {
                    i
                } else {
                    visible.partition_point(|&key| key < i)
                }
            };
            for range in &self.changes {
                let start = slot(range.start);
                let count = slot(range.end) - start;
                view.write_instances(
                    buffer,
                    start,
                    instances.clone().skip(start).take(count),
                    samples,
                )?;
            }
            self.changes.clear();
        }
        Ok(self.buffer.as_ref())
    }
}

impl Viewport {
    pub(super) fn stage_instances<'a, 'b>(
        &self,
        instances: impl ExactSizeIterator<Item = &'b Instance<'b>>,
        slot: &'a mut Option<wgpu::Buffer>,
        samples: u32,
    ) -> Result<Option<&'a wgpu::Buffer>> {
        let count = u32::try_from(instances.len())?;
        let stride = size_of::<InstanceData>();
        let Some(bytes) = wgpu::BufferSize::new(u64::from(count) * stride as u64) else {
            return Ok(None);
        };
        let limit = self.device.limits().max_buffer_size;
        ensure!(bytes.get() <= limit, "instance buffer exceeds device limit");
        slot.take_if(|b| b.size() < bytes.get());
        let buffer = slot.get_or_insert_with(|| {
            self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("3D instances"),
                size: bytes.get().next_power_of_two().min(limit),
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        });
        self.write_instances(buffer, 0, instances, samples)?;
        Ok(Some(buffer))
    }

    fn write_instances<'a>(
        &self,
        buffer: &wgpu::Buffer,
        start: usize,
        instances: impl ExactSizeIterator<Item = &'a Instance<'a>>,
        samples: u32,
    ) -> Result<()> {
        let stride = size_of::<InstanceData>();
        let Some(bytes) = wgpu::BufferSize::new((instances.len() * stride) as u64) else {
            return Ok(());
        };
        let mut upload = self
            .queue
            .write_buffer_with(buffer, (start * stride) as u64, bytes)
            .context("could not stage 3D instances")?;
        for (i, instance) in instances.enumerate() {
            ensure!(
                instance.mesh.device == self.device,
                "mesh belongs to a different device"
            );
            if let Some(m) = instance.material {
                ensure!(
                    m.device == self.device && m.samples == samples,
                    "incompatible material device or sample count"
                );
            }
            let data = InstanceData {
                model: instance.transform.to_cols_array_2d(),
                tint: channels(instance.tint),
                unlit: u32::from(instance.unlit),
            };
            upload
                .slice(i * stride..(i + 1) * stride)
                .copy_from_slice(bytemuck::bytes_of(&data));
        }
        Ok(())
    }
}
