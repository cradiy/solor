//! Distance sampling across uneven segments and cubic parameterizations.
use solor::{layout::Origin, px};
use solor_effects::MotionPath;

fn point(x: f32, y: f32) -> Origin {
    Origin { x: px(x), y: px(y) }
}

#[test]
fn progress_tracks_distance_and_turns_at_the_vertex() -> anyhow::Result<()> {
    let p = MotionPath::new([point(0., 0.), point(6., 0.), point(6., 0.), point(6., 2.)])?;
    assert_eq!(p.sample(0.5).position, point(4., 0.));
    let turn = p.sample(0.75);
    assert_eq!(turn.position, point(6., 0.));
    assert_eq!(turn.heading, 90.);
    assert_eq!(p.sample(1.).position, point(6., 2.));
    let cubic = MotionPath::cubic(
        point(0., 0.),
        [[point(0., 0.), point(0., 0.), point(100., 0.)]],
        px(0.05),
    )?;
    assert_eq!(cubic.sample(0.5).position, point(50., 0.));
    Ok(())
}

#[test]
fn cubic_keeps_endpoint_tangents_and_collinear_reversals() -> anyhow::Result<()> {
    let arch = MotionPath::cubic(
        point(0., 0.),
        [[point(0., 40.), point(40., 40.), point(40., 0.)]],
        px(0.1),
    )?;
    for (t, angle) in [(0., 90.), (0.5, 0.), (1., -90.)] {
        assert!((arch.sample(t).heading - angle).to_radians().sin().abs() < 1e-4);
        assert!((arch.sample(t).heading - angle).to_radians().cos() > 0.);
    }
    let returning = MotionPath::cubic(
        point(0., 0.),
        [[point(20., 0.), point(20., 0.), point(0., 0.)]],
        px(0.1),
    )?;
    assert_eq!(returning.sample(0.5).position, point(15., 0.));
    Ok(())
}
