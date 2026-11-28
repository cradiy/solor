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
