use super::{Events, Message};
use anyhow::{Result, ensure};
use solor_media_core::{StreamInfo, SubtitleCue, VideoEvent, VideoObserver};
use std::time::Duration;
use windows::{
    Win32::{Media::MediaFoundation::*, System::Com::CoTaskMemFree},
    core::{BOOL, HRESULT, Interface, PWSTR, Ref, implement},
};

pub(in super::super) enum SubtitleEvent {
    Show(u32, SubtitleCue),
    Hide(u32, Duration),
    Clear,
}

pub(in super::super) struct Subtitles {
    text: IMFTimedText,
    // Stream order survives a reload. Native IDs belong to one presentation.
    selected: Option<(u32, u32)>,
    visible: Option<Duration>,
}

impl Subtitles {
    pub fn open(media: &IMFMediaEngine, events: Events) -> Result<Option<Self>> {
        // SAFETY: The engine owns this service and retains the callback. Only
        // owned Rust data crosses back to the playback worker.
        unsafe {
            let service = media.cast::<IMFGetService>()?;
            let Ok(text) = service.GetService::<IMFTimedText>(&MF_MEDIA_ENGINE_TIMEDTEXT) else {
                return Ok(None);
            };
            let callback: IMFTimedTextNotify = Notify(events).into();
            text.SetInBandEnabled(true)?;
            text.RegisterNotifications(&callback)?;
            Ok(Some(Self {
                text,
                selected: None,
                visible: None,
            }))
        }
    }

    pub fn streams(&self) -> Result<Vec<StreamInfo>> {
        // SAFETY: Track indices are bounded by this list and all metadata is
        // copied on the engine thread before dropping the track.
        unsafe {
            let tracks = self.text.GetTextTracks()?;
            (0..tracks.GetLength())
                .map(|index| {
                    let track = tracks.GetTrack(index)?;
                    Ok(StreamInfo {
                        id: index.to_string(),
                        language: take_string(track.GetLanguage()),
                        title: take_string(track.GetLabel()),
                        selected: track.IsActive().as_bool(),
                    })
                })
                .collect()
        }
    }

    pub fn selected(&self) -> Option<u32> {
        self.selected.map(|(index, _)| index)
    }

    pub fn select_first(&mut self) -> Result<()> {
        if unsafe { self.text.GetTextTracks()?.GetLength() } != 0 {
            self.select(Some(0))?;
        }
        Ok(())
    }

    pub fn restore(&mut self) -> Result<()> {
        if let Some((index, _)) = self.selected.take() {
            self.select(Some(index))?;
        }
        Ok(())
    }

    pub fn select(&mut self, index: Option<u32>) -> Result<bool> {
        if self.selected() == index {
            return Ok(false);
        }
        // SAFETY: Resolve the new track before touching the active track.
        // Both IDs refer to the current presentation on the same engine.
        unsafe {
            let next = if let Some(i) = index {
                let tracks = self.text.GetTextTracks()?;
                ensure!(i < tracks.GetLength(), "unknown subtitle stream");
                Some((i, tracks.GetTrack(i)?.GetId()))
            } else {
                None
            };
            if let Some((_, old)) = self.selected {
                self.text.SelectTrack(old, false)?;
            }
            if let Some((_, id)) = next
                && let Err(error) = self.text.SelectTrack(id, true)
            {
                if let Some((_, old)) = self.selected
                    && self.text.SelectTrack(old, true).is_err()
                {
                    self.selected = None;
                }
                return Err(error.into());
            }
            self.selected = next;
        }
        Ok(true)
    }

    pub fn handle(&mut self, event: SubtitleEvent, notify: &VideoObserver) {
        let track = self.selected.map(|(_, id)| id);
        match event {
            SubtitleEvent::Show(id, cue) if track == Some(id) => {
                self.visible = Some(cue.start);
                notify(VideoEvent::Subtitle(Some(cue)));
            }
            SubtitleEvent::Hide(id, start) if track != Some(id) || self.visible != Some(start) => {}
            SubtitleEvent::Clear | SubtitleEvent::Hide(..) => {
                if self.visible.take().is_some() {
                    notify(VideoEvent::Subtitle(None));
                }
            }
            _ => {}
        }
    }
}

// SAFETY: Only pass owned, task-allocated strings returned by the timed-text API.
unsafe fn take_string(value: windows::core::Result<PWSTR>) -> Option<String> {
    let value = value.ok()?;
    if value.is_null() {
        return None;
    }
    unsafe {
        let text = value.to_string().ok();
        CoTaskMemFree(Some(value.0.cast()));
        text.filter(|s| !s.is_empty())
    }
}

#[implement(IMFTimedTextNotify)]
struct Notify(Events);

impl IMFTimedTextNotify_Impl for Notify_Impl {
    fn TrackAdded(&self, _: u32) {}
    fn TrackRemoved(&self, _: u32) {}
    fn TrackSelected(&self, _: u32, _: BOOL) {}
    fn TrackReadyStateChanged(&self, _: u32) {}

    fn Error(&self, code: MF_TIMED_TEXT_ERROR_CODE, detail: HRESULT, track: u32) {
        log::warn!("Windows subtitle track {track}: {code:?} ({detail:?})");
    }

    fn Reset(&self) {
        let _ = self.0.send(Message::Subtitle(SubtitleEvent::Clear));
    }

    fn Cue(&self, event: MF_TIMED_TEXT_CUE_EVENT, _: f64, cue: Ref<'_, IMFTimedTextCue>) {
        if event == MF_TIMED_TEXT_CUE_EVENT_CLEAR {
            self.Reset();
            return;
        }
        let Some(cue) = cue.as_ref() else { return };
        // SAFETY: The cue is borrowed for this callback only. Copy its lines
        // and timestamps before returning to Media Foundation.
        let change = unsafe {
            let id = cue.GetTrackId();
            let Ok(start) = Duration::try_from_secs_f64(cue.GetStartTime()) else {
                return;
            };
            if event == MF_TIMED_TEXT_CUE_EVENT_INACTIVE {
                SubtitleEvent::Hide(id, start)
            } else if event == MF_TIMED_TEXT_CUE_EVENT_ACTIVE {
                let mut text = String::new();
                for i in 0..cue.GetLineCount() {
                    if i != 0 {
                        text.push('\n');
                    }
                    if let Some(line) = take_string(cue.GetLine(i).and_then(|l| l.GetText())) {
                        text.push_str(&line);
                    }
                }
                if text.trim().is_empty() {
                    return;
                }
                let end = Duration::try_from_secs_f64(cue.GetDuration())
                    .ok()
                    .filter(|d| !d.is_zero())
                    .and_then(|d| start.checked_add(d));
                SubtitleEvent::Show(
                    id,
                    SubtitleCue {
                        start,
                        end,
                        text: text.into(),
                    },
                )
            } else {
                return;
            }
        };
        let _ = self.0.send(Message::Subtitle(change));
    }
}
