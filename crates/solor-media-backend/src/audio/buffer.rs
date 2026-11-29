use super::AudioClock;
use rodio::{ChannelCount, SampleRate, Source, source::UniformSourceIterator};
use std::{
    io,
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
    time::Duration,
};

const BLOCK_FRAMES: usize = 1024;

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
    pub fn new(source: impl Source + Send + 'static, clock: AudioClock) -> io::Result<Self> {
        let (channels, rate, duration) = (
            source.channels(),
            source.sample_rate(),
            source.total_duration(),
        );
        let mut source = UniformSourceIterator::new(source, channels, rate);
        let block = BLOCK_FRAMES * usize::from(channels.get());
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
        Ok(Self {
            blocks,
            current: Vec::new().into_iter(),
            clock,
            played: 0,
            silence: 0,
            channels,
            rate,
            duration,
        })
    }
}

impl Iterator for BufferedAudio {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        if let Some(sample) = self.current.next() {
            self.played += 1;
            if self.current.len() == 0 {
                self.clock.publish(
                    self.played as f64
                        / f64::from(self.rate.get())
                        / f64::from(self.channels.get()),
                );
            }
            return Some(sample);
        }
        if self.silence > 0 {
            self.silence -= 1;
            return Some(0.);
        }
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
        Some(BLOCK_FRAMES * usize::from(self.channels.get()))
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
