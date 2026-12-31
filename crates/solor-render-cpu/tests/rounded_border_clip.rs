//! Regression test ensuring `overflow_hidden()` clips children to the inner padding-box rounded
//! rect so opaque children never paint over a parent's rounded corner borders.
use anyhow::Result;
use solor::{Styled, Ui, component, div, layout::Size, px, raster::RasterScale, rgb};
use solor_render_cpu::pixels::Surface;

#[test]
fn overflow_hidden_rounded_clip_preserves_parent_corner_border() -> Result<()> {
    let mut ui = Ui::new();
    let view = ui.mount(component(|_| {
        div().w_full().h_full().bg(rgb(0xf2efe9)).p(px(10.0)).child(
            div()
                .w(px(100.0))
                .h(px(100.0))
                .rounded(px(16.0))
                .overflow_hidden()
                .border(px(2.0))
                .border_color(rgb(0x111111))
                .child(div().w_full().h_full().bg(rgb(0xffffff))),
        )
    }))?;

    let size = Size {
        width: px(120.0),
        height: px(120.0),
    };
    let scale = RasterScale::ONE;
    let physical = scale.buffer_size(size)?;
    ui.flush()?;
    ui.layout(view, size)?;
    let pointer = ui.prepare_pointer_frame(view)?;
    ui.accept_pointer_frame(pointer)?;
    let frame = ui.record_frame(view)?;
    let surface = Surface::draw_view(&frame, physical, scale)?;

    let pixel = |x: usize, y: usize| -> [u8; 4] {
        let i = (y * 120 + x) * 4;
        [
            surface.rgba[i],
            surface.rgba[i + 1],
            surface.rgba[i + 2],
            surface.rgba[i + 3],
        ]
    };

    // Straight top edge (x = 60, y = 10..11) has dark 2px border.
    let top_border = pixel(60, 10);
    assert!(
        top_border[0] < 40,
        "straight top border should be dark: {top_border:?}"
    );

    // Top-right rounded corner arc center: box is [10..110]x[10..110], corner circle center is
    // (110 - 16, 10 + 16) = (94, 26), outer radius = 16, inner radius = 14, midpoint = 15 along 45 deg:
    // (94 + 15 * 0.707, 26 - 15 * 0.707) = (104.6, 15.4).
    let arc_px = pixel(104, 15);
    assert!(
        arc_px[0] < 60,
        "rounded corner border arc must not be painted over by opaque child: {arc_px:?}"
    );

    // Interior just inside inner radius (12px along 45 deg -> (102, 17)) must be white child!
    let inner_px = pixel(102, 18);
    assert!(
        inner_px[0] > 220,
        "interior inside inner corner radius should show white child: {inner_px:?}"
    );

    Ok(())
}
