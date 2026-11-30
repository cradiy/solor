use super::{Clock, MediaSession};
use anyhow::Result;
use futures_util::{Stream, StreamExt};
use js_sys::{Array, Uint8Array};
use solor_media_core::{
    MediaArtwork, MediaCommand, Playback, PlaybackState, TransportCapabilities,
};
use std::{cell::RefCell, pin::pin, rc::Rc, sync::Arc, time::Duration};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::spawn_local;

#[wasm_bindgen(module = "/src/system_controls/web.js")]
extern "C" {
    #[wasm_bindgen(catch)]
    fn open_session(command: &JsValue) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch)]
    fn set_metadata(
        owner: &JsValue,
        title: &str,
        artist: &str,
        album: &str,
        artwork: &JsValue,
        mime: &str,
    ) -> Result<(), JsValue>;
    #[wasm_bindgen(catch)]
    fn clear_metadata(owner: &JsValue) -> Result<(), JsValue>;
    #[wasm_bindgen(catch)]
    fn set_actions(owner: &JsValue, actions: &Array) -> Result<(), JsValue>;
    #[wasm_bindgen(catch)]
    fn set_playback_state(owner: &JsValue, state: &str) -> Result<(), JsValue>;
    #[wasm_bindgen(catch)]
    fn set_position(
        owner: &JsValue,
        duration: Option<f64>,
        position: f64,
        rate: f64,
    ) -> Result<(), JsValue>;
    fn close_session(owner: &JsValue);
}

struct BrowserSession {
    owner: JsValue,
    _command: Closure<dyn FnMut(String, Option<f64>)>,
    commands: Rc<Commands>,
}

impl Drop for BrowserSession {
    fn drop(&mut self) {
        self.commands.latest.replace(None);
        close_session(&self.owner);
    }
}

struct Commands {
    latest: RefCell<Option<Playback>>,
    clock: Option<Clock>,
    handle: Box<dyn Fn(MediaCommand) -> Result<()>>,
    is_current: Box<dyn Fn(&Playback) -> bool>,
}

impl Commands {
    fn send(self: &Rc<Self>, action: &str, time: Option<f64>) {
        let Some(snapshot) = self.latest.borrow().clone() else {
            return;
        };
        if !(self.is_current)(&snapshot) {
            return;
        }
        let buttons = snapshot.capabilities;
        let command = match action {
            "play" if buttons.play => MediaCommand::Play,
            "pause" if buttons.pause => MediaCommand::Pause,
            "stop" if buttons.stop => MediaCommand::Stop,
            "nexttrack" if buttons.next => MediaCommand::Next,
            "previoustrack" if buttons.previous => MediaCommand::Previous,
            "seekto" if buttons.seek => {
                let Some((source, position)) = snapshot
                    .source
                    .clone()
                    .zip(time.and_then(|seconds| Duration::try_from_secs_f64(seconds).ok()))
                else {
                    return;
                };
                MediaCommand::Seek(source, position)
            }
            "seekbackward" | "seekforward" if buttons.seek => {
                let Ok(offset) = Duration::try_from_secs_f64(time.unwrap_or(10.0)) else {
                    return;
                };
                let forward = action == "seekforward";
                let commands = self.clone();
                spawn_local(async move {
                    let Some(sample) = commands.timeline(&snapshot).await else {
                        return;
                    };
                    if !(commands.is_current)(&snapshot)
                        || !commands
                            .latest
                            .borrow()
                            .as_ref()
                            .is_some_and(|live| snapshot.same_source(live))
                    {
                        return;
                    }
                    if let Some(source) = snapshot.source {
                        let position = if forward {
                            sample.position.saturating_add(offset)
                        } else {
                            sample.position.saturating_sub(offset)
                        };
                        let position = sample.duration.map_or(position, |end| position.min(end));
                        commands.dispatch(MediaCommand::Seek(source, position));
                    }
                });
                return;
            }
            _ => return,
        };
        self.dispatch(command);
    }

    fn dispatch(&self, command: MediaCommand) {
        if let Err(error) = (self.handle)(command) {
            log::warn!("Could not apply browser media command: {error:#}");
        }
    }

    async fn timeline(&self, snapshot: &Playback) -> Option<solor_media_core::PlaybackTimeline> {
        if let Some(clock) = &self.clock {
            match clock().await {
                Ok(sample) => return sample,
                Err(error) => log::warn!("Could not read the browser media clock: {error:#}"),
            }
        }
        snapshot.timeline
    }
}

pub(super) async fn publish(
    session: MediaSession,
    updates: impl Stream<Item = Playback>,
    on_command: impl Fn(MediaCommand) -> Result<()> + 'static,
    is_current: impl Fn(&Playback) -> bool + 'static,
) -> Result<()> {
    let MediaSession {
        id: _id,
        name,
        clock,
    } = session;
    let mut updates = pin!(updates);
    let Some(mut snapshot) = updates.next().await else {
        return Ok(());
    };
    let commands = Rc::new(Commands {
        latest: RefCell::new(None),
        clock,
        handle: Box::new(on_command),
        is_current: Box::new(is_current),
    });
    let target = commands.clone();
    let command = Closure::<dyn FnMut(String, Option<f64>)>::new(move |action: String, time| {
        target.send(&action, time)
    });
    let host = BrowserSession {
        owner: open_session(command.as_ref()).map_err(browser_error)?,
        _command: command,
        commands: commands.clone(),
    };
    loop {
        if (commands.is_current)(&snapshot) {
            publish_snapshot(&host.owner, &commands, &name, snapshot).await?;
        }
        let Some(next) = updates.next().await else {
            return Ok(());
        };
        snapshot = next;
    }
}

async fn publish_snapshot(
    host: &JsValue,
    commands: &Commands,
    name: &str,
    snapshot: Playback,
) -> Result<()> {
    let previous = commands.latest.borrow().clone();
    let new_track = previous.as_ref().is_none_or(|old| {
        (snapshot.source.is_some() || old.source.is_some()) && !snapshot.same_source(old)
    });
    let state_changed = previous
        .as_ref()
        .is_none_or(|old| snapshot.state != old.state);
    let position_changed = new_track
        || state_changed
        || previous.as_ref().is_none_or(|old| {
            snapshot.rate != old.rate
                || snapshot.timeline_revision != old.timeline_revision
                || snapshot.timeline.and_then(|t| t.duration)
                    != old.timeline.and_then(|t| t.duration)
        });
    let sample = if position_changed && snapshot.source.is_some() {
        commands.timeline(&snapshot).await
    } else {
        None
    };
    if !(commands.is_current)(&snapshot) {
        return Ok(());
    }
    if new_track
        || previous.as_ref().is_none_or(|old| {
            !Arc::ptr_eq(&snapshot.metadata, &old.metadata) || snapshot.artwork != old.artwork
        })
    {
        publish_metadata(host, name, &snapshot).map_err(browser_error)?;
    }
    if state_changed {
        let state = match snapshot.state {
            PlaybackState::Playing => "playing",
            PlaybackState::Paused | PlaybackState::Stopped | PlaybackState::Ended => "paused",
            _ => "none",
        };
        set_playback_state(host, state).map_err(browser_error)?;
    }
    if position_changed {
        let duration = sample.and_then(|t| t.duration).filter(|d| !d.is_zero());
        let position = sample
            .zip(duration)
            .map_or(0., |(t, end)| t.position.min(end).as_secs_f64());
        let rate = if snapshot.rate.is_finite() && snapshot.rate > 0.0 {
            snapshot.rate
        } else {
            1.0
        };
        set_position(host, duration.map(|d| d.as_secs_f64()), position, rate)
            .map_err(browser_error)?;
    }
    if previous
        .as_ref()
        .is_none_or(|old| old.capabilities != snapshot.capabilities)
    {
        publish_actions(host, snapshot.capabilities).map_err(browser_error)?;
    }
    commands.latest.replace(Some(snapshot));
    Ok(())
}

fn publish_actions(host: &JsValue, buttons: TransportCapabilities) -> Result<(), JsValue> {
    let actions = Array::new();
    for (name, enabled) in [
        ("play", buttons.play),
        ("pause", buttons.pause),
        ("stop", buttons.stop),
        ("nexttrack", buttons.next),
        ("previoustrack", buttons.previous),
        ("seekto", buttons.seek),
        ("seekforward", buttons.seek),
        ("seekbackward", buttons.seek),
    ] {
        if enabled {
            actions.push(&JsValue::from_str(name));
        }
    }
    set_actions(host, &actions)
}

fn publish_metadata(host: &JsValue, name: &str, snapshot: &Playback) -> Result<(), JsValue> {
    let Some(source) = &snapshot.source else {
        return clear_metadata(host);
    };
    let label = source.display_name();
    let title = snapshot
        .metadata
        .title
        .as_deref()
        .filter(|t| !t.is_empty())
        .unwrap_or(if label.is_empty() { name } else { &label });
    let (artwork, mime) = match &snapshot.artwork {
        MediaArtwork::Url(url) if matches!(url.scheme(), "http" | "https" | "data" | "blob") => {
            (JsValue::from_str(url.as_str()), "")
        }
        MediaArtwork::Url(_) => (JsValue::NULL, ""),
        MediaArtwork::Bytes(bytes) => artwork_bytes(bytes),
        MediaArtwork::Automatic => snapshot
            .metadata
            .cover
            .as_deref()
            .map_or((JsValue::NULL, ""), artwork_bytes),
    };
    set_metadata(
        host,
        title,
        &snapshot.metadata.artists.join(", "),
        snapshot.metadata.album.as_deref().unwrap_or_default(),
        &artwork,
        mime,
    )
}

fn artwork_bytes(bytes: &[u8]) -> (JsValue, &'static str) {
    let mime = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "image/png"
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        "image/jpeg"
    } else {
        return (JsValue::NULL, "");
    };
    (Uint8Array::from(bytes).into(), mime)
}

fn browser_error(error: JsValue) -> anyhow::Error {
    anyhow::anyhow!("browser media session: {error:?}")
}
