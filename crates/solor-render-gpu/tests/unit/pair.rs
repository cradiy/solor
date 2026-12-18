//! WGSL validation tests for built-in snapshot transition shaders.
use super::validate_composition_source;
use solor_effects::{
    BlindsWipe, CircularReveal, CrossFade, DirectionalWipe, LiquidGlass, PortalZoom, WaveReveal,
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
