use super::ffi::{
    AVMediaCharacteristicAudible, AVMediaCharacteristicLegible, AVMetadataCommonKeyAlbumName,
    AVMetadataCommonKeyArtist, AVMetadataCommonKeyArtwork, AVMetadataCommonKeyTitle,
    AVPlayerItemDidPlayToEndTimeNotification, AVPlayerItemFailedToPlayToEndTimeNotification,
    CACurrentMediaTime, CMTime, CMTimeRange, CVPixelBufferRef, DecodedPixelBuffer,
    K_CV_PIXEL_FORMAT_32_BGRA, SendObject, build_url_asset, cg_image_to_video_frame,
    cmtime_range_to_duration_range, cmtime_to_duration, duration_to_cmtime,
    kCMTimePositiveInfinity, kCMTimeZero, kCVPixelBufferIOSurfacePropertiesKey,
    kCVPixelBufferMetalCompatibilityKey, kCVPixelBufferPixelFormatTypeKey, load_asset_duration,
    opt_nserror_message, pixel_buffer_to_frame,
};
use anyhow::{Context, Result, anyhow, bail, ensure};
use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchQueueAttr, DispatchRetained};
use objc2::{
    AnyThread, DefinedClass, Message as _, define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, Bool, NSObject},
};
use objc2_core_foundation::{CFRetained, CFRunLoop, kCFRunLoopDefaultMode};
use objc2_core_graphics::CGImage;
use objc2_foundation::{
    NSArray, NSAttributedString, NSData, NSDictionary, NSError, NSLocale, NSNotification,
    NSNotificationCenter, NSNumber, NSObjectProtocol, NSString,
};
use solor_media_core::{
    MediaSource, PlaybackState, PlaybackTimeline, SeekMode, StreamInfo, SubtitleCue, TrackMetadata,
    VideoEvent, VideoObserver, VideoOpenCancellation, VideoSession, frame::IoSurfaceVideoFrame,
};

pub(crate) type IoSurfacePresenter = Arc<dyn Fn(IoSurfaceVideoFrame) -> Result<()> + Send + Sync>;
use solor_base::Instant;
use std::{
    ops::RangeInclusive,
    ptr::NonNull,
    sync::{
        Arc, Condvar, Mutex, RwLock,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

const AV_PLAYER_ITEM_STATUS_READY_TO_PLAY: isize = 1;
const AV_PLAYER_ITEM_STATUS_FAILED: isize = 2;
const AV_PLAYER_ACTION_AT_ITEM_END_PAUSE: isize = 1;

struct LegibleDelegateIvars {
    notify: VideoObserver,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = AnyThread]
    #[ivars = LegibleDelegateIvars]
    struct SolorLegibleOutputDelegate;

    unsafe impl NSObjectProtocol for SolorLegibleOutputDelegate {}

    impl SolorLegibleOutputDelegate {
        #[unsafe(method(legibleOutput:didOutputAttributedStrings:nativeSampleBuffers:forItemTime:))]
        fn did_output_attributed_strings(
            &self,
            _output: &AnyObject,
            strings: &NSArray<NSAttributedString>,
            _native_samples: &NSArray,
            item_time: CMTime,
        ) {
            let mut lines = Vec::new();
            let count = strings.count();
            for idx in 0..count {
                let item = strings.objectAtIndex(idx);
                let text = item.string().to_string();
                let trimmed = text.trim();
                if !trimmed.is_empty() {
                    lines.push(trimmed.to_owned());
                }
            }
            if lines.is_empty() {
                (self.ivars().notify)(VideoEvent::Subtitle(None));
            } else if let Some(start) = cmtime_to_duration(item_time) {
                (self.ivars().notify)(VideoEvent::Subtitle(Some(SubtitleCue {
                    start,
                    end: None,
                    text: Arc::from(lines.join("\n")),
                })));
            }
        }

        #[unsafe(method(outputSequenceWasFlushed:))]
        fn output_sequence_was_flushed(&self, _output: &AnyObject) {
            (self.ivars().notify)(VideoEvent::Subtitle(None));
        }
    }
);

impl SolorLegibleOutputDelegate {
    fn new(notify: VideoObserver) -> Retained<Self> {
        let allocated = Self::alloc().set_ivars(LegibleDelegateIvars { notify });
        #[allow(unsafe_code)]
        // SAFETY: `NSObject::init` initializes the newly allocated delegate with valid ivars.
        unsafe {
            msg_send![super(allocated), init]
        }
    }
}

struct PumpSignal {
    lock: Mutex<PumpControl>,
    cvar: Condvar,
}

#[derive(Default)]
struct PumpControl {
    playing: bool,
    force_frame: bool,
    shutdown: bool,
}

pub(crate) struct MacVideoSession {
    player: SendObject,
    item: SendObject,
    video_output: SendObject,
    legible_output: Option<SendObject>,
    _legible_delegate: Option<SendObject>,
    _legible_queue: Option<DispatchRetained<DispatchQueue>>,
    observers: Vec<SendObject>,
    #[cfg(target_os = "ios")]
    _audio_suspension: crate::ios_audio_session::AudioSuspensionGuard,
    notify: VideoObserver,
    iosurface_present: Arc<RwLock<Option<IoSurfacePresenter>>>,
    metadata: Option<Arc<TrackMetadata>>,
    duration: Option<Duration>,
    seekable: bool,
    rate_range: RangeInclusive<f64>,
    rate: f64,
    playing: Arc<AtomicBool>,
    ended: Arc<AtomicBool>,
    pump: Arc<PumpSignal>,
    pump_thread: Option<JoinHandle<()>>,
    audio_group: Option<SendObject>,
    subtitle_group: Option<SendObject>,
}

impl MacVideoSession {
    pub(crate) fn open(
        source: &MediaSource,
        notify: VideoObserver,
        cancel: &VideoOpenCancellation,
        subtitle_cues: bool,
        iosurface_present: Option<IoSurfacePresenter>,
    ) -> Result<Self> {
        #[cfg(target_os = "ios")]
        crate::ios_audio_session::activate_playback_session();
        let asset = build_url_asset(source)?;
        #[allow(unsafe_code)]
        // SAFETY: Constructs `AVPlayerItem` from the validated `AVURLAsset`.
        let item: Option<Retained<AnyObject>> =
            unsafe { msg_send![objc2::class!(AVPlayerItem), playerItemWithAsset: &*asset] };
        let item = item.context("AVPlayerItem could not be initialized")?;

        let pix_fmt = NSNumber::numberWithUnsignedInt(K_CV_PIXEL_FORMAT_32_BGRA);
        let metal_compat = NSNumber::numberWithBool(true);
        let iosurface_props = NSDictionary::<NSString, AnyObject>::new();
        // Always request Metal-compatible IOSurface backing on Apple platforms so a later
        // `set_iosurface_output` (e.g. after iOS scene attach or GPU recovery) can import frames
        // without recreating `AVPlayerItemVideoOutput`.
        #[allow(unsafe_code)]
        // SAFETY: CoreVideo pixel buffer attribute keys are immutable static `CFString`/`NSString` constants.
        let attrs = unsafe {
            let keys = [
                kCVPixelBufferPixelFormatTypeKey,
                kCVPixelBufferMetalCompatibilityKey,
                kCVPixelBufferIOSurfacePropertiesKey,
            ];
            let vals: [&AnyObject; 3] = [&pix_fmt, &metal_compat, &iosurface_props];
            NSDictionary::from_slices(&keys, &vals)
        };
        #[allow(unsafe_code)]
        // SAFETY: `AVPlayerItemVideoOutput` accepts `kCVPixelBufferPixelFormatTypeKey: BGRA`.
        let video_output: Option<Retained<AnyObject>> = unsafe {
            let alloc: objc2::rc::Allocated<AnyObject> =
                msg_send![objc2::class!(AVPlayerItemVideoOutput), alloc];
            msg_send![alloc, initWithPixelBufferAttributes: &*attrs]
        };
        let video_output = video_output.context("AVPlayerItemVideoOutput failed to initialize")?;
        #[allow(unsafe_code)]
        // SAFETY: Attaches the video output to the player item before playback starts.
        unsafe {
            let _: () = msg_send![&*item, addOutput: &*video_output];
        }

        let (legible_output, legible_delegate, legible_queue) = if subtitle_cues {
            #[allow(unsafe_code)]
            // SAFETY: Allocates `AVPlayerItemLegibleOutput` with default empty array.
            let output: Retained<AnyObject> = unsafe {
                let alloc: objc2::rc::Allocated<AnyObject> =
                    msg_send![objc2::class!(AVPlayerItemLegibleOutput), alloc];
                msg_send![alloc, init]
            };
            let delegate = SolorLegibleOutputDelegate::new(notify.clone());
            let queue = DispatchQueue::new("com.solor.media.legible", DispatchQueueAttr::SERIAL);
            #[allow(unsafe_code)]
            // SAFETY: On Darwin, `DispatchQueue` is an Objective-C-compatible dispatch queue object;
            // `queue` is retained in `self._legible_queue` for the entire lifetime of `output`.
            unsafe {
                let queue_obj: &AnyObject = &*DispatchRetained::as_ptr(&queue)
                    .as_ptr()
                    .cast::<AnyObject>();
                let _: () = msg_send![&*output, setDelegate: &*delegate, queue: queue_obj];
                let _: () = msg_send![&*item, addOutput: &*output];
            }
            let delegate_obj: &AnyObject = &delegate;
            (
                Some(SendObject(output)),
                Some(SendObject(delegate_obj.retain())),
                Some(queue),
            )
        } else {
            (None, None, None)
        };

        #[allow(unsafe_code)]
        // SAFETY: Constructs `AVPlayer` paused at item end (`AVPlayerActionAtItemEndPause`).
        let player: Option<Retained<AnyObject>> = unsafe {
            let p: Option<Retained<AnyObject>> =
                msg_send![objc2::class!(AVPlayer), playerWithPlayerItem: &*item];
            if let Some(ref p_ref) = p {
                let _: () =
                    msg_send![p_ref, setActionAtItemEnd: AV_PLAYER_ACTION_AT_ITEM_END_PAUSE];
            }
            p
        };
        let player = player.context("AVPlayer could not be created")?;

        let cancelled = Arc::new(AtomicBool::new(false));
        let wait_pair = Arc::new((Mutex::new(()), Condvar::new()));
        {
            let cancelled = cancelled.clone();
            let wait_pair = wait_pair.clone();
            cancel.on_cancel(move || {
                cancelled.store(true, Ordering::Release);
                wait_pair.1.notify_all();
            });
        }

        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if cancelled.load(Ordering::Acquire) {
                bail!("video opening cancelled");
            }
            #[allow(unsafe_code)]
            // SAFETY: Reads atomic/KVO-safe `status` integer on `AVPlayerItem`.
            let status: isize = unsafe { msg_send![&*item, status] };
            if status == AV_PLAYER_ITEM_STATUS_READY_TO_PLAY {
                break;
            }
            if status == AV_PLAYER_ITEM_STATUS_FAILED {
                #[allow(unsafe_code)]
                // SAFETY: Reads `AVPlayerItem.error` after `status == Failed`.
                let err: Option<Retained<NSError>> = unsafe { msg_send![&*item, error] };
                return Err(opt_nserror_message(
                    err.as_deref(),
                    "AVPlayerItem failed to prepare",
                ));
            }
            if Instant::now() >= deadline {
                bail!("timed out preparing AVPlayerItem");
            }
            if is_on_main_runloop() {
                pump_main_runloop_briefly(Duration::from_millis(5));
            } else if let Ok(guard) = wait_pair.0.lock() {
                let _ = wait_pair.1.wait_timeout(guard, Duration::from_millis(5));
            }
        }

        let duration = read_item_duration(&item, &asset);
        let seekable = read_item_seekable(&item, duration);
        let rate_range = read_rate_range(&item);
        let metadata = read_asset_metadata(&asset);

        #[allow(unsafe_code)]
        // SAFETY: `AVMediaCharacteristicAudible` and `AVMediaCharacteristicLegible` are immutable
        // AVFoundation constants.
        let (audio_group, subtitle_group) = unsafe {
            (
                load_selection_group(&asset, AVMediaCharacteristicAudible),
                load_selection_group(&asset, AVMediaCharacteristicLegible),
            )
        };

        let playing = Arc::new(AtomicBool::new(false));
        let ended = Arc::new(AtomicBool::new(false));
        let pump = Arc::new(PumpSignal {
            lock: Mutex::new(PumpControl::default()),
            cvar: Condvar::new(),
        });

        let observers = register_item_notifications(
            &item,
            notify.clone(),
            playing.clone(),
            ended.clone(),
            pump.clone(),
        );

        if let Some(meta) = &metadata {
            notify(VideoEvent::Metadata(meta.clone()));
        }
        notify(VideoEvent::Timeline(PlaybackTimeline {
            position: Duration::ZERO,
            seekable,
            duration,
        }));

        let iosurface_slot = Arc::new(RwLock::new(iosurface_present));

        // Deliver initial frame synchronously while paused so `open` respects the contract.
        deliver_initial_frame(
            &player,
            &item,
            &video_output,
            &asset,
            &notify,
            &iosurface_slot,
        )?;

        let pump_thread = spawn_pump_thread(
            SendObject(player.clone()),
            SendObject(item.clone()),
            SendObject(video_output.clone()),
            notify.clone(),
            iosurface_slot.clone(),
            pump.clone(),
        );

        #[cfg(target_os = "ios")]
        let _audio_suspension = {
            let player_ref = SendObject(player.clone());
            let playing_ref = playing.clone();
            let pump_ref = pump.clone();
            let notify_ref = notify.clone();
            crate::ios_audio_session::AudioSuspensionGuard::new(move || {
                if playing_ref.swap(false, Ordering::AcqRel) {
                    #[allow(unsafe_code)]
                    // SAFETY: Pauses `AVPlayer` when iOS interrupts audio or unplugs headphones.
                    unsafe {
                        let _: () = msg_send![player_ref.as_ref(), pause];
                    }
                    if let Ok(mut ctrl) = pump_ref.lock.lock() {
                        ctrl.playing = false;
                        pump_ref.cvar.notify_all();
                    }
                    notify_ref(VideoEvent::Suspended);
                }
            })
        };

        notify(VideoEvent::State(PlaybackState::Paused));

        Ok(Self {
            player: SendObject(player),
            item: SendObject(item),
            video_output: SendObject(video_output),
            legible_output,
            _legible_delegate: legible_delegate,
            _legible_queue: legible_queue,
            observers,
            #[cfg(target_os = "ios")]
            _audio_suspension,
            notify,
            iosurface_present: iosurface_slot,
            metadata,
            duration,
            seekable,
            rate_range,
            rate: 1.0,
            playing,
            ended,
            pump,
            pump_thread: Some(pump_thread),
            audio_group: audio_group.map(SendObject),
            subtitle_group: subtitle_group.map(SendObject),
        })
    }

    fn wake_pump_for_frame(&self) {
        if let Ok(mut ctrl) = self.pump.lock.lock() {
            ctrl.force_frame = true;
            self.pump.cvar.notify_all();
        }
    }

    fn sync_pump_playing(&self, is_playing: bool) {
        if let Ok(mut ctrl) = self.pump.lock.lock() {
            ctrl.playing = is_playing;
            if is_playing {
                ctrl.force_frame = true;
            }
            self.pump.cvar.notify_all();
        }
    }

    fn perform_seek(&self, position: Duration, mode: SeekMode) -> Result<()> {
        let target = duration_to_cmtime(position);
        #[allow(unsafe_code)]
        // SAFETY: `kCMTimeZero` and `kCMTimePositiveInfinity` are immutable CoreMedia constants.
        let tolerance = unsafe {
            match mode {
                SeekMode::Accurate => kCMTimeZero,
                SeekMode::Preview => kCMTimePositiveInfinity,
            }
        };
        let done = Arc::new((Mutex::new(Option::<bool>::None), Condvar::new()));
        let done_cb = done.clone();
        let handler = RcBlock::new(move |finished: Bool| {
            let (lock, cvar) = &*done_cb;
            if let Ok(mut guard) = lock.lock() {
                *guard = Some(finished.as_bool());
                cvar.notify_all();
            }
        });
        #[allow(unsafe_code)]
        // SAFETY: `seekToTime:toleranceBefore:toleranceAfter:completionHandler:` invokes `handler`
        // once the seek completes or is superseded.
        unsafe {
            let _: () = msg_send![
                self.player.as_ref(),
                seekToTime: target,
                toleranceBefore: tolerance,
                toleranceAfter: tolerance,
                completionHandler: &*handler
            ];
        }
        wait_option_slot(&done.0, &done.1, Duration::from_secs(5));
        // Pump the seeked frame even while paused.
        let _ = pump_latest_frame_with_retry(
            self.player.as_ref(),
            self.video_output.as_ref(),
            &self.notify,
            &self.iosurface_present,
            Duration::from_millis(120),
        );
        self.wake_pump_for_frame();
        Ok(())
    }
}

impl VideoSession for MacVideoSession {
    fn set_iosurface_output(&mut self, present: IoSurfacePresenter) -> Result<()> {
        if let Ok(mut slot) = self.iosurface_present.write() {
            *slot = Some(present);
        }
        self.wake_pump_for_frame();
        Ok(())
    }

    fn timeline_ready(&self) -> bool {
        true
    }

    fn is_seekable(&self) -> bool {
        self.seekable
    }

    fn duration(&self) -> Option<Duration> {
        self.duration
    }

    fn position(&self) -> Option<Duration> {
        #[allow(unsafe_code)]
        // SAFETY: `currentTime` returns `CMTime` from `AVPlayer`.
        let time: CMTime = unsafe { msg_send![self.player.as_ref(), currentTime] };
        cmtime_to_duration(time)
    }

    fn buffered_ranges(&self) -> Option<Vec<std::ops::Range<Duration>>> {
        #[allow(unsafe_code)]
        // SAFETY: `AVPlayerItem.loadedTimeRanges` returns `NSArray<NSValue*>` where each value
        // wraps a `CMTimeRange` readable via `CMTimeRangeValue`.
        let ranges = unsafe {
            let loaded: Retained<NSArray> = msg_send![self.item.as_ref(), loadedTimeRanges];
            let count = loaded.count();
            let mut out = Vec::with_capacity(count);
            for idx in 0..count {
                let value = loaded.objectAtIndex(idx);
                let range: CMTimeRange = msg_send![&*value, CMTimeRangeValue];
                if let Some(span) = cmtime_range_to_duration_range(range) {
                    out.push(span);
                }
            }
            out
        };
        Some(ranges)
    }

    fn metadata(&self) -> Option<Arc<TrackMetadata>> {
        self.metadata.clone()
    }

    fn audio_streams(&mut self) -> Vec<StreamInfo> {
        self.audio_group
            .as_ref()
            .map(|group| list_group_streams(self.item.as_ref(), group.as_ref(), "audio"))
            .unwrap_or_default()
    }

    fn select_audio_stream(&mut self, id: &str) -> Result<()> {
        let group = self
            .audio_group
            .as_ref()
            .context("audio stream selection is unavailable")?;
        select_group_option(self.item.as_ref(), group.as_ref(), "audio", Some(id))
    }

    fn subtitle_streams(&mut self) -> Vec<StreamInfo> {
        self.subtitle_group
            .as_ref()
            .map(|group| list_group_streams(self.item.as_ref(), group.as_ref(), "subtitle"))
            .unwrap_or_default()
    }

    fn select_subtitle_stream(&mut self, id: Option<&str>) -> Result<()> {
        let Some(group) = self.subtitle_group.as_ref() else {
            ensure!(id.is_none(), "subtitle selection is unavailable");
            return Ok(());
        };
        select_group_option(self.item.as_ref(), group.as_ref(), "subtitle", id)
    }

    fn playback_rate_range(&self) -> RangeInclusive<f64> {
        self.rate_range.clone()
    }

    fn set_playback_rate(&mut self, rate: f64) -> Result<()> {
        ensure!(
            rate.is_finite() && self.rate_range.contains(&rate),
            "unsupported playback rate {rate}"
        );
        self.rate = rate;
        if self.playing.load(Ordering::Acquire) {
            #[allow(unsafe_code)]
            // SAFETY: Only updates player rate when playback is already active so paused items stay paused.
            unsafe {
                let _: () = msg_send![self.player.as_ref(), setRate: rate as f32];
            }
        }
        Ok(())
    }

    fn set_volume(&mut self, volume: f32) {
        let clamped = if volume.is_finite() {
            volume.clamp(0.0, 1.0)
        } else {
            0.0
        };
        #[allow(unsafe_code)]
        // SAFETY: Sets `AVPlayer.volume` in `[0.0, 1.0]`.
        unsafe {
            let _: () = msg_send![self.player.as_ref(), setVolume: clamped];
        }
    }

    fn play(&mut self) -> Result<()> {
        if self.ended.swap(false, Ordering::AcqRel) && self.seekable {
            self.perform_seek(Duration::ZERO, SeekMode::Accurate)?;
        }
        self.playing.store(true, Ordering::Release);
        #[allow(unsafe_code)]
        // SAFETY: Starts playback at the configured rate.
        unsafe {
            let _: () = msg_send![self.player.as_ref(), setRate: self.rate as f32];
        }
        self.sync_pump_playing(true);
        (self.notify)(VideoEvent::State(PlaybackState::Playing));
        Ok(())
    }

    fn pause(&mut self) -> Result<()> {
        #[allow(unsafe_code)]
        // SAFETY: Pauses `AVPlayer` at current time.
        unsafe {
            let _: () = msg_send![self.player.as_ref(), pause];
        }
        self.playing.store(false, Ordering::Release);
        self.sync_pump_playing(false);
        (self.notify)(VideoEvent::State(PlaybackState::Paused));
        Ok(())
    }

    fn stop(&mut self) -> Result<()> {
        #[allow(unsafe_code)]
        // SAFETY: Pauses `AVPlayer` before rewinding to start.
        unsafe {
            let _: () = msg_send![self.player.as_ref(), pause];
        }
        self.playing.store(false, Ordering::Release);
        self.ended.store(false, Ordering::Release);
        self.sync_pump_playing(false);
        if self.seekable {
            self.perform_seek(Duration::ZERO, SeekMode::Accurate)?;
        }
        (self.notify)(VideoEvent::State(PlaybackState::Stopped));
        Ok(())
    }

    fn next_frame(&mut self) -> Result<()> {
        if self.ended.load(Ordering::Acquire) {
            return Ok(());
        }
        #[allow(unsafe_code)]
        // SAFETY: Pauses playback if active and steps one video frame forward on `AVPlayerItem`.
        unsafe {
            let _: () = msg_send![self.player.as_ref(), pause];
            let can_step: Bool = msg_send![self.item.as_ref(), canStepForward];
            if !can_step.as_bool() {
                return Ok(());
            }
            let _: () = msg_send![self.item.as_ref(), stepByCount: 1_isize];
        }
        self.playing.store(false, Ordering::Release);
        self.sync_pump_playing(false);
        let _ = pump_latest_frame_with_retry(
            self.player.as_ref(),
            self.video_output.as_ref(),
            &self.notify,
            &self.iosurface_present,
            Duration::from_millis(120),
        );
        self.wake_pump_for_frame();
        (self.notify)(VideoEvent::State(PlaybackState::Paused));
        Ok(())
    }

    fn seek(&mut self, position: Duration, mode: SeekMode) -> Result<()> {
        ensure!(self.seekable, "video source is not seekable");
        let target = self.duration.map_or(position, |dur| position.min(dur));
        self.ended.store(false, Ordering::Release);
        self.perform_seek(target, mode)
    }
}

impl Drop for MacVideoSession {
    fn drop(&mut self) {
        if let Ok(mut ctrl) = self.pump.lock.lock() {
            ctrl.shutdown = true;
            ctrl.playing = false;
            self.pump.cvar.notify_all();
        }
        if let Some(handle) = self.pump_thread.take() {
            let _ = handle.join();
        }
        #[allow(unsafe_code)]
        // SAFETY: Pauses playback, detaches outputs, and removes notification observers.
        unsafe {
            let _: () = msg_send![self.player.as_ref(), pause];
            let center = NSNotificationCenter::defaultCenter();
            for obs in self.observers.drain(..) {
                center.removeObserver(obs.as_ref());
            }
            let _: () = msg_send![self.item.as_ref(), removeOutput: self.video_output.as_ref()];
            if let Some(legible) = self.legible_output.take() {
                let _: () = msg_send![self.item.as_ref(), removeOutput: legible.as_ref()];
            }
        }
    }
}

fn read_item_duration(item: &AnyObject, asset: &AnyObject) -> Option<Duration> {
    #[allow(unsafe_code)]
    // SAFETY: `duration` on `AVPlayerItem` returns `CMTime`.
    let item_dur: CMTime = unsafe { msg_send![item, duration] };
    cmtime_to_duration(item_dur).or_else(|| load_asset_duration(asset))
}

fn read_item_seekable(item: &AnyObject, duration: Option<Duration>) -> bool {
    #[allow(unsafe_code)]
    // SAFETY: `seekableTimeRanges` returns `NSArray<NSValue*>`.
    let ranges: Retained<NSArray> = unsafe { msg_send![item, seekableTimeRanges] };
    !ranges.is_empty() || duration.is_some()
}

fn read_rate_range(item: &AnyObject) -> RangeInclusive<f64> {
    #[allow(unsafe_code)]
    // SAFETY: `canPlaySlowForward` returns `BOOL`.
    let slow: Bool = unsafe { msg_send![item, canPlaySlowForward] };
    let min_rate = if slow.as_bool() { 0.25 } else { 1.0 };
    min_rate..=2.0
}

fn read_asset_metadata(asset: &AnyObject) -> Option<Arc<TrackMetadata>> {
    #[allow(unsafe_code)]
    // SAFETY: `commonMetadata` returns `NSArray<AVMetadataItem*>` and `AVMetadataCommonKey*`
    // are immutable AVFoundation constants.
    unsafe {
        let items: Retained<NSArray> = msg_send![asset, commonMetadata];
        let count = items.count();
        if count == 0 {
            return None;
        }
        let mut meta = TrackMetadata::default();
        for idx in 0..count {
            let item = items.objectAtIndex(idx);
            let key: Option<Retained<NSString>> = msg_send![&*item, commonKey];
            let Some(key) = key else { continue };
            if &*key == AVMetadataCommonKeyTitle {
                let val: Option<Retained<NSString>> = msg_send![&*item, stringValue];
                if let Some(s) = val {
                    let s = s.to_string();
                    if !s.is_empty() {
                        meta.title = Some(s);
                    }
                }
            } else if &*key == AVMetadataCommonKeyAlbumName {
                let val: Option<Retained<NSString>> = msg_send![&*item, stringValue];
                if let Some(s) = val {
                    let s = s.to_string();
                    if !s.is_empty() {
                        meta.album = Some(s);
                    }
                }
            } else if &*key == AVMetadataCommonKeyArtist {
                let val: Option<Retained<NSString>> = msg_send![&*item, stringValue];
                if let Some(s) = val {
                    let s = s.to_string();
                    if !s.is_empty() {
                        meta.artists.push(s);
                    }
                }
            } else if &*key == AVMetadataCommonKeyArtwork && meta.cover.is_none() {
                let data: Option<Retained<NSData>> = msg_send![&*item, dataValue];
                if let Some(data) = data {
                    let bytes = data.to_vec();
                    if bytes.len() <= crate::MAX_COVER_BYTES
                        && (bytes.starts_with(b"\x89PNG\r\n\x1a\n")
                            || bytes.starts_with(&[0xff, 0xd8, 0xff]))
                    {
                        meta.cover = Some(bytes.into_boxed_slice());
                    }
                }
            }
        }
        if meta.title.is_none()
            && meta.album.is_none()
            && meta.artists.is_empty()
            && meta.cover.is_none()
        {
            None
        } else {
            Some(Arc::new(meta))
        }
    }
}

fn load_selection_group(
    asset: &AnyObject,
    characteristic: &NSString,
) -> Option<Retained<AnyObject>> {
    let result: Arc<(Mutex<Option<Option<SendObject>>>, Condvar)> =
        Arc::new((Mutex::new(None), Condvar::new()));
    let result_cb = result.clone();
    let handler = RcBlock::new(move |group: *mut AnyObject, _error: *mut NSError| {
        let retained = NonNull::new(group).map(|ptr| {
            #[allow(unsafe_code)]
            // SAFETY: Non-null `AVMediaSelectionGroup*` is retained for caller use.
            unsafe {
                SendObject(ptr.as_ref().retain())
            }
        });
        let (lock, cvar) = &*result_cb;
        if let Ok(mut guard) = lock.lock() {
            *guard = Some(retained);
            cvar.notify_all();
        }
    });
    #[allow(unsafe_code)]
    // SAFETY: Uses macOS 12+ non-deprecated `loadMediaSelectionGroupForMediaCharacteristic:completionHandler:`.
    unsafe {
        let _: () = msg_send![
            asset,
            loadMediaSelectionGroupForMediaCharacteristic: characteristic,
            completionHandler: &*handler
        ];
    }
    wait_option_slot(&result.0, &result.1, Duration::from_secs(5))
        .flatten()
        .map(|s| s.0)
}

fn list_group_streams(item: &AnyObject, group: &AnyObject, prefix: &str) -> Vec<StreamInfo> {
    #[allow(unsafe_code)]
    // SAFETY: Reads `options`, `currentMediaSelection`, and non-deprecated
    // `selectedMediaOptionInMediaSelectionGroup:` from AVFoundation.
    unsafe {
        let options: Retained<NSArray> = msg_send![group, options];
        let selection: Retained<AnyObject> = msg_send![item, currentMediaSelection];
        let selected_opt: Option<Retained<AnyObject>> =
            msg_send![&*selection, selectedMediaOptionInMediaSelectionGroup: group];
        let locale = NSLocale::currentLocale();
        let count = options.count();
        let mut out = Vec::with_capacity(count);
        for idx in 0..count {
            let option = options.objectAtIndex(idx);
            let title: Retained<NSString> = msg_send![&*option, displayNameWithLocale: &*locale];
            let lang: Option<Retained<NSString>> = msg_send![&*option, extendedLanguageTag];
            let is_selected = selected_opt.as_deref().is_some_and(|sel| {
                std::ptr::eq(sel as *const AnyObject, &*option as *const AnyObject)
            });
            out.push(StreamInfo {
                id: format!("{prefix}:{idx}"),
                title: {
                    let s = title.to_string();
                    (!s.is_empty()).then_some(s)
                },
                language: lang.map(|s| s.to_string()).filter(|s| !s.is_empty()),
                selected: is_selected,
            });
        }
        out
    }
}

fn select_group_option(
    item: &AnyObject,
    group: &AnyObject,
    prefix: &str,
    id: Option<&str>,
) -> Result<()> {
    let Some(id) = id else {
        #[allow(unsafe_code)]
        // SAFETY: Passing `nil` disables selection in `group`.
        unsafe {
            let _: () = msg_send![
                item,
                selectMediaOption: Option::<&AnyObject>::None,
                inMediaSelectionGroup: group
            ];
        }
        return Ok(());
    };
    let idx_str = id
        .strip_prefix(&format!("{prefix}:"))
        .with_context(|| format!("unknown {prefix} stream id {id:?}"))?;
    let index: usize = idx_str
        .parse()
        .with_context(|| format!("invalid {prefix} stream index in {id:?}"))?;
    #[allow(unsafe_code)]
    // SAFETY: Indexes `AVMediaSelectionGroup.options` bounds-checked via `.get(index)`.
    unsafe {
        let options: Retained<NSArray> = msg_send![group, options];
        ensure!(
            index < options.count(),
            "{prefix} stream {id:?} out of range"
        );
        let option = options.objectAtIndex(index);
        let _: () = msg_send![
            item,
            selectMediaOption: Some(&*option),
            inMediaSelectionGroup: group
        ];
    }
    Ok(())
}

fn register_item_notifications(
    item: &AnyObject,
    notify: VideoObserver,
    playing: Arc<AtomicBool>,
    ended: Arc<AtomicBool>,
    pump: Arc<PumpSignal>,
) -> Vec<SendObject> {
    let center = NSNotificationCenter::defaultCenter();
    let notify_end = notify.clone();
    let playing_end = playing.clone();
    let ended_end = ended;
    let pump_end = pump.clone();
    let end_block = RcBlock::new(move |_notif: NonNull<NSNotification>| {
        playing_end.store(false, Ordering::Release);
        ended_end.store(true, Ordering::Release);
        if let Ok(mut ctrl) = pump_end.lock.lock() {
            ctrl.playing = false;
            pump_end.cvar.notify_all();
        }
        notify_end(VideoEvent::State(PlaybackState::Ended));
    });

    let notify_fail = notify;
    let playing_fail = playing;
    let pump_fail = pump;
    let fail_block = RcBlock::new(move |notif: NonNull<NSNotification>| {
        playing_fail.store(false, Ordering::Release);
        if let Ok(mut ctrl) = pump_fail.lock.lock() {
            ctrl.playing = false;
            pump_fail.cvar.notify_all();
        }
        #[allow(unsafe_code)]
        // SAFETY: Reads `userInfo` notification error if present.
        let message = unsafe {
            notif
                .as_ref()
                .userInfo()
                .and_then(|info| {
                    let key = NSString::from_str("AVPlayerItemFailedToPlayToEndTimeErrorKey");
                    let err_obj: Option<Retained<AnyObject>> =
                        msg_send![&*info, objectForKey: &*key];
                    err_obj.and_then(|obj| {
                        obj.downcast::<NSError>()
                            .ok()
                            .map(|e| e.localizedDescription().to_string())
                    })
                })
                .unwrap_or_else(|| "AVPlayerItem failed during playback".to_owned())
        };
        notify_fail(VideoEvent::State(PlaybackState::Failed(message)));
    });

    #[allow(unsafe_code)]
    // SAFETY: Registers main-independent block observers scoped to `item`; tokens are retained
    // and removed via `NSNotificationCenter::removeObserver:` in `MacVideoSession::drop`.
    unsafe {
        let end_obs = center.addObserverForName_object_queue_usingBlock(
            Some(AVPlayerItemDidPlayToEndTimeNotification),
            Some(item),
            None,
            &end_block,
        );
        let fail_obs = center.addObserverForName_object_queue_usingBlock(
            Some(AVPlayerItemFailedToPlayToEndTimeNotification),
            Some(item),
            None,
            &fail_block,
        );
        let end_any: &AnyObject = &*(std::ptr::from_ref(&*end_obs).cast::<AnyObject>());
        let fail_any: &AnyObject = &*(std::ptr::from_ref(&*fail_obs).cast::<AnyObject>());
        vec![SendObject(end_any.retain()), SendObject(fail_any.retain())]
    }
}

fn deliver_initial_frame(
    player: &AnyObject,
    item: &AnyObject,
    video_output: &AnyObject,
    asset: &AnyObject,
    notify: &VideoObserver,
    iosurface_present: &RwLock<Option<IoSurfacePresenter>>,
) -> Result<()> {
    if pump_latest_frame_with_retry(
        player,
        video_output,
        notify,
        iosurface_present,
        Duration::from_millis(120),
    ) {
        return Ok(());
    }
    #[allow(unsafe_code)]
    // SAFETY: Falls back to `AVAssetImageGenerator::generateCGImageAsynchronouslyForTime:` at
    // `kCMTimeZero` to guarantee a first paused frame before `open` returns.
    let generator: Option<Retained<AnyObject>> = unsafe {
        msg_send![
            objc2::class!(AVAssetImageGenerator),
            assetImageGeneratorWithAsset: asset
        ]
    };
    let Some(generator) = generator else {
        let _: &AnyObject = item;
        return Err(anyhow!("could not decode initial video frame"));
    };
    #[allow(unsafe_code)]
    // SAFETY: Configures preferred track transform before generating frame 0.
    unsafe {
        let _: () = msg_send![&*generator, setAppliesPreferredTrackTransform: true];
        let _: () =
            msg_send![&*generator, setRequestedTimeToleranceBefore: kCMTimePositiveInfinity];
        let _: () = msg_send![&*generator, setRequestedTimeToleranceAfter: kCMTimePositiveInfinity];
    }
    let result: Arc<(Mutex<Option<Result<SolorInitialFrame>>>, Condvar)> =
        Arc::new((Mutex::new(None), Condvar::new()));
    let res_cb = result.clone();
    let block = RcBlock::new(
        move |image: *mut CGImage, actual_time: CMTime, error: *mut NSError| {
            let frame_res = if let Some(img_ptr) = NonNull::new(image) {
                #[allow(unsafe_code)]
                // SAFETY: Valid `CGImageRef` during completion block.
                let img = unsafe { img_ptr.as_ref() };
                let ts = cmtime_to_duration(actual_time).or(Some(Duration::ZERO));
                cg_image_to_video_frame(img, ts).map(SolorInitialFrame)
            } else {
                #[allow(unsafe_code)]
                // SAFETY: Optional `NSError*` during completion block.
                let err_ref = NonNull::new(error).map(|p| unsafe { p.as_ref() });
                Err(opt_nserror_message(
                    err_ref,
                    "AVAssetImageGenerator could not decode initial frame",
                ))
            };
            let (lock, cvar) = &*res_cb;
            if let Ok(mut guard) = lock.lock() {
                *guard = Some(frame_res);
                cvar.notify_all();
            }
        },
    );
    #[allow(unsafe_code)]
    // SAFETY: Generates initial frame at `kCMTimeZero` via non-deprecated async API.
    unsafe {
        let _: () = msg_send![
            &*generator,
            generateCGImageAsynchronouslyForTime: kCMTimeZero,
            completionHandler: &*block
        ];
    }
    let frame = wait_option_slot(&result.0, &result.1, Duration::from_secs(5))
        .context("timed out decoding initial video frame")??;
    notify(VideoEvent::Frame(frame.0));
    Ok(())
}

fn is_on_main_runloop() -> bool {
    match (CFRunLoop::current(), CFRunLoop::main()) {
        (Some(cur), Some(main)) => std::ptr::eq(
            CFRetained::as_ptr(&cur).as_ptr(),
            CFRetained::as_ptr(&main).as_ptr(),
        ),
        _ => false,
    }
}

fn pump_main_runloop_briefly(duration: Duration) {
    #[allow(unsafe_code)]
    // SAFETY: `kCFRunLoopDefaultMode` is an immutable CoreFoundation constant.
    let mode = unsafe { kCFRunLoopDefaultMode };
    CFRunLoop::run_in_mode(mode, duration.as_secs_f64(), false);
}

fn wait_option_slot<T>(lock: &Mutex<Option<T>>, cvar: &Condvar, timeout: Duration) -> Option<T> {
    if is_on_main_runloop() {
        let deadline = Instant::now() + timeout;
        loop {
            if let Ok(mut guard) = lock.lock()
                && let Some(val) = guard.take()
            {
                return Some(val);
            }
            if Instant::now() >= deadline {
                return None;
            }
            pump_main_runloop_briefly(Duration::from_millis(5));
        }
    } else {
        let guard = lock.lock().ok()?;
        let mut waited = cvar
            .wait_timeout_while(guard, timeout, |val| val.is_none())
            .ok()?
            .0;
        waited.take()
    }
}

struct SolorInitialFrame(solor_media_core::VideoFrame);

fn pump_latest_frame_with_retry(
    player: &AnyObject,
    video_output: &AnyObject,
    notify: &VideoObserver,
    iosurface_present: &RwLock<Option<IoSurfacePresenter>>,
    timeout: Duration,
) -> bool {
    let start = Instant::now();
    loop {
        if try_copy_current_frame(player, video_output, notify, iosurface_present, true) {
            return true;
        }
        if start.elapsed() >= timeout {
            return false;
        }
        thread::sleep(Duration::from_millis(8));
    }
}

fn try_copy_current_frame(
    player: &AnyObject,
    video_output: &AnyObject,
    notify: &VideoObserver,
    iosurface_present: &RwLock<Option<IoSurfacePresenter>>,
    allow_unflagged: bool,
) -> bool {
    let presenter = iosurface_present
        .read()
        .ok()
        .and_then(|guard| guard.clone());
    #[allow(unsafe_code)]
    // SAFETY: Queries host-aligned item time during playback (or `player.currentTime` when paused)
    // and copies any available `CVPixelBufferRef` from `AVPlayerItemVideoOutput`.
    let (pb, ts): (CVPixelBufferRef, Option<Duration>) = unsafe {
        let item_time: CMTime = if !allow_unflagged {
            let host_time = CACurrentMediaTime();
            let display_synced: CMTime = msg_send![video_output, itemTimeForHostTime: host_time];
            if display_synced.is_numeric() {
                display_synced
            } else {
                msg_send![player, currentTime]
            }
        } else {
            msg_send![player, currentTime]
        };
        let has_new: Bool = msg_send![video_output, hasNewPixelBufferForItemTime: item_time];
        if !allow_unflagged && !has_new.as_bool() {
            return false;
        }
        let mut display_time = CMTime::ZERO;
        let pb: CVPixelBufferRef = msg_send![
            video_output,
            copyPixelBufferForItemTime: item_time,
            itemTimeForDisplay: &mut display_time
        ];
        if pb.is_null() {
            return false;
        }
        let ts = cmtime_to_duration(display_time).or_else(|| cmtime_to_duration(item_time));
        (pb, ts)
    };
    match pixel_buffer_to_frame(pb, ts, presenter.is_some()) {
        Ok(DecodedPixelBuffer::IoSurface(frame)) => {
            if let Some(present) = presenter {
                if let Err(error) = present(frame) {
                    log::warn!("Could not import Apple IOSurface video frame: {error:#}");
                    return false;
                }
                true
            } else {
                false
            }
        }
        Ok(DecodedPixelBuffer::Cpu(frame)) => {
            notify(VideoEvent::Frame(frame));
            true
        }
        Err(error) => {
            log::warn!("Could not read Apple video frame: {error:#}");
            false
        }
    }
}

fn spawn_pump_thread(
    player: SendObject,
    item: SendObject,
    video_output: SendObject,
    notify: VideoObserver,
    iosurface_present: Arc<RwLock<Option<IoSurfacePresenter>>>,
    pump: Arc<PumpSignal>,
) -> JoinHandle<()> {
    const PUMP_INTERVAL: Duration = Duration::from_micros(8_333);
    const BUFFER_CHECK_INTERVAL: Duration = Duration::from_millis(100);

    thread::Builder::new()
        .name("solor-macos-video".to_owned())
        .spawn(move || {
            let mut last_buffering: Option<u8> = None;
            let mut last_buffer_check = Instant::now() - BUFFER_CHECK_INTERVAL;
            let mut next_deadline: Option<Instant> = None;
            loop {
                let (playing, force_frame, shutdown) = {
                    let Ok(mut guard) = pump.lock.lock() else {
                        break;
                    };
                    while !guard.playing && !guard.force_frame && !guard.shutdown {
                        next_deadline = None;
                        let Ok(next) = pump.cvar.wait(guard) else {
                            return;
                        };
                        guard = next;
                    }
                    let res = (guard.playing, guard.force_frame, guard.shutdown);
                    guard.force_frame = false;
                    res
                };
                if shutdown {
                    break;
                }
                let _ = try_copy_current_frame(
                    player.as_ref(),
                    video_output.as_ref(),
                    &notify,
                    &iosurface_present,
                    force_frame,
                );
                if playing {
                    let now = Instant::now();
                    if now.duration_since(last_buffer_check) >= BUFFER_CHECK_INTERVAL {
                        last_buffer_check = now;
                        #[allow(unsafe_code)]
                        // SAFETY: Reads atomic buffering status flags on `AVPlayerItem`.
                        let (empty, likely): (bool, bool) = unsafe {
                            let e: Bool = msg_send![item.as_ref(), isPlaybackBufferEmpty];
                            let l: Bool = msg_send![item.as_ref(), isPlaybackLikelyToKeepUp];
                            (e.as_bool(), l.as_bool())
                        };
                        let level = if empty && !likely {
                            Some(0_u8)
                        } else if likely {
                            Some(100_u8)
                        } else {
                            None
                        };
                        if let Some(level) = level
                            && last_buffering != Some(level)
                        {
                            last_buffering = Some(level);
                            notify(VideoEvent::Buffering(level));
                        }
                    }
                    let target = next_deadline.unwrap_or(now) + PUMP_INTERVAL;
                    let after_copy = Instant::now();
                    if let Some(remaining) = target.checked_duration_since(after_copy) {
                        thread::sleep(remaining);
                        next_deadline = Some(target);
                    } else if after_copy.duration_since(target) > PUMP_INTERVAL * 2 {
                        next_deadline = Some(after_copy);
                    } else {
                        next_deadline = Some(target);
                    }
                }
            }
        })
        .unwrap_or_else(|err| {
            panic!("failed to spawn solor-macos-video pump thread: {err}");
        })
}
