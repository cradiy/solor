//! Offscreen CPU rasterization contract tests for [`solor_effects::LiquidGlass`].
use anyhow::Result;
use solor::{
    Rgba, Styled, Ui, component, div,
    platform::{WindowBackground, WindowHandler},
    px,
    raster::{DeviceSize, RasterScale},
    rgb,
};
use solor_effects::{GlassLight, LiquidGlass};
use solor_render_cpu::CpuWindow;

fn render_glass_over_backdrop(
    glass: LiquidGlass,
    light: GlassLight,
    left_color: Rgba,
    right_color: Rgba,
) -> Result<Vec<[u8; 4]>> {
    let mut window = CpuWindow::mount_with_background(
        Ui::new(),
        component(move |_| {
            div()
                .w_full()
                .h_full()
                .relative()
                .child(
                    div()
                        .absolute()
                        .left(px(0.0))
                        .top(px(0.0))
                        .w(px(60.0))
                        .h(px(80.0))
                        .bg(left_color),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(60.0))
                        .top(px(0.0))
                        .w(px(60.0))
                        .h(px(80.0))
                        .bg(right_color),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(20.0))
                        .top(px(16.0))
                        .w(px(80.0))
                        .h(px(48.0))
                        .child(
                            glass.apply_with_light(
                                div().w_full().h_full().child(
                                    div()
                                        .absolute()
                                        .left(px(36.0))
                                        .top(px(20.0))
                                        .size(px(8.0))
                                        .bg(rgb(0x00ff00)),
                                ),
                                light,
                            ),
                        ),
                )
        }),
        WindowBackground::Opaque,
    )?;

    let size = solor::layout::Size {
        width: px(120.0),
        height: px(80.0),
    };
    let frame = window.frame(size, RasterScale::ONE)?;
    assert_eq!(
        frame.size,
        DeviceSize {
            width: 120,
            height: 80
        }
    );
    Ok(frame.rgba.as_chunks::<4>().0.to_vec())
}

fn luma(px: [u8; 4]) -> f32 {
    0.2126 * f32::from(px[0]) + 0.7152 * f32::from(px[1]) + 0.0722 * f32::from(px[2])
}

#[test]
fn liquid_glass_renders_on_cpu_preserves_exterior_and_lights_press() -> Result<()> {
    let resting = render_glass_over_backdrop(
        LiquidGlass::regular().radius(px(16.0)),
        GlassLight::studio(),
        rgb(0xd9383a),
        rgb(0x2266dd),
    )?;

    // Pixel at (2, 2) outside the glass & drop shadow stays pure untouched red.
    assert_eq!(resting[2 * 120 + 2], [0xd9, 0x38, 0x3a, 0xff]);
    // Pixel at (20, 16) sits outside the 16px rounded corner (only touched by subtle drop shadow, not glass tint).
    assert!(resting[16 * 120 + 20][0] <= 0xd9 && resting[16 * 120 + 20][1] <= 0x38);
    // Pixel well outside the right half remains pure blue.
    assert_eq!(resting[2 * 120 + 115], [0x22, 0x66, 0xdd, 0xff]);

    // Foreground green square inside the glass stays crisp and unmodified.
    assert_eq!(resting[40 * 120 + 60], [0, 255, 0, 255]);

    // Glass interior over the red half is visibly tinted/frosted relative to raw background.
    let glass_left = resting[40 * 120 + 36];
    assert_ne!(glass_left, [0xd9, 0x38, 0x3a, 0xff]);

    // Directional rim specular glint on a uniform grey backdrop: lit top-left corner (25, 21)
    // gleams substantially brighter than perpendicular unlit top-right corner (95, 21).
    let uniform = render_glass_over_backdrop(
        LiquidGlass::clear().radius(px(16.0)),
        GlassLight::studio(),
        rgb(0x707880),
        rgb(0x707880),
    )?;
    assert!(
        luma(uniform[21 * 120 + 25]) > luma(uniform[21 * 120 + 95]) + 15.0,
        "lit top-left corner ({:?}) should gleam brighter than unlit top-right corner ({:?})",
        uniform[21 * 120 + 25],
        uniform[21 * 120 + 95],
    );

    // Clear low-frost glass also renders cleanly over the split edge without CPU error.
    let clear = render_glass_over_backdrop(
        LiquidGlass::clear().radius(px(14.0)),
        GlassLight::studio(),
        rgb(0xd9383a),
        rgb(0x2266dd),
    )?;
    assert_eq!(clear[40 * 120 + 60], [0, 255, 0, 255]);

    // Press glow near (0.25, 0.5) brightens pixels at (x=40, y=40) inside the box.
    let glowing = render_glass_over_backdrop(
        LiquidGlass::regular().radius(px(16.0)),
        GlassLight::at(0.25, 0.5).press_glow(1.0),
        rgb(0xd9383a),
        rgb(0x2266dd),
    )?;
    assert!(
        luma(glowing[40 * 120 + 40]) > luma(resting[40 * 120 + 40]) + 5.0,
        "press glow should brighten glass luminance near press point"
    );
    let glow_px = glowing[40 * 120 + 40];
    assert!(
        glow_px[0] > glow_px[2] + 40,
        "press glow over red backdrop ({glow_px:?}) should preserve color saturation without white wash"
    );
    Ok(())
}

#[test]
fn paint_scaled_preserves_bright_backdrop_and_transparent_fallback_stays_translucent() -> Result<()>
{
    // 1. Scaled glass over a bright warm backdrop must preserve bright warm colors (no black group isolation)
    //    and expand symmetrically beyond resting edge pixels.
    let mut scaled_window = CpuWindow::mount_with_background(
        Ui::new(),
        component(|_| {
            div().w_full().h_full().relative().bg(rgb(0xffb480)).child(
                div()
                    .absolute()
                    .left(px(20.0))
                    .top(px(16.0))
                    .w(px(80.0))
                    .h(px(48.0))
                    .paint(|cx| {
                        LiquidGlass::clear().radius(px(12.0)).paint_scaled(
                            cx,
                            GlassLight::at(0.6, 0.4).cursor_lean(0.72),
                            1.10,
                        )
                    }),
            )
        }),
        WindowBackground::Opaque,
    )?;
    let size = solor::layout::Size {
        width: px(120.0),
        height: px(80.0),
    };
    let scaled_frame = scaled_window.frame(size, RasterScale::ONE)?;
    let scaled_px = scaled_frame.rgba.as_chunks::<4>().0;
    let center = scaled_px[40 * 120 + 60];
    assert!(
        center[0] > 180 && center[1] > 120 && center[2] > 80 && center[3] == 0xff,
        "scaled glass center ({center:?}) should preserve bright warm backdrop"
    );

    // Compare against unscaled glass: symmetric 1.10x expansion shifts the lit top edge outward by ~2px.
    let mut resting_window = CpuWindow::mount_with_background(
        Ui::new(),
        component(|_| {
            div().w_full().h_full().relative().bg(rgb(0xffb480)).child(
                div()
                    .absolute()
                    .left(px(20.0))
                    .top(px(16.0))
                    .w(px(80.0))
                    .h(px(48.0))
                    .paint(|cx| {
                        LiquidGlass::clear().radius(px(12.0)).paint_scaled(
                            cx,
                            GlassLight::at(0.6, 0.4).cursor_lean(0.72),
                            1.0,
                        )
                    }),
            )
        }),
        WindowBackground::Opaque,
    )?;
    let resting_frame = resting_window.frame(size, RasterScale::ONE)?;
    let resting_px = resting_frame.rgba.as_chunks::<4>().0;
    // Pixel (60, 14) sits 2px above the unscaled top edge (y=16), inside the 1.10x top edge (y=13.6).
    assert_eq!(resting_px[14 * 120 + 60], [0xff, 0xb4, 0x80, 0xff]);
    assert_ne!(
        scaled_px[14 * 120 + 60],
        [0xff, 0xb4, 0x80, 0xff],
        "scaled glass should expand backdrop effect symmetrically into outer rim pixels"
    );

    // 2. Over a fully transparent (0, 0, 0, 0) canvas, glass remains light and translucent (not opaque black).
    let mut transparent_window = CpuWindow::mount_with_background(
        Ui::new(),
        component(|_| {
            div().w_full().h_full().relative().child(
                div()
                    .absolute()
                    .left(px(20.0))
                    .top(px(16.0))
                    .w(px(80.0))
                    .h(px(48.0))
                    .paint(|cx| {
                        LiquidGlass::clear()
                            .radius(px(12.0))
                            .paint(cx, GlassLight::studio());
                        Ok(())
                    }),
            )
        }),
        WindowBackground::Transparent,
    )?;
    let transparent_frame = transparent_window.frame(size, RasterScale::ONE)?;
    let transparent_px = transparent_frame.rgba.as_chunks::<4>().0;
    let trans_center = transparent_px[40 * 120 + 60];
    assert!(
        trans_center[3] > 0 && trans_center[3] < 80,
        "transparent backdrop glass should stay translucent (got {trans_center:?})"
    );
    Ok(())
}

#[test]
fn convex_lens_indents_bar_edge_concavely_with_clean_interior() -> Result<()> {
    // Dark canvas (#101824) with a bright horizontal bar (#d8e0f0 at y = 20..60).
    // A 100x50 bell-profile meniscus pill lens at (20, 15) overhangs 5px above/below the bar:
    // outward meniscus refraction pulls the dark exterior inward along the top/bottom bar edge
    // (concave dent at y = 21) while leaving the interior text zone sharp and unbent.
    let mut window = CpuWindow::mount_with_background(
        Ui::new(),
        component(|_| {
            div()
                .w_full()
                .h_full()
                .relative()
                .bg(rgb(0x101824))
                .child(
                    div()
                        .absolute()
                        .left(px(0.0))
                        .top(px(20.0))
                        .w(px(140.0))
                        .h(px(40.0))
                        .bg(rgb(0xd8e0f0)),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(20.0))
                        .top(px(15.0))
                        .w(px(100.0))
                        .h(px(50.0))
                        .paint(|cx| {
                            LiquidGlass::clear()
                                .lens()
                                .frost(0.0)
                                .bevel(px(12.0))
                                .refraction(px(4.0))
                                .dispersion(0.35)
                                .magnification(0.03)
                                .tint(Rgba::new(255, 255, 255, 14))
                                .paint(cx, GlassLight::studio());
                            Ok(())
                        }),
                )
        }),
        WindowBackground::Opaque,
    )?;

    let size = solor::layout::Size {
        width: px(140.0),
        height: px(80.0),
    };
    let frame = window.frame(size, RasterScale::ONE)?;
    let px_buf = frame.rgba.as_chunks::<4>().0;

    let exterior = px_buf[10 * 140 + 10];
    assert_eq!(exterior, [0x10, 0x18, 0x24, 0xff]);

    let center = px_buf[40 * 140 + 70];
    let concave_dent = px_buf[21 * 140 + 70];
    let corner_bar = px_buf[22 * 140 + 31];
    let interior_text_zone = px_buf[30 * 140 + 70];

    assert!(
        luma(concave_dent) < luma(center) - 55.0,
        "bar top inside lens ({concave_dent:?}) should be pulled dark by concave outward meniscus vs center ({center:?})"
    );
    assert!(
        luma(corner_bar) > luma(exterior) + 80.0,
        "corner bar edge ({corner_bar:?}) should stay bright without corner-claw artifacts vs exterior ({exterior:?})"
    );
    assert!(
        (luma(interior_text_zone) - luma(center)).abs() < 15.0,
        "interior text zone ({interior_text_zone:?}) should stay sharp and close to center ({center:?})"
    );
    Ok(())
}

#[test]
fn convex_lens_indents_end_cap_concentrically_matching_top_and_bottom() -> Result<()> {
    // Dark canvas (#101824) with a bright rounded-pill track (#d8e0f0) inset 5px inside
    // a 100x50 lens on all four sides (left=25, top=20, w=90, h=40, rounded=999).
    // Isotropic 360-degree meniscus refraction must indent the left end-cap identically
    // to the top/bottom bar edges.
    let mut window = CpuWindow::mount_with_background(
        Ui::new(),
        component(|_| {
            div()
                .w_full()
                .h_full()
                .relative()
                .bg(rgb(0x101824))
                .child(
                    div()
                        .absolute()
                        .left(px(25.0))
                        .top(px(20.0))
                        .w(px(90.0))
                        .h(px(40.0))
                        .rounded(px(999.0))
                        .bg(rgb(0xd8e0f0)),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(20.0))
                        .top(px(15.0))
                        .w(px(100.0))
                        .h(px(50.0))
                        .paint(|cx| {
                            LiquidGlass::clear()
                                .lens()
                                .frost(0.0)
                                .bevel(px(12.0))
                                .refraction(px(4.0))
                                .dispersion(0.35)
                                .magnification(0.03)
                                .tint(Rgba::new(255, 255, 255, 14))
                                .paint(cx, GlassLight::studio());
                            Ok(())
                        }),
                )
        }),
        WindowBackground::Opaque,
    )?;

    let size = solor::layout::Size {
        width: px(140.0),
        height: px(80.0),
    };
    let frame = window.frame(size, RasterScale::ONE)?;
    let px_buf = frame.rgba.as_chunks::<4>().0;

    let center = px_buf[40 * 140 + 70];
    let top_indent = px_buf[21 * 140 + 70];
    let left_indent = px_buf[40 * 140 + 26];

    assert!(
        luma(top_indent) < luma(center) - 55.0,
        "top rim ({top_indent:?}) should pull dark exterior into bright track vs center ({center:?})"
    );
    assert!(
        luma(left_indent) < luma(center) - 55.0,
        "left end-cap ({left_indent:?}) should pull dark exterior into bright track vs center ({center:?})"
    );
    assert!(
        (luma(left_indent) - luma(top_indent)).abs() < 25.0,
        "left end-cap indent ({left_indent:?}) should match top indent ({top_indent:?}) symmetrically"
    );
    Ok(())
}

#[test]
fn frosted_panel_rim_stays_softly_frosted_without_chromatic_text_stripes() -> Result<()> {
    let mut window = CpuWindow::mount_with_background(
        Ui::new(),
        component(|_| {
            div()
                .w_full()
                .h_full()
                .relative()
                .bg(rgb(0xf6d8ec))
                .child(
                    div()
                        .absolute()
                        .left(px(10.0))
                        .top(px(26.0))
                        .w(px(140.0))
                        .h(px(2.0))
                        .bg(rgb(0x181c28)),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(16.0))
                        .top(px(20.0))
                        .w(px(128.0))
                        .h(px(84.0))
                        .paint(|cx| {
                            LiquidGlass::regular()
                                .radius(px(16.0))
                                .bevel(px(20.0))
                                .refraction(px(7.5))
                                .frost(0.74)
                                .dispersion(0.20)
                                .paint(cx, GlassLight::studio());
                            Ok(())
                        }),
                )
        }),
        WindowBackground::Opaque,
    )?;

    let size = solor::layout::Size {
        width: px(160.0),
        height: px(120.0),
    };
    let frame = window.frame(size, RasterScale::ONE)?;
    let px_buf = frame.rgba.as_chunks::<4>().0;

    let mut min_luma = f32::MAX;
    let mut lumas = Vec::with_capacity(23);
    for y in 20..=42 {
        let p = px_buf[y * 160 + 80];
        let rb_split = (i32::from(p[0]) - i32::from(p[2])).abs();
        assert!(
            rb_split <= 28,
            "frosted rim pixel at y={y} ({p:?}) should not exhibit neon cyan/magenta dispersion splitting (|R-B|={rb_split})"
        );
        let l = luma(p);
        min_luma = min_luma.min(l);
        lumas.push(l);
    }

    assert!(
        min_luma > 145.0,
        "frosted rim minimum luma ({min_luma:.1}) should remain softly blurred over dark background stroke"
    );

    let local_minima = lumas
        .windows(3)
        .filter(|w| w[1] + 6.0 < w[0] && w[1] + 6.0 < w[2])
        .count();
    assert!(
        local_minima <= 1,
        "monotonic frosted rim should not fold dark background stroke into multiple minima (found {local_minima}, lumas={lumas:.1?})"
    );
    Ok(())
}

#[test]
fn fade_params_dissolves_glass_cleanly_to_background() -> Result<()> {
    let base = LiquidGlass::regular().radius(px(16.0));
    let full = base.params(GlassLight::studio());
    assert_eq!(LiquidGlass::with_fade_params(full, 1.0), full);
    let dissolved = LiquidGlass::with_fade_params(full, 0.0);

    let shader = base.into_shader();
    let cpu = LiquidGlass::cpu_filter();
    let mut window = CpuWindow::mount_with_background(
        Ui::new(),
        component(move |_| {
            div().w_full().h_full().relative().bg(rgb(0x4a78c2)).child(
                div()
                    .absolute()
                    .left(px(16.0))
                    .top(px(16.0))
                    .w(px(88.0))
                    .h(px(48.0))
                    .paint({
                        let shader = shader.clone();
                        let cpu = cpu.clone();
                        move |cx| {
                            cx.backdrop_effect_with_cpu(shader.clone(), dissolved, cpu.clone());
                            Ok(())
                        }
                    }),
            )
        }),
        WindowBackground::Opaque,
    )?;

    let frame = window.frame(
        solor::layout::Size {
            width: px(120.0),
            height: px(80.0),
        },
        RasterScale::ONE,
    )?;
    let px_buf = frame.rgba.as_chunks::<4>().0;
    let raw = [0x4a, 0x78, 0xc2, 0xff];
    // Both rim (17, 17) and interior (60, 40) match the untouched background cleanly.
    assert_eq!(px_buf[17 * 120 + 17], raw);
    assert_eq!(px_buf[40 * 120 + 60], raw);
    Ok(())
}

#[test]
fn cursor_light_orbits_rim_highlight_360_without_singularity() -> Result<()> {
    fn render_aimed(dx: f32, dy: f32, lean: f32) -> Result<Vec<[u8; 4]>> {
        let glass = LiquidGlass::clear().radius(px(16.0));
        let shader = glass.into_shader();
        let cpu = LiquidGlass::cpu_filter();
        let params =
            LiquidGlass::with_cursor_light_params(glass.params(GlassLight::studio()), dx, dy, lean);
        let mut window = CpuWindow::mount_with_background(
            Ui::new(),
            component(move |_| {
                div().w_full().h_full().relative().bg(rgb(0x687078)).child(
                    div()
                        .absolute()
                        .left(px(20.0))
                        .top(px(16.0))
                        .w(px(80.0))
                        .h(px(48.0))
                        .paint({
                            let shader = shader.clone();
                            let cpu = cpu.clone();
                            move |cx| {
                                cx.backdrop_effect_with_cpu(shader.clone(), params, cpu.clone());
                                Ok(())
                            }
                        }),
                )
            }),
            WindowBackground::Opaque,
        )?;
        let frame = window.frame(
            solor::layout::Size {
                width: px(120.0),
                height: px(80.0),
            },
            RasterScale::ONE,
        )?;
        Ok(frame.rgba.as_chunks::<4>().0.to_vec())
    }

    let corner_peak = |buf: &[[u8; 4]],
                       xs: std::ops::RangeInclusive<usize>,
                       ys: std::ops::RangeInclusive<usize>|
     -> f32 {
        let mut best = 0.0_f32;
        for y in ys {
            for x in xs.clone() {
                best = best.max(luma(buf[y * 120 + x]));
            }
        }
        best
    };

    // Aimed top-right (1, -1): top-right corner outshines top-left and bottom-right.
    let tr_aim = render_aimed(1.0, -1.0, 0.85)?;
    let tr_at_tl = corner_peak(&tr_aim, 23..=27, 19..=23);
    let tr_at_tr = corner_peak(&tr_aim, 93..=97, 19..=23);
    let tr_at_br = corner_peak(&tr_aim, 93..=97, 57..=61);
    assert!(
        tr_at_tr > tr_at_tl + 12.0 && tr_at_tr > tr_at_br + 12.0,
        "top-right aim should move brightest rim to top-right: tl={tr_at_tl:.1}, tr={tr_at_tr:.1}, br={tr_at_br:.1}"
    );

    // Aimed bottom-right (1, 1) — directly opposite studio light (-1, -1): no cancellation, br wins.
    let br_aim = render_aimed(1.0, 1.0, 0.85)?;
    let br_at_tl = corner_peak(&br_aim, 23..=27, 19..=23);
    let br_at_tr = corner_peak(&br_aim, 93..=97, 19..=23);
    let br_at_br = corner_peak(&br_aim, 93..=97, 57..=61);
    assert!(
        br_at_br > br_at_tl + 10.0 && br_at_br > br_at_tr + 12.0,
        "bottom-right aim opposite studio light should flip peak cleanly: tl={br_at_tl:.1}, tr={br_at_tr:.1}, br={br_at_br:.1}"
    );

    // Aimed bottom-left (-1, 1): bottom-left corner outshines top-left and bottom-right.
    let bl_aim = render_aimed(-1.0, 1.0, 0.85)?;
    let bl_at_tl = corner_peak(&bl_aim, 23..=27, 19..=23);
    let bl_at_bl = corner_peak(&bl_aim, 23..=27, 57..=61);
    let bl_at_br = corner_peak(&bl_aim, 93..=97, 57..=61);
    assert!(
        bl_at_bl > bl_at_tl + 12.0 && bl_at_bl > bl_at_br + 12.0,
        "bottom-left aim should move brightest rim to bottom-left: tl={bl_at_tl:.1}, bl={bl_at_bl:.1}, br={bl_at_br:.1}"
    );

    Ok(())
}

#[test]
fn cursor_light_on_wide_pill_does_not_squash_vertical_aim() -> Result<()> {
    fn render_pill(dy: f32) -> Result<Vec<[u8; 4]>> {
        let glass = LiquidGlass::clear().pill();
        let shader = glass.into_shader();
        let cpu = LiquidGlass::cpu_filter();
        let params = LiquidGlass::with_cursor_light_params(
            glass.params(GlassLight::studio()),
            0.0,
            dy,
            0.85,
        );
        let mut window = CpuWindow::mount_with_background(
            Ui::new(),
            component(move |_| {
                div().w_full().h_full().relative().bg(rgb(0x687078)).child(
                    div()
                        .absolute()
                        .left(px(20.0))
                        .top(px(22.0))
                        .w(px(200.0))
                        .h(px(36.0))
                        .paint({
                            let shader = shader.clone();
                            let cpu = cpu.clone();
                            move |cx| {
                                cx.backdrop_effect_with_cpu(shader.clone(), params, cpu.clone());
                                Ok(())
                            }
                        }),
                )
            }),
            WindowBackground::Opaque,
        )?;
        let frame = window.frame(
            solor::layout::Size {
                width: px(240.0),
                height: px(80.0),
            },
            RasterScale::ONE,
        )?;
        Ok(frame.rgba.as_chunks::<4>().0.to_vec())
    }

    let edge_peak = |buf: &[[u8; 4]], ys: std::ops::RangeInclusive<usize>| -> f32 {
        ys.map(|y| luma(buf[y * 240 + 120])).fold(0.0_f32, f32::max)
    };

    let up = render_pill(-1.0)?;
    let up_top = edge_peak(&up, 22..=25);
    let up_bot = edge_peak(&up, 55..=58);
    assert!(
        up_top > up_bot + 10.0,
        "upward aim on wide 200x36 pill should brighten top rim over bottom: top={up_top:.1}, bot={up_bot:.1}"
    );

    let down = render_pill(1.0)?;
    let down_top = edge_peak(&down, 22..=25);
    let down_bot = edge_peak(&down, 55..=58);
    assert!(
        down_bot > down_top + 8.0,
        "downward aim on wide 200x36 pill should brighten bottom rim over top: top={down_top:.1}, bot={down_bot:.1}"
    );
    Ok(())
}

#[test]
fn dark_convex_lens_without_rim_light_retains_visible_perimeter_edge() -> Result<()> {
    let mut window = CpuWindow::mount_with_background(
        Ui::new(),
        component(|_| {
            div().w_full().h_full().relative().bg(rgb(0x0b101b)).child(
                div()
                    .absolute()
                    .left(px(20.0))
                    .top(px(15.0))
                    .w(px(100.0))
                    .h(px(50.0))
                    .paint(|cx| {
                        LiquidGlass::clear()
                            .lens()
                            .frost(0.0)
                            .bevel(px(12.0))
                            .refraction(px(4.0))
                            .rim_light(0.0)
                            .dark(true)
                            .tint(solor::rgba(0xffffff24))
                            .paint(cx, GlassLight::studio());
                        Ok(())
                    }),
            )
        }),
        WindowBackground::Opaque,
    )?;

    let size = solor::layout::Size {
        width: px(140.0),
        height: px(80.0),
    };
    let frame = window.frame(size, RasterScale::ONE)?;
    let px_buf = frame.rgba.as_chunks::<4>().0;
    let bg_luma = luma(px_buf[5 * 140 + 5]);

    // Sample outermost pixel on each of the four sides of the 100x50 pill at (20, 15).
    let top = (15..=17)
        .map(|y| luma(px_buf[y * 140 + 70]))
        .fold(0.0_f32, f32::max);
    let bottom = (62..=64)
        .map(|y| luma(px_buf[y * 140 + 70]))
        .fold(0.0_f32, f32::max);
    let left = (20..=22)
        .map(|x| luma(px_buf[40 * 140 + x]))
        .fold(0.0_f32, f32::max);
    let right = (117..=119)
        .map(|x| luma(px_buf[40 * 140 + x]))
        .fold(0.0_f32, f32::max);

    for (side, edge_luma) in [
        ("top", top),
        ("bottom", bottom),
        ("left", left),
        ("right", right),
    ] {
        assert!(
            edge_luma > bg_luma + 15.0,
            "dark convex lens without rim_light should retain visible {side} edge: edge={edge_luma:.1}, bg={bg_luma:.1}"
        );
    }
    assert!(
        (top - bottom).abs() < 8.0,
        "perimeter edge without rim_light should stay uniform vertically: top={top:.1}, bottom={bottom:.1}"
    );
    assert!(
        (left - right).abs() < 8.0,
        "perimeter edge without rim_light should stay uniform horizontally: left={left:.1}, right={right:.1}"
    );
    Ok(())
}

#[test]
fn clear_lenses_produce_visible_chromatic_dispersion_splitting() -> Result<()> {
    for (name, glass) in [
        (
            "pill",
            LiquidGlass::clear()
                .pill()
                .frost(0.0)
                .bevel(px(14.0))
                .refraction(px(9.0))
                .dispersion(0.58)
                .rim_light(0.0)
                .dark(true)
                .tint(solor::rgba(0xffffff22)),
        ),
        (
            "convex_lens",
            LiquidGlass::clear()
                .lens()
                .frost(0.0)
                .bevel(px(14.0))
                .refraction(px(5.5))
                .dispersion(0.48)
                .rim_light(0.0)
                .dark(true)
                .tint(solor::rgba(0xffffff24)),
        ),
    ] {
        let mut window = CpuWindow::mount_with_background(
            Ui::new(),
            component(move |_| {
                div()
                    .w_full()
                    .h_full()
                    .relative()
                    .bg(rgb(0x0b101b))
                    .child(
                        div()
                            .absolute()
                            .left(px(26.0))
                            .top(px(0.0))
                            .w(px(6.0))
                            .h(px(80.0))
                            .bg(rgb(0xffffff)),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(px(20.0))
                            .top(px(15.0))
                            .w(px(100.0))
                            .h(px(50.0))
                            .paint(move |cx| {
                                glass.paint(cx, GlassLight::studio());
                                Ok(())
                            }),
                    )
            }),
            WindowBackground::Opaque,
        )?;
        let size = solor::layout::Size {
            width: px(140.0),
            height: px(80.0),
        };
        let frame = window.frame(size, RasterScale::ONE)?;
        let px_buf = frame.rgba.as_chunks::<4>().0;
        let max_rb_split = (15..=64)
            .flat_map(|y| (20..=119).map(move |x| (x, y)))
            .map(|(x, y)| {
                let p = px_buf[y * 140 + x];
                (i32::from(p[0]) - i32::from(p[2])).abs()
            })
            .max()
            .unwrap_or(0);
        assert!(
            max_rb_split >= 20,
            "{name} clear lens should show controlled prismatic RGB splitting along high-contrast edge (max |R-B|={max_rb_split})"
        );
    }
    Ok(())
}

#[test]
fn regular_frost_diffuses_interior_sharp_lines_and_lights_opposite_diagonal_corners() -> Result<()>
{
    // 1. A 2px sharp dark stripe behind the interior center of Regular glass must diffuse
    //    smoothly without leaving a high-contrast unblurred double-exposure dip.
    let mut window = CpuWindow::mount_with_background(
        Ui::new(),
        component(|_| {
            div()
                .w_full()
                .h_full()
                .relative()
                .bg(rgb(0xf4d8ea))
                .child(
                    div()
                        .absolute()
                        .left(px(59.0))
                        .top(px(0.0))
                        .w(px(2.0))
                        .h(px(80.0))
                        .bg(rgb(0x101420)),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(16.0))
                        .top(px(12.0))
                        .w(px(88.0))
                        .h(px(56.0))
                        .paint(|cx| {
                            LiquidGlass::regular()
                                .radius(px(18.0))
                                .paint(cx, GlassLight::studio());
                            Ok(())
                        }),
                )
        }),
        WindowBackground::Opaque,
    )?;
    let frame = window.frame(
        solor::layout::Size {
            width: px(120.0),
            height: px(80.0),
        },
        RasterScale::ONE,
    )?;
    let px_buf = frame.rgba.as_chunks::<4>().0;
    let over_line = luma(px_buf[40 * 120 + 59]);
    let beside_line = luma(px_buf[40 * 120 + 56]);
    assert!(
        (beside_line - over_line).abs() < 12.0,
        "regular glass interior should smoothly diffuse a 2px dark stripe without sharp double-exposure ghosting: over={over_line:.1}, beside={beside_line:.1}"
    );

    // 2. Opposite NW and SE diagonal corners both gleam brighter than perpendicular NE and SW corners.
    let uniform = render_glass_over_backdrop(
        LiquidGlass::regular().radius(px(16.0)),
        GlassLight::studio(),
        rgb(0x585c66),
        rgb(0x585c66),
    )?;
    let corner_peak =
        |xs: std::ops::RangeInclusive<usize>, ys: std::ops::RangeInclusive<usize>| -> f32 {
            let mut best = 0.0_f32;
            for y in ys {
                for x in xs.clone() {
                    best = best.max(luma(uniform[y * 120 + x]));
                }
            }
            best
        };
    let nw = corner_peak(23..=27, 19..=23);
    let se = corner_peak(93..=97, 57..=61);
    let ne = corner_peak(93..=97, 19..=23);
    let sw = corner_peak(23..=27, 57..=61);
    assert!(
        nw > ne + 15.0 && se > ne + 10.0 && se > sw + 10.0,
        "studio diagonal rim should highlight both NW ({nw:.1}) and SE ({se:.1}) over NE ({ne:.1}) and SW ({sw:.1})"
    );
    Ok(())
}

#[test]
fn stretched_convex_lens_tapers_into_elliptical_droplet_with_clean_exterior() -> Result<()> {
    let base_lens = LiquidGlass::clear()
        .lens()
        .frost(0.0)
        .bevel(px(12.0))
        .refraction(px(6.0))
        .rim_light(0.85)
        .tint(Rgba::new(255, 255, 255, 18));
    let stretched_params =
        LiquidGlass::with_stretch_params(base_lens.params(GlassLight::studio()), 1.80);

    let size = solor::layout::Size {
        width: px(160.0),
        height: px(80.0),
    };
    let render_with = |params: [f32; 4]| -> Result<Vec<[u8; 4]>> {
        let shader = base_lens.into_shader();
        let cpu = LiquidGlass::cpu_filter();
        let mut win = CpuWindow::mount_with_background(
            Ui::new(),
            component(move |_| {
                let shader = shader.clone();
                let cpu = cpu.clone();
                div()
                    .w_full()
                    .h_full()
                    .relative()
                    .bg(rgb(0x101824))
                    .child(
                        div()
                            .absolute()
                            .left(px(0.0))
                            .top(px(20.0))
                            .w(px(160.0))
                            .h(px(40.0))
                            .bg(rgb(0xd8e0f0)),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(px(10.0))
                            .top(px(18.0))
                            .w(px(140.0))
                            .h(px(44.0))
                            .paint(move |cx| {
                                cx.backdrop_effect_with_cpu(shader.clone(), params, cpu.clone());
                                Ok(())
                            }),
                    )
            }),
            WindowBackground::Opaque,
        )?;
        let f = win.frame(size, RasterScale::ONE)?;
        Ok(f.rgba.as_chunks::<4>().0.to_vec())
    };

    let unstretched = render_with(base_lens.params(GlassLight::studio()))?;
    let stretched = render_with(stretched_params)?;

    // Pixel (22, 22) is (dx=12, dy=4) inside the 140x44 box at (10, 18):
    // - Inside a circular 22px end-cap (circle chord reaches x = 10 + 22 - sqrt(22^2 - 18^2) = 19.4 < 22).
    // - Outside a 1.8x elliptical water-drop nose (ellipse chord starts at x = 10 + 39.6*(1 - 12.64/22) = 26.8 > 22).
    let bar_bg = [0xd8, 0xe0, 0xf0, 0xff];
    assert_ne!(
        unstretched[22 * 160 + 22],
        bar_bg,
        "unstretched capsule corner should cover (22, 22)"
    );
    assert_eq!(
        stretched[22 * 160 + 22],
        bar_bg,
        "1.8x elliptical droplet nose should taper cleanly past (22, 22)"
    );
    // Meanwhile the midline nose tip at (13, 40) (3px inside left tip at y = center) stays inside the droplet!
    assert_ne!(
        stretched[40 * 160 + 13],
        bar_bg,
        "midline tip of elliptical droplet nose must reach full horizontal width"
    );
    Ok(())
}

#[test]
fn medium_frost_bar_preserves_chromatic_rose_rim_and_two_component_s_curve_edge() -> Result<()> {
    let track_glass = LiquidGlass::regular()
        .pill()
        .frost(0.32)
        .bevel(px(19.0))
        .refraction(px(22.5))
        .dispersion(0.0)
        .rim_light(0.62)
        .saturation(1.10)
        .dark(true)
        .tint(Rgba::new(196, 202, 214, 28));

    let mut window = CpuWindow::mount_with_background(
        Ui::new(),
        component(move |_| {
            div()
                .w_full()
                .h_full()
                .relative()
                .bg(rgb(0x0d1b2a))
                // Crimson circle orb crossing diagonally behind the navigation bar track.
                .child(
                    div()
                        .absolute()
                        .left(px(90.0))
                        .top(px(-20.0))
                        .w(px(200.0))
                        .h(px(200.0))
                        .rounded(px(999.0))
                        .bg(rgb(0x99445c)),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(16.0))
                        .top(px(20.0))
                        .w(px(208.0))
                        .h(px(60.0))
                        .paint(move |cx| {
                            track_glass.paint(cx, GlassLight::studio());
                            Ok(())
                        }),
                )
        }),
        WindowBackground::Opaque,
    )?;

    let size = solor::layout::Size {
        width: px(240.0),
        height: px(100.0),
    };
    let frame = window.frame(size, RasterScale(3.0))?;
    assert_eq!(
        frame.size,
        DeviceSize {
            width: 720,
            height: 300
        }
    );
    let px_buf = frame.rgba.as_chunks::<4>().0;

    // 1. Top & bottom outer rims over the crimson orb (x = 540 = 180pt) must stay flush,
    //    luminous, symmetrical, and saturated rose-pink (no chalky gray wash or dark outer dip).
    let top_rim = px_buf[60 * 720 + 540];
    let top_in1 = px_buf[61 * 720 + 540];
    let interior = px_buf[150 * 720 + 540];
    let bot_in1 = px_buf[238 * 720 + 540];
    let bot_rim = px_buf[239 * 720 + 540];

    assert!(
        top_rim[0] >= 225 && i32::from(top_rim[0]) - i32::from(top_rim[1]) >= 95,
        "top rim over crimson ({top_rim:?}) should glow saturated rose-pink without white wash"
    );
    assert!(
        bot_rim[0] >= 220 && i32::from(bot_rim[0]) - i32::from(bot_rim[1]) >= 95,
        "bottom rim over crimson ({bot_rim:?}) should glow saturated rose-pink symmetrically"
    );
    assert!(
        top_rim[0] >= top_in1[0] && bot_rim[0] >= bot_in1[0],
        "frosted outer rim must peak flush at outer row (top={top_rim:?} vs {top_in1:?}, bot={bot_rim:?} vs {bot_in1:?})"
    );
    assert!(
        (i32::from(top_rim[0]) - i32::from(bot_rim[0])).abs() <= 12,
        "top ({top_rim:?}) and bottom ({bot_rim:?}) horizontal rims must stay symmetrical"
    );
    // Smooth ~4pt (12px at 3x) inner Fresnel glow tapers gently above the interior value.
    let inner_fresnel = px_buf[66 * 720 + 540];
    assert!(
        inner_fresnel[0] > interior[0] + 3 && inner_fresnel[0] < top_rim[0] - 20,
        "inner Fresnel at 2pt depth ({inner_fresnel:?}) should taper smoothly between rim ({top_rim:?}) and interior ({interior:?})"
    );

    // 2. Across the diagonal navy-to-crimson orb edge inside the bar, both the wide frosted halo
    //    AND the crisp refracted step (~24% sharp component) remain visible and bend inward at top.
    let find_steepest_x = |y: usize| -> (usize, i32) {
        let mut best_x = 240;
        let mut best_jump = 0_i32;
        for x in 220..360 {
            let jump = i32::from(px_buf[y * 720 + x + 3][0]) - i32::from(px_buf[y * 720 + x][0]);
            if jump > best_jump {
                best_jump = jump;
                best_x = x;
            }
        }
        (best_x, best_jump)
    };
    let (mid_step_x, mid_jump) = find_steepest_x(150);
    let (top_step_x, top_jump) = find_steepest_x(64);
    assert!(
        mid_jump >= 24 && top_jump >= 28,
        "two-component medium frost should retain crisp refracted orb step inside bar (mid_jump={mid_jump}, top_jump={top_jump})"
    );
    // Wide frosted halo spreads crimson glow > 20px left of the crisp midline step.
    let halo_left = px_buf[150 * 720 + mid_step_x - 24][0];
    let far_navy = px_buf[150 * 720 + 150][0];
    assert!(
        halo_left > far_navy + 15,
        "wide frosted halo 24px left of sharp step (R={halo_left}) should glow above far navy (R={far_navy})"
    );
    // At y=64 (near top rim), the unbent circle chord is further right than y=150? Wait: circle center is
    // at (190pt, 80pt) = (570px, 240px), radius = 300px, so x_edge(y) = 570 - sqrt(300^2 - (240 - y)^2)
    // DECREASES as y increases from 60 to 240! Inward (+y) top refraction therefore pulls the step LEFT (< unbent x_edge(64)).
    let unbent_top_x =
        (570.0 - (300.0_f32 * 300.0 - (240.0 - 64.0) * (240.0 - 64.0)).sqrt()) as isize;
    assert!(
        (top_step_x as isize) < unbent_top_x - 18,
        "top bevel meniscus should bend orb contour inward by >6pt (top_step_x={top_step_x}, unbent_top_x={unbent_top_x})"
    );
    Ok(())
}

#[test]
fn droplet_cutout_and_content_prism_stretch_text_to_rim_without_exterior_guillotine() -> Result<()>
{
    let cutout_shader = LiquidGlass::droplet_cutout_shader();
    let content_shader = LiquidGlass::droplet_content_shader();
    // Droplet occupies (40..140, 10..70) -> center (90, 40), half (50, 30), radius = 30.
    let cutout_params = [90.0_f32, 40.0, 50.0, 30.0];
    let content_params = [1.0_f32, 15.5, 10.2, 2.3];

    let mut window = CpuWindow::mount_with_background(
        Ui::new(),
        component(move |_| {
            let cutout_shader = cutout_shader.clone();
            let content_shader = content_shader.clone();
            div()
                .w_full()
                .h_full()
                .relative()
                .bg(rgb(0xf4f4fb))
                // 1. Exterior unselected black bar spanning x=20..80 at y=66 (near bottom, where the
                //    circular capsule chord at dy=26 only starts at x = 90 - 20 - sqrt(30^2 - 26^2) = 55!).
                //    A vertical rectangle guillotine at x=40 would chop x=44..52, whereas curved cutout keeps it!
                .child(
                    div()
                        .absolute()
                        .left(px(0.0))
                        .top(px(0.0))
                        .w(px(180.0))
                        .h(px(80.0))
                        .child(solor::subtree_filter_with_params(
                            div()
                                .absolute()
                                .left(px(20.0))
                                .top(px(65.0))
                                .w(px(60.0))
                                .h(px(3.0))
                                .bg(rgb(0x111118)),
                            cutout_shader,
                            cutout_params,
                            LiquidGlass::apply_droplet_cutout_cpu,
                        )),
                )
                // 2. Interior selected blue glyph stroke at x=50..53 (10..13pt inside left rim x=40, midline y=38..42)
                //    plus a centered glyph stroke at x=88..92 (deep interior).
                .child(
                    div()
                        .absolute()
                        .left(px(40.0))
                        .top(px(10.0))
                        .w(px(100.0))
                        .h(px(60.0))
                        .child(solor::subtree_filter_with_params(
                            div()
                                .w_full()
                                .h_full()
                                .relative()
                                .child(
                                    div()
                                        .absolute()
                                        .left(px(10.0))
                                        .top(px(28.0))
                                        .w(px(3.0))
                                        .h(px(4.0))
                                        .bg(rgb(0x007aff)),
                                )
                                .child(
                                    div()
                                        .absolute()
                                        .left(px(48.0))
                                        .top(px(28.0))
                                        .w(px(4.0))
                                        .h(px(4.0))
                                        .bg(rgb(0x007aff)),
                                ),
                            content_shader,
                            content_params,
                            LiquidGlass::apply_droplet_content_cpu,
                        )),
                )
        }),
        WindowBackground::Opaque,
    )?;

    let size = solor::layout::Size {
        width: px(180.0),
        height: px(80.0),
    };
    let frame = window.frame(size, RasterScale::ONE)?;
    let px_buf = frame.rgba.as_chunks::<4>().0;

    // 1. Pixel (48, 66) sits right under the curved lower-left belly of the droplet (outside the
    //    capsule arc, even though 48 > droplet left tip 40!) and must remain crisp black!
    let tucked_under_belly = px_buf[66 * 180 + 48];
    assert_eq!(
        tucked_under_belly,
        [0x11, 0x11, 0x18, 0xff],
        "curved exterior cutout must preserve unselected glyphs tucked under droplet shoulder"
    );
    // Pixel (70, 66) sits inside the droplet bottom and must be cleanly cut out to background.
    assert_eq!(
        px_buf[66 * 180 + 70],
        [0xf4, 0xf4, 0xfb, 0xff],
        "curved exterior cutout must erase unselected glyphs inside droplet"
    );

    // 2. The blue stroke originally at local x=10..13 (window x=50..53) must stretch outward
    //    radially toward the left rim (window x=42..49): in Light Mode (`disp > 0`), its outer
    //    rim-facing edge refracts into a warm golden-amber caustic while the stretched inner lobe
    //    ahead of x=50 carries vivid blue/cyan chroma!
    let outer_caustic = (42..=49)
        .map(|x| px_buf[40 * 180 + x])
        .max_by_key(|p| i32::from(p[0]) - i32::from(p[2]))
        .unwrap();
    assert!(
        i32::from(outer_caustic[0]) > i32::from(outer_caustic[2]) + 35
            && i32::from(outer_caustic[1]) > i32::from(outer_caustic[2]) + 30,
        "outer rim-facing edge in Light Mode must refract into warm golden caustic (got {outer_caustic:?})"
    );
    let stretched_blue_core = (42..=49)
        .map(|x| px_buf[40 * 180 + x])
        .max_by_key(|p| i32::from(p[2]) - i32::from(p[0]))
        .unwrap();
    assert!(
        i32::from(stretched_blue_core[2]) > i32::from(stretched_blue_core[0]) + 45,
        "droplet content lens must stretch interior blue/cyan core outward ahead of x=50 (got {stretched_blue_core:?})"
    );
    // Meanwhile the centered glyph at window x=90 stays razor-sharp pure #007aff!
    assert_eq!(
        px_buf[40 * 180 + 90],
        [0x00, 0x7a, 0xff, 0xff],
        "centered droplet glyph must remain razor-sharp and undistorted"
    );
    Ok(())
}

#[test]
fn capsule_buttons_preserve_saturated_rim_contact_hairline_and_hue_aware_press_shimmer()
-> Result<()> {
    let render_pill = |glass: LiquidGlass, light: GlassLight| -> Result<Vec<[u8; 4]>> {
        let mut window = CpuWindow::mount_with_background(
            Ui::new(),
            component(move |_| {
                div().w_full().h_full().relative().bg(rgb(0xc4dcf8)).child(
                    div()
                        .absolute()
                        .left(px(16.0))
                        .top(px(16.0))
                        .w(px(108.0))
                        .h(px(40.0))
                        .paint(move |cx| {
                            glass.paint(cx, light);
                            Ok(())
                        }),
                )
            }),
            WindowBackground::Opaque,
        )?;
        let frame = window.frame(
            solor::layout::Size {
                width: px(140.0),
                height: px(72.0),
            },
            RasterScale(3.0),
        )?;
        Ok(frame.rgba.as_chunks::<4>().0.to_vec())
    };

    let blue_pill = LiquidGlass::tinted(rgb(0x008dff))
        .pill()
        .frost(0.48)
        .bevel(px(15.0))
        .refraction(px(9.0))
        .dispersion(0.18)
        .tint(Rgba::new(0, 141, 255, 216))
        .rim_light(0.86);
    let rest_blue = render_pill(blue_pill, GlassLight::studio())?;
    let w = 140 * 3;
    // Pill spans x = 48..372, y = 48..168 (center x = 210, center y = 108).
    let interior = rest_blue[108 * w + 210];
    let top_hair = rest_blue[48 * w + 210];
    let top_lip = (49..=52)
        .map(|y| rest_blue[y * w + 210])
        .max_by_key(|p| p[1])
        .unwrap();
    let left_hair = rest_blue[108 * w + 48];
    let left_equator_in = rest_blue[108 * w + 53];

    assert!(
        top_lip[0] <= 8 && top_lip[1] >= 182 && top_lip[2] >= 248,
        "blue capsule top specular lip ({top_lip:?}) must glow saturated electric cyan-blue without chalky white wash"
    );
    assert!(
        top_hair[1] < interior[1] && left_hair[1] < interior[1] - 8,
        "blue capsule perimeter must have a crisp dark grazing contact hairline (top_hair={top_hair:?}, left_hair={left_hair:?}, interior={interior:?})"
    );
    assert!(
        (i32::from(left_equator_in[1]) - i32::from(interior[1])).abs() <= 6,
        "capsule horizontal equator ({left_equator_in:?}) must stay free of artificial vertical-wall specular stripes vs interior ({interior:?})"
    );

    // Under active press, blue capsule blooms into a bright sky-cyan inner pool while red
    // destructive capsule blooms warm coral-red without turning bubblegum pink.
    let pressed_blue = render_pill(blue_pill, GlassLight::at(0.5, 0.5).press_glow(0.85))?;
    let blue_center = pressed_blue[108 * w + 210];
    assert!(
        blue_center[0] >= 80 && blue_center[1] >= 190 && blue_center[2] == 255,
        "pressed blue capsule center ({blue_center:?}) should bloom luminous sky-cyan"
    );

    let red_pill = LiquidGlass::tinted(rgb(0xff3b30))
        .pill()
        .frost(0.48)
        .bevel(px(15.0))
        .refraction(px(9.0))
        .dispersion(0.18)
        .tint(Rgba::new(255, 59, 48, 216))
        .rim_light(0.86);
    let pressed_red = render_pill(red_pill, GlassLight::at(0.5, 0.5).press_glow(0.85))?;
    let red_center = pressed_red[108 * w + 210];
    assert!(
        red_center[0] >= 250
            && (80..=125).contains(&red_center[1])
            && i32::from(red_center[0]) - i32::from(red_center[2]) >= 145,
        "pressed red capsule center ({red_center:?}) should glow warm fiery coral without pink desaturation"
    );
    Ok(())
}
