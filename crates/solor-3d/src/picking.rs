use crate::{Geometry, Mat4, Vec2, Vec3};
use anyhow::{Context, Result, ensure};
use glam::DVec3;
use std::ops::Range;

mod index;
pub(crate) use index::PickIndex;

/// A world-space half-line, optionally clipped by a camera.
#[derive(Clone, Copy, Debug)]
pub struct Ray {
    origin: Vec3,
    direction: Vec3,
    near: f32,
    far: f32,
}

/// Nearest triangle intersection. Both sides of a triangle participate.
#[derive(Clone, Copy, Debug)]
pub struct Hit {
    /// Zero-based triangle number in draw order.
    pub triangle: usize,
    /// Weights of the three vertices in draw order.
    pub barycentric: Vec3,
    /// World-space intersection point.
    pub position: Vec3,
    /// Distance from the ray origin in world units.
    pub distance: f32,
    /// World-space geometric normal facing the ray origin.
    pub normal: Vec3,
    /// Interpolated texture coordinates.
    pub uv: Vec2,
}

impl Ray {
    /// Creates an unbounded ray, normalizing its direction.
    pub fn new(origin: impl Into<Vec3>, direction: impl Into<Vec3>) -> Result<Self> {
        let origin = origin.into();
        ensure!(origin.is_finite(), "invalid ray origin");
        let direction = direction
            .into()
            .try_normalize()
            .context("invalid ray direction")?;
        Ok(Self {
            origin,
            direction,
            near: 0.,
            far: f32::INFINITY,
        })
    }

    pub(crate) fn segment(origin: Vec3, delta: Vec3) -> Result<Self> {
        Ok(Self {
            far: delta.length(),
            ..Self::new(origin, delta)?
        })
    }

    pub(crate) fn clipped(mut self, forward: Vec3, near: f32, far: f32) -> Result<Self> {
        let depth = forward.dot(self.direction);
        ensure!(depth > 0., "invalid view direction");
        self.near = near / depth;
        self.far = far / depth;
        Ok(self)
    }

    /// World-space starting point from which hit distances are measured.
    pub fn origin(self) -> Vec3 {
        self.origin
    }

    /// Unit direction in world space.
    pub fn direction(self) -> Vec3 {
        self.direction
    }

    /// Finds the nearest hit on the original geometry under an affine model transform.
    /// Large meshes cache a local-space index on first use. All instances share it.
    /// Shader displacement and transparency are not evaluated.
    pub fn cast(self, geometry: &Geometry, model: Mat4) -> Option<Hit> {
        self.cast_until(geometry, model, self.far.into(), None)
            .map(|(_, hit)| hit)
    }

    /// Picks the closest of a sequence of (key, geometry, model) instances.
    /// Submit in draw order. At equal depth the later instance wins.
    /// Keys can be borrowed directly from the application.
    pub fn nearest<'a, K>(
        self,
        instances: impl IntoIterator<Item = (K, &'a Geometry, Mat4)>,
    ) -> Option<(K, Hit)> {
        self.pick(instances, |_, geometry, model, far| {
            self.cast_until(geometry, model, far, None)
        })
    }

    /// Like [Self::nearest], but rejected intersections let the ray continue,
    /// including through other triangles in the same mesh. Use the hit UV to
    /// test an application-owned mask. Candidate order is unspecified.
    pub fn nearest_where<'a, K>(
        self,
        instances: impl IntoIterator<Item = (K, &'a Geometry, Mat4)>,
        mut accept: impl FnMut(&K, &Hit) -> bool,
    ) -> Option<(K, Hit)> {
        self.pick(instances, |key, geometry, model, far| {
            self.cast_until(geometry, model, far, Some(&mut |hit| accept(key, hit)))
        })
    }

    #[inline(always)]
    fn pick<'a, K>(
        self,
        instances: impl IntoIterator<Item = (K, &'a Geometry, Mat4)>,
        mut cast: impl FnMut(&K, &Geometry, Mat4, f64) -> Option<(f64, Hit)>,
    ) -> Option<(K, Hit)> {
        let mut far = f64::from(self.far);
        let mut nearest = None;
        for (key, geometry, model) in instances {
            if let Some((distance, hit)) = cast(&key, geometry, model, far) {
                far = distance;
                nearest = Some((key, hit));
            }
        }
        nearest
    }

    #[inline(always)]
    fn cast_until(
        self,
        geometry: &Geometry,
        model: Mat4,
        far: f64,
        accept: Option<&mut dyn FnMut(&Hit) -> bool>,
    ) -> Option<(f64, Hit)> {
        if model.row(3) != glam::Vec4::W {
            return None;
        }
        let inverse = glam::Mat3::from_mat4(model).as_dmat3().try_inverse()?;
        let origin = inverse * (self.origin.as_dvec3() - model.w_axis.truncate().as_dvec3());
        // Keep the local direction unnormalized so distances remain comparable across instances.
        let direction = inverse * self.direction.as_dvec3();
        let make_hit = |triangle, barycentric: Vec3, distance: f64| {
            let [a, b, c] = geometry.triangle(triangle);
            let p = a.position.as_dvec3();
            let normal = (b.position.as_dvec3() - p).cross(c.position.as_dvec3() - p);
            let mut normal = (inverse.transpose() * normal).try_normalize()?.as_vec3();
            if normal.dot(self.direction) > 0. {
                normal = -normal;
            }
            let distance = distance as f32;
            Some(Hit {
                triangle,
                barycentric,
                position: self.origin + self.direction * distance,
                distance,
                normal,
                uv: a.uv * barycentric.x + b.uv * barycentric.y + c.uv * barycentric.z,
            })
        };
        let near = self.near.into();
        if let Some(filter) = accept {
            let mut accepted = None;
            Query::run(geometry, origin, direction, near, far, |i, w, d| {
                if let Some(hit) = make_hit(i, w, d).filter(|hit| filter(hit)) {
                    accepted = Some((d, hit));
                    return true;
                }
                false
            })?;
            return accepted;
        }
        let (triangle, weights, distance) =
            Query::run(geometry, origin, direction, near, far, |_, _, _| true)?;
        Some((distance, make_hit(triangle, weights, distance)?))
    }
}

struct Query<F> {
    origin: DVec3,
    direction: DVec3,
    near: f64,
    far: f64,
    hit: Option<(usize, Vec3)>,
    accept: F,
}

impl<F: FnMut(usize, Vec3, f64) -> bool> Query<F> {
    #[inline(always)]
    fn run(
        geometry: &Geometry,
        origin: DVec3,
        direction: DVec3,
        near: f64,
        far: f64,
        accept: F,
    ) -> Option<(usize, Vec3, f64)> {
        let mut query = Self {
            origin,
            direction,
            near,
            far,
            hit: None,
            accept,
        };
        let range = 0..geometry.triangle_count();
        if let Some(index) = geometry.pick_index() {
            index.visit(&mut query, geometry, range);
        } else {
            query.scan(geometry, range, None);
        }
        let (triangle, barycentric) = query.hit?;
        Some((triangle, barycentric, query.far))
    }

    #[inline(always)]
    fn scan(&mut self, geometry: &Geometry, range: Range<usize>, order: Option<&[u32]>) {
        for i in range {
            let triangle = order.map_or(i, |ids| ids[i] as usize);
            let [a, b, c] = geometry.triangle(triangle).map(|v| v.position.as_dvec3());
            let Some((distance, weights)) =
                intersect(self.origin - a, self.direction, b - a, c - a)
            else {
                continue;
            };
            // Equal depths use draw order even if spatial traversal visits the later triangle first.
            if (self.near..=self.far).contains(&distance)
                && (distance < self.far || self.hit.is_none_or(|(best, _)| triangle < best))
                && (self.accept)(triangle, weights, distance)
            {
                self.far = distance;
                self.hit = Some((triangle, weights));
            }
        }
    }
}

fn intersect(offset: DVec3, direction: DVec3, ab: DVec3, ac: DVec3) -> Option<(f64, Vec3)> {
    let p = direction.cross(ac);
    let det = ab.dot(p);
    if det == 0. {
        return None;
    }
    let u = offset.dot(p) / det;
    if !(0.0..=1.).contains(&u) {
        return None;
    }
    let q = offset.cross(ab);
    let v = direction.dot(q) / det;
    if v < 0. || u + v > 1. {
        return None;
    }
    Some((ac.dot(q) / det, DVec3::new(1. - u - v, u, v).as_vec3()))
}
