use anyhow::{Context, Result, ensure};
use futures_util::future::{AbortHandle, Abortable};
use solor_media_core::{
    AudioBackend, AudioSession, MediaSource, PlaybackObserver, PlaybackState, PlaybackTimeline,
    TrackMetadata,
};
use std::{
    cell::{Cell, RefCell},
    ops::RangeInclusive,
    rc::Rc,
    sync::Arc,
    time::Duration,
};
use symphonia::core::formats::TrackType;
use wasm_bindgen::{JsCast, JsValue, closure::Closure};
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{DomException, Event, HtmlAudioElement, HtmlMediaElement};

type TimelineObserver = Box<dyn Fn(PlaybackTimeline) + Send + Sync>;

const EVENTS: [&str; 7] = [
    "loadedmetadata",
    "durationchange",
    "progress",
    "playing",
    "pause",
    "ended",
    "error",
];

/// Uses the browser's audio decoders and default output. Call transport from
/// the UI thread. The browser owns buffering and network requests.
#[derive(Default)]
pub struct SystemAudioBackend;

impl AudioBackend for SystemAudioBackend {
    fn supports_url_sources(&self) -> bool {
        true
    }

    fn open(
        &mut self,
        source: &MediaSource,
        notify: PlaybackObserver,
    ) -> Result<Box<dyn AudioSession>> {
        let url = match source {
            MediaSource::Handle(file) => file.url().context("audio file has no browser URL")?,
            MediaSource::File(_) => anyhow::bail!("browser audio requires a selected file handle"),
            MediaSource::Url(request) => {
                ensure!(
                    matches!(request.url().scheme(), "http" | "https"),
                    "expected an HTTP(S) audio URL"
                );
                ensure!(
                    request.headers().is_empty(),
                    "browser audio requests cannot set custom headers"
                );
                request.url().as_str()
            }
        };
        let audio = HtmlAudioElement::new().map_err(browser_error)?;
        audio.set_preload("auto");
        let state = Rc::new(State {
            audio,
            notify,
            timeline_observer: RefCell::new(None),
            play_revision: Cell::new(0),
            stopped: Cell::new(false),
        });
        let weak = Rc::downgrade(&state);
        let events = Closure::<dyn FnMut(Event)>::new(move |event: Event| {
            if let Some(state) = weak.upgrade() {
                state.event(&event.type_());
            }
        });
        let session = Session {
            state,
            events,
            source: source.clone(),
            metadata_task: None,
        };
        for event in EVENTS {
            session
                .state
                .audio
                .add_event_listener_with_callback(event, session.events.as_ref().unchecked_ref())
                .map_err(browser_error)?;
        }
        session.state.audio.set_src(url);
        Ok(Box::new(session))
    }
}

struct State {
    audio: HtmlAudioElement,
    notify: PlaybackObserver,
    timeline_observer: RefCell<Option<TimelineObserver>>,
    play_revision: Cell<u64>,
    stopped: Cell<bool>,
}

impl State {
    fn timeline(&self) -> Option<PlaybackTimeline> {
        (self.audio.ready_state() >= HtmlMediaElement::HAVE_METADATA).then(|| PlaybackTimeline {
            position: Duration::try_from_secs_f64(self.audio.current_time()).unwrap_or_default(),
            duration: Duration::try_from_secs_f64(self.audio.duration()).ok(),
            seekable: self.audio.seekable().length() > 0,
        })
    }

    fn event(&self, event: &str) {
        match event {
            "loadedmetadata" | "durationchange" | "progress" => {
                if let Some(timeline) = self.timeline() {
                    if let Some(notify) = &*self.timeline_observer.borrow() {
                        notify(timeline);
                    }
                    if event == "loadedmetadata" {
                        self.report_pause();
                    }
                }
            }
            "playing" if !self.audio.paused() => (self.notify)(PlaybackState::Playing),
            "pause" => self.report_pause(),
            "ended" if self.audio.ended() => (self.notify)(PlaybackState::Ended),
            "error" => {
                if let Some(error) = self.audio.error() {
                    (self.notify)(PlaybackState::Failed(format!(
                        "browser audio error {}: {}",
                        error.code(),
                        error.message()
                    )));
                }
            }
            _ => {}
        }
    }

    fn report_pause(&self) {
        if self.audio.paused() && !self.audio.ended() && !self.stopped.get() {
            (self.notify)(PlaybackState::Paused);
        }
    }

    fn invalidate_play(&self) -> u64 {
        let revision = self.play_revision.get().wrapping_add(1);
        self.play_revision.set(revision);
        revision
    }

    fn set_property(&self, name: &str, value: f64) -> Result<()> {
        ensure!(
            js_sys::Reflect::set(&self.audio, &name.into(), &value.into())
                .map_err(browser_error)?,
            "browser rejected audio property {name}"
        );
        Ok(())
    }
}

struct Session {
    state: Rc<State>,
    events: Closure<dyn FnMut(Event)>,
    // Keeps a selected file's object URL alive until the element releases it.
    source: MediaSource,
    metadata_task: Option<AbortHandle>,
}

impl AudioSession for Session {
    fn observe_metadata(&mut self, notify: Box<dyn Fn(Arc<TrackMetadata>) + Send + Sync>) {
        let MediaSource::Handle(file) = &self.source else {
            return;
        };
        let file = file.clone();
        let (cancel, registration) = AbortHandle::new_pair();
        if let Some(previous) = self.metadata_task.replace(cancel) {
            previous.abort();
        }
        spawn_local(async move {
            if let Ok(Ok(Some(tags))) = Abortable::new(
                crate::browser_metadata::read(file, TrackType::Audio),
                registration,
            )
            .await
            {
                notify(Arc::new(tags));
            }
        });
    }

    fn timeline(&self) -> Option<PlaybackTimeline> {
        self.state.timeline()
    }

    fn observe_timeline(&mut self, notify: TimelineObserver) {
        self.state.timeline_observer.replace(Some(notify));
    }

    fn playback_rate_range(&self) -> RangeInclusive<f64> {
        0.5..=2.0
    }

    fn set_playback_rate(&mut self, rate: f64) -> Result<()> {
        ensure!(
            self.playback_rate_range().contains(&rate),
            "unsupported playback rate {rate}"
        );
        self.state.set_property("playbackRate", rate)
    }

    fn set_volume(&mut self, volume: f32) {
        self.state.audio.set_muted(volume == 0.0);
        self.state.audio.set_volume(volume.into());
    }

    fn play(&mut self) -> Result<()> {
        if !self.state.audio.paused() && !self.state.audio.ended() {
            return Ok(());
        }
        let revision = self.state.invalidate_play();
        let promise = self.state.audio.play().map_err(browser_error)?;
        self.state.stopped.set(false);
        let state = Rc::downgrade(&self.state);
        spawn_local(async move {
            let Err(error) = JsFuture::from(promise).await else {
                return;
            };
            let Some(state) = state.upgrade() else { return };
            if revision != state.play_revision.get() {
                return;
            }
            let name = error.dyn_ref::<DomException>().map(DomException::name);
            match name.as_deref() {
                Some("NotAllowedError" | "AbortError") => {
                    log::warn!("Browser declined audio playback: {error:?}");
                    state.report_pause();
                }
                _ => (state.notify)(PlaybackState::Failed(browser_error(error).to_string())),
            }
        });
        Ok(())
    }

    fn pause(&mut self) -> Result<()> {
        self.state.invalidate_play();
        self.state.audio.pause().map_err(browser_error)?;
        self.state.report_pause();
        Ok(())
    }

    fn toggle_playback(&mut self, _: bool) -> Result<()> {
        if self.state.audio.paused() || self.state.audio.ended() {
            self.play()
        } else {
            self.pause()
        }
    }

    fn stop(&mut self) -> Result<()> {
        self.state.invalidate_play();
        self.state.audio.pause().map_err(browser_error)?;
        if self.timeline().is_none_or(|timeline| timeline.seekable) {
            self.state.set_property("currentTime", 0.0)?;
        }
        self.state.stopped.set(true);
        (self.state.notify)(PlaybackState::Stopped);
        Ok(())
    }

    fn seek(&mut self, position: Duration) -> Result<()> {
        let was_ended = self.state.audio.ended();
        let position = self
            .timeline()
            .and_then(|t| t.duration)
            .map_or(position, |d| d.min(position));
        self.state
            .set_property("currentTime", position.as_secs_f64())?;
        if self.state.stopped.replace(false) || was_ended {
            self.state.report_pause();
        }
        Ok(())
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Some(task) = self.metadata_task.take() {
            task.abort();
        }
        let audio = &self.state.audio;
        for event in EVENTS {
            let _ = audio
                .remove_event_listener_with_callback(event, self.events.as_ref().unchecked_ref());
        }
        let _ = audio.pause();
        let _ = audio.remove_attribute("src");
        audio.load();
    }
}

fn browser_error(error: JsValue) -> anyhow::Error {
    anyhow::anyhow!("browser audio: {error:?}")
}
