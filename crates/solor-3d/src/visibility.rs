use crate::{Camera, Mat4, Vec3};
use anyhow::Result;
use glam::Vec4;

/// Axis-aligned bounds with inclusive minimum and maximum coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aabb {
    /// Minimum coordinate on each axis.
    pub min: Vec3,
    /// Maximum coordinate on each axis.
    pub max: Vec3,
}

impl Aabb {
    #[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
    pub(crate) fn is_valid(self) -> bool {
        self.min.is_finite() && self.max.is_finite() && self.min.cmple(self.max).all()
    }

    pub(crate) const EMPTY: Self = Self {
        min: Vec3::INFINITY,
        max: Vec3::NEG_INFINITY,
    };

    pub(crate) fn include(&mut self, point: Vec3) {
        self.min = self.min.min(point);
        self.max = self.max.max(point);
    }

    /// Smallest axis-aligned box enclosing this box under an affine transform.
    #[inline(always)]
    pub fn transformed(self, model: Mat4) -> Self {
        if model.x_axis == Vec4::X && model.y_axis == Vec4::Y && model.z_axis == Vec4::Z {
            let offset = model.w_axis.truncate();
            return Self {
                min: self.min + offset,
                max: self.max + offset,
            };
        }
        let x = model.x_axis * self.min.x;
        let y = model.y_axis * self.min.y;
        let z = model.z_axis * self.min.z;
        let u = model.x_axis * self.max.x;
        let v = model.y_axis * self.max.y;
        let w = model.z_axis * self.max.z;
        Self {
            min: (x.min(u) + y.min(v) + z.min(w) + model.w_axis).truncate(),
            max: (x.max(u) + y.max(v) + z.max(w) + model.w_axis).truncate(),
        }
    }

    /// Sphere enclosing all eight corners of this box.
    pub fn bounding_sphere(self) -> BoundingSphere {
        let min = self.min.as_dvec3();
        let max = self.max.as_dvec3();
        let center = ((min + max) * 0.5).as_vec3();
        let extent = (max - center.as_dvec3()).max(center.as_dvec3() - min);
        let radius = extent.length();
        let rounded = radius as f32;
        BoundingSphere {
            center,
            radius: if f64::from(rounded) < radius {
                rounded.next_up()
            } else {
                rounded
            },
        }
    }
}

/// A bounding volume whose size is independent of orientation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoundingSphere {
    /// Center of the sphere.
    pub center: Vec3,
    /// Nonnegative radius in world or model units.
    pub radius: f32,
}

/// Six camera clipping planes. Tests are conservative and include touching bounds.
#[derive(Clone, Copy, Debug)]
pub struct Frustum {
    planes: [Mat4; 2],
    lengths: [Vec4; 2],
    roundoff: Vec4,
}

impl Camera {
    /// Builds a world-space frustum for a viewport width-to-height ratio.
    pub fn frustum(&self, aspect: f32) -> Result<Frustum> {
        Ok(Frustum::from_matrix(self.view_projection(aspect)?))
    }
}

impl Frustum {
    pub(crate) fn from_matrix(matrix: Mat4) -> Self {
        let [x, y, z, w] = [0, 1, 2, 3].map(|i| matrix.row(i));
        // Clip depth is 0..w. Keep the planes unnormalized so a far plane
        // rounded to infinity still accepts every finite point.
        // Group the side planes and depth planes for parallel evaluation.
        let planes = [
            Mat4::from_cols(w + x, w - x, w + y, w - y).transpose(),
            Mat4::from_cols(z, w - z, Vec4::ZERO, Vec4::ZERO).transpose(),
        ];
        Self {
            planes,
            lengths: planes
                .map(|p| (p.x_axis * p.x_axis + p.y_axis * p.y_axis + p.z_axis * p.z_axis).sqrt()),
            roundoff: (w.abs() + x.abs().max(y.abs()).max(z.abs())) * (8. * f32::EPSILON),
        }
    }

    /// Whether a world-space box may intersect the camera's visible volume.
    #[inline]
    pub fn intersects_aabb(&self, bounds: Aabb) -> bool {
        let lo = bounds.min.extend(1.);
        let hi = bounds.max.extend(1.);
        let tolerance = self.roundoff.dot(lo.abs().max(hi.abs()));
        !self.planes.iter().any(|p| {
            let x = (p.x_axis * lo.x).max(p.x_axis * hi.x);
            let y = (p.y_axis * lo.y).max(p.y_axis * hi.y);
            let z = (p.z_axis * lo.z).max(p.z_axis * hi.z);
            (x + y + z + p.w_axis).cmplt(Vec4::splat(-tolerance)).any()
        })
    }

    #[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
    pub(crate) fn contains_aabb(&self, bounds: Aabb) -> bool {
        let lo = bounds.min;
        let hi = bounds.max;
        self.planes.iter().all(|p| {
            let x = (p.x_axis * lo.x).min(p.x_axis * hi.x);
            let y = (p.y_axis * lo.y).min(p.y_axis * hi.y);
            let z = (p.z_axis * lo.z).min(p.z_axis * hi.z);
            (x + y + z + p.w_axis).cmpge(Vec4::ZERO).all()
        })
    }

    /// Whether a world-space sphere may intersect the camera's visible volume.
    pub fn intersects_sphere(&self, sphere: BoundingSphere) -> bool {
        let center = sphere.center.extend(1.);
        let tolerance = self
            .roundoff
            .dot(center.abs() + Vec3::splat(sphere.radius).extend(0.));
        !self.planes.iter().zip(self.lengths).any(|(p, length)| {
            (*p * center + sphere.radius * length)
                .cmplt(Vec4::splat(-tolerance))
                .any()
        })
    }
}
