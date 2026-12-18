use crate::{Mat4, Quat, Vec3};
use anyhow::{Result, ensure};
use glam::Affine3A;
use std::sync::Arc;

/// A joint relative to its parent. The default transform is the identity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JointTransform {
    /// Offset in the parent's coordinate system.
    pub translation: Vec3,
    /// Local rotation applied after scaling.
    pub rotation: Quat,
    /// Scale along the joint's local axes.
    pub scale: Vec3,
}

impl Default for JointTransform {
    fn default() -> Self {
        Self {
            translation: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        }
    }
}

impl JointTransform {
    fn affine(self) -> Affine3A {
        Affine3A::from_scale_rotation_translation(self.scale, self.rotation, self.translation)
    }

    fn blend(self, other: Self, weight: f32) -> Self {
        Self {
            translation: self.translation.lerp(other.translation, weight),
            rotation: self.rotation.slerp(other.rotation, weight),
            scale: self.scale.lerp(other.scale, weight),
        }
    }
}

/// One entry in the mesh's joint palette.
#[derive(Clone, Copy, Debug, Default)]
pub struct Joint {
    /// Parent index in the same palette, or `None` for a model-space root.
    pub parent: Option<usize>,
    /// Local transform when the mesh was bound to this joint.
    pub bind: JointTransform,
}

/// A shared joint hierarchy. Poses created from a clone accept the same clips.
#[derive(Clone)]
pub struct Skeleton(Arc<Rig>);

struct Rig {
    joints: Vec<Joint>,
    order: Vec<usize>,
    inverse_bind: Vec<Mat4>,
}

impl Skeleton {
    /// Builds a hierarchy in mesh joint order. Parents may follow children.
    /// Bind transforms must be invertible.
    pub fn new(joints: impl Into<Vec<Joint>>) -> Result<Self> {
        let mut joints = joints.into();
        ensure!(!joints.is_empty(), "empty skeleton");
        let order = parent_order(&joints)?;
        let mut bind = vec![Affine3A::IDENTITY; joints.len()];
        for &i in &order {
            let joint = &mut joints[i];
            ensure!(
                joint.bind.translation.is_finite() && joint.bind.scale.is_finite(),
                "invalid bind transform at joint {i}"
            );
            normalize(&mut joint.bind.rotation, i)?;
            let local = joint.bind.affine();
            bind[i] = joint.parent.map_or(local, |p| bind[p] * local);
        }
        let mut inverse_bind = Vec::with_capacity(joints.len());
        for (i, transform) in bind.into_iter().enumerate() {
            let det = transform.matrix3.determinant();
            ensure!(
                det.is_finite() && det != 0.,
                "singular bind transform at joint {i}"
            );
            let inverse = transform.inverse();
            ensure!(inverse.is_finite(), "invalid inverse bind at joint {i}");
            inverse_bind.push(inverse.into());
        }
        Ok(Self(Arc::new(Rig {
            joints,
            order,
            inverse_bind,
        })))
    }

    /// Creates an independent pose at bind time. Sampling and blending reuse its storage.
    pub fn pose(&self) -> Pose {
        Pose {
            skeleton: self.clone(),
            local: self.0.joints.iter().map(|joint| joint.bind).collect(),
            matrices: vec![Mat4::IDENTITY; self.0.joints.len()],
            dirty: false,
        }
    }

    /// Binds sparse tracks to this skeleton. Each joint may have one track.
    /// Key times within each channel must be strictly increasing and nonnegative.
    pub fn clip(&self, tracks: impl Into<Vec<JointTrack>>) -> Result<AnimationClip> {
        let mut tracks = tracks.into();
        tracks.sort_unstable_by_key(|track| track.joint);
        let mut previous = None;
        let mut duration = 0.0_f32;
        for track in &mut tracks {
            let i = track.joint;
            ensure!(i < self.0.joints.len(), "unknown animation joint {i}");
            ensure!(
                previous != Some(i),
                "duplicate animation track for joint {i}"
            );
            previous = Some(i);
            for channel in [&track.translations, &track.scales] {
                duration = duration.max(end_time(channel, i)?);
                ensure!(
                    channel.iter().all(|(_, v)| v.is_finite()),
                    "invalid key at joint {i}"
                );
            }
            duration = duration.max(end_time(&track.rotations, i)?);
            for (_, rotation) in &mut track.rotations {
                normalize(rotation, i)?;
            }
        }
        Ok(AnimationClip {
            skeleton: self.clone(),
            tracks: tracks.into(),
            duration,
            looping: false,
        })
    }
}

// Walk each parent chain once, without recursing or renumbering joint indices.
fn parent_order(joints: &[Joint]) -> Result<Vec<usize>> {
    let mut order = Vec::with_capacity(joints.len());
    let mut chain = vec![None; joints.len()];
    for start in 0..joints.len() {
        let first = order.len();
        let mut next = Some(start);
        while let Some(i) = next {
            ensure!(i < joints.len(), "unknown parent joint {i}");
            if let Some(origin) = chain[i] {
                ensure!(origin != start, "cycle at joint {i}");
                break;
            }
            chain[i] = Some(start);
            order.push(i);
            next = joints[i].parent;
        }
        order[first..].reverse();
    }
    Ok(order)
}

fn normalize(rotation: &mut Quat, joint: usize) -> Result<()> {
    let length = rotation.length();
    ensure!(
        length.is_finite() && length > 0.,
        "invalid rotation at joint {joint}"
    );
    *rotation /= length;
    Ok(())
}

fn end_time<T>(keys: &[(f32, T)], joint: usize) -> Result<f32> {
    let mut last = -1.;
    for &(time, _) in keys {
        ensure!(
            time.is_finite() && time >= 0. && time > last,
            "invalid key time at joint {joint}"
        );
        last = time;
    }
    Ok(last.max(0.))
}

/// Absolute local keyframes for one joint, with independent times in seconds.
/// Empty channels use the joint's bind transform.
#[derive(Default, Debug)]
pub struct JointTrack {
    /// Index in the skeleton's original joint order.
    pub joint: usize,
    /// Local translations, interpolated linearly.
    pub translations: Vec<(f32, Vec3)>,
    /// Local rotations, interpolated along the shortest arc.
    pub rotations: Vec<(f32, Quat)>,
    /// Local scales, interpolated linearly.
    pub scales: Vec<(f32, Vec3)>,
}

/// An immutable sequence created by [Skeleton::clip]. Sampling holds the first
/// and last keys outside each channel's time range.
#[derive(Clone)]
pub struct AnimationClip {
    skeleton: Skeleton,
    tracks: Arc<[JointTrack]>,
    duration: f32,
    looping: bool,
}

impl AnimationClip {
    /// Time of the last key in seconds. A static pose may have zero duration.
    pub fn duration_seconds(&self) -> f32 {
        self.duration
    }

    /// Wraps positive and negative sample times at the clip duration.
    pub fn looping(mut self) -> Self {
        self.looping = true;
        self
    }
}

fn sample<T: Copy>(keys: &[(f32, T)], time: f32, bind: T, mix: impl FnOnce(T, T, f32) -> T) -> T {
    if keys.is_empty() {
        return bind;
    }
    let right = keys.partition_point(|&(t, _)| t <= time);
    if right == 0 {
        return keys[0].1;
    }
    let (start, a) = keys[right - 1];
    if start == time || right == keys.len() {
        return a;
    }
    let (end, b) = keys[right];
    mix(a, b, (time - start) / (end - start))
}

/// Reusable joint transforms for one animated character.
pub struct Pose {
    skeleton: Skeleton,
    local: Vec<JointTransform>,
    matrices: Vec<Mat4>,
    dirty: bool,
}

impl Pose {
    /// Replaces the pose with the clip sampled at the given time in seconds.
    pub fn sample(&mut self, clip: &AnimationClip, seconds: f32) -> Result<()> {
        self.blend(clip, seconds, 1.)
    }

    /// Blends the current local pose toward a clip from the same skeleton.
    /// A weight of zero preserves this pose and one fully applies the clip.
    pub fn blend(&mut self, clip: &AnimationClip, seconds: f32, weight: f32) -> Result<()> {
        ensure!(
            Arc::ptr_eq(&self.skeleton.0, &clip.skeleton.0),
            "clip belongs to another skeleton"
        );
        ensure!(seconds.is_finite(), "invalid clip time");
        ensure!((0.0..=1.).contains(&weight), "invalid blend weight");
        if weight == 0. {
            return Ok(());
        }
        let time = if clip.looping && clip.duration > 0. {
            seconds.rem_euclid(clip.duration)
        } else {
            seconds
        };
        let mut tracks = clip.tracks.iter().peekable();
        for (i, (local, joint)) in self
            .local
            .iter_mut()
            .zip(&self.skeleton.0.joints)
            .enumerate()
        {
            let mut target = joint.bind;
            if let Some(track) = tracks.next_if(|track| track.joint == i) {
                target.translation =
                    sample(&track.translations, time, target.translation, Vec3::lerp);
                target.rotation = sample(&track.rotations, time, target.rotation, Quat::slerp);
                target.scale = sample(&track.scales, time, target.scale, Vec3::lerp);
            }
            *local = if weight == 1. {
                target
            } else {
                local.blend(target, weight)
            };
        }
        self.dirty = true;
        Ok(())
    }

    /// Model-space skinning matrices in vertex joint order, ready for GPU upload.
    pub fn skin_matrices(&mut self) -> &[Mat4] {
        if self.dirty {
            let rig = &self.skeleton.0;
            for &i in &rig.order {
                let local = Mat4::from(self.local[i].affine());
                self.matrices[i] = rig.joints[i]
                    .parent
                    .map_or(local, |p| self.matrices[p] * local);
            }
            for (model, inverse) in self.matrices.iter_mut().zip(&rig.inverse_bind) {
                *model *= *inverse;
            }
            self.dirty = false;
        }
        &self.matrices
    }
}
