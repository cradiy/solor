#[cfg(feature = "network")]
mod buffer;
mod decode;
#[cfg(feature = "network")]
use crate::network::HttpReader;
use anyhow::{Context, Result, ensure};
use decode::DecodedAudio;
use rodio::{DeviceSinkBuilder, MixerDeviceSink, Player, Source, source::EmptyCallback};
use solor_media_core::{
    AudioBackend, AudioSession, MediaSource, PlaybackObserver, PlaybackState, PlaybackTimeline,
    TrackMetadata,
};
use std::{
    fs::File,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use symphonia::core::io::MediaSource as Input;

/// Plays audio on the default output device. Changing speed also changes pitch.
/// Enable `network` for HTTP(S) sources.
#[derive(Default)]
pub struct SystemAudioBackend;

impl AudioBackend for SystemAudioBackend {
    fn supports_url_sources(&self) -> bool {
        cfg!(feature = "network")
    }

    fn open(
        &mut self,
        source: &MediaSource,
        notify: PlaybackObserver,
    ) -> Result<Box<dyn AudioSession>> {
        let mut metadata = TrackMetadata::default();
        let audio = prepare(source, Duration::ZERO, Some(&mut metadata))?;
        let notify: Arc<dyn Fn(PlaybackState) + Send + Sync> = notify.into();
        let errors = notify.clone();
        let mut device = DeviceSinkBuilder::from_default_device()
            .context("find the default audio output")?
            .with_error_callback(move |err| {
                errors(PlaybackState::Failed(format!("audio output: {err}")))
            })
            .open_sink_or_fallback()
            .context("open the audio output")?;
        device.log_on_drop(false);

        let transport = Arc::new(Mutex::new(Transport {
            revision: 0,
            state: PlaybackState::Paused,
        }));
        let (duration, seekable, clock) = (
            audio.samples.total_duration(),
            audio.seekable,
            audio.clock.clone(),
        );
        let player = queue(&device, audio, &transport, 0, &notify);
        notify(PlaybackState::Paused);
        Ok(Box::new(Session {
            source: source.clone(),
            metadata: Arc::new(metadata),
            seekable,
            clock,
            device,
            player,
            transport,
            duration,
            offset: Duration::ZERO,
            notify,
        }))
    }
}

type Notify = Arc<dyn Fn(PlaybackState) + Send + Sync>;

#[cfg(feature = "network")]
impl Input for HttpReader {
    fn is_seekable(&self) -> bool {
        self.is_seekable()
    }
    fn byte_len(&self) -> Option<u64> {
        self.byte_len()
    }
}

#[derive(Clone, Default)]
struct AudioClock(Arc<AtomicU64>);

impl AudioClock {
    fn position(&self) -> Duration {
        Duration::from_secs_f64(f64::from_bits(self.0.load(Ordering::Relaxed)))
    }

    fn publish(&self, seconds: f64) {
        self.0.store(seconds.to_bits(), Ordering::Relaxed);
    }
}

struct Audio {
    samples: Box<dyn Source + Send>,
    seekable: bool,
    clock: AudioClock,
    failure: Arc<Mutex<Option<String>>>,
}

fn prepare(
    source: &MediaSource,
    position: Duration,
    metadata: Option<&mut TrackMetadata>,
) -> Result<Audio> {
    let open_file = |path: &Path| -> Result<(Box<dyn Input>, _)> {
        Ok((
            Box::new(File::open(path).with_context(|| format!("open {}", path.display()))?),
            Arc::<Mutex<Option<String>>>::default(),
        ))
    };
    let (input, failure) = match source {
        MediaSource::File(path) => open_file(path)?,
        MediaSource::Handle(file) => {
            open_file(file.path().context("audio file has no native path")?)?
        }
        #[cfg(feature = "network")]
        MediaSource::Url(request) => {
            let reader = HttpReader::open_request(request).context("open network audio")?;
            let failure = reader.failure.clone();
            (Box::new(reader) as Box<dyn Input>, failure)
        }
        #[cfg(not(feature = "network"))]
        MediaSource::Url(_) => {
            anyhow::bail!("HTTP(S) playback requires the solor-media-backend network feature")
        }
    };
    let seekable = input.is_seekable();
    let decoded = DecodedAudio::open(
        input,
        position,
        failure.clone(),
        metadata,
        !matches!(source, MediaSource::Url(_)),
    )
    .context("decode audio")?;
    let clock = AudioClock::default();
    let samples: Box<dyn Source + Send> = match source {
        #[cfg(feature = "network")]
        MediaSource::Url(_) => Box::new(buffer::BufferedAudio::new(decoded, clock.clone())?),
        _ => {
            let clock = clock.clone();
            Box::new(
                decoded.periodic_access(Duration::from_millis(5), move |source| {
                    clock.publish(source.position_seconds());
                }),
            )
        }
    };
    Ok(Audio {
        samples,
        clock,
        seekable,
        failure,
    })
}

struct Transport {
    revision: u64,
    state: PlaybackState,
}

struct Session {
    metadata: Arc<TrackMetadata>,
    source: MediaSource,
    seekable: bool,
    clock: AudioClock,
    player: Player,
    duration: Option<Duration>,
    offset: Duration,
    device: MixerDeviceSink,
    transport: Arc<Mutex<Transport>>,
    notify: Notify,
}

fn queue(
    device: &MixerDeviceSink,
    audio: Audio,
    transport: &Arc<Mutex<Transport>>,
    revision: u64,
    notify: &Notify,
) -> Player {
    let player = Player::connect_new(device.mixer());
    player.pause();
    player.append(audio.samples);
    let failure = audio.failure;
    let transport = transport.clone();
    let notify = notify.clone();
    player.append(EmptyCallback::new(Box::new(move || {
        let mut transport = transport.lock().unwrap();
        if transport.revision == revision && transport.state != PlaybackState::Ended {
            transport.state = failure
                .lock()
                .unwrap()
                .take()
                .map_or(PlaybackState::Ended, PlaybackState::Failed);
            notify(transport.state.clone());
        }
    })));
    player
}

impl AudioSession for Session {
    fn metadata(&self) -> Option<Arc<TrackMetadata>> {
        Some(self.metadata.clone())
    }

    fn timeline(&self) -> Option<PlaybackTimeline> {
        let state = &self.transport.lock().unwrap().state;
        let position = match state {
            PlaybackState::Ended if self.duration.is_some() => self.duration?,
            PlaybackState::Stopped => Duration::ZERO,
            _ => {
                let position = self.offset.saturating_add(self.clock.position());
                self.duration.map_or(position, |end| position.min(end))
            }
        };
        Some(PlaybackTimeline {
            position,
            seekable: self.seekable,
            duration: self.duration,
        })
    }

    fn playback_rate_range(&self) -> std::ops::RangeInclusive<f64> {
        0.25..=4.0
    }

    fn set_playback_rate(&mut self, rate: f64) -> Result<()> {
        ensure!(
            self.playback_rate_range().contains(&rate),
            "unsupported playback rate {rate}"
        );
        self.player.set_speed(rate as f32);
        Ok(())
    }

    fn set_volume(&mut self, volume: f32) {
        self.player.set_volume(volume);
    }

    fn play(&mut self) -> Result<()> {
        if matches!(
            self.transport.lock().unwrap().state,
            PlaybackState::Ended | PlaybackState::Stopped
        ) {
            self.reset(Duration::ZERO)?;
        }
        let mut transport = self.transport.lock().unwrap();
        self.player.play();
        transport.state = PlaybackState::Playing;
        (self.notify)(PlaybackState::Playing);
        Ok(())
    }

    fn pause(&mut self) -> Result<()> {
        let mut transport = self.transport.lock().unwrap();
        self.player.pause();
        if !matches!(
            transport.state,
            PlaybackState::Ended | PlaybackState::Stopped
        ) {
            transport.state = PlaybackState::Paused;
            (self.notify)(PlaybackState::Paused);
        }
        Ok(())
    }

    fn stop(&mut self) -> Result<()> {
        let mut transport = self.transport.lock().unwrap();
        transport.revision += 1;
        self.player.stop();
        transport.state = PlaybackState::Stopped;
        (self.notify)(PlaybackState::Stopped);
        Ok(())
    }

    fn seek(&mut self, position: Duration) -> Result<()> {
        if !position.is_zero() && self.duration.is_some_and(|end| position >= end) {
            let mut transport = self.transport.lock().unwrap();
            transport.revision += 1;
            self.player.stop();
            transport.state = PlaybackState::Ended;
            (self.notify)(PlaybackState::Ended);
            return Ok(());
        }
        self.reset(position)
    }
}

impl Session {
    fn reset(&mut self, position: Duration) -> Result<()> {
        let audio = prepare(&self.source, position, None)?;
        let duration = audio.samples.total_duration();
        let (revision, playing) = {
            let mut transport = self.transport.lock().unwrap();
            transport.revision += 1;
            let playing = transport.state == PlaybackState::Playing;
            if matches!(
                transport.state,
                PlaybackState::Ended | PlaybackState::Stopped
            ) {
                transport.state = PlaybackState::Paused;
                (self.notify)(PlaybackState::Paused);
            }
            (transport.revision, playing)
        };
        self.duration = duration;
        self.clock = audio.clock.clone();
        self.seekable = audio.seekable;
        let volume = self.player.volume();
        let speed = self.player.speed();
        self.offset = position;
        self.player.stop();
        self.player = queue(&self.device, audio, &self.transport, revision, &self.notify);
        self.player.set_volume(volume);
        self.player.set_speed(speed);
        if playing {
            self.player.play();
        }
        Ok(())
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.transport.lock().unwrap().revision += 1;
    }
}
