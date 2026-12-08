use anyhow::{Context, Result};
use rodio::{ChannelCount, SampleRate, Source};
use solor_media_core::TrackMetadata;
use solor_media_core::metadata as audio_metadata;
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
use symphonia::core::{
    codecs::audio::AudioDecoder,
    common::Limit,
    errors::Error,
    formats::{FormatReader, SeekMode, SeekTo, TrackType},
    io::{MediaSource, MediaSourceStream},
    meta::MetadataOptions,
    units::{Time, TimeBase, Timestamp},
};

struct Packets {
    format: Box<dyn FormatReader>,
    codec: Box<dyn AudioDecoder>,
    track: u32,
    time_base: Option<TimeBase>,
}

struct Span {
    cursor: usize,
    rate: SampleRate,
    channels: ChannelCount,
}

pub(super) struct DecodedAudio {
    span_start_seconds: f64,
    packets: Packets,
    samples: Vec<f32>,
    span: Span,
    duration: Option<Duration>,
    failure: Arc<Mutex<Option<String>>>,
}

impl DecodedAudio {
    pub fn position_seconds(&self) -> f64 {
        self.span_start_seconds + self.span.consumed_seconds()
    }

    pub fn open(
        input: Box<dyn MediaSource>,
        position: Duration,
        failure: Arc<Mutex<Option<String>>>,
        tags: Option<&mut TrackMetadata>,
        local_file: bool,
    ) -> Result<Self> {
        let stream = MediaSourceStream::new(input, Default::default());
        let probe = if local_file {
            &*audio_metadata::PROBE
        } else {
            symphonia::default::get_probe()
        };
        let mut format = probe
            .probe(
                &Default::default(),
                stream,
                Default::default(),
                MetadataOptions::default().limit_visual_bytes(Limit::Maximum(
                    if local_file && tags.is_some() {
                        audio_metadata::MAX_COVER_BYTES
                    } else {
                        0
                    },
                )),
            )
            .context("detect audio format")?;
        let track = format
            .default_track(TrackType::Audio)
            .context("no audio track")?;
        let params = track
            .codec_params
            .as_ref()
            .and_then(|p| p.audio())
            .context("missing audio codec parameters")?;
        let codec =
            symphonia::default::get_codecs().make_audio_decoder(params, &Default::default())?;
        let time_base = track.time_base;
        let duration = track
            .duration
            .zip(time_base)
            .and_then(|(length, base)| base.calc_duration(length))
            .and_then(|time| Duration::try_from_secs_f64(time.as_secs_f64()).ok());
        let id = track.id;
        let target = if position.is_zero() {
            None
        } else {
            let base = time_base.context("missing audio time base")?;
            let time = Time::try_new(position.as_secs().try_into()?, position.subsec_nanos())
                .context("invalid seek time")?;
            let delta = base
                .calc_timestamp(time)
                .context("seek time exceeds track range")?;
            let ts = track
                .start_ts
                .checked_add(delta.abs_delta(Timestamp::new(0)))
                .context("seek exceeds track range")?;
            format.seek(SeekMode::Accurate, SeekTo::Timestamp { ts, track_id: id })?;
            Some(ts)
        };
        if let Some(tags) = tags {
            audio_metadata::read(format.metadata(), Some(id), tags);
        }
        let mut packets = Packets {
            format,
            codec,
            track: id,
            time_base,
        };
        let mut samples = Vec::new();
        let span = packets
            .next_span(&mut samples, target)?
            .context("no audio samples at this position")?;
        Ok(Self {
            span_start_seconds: -span.consumed_seconds(),
            packets,
            samples,
            span,
            duration,
            failure,
        })
    }
}

impl Span {
    fn consumed_seconds(&self) -> f64 {
        self.cursor as f64 / f64::from(self.channels.get()) / f64::from(self.rate.get())
    }
}

impl Packets {
    fn next_span(
        &mut self,
        samples: &mut Vec<f32>,
        target: Option<Timestamp>,
    ) -> Result<Option<Span>> {
        while let Some(packet) = self.format.next_packet()? {
            if packet.track_id != self.track {
                continue;
            }
            let audio = match self.codec.decode(&packet) {
                Ok(audio) => audio,
                Err(Error::DecodeError(_)) => continue,
                Err(error) => return Err(error.into()),
            };
            let channels = ChannelCount::new(audio.spec().channels().count().try_into()?)
                .context("empty channel layout")?;
            let rate = SampleRate::new(audio.spec().rate()).context("zero sample rate")?;
            let count = audio.samples_interleaved();
            // Accurate container seeks may land on an earlier packet. Decode the preroll
            // for codec state and start output at the requested frame within the packet.
            let mut cursor = 0;
            if let Some((target, base)) = target.zip(self.time_base)
                && target > packet.pts
            {
                let ticks = u128::from(target.abs_delta(packet.pts).get());
                let frames = ticks * u128::from(base.numer.get()) * u128::from(rate.get())
                    / u128::from(base.denom.get());
                if frames >= (count / usize::from(channels.get())) as u128 {
                    continue;
                }
                cursor = frames as usize * usize::from(channels.get());
            }
            if count == 0 {
                continue;
            }
            samples.resize(count, 0.);
            audio.copy_to_slice_interleaved(samples);
            return Ok(Some(Span {
                cursor,
                rate,
                channels,
            }));
        }
        Ok(None)
    }
}

impl Iterator for DecodedAudio {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        let sample = *self.samples.get(self.span.cursor)?;
        self.span.cursor += 1;
        if self.span.cursor == self.samples.len() {
            match self.packets.next_span(&mut self.samples, None) {
                Ok(Some(span)) => {
                    self.span_start_seconds = self.position_seconds();
                    self.span = span;
                }
                Ok(None) => (),
                Err(error) => *self.failure.lock().unwrap() = Some(error.to_string()),
            }
        }
        Some(sample)
    }
}

impl Source for DecodedAudio {
    fn current_span_len(&self) -> Option<usize> {
        Some(self.samples.len() - self.span.cursor)
    }
    fn channels(&self) -> ChannelCount {
        self.span.channels
    }
    fn sample_rate(&self) -> SampleRate {
        self.span.rate
    }
    fn total_duration(&self) -> Option<Duration> {
        self.duration
    }
}
