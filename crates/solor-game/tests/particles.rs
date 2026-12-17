//! Particle motion and lifetime boundaries between simulation steps.
use anyhow::Result;
use solor::{layout::Origin, px};
use solor_game::ParticleSystem;
use std::time::Duration;

fn point(x: f32, y: f32) -> Origin {
    Origin { x: px(x), y: px(y) }
}

#[test]
fn sampling_tracks_birth_motion_and_expiry_within_a_step() -> Result<()> {
    let mut sparks = ParticleSystem::new(4)?.with_acceleration(point(0., 32.));
    sparks.advance(0.25);
    sparks.emit(
        point(2., 10.),
        point(12., -16.),
        Duration::from_millis(375),
        (),
    );
    assert!(sparks.particles(0.5).next().is_none());
    sparks.advance(0.5);
    assert!(sparks.particles(0.75).next().is_none());
    let pose = sparks.particles(0.5).next().unwrap();
    assert_eq!(pose.position, point(5., 7.));
    assert_eq!(pose.progress, 2. / 3.);
    assert_eq!(
        sparks.particles(0.).next().unwrap().position,
        point(2., 10.)
    );
    Ok(())
}

#[test]
fn short_lived_particles_free_slots_before_older_live_particles_are_evicted() -> Result<()> {
    let mut motes = ParticleSystem::new(3)?;
    let emit = |motes: &mut ParticleSystem<_>, label, ms| {
        motes.emit(
            Origin::default(),
            Origin::default(),
            Duration::from_millis(ms),
            label,
        );
    };
    let live =
        |motes: &ParticleSystem<char>| motes.particles(1.).map(|p| *p.data).collect::<String>();
    emit(&mut motes, 'a', 800);
    emit(&mut motes, 'b', 100);
    emit(&mut motes, 'c', 500);
    motes.advance(0.25);
    emit(&mut motes, 'd', 600);
    assert_eq!(live(&motes), "acd");
    emit(&mut motes, 'e', 600);
    assert_eq!(live(&motes), "cde");
    motes.advance(0.25);
    assert_eq!(live(&motes), "de");
    Ok(())
}
