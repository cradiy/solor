#![allow(unsafe_code)]

mod audio;
mod dx12;
#[cfg(feature = "network")]
mod stream;
mod subtitles;
pub(super) use subtitles::SubtitleEvent;
use subtitles::Subtitles;

use super::{Completion, Events, GpuOutput, GpuUnavailable, Message, Source};
use anyhow::{Context, Result, ensure};
use solor_media_core::{SeekMode, VideoEvent, VideoFrame, VideoObserver};
use std::time::Duration;
use windows::{
    Win32::{
        Foundation::{RECT, S_FALSE},
        Graphics::{
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            Imaging::{
                CLSID_WICImagingFactory, GUID_WICPixelFormat32bppBGRA, IWICBitmap,
                IWICImagingFactory, WICBitmapCacheOnLoad,
            },
        },
        Media::MediaFoundation::*,
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
            CoUninitialize,
        },
    },
    core::{BSTR, Interface, implement},
};

#[implement(IMFMediaEngineNotify)]
struct Notify(Events);

impl IMFMediaEngineNotify_Impl for Notify_Impl {
    fn EventNotify(&self, event: u32, code: usize, detail: u32) -> windows::core::Result<()> {
        let event = MF_MEDIA_ENGINE_EVENT(event as i32);
        let message = match event {
            MF_MEDIA_ENGINE_EVENT_FIRSTFRAMEREADY => Message::Complete(Completion::Ready),
            MF_MEDIA_ENGINE_EVENT_LOADEDDATA => Message::Loaded,
            MF_MEDIA_ENGINE_EVENT_SEEKED => Message::Complete(Completion::Seeked),
            MF_MEDIA_ENGINE_EVENT_FRAMESTEPCOMPLETED => Message::Complete(Completion::Stepped),
            MF_MEDIA_ENGINE_EVENT_BUFFERINGSTARTED | MF_MEDIA_ENGINE_EVENT_WAITING => {
                Message::Buffering(true)
            }
            MF_MEDIA_ENGINE_EVENT_BUFFERINGENDED
            | MF_MEDIA_ENGINE_EVENT_CANPLAY
            | MF_MEDIA_ENGINE_EVENT_PLAYING => Message::Buffering(false),
            MF_MEDIA_ENGINE_EVENT_STALLED => Message::Stalled,
            MF_MEDIA_ENGINE_EVENT_PROGRESS => Message::Progress,
            MF_MEDIA_ENGINE_EVENT_ENDED => Message::Ended,
            MF_MEDIA_ENGINE_EVENT_TIMEUPDATE => Message::TimeUpdate,
            MF_MEDIA_ENGINE_EVENT_DURATIONCHANGE
            | MF_MEDIA_ENGINE_EVENT_LOADEDMETADATA
            | MF_MEDIA_ENGINE_EVENT_TRACKSCHANGE
            | MF_MEDIA_ENGINE_EVENT_DOWNLOADCOMPLETE => Message::TimelineChanged,
            MF_MEDIA_ENGINE_EVENT_ERROR => Message::Error(anyhow::anyhow!(
                "Media Foundation error {code} ({detail:#010x})"
            )),
            _ => return Ok(()),
        };
        let _ = self.0.send(message);
        Ok(())
    }
}

struct Runtime;

impl Runtime {
    fn start() -> Result<Self> {
        // SAFETY: The playback thread owns this COM apartment and balances both initializations.
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            if let Err(error) = MFStartup(MF_VERSION, MFSTARTUP_FULL) {
                CoUninitialize();
                return Err(error.into());
            }
        }
        Ok(Self)
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        // SAFETY: Runtime is the last Engine field dropped, on the creating thread.
        unsafe {
            let _ = MFShutdown();
            CoUninitialize();
        }
    }
}

pub(super) struct Engine {
    media: IMFMediaEngine,
    gpu: Option<dx12::Transfer>,
    bitmap: Option<(u32, u32, IWICBitmap)>,
    pub(super) source: Source,
    #[cfg(feature = "network")]
    reads: Option<std::sync::Arc<stream::Reads>>,
    pub(super) subtitles: Option<Subtitles>,
    _runtime: Runtime,
}

impl Engine {
    pub fn open(
        source: Source,
        events: Events,
        playback: bool,
        gpu: Option<GpuOutput>,
    ) -> Result<Self> {
        let runtime = Runtime::start()?;
        let callback: IMFMediaEngineNotify = Notify(events.clone()).into();
        // SAFETY: The MTA worker owns the engine. Its callback only sends owned
        // events, and the DXGI manager shares a multithread-protected context.
        let engine = unsafe {
            let factory: IMFMediaEngineClassFactory =
                CoCreateInstance(&CLSID_MFMediaEngineClassFactory, None, CLSCTX_INPROC_SERVER)?;
            let mut attributes = None;
            MFCreateAttributes(&mut attributes, 3)?;
            let attributes = attributes.context("missing media engine attributes")?;
            attributes.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &callback)?;
            attributes.SetUINT32(
                &MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT,
                DXGI_FORMAT_B8G8R8A8_UNORM.0 as u32,
            )?;
            let gpu = gpu
                .map(|gpu| dx12::Transfer::new(gpu.device, gpu.present, &attributes))
                .transpose()
                .context(GpuUnavailable)?;
            let media = match factory.CreateInstance(0, &attributes) {
                Err(error) if gpu.is_some() => return Err(error).context(GpuUnavailable),
                result => result?,
            };
            let subtitles = if playback {
                Subtitles::open(&media, events).unwrap_or_else(|error| {
                    log::warn!("Could not initialize Windows subtitles: {error:#}");
                    None
                })
            } else {
                None
            };
            Self {
                media,
                subtitles,
                gpu,
                bitmap: None,
                source,
                #[cfg(feature = "network")]
                reads: None,
                _runtime: runtime,
            }
        };
        match &engine.source {
            Source::Uri(uri) => {
                // SAFETY: SetSource copies the URI into the live engine.
                unsafe {
                    engine.media.SetSource(&BSTR::from(uri.as_str()))?;
                    engine.media.Load()?;
                }
                Ok(engine)
            }
            #[cfg(feature = "network")]
            Source::Stream(_) => {
                let mut engine = engine;
                engine.reload(playback)?;
                Ok(engine)
            }
        }
    }

    // SAFETY: Calls below use the live engine on its owner thread, before Shutdown.
    pub fn has_video(&self) -> bool {
        unsafe { self.media.HasVideo().as_bool() }
    }
    pub fn ended(&self) -> bool {
        (unsafe { self.media.IsEnded().as_bool() }) || self.past_end()
    }
    pub fn past_end(&self) -> bool {
        matches!((self.duration(), self.position()), (Some(end), Some(now)) if !end.is_zero() && now > end)
    }
    pub fn duration(&self) -> Option<Duration> {
        Duration::try_from_secs_f64(unsafe { self.media.GetDuration() }).ok()
    }
    pub fn position(&self) -> Option<Duration> {
        Duration::try_from_secs_f64(unsafe { self.media.GetCurrentTime() }).ok()
    }
    pub fn buffered_ranges(&self) -> Option<Vec<std::ops::Range<Duration>>> {
        // Media Foundation treats our seekable IStream as a fully cached file.
        #[cfg(feature = "network")]
        if self.reads.is_some() {
            return None;
        }
        // SAFETY: The range object stays on the engine thread and is indexed by its own length.
        unsafe {
            let buffered = self.media.GetBuffered().ok()?;
            let mut ranges = Vec::new();
            for index in 0..buffered.GetLength() {
                let start = Duration::try_from_secs_f64(buffered.GetStart(index).ok()?).ok()?;
                let end = Duration::try_from_secs_f64(buffered.GetEnd(index).ok()?).ok()?;
                if start > end {
                    return None;
                }
                if start < end {
                    ranges.push(start..end);
                }
            }
            Some(ranges)
        }
    }
    pub fn seekable(&self) -> bool {
        unsafe {
            self.media
                .GetSeekable()
                .is_ok_and(|ranges| ranges.GetLength() > 0)
        }
    }
    pub fn is_network(&self) -> bool {
        !matches!(self.source, Source::Uri(_))
    }
    pub fn pending_read(&self) -> Option<usize> {
        #[cfg(feature = "network")]
        if let Some(reads) = &self.reads {
            return reads.pending();
        }
        None
    }
    pub fn take_metadata(&self) -> Option<solor_media_core::TrackMetadata> {
        #[cfg(feature = "network")]
        if let Some(reads) = &self.reads {
            return reads.take_metadata();
        }
        None
    }
    pub fn reload(&mut self, _capture_metadata: bool) -> Result<()> {
        unsafe {
            match &self.source {
                Source::Uri(_) => self.media.Load()?,
                #[cfg(feature = "network")]
                Source::Stream(request) => {
                    self.reads = None;
                    if let Some((stream, reads)) = stream::open(request, _capture_metadata)? {
                        self.reads = Some(reads);
                        // SetSourceFromByteStream starts loading. An explicit Load
                        // would reopen the URL outside the application's transport.
                        self.media
                            .cast::<IMFMediaEngineEx>()?
                            .SetSourceFromByteStream(
                                &stream,
                                &BSTR::from("solor-stream:///video"),
                            )?;
                    } else {
                        self.media.SetSource(&BSTR::from(request.url().as_str()))?;
                    }
                }
            }
        }
        Ok(())
    }
    pub fn play(&self) -> Result<()> {
        unsafe { self.media.Play()? };
        Ok(())
    }
    pub fn pause(&self) -> Result<()> {
        unsafe { self.media.Pause()? };
        Ok(())
    }
    pub fn seek(&self, position: Duration, mode: SeekMode) -> Result<()> {
        let mode = match mode {
            SeekMode::Accurate => MF_MEDIA_ENGINE_SEEK_MODE_NORMAL,
            SeekMode::Preview => MF_MEDIA_ENGINE_SEEK_MODE_APPROXIMATE,
        };
        unsafe {
            self.media
                .cast::<IMFMediaEngineEx>()?
                .SetCurrentTimeEx(position.as_secs_f64(), mode)?
        };
        Ok(())
    }
    pub fn step(&self) -> Result<()> {
        unsafe { self.media.cast::<IMFMediaEngineEx>()?.FrameStep(true)? };
        Ok(())
    }
    pub fn settings(&self) -> (f32, f64) {
        // SAFETY: Both getters read the live engine on the playback thread.
        unsafe { (self.media.GetVolume() as f32, self.media.GetPlaybackRate()) }
    }
    pub fn volume(&self, volume: f32) -> Result<()> {
        unsafe { self.media.SetVolume(volume.into())? };
        Ok(())
    }
    pub fn rate(&self, rate: f64) -> Result<()> {
        unsafe {
            self.media.SetPlaybackRate(rate)?;
            self.media.SetDefaultPlaybackRate(rate)?;
        }
        Ok(())
    }
    pub fn rates(&self) -> std::ops::RangeInclusive<f64> {
        if let Ok(ex) = self.media.cast::<IMFMediaEngineEx>()
            && unsafe {
                ex.IsPlaybackRateSupported(0.5).as_bool()
                    && ex.IsPlaybackRateSupported(2.).as_bool()
            }
        {
            0.5..=2.0
        } else {
            1.0..=1.0
        }
    }

    pub fn device_removed(&self) -> bool {
        self.gpu
            .as_ref()
            .is_some_and(dx12::Transfer::device_removed)
    }

    pub fn tick(&self) -> Result<Option<i64>> {
        let mut ticks = 0;
        // SAFETY: A valid output slot and the interface's own vtable preserve S_FALSE,
        // which the generated Result<i64> wrapper cannot distinguish from a new frame.
        let result =
            unsafe { (self.media.vtable().OnVideoStreamTick)(self.media.as_raw(), &mut ticks) };
        result.ok()?;
        Ok((result != S_FALSE).then_some(ticks))
    }

    pub fn present(&mut self, ticks: i64, notify: &VideoObserver) -> Result<()> {
        let (dst, timestamp) = self.frame_info(ticks)?;
        if let Some(gpu) = &mut self.gpu {
            return gpu
                .submit(&self.media, &dst, timestamp)
                .context(GpuUnavailable);
        }
        notify(VideoEvent::Frame(self.bitmap_frame(dst, timestamp)?));
        Ok(())
    }

    fn frame_info(&self, ticks: i64) -> Result<(RECT, Option<Duration>)> {
        let timestamp = if ticks < 0 {
            self.position()
        } else {
            Some(Duration::from_nanos((ticks as u64).saturating_mul(100)))
        };
        let (mut width, mut height) = (0, 0);
        // SAFETY: Both out parameters are writable for the duration of the call.
        unsafe {
            self.media
                .GetNativeVideoSize(Some(&mut width), Some(&mut height))?
        };
        ensure!(width > 0 && height > 0, "empty video frame");
        let dst = RECT {
            right: width.try_into()?,
            bottom: height.try_into()?,
            ..Default::default()
        };
        Ok((dst, timestamp))
    }

    pub fn frame(&mut self, ticks: i64) -> Result<VideoFrame> {
        let (dst, timestamp) = self.frame_info(ticks)?;
        self.bitmap_frame(dst, timestamp)
    }

    fn bitmap_frame(&mut self, dst: RECT, timestamp: Option<Duration>) -> Result<VideoFrame> {
        let (width, height) = (dst.right as u32, dst.bottom as u32);
        let stride = width.checked_mul(4).context("video row too wide")?;
        let len = stride
            .checked_mul(height)
            .context("video frame too large")?;
        // SAFETY: The destination exactly covers the bitmap. WIC writes into an
        // owned, tightly packed buffer and no bitmap storage escapes this thread.
        let mut rgba = vec![0; len as usize];
        unsafe {
            if self
                .bitmap
                .as_ref()
                .is_none_or(|(w, h, _)| (*w, *h) != (width, height))
            {
                let imaging: IWICImagingFactory =
                    CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
                let bitmap = imaging.CreateBitmap(
                    width,
                    height,
                    &GUID_WICPixelFormat32bppBGRA,
                    WICBitmapCacheOnLoad,
                )?;
                self.bitmap = Some((width, height, bitmap));
            }
            let (_, _, bitmap) = self.bitmap.as_ref().context("missing video bitmap")?;
            self.media
                .TransferVideoFrame(bitmap, None, &dst, None)
                .context("transfer video to WIC")?;
            bitmap.CopyPixels(std::ptr::null(), stride, &mut rgba)?;
        }
        for pixel in rgba.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        Ok(VideoFrame {
            width,
            height,
            timestamp,
            rgba: rgba.into(),
        })
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        // SAFETY: The engine is still live and the playback thread owns the last session handle.
        unsafe {
            let _ = self.media.Shutdown();
        }
    }
}
