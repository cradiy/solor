use super::*;

#[test]
fn rgba_output_uses_the_decoder_visible_rectangle() -> Result<()> {
    gst::init()?;
    let info = gst_video::VideoInfo::builder(gst_video::VideoFormat::Rgba, 4, 3).build()?;
    let output = FrameOutput::new(Arc::new(|_| {}), None, Weak::new());
    let pixels: Vec<u8> = (0..48).collect();
    for (crop, expected) in [
        ((1, 1, 2, 2), [&pixels[20..28], &pixels[36..44]].concat()),
        ((0, 1, 4, 2), pixels[16..48].to_vec()),
    ] {
        let mut buffer = gst::Buffer::from_mut_slice(pixels.clone());
        gst_video::VideoCropMeta::add(buffer.make_mut(), crop);
        let sample = gst::Sample::builder()
            .caps(&info.to_caps()?)
            .buffer(&buffer)
            .build();
        let frame = output.frame(&sample)?;
        assert_eq!((frame.width, frame.height), (crop.2, crop.3));
        assert_eq!(frame.rgba.as_ref(), expected);
    }
    Ok(())
}

#[test]
fn a_rotated_stream_presents_only_the_visible_pixels() -> Result<()> {
    gst::init()?;
    let sink = gst_app::AppSink::builder().build();
    let pad = sink.static_pad("sink").unwrap();
    let output = Arc::new(FrameOutput::new(Arc::new(|_| {}), None, Weak::new()));
    output.watch_orientation(&pad);
    pad.set_active(true)?;
    pad.send_event(gst::event::StreamStart::new("rotated"));
    let mut tags = gst::TagList::new();
    tags.make_mut()
        .add::<gst::tags::ImageOrientation>(&"rotate-90", gst::TagMergeMode::Replace);
    pad.send_event(gst::event::Tag::new(tags));

    let info = gst_video::VideoInfo::builder(gst_video::VideoFormat::Rgba, 4, 3).build()?;
    let pixels: Vec<u8> = (0..12).flat_map(|index| [index; 4]).collect();
    let mut buffer = gst::Buffer::from_mut_slice(pixels);
    gst_video::VideoCropMeta::add(buffer.make_mut(), (1, 1, 3, 2));
    let sample = gst::Sample::builder()
        .caps(&info.to_caps()?)
        .buffer(&buffer)
        .build();
    let frame = output.frame(&sample)?;
    assert_eq!([frame.width, frame.height], [2, 3]);
    assert_eq!(
        frame.rgba.as_ref(),
        [9, 5, 10, 6, 11, 7].map(|n| [n; 4]).as_flattened()
    );

    pad.send_event(gst::event::StreamStart::new("upright"));
    let frame = output.frame(&sample)?;
    assert_eq!([frame.width, frame.height], [3, 2]);
    assert_eq!(
        frame.rgba.as_ref(),
        [5, 6, 7, 9, 10, 11].map(|n| [n; 4]).as_flattened()
    );
    pad.set_active(false)?;
    Ok(())
}
