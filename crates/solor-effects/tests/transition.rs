//! Unit tests verifying CPU-side pixel behavior of built-in snapshot transition effects.
use solor::{
    FilterRegion,
    layout::Size,
    px,
    raster::{DeviceSize, RasterScale},
};
use solor_effects::{
    BlindsWipe, CircularReveal, CrossFade, DirectionalWipe, PortalZoom, TransitionPreset,
    WaveReveal,
};

fn test_region(w: u32, h: u32) -> FilterRegion {
    FilterRegion {
        extent: DeviceSize {
            width: w,
            height: h,
        },
        scale: RasterScale::ONE,
        size: Size {
            width: px(w as f32),
            height: px(h as f32),
        },
        offset: [0.0, 0.0],
    }
}

fn run_cpu(
    spec: &solor::SnapshotTransitionSpec,
    first: &[[u8; 4]],
    second: &[[u8; 4]],
    w: u32,
    h: u32,
    progress: f32,
) -> Vec<[u8; 4]> {
    let cpu = spec
        .cpu
        .as_ref()
        .expect("built-in effect provides CPU pair");
    let mut out = vec![[0u8; 4]; (w * h) as usize];
    let p = spec.params;
    cpu.composite(
        first,
        second,
        &mut out,
        test_region(w, h),
        [progress, p[0], p[1], p[2]],
    );
    out
}

#[test]
fn circular_reveal_expands_from_origin_and_reaches_both_endpoints() {
    let (w, h) = (64, 48);
    let red = vec![[255, 0, 0, 255]; (w * h) as usize];
    let blue = vec![[0, 0, 255, 255]; (w * h) as usize];
    let spec = CircularReveal::new()
        .origin(0.0, 0.0)
        .feather(4.0)
        .into_spec();

    // t = 0.0 -> pure old (red); t = 1.0 -> pure new (blue).
    assert_eq!(run_cpu(&spec, &red, &blue, w, h, 0.0), red);
    assert_eq!(run_cpu(&spec, &red, &blue, w, h, 1.0), blue);

    // At t = 0.45 from top-left origin: top-left pixel is already new (blue), bottom-right is still old (red).
    let mid = run_cpu(&spec, &red, &blue, w, h, 0.45);
    assert_eq!(mid[0], [0, 0, 255, 255]);
    assert_eq!(mid[(w * h - 1) as usize], [255, 0, 0, 255]);
}

#[test]
fn wave_reveal_directional_wipe_and_crossfade_match_expected_spatial_masks() {
    let (w, h) = (64, 48);
    let red = vec![[255, 0, 0, 255]; (w * h) as usize];
    let blue = vec![[0, 0, 255, 255]; (w * h) as usize];

    // WaveReveal from center: center pixel reveals before corners.
    let (ww, wh) = (128, 96);
    let wave_red = vec![[255, 0, 0, 255]; (ww * wh) as usize];
    let wave_blue = vec![[0, 0, 255, 255]; (ww * wh) as usize];
    let wave = WaveReveal::new()
        .origin(0.5, 0.5)
        .amplitude(8.0)
        .into_spec();
    assert_eq!(run_cpu(&wave, &wave_red, &wave_blue, ww, wh, 0.0), wave_red);
    assert_eq!(
        run_cpu(&wave, &wave_red, &wave_blue, ww, wh, 1.0),
        wave_blue
    );
    let wave_mid = run_cpu(&wave, &wave_red, &wave_blue, ww, wh, 0.45);
    assert_eq!(
        wave_mid[((wh / 2) * ww + (ww / 2)) as usize],
        [0, 0, 255, 255]
    );
    assert_eq!(wave_mid[0], [255, 0, 0, 255]);

    // DirectionalWipe left-to-right (angle = 0): left edge reveals before right edge.
    let wipe = DirectionalWipe::new().angle(0.0).feather(0.05).into_spec();
    assert_eq!(run_cpu(&wipe, &red, &blue, w, h, 0.0), red);
    assert_eq!(run_cpu(&wipe, &red, &blue, w, h, 1.0), blue);
    let wipe_mid = run_cpu(&wipe, &red, &blue, w, h, 0.5);
    assert_eq!(wipe_mid[(h / 2 * w + 2) as usize], [0, 0, 255, 255]);
    assert_eq!(wipe_mid[(h / 2 * w + w - 2) as usize], [255, 0, 0, 255]);

    // CrossFade: uniform 50/50 mix.
    let fade = CrossFade::new().into_spec();
    let fade_mid = run_cpu(&fade, &red, &blue, w, h, 0.5);
    assert!(fade_mid[0][0].abs_diff(128) <= 1 && fade_mid[0][2].abs_diff(128) <= 1);
    assert_eq!(fade_mid[0], fade_mid[(w * h - 1) as usize]);

    // TransitionPreset::Instant has zero duration.
    assert!(
        TransitionPreset::Instant
            .into_spec([0.5, 0.5])
            .duration
            .is_zero()
    );
}

#[test]
fn portal_zoom_and_blinds_wipe_preserve_endpoints_and_spatial_structure() {
    let (w, h) = (128, 96);
    let red = vec![[255, 0, 0, 255]; (w * h) as usize];
    let blue = vec![[0, 0, 255, 255]; (w * h) as usize];

    // PortalZoom: endpoints exact, center reveals before corner.
    let portal = PortalZoom::new()
        .origin(0.5, 0.5)
        .strength(16.0)
        .into_spec();
    assert_eq!(run_cpu(&portal, &red, &blue, w, h, 0.0), red);
    assert_eq!(run_cpu(&portal, &red, &blue, w, h, 1.0), blue);
    let portal_mid = run_cpu(&portal, &red, &blue, w, h, 0.45);
    assert_eq!(
        portal_mid[((h / 2) * w + (w / 2)) as usize],
        [0, 0, 255, 255]
    );
    assert_eq!(portal_mid[0], [255, 0, 0, 255]);

    // PortalZoom chromatic dispersion produces separated RGB channels across a sharp contrast edge.
    let mut striped = vec![[0, 0, 0, 255]; (w * h) as usize];
    for y in 0..h {
        for x in 0..w {
            if (x / 8) % 2 == 0 {
                striped[(y * w + x) as usize] = [255, 255, 255, 255];
            }
        }
    }
    let chroma = run_cpu(&portal, &red, &striped, w, h, 0.45);
    assert!(
        chroma.iter().any(|p| p[0] != p[2]),
        "portal frontier should exhibit RGB chromatic dispersion across high-contrast edges"
    );

    // BlindsWipe: endpoints exact, early slat reveals ahead of late slat.
    let blinds = BlindsWipe::new()
        .slats(8)
        .angle(0.0)
        .feather(0.02)
        .into_spec();
    assert_eq!(run_cpu(&blinds, &red, &blue, w, h, 0.0), red);
    assert_eq!(run_cpu(&blinds, &red, &blue, w, h, 1.0), blue);
    let blinds_mid = run_cpu(&blinds, &red, &blue, w, h, 0.35);
    // First slat starts at x=0 (delay=0 -> slat_t=0.636), so x=2 is already new (blue).
    assert_eq!(blinds_mid[(h / 2 * w + 2) as usize], [0, 0, 255, 255]);
    // Last slat has delay=0.45 > 0.35 -> slat_t=0, so x=w-2 is still old (red).
    assert_eq!(blinds_mid[(h / 2 * w + w - 2) as usize], [255, 0, 0, 255]);
}

#[test]
fn page_slide_reverses_the_same_layers_and_tracks_both_edges() {
    use solor::{BackEdge, NavigationAction};
    use solor_effects::page_slide;
    let front: Vec<_> = (0..8).map(|x| [0, x, 0, 255]).collect();
    let base: Vec<_> = (0..8).map(|x| [x, 0, 0, 255]).collect();
    let push = page_slide(NavigationAction::Push);
    let left = page_slide(NavigationAction::Pop {
        edge: Some(BackEdge::Left),
        interactive: true,
    });
    let mid = run_cpu(&push, &base, &front, 8, 1, 0.5);
    assert_eq!(mid, run_cpu(&left, &front, &base, 8, 1, 0.5));
    assert_eq!(&mid[4..], &front[..4]);
    assert_eq!(&mid[..4], &base[1..5]);
    let released = page_slide(NavigationAction::Pop {
        edge: Some(BackEdge::Right),
        interactive: false,
    });
    assert!(released.duration < left.duration);
    assert_eq!(mid, run_cpu(&released, &front, &base, 8, 1, 0.5));

    let mut cropped = test_region(6, 1);
    cropped.offset[0] = 2.;
    cropped.size.width = px(8.);
    let mut out = [[0; 4]; 6];
    left.cpu.unwrap().composite(
        &front[2..],
        &base[2..],
        &mut out,
        cropped,
        [0.5, 0., 0., 0.],
    );
    assert_eq!(&out[..2], &base[3..5]);
    assert_eq!(&out[2..4], &[[0; 4]; 2]);
    assert_eq!(&out[4..], &front[2..4]);
}

#[test]
fn right_edge_scales_around_the_center_then_fades_on_commit() {
    use solor::{BackEdge, NavigationAction};
    let spec = solor_effects::page_slide(NavigationAction::Pop {
        edge: Some(BackEdge::Right),
        interactive: true,
    });
    let front = vec![[240, 0, 0, 255]; 100 * 100];
    let base = vec![[0, 0, 200, 255]; 100 * 100];
    let render = |p| run_cpu(&spec, &front, &base, 100, 100, p);
    assert_eq!(render(0.), front);
    let preview = render(0.5);
    assert_eq!(preview[606], [0, 0, 150, 255]);
    assert_eq!(preview[1212], front[1212]);
    for (x, y) in [(4, 50), (95, 50), (50, 4), (50, 95)] {
        assert_eq!(preview[y * 100 + x], [0, 0, 150, 255]);
    }
    assert_eq!(preview[5050], front[5050]);
    assert_eq!(render(0.75)[5050], [120, 0, 88, 255]);
    assert_eq!(render(1.), base);
}

#[test]
fn drag_radius_reveals_the_underlying_page_at_the_moving_corner() {
    let action = solor::NavigationAction::Pop {
        edge: None,
        interactive: true,
    };
    let front = vec![[240, 0, 0, 255]; 100 * 100];
    let base = vec![[0, 0, 200, 255]; 100 * 100];
    for radius in [0., 24.] {
        let spec = solor_effects::page_slide_with_radius(action, px(radius));
        let out = run_cpu(&spec, &front, &base, 100, 100, 0.25);
        assert_eq!(out[25], if radius == 0. { front[0] } else { out[24] });
        assert_eq!(out[530], front[0]);
    }
}

#[test]
fn free_page_drag_exposes_two_sides_and_preserves_source_rows() {
    let spec = solor_effects::page_slide(solor::NavigationAction::Pop {
        edge: None,
        interactive: true,
    });
    let front: Vec<_> = (0..16).map(|i| [i, 0, 0, 255]).collect();
    let base = [[0, 0, 0, 255]; 16];
    let mut out = base;
    spec.cpu.unwrap().composite(
        &front,
        &base,
        &mut out,
        test_region(4, 4),
        [0.5, -1., 0., 0.5],
    );
    assert_eq!(&out[..4], &base[..4]);
    for row in 1..4 {
        let start = row * 4;
        assert_eq!(&out[start..start + 2], &front[start - 2..start]);
        assert_eq!(&out[start + 2..start + 4], &base[..2]);
    }
}

#[test]
fn interrupted_navigation_resumes_from_the_composed_frame() -> anyhow::Result<()> {
    use solor::{BackEdge, BackEvent, Styled, Ui, component, div, rgb};
    use solor_render_cpu::pixels::Surface;
    use std::time::Duration;

    let mut ui = Ui::new();
    let stack = ui
        .context()
        .navigation_stack_with_transition(0x0000c8, solor_effects::page_slide);
    let view = ui.mount(component(move |_| {
        stack.host(|color| div().flex_1().bg(rgb(*color)))
    }))?;
    let draw = |ui: &mut Ui| -> anyhow::Result<Vec<u8>> {
        let size = DeviceSize {
            width: 100,
            height: 100,
        };
        ui.flush()?;
        ui.layout(view, size.at_unit_scale())?;
        let frame = ui.record_frame(view)?;
        let pixels = Surface::draw_view(&frame, size, RasterScale::ONE)?.rgba;
        ui.accept_pointer_frame(frame.into_pointer_frame())?;
        Ok(pixels)
    };
    let start = BackEvent::Started {
        edge: Some(BackEdge::Left),
    };
    draw(&mut ui)?;
    stack.push(0xf00000, &mut ui.context())?;
    draw(&mut ui)?;
    for ms in [0, 50] {
        ui.dispatch_frame(view, Duration::from_millis(ms))?;
    }
    let push = draw(&mut ui)?;
    ui.dispatch_back(view, start)?;
    assert!(draw(&mut ui)? == push);
    ui.dispatch_back(view, BackEvent::Progress { progress: 0.5 })?;
    draw(&mut ui)?;
    ui.dispatch_back(view, BackEvent::Cancelled)?;
    for ms in [100, 300] {
        ui.dispatch_frame(view, Duration::from_millis(ms))?;
        draw(&mut ui)?;
    }
    assert!(draw(&mut ui)? == push);
    assert!(ui.record_frame(view)?.requests_animation_frame());
    for ms in [600, 1000] {
        ui.dispatch_frame(view, Duration::from_millis(ms))?;
        draw(&mut ui)?;
    }
    assert!(
        draw(&mut ui)?
            .as_chunks::<4>()
            .0
            .iter()
            .all(|p| *p == [240, 0, 0, 255])
    );
    assert!(!ui.record_frame(view)?.requests_animation_frame());

    ui.dispatch_back(view, start)?;
    ui.dispatch_back(view, BackEvent::Progress { progress: 0.25 })?;
    let preview = draw(&mut ui)?;
    stack.replace(0x00e000, &mut ui.context())?;
    assert!(draw(&mut ui)? == preview);
    ui.dispatch_back(view, BackEvent::Committed)?;
    assert_eq!(*stack.current(&ui.context())?, 0x00e000);
    Ok(())
}
