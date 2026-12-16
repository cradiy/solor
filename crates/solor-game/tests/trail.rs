//! Distance-based emission along straight and turning paths.
use anyhow::Result;
use solor::{layout::Origin, px};
use solor_game::ParticleTrail;
use std::time::Duration;

fn point(x: f32, y: f32) -> Origin {
    Origin { x: px(x), y: px(y) }
}

#[test]
fn wake_spacing_and_age_follow_motion_across_frame_rates() -> Result<()> {
    for hz in [15, 30, 60, 120] {
        let mut trail = ParticleTrail::new(32, px(2.), Duration::from_millis(640))?;
        let at = |tick: i32| point(72. * tick as f32 / hz as f32, 4.);
        for tick in 1..=hz {
            trail.advance(at(tick - 1), at(tick), 1. / hz as f32);
        }
        assert_eq!(trail.particles().len(), 24);
        for (i, p) in trail.particles().rev().enumerate() {
            let distance = i as f32 * 2.;
            assert_eq!(p.position, point(72. - distance, 4.));
            assert!((p.progress - distance / 72. / 0.64).abs() < 1e-6);
        }
        trail.advance(at(hz), at(hz), 0.65);
        assert_eq!(trail.particles().len(), 0);
    }
    Ok(())
}

#[test]
fn corners_keep_their_heading_and_overflow_retains_the_newest_samples() -> Result<()> {
    let mut trail = ParticleTrail::new(3, px(2.), Duration::from_secs(1))?;
    let corner = point(1., 0.);
    trail.advance(point(-100_000., 0.), corner, 0.25);
    trail.advance(corner, point(1., 4.), 0.25);
    let path: Vec<_> = trail
        .particles()
        .map(|p| (p.position, p.direction))
        .collect();
    assert_eq!(
        path,
        [
            (point(0., 0.), [1., 0.]),
            (point(1., 1.), [0., 1.]),
            (point(1., 3.), [0., 1.]),
        ]
    );
    trail.clear();
    trail.advance(point(7., 5.), point(8., 5.), 0.25);
    assert_eq!(trail.particles().len(), 0);
    Ok(())
}
