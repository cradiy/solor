use super::{Instance, InstanceData, Viewport, channels};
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
        self.cache.get_mut().invalidate();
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
        self.cache.get_mut().mark(i);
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

#[derive(Default)]
pub(super) struct Cache {
    buffer: Option<wgpu::Buffer>,
    device: Option<wgpu::Device>,
    uploaded_samples: Option<u32>,
    visible: Vec<usize>,
    changes: Vec<Range<usize>>,
}

impl Cache {
    fn invalidate(&mut self) {
        self.uploaded_samples = None;
        self.changes.clear();
    }

    fn mark(&mut self, i: usize) {
        if self.uploaded_samples.is_none() {
            return;
        }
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
            return Ok(None);
        }
        if self.device.as_ref() != Some(&view.device) {
            self.buffer = None;
            self.device = Some(view.device.clone());
            self.invalidate();
        }
        if self.uploaded_samples != Some(samples) || visible != self.visible {
            self.invalidate();
            view.stage_instances(instances, &mut self.buffer, samples)?;
            self.visible.clear();
            self.visible.extend_from_slice(visible);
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
