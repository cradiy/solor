use super::{Duration, FrameClock, FramePacer, FramePacing, Instant};

#[test]
fn irregular_callbacks_follow_refreshes_and_clock_changes_remain_monotonic() {
    let mut clock = FrameClock {
        refresh: Some((2_000_000, 8_000_000)),
        ..Default::default()
    };
    let ms = Duration::from_millis;
    assert_eq!(clock.sample(ms(7)), ms(10));
    assert_eq!(clock.sample(ms(9)), ms(18));
    assert_eq!(clock.sample(ms(32)), ms(34));

    clock.refresh = None;
    assert_eq!(clock.sample(ms(33)), ms(34));
    assert_eq!(clock.sample(ms(39)), ms(39));
    clock.refresh = Some((40_000_000, 16_000_000));
    assert_eq!(clock.sample(ms(45)), ms(56));
}

#[test]
fn limited_frames_coalesce_input_and_resume_from_the_actual_start_after_a_stall() {
    let mut pacer = FramePacer::new(FramePacing::Limit(200));
    let start = Instant::now();
    let ms = Duration::from_millis;
    pacer.submitted(start, true);
    assert_eq!(pacer.deadline(Some(start + ms(1))), Some(start + ms(5)));
    assert_eq!(pacer.deadline(None), Some(start + ms(5)));
    let late = start + ms(42);
    pacer.submitted(late, false);
    assert_eq!(pacer.deadline(None), None);
    assert_eq!(pacer.deadline(Some(late)), Some(late + ms(5)));
    assert_eq!(pacer.deadline(Some(late + ms(30))), Some(late + ms(30)));
}
