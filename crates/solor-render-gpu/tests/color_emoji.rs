//! GPU vs CPU parity for OpenType COLRv0/COLRv1 color glyphs and monochrome text.
use std::path::Path;

use anyhow::Result;
use solor::{
    Fonts, Styled, Ui, ViewFrame, component, div, px,
    raster::{DeviceSize, RasterScale},
    rgb, rgba, text,
};
use solor_render_cpu::pixels::Surface;
use solor_render_gpu::Renderer;

fn build_synthetic_colr_font() -> Vec<u8> {
    fn push_u16(buf: &mut Vec<u8>, v: u16) {
        buf.extend_from_slice(&v.to_be_bytes());
    }
    fn push_i16(buf: &mut Vec<u8>, v: i16) {
        buf.extend_from_slice(&v.to_be_bytes());
    }
    fn push_u24(buf: &mut Vec<u8>, v: u32) {
        let b = v.to_be_bytes();
        buf.extend_from_slice(&b[1..4]);
    }
    fn push_u32(buf: &mut Vec<u8>, v: u32) {
        buf.extend_from_slice(&v.to_be_bytes());
    }
    fn make_rect_glyph(x0: i16, y0: i16, x1: i16, y1: i16) -> Vec<u8> {
        let mut g = Vec::new();
        push_i16(&mut g, 1);
        push_i16(&mut g, x0);
        push_i16(&mut g, y0);
        push_i16(&mut g, x1);
        push_i16(&mut g, y1);
        push_u16(&mut g, 3);
        push_u16(&mut g, 0);
        g.extend_from_slice(&[0x01, 0x01, 0x01, 0x01]);
        push_i16(&mut g, x0);
        push_i16(&mut g, 0);
        push_i16(&mut g, x1 - x0);
        push_i16(&mut g, 0);
        push_i16(&mut g, y0);
        push_i16(&mut g, y1 - y0);
        push_i16(&mut g, 0);
        push_i16(&mut g, -(y1 - y0));
        while g.len() % 4 != 0 {
            g.push(0);
        }
        g
    }

    let num_glyphs: u16 = 7;
    let glyph_blobs: [Vec<u8>; 7] = [
        Vec::new(),
        make_rect_glyph(100, 0, 900, 800),
        Vec::new(),
        make_rect_glyph(50, 0, 950, 900),
        Vec::new(),
        make_rect_glyph(100, 0, 900, 800),
        make_rect_glyph(300, 200, 700, 600),
    ];
    let mut glyf = Vec::new();
    let mut loca = Vec::new();
    for blob in &glyph_blobs {
        push_u32(&mut loca, glyf.len() as u32);
        glyf.extend_from_slice(blob);
    }
    push_u32(&mut loca, glyf.len() as u32);

    let mut head = Vec::new();
    push_u32(&mut head, 0x0001_0000);
    push_u32(&mut head, 0x0001_0000);
    push_u32(&mut head, 0);
    push_u32(&mut head, 0x5F0F_3CF5);
    push_u16(&mut head, 0x000B);
    push_u16(&mut head, 1000);
    head.extend_from_slice(&[0; 16]);
    push_i16(&mut head, 0);
    push_i16(&mut head, -200);
    push_i16(&mut head, 1000);
    push_i16(&mut head, 900);
    push_u16(&mut head, 0);
    push_u16(&mut head, 8);
    push_i16(&mut head, 2);
    push_i16(&mut head, 1);
    push_i16(&mut head, 0);

    let mut hhea = Vec::new();
    push_u32(&mut hhea, 0x0001_0000);
    push_i16(&mut hhea, 850);
    push_i16(&mut hhea, -150);
    push_i16(&mut hhea, 0);
    push_u16(&mut hhea, 1000);
    push_i16(&mut hhea, 0);
    push_i16(&mut hhea, 0);
    push_i16(&mut hhea, 950);
    push_i16(&mut hhea, 1);
    push_i16(&mut hhea, 0);
    push_i16(&mut hhea, 0);
    hhea.extend_from_slice(&[0; 8]);
    push_i16(&mut hhea, 0);
    push_u16(&mut hhea, num_glyphs);

    let mut hmtx = Vec::new();
    for _ in 0..num_glyphs {
        push_u16(&mut hmtx, 1000);
        push_i16(&mut hmtx, 0);
    }

    let mut maxp = Vec::new();
    push_u32(&mut maxp, 0x0001_0000);
    push_u16(&mut maxp, num_glyphs);
    push_u16(&mut maxp, 4);
    push_u16(&mut maxp, 1);
    maxp.extend_from_slice(&[0; 22]);

    let mut os2 = Vec::new();
    push_u16(&mut os2, 4);
    push_i16(&mut os2, 1000);
    push_u16(&mut os2, 400);
    push_u16(&mut os2, 5);
    push_u16(&mut os2, 0);
    os2.extend_from_slice(&[0; 52]);
    os2.extend_from_slice(b"SOLR");
    push_u16(&mut os2, 0x0040);
    push_u16(&mut os2, 0x0041);
    push_u16(&mut os2, 0xFFFF);
    push_i16(&mut os2, 850);
    push_i16(&mut os2, -150);
    push_i16(&mut os2, 0);
    push_u16(&mut os2, 850);
    push_u16(&mut os2, 150);
    push_u32(&mut os2, 1);
    push_u32(&mut os2, 0);
    push_i16(&mut os2, 500);
    push_i16(&mut os2, 700);
    push_u16(&mut os2, 0);
    push_u16(&mut os2, 0x0020);
    push_u16(&mut os2, 0);

    let mut post = Vec::new();
    push_u32(&mut post, 0x0003_0000);
    post.extend_from_slice(&[0; 28]);

    let encode_utf16 = |s: &str| -> Vec<u8> {
        let mut out = Vec::new();
        for u in s.encode_utf16() {
            push_u16(&mut out, u);
        }
        out
    };
    let s1 = encode_utf16("SolorColorTest");
    let s2 = encode_utf16("Regular");
    let records = [(1u16, &s1), (2u16, &s2), (4u16, &s1), (6u16, &s1)];
    let mut name = Vec::new();
    push_u16(&mut name, 0);
    push_u16(&mut name, records.len() as u16);
    push_u16(&mut name, (6 + records.len() * 12) as u16);
    let mut strings = Vec::new();
    for (name_id, bytes) in records {
        push_u16(&mut name, 3);
        push_u16(&mut name, 1);
        push_u16(&mut name, 0x0409);
        push_u16(&mut name, name_id);
        push_u16(&mut name, bytes.len() as u16);
        push_u16(&mut name, strings.len() as u16);
        strings.extend_from_slice(bytes);
    }
    name.extend_from_slice(&strings);

    let mut fmt12 = Vec::new();
    let groups: [(u32, u32, u32); 4] = [
        (0x0041, 0x0041, 1),
        (0x1F308, 0x1F308, 4),
        (0x1F3AF, 0x1F3AF, 3),
        (0x1F600, 0x1F600, 2),
    ];
    push_u16(&mut fmt12, 12);
    push_u16(&mut fmt12, 0);
    push_u32(&mut fmt12, (16 + groups.len() * 12) as u32);
    push_u32(&mut fmt12, 0);
    push_u32(&mut fmt12, groups.len() as u32);
    for (start, end, gid) in groups {
        push_u32(&mut fmt12, start);
        push_u32(&mut fmt12, end);
        push_u32(&mut fmt12, gid);
    }
    let mut cmap = Vec::new();
    push_u16(&mut cmap, 0);
    push_u16(&mut cmap, 1);
    push_u16(&mut cmap, 3);
    push_u16(&mut cmap, 10);
    push_u32(&mut cmap, 12);
    cmap.extend_from_slice(&fmt12);

    let mut cpal = Vec::new();
    push_u16(&mut cpal, 0);
    push_u16(&mut cpal, 4);
    push_u16(&mut cpal, 1);
    push_u16(&mut cpal, 4);
    push_u32(&mut cpal, 14);
    push_u16(&mut cpal, 0);
    cpal.extend_from_slice(&[
        0, 0, 255, 255, // Red
        255, 0, 0, 255, // Blue
        0, 220, 255, 255, // Yellow
        255, 0, 255, 255, // Magenta
    ]);

    let mut v0_base = Vec::new();
    push_u16(&mut v0_base, 3);
    push_u16(&mut v0_base, 0);
    push_u16(&mut v0_base, 2);

    let mut v0_layers = Vec::new();
    push_u16(&mut v0_layers, 5);
    push_u16(&mut v0_layers, 0);
    push_u16(&mut v0_layers, 6);
    push_u16(&mut v0_layers, 1);

    let mut layer0_paint = Vec::new();
    layer0_paint.push(10);
    push_u24(&mut layer0_paint, 6);
    push_u16(&mut layer0_paint, 5);
    layer0_paint.push(4);
    push_u24(&mut layer0_paint, 16);
    push_i16(&mut layer0_paint, 100);
    push_i16(&mut layer0_paint, 0);
    push_i16(&mut layer0_paint, 900);
    push_i16(&mut layer0_paint, 0);
    push_i16(&mut layer0_paint, 100);
    push_i16(&mut layer0_paint, 800);
    layer0_paint.push(0);
    push_u16(&mut layer0_paint, 2);
    push_i16(&mut layer0_paint, 0);
    push_u16(&mut layer0_paint, 0);
    push_i16(&mut layer0_paint, 0x4000);
    push_i16(&mut layer0_paint, 0x4000);
    push_u16(&mut layer0_paint, 1);
    push_i16(&mut layer0_paint, 0x4000);

    let mut layer1_paint = Vec::new();
    layer1_paint.push(10);
    push_u24(&mut layer1_paint, 6);
    push_u16(&mut layer1_paint, 6);
    layer1_paint.push(2);
    push_u16(&mut layer1_paint, 2);
    push_i16(&mut layer1_paint, 0x4000);

    let mut layer_list = Vec::new();
    push_u32(&mut layer_list, 2);
    let l0_off = 12;
    let l1_off = l0_off + layer0_paint.len() as u32;
    push_u32(&mut layer_list, l0_off);
    push_u32(&mut layer_list, l1_off);
    layer_list.extend_from_slice(&layer0_paint);
    layer_list.extend_from_slice(&layer1_paint);

    let mut gid2_paint = Vec::new();
    gid2_paint.push(1);
    gid2_paint.push(2);
    push_u32(&mut gid2_paint, 0);

    let mut gid4_paint = Vec::new();
    gid4_paint.push(10);
    push_u24(&mut gid4_paint, 6);
    push_u16(&mut gid4_paint, 5);
    gid4_paint.push(8);
    push_u24(&mut gid4_paint, 12);
    push_i16(&mut gid4_paint, 500);
    push_i16(&mut gid4_paint, 400);
    push_i16(&mut gid4_paint, -0x4000);
    push_i16(&mut gid4_paint, 0x4000);
    gid4_paint.push(0);
    push_u16(&mut gid4_paint, 3);
    push_i16(&mut gid4_paint, 0);
    push_u16(&mut gid4_paint, 0);
    push_i16(&mut gid4_paint, 0x4000);
    push_i16(&mut gid4_paint, 0x2000);
    push_u16(&mut gid4_paint, 1);
    push_i16(&mut gid4_paint, 0x4000);
    push_i16(&mut gid4_paint, 0x4000);
    push_u16(&mut gid4_paint, 2);
    push_i16(&mut gid4_paint, 0x4000);

    let mut base_glyph_list = Vec::new();
    push_u32(&mut base_glyph_list, 2);
    let g2_off = 16;
    let g4_off = g2_off + gid2_paint.len() as u32;
    push_u16(&mut base_glyph_list, 2);
    push_u32(&mut base_glyph_list, g2_off);
    push_u16(&mut base_glyph_list, 4);
    push_u32(&mut base_glyph_list, g4_off);
    base_glyph_list.extend_from_slice(&gid2_paint);
    base_glyph_list.extend_from_slice(&gid4_paint);

    let mut clip_list = Vec::new();
    clip_list.push(1);
    push_u32(&mut clip_list, 1);
    push_u16(&mut clip_list, 2);
    push_u16(&mut clip_list, 2);
    push_u24(&mut clip_list, 12);
    clip_list.push(1);
    push_i16(&mut clip_list, 100);
    push_i16(&mut clip_list, 0);
    push_i16(&mut clip_list, 900);
    push_i16(&mut clip_list, 800);

    let mut colr = Vec::new();
    let v0_base_off = 34u32;
    let v0_layer_off = v0_base_off + v0_base.len() as u32;
    let bgl_off = v0_layer_off + v0_layers.len() as u32;
    let ll_off = bgl_off + base_glyph_list.len() as u32;
    let cl_off = ll_off + layer_list.len() as u32;
    push_u16(&mut colr, 1);
    push_u16(&mut colr, 1);
    push_u32(&mut colr, v0_base_off);
    push_u32(&mut colr, v0_layer_off);
    push_u16(&mut colr, 2);
    push_u32(&mut colr, bgl_off);
    push_u32(&mut colr, ll_off);
    push_u32(&mut colr, cl_off);
    push_u32(&mut colr, 0);
    push_u32(&mut colr, 0);
    colr.extend_from_slice(&v0_base);
    colr.extend_from_slice(&v0_layers);
    colr.extend_from_slice(&base_glyph_list);
    colr.extend_from_slice(&layer_list);
    colr.extend_from_slice(&clip_list);

    let mut tables: Vec<([u8; 4], Vec<u8>)> = vec![
        (*b"COLR", colr),
        (*b"CPAL", cpal),
        (*b"OS/2", os2),
        (*b"cmap", cmap),
        (*b"glyf", glyf),
        (*b"head", head),
        (*b"hhea", hhea),
        (*b"hmtx", hmtx),
        (*b"loca", loca),
        (*b"maxp", maxp),
        (*b"name", name),
        (*b"post", post),
    ];
    tables.sort_by_key(|(tag, _)| *tag);

    let num_tables = tables.len() as u16;
    let mut sfnt = Vec::new();
    push_u32(&mut sfnt, 0x0001_0000);
    push_u16(&mut sfnt, num_tables);
    let entry_selector = (num_tables as f32).log2().floor() as u16;
    let search_range = (1u16 << entry_selector) * 16;
    let range_shift = num_tables * 16 - search_range;
    push_u16(&mut sfnt, search_range);
    push_u16(&mut sfnt, entry_selector);
    push_u16(&mut sfnt, range_shift);

    let mut offset = 12 + tables.len() * 16;
    let mut padded_bodies = Vec::new();
    for (tag, data) in tables {
        let len = data.len() as u32;
        let mut padded = data;
        while padded.len() % 4 != 0 {
            padded.push(0);
        }
        let checksum = padded
            .as_chunks::<4>()
            .0
            .iter()
            .fold(0u32, |acc, c| acc.wrapping_add(u32::from_be_bytes(*c)));
        sfnt.extend_from_slice(&tag);
        push_u32(&mut sfnt, checksum);
        push_u32(&mut sfnt, offset as u32);
        push_u32(&mut sfnt, len);
        offset += padded.len();
        padded_bodies.push(padded);
    }
    for body in padded_bodies {
        sfnt.extend_from_slice(&body);
    }
    sfnt
}

fn gpu_device() -> Result<(wgpu::Device, wgpu::Queue)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    }))?;
    Ok(pollster::block_on(
        adapter.request_device(&Default::default()),
    )?)
}

fn render_gpu(
    device: &wgpu::Device,
    renderer: &mut Renderer,
    frame: &ViewFrame,
    size: DeviceSize,
    scale: RasterScale,
) -> Result<Vec<u8>> {
    let (send, recv) = std::sync::mpsc::channel();
    let index = renderer.capture(frame, size, scale, wgpu::Color::WHITE, move |res| {
        let _ = send.send(res);
    })?;
    device.poll(wgpu::PollType::Wait {
        submission_index: Some(index),
        timeout: None,
    })?;
    recv.recv()?
}

#[test]
#[ignore = "requires a GPU adapter"]
fn gpu_color_glyphs_match_cpu_for_colrv1_colrv0_and_opacity() -> Result<()> {
    let (device, queue) = gpu_device()?;
    let mut renderer = Renderer::new(&device, &queue, wgpu::TextureFormat::Rgba8Unorm)?;

    let size = DeviceSize {
        width: 240,
        height: 120,
    };
    let mut ui = Ui::with_font(build_synthetic_colr_font())?;
    let view = ui.mount(component(|_| {
        div()
            .w_full()
            .h_full()
            .bg(rgb(0xffffff))
            .flex()
            .flex_col()
            .child(text("A😀🎯🌈").text_size(px(40.)).text_color(rgb(0x00ff00)))
            .child(
                text("A😀🎯")
                    .text_size(px(32.))
                    .text_color(rgba(0x0000ff80)),
            )
    }))?;
    ui.layout(view, size.at_unit_scale())?;
    let frame = ui.record_frame(view)?;

    let cpu = Surface::draw_view(&frame, size, RasterScale::ONE)?;
    let gpu = render_gpu(&device, &mut renderer, &frame, size, RasterScale::ONE)?;
    assert_eq!(gpu.len(), cpu.rgba.len());

    let max_diff = cpu
        .rgba
        .iter()
        .zip(&gpu)
        .map(|(a, b)| a.abs_diff(*b))
        .max()
        .unwrap_or(0);
    assert!(
        max_diff <= 2,
        "GPU and CPU color glyph output diverged by {max_diff}"
    );

    // Second render hits both R8 and RGBA8 atlas caches and must remain identical.
    let gpu_cached = render_gpu(&device, &mut renderer, &frame, size, RasterScale::ONE)?;
    assert_eq!(gpu_cached, gpu);

    // Optional real-world parity check against system Noto-COLRv1.ttf when installed.
    let noto_path = Path::new("/usr/share/fonts/google-noto-color-emoji-fonts/Noto-COLRv1.ttf");
    if noto_path.exists() {
        let mut fonts = Fonts::empty();
        let family = fonts.load_font(noto_path)?;
        fonts.set_default_family(&family)?;
        let mut noto_ui = Ui::with_fonts(fonts);
        let noto_size = DeviceSize {
            width: 320,
            height: 80,
        };
        let noto_view = noto_ui.mount(component(|_| {
            div().w_full().h_full().bg(rgb(0xffffff)).child(
                text("😀🚀🎨❤️🌈")
                    .text_size(px(40.))
                    .text_color(rgb(0x111111)),
            )
        }))?;
        noto_ui.layout(noto_view, noto_size.at_unit_scale())?;
        let noto_frame = noto_ui.record_frame(noto_view)?;
        let noto_cpu = Surface::draw_view(&noto_frame, noto_size, RasterScale::ONE)?;
        let noto_gpu = render_gpu(
            &device,
            &mut renderer,
            &noto_frame,
            noto_size,
            RasterScale::ONE,
        )?;
        let noto_diff = noto_cpu
            .rgba
            .iter()
            .zip(&noto_gpu)
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap_or(0);
        assert!(
            noto_diff <= 2,
            "GPU and CPU Noto-COLRv1 output diverged by {noto_diff}"
        );
    }
    Ok(())
}
