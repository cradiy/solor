use super::{Audio, AudioClock, DecodedAudio};
use crate::network::HttpReader;
use anyhow::{Context, Result};
use rodio::{ChannelCount, SampleRate, Source, source::UniformSourceIterator};
use solor_media_core::{MediaOpenCancellation, MediaRequest, TrackMetadata};
use std::{
    sync::Arc,
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
    time::Duration,
};

const BLOCK_FRAMES: usize = 1024;

pub(super) struct Stream(ureq::Agent);

impl Drop for Stream {
    fn drop(&mut self) {
        self.0.clone().shutdown();
    }
}

struct BufferedAudio {
    blocks: Receiver<Vec<f32>>,
    current: std::vec::IntoIter<f32>,
    clock: AudioClock,
    played: u64,
    silence: u16,
    channels: ChannelCount,
    rate: SampleRate,
    duration: Option<Duration>,
}

pub(super) fn open(
    request: MediaRequest,
    position: Duration,
    metadata: Option<&mut TrackMetadata>,
    cancel: &Arc<MediaOpenCancellation>,
) -> Result<Audio> {
    let stream = Stream(HttpReader::agent());
    let interrupt = stream.0.clone();
    let (send, ready) = mpsc::channel();
    let send = Arc::new(send);
    let wake = Arc::downgrade(&send);
    cancel.on_cancel(move || {
        if let Some(wake) = wake.upgrade() {
            let _ = wake.send(Err(anyhow::anyhow!("audio open cancelled")));
        }
        interrupt.shutdown();
    });
    let collect = metadata.is_some();
    let cancel = cancel.clone();
    thread::Builder::new()
        .name("solor-audio-stream".into())
        .spawn(move || {
            let mut tags = TrackMetadata::default();
            let result = prepare(
                request,
                stream,
                position,
                collect.then_some(&mut tags),
                &cancel,
            );
            let (audio, decoded, blocks) = match result {
                Ok(parts) => parts,
                Err(error) => {
                    let _ = send.send(Err(error));
                    return;
                }
            };
            let channels = decoded.channels();
            let rate = decoded.sample_rate();
            if send.send(Ok((audio, tags))).is_err() {
                return;
            }
            drop(send);
            let mut source = UniformSourceIterator::new(decoded, channels, rate);
            let block = BLOCK_FRAMES * usize::from(channels.get());
            while !cancel.is_cancelled() {
                let samples: Vec<_> = source.by_ref().take(block).collect();
                if samples.is_empty() || blocks.send(samples).is_err() {
                    break;
                }
            }
        })?;
    let (audio, tags) = ready.recv()??;
    if let Some(metadata) = metadata {
        *metadata = tags;
    }
    Ok(audio)
}

fn prepare(
    request: MediaRequest,
    stream: Stream,
    position: Duration,
    metadata: Option<&mut TrackMetadata>,
    cancel: &Arc<MediaOpenCancellation>,
) -> Result<(Audio, DecodedAudio, mpsc::SyncSender<Vec<f32>>)> {
    anyhow::ensure!(!cancel.is_cancelled(), "audio open cancelled");
    let mut reader =
        HttpReader::open_with_agent(&request, stream.0.clone()).context("open network audio")?;
    anyhow::ensure!(!cancel.is_cancelled(), "audio open cancelled");
    reader.cancel = Some(cancel.clone());
    let failure = reader.failure.clone();
    let seekable = reader.is_seekable();
    let decoded = DecodedAudio::open(Box::new(reader), position, failure.clone(), metadata, false)
        .context("decode audio")?;
    let (send, blocks) = mpsc::sync_channel(4);
    let clock = AudioClock::default();
    let samples = Box::new(BufferedAudio {
        blocks,
        current: Vec::new().into_iter(),
        clock: clock.clone(),
        played: 0,
        silence: 0,
        channels: decoded.channels(),
        rate: decoded.sample_rate(),
        duration: decoded.total_duration(),
    });
    Ok((
        Audio {
            stream: Some(stream),
            samples,
            clock,
            seekable,
            failure,
        },
        decoded,
        send,
    ))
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
