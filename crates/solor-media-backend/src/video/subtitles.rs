use gst::prelude::*;
use solor_media_core::{SubtitleCue, VideoEvent, VideoObserver};
use std::sync::{Arc, Mutex};

pub(super) fn orient_before_overlay(player: &gst::Element) {
    player.connect("element-setup", false, |args| {
        let element = args[1].get::<gst::Element>().ok()?;
        if element.factory()?.name() == "subtitleoverlay"
            && let Err(error) = insert_orientation_filter(&element)
        {
            gst::element_error!(
                element,
                gst::CoreError::Failed,
                ("Preparing subtitle overlay: {error:#}")
            );
        }
        None
    });
}

fn insert_orientation_filter(overlay: &gst::Element) -> anyhow::Result<()> {
    use anyhow::Context;
    let bin = overlay
        .parent()
        .and_downcast::<gst::Bin>()
        .context("missing subtitle bin")?;
    let input = overlay
        .static_pad("video_sink")
        .context("missing subtitle video input")?;
    let upstream = input.peer().context("unlinked subtitle video input")?;
    const FILTER: &str = "solor-subtitle-orientation";
    if upstream
        .parent_element()
        .is_some_and(|element| element.name() == FILTER)
    {
        return Ok(());
    }
    // Normalize the video before the subtitle renderer lays out its glyphs. In auto
    // mode videoflip also resets the orientation tag consumed by the frame sink.
    let flip = gst::parse::bin_from_description_with_name(
        "videoconvert ! videoflip video-direction=auto",
        true,
        FILTER,
    )?;
    let sink = flip.static_pad("sink").context("missing rotation input")?;
    let src = flip.static_pad("src").context("missing rotation output")?;
    bin.add(&flip)?;
    upstream.unlink(&input)?;
    upstream.link(&sink)?;
    src.link(&input)?;
    flip.sync_state_with_parent()?;
    Ok(())
}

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
