use gst::prelude::*;
use gst_video::{
    VideoColorMatrix, VideoColorPrimaries, VideoColorRange, VideoColorimetry, VideoTransferFunction,
};
use h264_reader::{
    avcc::AvcDecoderConfigurationRecord,
    nal::{
        Nal, RefNal,
        sps::{ChromaFormat, SeqParameterSet},
    },
};

pub(super) fn attach(player: &gst::Element) {
    player.connect("element-setup", false, |args| {
        let decoder = args[1].get::<gst_video::VideoDecoder>().ok()?;
        let sink = decoder.static_pad("sink")?;
        let src = decoder.static_pad("src")?;
        on_caps(&sink, complete_avc);
        on_caps(&src, move |caps| {
            let output = caps.structure(0)?;
            if output.name() != "video/x-raw" || output.has_field("chroma-site") {
                return None;
            }
            let format = output.get::<&str>("format").ok()?;
            let subsampled = match format {
                "NV12" | "I420" => true,
                "DMA_DRM" => {
                    output.get::<&str>("drm-format").ok()?.split(':').next() == Some("NV12")
                }
                _ => false,
            };
            if !subsampled {
                return None;
            }
            let input = sink.current_caps()?;
            let input = input.structure(0)?;
            if input.name() != "video/x-h264" || input.get::<&str>("chroma-format").ok()? != "4:2:0"
            {
                return None;
            }
            let site = input.get::<&str>("chroma-site").ok()?;
            let mut corrected = caps.to_owned();
            corrected
                .make_mut()
                .structure_mut(0)?
                .set("chroma-site", site);
            Some(corrected)
        });
        None
    });
}

fn on_caps(
    pad: &gst::Pad,
    edit: impl Fn(&gst::CapsRef) -> Option<gst::Caps> + Send + Sync + 'static,
) {
    pad.add_probe(gst::PadProbeType::EVENT_DOWNSTREAM, move |_, probe| {
        if let Some(event) = probe.event_mut()
            && let gst::EventView::Caps(previous) = event.view()
            && let Some(caps) = edit(previous.caps())
        {
            *event = gst::event::Caps::builder(&caps)
                .seqnum(event.seqnum())
                .running_time_offset(event.running_time_offset())
                .build();
        }
        gst::PadProbeReturn::Ok
    });
}

// AVC supplies its parameter sets out of band. A caps change scopes the hints to
// this decoder and stream, including after a source replacement.
fn complete_avc(caps: &gst::CapsRef) -> Option<gst::Caps> {
    let input = caps.structure(0)?;
    if input.name() != "video/x-h264" || input.get::<&str>("stream-format").ok()? != "avc" {
        return None;
    }
    let previous = input
        .get::<&str>("colorimetry")
        .ok()
        .and_then(|value| value.parse::<VideoColorimetry>().ok());
    if input.has_field("chroma-site")
        && previous
            .as_ref()
            .is_some_and(|c| c.range() != VideoColorRange::Unknown)
    {
        return None;
    }
    let codec = input.get::<gst::Buffer>("codec_data").ok()?;
    let data = codec.map_readable().ok()?;
    let config = AvcDecoderConfigurationRecord::try_from(data.as_slice()).ok()?;
    // Without a selected PPS, multiple SPS entries can describe different pictures.
    if config.num_of_sequence_parameter_sets() != 1 {
        return None;
    }
    let bytes = config.sequence_parameter_sets().next()?.ok()?;
    if bytes.is_empty() {
        return None;
    }
    let sps = SeqParameterSet::from_bits(RefNal::new(bytes, &[], true).rbsp_bits()).ok()?;
    let vui = sps.vui_parameters?;
    let color = vui.video_signal_type.and_then(|signal| {
        if previous
            .as_ref()
            .is_some_and(|c| c.range() != VideoColorRange::Unknown)
        {
            return None;
        }
        let range = if signal.video_full_range_flag {
            VideoColorRange::Range0_255
        } else {
            VideoColorRange::Range16_235
        };
        let (matrix, transfer, primaries) = if let Some(color) = previous {
            (color.matrix(), color.transfer(), color.primaries())
        } else if let Some(color) = signal.colour_description {
            (
                VideoColorMatrix::from_iso(color.matrix_coefficients.into()),
                VideoTransferFunction::from_iso(color.transfer_characteristics.into()),
                VideoColorPrimaries::from_iso(color.colour_primaries.into()),
            )
        } else {
            (
                VideoColorMatrix::Unknown,
                VideoTransferFunction::Unknown,
                VideoColorPrimaries::Unknown,
            )
        };
        Some(VideoColorimetry::new(range, matrix, transfer, primaries))
    });
    let site = vui.chroma_loc_info.and_then(|loc| {
        if input.has_field("chroma-site")
            || sps.chroma_info.chroma_format != ChromaFormat::YUV420
            || loc.chroma_sample_loc_type_top_field != loc.chroma_sample_loc_type_bottom_field
        {
            return None;
        }
        match loc.chroma_sample_loc_type_top_field {
            0 => Some("mpeg2"),
            1 => Some("jpeg"),
            2 => Some("cosited"),
            _ => None,
        }
    });
    if color.is_none() && site.is_none() {
        return None;
    }
    let mut corrected = caps.to_owned();
    let fields = corrected.make_mut().structure_mut(0)?;
    if let Some(color) = color {
        fields.set("colorimetry", color.to_string());
    }
    if let Some(site) = site {
        fields.set("chroma-site", site);
    }
    Some(corrected)
}
