use anyhow::{Result, ensure};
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
        ensure!(
            aspect.is_finite() && aspect > 0.,
            "invalid camera aspect ratio"
        );
        ensure!(
            self.near >= 0. && self.near < self.far && self.far.is_finite(),
            "invalid camera clipping range"
        );
        let projection = match self.projection {
            Projection::Perspective(angle) => {
                ensure!(
                    self.near > 0. && angle > 0. && angle < std::f32::consts::PI,
                    "invalid perspective lens"
                );
                directx::perspective(angle, aspect, self.near, self.far)
            }
            Projection::Orthographic(height) => {
                let y = height * 0.5;
                let x = y * aspect;
                ensure!(x.is_finite() && x > 0., "invalid orthographic span");
                directx::orthographic(-x, x, -y, y, self.near, self.far)
            }
        };
        let direction = (self.target - self.eye).normalize_or_zero();
        let up = self.up.normalize_or_zero();
        ensure!(
            direction.cross(up).length_squared() > 1e-12,
            "degenerate camera basis"
        );
        let matrix = projection * view::look_at_mat4(self.eye, self.target, up);
        let determinant = matrix.determinant();
        ensure!(
            determinant.is_finite() && determinant != 0.,
            "singular camera projection"
        );
        Ok(matrix)
    }
}
