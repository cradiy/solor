//! Exercise the same simulation against different display cadences.
use solor_game::GameClock;
use std::time::Duration;

#[test]
fn display_rates_produce_the_same_ticks_without_drift() {
    for hz in [60, 120, 144] {
        let mut clock = GameClock::fixed(120);
        let mut previous = Duration::ZERO;
        let mut ticks = 0;
        for i in 1..=hz * 60 {
            let now = Duration::from_nanos(i * 1_000_000_000 / hz);
            let frame = clock.advance(now - previous);
            previous = now;
            ticks += frame.steps;
            if i % hz == 0 {
                assert_eq!(u64::from(ticks), i / hz * 120);
            }
            assert!((0.0..1.0).contains(&frame.interpolation));
        }
        assert_eq!(ticks, 7200);
    }
}

#[test]
fn stalls_have_bounded_work_and_keep_the_partial_tick() {
    let mut clock = GameClock::fixed(100).max_steps(3);
    let frame = clock.advance(Duration::from_millis(5_005));
    assert_eq!(frame.steps, 3);
    assert_eq!(frame.interpolation, 0.5);
    assert_eq!(clock.advance(Duration::ZERO).steps, 0);
    assert_eq!(clock.advance(Duration::from_millis(5)).steps, 1);

    let mut variable = GameClock::variable(Duration::from_millis(50));
    let frame = variable.advance(Duration::from_secs(2));
    assert_eq!(frame.steps, 1);
    assert_eq!(frame.delta_seconds, 0.05);
    assert_eq!(variable.advance(Duration::ZERO).steps, 0);
}
