//! Camera math and depth-tested mesh drawing for Solor.
//! Instances share uploaded geometry and materials across frames.

mod animation;
mod camera;
mod geometry;
mod picking;
mod visibility;

pub use animation::{AnimationClip, Joint, JointTrack, JointTransform, Pose, Skeleton};
pub use camera::{Camera, CameraMatrices, Projection};
pub use geometry::{Geometry, Vertex};
pub use glam::{Mat4, Quat, Vec2, Vec3, vec2, vec3};
pub use picking::{Hit, Ray};
pub use visibility::{Aabb, BoundingSphere, Frustum};

#[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
mod gpu;
#[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
pub use gpu::{
    Blend, Cull, Depth, DynamicMesh, Frame, GpuInstances, Instance, InstanceData, InstanceList,
    Instances, Material, MaterialBindings, MaterialBuilder, Mesh, SkinWeights, SkinnedMesh,
    TargetFormat, Texture, Uniform, Viewport,
};
#[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
pub use wgpu;
