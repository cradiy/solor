use super::*;
use gst::ClockTime;
use std::time::Duration;

#[test]
fn subtitle_crossing_a_seek_uses_the_visible_interval_on_the_media_timeline() -> anyhow::Result<()>
{
    gst::init()?;
    let mut segment = gst::FormattedSegment::<ClockTime>::new();
    segment.set_start(ClockTime::from_seconds(10));
    segment.set_time(ClockTime::from_seconds(2));
    segment.set_rate(2.0);

    let mut buffer = gst::Buffer::from_slice(b"caption");
    buffer.make_mut().set_pts(ClockTime::from_seconds(9));
    buffer.make_mut().set_duration(ClockTime::from_seconds(3));
    let caps = gst::Caps::builder("text/x-raw")
        .field("format", "utf8")
        .build();
    let sample = gst::Sample::builder()
        .buffer(&buffer)
        .caps(&caps)
        .segment(&segment)
        .build();
    let cue = cue(&sample).expect("subtitle overlaps the new segment");
    assert_eq!(
        (cue.start, cue.end),
        (Duration::from_secs(2), Some(Duration::from_secs(4)))
    );
    Ok(())
}
