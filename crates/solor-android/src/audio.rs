#[cfg(feature = "video")]
#[path = "video_extract.rs"]
mod video_extract;

use crate::bridge::{call, method, scoped_jni};
use anyhow::{Context, Result, bail, ensure};
use jni::{
    JNIEnv, JavaVM, NativeMethod,
    objects::{GlobalRef, JByteArray, JClass, JObject, JString, JValue},
    sys::{jboolean, jint, jlong},
};
#[cfg(feature = "video")]
use solor_media_core::{
    AndroidVideoFrame, SeekMode, VideoBackend, VideoEvent, VideoFrameExtractor, VideoObserver,
    VideoOpenCancellation, VideoSession,
};
use solor_media_core::{
    AudioBackend, AudioSession, MediaSource, PlaybackObserver, PlaybackState, PlaybackTimeline,
    TrackMetadata,
};
use std::{
    collections::HashMap,
    ffi::c_void,
    path::Path,
    sync::{
        Arc, LazyLock, Mutex, Weak,
        atomic::{AtomicI64, Ordering},
    },
    time::Duration,
};

static HOST: Mutex<Option<Arc<Host>>> = Mutex::new(None);
static SESSIONS: LazyLock<Mutex<HashMap<i64, Weak<SessionState>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_ID: AtomicI64 = AtomicI64::new(1);

struct Host {
    vm: JavaVM,
    object: GlobalRef,
}

pub(super) fn bind(env: &mut JNIEnv<'_>, view: &JObject<'_>) -> Result<()> {
    let host = env
        .call_method(
            view,
            "audioPlaybackHost",
            "()Ldev/solor/android/AudioPlaybackHost;",
            &[],
        )?
        .l()?;
    let host = Host {
        vm: env.get_java_vm()?,
        object: env.new_global_ref(host)?,
    };
    *HOST.lock().unwrap() = Some(Arc::new(host));
    Ok(())
}

pub(super) fn unbind() {
    HOST.lock().unwrap().take();
}

pub(super) fn methods() -> impl IntoIterator<Item = NativeMethod> {
    [
        method(
            "audioState",
            "(JIJJZZZLjava/lang/String;)V",
            audio_state as *mut c_void,
        ),
        method(
            "audioMetadata",
            "(JLjava/lang/String;Ljava/lang/String;Ljava/lang/String;[B)V",
            audio_metadata as *mut c_void,
        ),
        #[cfg(feature = "video")]
        method("videoFrame", "(JIIJZ[B)V", video_frame as *mut c_void),
    ]
}

/// Plays local audio using the Android Activity's native media host.
pub struct SystemAudioBackend;

impl AudioBackend for SystemAudioBackend {
    fn open(
        &mut self,
        source: &MediaSource,
        notify: PlaybackObserver,
    ) -> Result<Box<dyn AudioSession>> {
        Ok(Box::new(Session::open(
            source,
            Observer::Audio(notify),
            false,
        )?))
    }
}

enum Observer {
    Audio(PlaybackObserver),
    #[cfg(feature = "video")]
    Video(VideoObserver),
}

impl Session {
    fn open(source: &MediaSource, notify: Observer, video: bool) -> Result<Self> {
        let (location, document) = local_location(source)?;
        let host = HOST
            .lock()
            .unwrap()
            .clone()
            .context("Android media host is unavailable")?;
        let state = Arc::new(SessionState {
            notify,
            snapshot: Mutex::new(Snapshot {
                state: PlaybackState::Loading,
                timeline: None,
                timeline_observer: None,
                seek_observer: None,
                metadata: None,
                metadata_observer: None,
            }),
        });
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let player = {
            let mut env = host.vm.attach_current_thread()?;
            SESSIONS.lock().unwrap().insert(id, Arc::downgrade(&state));
            scoped_jni(&mut env, "opening Android media", |env| {
                let location = env.new_string(location)?;
                let player = env
                    .call_method(
                        &host.object,
                        "open",
                        "(JLjava/lang/String;ZZ)Ldev/solor/android/AudioPlayback;",
                        &[
                            JValue::Long(id),
                            JValue::Object(&location),
                            JValue::Bool(document.into()),
                            JValue::Bool(video.into()),
                        ],
                    )?
                    .l()?;
                ensure!(!player.is_null(), "Android media host is closed");
                Ok(env.new_global_ref(player)?)
            })
        };
        match player {
            Ok(player) => Ok(Self {
                host,
                player,
                state,
                id,
                _source: source.clone(),
            }),
            Err(error) => {
                SESSIONS.lock().unwrap().remove(&id);
                Err(error)
            }
        }
    }
}

fn local_location(source: &MediaSource) -> Result<(String, bool)> {
    let path = match source {
        MediaSource::File(path) => path,
        MediaSource::Handle(file) => match file.path() {
            Some(path) => path,
            None => {
                let uri = file
                    .url()
                    .context("media file has no Android document URI")?;
                ensure!(
                    uri.starts_with("content://"),
                    "Android media requires a content URI"
                );
                return Ok((uri.to_owned(), true));
            }
        },
        MediaSource::Url(_) => bail!("Android media requires a local file"),
    };
    let path = std::path::absolute(path)?;
    let text = Path::to_str(&path).context("Android media path is not Unicode")?;
    Ok((text.to_owned(), false))
}

type TimelineObserver = Arc<dyn Fn(PlaybackTimeline) + Send + Sync>;
type MetadataObserver = Arc<dyn Fn(Arc<TrackMetadata>) + Send + Sync>;

struct Snapshot {
    state: PlaybackState,
    timeline: Option<PlaybackTimeline>,
    timeline_observer: Option<TimelineObserver>,
    seek_observer: Option<TimelineObserver>,
    metadata: Option<Arc<TrackMetadata>>,
    metadata_observer: Option<MetadataObserver>,
}

struct SessionState {
    notify: Observer,
    snapshot: Mutex<Snapshot>,
}

impl SessionState {
    fn report(
        &self,
        state: PlaybackState,
        timeline: Option<PlaybackTimeline>,
        seek_completed: bool,
        suspended: bool,
    ) {
        let (state_changed, timeline_changed, position_changed, timeline_observer, seek_observer) = {
            let mut snapshot = self.snapshot.lock().unwrap();
            let state_changed = snapshot.state != state;
            let new_capabilities = |reading: PlaybackTimeline| (reading.duration, reading.seekable);
            let timeline_changed =
                snapshot.timeline.map(new_capabilities) != timeline.map(new_capabilities);
            let position_changed = snapshot.timeline.map(|reading| reading.position)
                != timeline.map(|reading| reading.position);
            if state_changed {
                snapshot.state = state.clone();
            }
            snapshot.timeline = timeline;
            let timeline_observer = if timeline_changed {
                snapshot.timeline_observer.clone()
            } else {
                None
            };
            let seek_observer = if seek_completed {
                snapshot.seek_observer.clone()
            } else {
                None
            };
            (
                state_changed,
                timeline_changed,
                position_changed,
                timeline_observer,
                seek_observer,
            )
        };
        if let (Some(notify), Some(timeline)) = (timeline_observer, timeline) {
            notify(timeline);
        }
        match &self.notify {
            Observer::Audio(notify) => {
                if state_changed {
                    notify(state);
                }
                let _ = (timeline_changed, position_changed, suspended);
            }
            #[cfg(feature = "video")]
            Observer::Video(notify) => {
                if let Some(timeline) = timeline.filter(|_| timeline_changed) {
                    notify(VideoEvent::Timeline(timeline));
                }
                if let Some(timeline) = timeline.filter(|_| position_changed) {
                    notify(VideoEvent::AndroidPosition(timeline.position));
                }
                if suspended {
                    notify(VideoEvent::Suspended);
                } else if state_changed {
                    notify(VideoEvent::State(state));
                }
            }
        }
        if let (Some(notify), Some(timeline)) = (seek_observer, timeline) {
            notify(timeline);
        }
    }
}

extern "system" fn audio_state(
    mut env: JNIEnv<'_>,
    _: JClass<'_>,
    id: jlong,
    phase: jint,
    position: jlong,
    duration: jlong,
    seekable: jboolean,
    seek_completed: jboolean,
    suspended: jboolean,
    error: JString<'_>,
) {
    call(&mut env, |env| {
        let session = SESSIONS.lock().unwrap().get(&id).and_then(Weak::upgrade);
        let Some(session) = session else {
            return Ok(());
        };
        let state = match phase {
            0 => PlaybackState::Loading,
            1 => PlaybackState::Paused,
            2 => PlaybackState::Playing,
            3 => PlaybackState::Stopped,
            4 => PlaybackState::Ended,
            5 => {
                let error = env.get_string(&error)?.into();
                PlaybackState::Failed(error)
            }
            _ => bail!("invalid Android audio playback state {phase}"),
        };
        let timeline = millis(position).map(|position| PlaybackTimeline {
            position,
            duration: millis(duration),
            seekable: seekable != 0,
        });
        session.report(state, timeline, seek_completed != 0, suspended != 0);
        Ok(())
    });
}

#[cfg(feature = "video")]
extern "system" fn video_frame(
    mut env: JNIEnv<'_>,
    _: JClass<'_>,
    id: jlong,
    width: jint,
    height: jint,
    timestamp: jlong,
    live: jboolean,
    pixels: JByteArray<'_>,
) {
    call(&mut env, |env| {
        let state = SESSIONS.lock().unwrap().get(&id).and_then(Weak::upgrade);
        let Some(SessionState {
            notify: Observer::Video(notify),
            ..
        }) = state.as_deref()
        else {
            return Ok(());
        };
        let width = u32::try_from(width)?;
        let height = u32::try_from(height)?;
        ensure!(
            width > 0 && height > 0,
            "invalid Android video frame dimensions"
        );
        let rgba = if pixels.is_null() {
            None
        } else {
            let size = width
                .checked_mul(height)
                .and_then(|area| area.checked_mul(4));
            ensure!(
                size == u32::try_from(env.get_array_length(&pixels)?).ok(),
                "invalid Android video pixel buffer"
            );
            Some(env.convert_byte_array(&pixels)?.into())
        };
        notify(VideoEvent::AndroidFrame {
            frame: AndroidVideoFrame {
                session: id,
                width,
                height,
                live: live != 0,
                rgba,
            },
            timestamp: millis(timestamp),
        });
        Ok(())
    });
}

extern "system" fn audio_metadata(
    mut env: JNIEnv<'_>,
    _: JClass<'_>,
    id: jlong,
    title: JString<'_>,
    artist: JString<'_>,
    album: JString<'_>,
    cover: JByteArray<'_>,
) {
    call(&mut env, |env| {
        let session = SESSIONS.lock().unwrap().get(&id).and_then(Weak::upgrade);
        let Some(session) = session else {
            return Ok(());
        };
        let mut text = |value: &JString<'_>| -> Result<Option<String>> {
            if value.is_null() {
                return Ok(None);
            }
            let value: String = env.get_string(value)?.into();
            Ok((!value.trim().is_empty()).then_some(value))
        };
        let metadata = Arc::new(TrackMetadata {
            title: text(&title)?,
            artists: text(&artist)?.into_iter().collect(),
            album: text(&album)?,
            cover: (!cover.is_null())
                .then(|| env.convert_byte_array(&cover).map(Vec::into_boxed_slice))
                .transpose()?
                .filter(|bytes| !bytes.is_empty()),
        });
        let notify = {
            let mut snapshot = session.snapshot.lock().unwrap();
            snapshot.metadata = Some(metadata.clone());
            snapshot.metadata_observer.clone()
        };
        if let Some(notify) = notify {
            notify(metadata.clone());
        }
        #[cfg(feature = "video")]
        if let Observer::Video(notify) = &session.notify {
            notify(VideoEvent::Metadata(metadata));
        }
        Ok(())
    });
}

fn millis(value: jlong) -> Option<Duration> {
    u64::try_from(value).ok().map(Duration::from_millis)
}

#[repr(i32)]
enum Command {
    Play = 0,
    Pause = 1,
    Stop = 2,
    Seek = 3,
    Volume = 4,
    Toggle = 5,
    #[cfg(feature = "video")]
    PreviewSeek = 6,
}

struct Session {
    host: Arc<Host>,
    player: GlobalRef,
    state: Arc<SessionState>,
    id: i64,
    _source: MediaSource,
}

impl Session {
    fn command(&self, command: Command, millis: i64, gain: f32) -> Result<()> {
        let mut env = self.host.vm.attach_current_thread()?;
        scoped_jni(&mut env, "controlling Android audio", |env| {
            let queued = env
                .call_method(
                    &self.player,
                    "command",
                    "(IJF)Z",
                    &[
                        JValue::Int(command as i32),
                        JValue::Long(millis),
                        JValue::Float(gain),
                    ],
                )?
                .z()?;
            ensure!(queued, "Android audio session is closed");
            Ok(())
        })
    }

    fn read_metadata(&self) -> Result<()> {
        let mut env = self.host.vm.attach_current_thread()?;
        scoped_jni(&mut env, "reading Android media metadata", |env| {
            env.call_method(&self.player, "readMetadata", "()V", &[])?;
            Ok(())
        })
    }
}

impl AudioSession for Session {
    fn metadata(&self) -> Option<Arc<TrackMetadata>> {
        self.state.snapshot.lock().unwrap().metadata.clone()
    }

    fn observe_metadata(&mut self, notify: Box<dyn Fn(Arc<TrackMetadata>) + Send + Sync>) {
        let notify: MetadataObserver = notify.into();
        let metadata = {
            let mut snapshot = self.state.snapshot.lock().unwrap();
            snapshot.metadata_observer = Some(notify.clone());
            snapshot.metadata.clone()
        };
        if let Some(metadata) = metadata {
            notify(metadata);
            return;
        }
        if let Err(error) = self.read_metadata() {
            log::warn!("Could not read Android audio metadata: {error:#}");
        }
    }

    fn timeline(&self) -> Option<PlaybackTimeline> {
        self.state.snapshot.lock().unwrap().timeline
    }

    fn playback_rate_range(&self) -> std::ops::RangeInclusive<f64> {
        // Android's Sonic time-stretch range. Individual native outputs can reject a rate.
        0.1..=6.0
    }

    fn set_playback_rate(&mut self, rate: f64) -> Result<()> {
        ensure!(
            AudioSession::playback_rate_range(self).contains(&rate),
            "unsupported Android audio playback rate {rate}"
        );
        let mut env = self.host.vm.attach_current_thread()?;
        scoped_jni(&mut env, "setting Android audio playback rate", |env| {
            env.call_method(
                &self.player,
                "setPlaybackRate",
                "(F)V",
                &[JValue::Float(rate as f32)],
            )?;
            Ok(())
        })
    }

    fn observe_timeline(&mut self, notify: Box<dyn Fn(PlaybackTimeline) + Send + Sync>) {
        self.state.snapshot.lock().unwrap().timeline_observer = Some(notify.into());
    }

    fn observe_seek_completion(&mut self, notify: Box<dyn Fn(PlaybackTimeline) + Send + Sync>) {
        self.state.snapshot.lock().unwrap().seek_observer = Some(notify.into());
    }

    fn set_volume(&mut self, volume: f32) {
        if let Err(error) = self.command(Command::Volume, 0, volume) {
            log::warn!("Could not set Android audio volume: {error:#}");
        }
    }

    fn play(&mut self) -> Result<()> {
        self.command(Command::Play, 0, 0.)
    }

    fn pause(&mut self) -> Result<()> {
        self.command(Command::Pause, 0, 0.)
    }

    fn stop(&mut self) -> Result<()> {
        self.command(Command::Stop, 0, 0.)
    }

    fn seek(&mut self, position: Duration) -> Result<()> {
        let millis = i64::try_from(position.as_millis()).unwrap_or(i64::MAX);
        self.command(Command::Seek, millis, 0.)
    }

    fn toggle_playback(&mut self, _playing: bool) -> Result<()> {
        self.command(Command::Toggle, 0, 0.)
    }
}

/// Plays local video using the Android media decoder and Solor's RGBA video output.
#[cfg(feature = "video")]
#[derive(Default)]
pub struct SystemVideoBackend {}

#[cfg(feature = "video")]
impl VideoBackend for SystemVideoBackend {
    fn open_frame_extractor(
        &mut self,
        source: &MediaSource,
    ) -> Result<Box<dyn VideoFrameExtractor>> {
        Ok(Box::new(video_extract::AndroidFrameExtractor::open(
            source,
        )?))
    }

    fn open(
        &mut self,
        source: &MediaSource,
        notify: VideoObserver,
        cancel: &VideoOpenCancellation,
    ) -> Result<Box<dyn VideoSession>> {
        use std::sync::atomic::AtomicBool;
        let cancelled = Arc::new(AtomicBool::new(false));
        let flag = cancelled.clone();
        cancel.on_cancel(move || flag.store(true, Ordering::Release));
        ensure!(
            !cancelled.load(Ordering::Acquire),
            "Android video opening was cancelled"
        );
        let session = Session::open(source, Observer::Video(notify), true)?;
        ensure!(
            !cancelled.load(Ordering::Acquire),
            "Android video opening was cancelled"
        );
        if let Err(error) = session.read_metadata() {
            log::warn!("Could not read Android video metadata: {error:#}");
        }
        Ok(Box::new(session))
    }
}

#[cfg(feature = "video")]
impl VideoSession for Session {
    fn timeline_ready(&self) -> bool {
        AudioSession::timeline(self).is_some()
    }

    fn is_seekable(&self) -> bool {
        AudioSession::timeline(self).is_some_and(|timeline| timeline.seekable)
    }

    fn duration(&self) -> Option<Duration> {
        AudioSession::timeline(self).and_then(|timeline| timeline.duration)
    }

    fn position(&self) -> Option<Duration> {
        AudioSession::timeline(self).map(|timeline| timeline.position)
    }

    fn metadata(&self) -> Option<Arc<TrackMetadata>> {
        AudioSession::metadata(self)
    }

    fn set_volume(&mut self, volume: f32) {
        AudioSession::set_volume(self, volume);
    }

    fn playback_rate_range(&self) -> std::ops::RangeInclusive<f64> {
        AudioSession::playback_rate_range(self)
    }

    fn set_playback_rate(&mut self, rate: f64) -> Result<()> {
        AudioSession::set_playback_rate(self, rate)
    }

    fn play(&mut self) -> Result<()> {
        AudioSession::play(self)
    }

    fn pause(&mut self) -> Result<()> {
        AudioSession::pause(self)
    }

    fn stop(&mut self) -> Result<()> {
        AudioSession::stop(self)
    }

    fn seek(&mut self, position: Duration, mode: SeekMode) -> Result<()> {
        match mode {
            SeekMode::Accurate => AudioSession::seek(self, position),
            SeekMode::Preview => {
                let millis = i64::try_from(position.as_millis()).unwrap_or(i64::MAX);
                self.command(Command::PreviewSeek, millis, 0.)
            }
        }
    }

    fn next_frame(&mut self) -> Result<()> {
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "Android video frame stepping is unavailable",
        )
        .into())
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        SESSIONS.lock().unwrap().remove(&self.id);
        let result = self
            .host
            .vm
            .attach_current_thread()
            .map_err(Into::into)
            .and_then(|mut env| {
                scoped_jni(&mut env, "closing Android audio", |env| {
                    env.call_method(&self.player, "close", "()V", &[])?;
                    Ok(())
                })
            });
        if let Err(error) = result {
            log::warn!("Could not close Android audio: {error:#}");
        }
    }
}
