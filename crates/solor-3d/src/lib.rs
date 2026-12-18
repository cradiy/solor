//! Camera math and depth-tested mesh drawing for Solor.
//! Upload geometry once, then borrow it for each frame's instances.

mod camera;
mod geometry;
mod picking;
mod visibility;

pub use camera::{Camera, Projection};
pub use geometry::{Geometry, Vertex};
pub use glam::{Mat4, Quat, Vec2, Vec3, vec2, vec3};
pub use picking::{Hit, Ray};
pub use visibility::{Aabb, BoundingSphere, Frustum};

#[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
mod gpu;
#[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
pub use gpu::{Frame, Instance, InstanceList, Instances, Material, Mesh, Viewport};
