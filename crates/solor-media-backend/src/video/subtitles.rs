use gst::prelude::*;
use solor_media_core::{SubtitleCue, VideoEvent, VideoObserver};
use std::sync::{Arc, Mutex};

enum Selection {
    Automatic,
    Track(String),
    Off,
}

pub(super) struct CueOutput {
    selection: Mutex<Selection>,
    notify: VideoObserver,
}

impl CueOutput {
    pub(super) fn attach(player: &gst::Element, notify: VideoObserver) -> Arc<Self> {
        let output = Arc::new(Self {
            selection: Mutex::new(Selection::Automatic),
            notify,
        });
        let preroll = output.clone();
        let samples = output.clone();
        let sink = gst_app::AppSink::builder()
            .sync(true)
            .async_(false)
            .max_buffers(1)
            .wait_on_eos(false)
            .callbacks(
                gst_app::AppSinkCallbacks::builder()
                    .new_preroll(move |sink| preroll.deliver(sink, sink.pull_preroll()))
                    .new_sample(move |sink| samples.deliver(sink, sink.pull_sample()))
                    .build(),
            )
            .build();
        let reset = output.clone();
        let pad = sink.static_pad("sink").expect("appsink has a sink pad");
        pad.add_probe(
            gst::PadProbeType::EVENT_DOWNSTREAM | gst::PadProbeType::EVENT_FLUSH,
            move |_, info| {
                if info.event().is_some_and(|event| {
                    matches!(
                        event.type_(),
                        gst::EventType::FlushStart
                            | gst::EventType::FlushStop
                            | gst::EventType::StreamStart
                    )
                }) {
                    let _guard = reset.selection.lock().unwrap();
                    (reset.notify)(VideoEvent::Subtitle(None));
                }
                gst::PadProbeReturn::Ok
            },
        );
        player.set_property("text-sink", sink);
        output
    }

    pub(super) fn select(&self, id: Option<&str>) {
        let mut selection = self.selection.lock().unwrap();
        *selection = id.map_or(Selection::Off, |id| Selection::Track(id.to_owned()));
        (self.notify)(VideoEvent::Subtitle(None));
    }

    fn deliver(
        &self,
        sink: &gst_app::AppSink,
        sample: Result<gst::Sample, gst::glib::BoolError>,
    ) -> Result<gst::FlowSuccess, gst::FlowError> {
        let sample = sample.map_err(|_| gst::FlowError::Flushing)?;
        let stream_id = sink.static_pad("sink").and_then(|pad| pad.stream_id());
        let selection = self.selection.lock().unwrap();
        let accepted = match &*selection {
            Selection::Automatic => true,
            Selection::Off => false,
            Selection::Track(id) => stream_id.as_deref() == Some(id.as_str()),
        };
        if accepted {
            (self.notify)(VideoEvent::Subtitle(cue(&sample)));
        }
        Ok(gst::FlowSuccess::Ok)
    }
}

fn cue(sample: &gst::Sample) -> Option<SubtitleCue> {
    let caps = sample.caps()?.structure(0)?;
    if caps.name() != "text/x-raw" {
        return None;
    }
    let buffer = sample.buffer()?;
    let (start, end) = super::stream_interval(sample)?;
    let bytes = buffer.map_readable().ok()?;
    let raw = std::str::from_utf8(&bytes).ok()?.trim_end_matches('\0');
    let text: Arc<str> = match caps.get::<&str>("format").ok()? {
        "utf8" => raw.into(),
        "pango-markup" if !raw.contains(['<', '&']) => raw.into(),
        "pango-markup" => {
            let fragment = format!("<markup>{raw}</markup>");
            let doc = roxmltree::Document::parse(&fragment).ok()?;
            doc.descendants()
                .filter(|n| n.is_text())
                .filter_map(|n| n.text())
                .collect::<String>()
                .into()
        }
        _ => return None,
    };
    (!text.trim().is_empty()).then_some(SubtitleCue {
        start: start.into(),
        end: end.map(Into::into),
        text,
    })
}

#[cfg(test)]
#[path = "../../tests/unit/video_timeline.rs"]
mod tests;
