use crate::{Aabb, Vec2, Vec3, picking::PickIndex};
use anyhow::{Result, ensure};
use std::sync::OnceLock;

#[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
mod deformation;
#[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
pub(crate) use deformation::Deformation;

/// A mesh vertex. A zero normal selects flat shading in the built-in material.
#[derive(Clone, Copy, Debug)]
#[cfg_attr(
    all(feature = "gpu", not(target_arch = "wasm32")),
    derive(bytemuck::Pod, bytemuck::Zeroable)
)]
#[repr(C)]
pub struct Vertex {
    /// Position in model space.
    pub position: Vec3,
    /// Model-space shading normal.
    pub normal: Vec3,
    /// Texture coordinates or application-defined vertex data.
    pub uv: Vec2,
    pub(crate) color: [u8; 4],
}

impl Vertex {
    /// White vertex at the specified position.
    pub fn new(position: impl Into<Vec3>) -> Self {
        Self {
            position: position.into(),
            normal: Vec3::ZERO,
            uv: Vec2::ZERO,
            color: [255; 4],
        }
    }

    /// Sets the texture coordinates.
    pub fn uv(mut self, uv: impl Into<Vec2>) -> Self {
        self.uv = uv.into();
        self
    }

    /// Sets a model-space normal for smooth shading.
    pub fn normal(mut self, normal: impl Into<Vec3>) -> Self {
        self.normal = normal.into();
        self
    }
}

/// CPU triangle data. Retain it for picking or drop it after upload.
pub struct Geometry {
    vertices: Vec<Vertex>,
    indices: Vec<u32>,
    bounds: Aabb,
    picking: OnceLock<PickIndex>,
}

pub(crate) fn mesh_bounds(vertices: &[Vertex], indices: Option<&[u32]>) -> Result<Aabb> {
    let count = indices.map_or(vertices.len(), <[u32]>::len);
    ensure!(
        count > 0 && count.is_multiple_of(3),
        "expected complete triangles"
    );
    let mut bounds = Aabb::EMPTY;
    if let Some(indices) = indices {
        for &i in indices {
            let Some(vertex) = vertices.get(i as usize) else {
                anyhow::bail!("mesh index outside vertex buffer");
            };
            bounds.include(vertex.position);
        }
    } else {
        for vertex in vertices {
            bounds.include(vertex.position);
        }
    }
    Ok(bounds)
}

impl Geometry {
    /// Builds a triangle list in groups of three vertices.
    pub fn triangles(vertices: Vec<Vertex>) -> Result<Self> {
        Ok(Self {
            bounds: mesh_bounds(&vertices, None)?,
            vertices,
            indices: Vec::new(),
            picking: OnceLock::new(),
        })
    }

    /// Builds a triangle list from groups of three zero-based vertex indices.
    pub fn indexed(vertices: Vec<Vertex>, indices: Vec<u32>) -> Result<Self> {
        Ok(Self {
            bounds: mesh_bounds(&vertices, Some(&indices))?,
            vertices,
            indices,
            picking: OnceLock::new(),
        })
    }

    /// An XY rectangle centered at the origin facing +Z. UV zero is at top left.
    pub fn plane(size: impl Into<Vec2>) -> Result<Self> {
        let size = size.into();
        ensure!(
            size.is_finite() && size.min_element() > 0.,
            "invalid plane size"
        );
        let mut shape = Self::quads(1);
        shape.face(Vec3::ZERO, Vec3::X * size.x, Vec3::Y * size.y, Vec3::Z);
        Ok(shape)
    }

    /// A centered box with outward normals and a full UV rectangle per face.
    pub fn cuboid(size: impl Into<Vec3>) -> Result<Self> {
        let size = size.into();
        ensure!(
            size.is_finite() && size.min_element() > 0.,
            "invalid cuboid size"
        );
        let mut shape = Self::quads(6);
        for (normal, right, up) in [
            (Vec3::Z, Vec3::X, Vec3::Y),
            (Vec3::X, -Vec3::Z, Vec3::Y),
            (Vec3::Y, Vec3::X, -Vec3::Z),
        ] {
            for sign in [-1., 1.] {
                let n = normal * sign;
                shape.face(n * size * 0.5, right * size * sign, up * size, n);
            }
        }
        Ok(shape)
    }

    /// Model-space bounds of the vertices referenced by the triangles.
    pub fn bounds(&self) -> Aabb {
        self.bounds
    }

    /// Model-space vertices in upload order.
    pub fn vertices(&self) -> &[Vertex] {
        &self.vertices
    }

    /// Triangle indices, or direct vertex order when absent.
    pub fn indices(&self) -> Option<&[u32]> {
        (!self.indices.is_empty()).then_some(&self.indices)
    }

    /// Builds the shared spatial index ahead of the first ray cast, for example
    /// on a loading thread. Small meshes are tested directly.
    pub fn prepare_picking(&self) {
        self.pick_index();
    }

    pub(crate) fn pick_index(&self) -> Option<&PickIndex> {
        let count = self.triangle_count();
        (count > PickIndex::LEAF_SIZE)
            .then(|| self.picking.get_or_init(|| PickIndex::build(self, count)))
    }

    pub(crate) fn triangle_count(&self) -> usize {
        self.indices().map_or(self.vertices.len(), <[u32]>::len) / 3
    }

    #[inline]
    pub(crate) fn triangle(&self, number: usize) -> [&Vertex; 3] {
        if let Some(indices) = self.indices() {
            let [a, b, c] = indices.as_chunks::<3>().0[number];
            let vertex = |i: u32| &self.vertices[i as usize];
            [vertex(a), vertex(b), vertex(c)]
        } else {
            let [a, b, c] = &self.vertices.as_chunks::<3>().0[number];
            [a, b, c]
        }
    }

    fn quads(count: usize) -> Self {
        Self {
            bounds: Aabb::EMPTY,
            vertices: Vec::with_capacity(count * 4),
            indices: Vec::with_capacity(count * 6),
            picking: OnceLock::new(),
        }
    }

    fn face(&mut self, center: Vec3, right: Vec3, up: Vec3, normal: Vec3) {
        let i = self.vertices.len() as u32;
        for [u, v] in [[0., 0.], [0., 1.], [1., 1.], [1., 0.]] {
            let p = center + right * (u - 0.5) + up * (0.5 - v);
            self.bounds.include(p);
            self.vertices.push(Vertex::new(p).normal(normal).uv([u, v]));
        }
        self.indices.extend([i, i + 1, i + 2, i, i + 2, i + 3]);
    }
}
