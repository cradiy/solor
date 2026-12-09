//! Integration tests for Material 3 dynamic color and the Material 3 design pack.
use anyhow::Result;
use material_colors::{
    color::Rgb,
    dynamic_color::{DynamicScheme, Platform, SpecVersion, Variant},
    hct::Hct,
};
use solor::{Rgba, Ui, rgb};
use solor_widgets::{
    DesignPack, ResolveContext, StyleValue, ThemeRuntime, Token,
    design::material3::{self, ColorSpec, SchemeOptions, SchemeVariant},
};

fn resolve(pack: &DesignPack, mode: &str, token: &str) -> Rgba {
    let context = ResolveContext::new(&pack.theme, mode, &pack.style_set).expect("context");
    context
        .resolve(&StyleValue::from(Token::<Rgba>::new(token)))
        .unwrap_or_else(|error| panic!("{token}: {error}"))
}

fn vibrant_blue(contrast: f32) -> DesignPack {
    DesignPack::material3(SchemeOptions {
        seed: rgb(0x0000ff),
        variant: SchemeVariant::Vibrant,
        contrast,
        spec: ColorSpec::Spec2021,
    })
}

/// Reference values from material-color-utilities (Vibrant, seed #0000FF, light).
#[test]
fn roles_match_the_reference_scheme() {
    assert_eq!(
        resolve(&vibrant_blue(0.0), "light", "m3_primary"),
        rgb(0x343dff)
    );
    assert_eq!(
        resolve(&vibrant_blue(0.0), "light", "m3_primary_container"),
        rgb(0xe0e0ff)
    );
    assert_eq!(
        resolve(&vibrant_blue(-1.0), "light", "m3_primary"),
        rgb(0x5660ff)
    );
    assert_eq!(
        resolve(&vibrant_blue(1.0), "light", "m3_primary"),
        rgb(0x00019f)
    );
}

#[test]
fn expressive_spec_and_dark_mode_follow_the_scheme() {
    let options = SchemeOptions {
        seed: rgb(0x6750a4),
        variant: SchemeVariant::Expressive,
        contrast: 0.5,
        spec: ColorSpec::Spec2025,
    };
    let pack = DesignPack::material3(options);
    for (dark, mode) in [(false, "light"), (true, "dark")] {
        let scheme = DynamicScheme::from_spec(
            <Hct as From<Rgb>>::from(Rgb::from_u32(0x6750a4)),
            Variant::Expressive,
            dark,
            Some(0.5),
            Platform::Phone,
            SpecVersion::Spec2025,
        );
        for (name, expected) in [
            ("m3_surface_container_high", scheme.surface_container_high()),
            ("m3_on_tertiary_container", scheme.on_tertiary_container()),
            ("m3_outline_variant", scheme.outline_variant()),
        ] {
            let expected = Rgba::new(expected.red, expected.green, expected.blue, 0xff);
            assert_eq!(resolve(&pack, mode, name), expected, "{mode} {name}");
        }
    }
}

#[test]
fn neutral_widget_tokens_resolve_through_material_roles() {
    let pack = DesignPack::material3(SchemeOptions::default());
    pack.validate()
        .expect("every recipe resolves against the material theme");
    for mode in ["light", "dark"] {
        assert_eq!(
            resolve(&pack, mode, "foreground"),
            resolve(&pack, mode, "m3_on_surface")
        );
        assert_eq!(
            resolve(&pack, mode, "primary_subtle"),
            resolve(&pack, mode, "m3_secondary_container")
        );
        // Hover is the container with an 8% on-surface state layer.
        let hover = resolve(&pack, mode, "fill_hover");
        assert_ne!(hover, resolve(&pack, mode, "surface"));
    }
    // Status groups are harmonized and switch tones between modes.
    assert_ne!(
        resolve(&pack, "light", "m3_success"),
        resolve(&pack, "dark", "m3_success")
    );
}

#[test]
fn runtime_switches_between_neutral_and_material_packs() -> Result<()> {
    let mut ui = Ui::new();
    let runtime = ThemeRuntime::default_in(&mut ui.context());
    let neutral = runtime.resolve_color(&ui.context(), "primary")?;

    let options = SchemeOptions {
        seed: rgb(0xb3261e),
        ..SchemeOptions::default()
    };
    runtime.apply_design(&mut ui.context(), DesignPack::material3(options))?;
    let material = runtime.resolve_color(&ui.context(), "primary")?;
    assert_ne!(neutral, material);
    assert_eq!(
        material,
        runtime.resolve_color(&ui.context(), "m3_primary")?
    );
    assert_eq!(runtime.style_set(&ui.context())?, material3::STYLE_SET);

    runtime.apply_design(&mut ui.context(), DesignPack::neutral())?;
    assert_eq!(runtime.resolve_color(&ui.context(), "primary")?, neutral);
    Ok(())
}

#[test]
fn foundation_tokens_expose_type_shape_elevation_and_motion() {
    use material3::{
        DurationToken, EasingToken, Elevation, MotionScheme, ShapeScale, SpringToken, TypeRole,
    };
    use solor::{Pixels, px};

    let pack = DesignPack::material3(SchemeOptions::default());
    let context = ResolveContext::new(&pack.theme, "light", &pack.style_set).expect("context");

    // All 10 shape steps resolve from the theme and ascend monotonically.
    let mut prev = -1.0_f32;
    for shape in ShapeScale::ALL {
        let radius = context
            .resolve(&StyleValue::from(Token::<Pixels>::new(shape.token_name())))
            .expect("shape token");
        assert_eq!(radius, shape.radius());
        assert!(radius.get() > prev);
        prev = radius.get();
    }

    // Typography scale covers all 15 roles and emphasized weights step upward.
    assert_eq!(TypeRole::ALL.len(), 15);
    let label_large = TypeRole::LabelLarge.style();
    assert_eq!(label_large.size, px(14.0));
    assert_eq!(label_large.line_height, px(20.0));
    assert_eq!(label_large.weight, 500);
    assert_eq!(label_large.emphasized().weight, 600);

    // Elevation pairs shadows with valid m3_shadow token and surface container roles.
    assert!(Elevation::Level0.shadows().is_empty());
    for level in &Elevation::ALL[1..] {
        let shadows = level.shadows();
        assert_eq!(shadows.len(), 2);
        for shadow in shadows {
            shadow.resolve(&context).expect("elevation shadow resolves");
        }
        resolve(&pack, "light", level.surface_token());
    }

    // Motion tokens produce active non-immediate transitions.
    let spatial = SpringToken::DefaultSpatial.transition(MotionScheme::Expressive);
    assert!(!spatial.is_immediate());
    let (p_mid, _) = spatial.sample(DurationToken::Short4.duration());
    assert!(
        p_mid > 0.5,
        "spatial spring should advance substantially in 200ms: {p_mid}"
    );

    let emphasized =
        EasingToken::EmphasizedDecelerate.transition(DurationToken::Medium4.duration());
    let (p_early, _) = emphasized.sample(DurationToken::Short2.duration());
    assert!(
        p_early > 0.7,
        "emphasized decelerate rises quickly: {p_early}"
    );
}
