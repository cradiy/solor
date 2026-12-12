use super::*;
use solor_media_core::{MediaSource, TrackMetadata, TransportCapabilities};
use std::{path::PathBuf, sync::Arc, time::Duration};

fn sample_playback() -> Playback {
    Playback {
        capabilities: TransportCapabilities {
            play: true,
            pause: true,
            stop: true,
            seek: true,
            volume: true,
            next: true,
            previous: false,
        },
        source: Some(Arc::new(MediaSource::File(PathBuf::from("/tmp/song.flac")))),
        rate: 1.25,
        rate_range: 0.5..=2.0,
        volume: 0.8,
        muted: false,
        metadata: Arc::new(TrackMetadata {
            title: Some("Midnight City".into()),
            album: Some("Hurry Up".into()),
            artists: vec!["Artist A".into(), "Artist B".into()],
            cover: None,
        }),
        artwork: MediaArtwork::Automatic,
        timeline: Some(PlaybackTimeline {
            position: Duration::from_secs(12),
            seekable: true,
            duration: Some(Duration::from_secs(180)),
        }),
        timeline_revision: 1,
        state: PlaybackState::Playing,
    }
}

#[test]
fn build_now_playing_plan_maps_metadata_state_rates_and_live_streams() {
    let playing = sample_playback();
    let plan = build_now_playing_plan("Solor Player", &playing, playing.timeline);
    assert_eq!(plan.title, "Midnight City");
    assert_eq!(plan.album.as_deref(), Some("Hurry Up"));
    assert_eq!(plan.artist.as_deref(), Some("Artist A, Artist B"));
    assert_eq!(plan.playback_state, MP_STATE_PLAYING);
    assert_eq!(plan.playback_rate, 1.25);
    assert_eq!(plan.default_rate, 1.25);
    assert_eq!(plan.elapsed_secs, Some(12.0));
    assert_eq!(plan.duration_secs, Some(180.0));
    assert!(!plan.is_live_stream);
    assert_eq!(plan.supported_rates, vec![0.5, 0.75, 1.0, 1.25, 1.5, 2.0]);
    assert!(plan.enable_play);
    assert!(plan.enable_pause);
    assert!(plan.enable_toggle);
    assert!(plan.enable_stop);
    assert!(plan.enable_next);
    assert!(!plan.enable_previous);
    assert!(plan.enable_seek);
    assert!(plan.enable_rate);

    // Paused forces effective playback rate to 0.0 while keeping default_rate.
    let mut paused = playing.clone();
    paused.state = PlaybackState::Paused;
    let paused_plan = build_now_playing_plan("Solor Player", &paused, paused.timeline);
    assert_eq!(paused_plan.playback_state, MP_STATE_PAUSED);
    assert_eq!(paused_plan.playback_rate, 0.0);
    assert_eq!(paused_plan.default_rate, 1.25);

    // Title falls back from TrackMetadata -> MediaSource::display_name -> session_name.
    let mut source_fallback = playing.clone();
    source_fallback.metadata = Arc::new(TrackMetadata::default());
    let src_plan = build_now_playing_plan("Solor Player", &source_fallback, None);
    assert_eq!(src_plan.title, "song.flac");
    assert_eq!(src_plan.artist, None);

    source_fallback.source = None;
    source_fallback.state = PlaybackState::Stopped;
    source_fallback.rate_range = 1.0..=1.0;
    let session_plan = build_now_playing_plan("Solor Player", &source_fallback, None);
    assert_eq!(session_plan.title, "Solor Player");
    assert_eq!(session_plan.playback_state, MP_STATE_STOPPED);
    assert!(!session_plan.enable_rate);
    assert_eq!(session_plan.supported_rates, vec![1.0]);

    // Live stream (duration: None) enables live flag and suppresses scrubbing.
    let live_tl = Some(PlaybackTimeline {
        position: Duration::from_secs(5),
        seekable: true,
        duration: None,
    });
    let live_plan = build_now_playing_plan("Solor Player", &playing, live_tl);
    assert!(live_plan.is_live_stream);
    assert!(!live_plan.enable_seek);
}

#[test]
fn resolve_remote_command_enforces_capabilities_clamping_and_rate_bounds() {
    let mut snapshot = sample_playback();

    assert!(matches!(
        resolve_remote_command(IncomingRemoteCommand::Play, &snapshot),
        Some(MediaCommand::Play)
    ));
    assert!(matches!(
        resolve_remote_command(IncomingRemoteCommand::Toggle, &snapshot),
        Some(MediaCommand::Toggle)
    ));
    assert!(matches!(
        resolve_remote_command(IncomingRemoteCommand::Next, &snapshot),
        Some(MediaCommand::Next)
    ));
    assert!(resolve_remote_command(IncomingRemoteCommand::Previous, &snapshot).is_none());

    // Toggle checks pause while Playing and play while Paused.
    snapshot.capabilities.pause = false;
    assert!(resolve_remote_command(IncomingRemoteCommand::Toggle, &snapshot).is_none());
    snapshot.state = PlaybackState::Paused;
    assert!(matches!(
        resolve_remote_command(IncomingRemoteCommand::Toggle, &snapshot),
        Some(MediaCommand::Toggle)
    ));

    // Seek clamps to known duration and rejects non-seekable timelines.
    match resolve_remote_command(
        IncomingRemoteCommand::Seek(Duration::from_secs(999)),
        &snapshot,
    ) {
        Some(MediaCommand::Seek(src, pos)) => {
            assert!(Arc::ptr_eq(&src, snapshot.source.as_ref().unwrap()));
            assert_eq!(pos, Duration::from_secs(180));
        }
        _ => panic!("expected Seek command"),
    }

    snapshot.timeline = Some(PlaybackTimeline {
        position: Duration::from_secs(10),
        seekable: false,
        duration: Some(Duration::from_secs(180)),
    });
    assert!(
        resolve_remote_command(
            IncomingRemoteCommand::Seek(Duration::from_secs(50)),
            &snapshot,
        )
        .is_none()
    );

    // Rate enforces rate_range and finite positive values.
    assert!(matches!(
        resolve_remote_command(IncomingRemoteCommand::Rate(1.5), &snapshot),
        Some(MediaCommand::Rate(r)) if (r - 1.5).abs() < f64::EPSILON
    ));
    assert!(resolve_remote_command(IncomingRemoteCommand::Rate(3.0), &snapshot).is_none());
    assert!(resolve_remote_command(IncomingRemoteCommand::Rate(0.0), &snapshot).is_none());
    assert!(resolve_remote_command(IncomingRemoteCommand::Rate(f64::NAN), &snapshot).is_none());
}
