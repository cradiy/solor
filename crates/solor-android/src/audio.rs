use crate::bridge::{call, method, scoped_jni};
use anyhow::{Context, Result, bail, ensure};
use jni::{
    JNIEnv, JavaVM, NativeMethod,
    objects::{GlobalRef, JClass, JObject, JString, JValue},
    sys::{jboolean, jint, jlong},
};
use solor_media_core::{
    AudioBackend, AudioSession, MediaSource, PlaybackObserver, PlaybackState, PlaybackTimeline,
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

pub(super) fn methods() -> [NativeMethod; 1] {
    [method(
        "audioState",
        "(JIJJZLjava/lang/String;)V",
        audio_state as *mut c_void,
    )]
}

/// Plays local audio using the Android Activity's native media host.
pub struct SystemAudioBackend;

impl AudioBackend for SystemAudioBackend {
    fn open(
        &mut self,
        source: &MediaSource,
        notify: PlaybackObserver,
    ) -> Result<Box<dyn AudioSession>> {
        let (location, document) = audio_location(source)?;
        let host = HOST
            .lock()
            .unwrap()
            .clone()
            .context("Android audio host is unavailable")?;
        let state = Arc::new(SessionState {
            notify,
            snapshot: Mutex::new(Snapshot {
                state: PlaybackState::Loading,
                timeline: None,
                timeline_observer: None,
            }),
        });
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let player = {
            let mut env = host.vm.attach_current_thread()?;
            SESSIONS.lock().unwrap().insert(id, Arc::downgrade(&state));
            scoped_jni(&mut env, "opening Android audio", |env| {
                let location = env.new_string(location)?;
                let player = env
                    .call_method(
                        &host.object,
                        "open",
                        "(JLjava/lang/String;Z)Ldev/solor/android/AudioPlayback;",
                        &[
                            JValue::Long(id),
                            JValue::Object(&location),
                            JValue::Bool(document.into()),
                        ],
                    )?
                    .l()?;
                ensure!(!player.is_null(), "Android audio host is closed");
                Ok(env.new_global_ref(player)?)
            })
        };
        match player {
            Ok(player) => Ok(Box::new(Session {
                host,
                player,
                state,
                id,
                _source: source.clone(),
            })),
            Err(error) => {
                SESSIONS.lock().unwrap().remove(&id);
                Err(error)
            }
        }
    }
}

fn audio_location(source: &MediaSource) -> Result<(String, bool)> {
    let path = match source {
        MediaSource::File(path) => path,
        MediaSource::Handle(file) => match file.path() {
            Some(path) => path,
            None => {
                let uri = file
                    .url()
                    .context("audio file has no Android document URI")?;
                ensure!(
                    uri.starts_with("content://"),
                    "Android audio requires a content URI"
                );
                return Ok((uri.to_owned(), true));
            }
        },
        MediaSource::Url(_) => bail!("Android audio requires a local file"),
    };
    let path = std::path::absolute(path)?;
    let text = Path::to_str(&path).context("Android audio path is not Unicode")?;
    Ok((text.to_owned(), false))
}

type TimelineObserver = Arc<dyn Fn(PlaybackTimeline) + Send + Sync>;

struct Snapshot {
    state: PlaybackState,
    timeline: Option<PlaybackTimeline>,
    timeline_observer: Option<TimelineObserver>,
}

struct SessionState {
    notify: PlaybackObserver,
    snapshot: Mutex<Snapshot>,
}

impl SessionState {
    fn report(&self, state: PlaybackState, timeline: Option<PlaybackTimeline>) {
        let (state_changed, timeline_observer) = {
            let mut snapshot = self.snapshot.lock().unwrap();
            let state_changed = snapshot.state != state;
            let new_capabilities = |reading: PlaybackTimeline| (reading.duration, reading.seekable);
            let timeline_changed =
                snapshot.timeline.map(new_capabilities) != timeline.map(new_capabilities);
            if state_changed {
                snapshot.state = state.clone();
            }
            snapshot.timeline = timeline;
            let timeline_observer = if timeline_changed {
                snapshot.timeline_observer.clone()
            } else {
                None
            };
            (state_changed, timeline_observer)
        };
        if let (Some(notify), Some(timeline)) = (timeline_observer, timeline) {
            notify(timeline);
        }
        if state_changed {
            (self.notify)(state);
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
        session.report(state, timeline);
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
}

impl AudioSession for Session {
    fn timeline(&self) -> Option<PlaybackTimeline> {
        self.state.snapshot.lock().unwrap().timeline
    }

    fn observe_timeline(&mut self, notify: Box<dyn Fn(PlaybackTimeline) + Send + Sync>) {
        self.state.snapshot.lock().unwrap().timeline_observer = Some(notify.into());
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
