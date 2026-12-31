//! WGSL validation tests for built-in snapshot transition shaders.
use super::validate_composition_source;
use solor_effects::{
    BlindsWipe, CircularReveal, CrossFade, DirectionalWipe, LiquidGlass, PageCurl, PageFlip,
    PortalZoom, WaveReveal,
};

#[test]
fn liquid_glass_shaders_validate_against_backdrop_wgsl() {
    let presets = [
        ("regular", LiquidGlass::regular()),
        ("clear", LiquidGlass::clear()),
        (
            "sharp_clear",
            LiquidGlass::clear().frost(0.0).refraction(solor::px(12.0)),
        ),
        (
            "tinted",
            LiquidGlass::tinted(solor::Rgba::new(0, 122, 255, 255)).dark(true),
        ),
    ];
    for (name, glass) in presets {
        let shader = glass.into_shader();
        let mut count = 0usize;
        for (source, _, _) in shader.passes([0.0; 4]) {
            count += 1;
            validate_composition_source(source, true)
                .unwrap_or_else(|err| panic!("{name} WGSL validation failed:\n{err}"));
        }
        assert!(count > 0, "{name} should contain at least one WGSL pass");
    }
}

#[test]
fn builtin_transition_shaders_validate_against_pair_wgsl() {
    let effects = [
        ("circular_reveal", CircularReveal::new().into_spec()),
        ("wave_reveal", WaveReveal::new().into_spec()),
        ("portal_zoom", PortalZoom::new().into_spec()),
        ("blinds_wipe", BlindsWipe::new().into_spec()),
        ("directional_wipe", DirectionalWipe::new().into_spec()),
        ("cross_fade", CrossFade::new().into_spec()),
        ("page_curl", PageCurl::next().into_spec()),
        ("page_flip", PageFlip::next().into_spec()),
    ];
    for (name, spec) in effects {
        let mut count = 0usize;
        let params = [0.5, spec.params[0], spec.params[1], spec.params[2]];
        for (source, _, _) in spec.shader.passes(params) {
            count += 1;
            validate_composition_source(source, false)
                .unwrap_or_else(|err| panic!("{name} WGSL validation failed:\n{err}"));
        }
        assert!(count > 0, "{name} should contain at least one WGSL pass");
    }
}

#[test]
fn image_drift_shaders_validate_against_pair_wgsl() {
    use solor::{ImageAsset, Styled, Ui, component, layout::Size, px};
    use solor_effects::ImageDrift;
    use std::time::Duration;

    let mut ui = Ui::new();
    let image = ui
        .context()
        .signal(ImageAsset::from_rgba8(1, 1, vec![255, 0, 0, 255]).expect("valid 1x1 asset"));
    let clock = ui.context().signal(Duration::ZERO);
    let view = ui
        .mount(component(move |_| {
            ImageDrift::default().element(image, clock).size(px(64.0))
        }))
        .expect("mount ImageDrift");
    ui.layout(
        view,
        Size {
            width: px(64.0),
            height: px(64.0),
        },
    )
    .expect("layout ImageDrift");
    let frame = ui.record_frame(view).expect("record ImageDrift frame");
    let shader = frame
        .draws()
        .iter()
        .find_map(|draw| match draw {
            solor::Draw::LayerPair { shader, .. } => Some(shader),
            _ => None,
        })
        .expect("ImageDrift draws a LayerPair");
    let mut count = 0usize;
    for (source, _, _) in shader.passes([0.0; 4]) {
        count += 1;
        validate_composition_source(source, false)
            .unwrap_or_else(|err| panic!("ImageDrift WGSL pass {count} failed:\n{err}"));
    }
    assert_eq!(count, 10, "expected compose + 8 blur passes + color pass");
}

#[test]
fn retained_extent_hysteresis_bounds_growth_and_reclamation() {
    use crate::layers::{LAYER_RETENTION_FRAMES, retained_extent};
    use solor::raster::DeviceSize;

    let canvas = DeviceSize {
        width: 1100,
        height: 820,
    };
    let card = DeviceSize {
        width: 300,
        height: 160,
    };
    let mut oversized = 0;

    // Retains full-canvas attachment across transient idle frames.
    for _ in 0..LAYER_RETENTION_FRAMES {
        let got = retained_extent(card, canvas, Some(canvas), false, &mut oversized);
        assert_eq!(got, canvas);
    }
    assert_eq!(oversized, LAYER_RETENTION_FRAMES);

    // Reclaims once retention budget is exhausted.
    let reclaimed = retained_extent(card, canvas, Some(canvas), false, &mut oversized);
    assert!(reclaimed.width < canvas.width && reclaimed.height < canvas.height);
    assert_eq!(oversized, 0);

    // Never shrinks while keep_oversized (live cached capture) is true.
    oversized = LAYER_RETENTION_FRAMES;
    let kept = retained_extent(card, canvas, Some(canvas), true, &mut oversized);
    assert_eq!(kept, canvas);
    assert_eq!(oversized, 0);

    // Shrinks immediately if the canvas itself shrinks below the retained texture.
    let smaller_canvas = DeviceSize {
        width: 800,
        height: 600,
    };
    let shrunk = retained_extent(card, smaller_canvas, Some(canvas), true, &mut oversized);
    assert!(shrunk.width <= smaller_canvas.width && shrunk.height <= smaller_canvas.height);
}

#[test]
fn reusable_input_accepts_backdrop_effects_and_rejects_host_primitives() {
    use super::reusable_input;
    use solor::{
        BlendMode, Draw, Fill, LayerShader, Styled, Ui, component, div,
        layout::{Origin, Size},
        px, rgb,
        style::Corners,
    };

    let backdrop = Draw::BackdropEffect {
        clip: None,
        origin: Origin::default(),
        size: Size {
            width: px(100.0),
            height: px(40.0),
        },
        shader: LayerShader::new(
            "fn compose(uv: vec2f, params: vec4f, size: vec2f) -> vec4f { return sample_backdrop(uv); }",
        ),
        params: [0.0; 4],
        cpu: None,
    };
    let fill = Draw::Fill {
        clip: None,
        origin: Origin::default(),
        size: Size {
            width: px(100.0),
            height: px(40.0),
        },
        fill: Fill::Solid(rgb(0x112233)),
        corner_curve: Default::default(),
        corner_radii: Corners::default(),
    };
    let pure_group = Draw::Group {
        clip: None,
        transform: None,
        gradient_map: None,
        blend_mode: BlendMode::Normal,
        alpha: 255,
        draws: vec![fill, backdrop.clone()],
    };
    assert!(reusable_input(&backdrop));
    assert!(reusable_input(&pure_group));

    let mut ui = Ui::new();
    let view = ui
        .mount(component(|_| {
            div().size(px(64.0)).paint(|cx| {
                cx.draw_host(Origin::default(), cx.size, 1_u32)?;
                Ok(())
            })
        }))
        .expect("mount host");
    ui.layout(
        view,
        Size {
            width: px(64.0),
            height: px(64.0),
        },
    )
    .expect("layout host");
    let frame = ui.record_frame(view).expect("record host");
    let host_draw = frame
        .draws()
        .iter()
        .find(|d| matches!(d, Draw::Host { .. }))
        .expect("recorded Draw::Host")
        .clone();
    let impure_group = Draw::Group {
        clip: None,
        transform: None,
        gradient_map: None,
        blend_mode: BlendMode::Normal,
        alpha: 255,
        draws: vec![backdrop, host_draw.clone()],
    };
    assert!(!reusable_input(&host_draw));
    assert!(!reusable_input(&impure_group));

    // A revisioned `cached_gpu_canvas` Draw::Host IS reusable across frames, whereas an uncached
    // `gpu_canvas` Draw::Host is NOT reusable.
    let mut ui_cached = Ui::new();
    let cached_view = ui_cached
        .mount(component(|_| {
            crate::cached_gpu_canvas(1_u64, |_| Ok(())).size(px(64.0))
        }))
        .expect("mount cached canvas");
    ui_cached
        .layout(
            cached_view,
            Size {
                width: px(64.0),
                height: px(64.0),
            },
        )
        .expect("layout cached canvas");
    let cached_frame = ui_cached
        .record_frame(cached_view)
        .expect("record cached canvas");
    let cached_host = cached_frame
        .draws()
        .iter()
        .find(|d| matches!(d, Draw::Host { .. }))
        .expect("recorded cached Draw::Host");
    assert!(reusable_input(cached_host));

    let mut ui_live = Ui::new();
    let live_view = ui_live
        .mount(component(|_| crate::gpu_canvas(|_| Ok(())).size(px(64.0))))
        .expect("mount live canvas");
    ui_live
        .layout(
            live_view,
            Size {
                width: px(64.0),
                height: px(64.0),
            },
        )
        .expect("layout live canvas");
    let live_frame = ui_live.record_frame(live_view).expect("record live canvas");
    let live_host = live_frame
        .draws()
        .iter()
        .find(|d| matches!(d, Draw::Host { .. }))
        .expect("recorded live Draw::Host");
    assert!(!reusable_input(live_host));
}
