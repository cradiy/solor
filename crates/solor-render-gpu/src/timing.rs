use crate::Renderer;
use anyhow::{Context, Result, ensure};
use futures_channel::oneshot;
use solor::ViewFrame;
use std::{sync::Arc, time::Duration};
use wgpu::{BufferUsages, CommandEncoder, Device, Features};

/// GPU timestamps around one renderer submission, excluding presentation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GpuTiming {
    /// Matches the mounted window's frame sequence. Standalone frames have no sequence.
    pub sequence: Option<u64>,
    /// Elapsed GPU time. Browser timestamp precision can round short intervals to zero.
    pub elapsed: Duration,
}

type Sender = oneshot::Sender<Result<GpuTiming>>;
pub(super) type Request = oneshot::Receiver<Result<GpuTiming>>;

pub(super) struct Timer {
    queries: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    readback: wgpu::Buffer,
    pending: Option<Sender>,
    busy: Arc<()>,
    encoder_timestamps: bool,
}

pub(super) struct Sample {
    send: Sender,
    sequence: Option<u64>,
}

pub(super) async fn receive(request: Result<Request>) -> Result<GpuTiming> {
    request?.await.context("GPU measurement interrupted")?
}

impl Renderer {
    /// Measures the next draw or capture submitted by this renderer. Request before
    /// rendering and await afterwards. Only one sample may be outstanding per renderer.
    pub fn measure_gpu_frame(&mut self) -> impl Future<Output = Result<GpuTiming>> + use<> {
        receive(self.request_timing())
    }

    pub(super) fn request_timing(&mut self) -> Result<Request> {
        ensure!(
            self.device.features().contains(Features::TIMESTAMP_QUERY),
            "GPU timing requires TIMESTAMP_QUERY on the device"
        );
        let timer = self
            .timer
            .get_or_insert_with(|| Box::new(Timer::new(&self.device)));
        ensure!(
            timer.pending.as_ref().is_none_or(Sender::is_canceled)
                && Arc::strong_count(&timer.busy) == 1,
            "a GPU measurement is already pending"
        );
        let (tx, rx) = oneshot::channel();
        timer.pending = Some(tx);
        Ok(rx)
    }

    pub(super) fn finish_timing(&self, encoder: &mut CommandEncoder, sample: Option<Sample>) {
        if let (Some(timer), Some(sample)) = (&self.timer, sample) {
            timer.finish(encoder, sample, self.queue.get_timestamp_period());
        }
    }

    pub(super) fn has_pending_timing(&self) -> bool {
        self.timer
            .as_ref()
            .and_then(|timer| timer.pending.as_ref())
            .is_some_and(|pending| !pending.is_canceled())
    }

    pub(super) fn begin_timing(
        &mut self,
        encoder: &mut CommandEncoder,
        frame: &ViewFrame,
    ) -> Option<Sample> {
        let timer = self.timer.as_mut()?;
        let send = timer.pending.take().filter(|s| !s.is_canceled())?;
        timer.mark(encoder, 0);
        Some(Sample {
            send,
            sequence: frame.sequence(),
        })
    }
}

impl Timer {
    fn new(device: &Device) -> Self {
        let buffer = |usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Solor frame timestamps"),
                size: 2 * wgpu::QUERY_SIZE as u64,
                usage,
                mapped_at_creation: false,
            })
        };
        Self {
            queries: device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("Solor frame timestamps"),
                ty: wgpu::QueryType::Timestamp,
                count: 2,
            }),
            resolve: buffer(BufferUsages::QUERY_RESOLVE | BufferUsages::COPY_SRC),
            readback: buffer(BufferUsages::MAP_READ | BufferUsages::COPY_DST),
            pending: None,
            busy: Arc::new(()),
            encoder_timestamps: device
                .features()
                .contains(Features::TIMESTAMP_QUERY_INSIDE_ENCODERS),
        }
    }

    fn mark(&self, encoder: &mut CommandEncoder, index: u32) {
        if self.encoder_timestamps {
            encoder.write_timestamp(&self.queries, index);
        } else {
            // WebGPU exposes timestamps only at pass boundaries.
            encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("Solor frame boundary"),
                timestamp_writes: Some(wgpu::ComputePassTimestampWrites {
                    query_set: &self.queries,
                    beginning_of_pass_write_index: (index == 1).then_some(index),
                    end_of_pass_write_index: (index == 0).then_some(index),
                }),
            });
        }
    }

    pub(super) fn finish(&self, encoder: &mut CommandEncoder, sample: Sample, period: f32) {
        self.mark(encoder, 1);
        encoder.resolve_query_set(&self.queries, 0..2, &self.resolve, 0);
        encoder.copy_buffer_to_buffer(&self.resolve, 0, &self.readback, 0, self.readback.size());
        let buffer = self.readback.clone();
        let busy = self.busy.clone();
        encoder.map_buffer_on_submit(&self.readback, wgpu::MapMode::Read, .., move |mapped| {
            let result = mapped.map_err(anyhow::Error::from).and_then(|()| {
                let values = buffer
                    .slice(..)
                    .get_mapped_range()
                    .map(|view| bytemuck::pod_read_unaligned::<[u64; 2]>(&view));
                buffer.unmap();
                let [start, end] = values?;
                let ticks = end
                    .checked_sub(start)
                    .context("GPU timestamps out of order")?;
                Ok(GpuTiming {
                    sequence: sample.sequence,
                    elapsed: Duration::try_from_secs_f64(ticks as f64 * f64::from(period) * 1e-9)?,
                })
            });
            drop(busy);
            let _ = sample.send.send(result);
        });
    }
}
