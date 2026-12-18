//! Verify the lens and world-axis conventions used for rendering.
use solor_3d::{Camera, Vec3, vec3};

#[test]
fn orbit_and_lenses_share_the_same_clip_space() -> anyhow::Result<()> {
    let camera = Camera::orbit(Vec3::ZERO, std::f32::consts::FRAC_PI_2, 0., 4.);
    let perspective = camera
        .perspective(std::f32::consts::FRAC_PI_2, 1., 8.)
        .view_projection(2.)?;
    let ortho = camera.orthographic(4., 1., 8.).view_projection(2.)?;
    for projection in [perspective, ortho] {
        let near = projection.project_point3(vec3(3., 0., 0.));
        let far = projection.project_point3(vec3(-4., 0., 0.));
        assert!(near.abs_diff_eq(Vec3::ZERO, 1e-5));
        assert!(far.abs_diff_eq(Vec3::Z, 1e-5));
    }
    let p = vec3(0., 2., -4.);
    assert!(
        perspective
            .project_point3(p)
            .truncate()
            .abs_diff_eq([0.5, 0.5].into(), 1e-5)
    );
    assert!(
        ortho
            .project_point3(p)
            .truncate()
            .abs_diff_eq([1., 1.].into(), 1e-5)
    );
    Ok(())
}

#[test]
fn both_lenses_keep_tangent_bounds_and_reject_outside_each_plane() -> anyhow::Result<()> {
    use solor_3d::{Aabb, BoundingSphere};

    let camera = Camera::look_at(Vec3::ZERO, -Vec3::Z);
    for lens in [
        camera.perspective(std::f32::consts::FRAC_PI_2, 1., 8.),
        camera.orthographic(4., 1., 8.),
    ] {
        let frustum = lens.frustum(2.)?;
        for edge in [
            vec3(4., 0., -2.),
            vec3(-4., 0., -2.),
            vec3(0., 2., -2.),
            vec3(0., -2., -2.),
            -Vec3::Z,
            -8. * Vec3::Z,
        ] {
            let outside = edge + (edge + 2. * Vec3::Z).normalize() * 0.25;
            let touching = Aabb {
                min: edge.min(outside),
                max: edge.max(outside),
            };
            assert!(frustum.intersects_aabb(touching));
            assert!(frustum.intersects_sphere(touching.bounding_sphere()));
            assert!(!frustum.intersects_aabb(Aabb {
                min: outside - 0.05,
                max: outside + 0.05
            }));
            assert!(!frustum.intersects_sphere(BoundingSphere {
                center: outside,
                radius: 0.05
            }));
        }
    }
    Ok(())
}

#[test]
fn indexed_bounds_follow_referenced_vertices_through_mirrored_shear() -> anyhow::Result<()> {
    use solor_3d::{Geometry, Mat4, Vertex};

    let mesh = Geometry::indexed(
        [
            vec3(-1., 2., 0.),
            vec3(3., 2., 0.),
            vec3(-1., 4., 0.),
            vec3(3., 4., 0.),
            Vec3::splat(100.),
        ]
        .map(Vertex::new)
        .to_vec(),
        vec![0, 1, 2, 2, 1, 3],
    )?;
    let mut model = Mat4::from_rotation_z(0.7) * Mat4::from_scale(vec3(-3., 2., 1.));
    model.y_axis += model.x_axis * 0.25;
    model.w_axis = vec3(4., 1., -8.).extend(1.);
    let bounds = mesh.bounds().transformed(model);
    let points = mesh.vertices()[..4]
        .iter()
        .map(|v| model.transform_point3(v.position));
    assert!(
        bounds
            .min
            .abs_diff_eq(points.clone().reduce(Vec3::min).unwrap(), 1e-5)
    );
    assert!(
        bounds
            .max
            .abs_diff_eq(points.reduce(Vec3::max).unwrap(), 1e-5)
    );
    Ok(())
}

#[test]
fn shifted_and_reverse_projections_pick_the_visible_geometry() -> anyhow::Result<()> {
    use glam::camera::rh::proj::directx;
    use solor_3d::{CameraMatrices, Geometry, Mat4};

    let eye = vec3(2., 0., 3.);
    let view = Mat4::from_translation(-eye);
    let plane = Geometry::plane([1., 1.])?;
    let shift = Mat4::from_translation(vec3(0.5, 0., 0.));
    let fov = std::f32::consts::FRAC_PI_2;
    for (projection, infinite) in [
        (directx::perspective(fov, 2., 1., 8.), false),
        (directx::orthographic(-2., 2., -1., 1., 1., 8.), false),
        (directx::perspective_infinite_reverse(fov, 2., 1.), true),
    ] {
        let camera = CameraMatrices::new(view, shift * projection)?;
        assert!(camera.eye().abs_diff_eq(eye, 1e-5));
        let ray = camera.screen_ray([150., 50.], [200., 100.])?;
        assert!(ray.origin().abs_diff_eq(eye - Vec3::Z, 1e-5));
        assert!(ray.direction().abs_diff_eq(-Vec3::Z, 1e-5));
        for (depth, visible) in [(0.5, false), (3., true), (9., infinite)] {
            let model = Mat4::from_translation(eye - depth * Vec3::Z);
            assert_eq!(ray.cast(&plane, model).is_some(), visible);
            assert_eq!(
                camera
                    .frustum()
                    .intersects_aabb(plane.bounds().transformed(model)),
                visible
            );
        }
    }
    assert!(CameraMatrices::new(view, Mat4::ZERO).is_err());
    Ok(())
}
