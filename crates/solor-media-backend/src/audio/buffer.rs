use rodio::{ChannelCount, SampleRate, Source, source::UniformSourceIterator};
use std::{
    io,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, TryRecvError},
    },
    thread,
    time::Duration,
};

#[derive(Clone)]
pub(super) struct AudioClock {
    samples: Arc<AtomicU64>,
    samples_per_second: f64,
}

impl AudioClock {
    pub fn position(&self) -> Duration {
        Duration::from_secs_f64(
            self.samples.load(Ordering::Relaxed) as f64 / self.samples_per_second,
        )
    }
}

pub(super) struct BufferedAudio {
    blocks: Receiver<Vec<f32>>,
    current: std::vec::IntoIter<f32>,
    clock: AudioClock,
    played: u64,
    silence: u16,
    channels: ChannelCount,
    rate: SampleRate,
    duration: Option<Duration>,
}

impl BufferedAudio {
    pub fn new(source: impl Source + Send + 'static) -> io::Result<(Self, AudioClock)> {
        let (channels, rate, duration) = (
            source.channels(),
            source.sample_rate(),
            source.total_duration(),
        );
        let mut source = UniformSourceIterator::new(source, channels, rate);
        let block = 1024 * usize::from(channels.get());
        let (send, blocks) = mpsc::sync_channel(4);
        thread::Builder::new()
            .name("solor-audio-stream".into())
            .spawn(move || {
                loop {
                    let samples: Vec<_> = source.by_ref().take(block).collect();
                    if samples.is_empty() || send.send(samples).is_err() {
                        break;
                    }
                }
            })?;
        let clock = AudioClock {
            samples: Default::default(),
            samples_per_second: f64::from(rate.get()) * f64::from(channels.get()),
        };
        Ok((
            Self {
                blocks,
                current: Vec::new().into_iter(),
                clock: clock.clone(),
                played: 0,
                silence: 0,
                channels,
                rate,
                duration,
            },
            clock,
        ))
    }
}

impl Iterator for BufferedAudio {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        if let Some(sample) = self.current.next() {
            self.played += 1;
            return Some(sample);
        }
        if self.silence > 0 {
            self.silence -= 1;
            return Some(0.);
        }
        self.clock.samples.store(self.played, Ordering::Relaxed);
        match self.blocks.try_recv() {
            Ok(block) => {
                self.current = block.into_iter();
                self.next()
            }
            Err(TryRecvError::Disconnected) => None,
            Err(TryRecvError::Empty) => {
                self.silence = self.channels.get() - 1;
                Some(0.)
            }
        }
    }
}

impl Source for BufferedAudio {
    fn current_span_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> ChannelCount {
        self.channels
    }
    fn sample_rate(&self) -> SampleRate {
        self.rate
    }
    fn total_duration(&self) -> Option<Duration> {
        self.duration
    }
}
