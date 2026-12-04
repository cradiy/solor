use crate::{
    bridge::{call, method, scoped_jni},
    services::with_activity,
};
use anyhow::{Result, ensure};
use jni::{
    JNIEnv, JavaVM, NativeMethod,
    objects::{GlobalRef, JClass, JObject, JValue},
    sys::{jfloat, jint, jlong},
};
use solor_media_core::{
    MediaArtwork, MediaCommand, MediaSource, Playback, PlaybackState, PlaybackTimeline,
};
use std::{
    cell::RefCell,
    collections::HashMap,
    ffi::c_void,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicI64, Ordering},
    },
    time::Duration,
};

type CommandHandler = Rc<dyn Fn(jint, jlong, jfloat)>;

thread_local! {
    static HANDLERS: RefCell<HashMap<i64, CommandHandler>> = RefCell::default();
}
static NEXT_SESSION: AtomicI64 = AtomicI64::new(1);

const PLAY: i32 = 1;
const PAUSE: i32 = 2;
const STOP: i32 = 4;
const SEEK: i32 = 8;
const NEXT: i32 = 16;
const PREVIOUS: i32 = 32;
const RATE: i32 = 64;

pub(super) fn command_method() -> NativeMethod {
    method(
        "mediaNotificationCommand",
        "(JIJF)V",
        command as *mut c_void,
    )
}

extern "system" fn command(
    mut env: JNIEnv<'_>,
    _: JClass<'_>,
    id: jlong,
    action: jint,
    position: jlong,
    rate: jfloat,
) {
    call(&mut env, |_| {
        let handler = HANDLERS.with_borrow(|handlers| handlers.get(&id).cloned());
        if let Some(handler) = handler {
            handler(action, position, rate);
        }
        Ok(())
    });
}

/// Android system transport and notification for one opening of a media source.
#[doc(hidden)]
pub struct MediaNotification {
    id: i64,
    vm: JavaVM,
    host: GlobalRef,
    _handler: CommandHandler,
}

impl MediaNotification {
    /// Creates a media session on the Solor UI thread.
    pub fn open(
        session_id: &str,
        source: Arc<MediaSource>,
        on_command: impl Fn(MediaCommand) + 'static,
    ) -> Result<Self> {
        let id = NEXT_SESSION.fetch_add(1, Ordering::Relaxed);
        let (vm, host) = with_activity(|env, activity| {
            let name = env.new_string(session_id)?;
            let host = env
                .call_method(
                    activity,
                    "openMediaNotification",
                    "(JLjava/lang/String;Z)Ldev/solor/android/MediaNotification;",
                    &[
                        JValue::Long(id),
                        JValue::Object(&name),
                        JValue::Bool(cfg!(feature = "background-playback").into()),
                    ],
                )?
                .l()?;
            ensure!(!host.is_null(), "Android media notification host is closed");
            Ok((env.get_java_vm()?, env.new_global_ref(host)?))
        })?;
        let handler: CommandHandler = Rc::new(move |action, position, rate| {
            let command = match action {
                PLAY => MediaCommand::Play,
                PAUSE => MediaCommand::Pause,
                STOP => MediaCommand::Stop,
                NEXT => MediaCommand::Next,
                PREVIOUS => MediaCommand::Previous,
                SEEK if position >= 0 => {
                    MediaCommand::Seek(source.clone(), Duration::from_millis(position as u64))
                }
                RATE if rate.is_finite() && rate > 0.0 => MediaCommand::Rate(rate.into()),
                _ => return,
            };
            on_command(command);
        });
        HANDLERS.with_borrow_mut(|handlers| handlers.insert(id, handler.clone()));
        Ok(Self {
            id,
            vm,
            host,
            _handler: handler,
        })
    }

    /// Updates the media labels and cover for the selected source.
    pub fn update_metadata(&self, name: &str, playback: &Playback) -> Result<()> {
        self.with_host("updating Android media notification metadata", |env| {
            let label = playback.source.as_ref().map(|source| source.display_name());
            let title = playback
                .metadata
                .title
                .as_deref()
                .filter(|title| !title.is_empty())
                .or_else(|| label.as_deref().filter(|label| !label.is_empty()))
                .unwrap_or(name);
            let title = env.new_string(title)?;
            let artist = env.new_string(playback.metadata.artists.join(", "))?;
            let album = env.new_string(playback.metadata.album.as_deref().unwrap_or_default())?;
            let bytes = match &playback.artwork {
                MediaArtwork::Automatic => playback.metadata.cover.as_deref(),
                MediaArtwork::Bytes(bytes) => Some(bytes.as_ref()),
                MediaArtwork::Url(_) => None,
            };
            let bytes = match bytes {
                Some(bytes) => JObject::from(env.byte_array_from_slice(bytes)?),
                None => JObject::null(),
            };
            let uri = match &playback.artwork {
                MediaArtwork::Url(url) if matches!(url.scheme(), "file" | "content") => {
                    JObject::from(env.new_string(url.as_str())?)
                }
                _ => JObject::null(),
            };
            env.call_method(
                &self.host,
                "updateMetadata",
                "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;[BLjava/lang/String;)V",
                &[
                    JValue::Object(&title),
                    JValue::Object(&artist),
                    JValue::Object(&album),
                    JValue::Object(&bytes),
                    JValue::Object(&uri),
                ],
            )?;
            Ok(())
        })
    }

    /// Publishes the latest playback state, available commands, and a clock sample.
    pub fn update_state(
        &self,
        playback: &Playback,
        timeline: Option<PlaybackTimeline>,
    ) -> Result<()> {
        let state = match playback.state {
            PlaybackState::Playing => 2,
            PlaybackState::Paused | PlaybackState::Ended => 1,
            _ => 0,
        };
        let buttons = playback.capabilities;
        let mut actions = 0;
        for (enabled, action) in [
            (buttons.play, PLAY),
            (buttons.pause, PAUSE),
            (buttons.stop, STOP),
            (buttons.seek, SEEK),
            (buttons.next, NEXT),
            (buttons.previous, PREVIOUS),
            (
                playback.rate_range.start() < playback.rate_range.end(),
                RATE,
            ),
        ] {
            if enabled {
                actions |= action;
            }
        }
        let duration = timeline.and_then(|t| t.duration).map_or(-1, millis);
        let position = timeline.map_or(-1, |t| millis(t.position));
        let rate = if playback.rate.is_finite() && playback.rate > 0.0 {
            playback.rate as f32
        } else {
            1.0
        };
        self.with_host("updating Android media notification state", |env| {
            env.call_method(
                &self.host,
                "updateState",
                "(IIJJF)V",
                &[
                    JValue::Int(state),
                    JValue::Int(actions),
                    JValue::Long(position),
                    JValue::Long(duration),
                    JValue::Float(rate),
                ],
            )?;
            Ok(())
        })
    }

    fn with_host(
        &self,
        operation: &'static str,
        action: impl FnOnce(&mut JNIEnv<'_>) -> Result<()>,
    ) -> Result<()> {
        scoped_jni(&mut self.vm.get_env()?, operation, action)
    }
}

impl Drop for MediaNotification {
    fn drop(&mut self) {
        HANDLERS.with_borrow_mut(|handlers| handlers.remove(&self.id));
        if let Err(error) = self.with_host("closing Android media notification", |env| {
            env.call_method(&self.host, "close", "()V", &[])?;
            Ok(())
        }) {
            log::warn!("Could not close Android media notification: {error:#}");
        }
    }
}

fn millis(duration: Duration) -> i64 {
    i64::try_from(duration.as_millis()).unwrap_or(i64::MAX)
}
