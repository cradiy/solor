use crate::{Frustum, Ray, Vec2};
use anyhow::{Context, Result, ensure};
use glam::{
    Mat4, Vec3,
    camera::rh::{proj::directx, view},
};

/// Lens parameters in a right-handed, Y-up world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Projection {
    /// Vertical field of view in radians.
    Perspective(f32),
    /// Vertical span in world units, independent of distance.
    Orthographic(f32),
}

/// Camera looking from `eye` toward `target`. Depth runs from zero to one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    /// World-space camera position.
    pub eye: Vec3,
    /// World-space focus point.
    pub target: Vec3,
    /// Direction defining the top of the image.
    pub up: Vec3,
    /// Lens used for projection.
    pub projection: Projection,
    /// Distance to the near clipping plane.
    pub near: f32,
    /// Distance to the far clipping plane.
    pub far: f32,
}

impl Camera {
    /// Looks toward a point with a 60° vertical field of view.
    pub fn look_at(eye: impl Into<Vec3>, target: impl Into<Vec3>) -> Self {
        Self {
            eye: eye.into(),
            target: target.into(),
            up: Vec3::Y,
            projection: Projection::Perspective(std::f32::consts::FRAC_PI_3),
            near: 0.1,
            far: 1000.,
        }
    }

    /// Orbits a point from +Z toward +X. Yaw and elevation are in radians.
    pub fn orbit(target: impl Into<Vec3>, yaw: f32, elevation: f32, distance: f32) -> Self {
        let target = target.into();
        let (s, c) = yaw.sin_cos();
        let (y, r) = elevation.sin_cos();
        Self::look_at(target + distance * Vec3::new(s * r, y, c * r), target)
    }

    /// Sets the vertical field of view in radians and positive clip distances.
    pub fn perspective(mut self, fov_y: f32, near: f32, far: f32) -> Self {
        self.projection = Projection::Perspective(fov_y);
        self.near = near;
        self.far = far;
        self
    }

    /// Sets the visible height in world units and clip distances.
    pub fn orthographic(mut self, height: f32, near: f32, far: f32) -> Self {
        self.projection = Projection::Orthographic(height);
        self.near = near;
        self.far = far;
        self
    }

    /// World-to-clip transform at the supplied width-to-height ratio.
    pub fn view_projection(&self, aspect: f32) -> Result<Mat4> {
        self.project(aspect, false)
    }

    /// World-to-clip transform with depth one at the near plane and zero at the far plane.
    pub fn reverse_view_projection(&self, aspect: f32) -> Result<Mat4> {
        self.project(aspect, true)
    }

    pub(crate) fn project(&self, aspect: f32, reverse_z: bool) -> Result<Mat4> {
        let (projection, view) = self.matrices(aspect, reverse_z)?;
        let matrix = projection * view;
        let determinant = matrix.determinant();
        ensure!(
            determinant.is_finite() && determinant != 0.,
            "singular camera projection"
        );
        Ok(matrix)
    }

    /// Casts from a viewport-local position measured from the top left.
    /// Use the same units for position and size. Hits are clipped to the camera depth range.
    pub fn screen_ray(&self, position: impl Into<Vec2>, size: impl Into<Vec2>) -> Result<Ray> {
        let size = size.into();
        ensure!(
            size.is_finite() && size.min_element() > 0.,
            "invalid viewport size"
        );
        let (projection, view) = self.matrices(size.x / size.y, false)?;
        let uv = position.into() / size;
        let x = (2. * uv.x - 1.) / projection.x_axis.x;
        let y = (1. - 2. * uv.y) / projection.y_axis.y;
        let axes = glam::Mat3::from_mat4(view).transpose();
        let offset = axes * Vec3::new(x, y, 0.);
        let forward = -axes.z_axis;
        let (origin, direction) = match self.projection {
            Projection::Perspective(_) => (self.eye, forward + offset),
            Projection::Orthographic(_) => (self.eye + offset, forward),
        };
        Ray::new(origin, direction)?.clipped(forward, self.near, self.far)
    }

    fn matrices(&self, aspect: f32, reverse_z: bool) -> Result<(Mat4, Mat4)> {
        ensure!(
            aspect.is_finite() && aspect > 0.,
            "invalid camera aspect ratio"
        );
        ensure!(
            self.near >= 0. && self.near < self.far && self.far.is_finite(),
            "invalid camera clipping range"
        );
        let (near, far) = if reverse_z {
            (self.far, self.near)
        } else {
            (self.near, self.far)
        };
        let projection = match self.projection {
            Projection::Perspective(angle) => {
                ensure!(
                    self.near > 0. && angle > 0. && angle < std::f32::consts::PI,
                    "invalid perspective lens"
                );
                directx::perspective(angle, aspect, near, far)
            }
            Projection::Orthographic(height) => {
                let y = height * 0.5;
                let x = y * aspect;
                ensure!(x.is_finite() && x > 0., "invalid orthographic span");
                directx::orthographic(-x, x, -y, y, near, far)
            }
        };
        let direction = (self.target - self.eye).normalize_or_zero();
        let up = self.up.normalize_or_zero();
        ensure!(
            direction.cross(up).length_squared() > 1e-12,
            "degenerate camera basis"
        );
        Ok((projection, view::look_at_mat4(self.eye, self.target, up)))
    }
}

/// A fixed right-handed view and projection shared by rendering, culling and picking.
/// The projection includes the aspect ratio and uses a 0..1 clip depth range.
#[derive(Clone, Copy, Debug)]
pub struct CameraMatrices {
    view_projection: Mat4,
    inverse: Mat4,
    eye: Vec3,
    forward: Vec3,
}

impl CameraMatrices {
    /// Resolves an affine world-to-view transform and a view-to-clip projection.
    /// Reverse depth requires a matching depth comparison and clear value in the render pass.
    pub fn new(view: Mat4, projection: Mat4) -> Result<Self> {
        ensure!(
            view.row(3) == glam::Vec4::W,
            "expected an affine view matrix"
        );
        let world = view.try_inverse().context("singular view matrix")?;
        let view_projection = projection * view;
        let inverse = view_projection
            .try_inverse()
            .context("singular camera projection")?;
        ensure!(
            world.is_finite() && view_projection.is_finite() && inverse.is_finite(),
            "non-finite camera transform"
        );
        Ok(Self {
            view_projection,
            inverse,
            eye: world.w_axis.truncate(),
            forward: -view.row(2).truncate(),
        })
    }

    /// World-space position of the camera.
    pub fn eye(&self) -> Vec3 {
        self.eye
    }

    /// World-to-clip transform, including any lens shift or sampling jitter.
    pub fn view_projection(&self) -> Mat4 {
        self.view_projection
    }

    /// Clip-to-world transform for unprojection.
    pub fn inverse_view_projection(&self) -> Mat4 {
        self.inverse
    }

    /// World-space volume bounded by the projected clip planes.
    pub fn frustum(&self) -> Frustum {
        Frustum::from_matrix(self.view_projection)
    }

    /// Casts from the near plane through a viewport-local point measured from
    /// the top left. Supports finite and infinite far planes in either depth order.
    pub fn screen_ray(&self, position: impl Into<Vec2>, size: impl Into<Vec2>) -> Result<Ray> {
        let size = size.into();
        ensure!(
            size.is_finite() && size.min_element() > 0.,
            "invalid viewport size"
        );
        let uv = position.into() / size;
        let mut near = self.inverse * glam::Vec4::new(2. * uv.x - 1., 1. - 2. * uv.y, 0., 1.);
        let mut far = near + self.inverse.z_axis;
        // Keep the endpoints homogeneous until the far plane is identified.
        let direction = far.truncate() * near.w - near.truncate() * far.w;
        if self.forward.dot(direction) < 0. {
            std::mem::swap(&mut near, &mut far);
        }
        ensure!(near.w > 0. && far.w >= 0., "invalid camera ray interval");
        let origin = near.truncate() / near.w;
        if far.w == 0. {
            return Ray::new(origin, far.truncate());
        }
        Ray::segment(origin, far.truncate() / far.w - origin)
    }
}
