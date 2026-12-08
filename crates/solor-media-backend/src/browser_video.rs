use crate::SystemVideoBackend;
use anyhow::{Context, Result, ensure};
use futures_util::future::{AbortHandle, Abortable};
use js_sys::Uint8ClampedArray;
use solor_media_core::{
    BrowserVideoFrame, MediaSource, PlaybackState, PlaybackTimeline, SeekMode, VideoBackend,
    VideoEvent, VideoFrame, VideoObserver, VideoOpenCancellation, VideoSession,
};
use std::{sync::Arc, time::Duration};
use wasm_bindgen::{JsCast, prelude::*};
use wasm_bindgen_futures::spawn_local;
use web_sys::{HtmlMediaElement, HtmlVideoElement};

#[wasm_bindgen(module = "/src/browser_video.js")]
extern "C" {
    #[wasm_bindgen(catch)]
    fn observe_video(
        video: &HtmlVideoElement,
        event: &JsValue,
        frame: &JsValue,
    ) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch)]
    fn video_play(owner: &JsValue, step: bool) -> Result<(), JsValue>;
    #[wasm_bindgen(catch)]
    fn video_pause(owner: &JsValue, stopped: bool) -> Result<(), JsValue>;
    #[wasm_bindgen(catch)]
    fn video_seek(owner: &JsValue, position: f64, preview: bool) -> Result<(), JsValue>;
    #[wasm_bindgen(catch)]
    fn video_rate(owner: &JsValue, rate: f64) -> Result<(), JsValue>;
    fn video_volume(owner: &JsValue, gain: f32);
    fn close_video(owner: &JsValue);
    #[wasm_bindgen(catch)]
    async fn extract_video_frame(
        video: &HtmlVideoElement,
        seconds: f64,
        preview: bool,
        signal: &web_sys::AbortSignal,
    ) -> Result<Uint8ClampedArray, JsValue>;
}

type FrameCallback = Closure<dyn FnMut(f64, u32, u32, JsValue)>;

struct Session {
    video: HtmlVideoElement,
    owner: JsValue,
    _events: Closure<dyn FnMut(String, String)>,
    _frames: FrameCallback,
    metadata_task: Option<AbortHandle>,
    // Owns a selected file's URL until the media element releases the source.
    _source: MediaSource,
}

fn timeline(video: &HtmlVideoElement) -> PlaybackTimeline {
    PlaybackTimeline {
        position: Duration::try_from_secs_f64(video.current_time()).unwrap_or_default(),
        duration: Duration::try_from_secs_f64(video.duration()).ok(),
        seekable: video.seekable().length() != 0,
    }
}

fn video_element(source: &MediaSource) -> Result<(HtmlVideoElement, &str)> {
    let (url, remote) = match source {
        MediaSource::Handle(file) => (file.url().context("video file has no browser URL")?, false),
        MediaSource::File(_) => anyhow::bail!("browser video requires a selected file handle"),
        MediaSource::Url(request) => {
            ensure!(
                matches!(request.url().scheme(), "http" | "https"),
                "expected an HTTP(S) video URL"
            );
            ensure!(
                request.headers().is_empty(),
                "browser video requests cannot set custom headers"
            );
            (request.url().as_str(), true)
        }
    };
    let video = web_sys::window()
        .and_then(|window| window.document())
        .context("video playback requires a browser document")?
        .create_element("video")
        .map_err(browser_error)?
        .dyn_into::<HtmlVideoElement>()
        .map_err(|_| anyhow::anyhow!("could not create a browser video element"))?;
    video
        .set_attribute("playsinline", "")
        .map_err(browser_error)?;
    video.set_preload("auto");
    if remote {
        video.set_cross_origin(Some("anonymous"));
    }
    Ok((video, url))
}

struct ExtractionSource {
    video: HtmlVideoElement,
    _source: MediaSource,
}

struct FrameRequest(web_sys::AbortController);

impl Drop for FrameRequest {
    fn drop(&mut self) {
        self.0.abort();
    }
}

struct Extractor(solor_io::web::BrowserResource<ExtractionSource>);

impl solor_media_core::VideoFrameExtractor for Extractor {
    fn frame_at(
        &mut self,
        position: Duration,
        mode: SeekMode,
    ) -> std::pin::Pin<Box<dyn Future<Output = Result<VideoFrame>> + '_>> {
        Box::pin(async move {
            let video = self
                .0
                .with(|s| s.video.clone())
                .context("frame extraction requires the owning browser thread")?;
            let request = FrameRequest(web_sys::AbortController::new().map_err(browser_error)?);
            let pixels = extract_video_frame(
                &video,
                position.as_secs_f64(),
                mode == SeekMode::Preview,
                &request.0.signal(),
            )
            .await
            .map_err(browser_error)?;
            Ok(VideoFrame {
                width: video.video_width(),
                height: video.video_height(),
                // The element exposes its seek position, not the decoded frame's PTS.
                timestamp: None,
                rgba: pixels.to_vec().into(),
            })
        })
    }
}

impl Drop for ExtractionSource {
    fn drop(&mut self) {
        let _ = self.video.remove_attribute("src");
        self.video.load();
    }
}

impl VideoBackend for SystemVideoBackend {
    fn open_frame_extractor(
        &mut self,
        source: &MediaSource,
    ) -> Result<Box<dyn solor_media_core::VideoFrameExtractor>> {
        let (video, url) = video_element(source)?;
        video.set_muted(true);
        video.set_src(url);
        Ok(Box::new(Extractor(solor_io::web::BrowserResource::new(
            ExtractionSource {
                video,
                _source: source.clone(),
            },
        ))))
    }
    fn open(
        &mut self,
        source: &MediaSource,
        notify: VideoObserver,
        _: &VideoOpenCancellation,
    ) -> Result<Box<dyn VideoSession>> {
        let (video, url) = video_element(source)?;
        let element = video.clone();
        let updates = notify.clone();
        let events =
            Closure::<dyn FnMut(String, String)>::new(move |event: String, detail: String| {
                let event = match event.as_str() {
                    "timeline" => VideoEvent::Timeline(timeline(&element)),
                    "playing" => VideoEvent::State(PlaybackState::Playing),
                    "paused" => VideoEvent::State(PlaybackState::Paused),
                    "ended" => VideoEvent::State(PlaybackState::Ended),
                    "waiting" => VideoEvent::Buffering(0),
                    "ready" => VideoEvent::Buffering(100),
                    "error" => VideoEvent::State(PlaybackState::Failed(detail)),
                    _ => return,
                };
                updates(event);
            });
        let publish = notify.clone();
        let native_element = solor_io::web::BrowserResource::new(video.clone());
        let frames = FrameCallback::new(move |time, width, height, data: JsValue| {
            let timestamp = Duration::try_from_secs_f64(time).ok();
            let event = match data.dyn_into::<Uint8ClampedArray>() {
                Ok(rgba) => VideoEvent::Frame(VideoFrame {
                    width,
                    height,
                    timestamp,
                    rgba: rgba.to_vec().into(),
                }),
                Err(frame) => VideoEvent::BrowserFrame {
                    frame: BrowserVideoFrame::new(frame.unchecked_into())
                        .with_element(native_element.clone()),
                    timestamp,
                },
            };
            publish(event);
        });
        let owner =
            observe_video(&video, events.as_ref(), frames.as_ref()).map_err(browser_error)?;
        video.set_src(url);
        let metadata_task = if let MediaSource::Handle(file) = source {
            let file = file.clone();
            let (task, registration) = AbortHandle::new_pair();
            spawn_local(async move {
                let tags = solor_media_core::metadata::browser::video(file);
                if let Ok(Ok(Some(tags))) = Abortable::new(tags, registration).await {
                    notify(VideoEvent::Metadata(Arc::new(tags)));
                }
            });
            Some(task)
        } else {
            None
        };
        Ok(Box::new(Session {
            video,
            owner,
            _events: events,
            _frames: frames,
            metadata_task,
            _source: source.clone(),
        }))
    }
}

impl VideoSession for Session {
    fn timeline_ready(&self) -> bool {
        self.video.ready_state() >= HtmlMediaElement::HAVE_METADATA
    }

    fn is_seekable(&self) -> bool {
        !self.timeline_ready() || self.video.seekable().length() != 0
    }

    fn duration(&self) -> Option<Duration> {
        Duration::try_from_secs_f64(self.video.duration()).ok()
    }

    fn position(&self) -> Option<Duration> {
        self.timeline_ready()
            .then(|| Duration::try_from_secs_f64(self.video.current_time()).unwrap_or_default())
    }

    fn set_playback_rate(&mut self, rate: f64) -> Result<()> {
        ensure!(
            rate.is_finite() && rate > 0.0,
            "playback rate must be finite and positive"
        );
        video_rate(&self.owner, rate).map_err(browser_error)
    }

    fn set_volume(&mut self, volume: f32) {
        video_volume(&self.owner, volume);
    }

    fn play(&mut self) -> Result<()> {
        video_play(&self.owner, false).map_err(browser_error)
    }

    fn pause(&mut self) -> Result<()> {
        video_pause(&self.owner, false).map_err(browser_error)
    }

    fn stop(&mut self) -> Result<()> {
        video_pause(&self.owner, true).map_err(browser_error)
    }

    fn next_frame(&mut self) -> Result<()> {
        video_play(&self.owner, true).map_err(browser_error)
    }

    fn seek(&mut self, position: Duration, mode: SeekMode) -> Result<()> {
        video_seek(
            &self.owner,
            position.as_secs_f64(),
            mode == SeekMode::Preview,
        )
        .map_err(browser_error)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Some(task) = &self.metadata_task {
            task.abort();
        }
        close_video(&self.owner);
    }
}

fn browser_error(error: JsValue) -> anyhow::Error {
    anyhow::anyhow!("browser video: {error:?}")
}
