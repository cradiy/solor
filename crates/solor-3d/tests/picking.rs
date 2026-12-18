//! Match camera rays to rendered coordinates and instanced mesh geometry.
use solor_3d::{Camera, Geometry, Mat4, Quat, Ray, Vec3, Vertex, vec2, vec3};

#[test]
fn both_lenses_pick_the_projected_point_and_respect_depth() -> anyhow::Result<()> {
    let camera = Camera::orbit(Vec3::ZERO, 0.7, 0.4, 6.);
    let point = vec3(1.1, 0.8, -0.4);
    let size = vec2(1280., 720.);
    let plane = Geometry::plane([2., 2.])?;
    for camera in [
        camera.perspective(0.9, 1., 8.),
        camera.orthographic(6., 1., 8.),
    ] {
        let clip = camera
            .view_projection(size.x / size.y)?
            .project_point3(point);
        let screen = vec2(clip.x + 1., 1. - clip.y) * size * 0.5;
        let ray = camera.screen_ray(screen, size)?;
        let hit = ray.cast(&plane, Mat4::from_translation(point)).unwrap();
        assert!(hit.position.abs_diff_eq(point, 1e-5));
        assert!(hit.uv.abs_diff_eq(vec2(0.5, 0.5), 1e-5));
        for distance in [0.5, 10.] {
            let outside = ray.origin() + ray.direction() * distance;
            assert!(ray.cast(&plane, Mat4::from_translation(outside)).is_none());
        }
    }
    Ok(())
}

#[test]
fn closest_face_keeps_world_distance_under_non_uniform_scale() -> anyhow::Result<()> {
    let cube = Geometry::cuboid([2., 2., 2.])?;
    let rotation = Quat::from_rotation_y(0.6);
    let model = Mat4::from_scale_rotation_translation(vec3(-2., 0.5, 3.), rotation, Vec3::X);
    let facing = rotation * Vec3::Z;
    let point = model.transform_point3(vec3(-0.5, 0.6, 1.));
    let ray = Ray::new(point + facing * 4., -facing)?;
    let hit = ray.cast(&cube, model).unwrap();
    assert!((hit.distance - 4.).abs() < 1e-5);
    assert!(hit.normal.abs_diff_eq(facing, 1e-5));
    assert!(hit.uv.abs_diff_eq(vec2(0.25, 0.2), 1e-5));
    Ok(())
}

#[test]
fn near_clip_skips_a_foreground_triangle_but_keeps_a_slanted_far_hit() -> anyhow::Result<()> {
    let ray = Camera::look_at(Vec3::ZERO, -Vec3::Z)
        .perspective(std::f32::consts::FRAC_PI_2, 1., 5.)
        .screen_ray([150., 50.], [200., 100.])?;
    let triangles = Geometry::triangles(
        [0.5, 4., 3.8]
            .into_iter()
            .flat_map(|d| [[d - 1., -1., -d], [d + 1., -1., -d], [d, 1., -d]].map(Vertex::new))
            .collect(),
    )?;
    let hit = ray.cast(&triangles, Mat4::IDENTITY).unwrap();
    assert_eq!(hit.triangle, 2);
    assert!(hit.distance > 5.);
    assert!(hit.barycentric.abs_diff_eq(vec3(0.25, 0.25, 0.5), 1e-5));
    Ok(())
}

#[test]
fn scattered_faces_preserve_draw_order_on_a_shared_edge_across_instances() -> anyhow::Result<()> {
    let vertices = [[-1., -1., 0.], [1., -1., 0.], [1., 1., 0.], [-1., 1., 0.]].map(Vertex::new);
    // The upper and lower faces meet along the diagonal. Their centers lie in different cells.
    let mut indices = [0, 2, 3, 0, 1, 2].repeat(137);
    indices.extend([0, 1, 2]);
    let geometry = Geometry::indexed(vertices.to_vec(), indices)?;
    geometry.prepare_picking();
    let ray = Ray::new([0., 0., 3.], -Vec3::Z)?;
    for (x, expected) in [(0., Some(0)), (-1., Some(1)), (2., None)] {
        let hit = ray.cast(&geometry, Mat4::from_translation(vec3(x, 0., 0.)));
        assert_eq!(hit.map(|h| h.triangle), expected);
    }
    Ok(())
}

#[test]
fn overlapping_instances_use_camera_depth_then_submission_order() -> anyhow::Result<()> {
    let plane = Geometry::plane([2., 2.])?;
    let ray = Camera::look_at([0., 0., 4.], Vec3::ZERO)
        .orthographic(2., 1., 6.)
        .screen_ray([75., 25.], [100., 100.])?;
    let model = |z| Mat4::from_translation(Vec3::Z * z);
    let targets = [
        ("clipped", &plane, model(3.5)),
        ("rear", &plane, model(-1.)),
        ("screen", &plane, model(1.)),
        (
            "overlay",
            &plane,
            model(1.) * Mat4::from_scale(vec3(-1., 2., 0.5)),
        ),
        ("outside", &plane, model(-3.)),
    ];
    let (key, hit) = ray.nearest(targets).unwrap();
    assert_eq!(key, "overlay");
    assert_eq!(hit.uv, vec2(0.25, 0.375));
    assert_eq!(ray.nearest(targets.into_iter().rev()).unwrap().0, "screen");
    let visible = ray.nearest_where(targets, |key, hit| *key != "overlay" || hit.uv.x >= 0.5);
    assert_eq!(visible.unwrap().0, "screen");
    Ok(())
}

#[test]
fn rejected_faces_do_not_prune_deeper_hits_in_the_same_mesh() -> anyhow::Result<()> {
    let ray = Ray::new([0., 0., 4.], -Vec3::Z)?;
    let rear = Geometry::plane([2., 2.])?;
    for layers in [2, 64] {
        let geometry = Geometry::triangles(
            (0..layers)
                .flat_map(|i| {
                    let z = 2. - i as f32 / layers as f32;
                    let u = if i + 1 == layers { 1. } else { 0. };
                    [[-1., -1., z], [1., -1., z], [0., 1., z]].map(|p| Vertex::new(p).uv([u, 0.]))
                })
                .collect(),
        )?;
        let targets = [
            ("rear", &rear, Mat4::IDENTITY),
            ("stack", &geometry, Mat4::IDENTITY),
        ];
        let (key, hit) = ray
            .nearest_where(targets, |_, hit| hit.uv.x >= 0.5)
            .unwrap();
        assert_eq!(key, "stack");
        assert_eq!(hit.triangle, layers - 1);
        assert_eq!(
            ray.nearest_where(targets, |key, _| *key == "rear")
                .unwrap()
                .0,
            "rear"
        );
    }
    Ok(())
}
