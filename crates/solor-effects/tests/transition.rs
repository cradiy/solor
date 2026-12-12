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
