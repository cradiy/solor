//! Foreground colors and mask coverage at fractional device scale.
use anyhow::Result;
use solor::{
    Draw, Fill, Ink, Rgba, Styled, SvgAsset, Ui, color_stop, component, div, layout::Size,
    linear_gradient, px, raster::RasterScale, rgb, rgba, style::Background, svg, text,
};
use solor_render_cpu::pixels::Surface;

#[test]
fn translucent_horizontal_gradient_matches_per_pixel_reference() -> Result<()> {
    let mut ui = Ui::new();
    let box_fill = Background::from(Fill::Gradient(linear_gradient(
        90.0,
        [
            color_stop(Rgba::new(0x3b, 0x82, 0xf6, 0), 0.0),
            color_stop(Rgba::new(0x10, 0xb9, 0x81, 180), 0.55),
            color_stop(Rgba::new(0xf5, 0x9e, 0x0b, 255), 1.0),
        ],
    )?));
    let view = ui.mount(component(move |_| {
        div().p(px(6.0)).bg(Background::from(rgb(0xf8fafc))).child(
            div()
                .w(px(140.0))
                .h(px(28.0))
                .rounded(px(9.0))
                .bg(box_fill.clone()),
        )
    }))?;
    let size = Size {
        width: px(160.0),
        height: px(48.0),
    };
    let scale = RasterScale(1.5);
    ui.layout(view, size)?;
    let frame = ui.record_frame(view)?;
    let physical = scale.buffer_size(size)?;
    let surface = Surface::draw_view(&frame, physical, scale)?;

    let ramp = linear_gradient(
        90.0,
        [
            color_stop(Rgba::new(0x3b, 0x82, 0xf6, 0), 0.0),
            color_stop(Rgba::new(0x10, 0xb9, 0x81, 180), 0.55),
            color_stop(Rgba::new(0xf5, 0x9e, 0x0b, 255), 1.0),
        ],
    )?;
    // Every pixel inside the rounded rect flat interior must match sample_at(x, y) over #f8fafc.
    let origin_x = 6.0_f64;
    let origin_y = 6.0_f64;
    let box_size = Size {
        width: px(140.0),
        height: px(28.0),
    };
    let bg = [0xf8_u8, 0xfa, 0xfc, 255];
    for py in 12..38 {
        for pxx in 26..196 {
            let lx = ((pxx as f64 + 0.5) / scale.0 - origin_x) as f32;
            let ly = ((py as f64 + 0.5) / scale.0 - origin_y) as f32;
            let c = ramp.sample_at(lx, ly, box_size)?;
            let a = u32::from(c.alpha);
            let expected = if a == 255 {
                [c.red, c.green, c.blue, 255]
            } else {
                let mut out = [0_u8; 4];
                for i in 0..3 {
                    let fg = match i {
                        0 => c.red,
                        1 => c.green,
                        _ => c.blue,
                    };
                    out[i] = ((u32::from(fg) * a + u32::from(bg[i]) * (255 - a) + 127) / 255) as u8;
                }
                out[3] = 255;
                out
            };
            let off = (py * physical.width as usize + pxx) * 4;
            assert_eq!(
                &surface.rgba[off..off + 4],
                &expected,
                "mismatch at ({pxx}, {py})"
            );
        }
    }
    Ok(())
}

#[test]
fn clipped_glyphs_and_svg_sample_the_full_box_through_the_original_mask() -> Result<()> {
    for angle in [0.0, 90.0, 180.0] {
        check_clipped_ink(angle)?;
    }
    Ok(())
}

fn check_clipped_ink(angle: f32) -> Result<()> {
    let mut ui = Ui::with_font(
        include_bytes!("../../../fixtures/fonts/NotoSansCJKsc-fixture.otf").to_vec(),
    )?;
    let ink = ui.context().signal(Ink::from(rgb(0)));
    let icon = SvgAsset::from_bytes(br#"<svg xmlns="http://www.w3.org/2000/svg" width="80" height="20"><ellipse cx="40" cy="10" rx="39" ry="9" opacity=".7"/></svg>"#)?;
    let view = ui.mount(component(move |_| {
        div().items_start().p(px(3.25)).text_color(ink).child(
            div()
                .w(px(51.))
                .items_start()
                .overflow_hidden()
                .child(text("AB CD\nAB CD").w(px(80.)).text_size(px(18.)))
                .child(svg(icon).w(px(80.)).h(px(20.))),
        )
    }))?;
    let size = Size {
        width: px(100.),
        height: px(100.),
    };
    let scale = RasterScale(1.5);
    ui.layout(view, size)?;
    let black = ui.record_frame(view)?;
    let ramp = linear_gradient(
        angle,
        [
            color_stop(rgba(0xb13112cc), 0.0),
            color_stop(rgb(0x246195), 0.45),
            color_stop(rgba(0xe4af2855), 1.0),
        ],
    )?;
    ui.context().set(ink, ramp.clone().into())?;
    ui.flush()?;
    let colored = ui.record_frame(view)?;
    let physical = scale.buffer_size(size)?;
    let reference = Surface::draw_view(&black, physical, scale)?;
    let result = Surface::draw_view(&colored, physical, scale)?;
    assert!(matches!(
        colored.draws(),
        [Draw::Text { .. }, Draw::Svg { .. }]
    ));
    for draw in colored.draws() {
        let (at, size) = match draw {
            Draw::Text { origin, size, .. } | Draw::Svg { origin, size, .. } => (*origin, *size),
            _ => continue,
        };
        let bounds = scale.bounds(at, size);
        let mut edges = 0;
        for y in bounds.top..bounds.bottom {
            for x in bounds.left..bounds.right {
                let offset = (y as usize * physical.width as usize + x as usize) * 4;
                let coverage = 255 - reference.rgba[offset];
                let c = ramp.sample_at(
                    ((x as f64 + 0.5) / scale.0 - f64::from(at.x)) as f32,
                    ((y as f64 + 0.5) / scale.0 - f64::from(at.y)) as f32,
                    size,
                )?;
                let alpha = (u32::from(coverage) * u32::from(c.alpha) + 127) / 255;
                let expected = [c.red, c.green, c.blue, 255]
                    .map(|v| ((u32::from(v) * alpha + 255 * (255 - alpha) + 127) / 255) as u8);
                assert_eq!(&result.rgba[offset..offset + 4], &expected, "({x}, {y})");
                edges += usize::from(coverage > 0 && coverage < 255);
            }
        }
        assert!(edges > 0);
    }
    Ok(())
}
