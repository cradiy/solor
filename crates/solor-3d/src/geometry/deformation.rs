use super::{Aabb, Geometry, Vertex};
use std::ops::Range;

// Leaves group adjacent vertices so a local edit can also shrink the mesh bounds.
const BLOCK: usize = 128;

pub(crate) struct Deformation {
    pub(crate) geometry: Geometry,
    referenced: Vec<bool>,
    tree: Vec<Aabb>,
}

impl Deformation {
    pub(crate) fn new(geometry: Geometry) -> Self {
        let count = geometry.vertices.len();
        let mut referenced = Vec::new();
        if let Some(indices) = geometry.indices() {
            referenced.resize(count, false);
            for &i in indices {
                referenced[i as usize] = true;
            }
            if referenced.iter().all(|&used| used) {
                referenced = Vec::new();
            }
        }
        let leaves = count.div_ceil(BLOCK).next_power_of_two();
        let mut editor = Self {
            geometry,
            referenced,
            tree: vec![Aabb::EMPTY; 2 * leaves],
        };
        editor.refit(0..count);
        editor
    }

    pub(crate) fn update(
        &mut self,
        range: Range<usize>,
        mut update: impl FnMut(usize, &mut Vertex),
    ) {
        let mut moved = false;
        for i in range.clone() {
            let vertex = &mut self.geometry.vertices[i];
            let old = vertex.position;
            update(i, vertex);
            moved |= old != vertex.position && (self.referenced.is_empty() || self.referenced[i]);
        }
        if moved {
            self.geometry.picking.take();
            self.refit(range);
        }
    }

    fn refit(&mut self, range: Range<usize>) {
        let leaves = self.tree.len() / 2;
        let first = range.start / BLOCK;
        let last = (range.end - 1) / BLOCK;
        for block in first..=last {
            let start = block * BLOCK;
            let end = (start + BLOCK).min(self.geometry.vertices.len());
            let mut bounds = Aabb::EMPTY;
            for i in start..end {
                if self.referenced.is_empty() || self.referenced[i] {
                    bounds.include(self.geometry.vertices[i].position);
                }
            }
            self.tree[leaves + block] = bounds;
        }
        let mut left = leaves + first;
        let mut right = leaves + last;
        while left > 1 {
            left /= 2;
            right /= 2;
            for i in left..=right {
                let a = self.tree[i * 2];
                let b = self.tree[i * 2 + 1];
                self.tree[i] = Aabb {
                    min: a.min.min(b.min),
                    max: a.max.max(b.max),
                };
            }
        }
        self.geometry.bounds = self.tree[1];
    }
}
