use super::MediaSession;
use anyhow::Result;
use block2::RcBlock;
use futures_channel::mpsc;
use futures_util::{
    Stream, StreamExt,
    future::{Either, select},
};
use objc2::{
    AnyThread, DefinedClass, Message as _, define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, NSObject},
    sel,
};
#[cfg(target_os = "macos")]
use objc2_app_kit::NSImage;
#[cfg(target_os = "ios")]
use objc2_core_foundation::CGSize;
#[cfg(target_os = "macos")]
use objc2_foundation::NSSize;
use objc2_foundation::{
    NSArray, NSData, NSDictionary, NSInteger, NSNumber, NSObjectProtocol, NSString, NSUInteger,
};
#[cfg(target_os = "ios")]
use objc2_ui_kit::UIImage;
use solor_media_core::{MediaArtwork, MediaCommand, Playback, PlaybackState, PlaybackTimeline};
use std::{
    cell::RefCell,
    pin::pin,
    sync::{Arc, Mutex},
    time::Duration,
};

#[allow(unsafe_code)]
#[link(name = "MediaPlayer", kind = "framework")]
unsafe extern "C" {
    static MPMediaItemPropertyTitle: &'static NSString;
    static MPMediaItemPropertyAlbumTitle: &'static NSString;
    static MPMediaItemPropertyArtist: &'static NSString;
    static MPMediaItemPropertyPlaybackDuration: &'static NSString;
    static MPMediaItemPropertyArtwork: &'static NSString;
    static MPNowPlayingInfoPropertyElapsedPlaybackTime: &'static NSString;
    static MPNowPlayingInfoPropertyPlaybackRate: &'static NSString;
    static MPNowPlayingInfoPropertyDefaultPlaybackRate: &'static NSString;
    static MPNowPlayingInfoPropertyIsLiveStream: &'static NSString;
}

pub(crate) const MP_STATE_UNKNOWN: usize = 0;
pub(crate) const MP_STATE_PLAYING: usize = 1;
pub(crate) const MP_STATE_PAUSED: usize = 2;
pub(crate) const MP_STATE_STOPPED: usize = 3;

const MP_STATUS_SUCCESS: NSInteger = 0;
const MP_STATUS_NO_ACTIONABLE_ITEM: NSInteger = 110;

const RATE_PRESETS: [f64; 6] = [0.5, 0.75, 1.0, 1.25, 1.5, 2.0];

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum IncomingRemoteCommand {
    Play,
    Pause,
    Toggle,
    Stop,
    Next,
    Previous,
    Seek(Duration),
    Rate(f64),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct NowPlayingPlan {
    pub(crate) title: String,
    pub(crate) album: Option<String>,
    pub(crate) artist: Option<String>,
    pub(crate) playback_state: usize,
    pub(crate) elapsed_secs: Option<f64>,
    pub(crate) duration_secs: Option<f64>,
    pub(crate) playback_rate: f64,
    pub(crate) default_rate: f64,
    pub(crate) is_live_stream: bool,
    pub(crate) supported_rates: Vec<f64>,
    pub(crate) enable_play: bool,
    pub(crate) enable_pause: bool,
    pub(crate) enable_toggle: bool,
    pub(crate) enable_stop: bool,
    pub(crate) enable_next: bool,
    pub(crate) enable_previous: bool,
    pub(crate) enable_seek: bool,
    pub(crate) enable_rate: bool,
}

pub(crate) fn build_now_playing_plan(
    session_name: &str,
    snapshot: &Playback,
    timeline: Option<PlaybackTimeline>,
) -> NowPlayingPlan {
    let tags = &snapshot.metadata;
    let title = tags
        .title
        .clone()
        .or_else(|| {
            snapshot
                .source
                .as_ref()
                .map(|source| source.display_name().into_owned())
        })
        .unwrap_or_else(|| session_name.to_owned());
    let album = tags.album.clone();
    let artist = (!tags.artists.is_empty()).then(|| tags.artists.join(", "));
    let playback_state = match snapshot.state {
        PlaybackState::Playing => MP_STATE_PLAYING,
        PlaybackState::Paused => MP_STATE_PAUSED,
        PlaybackState::Loading => MP_STATE_UNKNOWN,
        PlaybackState::Idle
        | PlaybackState::Stopped
        | PlaybackState::Ended
        | PlaybackState::Failed(_) => MP_STATE_STOPPED,
    };
    let playback_rate = if snapshot.state == PlaybackState::Playing {
        snapshot.rate
    } else {
        0.0
    };
    let default_rate = snapshot.rate;
    let elapsed_secs = timeline.map(|sample| sample.position.as_secs_f64());
    let duration_secs = timeline
        .and_then(|sample| sample.duration)
        .map(|duration| duration.as_secs_f64());
    let is_live_stream = timeline.is_some_and(|sample| sample.duration.is_none());

    let mut supported_rates: Vec<f64> = RATE_PRESETS
        .iter()
        .copied()
        .filter(|rate| snapshot.rate_range.contains(rate))
        .collect();
    if supported_rates.is_empty() {
        supported_rates.push(snapshot.rate);
    }

    let caps = snapshot.capabilities;
    NowPlayingPlan {
        title,
        album,
        artist,
        playback_state,
        elapsed_secs,
        duration_secs,
        playback_rate,
        default_rate,
        is_live_stream,
        supported_rates,
        enable_play: caps.play,
        enable_pause: caps.pause,
        enable_toggle: caps.play || caps.pause,
        enable_stop: caps.stop,
        enable_next: caps.next,
        enable_previous: caps.previous,
        enable_seek: caps.seek
            && timeline.is_some_and(|sample| sample.seekable && sample.duration.is_some()),
        enable_rate: snapshot.rate_range.start() < snapshot.rate_range.end(),
    }
}

pub(crate) fn resolve_remote_command(
    incoming: IncomingRemoteCommand,
    snapshot: &Playback,
) -> Option<MediaCommand> {
    let caps = snapshot.capabilities;
    match incoming {
        IncomingRemoteCommand::Play => caps.play.then_some(MediaCommand::Play),
        IncomingRemoteCommand::Pause => caps.pause.then_some(MediaCommand::Pause),
        IncomingRemoteCommand::Toggle => {
            let allowed = if snapshot.state == PlaybackState::Playing {
                caps.pause
            } else {
                caps.play
            };
            allowed.then_some(MediaCommand::Toggle)
        }
        IncomingRemoteCommand::Stop => caps.stop.then_some(MediaCommand::Stop),
        IncomingRemoteCommand::Next => caps.next.then_some(MediaCommand::Next),
        IncomingRemoteCommand::Previous => caps.previous.then_some(MediaCommand::Previous),
        IncomingRemoteCommand::Rate(rate) => {
            (rate.is_finite() && rate > 0.0 && snapshot.rate_range.contains(&rate))
                .then_some(MediaCommand::Rate(rate))
        }
        IncomingRemoteCommand::Seek(position) => {
            if !caps.seek || snapshot.seekable != Some(true) {
                return None;
            }
            let source = snapshot.source.as_ref()?;
            let clamped = match snapshot.duration {
                Some(duration) => position.min(duration),
                None => position,
            };
            Some(MediaCommand::Seek(source.clone(), clamped))
        }
    }
}

struct TargetIvars {
    sender: Mutex<Option<mpsc::UnboundedSender<IncomingRemoteCommand>>>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = AnyThread]
    #[ivars = TargetIvars]
    struct SolorMediaCommandTarget;

    unsafe impl NSObjectProtocol for SolorMediaCommandTarget {}

    impl SolorMediaCommandTarget {
        #[unsafe(method(handlePlay:))]
        fn handle_play(&self, _event: &AnyObject) -> NSInteger {
            self.dispatch(IncomingRemoteCommand::Play)
        }

        #[unsafe(method(handlePause:))]
        fn handle_pause(&self, _event: &AnyObject) -> NSInteger {
            self.dispatch(IncomingRemoteCommand::Pause)
        }

        #[unsafe(method(handleTogglePlayPause:))]
        fn handle_toggle_play_pause(&self, _event: &AnyObject) -> NSInteger {
            self.dispatch(IncomingRemoteCommand::Toggle)
        }

        #[unsafe(method(handleStop:))]
        fn handle_stop(&self, _event: &AnyObject) -> NSInteger {
            self.dispatch(IncomingRemoteCommand::Stop)
        }

        #[unsafe(method(handleNextTrack:))]
        fn handle_next_track(&self, _event: &AnyObject) -> NSInteger {
            self.dispatch(IncomingRemoteCommand::Next)
        }

        #[unsafe(method(handlePreviousTrack:))]
        fn handle_previous_track(&self, _event: &AnyObject) -> NSInteger {
            self.dispatch(IncomingRemoteCommand::Previous)
        }

        #[unsafe(method(handleChangePlaybackPosition:))]
        fn handle_change_playback_position(&self, event: &AnyObject) -> NSInteger {
            #[allow(unsafe_code)]
            // SAFETY: `event` is `MPChangePlaybackPositionCommandEvent` dispatched by
            // `MPRemoteCommandCenter` for `changePlaybackPositionCommand`.
            let pos: f64 = unsafe { msg_send![event, positionTime] };
            if !pos.is_finite() || pos < 0.0 {
                return MP_STATUS_NO_ACTIONABLE_ITEM;
            }
            self.dispatch(IncomingRemoteCommand::Seek(Duration::from_secs_f64(pos)))
        }

        #[unsafe(method(handleChangePlaybackRate:))]
        fn handle_change_playback_rate(&self, event: &AnyObject) -> NSInteger {
            #[allow(unsafe_code)]
            // SAFETY: `event` is `MPChangePlaybackRateCommandEvent` dispatched by
            // `MPRemoteCommandCenter` for `changePlaybackRateCommand`.
            let rate: f32 = unsafe { msg_send![event, playbackRate] };
            let rate = f64::from(rate);
            if !rate.is_finite() || rate <= 0.0 {
                return MP_STATUS_NO_ACTIONABLE_ITEM;
            }
            self.dispatch(IncomingRemoteCommand::Rate(rate))
        }
    }
);

impl SolorMediaCommandTarget {
    fn new(sender: mpsc::UnboundedSender<IncomingRemoteCommand>) -> Retained<Self> {
        let allocated = Self::alloc().set_ivars(TargetIvars {
            sender: Mutex::new(Some(sender)),
        });
        #[allow(unsafe_code)]
        // SAFETY: `NSObject::init` initializes a freshly allocated `SolorMediaCommandTarget`.
        unsafe {
            msg_send![super(allocated), init]
        }
    }

    fn dispatch(&self, cmd: IncomingRemoteCommand) -> NSInteger {
        let guard = match self.ivars().sender.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        let Some(sender) = guard.as_ref() else {
            return MP_STATUS_NO_ACTIONABLE_ITEM;
        };
        if sender.unbounded_send(cmd).is_ok() {
            MP_STATUS_SUCCESS
        } else {
            MP_STATUS_NO_ACTIONABLE_ITEM
        }
    }

    fn detach(&self) {
        let mut guard = match self.ivars().sender.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        *guard = None;
    }
}

struct MacMediaControlsGuard {
    target: Retained<SolorMediaCommandTarget>,
}

impl MacMediaControlsGuard {
    fn new(sender: mpsc::UnboundedSender<IncomingRemoteCommand>) -> Self {
        let target = SolorMediaCommandTarget::new(sender);
        #[allow(unsafe_code)]
        // SAFETY: Registers `target` selectors on the shared `MPRemoteCommandCenter` singleton
        // commands with matching parameter signatures (`MPRemoteCommandEvent* -> NSInteger`).
        unsafe {
            let center: Retained<AnyObject> =
                msg_send![objc2::class!(MPRemoteCommandCenter), sharedCommandCenter];
            for (getter, action) in [
                (sel!(playCommand), sel!(handlePlay:)),
                (sel!(pauseCommand), sel!(handlePause:)),
                (sel!(togglePlayPauseCommand), sel!(handleTogglePlayPause:)),
                (sel!(stopCommand), sel!(handleStop:)),
                (sel!(nextTrackCommand), sel!(handleNextTrack:)),
                (sel!(previousTrackCommand), sel!(handlePreviousTrack:)),
                (
                    sel!(changePlaybackPositionCommand),
                    sel!(handleChangePlaybackPosition:),
                ),
                (
                    sel!(changePlaybackRateCommand),
                    sel!(handleChangePlaybackRate:),
                ),
            ] {
                let cmd: Retained<AnyObject> = msg_send![&*center, performSelector: getter];
                let _: () = msg_send![&*cmd, setEnabled: false];
                let _: () = msg_send![&*cmd, addTarget: &*target, action: action];
            }
        }
        Self { target }
    }

    fn clear(&self) {
        #[allow(unsafe_code)]
        // SAFETY: Clears `MPNowPlayingInfoCenter.defaultCenter` and disables all commands
        // on `MPRemoteCommandCenter.sharedCommandCenter`.
        unsafe {
            let info_center: Retained<AnyObject> =
                msg_send![objc2::class!(MPNowPlayingInfoCenter), defaultCenter];
            let nil_info: Option<&NSDictionary<NSString, AnyObject>> = None;
            let _: () = msg_send![&*info_center, setNowPlayingInfo: nil_info];
            let _: () = msg_send![&*info_center, setPlaybackState: MP_STATE_STOPPED as NSUInteger];

            let cmd_center: Retained<AnyObject> =
                msg_send![objc2::class!(MPRemoteCommandCenter), sharedCommandCenter];
            for getter in [
                sel!(playCommand),
                sel!(pauseCommand),
                sel!(togglePlayPauseCommand),
                sel!(stopCommand),
                sel!(nextTrackCommand),
                sel!(previousTrackCommand),
                sel!(changePlaybackPositionCommand),
                sel!(changePlaybackRateCommand),
            ] {
                let cmd: Retained<AnyObject> = msg_send![&*cmd_center, performSelector: getter];
                let _: () = msg_send![&*cmd, setEnabled: false];
            }
        }
    }

    fn apply_plan(&self, plan: &NowPlayingPlan, artwork: Option<&AnyObject>) {
        let mut owned_keys: Vec<&NSString> = Vec::new();
        let mut owned_vals: Vec<Retained<AnyObject>> = Vec::new();

        #[allow(unsafe_code)]
        // SAFETY: The `MP*Property*` statics are immutable system `NSString*` constants
        // exported by `MediaPlayer.framework`.
        unsafe {
            let title = NSString::from_str(&plan.title);
            owned_keys.push(MPMediaItemPropertyTitle);
            owned_vals.push((&*title as &AnyObject).retain());

            if let Some(album) = &plan.album {
                let ns_album = NSString::from_str(album);
                owned_keys.push(MPMediaItemPropertyAlbumTitle);
                owned_vals.push((&*ns_album as &AnyObject).retain());
            }
            if let Some(artist) = &plan.artist {
                let ns_artist = NSString::from_str(artist);
                owned_keys.push(MPMediaItemPropertyArtist);
                owned_vals.push((&*ns_artist as &AnyObject).retain());
            }
            if let Some(elapsed) = plan.elapsed_secs {
                let num = NSNumber::numberWithDouble(elapsed);
                owned_keys.push(MPNowPlayingInfoPropertyElapsedPlaybackTime);
                owned_vals.push((&*num as &AnyObject).retain());
            }
            if let Some(duration) = plan.duration_secs {
                let num = NSNumber::numberWithDouble(duration);
                owned_keys.push(MPMediaItemPropertyPlaybackDuration);
                owned_vals.push((&*num as &AnyObject).retain());
            }

            let rate_num = NSNumber::numberWithDouble(plan.playback_rate);
            owned_keys.push(MPNowPlayingInfoPropertyPlaybackRate);
            owned_vals.push((&*rate_num as &AnyObject).retain());

            let default_rate_num = NSNumber::numberWithDouble(plan.default_rate);
            owned_keys.push(MPNowPlayingInfoPropertyDefaultPlaybackRate);
            owned_vals.push((&*default_rate_num as &AnyObject).retain());

            let live_num = NSNumber::numberWithBool(plan.is_live_stream);
            owned_keys.push(MPNowPlayingInfoPropertyIsLiveStream);
            owned_vals.push((&*live_num as &AnyObject).retain());

            if let Some(artwork) = artwork {
                owned_keys.push(MPMediaItemPropertyArtwork);
                owned_vals.push(artwork.retain());
            }

            let val_refs: Vec<&AnyObject> = owned_vals.iter().map(|v| &**v).collect();
            let info_dict = NSDictionary::from_slices(&owned_keys, &val_refs);

            let info_center: Retained<AnyObject> =
                msg_send![objc2::class!(MPNowPlayingInfoCenter), defaultCenter];
            let _: () = msg_send![&*info_center, setNowPlayingInfo: Some(&*info_dict)];
            let _: () =
                msg_send![&*info_center, setPlaybackState: plan.playback_state as NSUInteger];

            let cmd_center: Retained<AnyObject> =
                msg_send![objc2::class!(MPRemoteCommandCenter), sharedCommandCenter];
            for (getter, enabled) in [
                (sel!(playCommand), plan.enable_play),
                (sel!(pauseCommand), plan.enable_pause),
                (sel!(togglePlayPauseCommand), plan.enable_toggle),
                (sel!(stopCommand), plan.enable_stop),
                (sel!(nextTrackCommand), plan.enable_next),
                (sel!(previousTrackCommand), plan.enable_previous),
                (sel!(changePlaybackPositionCommand), plan.enable_seek),
                (sel!(changePlaybackRateCommand), plan.enable_rate),
            ] {
                let cmd: Retained<AnyObject> = msg_send![&*cmd_center, performSelector: getter];
                let _: () = msg_send![&*cmd, setEnabled: enabled];
            }

            if plan.enable_rate {
                let rate_cmd: Retained<AnyObject> =
                    msg_send![&*cmd_center, changePlaybackRateCommand];
                let nums: Vec<Retained<NSNumber>> = plan
                    .supported_rates
                    .iter()
                    .map(|&r| NSNumber::numberWithDouble(r))
                    .collect();
                let refs: Vec<&NSNumber> = nums.iter().map(|n| &**n).collect();
                let rate_array = NSArray::from_slice(&refs);
                let _: () = msg_send![&*rate_cmd, setSupportedPlaybackRates: &*rate_array];
            }
        }
    }
}

impl Drop for MacMediaControlsGuard {
    fn drop(&mut self) {
        self.target.detach();
        #[allow(unsafe_code)]
        // SAFETY: Removes `self.target` from all registered `MPRemoteCommandCenter` commands,
        // disables them, and clears `MPNowPlayingInfoCenter.defaultCenter`.
        unsafe {
            let cmd_center: Retained<AnyObject> =
                msg_send![objc2::class!(MPRemoteCommandCenter), sharedCommandCenter];
            for getter in [
                sel!(playCommand),
                sel!(pauseCommand),
                sel!(togglePlayPauseCommand),
                sel!(stopCommand),
                sel!(nextTrackCommand),
                sel!(previousTrackCommand),
                sel!(changePlaybackPositionCommand),
                sel!(changePlaybackRateCommand),
            ] {
                let cmd: Retained<AnyObject> = msg_send![&*cmd_center, performSelector: getter];
                let _: () = msg_send![&*cmd, removeTarget: &*self.target];
                let _: () = msg_send![&*cmd, setEnabled: false];
            }
            let info_center: Retained<AnyObject> =
                msg_send![objc2::class!(MPNowPlayingInfoCenter), defaultCenter];
            let nil_info: Option<&NSDictionary<NSString, AnyObject>> = None;
            let _: () = msg_send![&*info_center, setNowPlayingInfo: nil_info];
            let _: () = msg_send![&*info_center, setPlaybackState: MP_STATE_STOPPED as NSUInteger];
        }
    }
}

#[cfg(target_os = "macos")]
fn build_media_artwork(snapshot: &Playback) -> Option<Retained<AnyObject>> {
    let image = match &snapshot.artwork {
        MediaArtwork::Bytes(bytes) => {
            let data = NSData::with_bytes(bytes);
            NSImage::initWithData(NSImage::alloc(), &data)
        }
        MediaArtwork::Automatic => snapshot.metadata.cover.as_deref().and_then(|bytes| {
            let data = NSData::with_bytes(bytes);
            NSImage::initWithData(NSImage::alloc(), &data)
        }),
        MediaArtwork::Url(url) => {
            if url.scheme() != "file" {
                return None;
            }
            let path = url.to_file_path().ok()?;
            let path_str = path.to_str()?;
            NSImage::initWithContentsOfFile(NSImage::alloc(), &NSString::from_str(path_str))
        }
    }?;

    let bounds = image.size();
    if bounds.width <= 0.0 || bounds.height <= 0.0 {
        return None;
    }

    let handler = RcBlock::new(move |_requested: NSSize| -> *mut NSImage {
        Retained::autorelease_ptr(image.clone())
    });
    #[allow(unsafe_code)]
    // SAFETY: `MPMediaItemArtwork::initWithBoundsSize:requestHandler:` copies/retains `handler`,
    // which returns a valid autoreleased `NSImage*`.
    let artwork: Option<Retained<AnyObject>> = unsafe {
        let alloc: objc2::rc::Allocated<AnyObject> =
            msg_send![objc2::class!(MPMediaItemArtwork), alloc];
        msg_send![alloc, initWithBoundsSize: bounds, requestHandler: &*handler]
    };
    artwork
}

#[cfg(target_os = "ios")]
fn build_media_artwork(snapshot: &Playback) -> Option<Retained<AnyObject>> {
    let image = match &snapshot.artwork {
        MediaArtwork::Bytes(bytes) => {
            let data = NSData::with_bytes(bytes);
            UIImage::imageWithData(&data)
        }
        MediaArtwork::Automatic => snapshot.metadata.cover.as_deref().and_then(|bytes| {
            let data = NSData::with_bytes(bytes);
            UIImage::imageWithData(&data)
        }),
        MediaArtwork::Url(url) => {
            if url.scheme() != "file" {
                return None;
            }
            let path = url.to_file_path().ok()?;
            let path_str = path.to_str()?;
            UIImage::imageWithContentsOfFile(&NSString::from_str(path_str))
        }
    }?;

    #[allow(unsafe_code)]
    // SAFETY: `image` is a valid retained `UIImage` whose logical `size` getter is thread-safe.
    let bounds = unsafe { image.size() };
    if bounds.width <= 0.0 || bounds.height <= 0.0 {
        return None;
    }

    let handler = RcBlock::new(move |_requested: CGSize| -> *mut UIImage {
        Retained::autorelease_ptr(image.clone())
    });
    #[allow(unsafe_code)]
    // SAFETY: `MPMediaItemArtwork::initWithBoundsSize:requestHandler:` copies/retains `handler`,
    // which returns a valid autoreleased `UIImage*`.
    let artwork: Option<Retained<AnyObject>> = unsafe {
        let alloc: objc2::rc::Allocated<AnyObject> =
            msg_send![objc2::class!(MPMediaItemArtwork), alloc];
        msg_send![alloc, initWithBoundsSize: bounds, requestHandler: &*handler]
    };
    artwork
}

pub(super) async fn publish(
    session: MediaSession,
    updates: impl Stream<Item = Playback>,
    on_command: impl Fn(MediaCommand) -> Result<()> + 'static,
    is_current: impl Fn(&Playback) -> bool + 'static,
) -> Result<()> {
    let _ = &session.id;
    let mut updates = pin!(updates);
    let (cmd_tx, mut cmd_rx) = mpsc::unbounded();
    let guard = MacMediaControlsGuard::new(cmd_tx);
    let latest: RefCell<Option<Playback>> = RefCell::new(None);
    let mut cached_artwork: Option<Retained<AnyObject>> = None;

    loop {
        let event = match select(updates.next(), cmd_rx.next()).await {
            Either::Left((snapshot, _)) => match snapshot {
                Some(snapshot) => Either::Left(snapshot),
                None => break,
            },
            Either::Right((cmd, _)) => match cmd {
                Some(cmd) => Either::Right(cmd),
                None => break,
            },
        };

        match event {
            Either::Left(snapshot) => {
                if !is_current(&snapshot) {
                    continue;
                }
                if snapshot.source.is_none() {
                    latest.replace(None);
                    cached_artwork = None;
                    guard.clear();
                    continue;
                }

                let previous = latest.borrow().clone();
                let new_source = previous
                    .as_ref()
                    .is_none_or(|old| !snapshot.same_source(old));
                let state_changed = new_source
                    || previous.as_ref().is_none_or(|old| {
                        snapshot.state != old.state
                            || snapshot.capabilities != old.capabilities
                            || snapshot.rate != old.rate
                            || snapshot.rate_range != old.rate_range
                            || snapshot.timeline_revision != old.timeline_revision
                            || snapshot.duration != old.duration
                    });
                let metadata_changed = new_source
                    || previous.as_ref().is_none_or(|old| {
                        !Arc::ptr_eq(&snapshot.metadata, &old.metadata)
                            || snapshot.artwork != old.artwork
                    });

                let mut timeline = snapshot.timeline_anchor();
                if state_changed
                    && matches!(
                        snapshot.state,
                        PlaybackState::Paused | PlaybackState::Playing | PlaybackState::Ended
                    )
                    && let Some(clock) = &session.clock
                {
                    match clock().await {
                        Ok(sample) => timeline = sample.or(timeline),
                        Err(error) => {
                            log::warn!("Could not read the macOS media clock: {error:#}");
                        }
                    }
                }
                if !is_current(&snapshot) {
                    continue;
                }
                if metadata_changed {
                    cached_artwork = build_media_artwork(&snapshot);
                }

                let plan = build_now_playing_plan(&session.name, &snapshot, timeline);
                guard.apply_plan(&plan, cached_artwork.as_deref());
                latest.replace(Some(snapshot));
            }
            Either::Right(incoming) => {
                let snapshot = latest.borrow().clone();
                if let Some(snapshot) = snapshot.as_ref().filter(|s| is_current(s))
                    && let Some(cmd) = resolve_remote_command(incoming, snapshot)
                    && let Err(error) = on_command(cmd)
                {
                    log::warn!("Could not apply macOS media command: {error:#}");
                }
            }
        }
    }

    Ok(())
}

#[cfg(test)]
#[path = "../../tests/unit/macos_controls.rs"]
mod tests;
