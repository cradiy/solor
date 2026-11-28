use anyhow::{Context, Result};
use rodio::{Decoder, DeviceSinkBuilder, MixerDeviceSink, Player, Source, source::EmptyCallback};
use solor_media_core::{
    MediaBackend, PlaybackObserver, PlaybackSession, PlaybackState, PlaybackTimeline,
};
use std::{
    fs::File,
    io::BufReader,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

/// Decodes local audio with Symphonia and plays it on the default audio device.
#[derive(Default)]
pub struct SystemBackend;

impl MediaBackend for SystemBackend {
    fn open_audio(
        &mut self,
        path: &Path,
        notify: PlaybackObserver,
    ) -> Result<Box<dyn PlaybackSession>> {
        let decoder = decode(path)?;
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
        let duration = decoder.total_duration();
        let player = queue(&device, decoder, &transport, 0, &notify);
        notify(PlaybackState::Paused);
        Ok(Box::new(Session {
            path: path.into(),
            device,
            player,
            transport,
            duration,
            offset: Duration::ZERO,
            notify,
        }))
    }
}

type AudioFile = Decoder<BufReader<File>>;
type Notify = Arc<dyn Fn(PlaybackState) + Send + Sync>;

fn decode(path: &Path) -> Result<AudioFile> {
    let file = File::open(path).with_context(|| format!("open {}", path.display()))?;
    Decoder::try_from(file).with_context(|| format!("decode {}", path.display()))
}

struct Transport {
    revision: u64,
    state: PlaybackState,
}

struct Session {
    path: PathBuf,
    player: Player,
    duration: Option<Duration>,
    offset: Duration,
    device: MixerDeviceSink,
    transport: Arc<Mutex<Transport>>,
    notify: Notify,
}

fn queue(
    device: &MixerDeviceSink,
    decoder: AudioFile,
    transport: &Arc<Mutex<Transport>>,
    revision: u64,
    notify: &Notify,
) -> Player {
    let player = Player::connect_new(device.mixer());
    player.pause();
    player.append(decoder);
    let transport = transport.clone();
    let notify = notify.clone();
    player.append(EmptyCallback::new(Box::new(move || {
        let mut transport = transport.lock().unwrap();
        if transport.revision == revision && transport.state != PlaybackState::Ended {
            transport.state = PlaybackState::Ended;
            notify(PlaybackState::Ended);
        }
    })));
    player
}

impl PlaybackSession for Session {
    fn timeline(&self) -> Option<PlaybackTimeline> {
        let state = &self.transport.lock().unwrap().state;
        let position = match state {
            PlaybackState::Ended => self.duration?,
            PlaybackState::Stopped => Duration::ZERO,
            _ => {
                let position = self.offset.saturating_add(self.player.get_pos());
                self.duration.map_or(position, |end| position.min(end))
            }
        };
        Some(PlaybackTimeline {
            position,
            seekable: true,
            duration: self.duration,
        })
    }

    fn play(&mut self) -> Result<()> {
        if self.transport.lock().unwrap().state == PlaybackState::Ended {
            self.seek(Duration::ZERO)?;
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
        self.reset(Duration::ZERO, true)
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
        self.reset(position, false)
    }
}

impl Session {
    fn reset(&mut self, position: Duration, stop: bool) -> Result<()> {
        let mut decoder = decode(&self.path)?;
        let duration = decoder.total_duration();
        let position = duration.map_or(position, |end| position.min(end));
        if !position.is_zero() {
            decoder.try_seek(position).context("seek audio file")?;
        }
        let (revision, playing) = {
            let mut transport = self.transport.lock().unwrap();
            transport.revision += 1;
            let playing = !stop && transport.state == PlaybackState::Playing;
            if stop {
                transport.state = PlaybackState::Stopped;
                (self.notify)(PlaybackState::Stopped);
            } else if matches!(
                transport.state,
                PlaybackState::Ended | PlaybackState::Stopped
            ) {
                transport.state = PlaybackState::Paused;
                (self.notify)(PlaybackState::Paused);
            }
            (transport.revision, playing)
        };
        self.duration = duration;
        self.offset = position;
        self.player.stop();
        self.player = queue(
            &self.device,
            decoder,
            &self.transport,
            revision,
            &self.notify,
        );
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
