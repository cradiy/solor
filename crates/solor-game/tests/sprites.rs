//! Selection and playback on shared sprite sheets.
use anyhow::Result;
use solor::{ImageAsset, ImageSampling, raster::Clip};
use solor_game::{GameClock, SpriteAtlas};
use std::time::Duration;

fn sheet() -> Result<ImageAsset> {
    ImageAsset::from_rgba8(9, 4, [0, 0, 0, 255].repeat(36))
}

#[test]
fn grid_preserves_bitmap_identity_and_source_edges() -> Result<()> {
    let image = sheet()?;
    let atlas = SpriteAtlas::grid(image.clone(), 3, 2)?.with_sampling(ImageSampling::Nearest);
    let bottom = atlas.frame(4)?;
    assert_eq!(
        bottom.source_bounds(),
        Clip {
            left: 3,
            top: 2,
            right: 6,
            bottom: 4
        }
    );
    assert_eq!(bottom.sampling(), ImageSampling::Nearest);
    assert!(std::ptr::eq(
        bottom.asset().readback()?.pixels(),
        image.pixels()
    ));
    assert!(atlas.frame(6).is_err());
    assert!(SpriteAtlas::grid(image, 2, 2).is_err());
    Ok(())
}

#[test]
fn independently_timed_clones_loop_or_hold_the_last_frame_for_its_full_interval() -> Result<()> {
    let atlas = SpriteAtlas::grid(sheet()?, 3, 2)?;
    let mut looping = atlas.animation([4, 1, 2, 1], 8)?;
    let mut once = looping.clone().once();
    looping.advance(250.25);
    assert_eq!(looping.frame(), &atlas.frame(2)?);
    assert_eq!(once.frame(), &atlas.frame(4)?);
    once.advance(0.375);
    assert_eq!(once.frame(), &atlas.frame(1)?);
    assert!(!once.is_finished());
    once.advance(0.125);
    assert!(once.is_finished());
    assert_eq!(once.frame(), &atlas.frame(1)?);
    once.restart();
    assert_eq!(once.frame(), &atlas.frame(4)?);
    assert!(!once.is_finished());
    Ok(())
}

#[test]
fn fixed_step_playback_follows_simulated_time_at_different_display_rates() -> Result<()> {
    let atlas = SpriteAtlas::grid(sheet()?, 3, 2)?;
    for (hz, tick_rate, fps) in [(60, 120, 12), (120, 120, 12), (144, 120, 12), (60, 100, 25)] {
        let mut animation = atlas.animation(0..6, fps)?;
        let mut clock = GameClock::fixed(tick_rate);
        let mut previous = Duration::ZERO;
        let mut ticks = 0;
        for i in 1..=hz * 3 {
            let now = Duration::from_nanos(i * 1_000_000_000 / hz);
            let frame = clock.advance(now - previous);
            for _ in 0..frame.steps {
                animation.advance(frame.delta_seconds);
                ticks += 1;
            }
            previous = now;
            let expected = (ticks * fps / tick_rate) % 6;
            assert_eq!(
                animation.frame(),
                &atlas.frame(expected as usize)?,
                "tick {ticks} at {tick_rate} Hz"
            );
        }
    }
    Ok(())
}
