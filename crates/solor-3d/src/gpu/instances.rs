use super::{
    CullingBounds, GpuInstances, Instance, InstanceData, Material, Mesh, MeshBounds, Viewport,
    channels, checked_range,
};
use crate::{Aabb, Frustum, Mat4};
use anyhow::{Context, Result, ensure};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    ops::{Deref, Index, IndexMut, Range, RangeBounds},
};

/// An ordered list retaining its GPU buffer, meshes and materials across frames.
/// Edit individual instances in place, e.g. `list[index].transform = model`.
pub struct InstanceList {
    items: Vec<Instance>,
    cache: RefCell<Cache>,
}

impl InstanceList {
    /// Takes ownership of the instances. The first draw allocates the GPU buffer.
    pub fn new(items: Vec<Instance>) -> Self {
        Self {
            items,
            cache: RefCell::default(),
        }
    }

    /// Edits one instance's shader parameters without invalidating its transform
    /// or visibility, e.g. `list.params_mut(index)[0] = phase`.
    pub fn params_mut(&mut self, index: usize) -> &mut [f32; 4] {
        let item = &mut self.items[index];
        let upload = &mut self.cache.get_mut().upload;
        if upload.uploaded_target.is_some() && item.uses_params() {
            mark(&mut upload.params, index..index + 1);
        }
        &mut item.params
    }

    /// Updates a range of shader parameters together. The callback receives
    /// the original list index, including for instances outside the camera.
    /// An invalid range returns an error before any parameter is changed.
    pub fn update_params(
        &mut self,
        range: impl RangeBounds<usize>,
        mut update: impl FnMut(usize, &mut [f32; 4]),
    ) -> Result<()> {
        let Range { start, end } = checked_range(range, self.items.len())?;
        let items = &mut self.items[start..end];
        let upload = &mut self.cache.get_mut().upload;
        if upload.uploaded_target.is_some() {
            let mut used = (start..end)
                .zip(items.iter())
                .filter_map(|(i, item)| item.uses_params().then_some(i));
            if let Some(first) = used.next() {
                let last = used.next_back().unwrap_or(first);
                mark(&mut upload.params, first..last + 1);
            }
        }
        for (i, item) in items.iter_mut().enumerate() {
            update(start + i, &mut item.params);
        }
        Ok(())
    }

    /// Edits the entire list, including insertion, removal and reordering.
    /// The next draw uploads the full visible list.
    pub fn edit(&mut self) -> &mut Vec<Instance> {
        let cache = self.cache.get_mut();
        cache.projection = None;
        cache.blocks.clear();
        cache.dynamic.clear();
        cache.upload.invalidate();
        &mut self.items
    }
}

impl Deref for InstanceList {
    type Target = [Instance];

    fn deref(&self) -> &Self::Target {
        &self.items
    }
}

impl<I: std::slice::SliceIndex<[Instance]>> Index<I> for InstanceList {
    type Output = I::Output;

    fn index(&self, i: I) -> &Self::Output {
        &self.items[i]
    }
}

impl IndexMut<usize> for InstanceList {
    fn index_mut(&mut self, i: usize) -> &mut Self::Output {
        let item = &mut self.items[i];
        let cache = self.cache.get_mut();
        if let Some(block) = cache.blocks.get_mut(i / BLOCK_SIZE) {
            *block = Block::Edited;
        }
        if cache.projection.is_some() || cache.upload.uploaded_target.is_some() {
            mark(&mut cache.upload.changes, i..i + 1);
        }
        item
    }
}

/// Frame input borrowed from CPU instances, a retained [InstanceList] or GPU batches.
pub struct Instances<'a>(pub(super) Source<'a>);

pub(super) enum Source<'a> {
    Cpu {
        items: &'a [Instance],
        cache: Option<&'a RefCell<Cache>>,
    },
    Gpu(&'a [GpuInstances<'a>]),
}

impl<'a> Instances<'a> {
    /// Draws GPU batches in order with one shared camera. A single batch
    /// can also be passed directly by reference.
    pub fn gpu(batches: &'a [GpuInstances<'a>]) -> Self {
        Self(Source::Gpu(batches))
    }
}

impl<'a> From<&'a GpuInstances<'a>> for Instances<'a> {
    fn from(batch: &'a GpuInstances<'a>) -> Self {
        Self::gpu(std::slice::from_ref(batch))
    }
}

impl<'a> From<&'a InstanceList> for Instances<'a> {
    fn from(list: &'a InstanceList) -> Self {
        Self(Source::Cpu {
            items: &list.items,
            cache: Some(&list.cache),
        })
    }
}

impl<'a> From<&'a [Instance]> for Instances<'a> {
    fn from(items: &'a [Instance]) -> Self {
        Self(Source::Cpu { items, cache: None })
    }
}

impl<'a, const N: usize> From<&'a [Instance; N]> for Instances<'a> {
    fn from(items: &'a [Instance; N]) -> Self {
        items.as_slice().into()
    }
}

impl<'a> From<&'a Vec<Instance>> for Instances<'a> {
    fn from(items: &'a Vec<Instance>) -> Self {
        items.as_slice().into()
    }
}

impl Instance {
    fn uses_params(&self) -> bool {
        self.material.as_ref().is_some_and(|m| m.0.pipeline.params)
    }

    fn world_bounds(&self) -> Option<Aabb> {
        let bounds = match self.material.as_ref().map(|m| m.0.culling) {
            None | Some(CullingBounds::Mesh) => self.mesh.bounds(),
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
    fn visibility(&mut self, items: &[Instance], frustum: &Frustum) -> Option<bool> {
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

    fn fit(items: &[Instance]) -> Self {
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

fn cull(frustum: &Frustum, instances: &[Instance], visible: &mut Vec<usize>) -> bool {
    visible.clear();
    cull_range(frustum, instances, 0, visible, false)
}

fn cull_range(
    frustum: &Frustum,
    instances: &[Instance],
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
    dynamic: BTreeMap<usize, Aabb>,
    visible: Vec<usize>,
    upload: Upload,
}

impl Cache {
    // None selects the entire list. An empty slice means every instance was culled.
    pub(super) fn select<'a>(
        retained: Option<&'a mut Self>,
        projection: Option<Mat4>,
        instances: &[Instance],
        scratch: &'a mut Vec<usize>,
    ) -> (Option<&'a [usize]>, Option<&'a mut Upload>) {
        let Some(cache) = retained else {
            let filtered = projection
                .is_some_and(|matrix| cull(&Frustum::from_matrix(matrix), instances, scratch));
            return (filtered.then_some(scratch), None);
        };
        if let Some(matrix) = projection {
            let deformed = cache.refresh_meshes(instances);
            if cache.projection != projection
                || deformed
                || !cache.visibility_unchanged(matrix, instances)
            {
                let filtered = cache.cull(&Frustum::from_matrix(matrix), instances, scratch);
                if filtered != cache.filtered || *scratch != cache.visible {
                    cache.upload.invalidate();
                    cache.visible.clone_from(scratch);
                    cache.filtered = filtered;
                }
            }
        } else {
            cache.dynamic.clear();
            if cache.filtered {
                cache.upload.invalidate();
                cache.visible.clear();
                cache.filtered = false;
            }
        }
        cache.projection = projection;
        (
            cache.filtered.then_some(&cache.visible),
            Some(&mut cache.upload),
        )
    }

    // A shared vertex edit can change visibility without touching the instance list.
    fn refresh_meshes(&mut self, instances: &[Instance]) -> bool {
        let mut track = |i: usize| {
            let item = &instances[i];
            if matches!(item.mesh.0.bounds, MeshBounds::Dynamic(_))
                && matches!(
                    item.material.as_ref().map(|m| m.0.culling),
                    None | Some(CullingBounds::Mesh)
                )
            {
                self.dynamic.entry(i).or_insert_with(|| item.mesh.bounds());
            } else if !self.dynamic.is_empty() {
                self.dynamic.remove(&i);
            }
        };
        if self.projection.is_none() {
            self.blocks.clear();
            (0..instances.len()).for_each(track);
            return false;
        }
        for range in &self.upload.changes {
            range.clone().for_each(&mut track);
        }
        let mut changed = false;
        for (&i, previous) in &mut self.dynamic {
            let current = instances[i].mesh.bounds();
            if current != *previous {
                *previous = current;
                if let Some(block) = self.blocks.get_mut(i / BLOCK_SIZE) {
                    *block = Block::Edited;
                }
                changed = true;
            }
        }
        changed
    }

    fn cull(&mut self, frustum: &Frustum, items: &[Instance], visible: &mut Vec<usize>) -> bool {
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

    fn visibility_unchanged(&self, matrix: Mat4, instances: &[Instance]) -> bool {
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

pub(super) struct Buffers {
    pub(super) data: wgpu::Buffer,
    pub(super) params: Option<wgpu::Buffer>,
}

#[derive(Default)]
pub(super) struct Upload {
    // A caller-owned encoder may retain this version until a later submission.
    frozen: bool,
    buffer: Option<Buffers>,
    device: Option<wgpu::Device>,
    uploaded_target: Option<std::sync::Arc<super::Target>>,
    changes: Vec<Range<usize>>,
    params: Vec<Range<usize>>,
}

fn mark(changes: &mut Vec<Range<usize>>, range: Range<usize>) {
    // Bound staging allocations even when the whole list changes in random order.
    const MAX_WRITES: usize = 16;
    let pos = changes.partition_point(|r| r.end < range.start);
    if let Some(current) = changes.get_mut(pos)
        && current.start <= range.end
    {
        current.start = current.start.min(range.start);
        current.end = current.end.max(range.end);
        if changes
            .get(pos + 1)
            .is_some_and(|next| next.start <= range.end)
        {
            let end = changes.partition_point(|r| r.start <= range.end);
            changes[pos].end = range.end.max(changes[end - 1].end);
            changes.drain(pos + 1..end);
        }
    } else if changes.len() < MAX_WRITES {
        changes.insert(pos, range);
    } else {
        let start = changes[0].start.min(range.start);
        let end = changes[MAX_WRITES - 1].end.max(range.end);
        changes.truncate(1);
        changes[0] = start..end;
    }
}

impl Upload {
    fn invalidate(&mut self) {
        self.uploaded_target = None;
        self.changes.clear();
        self.params.clear();
    }

    pub(super) fn stage<'a>(
        &mut self,
        view: &Viewport,
        visible: &[usize],
        instances: impl ExactSizeIterator<Item = &'a Instance> + Clone,
        snapshot: bool,
    ) -> Result<Option<&Buffers>> {
        if instances.len() == 0 {
            self.changes.clear();
            self.params.clear();
            return Ok(None);
        }
        if self.device.as_ref() != Some(&view.device) {
            self.buffer = None;
            self.device = Some(view.device.clone());
            self.invalidate();
        }
        if self.frozen
            && (self.uploaded_target.as_ref() != Some(&view.target)
                || !self.changes.is_empty()
                || !self.params.is_empty())
        {
            self.buffer = None;
            self.frozen = false;
            self.invalidate();
        }
        if self.uploaded_target.as_ref() != Some(&view.target) {
            self.invalidate();
            view.stage_instances(instances, &mut self.buffer)?;
            self.uploaded_target = Some(view.target.clone());
        } else if let Some(buffer) = &mut self.buffer {
            // Changes use source indices. The vertex buffer uses compacted draw order.
            let slot = |i| {
                if visible.is_empty() {
                    i
                } else {
                    visible.partition_point(|&key| key < i)
                }
            };
            let selection = |range: &Range<usize>| {
                let start = slot(range.start);
                let count = slot(range.end) - start;
                (start, instances.clone().skip(start).take(count))
            };
            for range in &self.changes {
                let (start, items) = selection(range);
                view.write_instances(buffer, start, items)?;
            }
            if let Some(target) = &buffer.params {
                for range in &self.params {
                    if self
                        .changes
                        .iter()
                        .any(|full| full.start <= range.start && full.end >= range.end)
                    {
                        continue;
                    }
                    let (start, items) = selection(range);
                    view.write_params(target, start, items)?;
                }
            }
            self.changes.clear();
            self.params.clear();
        }
        self.frozen |= snapshot;
        Ok(self.buffer.as_ref())
    }
}

impl Viewport {
    pub(super) fn stage_instances<'a, 'b>(
        &self,
        instances: impl ExactSizeIterator<Item = &'b Instance> + Clone,
        slot: &'a mut Option<Buffers>,
    ) -> Result<Option<&'a Buffers>> {
        let count = u32::try_from(instances.len())?;
        let stride = size_of::<InstanceData>();
        let Some(bytes) = wgpu::BufferSize::new(u64::from(count) * stride as u64) else {
            return Ok(None);
        };
        let limit = self.device.limits().max_buffer_size;
        ensure!(bytes.get() <= limit, "instance buffer exceeds device limit");
        slot.take_if(|b| b.data.size() < bytes.get());
        let buffer = slot.get_or_insert_with(|| Buffers {
            data: self.instance_buffer("3D instances", bytes.get().next_power_of_two().min(limit)),
            params: None,
        });
        self.write_instances(buffer, 0, instances)?;
        Ok(Some(buffer))
    }

    fn instance_buffer(&self, label: &str, size: u64) -> wgpu::Buffer {
        self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    pub(super) fn validate_batch(&self, mesh: &Mesh, material: Option<&Material>) -> Result<()> {
        ensure!(
            mesh.0.device == self.device,
            "mesh belongs to a different device"
        );
        if let Some(m) = material {
            ensure!(
                m.0.device == self.device && m.0.target == self.target,
                "incompatible material device or target format"
            );
        }
        Ok(())
    }

    fn write_instances<'a>(
        &self,
        buffer: &mut Buffers,
        start: usize,
        instances: impl ExactSizeIterator<Item = &'a Instance> + Clone,
    ) -> Result<()> {
        let stride = size_of::<InstanceData>();
        let Some(bytes) = wgpu::BufferSize::new((instances.len() * stride) as u64) else {
            return Ok(());
        };
        let mut upload = self
            .queue
            .write_buffer_with(&buffer.data, (start * stride) as u64, bytes)
            .context("could not stage 3D instances")?;
        let mut params: Option<Range<usize>> = None;
        for (i, instance) in instances.clone().enumerate() {
            self.validate_batch(&instance.mesh, instance.material.as_ref())?;
            if instance.uses_params() {
                params.get_or_insert(i..i).end = i + 1;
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
        if let Some(range) = params {
            // Keep both streams in the same compacted slots, including partial updates.
            let capacity = buffer.data.size() / stride as u64;
            let stride = size_of::<[f32; 4]>();
            let target = buffer.params.get_or_insert_with(|| {
                self.instance_buffer("3D instance parameters", capacity * stride as u64)
            });
            self.write_params(
                target,
                start + range.start,
                instances.skip(range.start).take(range.len()),
            )?;
        }
        Ok(())
    }

    fn write_params<'a>(
        &self,
        target: &wgpu::Buffer,
        start: usize,
        instances: impl ExactSizeIterator<Item = &'a Instance>,
    ) -> Result<()> {
        let stride = size_of::<[f32; 4]>();
        let Some(bytes) = wgpu::BufferSize::new((instances.len() * stride) as u64) else {
            return Ok(());
        };
        let mut upload = self
            .queue
            .write_buffer_with(target, (start * stride) as u64, bytes)
            .context("could not stage 3D instance parameters")?;
        for (i, instance) in instances.enumerate() {
            upload
                .slice(i * stride..(i + 1) * stride)
                .copy_from_slice(bytemuck::bytes_of(&instance.params));
        }
        Ok(())
    }
}
