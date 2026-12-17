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
