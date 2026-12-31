//! OpenType COLRv0 and COLRv1 color glyph rasterization and CPU compositing tests.
use std::path::Path;

use anyhow::Result;
use solor::{
    Draw, Fonts, Styled, Ui, component, div, px,
    raster::{
        Clip, DeviceSize, RasterScale,
        glyphs::{GlyphContent, GlyphMask, GlyphRasterizer},
    },
    rgb, rgba, text,
};
use solor_render_cpu::pixels::Surface;

/// Builds a minimal valid OpenType font containing:
/// - `'A'` (U+0041, gid 1): monochrome square outline
/// - `'😀'` (U+1F600, gid 2): COLRv1 layered linear gradient + yellow center + ClipList (empty glyf)
/// - `'🎯'` (U+1F3AF, gid 3): COLRv0 red outer + blue inner square (also has monochrome glyf)
/// - `'🌈'` (U+1F308, gid 4): COLRv1 sweep gradient without ClipList (tests bounds discovery)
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
        push_i16(&mut g, 1); // numberOfContours
        push_i16(&mut g, x0);
        push_i16(&mut g, y0);
        push_i16(&mut g, x1);
        push_i16(&mut g, y1);
        push_u16(&mut g, 3); // endPtsOfContours[0]
        push_u16(&mut g, 0); // instructionLength
        // 4 on-curve points, using 16-bit deltas (flags = 0x01)
        g.extend_from_slice(&[0x01, 0x01, 0x01, 0x01]);
        // X deltas: (x0, y0) -> (x0, y1) -> (x1, y1) -> (x1, y0) (clockwise winding)
        push_i16(&mut g, x0);
        push_i16(&mut g, 0);
        push_i16(&mut g, x1 - x0);
        push_i16(&mut g, 0);
        // Y deltas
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

    // glyf + loca (format 1: u32 offsets)
    let glyph_blobs: [Vec<u8>; 7] = [
        Vec::new(),                          // 0: .notdef
        make_rect_glyph(100, 0, 900, 800),   // 1: 'A' (monochrome)
        Vec::new(),                          // 2: '😀' (COLRv1 only, empty glyf)
        make_rect_glyph(50, 0, 950, 900),    // 3: '🎯' (COLRv0 overrides fallback glyf)
        Vec::new(),                          // 4: '🌈' (COLRv1 sweep without ClipList)
        make_rect_glyph(100, 0, 900, 800),   // 5: outer layer shape
        make_rect_glyph(300, 200, 700, 600), // 6: inner layer shape
    ];
    let mut glyf = Vec::new();
    let mut loca = Vec::new();
    for blob in &glyph_blobs {
        push_u32(&mut loca, glyf.len() as u32);
        glyf.extend_from_slice(blob);
    }
    push_u32(&mut loca, glyf.len() as u32);

    // head (54 bytes)
    let mut head = Vec::new();
    push_u32(&mut head, 0x0001_0000);
    push_u32(&mut head, 0x0001_0000);
    push_u32(&mut head, 0); // checksumAdjustment
    push_u32(&mut head, 0x5F0F_3CF5); // magicNumber
    push_u16(&mut head, 0x000B); // flags
    push_u16(&mut head, 1000); // unitsPerEm
    head.extend_from_slice(&[0; 16]); // created, modified
    push_i16(&mut head, 0); // xMin
    push_i16(&mut head, -200); // yMin
    push_i16(&mut head, 1000); // xMax
    push_i16(&mut head, 900); // yMax
    push_u16(&mut head, 0); // macStyle
    push_u16(&mut head, 8); // lowestRecPPEM
    push_i16(&mut head, 2); // fontDirectionHint
    push_i16(&mut head, 1); // indexToLocFormat = long
    push_i16(&mut head, 0); // glyphDataFormat

    // hhea (36 bytes)
    let mut hhea = Vec::new();
    push_u32(&mut hhea, 0x0001_0000);
    push_i16(&mut hhea, 850); // ascent
    push_i16(&mut hhea, -150); // descent
    push_i16(&mut hhea, 0); // lineGap
    push_u16(&mut hhea, 1000); // advanceWidthMax
    push_i16(&mut hhea, 0); // minLeftSideBearing
    push_i16(&mut hhea, 0); // minRightSideBearing
    push_i16(&mut hhea, 950); // xMaxExtent
    push_i16(&mut hhea, 1); // caretSlopeRise
    push_i16(&mut hhea, 0); // caretSlopeRun
    push_i16(&mut hhea, 0); // caretOffset
    hhea.extend_from_slice(&[0; 8]); // reserved
    push_i16(&mut hhea, 0); // metricDataFormat
    push_u16(&mut hhea, num_glyphs);

    // hmtx
    let mut hmtx = Vec::new();
    for _ in 0..num_glyphs {
        push_u16(&mut hmtx, 1000);
        push_i16(&mut hmtx, 0);
    }

    // maxp (v1.0, 32 bytes)
    let mut maxp = Vec::new();
    push_u32(&mut maxp, 0x0001_0000);
    push_u16(&mut maxp, num_glyphs);
    push_u16(&mut maxp, 4); // maxPoints
    push_u16(&mut maxp, 1); // maxContours
    maxp.extend_from_slice(&[0; 22]);

    // OS/2 (v4, 96 bytes)
    let mut os2 = Vec::new();
    push_u16(&mut os2, 4); // version
    push_i16(&mut os2, 1000); // xAvgCharWidth
    push_u16(&mut os2, 400); // usWeightClass
    push_u16(&mut os2, 5); // usWidthClass
    push_u16(&mut os2, 0); // fsType
    os2.extend_from_slice(&[0; 52]); // subscript/superscript/strikeout/panose/unicodeRange
    os2.extend_from_slice(b"SOLR"); // achVendID
    push_u16(&mut os2, 0x0040); // fsSelection (REGULAR)
    push_u16(&mut os2, 0x0041); // usFirstCharIndex
    push_u16(&mut os2, 0xFFFF); // usLastCharIndex
    push_i16(&mut os2, 850); // sTypoAscender
    push_i16(&mut os2, -150); // sTypoDescender
    push_i16(&mut os2, 0); // sTypoLineGap
    push_u16(&mut os2, 850); // usWinAscent
    push_u16(&mut os2, 150); // usWinDescent
    push_u32(&mut os2, 1); // ulCodePageRange1
    push_u32(&mut os2, 0); // ulCodePageRange2
    push_i16(&mut os2, 500); // sxHeight
    push_i16(&mut os2, 700); // sCapHeight
    push_u16(&mut os2, 0); // usDefaultChar
    push_u16(&mut os2, 0x0020); // usBreakChar
    push_u16(&mut os2, 0); // usMaxContext

    // post (v3.0, 32 bytes)
    let mut post = Vec::new();
    push_u32(&mut post, 0x0003_0000);
    post.extend_from_slice(&[0; 28]);

    // name (Windows UTF-16BE platform 3, encoding 1)
    let family = "SolorColorTest";
    let subfamily = "Regular";
    let encode_utf16 = |s: &str| -> Vec<u8> {
        let mut out = Vec::new();
        for u in s.encode_utf16() {
            push_u16(&mut out, u);
        }
        out
    };
    let s1 = encode_utf16(family);
    let s2 = encode_utf16(subfamily);
    let records = [(1u16, &s1), (2u16, &s2), (4u16, &s1), (6u16, &s1)];
    let mut name = Vec::new();
    let header_len = 6 + records.len() * 12;
    push_u16(&mut name, 0); // format
    push_u16(&mut name, records.len() as u16);
    push_u16(&mut name, header_len as u16);
    let mut strings = Vec::new();
    for (name_id, bytes) in records {
        push_u16(&mut name, 3); // platformID = Windows
        push_u16(&mut name, 1); // encodingID = Unicode BMP
        push_u16(&mut name, 0x0409); // en-US
        push_u16(&mut name, name_id);
        push_u16(&mut name, bytes.len() as u16);
        push_u16(&mut name, strings.len() as u16);
        strings.extend_from_slice(bytes);
    }
    name.extend_from_slice(&strings);

    // cmap: format 12 (full Unicode) under platform 3 encoding 10
    let mut fmt12 = Vec::new();
    let groups: [(u32, u32, u32); 4] = [
        (0x0041, 0x0041, 1),   // 'A' -> gid 1
        (0x1F308, 0x1F308, 4), // '🌈' -> gid 4
        (0x1F3AF, 0x1F3AF, 3), // '🎯' -> gid 3
        (0x1F600, 0x1F600, 2), // '😀' -> gid 2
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
    push_u16(&mut cmap, 1); // 1 subtable
    push_u16(&mut cmap, 3); // Windows
    push_u16(&mut cmap, 10); // Unicode full repertoire
    push_u32(&mut cmap, 12); // subtable offset
    cmap.extend_from_slice(&fmt12);

    // CPAL v0: 4 BGRA entries (Red, Blue, Yellow, Magenta)
    let mut cpal = Vec::new();
    push_u16(&mut cpal, 0); // version
    push_u16(&mut cpal, 4); // numPaletteEntries
    push_u16(&mut cpal, 1); // numPalettes
    push_u16(&mut cpal, 4); // numColorRecords
    push_u32(&mut cpal, 14); // colorRecordsArrayOffset
    push_u16(&mut cpal, 0); // colorRecordIndices[0]
    cpal.extend_from_slice(&[
        0, 0, 255, 255, // 0: Red (BGRA)
        255, 0, 0, 255, // 1: Blue (BGRA)
        0, 220, 255, 255, // 2: Yellow (BGRA)
        255, 0, 255, 255, // 3: Magenta (BGRA)
    ]);

    // COLR v1:
    // - v0: gid 3 -> [(gid 5, palette 0 Red), (gid 6, palette 1 Blue)]
    // - v1: gid 2 -> PaintColrLayers(first=0, num=2)
    //       layer 0: PaintGlyph(gid 5) -> PaintLinearGradient((100,0),(900,0),(100,800), [0:Red, 1:Blue])
    //       layer 1: PaintGlyph(gid 6) -> PaintSolid(palette 2 Yellow)
    //       gid 4 -> PaintGlyph(gid 5) -> PaintSweepGradient((500,400), 0..360, [0:Red, 0.5:Blue, 1:Yellow])
    // - ClipList: gid 2 -> [100, 0, 900, 800]
    let mut v0_base = Vec::new();
    push_u16(&mut v0_base, 3); // gid 3
    push_u16(&mut v0_base, 0); // firstLayerIndex
    push_u16(&mut v0_base, 2); // numLayers

    let mut v0_layers = Vec::new();
    push_u16(&mut v0_layers, 5);
    push_u16(&mut v0_layers, 0); // Red
    push_u16(&mut v0_layers, 6);
    push_u16(&mut v0_layers, 1); // Blue

    // Build LayerList for gid 2
    let mut layer0_paint = Vec::new();
    // PaintGlyph(format=10, offset=6, gid=5)
    layer0_paint.push(10);
    push_u24(&mut layer0_paint, 6);
    push_u16(&mut layer0_paint, 5);
    // PaintLinearGradient(format=4, colorLineOffset=16, x0=100, y0=0, x1=900, y1=0, x2=100, y2=800)
    layer0_paint.push(4);
    push_u24(&mut layer0_paint, 16);
    push_i16(&mut layer0_paint, 100);
    push_i16(&mut layer0_paint, 0);
    push_i16(&mut layer0_paint, 900);
    push_i16(&mut layer0_paint, 0);
    push_i16(&mut layer0_paint, 100);
    push_i16(&mut layer0_paint, 800);
    // ColorLine(extend=Pad(0), numStops=2)
    layer0_paint.push(0);
    push_u16(&mut layer0_paint, 2);
    push_i16(&mut layer0_paint, 0); // offset 0.0
    push_u16(&mut layer0_paint, 0); // Red
    push_i16(&mut layer0_paint, 0x4000); // alpha 1.0
    push_i16(&mut layer0_paint, 0x4000); // offset 1.0
    push_u16(&mut layer0_paint, 1); // Blue
    push_i16(&mut layer0_paint, 0x4000); // alpha 1.0

    let mut layer1_paint = Vec::new();
    // PaintGlyph(format=10, offset=6, gid=6)
    layer1_paint.push(10);
    push_u24(&mut layer1_paint, 6);
    push_u16(&mut layer1_paint, 6);
    // PaintSolid(format=2, palette=2 Yellow, alpha=1.0)
    layer1_paint.push(2);
    push_u16(&mut layer1_paint, 2);
    push_i16(&mut layer1_paint, 0x4000);

    let mut layer_list = Vec::new();
    push_u32(&mut layer_list, 2);
    let l0_off = 4 + 8;
    let l1_off = l0_off + layer0_paint.len() as u32;
    push_u32(&mut layer_list, l0_off);
    push_u32(&mut layer_list, l1_off);
    layer_list.extend_from_slice(&layer0_paint);
    layer_list.extend_from_slice(&layer1_paint);

    // Build BaseGlyphList (gid 2 and gid 4)
    let mut gid2_paint = Vec::new();
    gid2_paint.push(1); // PaintColrLayers
    gid2_paint.push(2); // numLayers
    push_u32(&mut gid2_paint, 0); // firstLayerIndex

    let mut gid4_paint = Vec::new();
    // PaintGlyph(format=10, offset=6, gid=5)
    gid4_paint.push(10);
    push_u24(&mut gid4_paint, 6);
    push_u16(&mut gid4_paint, 5);
    // PaintSweepGradient(format=8, colorLineOffset=12, cx=500, cy=400, start=-1.0 (0deg), end=1.0 (360deg))
    gid4_paint.push(8);
    push_u24(&mut gid4_paint, 12);
    push_i16(&mut gid4_paint, 500);
    push_i16(&mut gid4_paint, 400);
    push_i16(&mut gid4_paint, -0x4000); // -1.0 -> 0 deg
    push_i16(&mut gid4_paint, 0x4000); // +1.0 -> 360 deg
    // ColorLine(extend=Pad(0), numStops=3)
    gid4_paint.push(0);
    push_u16(&mut gid4_paint, 3);
    push_i16(&mut gid4_paint, 0); // 0.0
    push_u16(&mut gid4_paint, 0); // Red
    push_i16(&mut gid4_paint, 0x4000);
    push_i16(&mut gid4_paint, 0x2000); // 0.5
    push_u16(&mut gid4_paint, 1); // Blue
    push_i16(&mut gid4_paint, 0x4000);
    push_i16(&mut gid4_paint, 0x4000); // 1.0
    push_u16(&mut gid4_paint, 2); // Yellow
    push_i16(&mut gid4_paint, 0x4000);

    let mut base_glyph_list = Vec::new();
    push_u32(&mut base_glyph_list, 2);
    let g2_off = 4 + 2 * 6;
    let g4_off = g2_off + gid2_paint.len() as u32;
    push_u16(&mut base_glyph_list, 2);
    push_u32(&mut base_glyph_list, g2_off);
    push_u16(&mut base_glyph_list, 4);
    push_u32(&mut base_glyph_list, g4_off);
    base_glyph_list.extend_from_slice(&gid2_paint);
    base_glyph_list.extend_from_slice(&gid4_paint);

    // Build ClipList (gid 2 -> [100, 0, 900, 800])
    let mut clip_list = Vec::new();
    clip_list.push(1); // format
    push_u32(&mut clip_list, 1); // numClips
    push_u16(&mut clip_list, 2); // startGlyphID
    push_u16(&mut clip_list, 2); // endGlyphID
    push_u24(&mut clip_list, 12); // clipBoxOffset (1 + 4 + 7 = 12)
    clip_list.push(1); // ClipBoxFormat1
    push_i16(&mut clip_list, 100);
    push_i16(&mut clip_list, 0);
    push_i16(&mut clip_list, 900);
    push_i16(&mut clip_list, 800);

    // Assemble COLR table
    let mut colr = Vec::new();
    let v0_base_off = 34u32;
    let v0_layer_off = v0_base_off + v0_base.len() as u32;
    let bgl_off = v0_layer_off + v0_layers.len() as u32;
    let ll_off = bgl_off + base_glyph_list.len() as u32;
    let cl_off = ll_off + layer_list.len() as u32;
    push_u16(&mut colr, 1); // version
    push_u16(&mut colr, 1); // numBaseGlyphRecords
    push_u32(&mut colr, v0_base_off);
    push_u32(&mut colr, v0_layer_off);
    push_u16(&mut colr, 2); // numLayerRecords
    push_u32(&mut colr, bgl_off);
    push_u32(&mut colr, ll_off);
    push_u32(&mut colr, cl_off);
    push_u32(&mut colr, 0); // varIndexMapOffset
    push_u32(&mut colr, 0); // itemVariationStoreOffset
    colr.extend_from_slice(&v0_base);
    colr.extend_from_slice(&v0_layers);
    colr.extend_from_slice(&base_glyph_list);
    colr.extend_from_slice(&layer_list);
    colr.extend_from_slice(&clip_list);

    // Assemble SFNT container with tables sorted by tag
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
    push_u32(&mut sfnt, 0x0001_0000); // sfntVersion = TrueType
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

#[test]
fn colrv1_and_colrv0_rasterize_as_color_while_monochrome_stays_tinted() -> Result<()> {
    let font_bytes = build_synthetic_colr_font();
    let mut ui = Ui::with_font(font_bytes)?;
    let size = DeviceSize {
        width: 240,
        height: 80,
    };
    // Render with pure green text ink: monochrome 'A' must be tinted green,
    // while COLRv1 ('😀', '🌈') and COLRv0 ('🎯') must retain their red/blue/yellow palette colors.
    let view = ui.mount(component(|_| {
        div()
            .w_full()
            .h_full()
            .bg(rgb(0xffffff))
            .child(text("A😀🎯🌈").text_size(px(40.)).text_color(rgb(0x00ff00)))
    }))?;
    ui.layout(view, size.at_unit_scale())?;
    let frame = ui.record_frame(view)?;

    // Verify GlyphRasterizer produces Mask for 'A' and premultiplied Color for the 3 COLR glyphs.
    let paragraph = frame
        .draws()
        .iter()
        .find_map(|d| match d {
            Draw::Text { paragraph, .. } => Some(paragraph),
            _ => None,
        })
        .expect("paragraph draw");
    let mut rasterizer = GlyphRasterizer::default();
    let mut contents = Vec::new();
    rasterizer.visit(
        paragraph,
        None,
        solor::layout::Origin::default(),
        RasterScale::ONE,
        Clip::canvas(size),
        |_key, _pos, rasterize| {
            let mut mask = GlyphMask::default();
            rasterize(&mut mask)?;
            assert!(mask.placement.width > 0 && mask.placement.height > 0);
            if mask.content == GlyphContent::Color {
                assert_eq!(
                    mask.data.len(),
                    mask.placement.width as usize * mask.placement.height as usize * 4
                );
                // Verify premultiplied invariant: r, g, b <= a
                for px in mask.data.as_chunks::<4>().0 {
                    assert!(px[0] <= px[3] && px[1] <= px[3] && px[2] <= px[3]);
                }
            }
            contents.push(mask.content);
            Ok(())
        },
    )?;
    assert_eq!(
        contents,
        vec![
            GlyphContent::Mask,
            GlyphContent::Color,
            GlyphContent::Color,
            GlyphContent::Color,
        ]
    );

    // Render on CPU surface and verify distinct green (A), red, blue, and yellow pixels appear.
    let surface = Surface::draw_view(&frame, size, RasterScale::ONE)?;
    let pixels = surface.rgba.as_chunks::<4>().0;
    let has_green_text = pixels.iter().any(|p| p[0] < 30 && p[1] > 220 && p[2] < 30);
    let has_red = pixels.iter().any(|p| p[0] > 220 && p[1] < 40 && p[2] < 40);
    let has_blue = pixels.iter().any(|p| p[0] < 40 && p[1] < 40 && p[2] > 220);
    let has_yellow = pixels.iter().any(|p| p[0] > 220 && p[1] > 180 && p[2] < 40);
    assert!(has_green_text, "monochrome 'A' should be tinted green");
    assert!(has_red, "COLR glyphs should contain red pixels");
    assert!(has_blue, "COLR glyphs should contain blue pixels");
    assert!(has_yellow, "COLRv1 glyph should contain yellow pixels");
    Ok(())
}

#[test]
fn colr_glyphs_respect_text_alpha_and_cache_reuse() -> Result<()> {
    use solor::platform::{ViewRenderer, WindowBackground};
    use solor_render_cpu::CpuRenderer;

    let font_bytes = build_synthetic_colr_font();
    let mut ui = Ui::with_font(font_bytes)?;
    let size = DeviceSize {
        width: 120,
        height: 60,
    };
    let view = ui.mount(component(|_| {
        div()
            .w_full()
            .h_full()
            .bg(rgb(0x000000))
            .child(text("😀🎯").text_size(px(36.)).text_color(rgba(0x00ff0080)))
    }))?;
    ui.layout(view, size.at_unit_scale())?;
    let frame = ui.record_frame(view)?;
    let fresh = Surface::draw_view(&frame, size, RasterScale::ONE)?;
    let pixels = fresh.rgba.as_chunks::<4>().0;
    // With 50% text alpha over black, red/blue channels should be attenuated near ~128, never full 255.
    let max_red = pixels.iter().map(|p| p[0]).max().unwrap_or(0);
    let max_blue = pixels.iter().map(|p| p[2]).max().unwrap_or(0);
    assert!(
        (100..=150).contains(&max_red),
        "expected ~50% red channel, got {max_red}"
    );
    assert!(
        (100..=150).contains(&max_blue),
        "expected ~50% blue channel, got {max_blue}"
    );

    // Retained CpuRenderer (using GlyphMasks cache) must match fresh render byte-for-byte.
    let mut renderer = CpuRenderer::from(WindowBackground::Opaque);
    let first = renderer.render(frame, size.at_unit_scale(), RasterScale::ONE, false)?;
    assert_eq!(first.rgba, fresh.rgba);
    let second_frame = ui.record_frame(view)?;
    let second = renderer.render(second_frame, size.at_unit_scale(), RasterScale::ONE, false)?;
    assert_eq!(second.rgba, fresh.rgba);
    Ok(())
}

#[test]
fn system_noto_colrv1_renders_colored_emoji_when_installed() -> Result<()> {
    let noto_path = Path::new("/usr/share/fonts/google-noto-color-emoji-fonts/Noto-COLRv1.ttf");
    if !noto_path.exists() {
        return Ok(());
    }
    let mut fonts = Fonts::empty();
    let family = fonts.load_font(noto_path)?;
    fonts.set_default_family(&family)?;
    let mut ui = Ui::with_fonts(fonts);
    let size = DeviceSize {
        width: 320,
        height: 80,
    };
    let view = ui.mount(component(|_| {
        div().w_full().h_full().bg(rgb(0xffffff)).child(
            text("😀🚀🎨❤️🌈")
                .text_size(px(40.))
                .text_color(rgb(0x111111)),
        )
    }))?;
    ui.layout(view, size.at_unit_scale())?;
    let frame = ui.record_frame(view)?;
    let surface = Surface::draw_view(&frame, size, RasterScale::ONE)?;
    // Count strongly saturated colorful pixels (channel spread > 80) to prove real COLRv1 color output.
    let colorful_pixels = surface
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| {
            let max = p[0].max(p[1]).max(p[2]);
            let min = p[0].min(p[1]).min(p[2]);
            max - min > 80
        })
        .count();
    assert!(
        colorful_pixels > 500,
        "expected Noto-COLRv1 emojis to produce rich colorful pixels, got {colorful_pixels}"
    );
    Ok(())
}
