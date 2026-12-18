//! Verify local-space blending and the joint order consumed by skinning.
use solor_3d::{Joint, JointTrack, JointTransform, Mat4, Quat, Skeleton, Vec3, vec3};
use std::f32::consts::{FRAC_1_SQRT_2, FRAC_PI_2};

#[test]
fn local_blend_keeps_the_child_on_an_arc_in_palette_order() -> anyhow::Result<()> {
    let bind = JointTransform {
        translation: Vec3::X,
        ..Default::default()
    };
    let rig = Skeleton::new([
        Joint {
            parent: Some(2),
            bind,
        },
        Joint { parent: None, bind },
        Joint {
            parent: Some(1),
            bind,
        },
    ])?;
    let reach = rig.clip([JointTrack {
        joint: 0,
        translations: vec![(0., Vec3::X), (1., 3. * Vec3::X)],
        ..Default::default()
    }])?;
    let turn = rig.clone().clip([JointTrack {
        joint: 2,
        rotations: vec![(0., Quat::from_rotation_z(FRAC_PI_2))],
        ..Default::default()
    }])?;
    let mut pose = rig.pose();
    pose.sample(&reach, 0.5)?;
    pose.blend(&turn, 0., 0.5)?;
    let skin = pose.skin_matrices();
    let pivot = 2. * Vec3::X;
    let tip = 3. * Vec3::X;
    let expected = pivot + vec3(1., 1., 0.) * (1.5 * FRAC_1_SQRT_2);
    assert!(skin[0].transform_point3(tip).abs_diff_eq(expected, 1e-5));
    assert_eq!(skin[1], Mat4::IDENTITY);
    assert!(skin[2].transform_point3(pivot).abs_diff_eq(pivot, 1e-5));
    pose.sample(&reach, -1.)?;
    assert_eq!(pose.skin_matrices(), &[Mat4::IDENTITY; 3]);
    Ok(())
}

#[test]
fn independent_keys_hold_endpoints_and_loop_across_the_short_rotation_arc() -> anyhow::Result<()> {
    let rig = Skeleton::new([Joint::default()])?;
    let clip = rig.clip([JointTrack {
        rotations: vec![
            (0., Quat::from_rotation_y(170_f32.to_radians())),
            (2., Quat::from_rotation_y(-170_f32.to_radians())),
        ],
        translations: vec![(0.25, Vec3::Y), (0.5, 2. * Vec3::Y)],
        scales: vec![(0., Vec3::ONE), (0.5, 3. * Vec3::ONE), (2., 6. * Vec3::ONE)],
        ..Default::default()
    }])?;
    let mut pose = rig.pose();
    pose.sample(&clip, 3.)?;
    assert!(
        pose.skin_matrices()[0]
            .transform_vector3(Vec3::Y)
            .abs_diff_eq(6. * Vec3::Y, 1e-5)
    );
    let clip = clip.looping();
    for t in [-1., 1., 3.] {
        pose.sample(&clip, t)?;
        assert!(
            pose.skin_matrices()[0]
                .transform_point3(Vec3::X)
                .abs_diff_eq(vec3(-4., 2., 0.), 1e-5)
        );
    }
    pose.sample(&clip, 2.)?;
    assert_eq!(
        pose.skin_matrices()[0].transform_point3(Vec3::ZERO),
        Vec3::Y
    );
    Ok(())
}

#[test]
fn invalid_hierarchies_and_incompatible_clips_fail_before_changing_the_pose() -> anyhow::Result<()>
{
    assert!(
        Skeleton::new([
            Joint {
                parent: Some(1),
                ..Default::default()
            },
            Joint {
                parent: Some(0),
                ..Default::default()
            }
        ])
        .is_err()
    );
    let rig = Skeleton::new([Joint::default()])?;
    assert!(
        rig.clip([JointTrack {
            rotations: vec![(0., Quat::IDENTITY), (0., Quat::IDENTITY)],
            ..Default::default()
        }])
        .is_err()
    );
    let clip = rig.clip([JointTrack {
        translations: vec![(0., Vec3::Z)],
        ..Default::default()
    }])?;
    let mut pose = Skeleton::new([Joint::default()])?.pose();
    assert!(pose.sample(&clip, 0.).is_err());
    assert_eq!(pose.skin_matrices(), &[Mat4::IDENTITY]);
    Ok(())
}
