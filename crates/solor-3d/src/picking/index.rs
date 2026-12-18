use super::Query;
use crate::{Geometry, Vec3};
use glam::DVec3;
use std::ops::Range;

#[derive(Clone, Copy)]
struct Bounds {
    min: Vec3,
    max: Vec3,
}

pub(crate) struct PickIndex {
    nodes: Box<[Bounds]>,
    order: Option<Box<[u32]>>,
}

impl PickIndex {
    pub(crate) const LEAF_SIZE: usize = 16;
    const MIN_SPATIAL_GROUPS: usize = 16;

    pub(crate) fn build(geometry: &Geometry, count: usize) -> Self {
        let groups = count.div_ceil(Self::LEAF_SIZE);
        let mut nodes = Vec::with_capacity(2 * groups - 1);
        let root = Self::build_range(&mut nodes, geometry, 0..count, None);
        // Keep coherent draw ranges intact. Spatially bin scattered triangles only
        // when a typical node covers a substantial portion of the whole mesh.
        let area = |b: &Bounds| {
            let d = b.max - b.min;
            d.x * d.y + d.y * d.z + d.z * d.x
        };
        let order = if groups >= Self::MIN_SPATIAL_GROUPS
            && u32::try_from(count).is_ok()
            && nodes.iter().map(area).sum::<f32>() > area(&root) * nodes.len() as f32 * 0.25
        {
            let order = spatial_order(geometry, count, root);
            nodes.clear();
            Self::build_range(&mut nodes, geometry, 0..count, Some(&order));
            Some(order)
        } else {
            None
        };
        Self {
            nodes: nodes.into_boxed_slice(),
            order,
        }
    }

    fn build_range(
        nodes: &mut Vec<Bounds>,
        geometry: &Geometry,
        range: Range<usize>,
        order: Option<&[u32]>,
    ) -> Bounds {
        let node = nodes.len();
        let mut bounds = Bounds {
            min: Vec3::INFINITY,
            max: Vec3::NEG_INFINITY,
        };
        nodes.push(bounds);
        if range.len() <= Self::LEAF_SIZE {
            for i in range {
                let triangle = order.map_or(i, |ids| ids[i] as usize);
                for vertex in geometry.triangle(triangle) {
                    bounds.min = bounds.min.min(vertex.position);
                    bounds.max = bounds.max.max(vertex.position);
                }
            }
        } else {
            let mid = range.start + range.len().div_ceil(Self::LEAF_SIZE) / 2 * Self::LEAF_SIZE;
            let a = Self::build_range(nodes, geometry, range.start..mid, order);
            let b = Self::build_range(nodes, geometry, mid..range.end, order);
            bounds.min = a.min.min(b.min);
            bounds.max = a.max.max(b.max);
        }
        nodes[node] = bounds;
        bounds
    }

    #[inline]
    pub(super) fn visit(
        &self,
        query: &mut Query<impl FnMut(usize, Vec3, f64) -> bool>,
        geometry: &Geometry,
        range: Range<usize>,
    ) {
        let inverse = query.direction.recip();
        if query.hits(self.nodes[0], &inverse) {
            self.visit_node(0, query, geometry, range, &inverse);
        }
    }

    fn visit_node(
        &self,
        node: usize,
        query: &mut Query<impl FnMut(usize, Vec3, f64) -> bool>,
        geometry: &Geometry,
        range: Range<usize>,
        inverse: &DVec3,
    ) {
        if range.len() <= Self::LEAF_SIZE {
            query.scan(geometry, range, self.order.as_deref());
        } else {
            // Preorder layout, with two nodes per leaf minus one in each subtree.
            let left = range.len().div_ceil(Self::LEAF_SIZE) / 2;
            let mid = range.start + left * Self::LEAF_SIZE;
            for (child, span) in [
                (node + 1, range.start..mid),
                (node + 2 * left, mid..range.end),
            ] {
                if query.hits(self.nodes[child], inverse) {
                    self.visit_node(child, query, geometry, span, inverse);
                }
            }
        }
    }
}

impl<F> Query<F> {
    #[inline(always)]
    fn hits(&self, bounds: Bounds, inverse: &DVec3) -> bool {
        let mut near = self.near;
        let mut far = self.far;
        for axis in 0..3 {
            let inv = inverse[axis];
            let o = self.origin[axis];
            // Expand slabs for roundoff at grazing hits and shared edges.
            let min = f64::from(bounds.min[axis]);
            let max = f64::from(bounds.max[axis]);
            let pad = 8. * f64::EPSILON * (min.abs() + max.abs() + o.abs());
            let lo = min - o - pad;
            let hi = max - o + pad;
            if inv.is_infinite() {
                if lo > 0. || hi < 0. {
                    return false;
                }
            } else {
                let a = lo * inv;
                let b = hi * inv;
                let (enter, exit) = if inv < 0. { (b, a) } else { (a, b) };
                if enter > near {
                    near = enter;
                }
                if exit < far {
                    far = exit;
                }
                if near > far {
                    return false;
                }
            }
        }
        true
    }
}

// Interleave four bits per axis so nearby cell ranges also share parent bounds.
fn spatial_order(geometry: &Geometry, count: usize, root: Bounds) -> Box<[u32]> {
    const fn spread(v: usize) -> usize {
        (v & 1) | ((v & 2) << 2) | ((v & 4) << 4) | ((v & 8) << 6)
    }
    let scale = Vec3::splat(16.) / (root.max - root.min).max(Vec3::splat(f32::MIN_POSITIVE));
    let mut offsets = vec![0u32; 4096];
    let mut keys = Vec::with_capacity(count);
    for triangle in 0..count {
        let [a, b, c] = geometry.triangle(triangle).map(|v| v.position);
        let center = (a + b + c) * (1. / 3.);
        let cell = ((center - root.min) * scale)
            .min(Vec3::splat(15.))
            .as_uvec3();
        let key =
            spread(cell.x as usize) | spread(cell.y as usize) << 1 | spread(cell.z as usize) << 2;
        keys.push(key as u16);
        offsets[key] += 1;
    }
    let mut sum = 0;
    for offset in &mut offsets {
        let n = *offset;
        *offset = sum;
        sum += n;
    }
    let mut order = vec![0; count];
    for (triangle, key) in keys.into_iter().enumerate() {
        let offset = &mut offsets[key as usize];
        order[*offset as usize] = triangle as u32;
        *offset += 1;
    }
    order.into_boxed_slice()
}
