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

#[test]
fn material3_button_recipe_metrics_elevation_and_focus_ring() -> Result<()> {
    use solor::px;
    use solor_widgets::{ControlSize, MaterialMode, RippleMode, State, StateSelector};

    let pack = DesignPack::material3(SchemeOptions::default());
    let ctx = ResolveContext::new(&pack.theme, "light", &pack.style_set)?;
    let recipe = pack.styles.recipe("button")?;

    // Base (Filled): 40dp tall, full pill, bounded ripple, on_primary state layer.
    let base = recipe.resolve_layers(
        Some("filled"),
        MaterialMode::Plain,
        &[],
        &ctx,
        &StateSelector::default(),
        None,
    )?;
    assert_eq!(base.height.value().copied(), Some(px(40.0)));
    assert_eq!(base.radius.value().copied(), Some(px(9999.0)));
    assert_eq!(base.ripple, Some(RippleMode::Bounded));

    // Expressive size presets: Sm = 32dp, Lg = 56dp.
    let sm = recipe.resolve_layers(
        Some("filled"),
        MaterialMode::Plain,
        &[recipe.size(Some(ControlSize::Sm)).expect("Sm preset")],
        &ctx,
        &StateSelector::default(),
        None,
    )?;
    let lg = recipe.resolve_layers(
        Some("filled"),
        MaterialMode::Plain,
        &[recipe.size(Some(ControlSize::Lg)).expect("Lg preset")],
        &ctx,
        &StateSelector::default(),
        None,
    )?;
    assert_eq!(sm.height.value().copied(), Some(px(32.0)));
    assert_eq!(lg.height.value().copied(), Some(px(56.0)));

    // Pressed Filled morphs corner radius to Small (8dp) and sets 0.10 state layer.
    let pressed = recipe.resolve_layers(
        Some("filled"),
        MaterialMode::Plain,
        &[],
        &ctx,
        &StateSelector::from(State::Pressed),
        None,
    )?;
    assert_eq!(pressed.radius.value().copied(), Some(px(8.0)));
    assert_eq!(pressed.state_layer_opacity.value().copied(), Some(0.10));

    // Focus-visible uses 3dp width, 2dp offset, m3_secondary color.
    let focused = recipe.resolve_layers(
        Some("filled"),
        MaterialMode::Plain,
        &[],
        &ctx,
        &StateSelector::from(State::FocusVisible),
        None,
    )?;
    assert_eq!(focused.focus_ring_width.value().copied(), Some(px(3.0)));
    assert_eq!(focused.focus_ring_offset.value().copied(), Some(px(2.0)));
    assert_eq!(
        focused.focus_ring_color.value().copied(),
        Some(resolve(&pack, "light", "m3_secondary"))
    );

    // Elevated lifts from Level 1 (y=1, blur=3) to Level 2 (y=2, blur=6) on hover.
    let elev_rest = recipe.resolve_layers(
        Some("elevated"),
        MaterialMode::Plain,
        &[],
        &ctx,
        &StateSelector::default(),
        None,
    )?;
    let elev_hover = recipe.resolve_layers(
        Some("elevated"),
        MaterialMode::Plain,
        &[],
        &ctx,
        &StateSelector::from(State::Hovered),
        None,
    )?;
    let rest_shadows = elev_rest.shadows.value().expect("elevated rest shadow");
    let hover_shadows = elev_hover.shadows.value().expect("elevated hover shadow");
    assert_eq!(rest_shadows.len(), 2);
    assert_eq!(hover_shadows.len(), 2);
    assert_eq!(rest_shadows[1].blur, px(3.0).into());
    assert_eq!(hover_shadows[1].blur, px(6.0).into());
    Ok(())
}

#[test]
fn material3_button_ripple_supports_min_duration_multi_wave_and_reduced_motion() -> Result<()> {
    use std::time::Duration;

    use solor::{
        Draw, Fill, Styled, component, div,
        keyboard::Modifiers,
        layout::{Origin, Size},
        pointer::{PointerButton, PointerId, PointerInput, PointerKind, PointerSample},
        px,
    };
    use solor_widgets::{Button, provide_theme};

    let mut ui = Ui::new();
    let runtime = ThemeRuntime::from_design(
        &mut ui.context(),
        DesignPack::material3(SchemeOptions::default()),
        "light",
    )?;
    let view = ui.mount(component(move |_| {
        provide_theme(
            runtime,
            div()
                .p(px(16.0))
                .child(Button::new("Save").variant("filled")),
        )
    }))?;
    let viewport = Size {
        width: px(240.0),
        height: px(100.0),
    };
    let present = |ui: &mut Ui| -> Result<solor::ViewFrame> {
        ui.flush()?;
        ui.layout(view, viewport)?;
        let pointer = ui.prepare_pointer_frame(view)?;
        ui.accept_pointer_frame(pointer)?;
        ui.record_frame(view)
    };
    let on_primary = runtime.resolve_color(&ui.context(), "m3_on_primary")?;
    let count_ripple_circles = |frame: &solor::ViewFrame| -> usize {
        frame
            .draws()
            .iter()
            .filter(|draw| {
                matches!(
                    draw,
                    Draw::Fill {
                        size,
                        fill: Fill::Solid(c),
                        corner_radii,
                        ..
                    } if c.red == on_primary.red
                        && c.green == on_primary.green
                        && c.blue == on_primary.blue
                        && c.alpha > 0
                        && c.alpha <= 32
                        && corner_radii.top_left.get() > 0.0
                        && (size.width - size.height).get().abs() < 0.5
                )
            })
            .count()
    };

    let frame = present(&mut ui)?;
    assert!(!frame.requests_animation_frame());

    let point = PointerSample {
        id: PointerId(1),
        kind: PointerKind::Mouse,
        position: Origin {
            x: px(40.0),
            y: px(36.0),
        },
        modifiers: Modifiers::default(),
    };
    // Quick 10ms tap: ripple stays visible through min-visible window (120ms) then retires.
    ui.dispatch_pointer(view, PointerInput::Down(point, PointerButton::Primary))?;
    present(&mut ui)?;
    ui.dispatch_frame(view, Duration::ZERO)?;
    present(&mut ui)?;
    ui.dispatch_pointer(view, PointerInput::Up(point, PointerButton::Primary))?;
    present(&mut ui)?;
    ui.dispatch_frame(view, Duration::from_millis(60))?;
    let mid = present(&mut ui)?;
    assert!(mid.requests_animation_frame());
    assert!(
        count_ripple_circles(&mid) >= 1,
        "quick tap ripple must remain visible during min hold window"
    );

    // Second click while first wave is still alive creates overlapping waves.
    ui.dispatch_pointer(view, PointerInput::Down(point, PointerButton::Primary))?;
    present(&mut ui)?;
    ui.dispatch_frame(view, Duration::from_millis(90))?;
    present(&mut ui)?;
    ui.dispatch_frame(view, Duration::from_millis(110))?;
    let overlap = present(&mut ui)?;
    assert!(
        count_ripple_circles(&overlap) >= 2,
        "overlapping taps should render concurrent waves"
    );
    ui.dispatch_pointer(view, PointerInput::Up(point, PointerButton::Primary))?;
    present(&mut ui)?;

    // Advance past expand + fade; ripple must retire completely.
    for ms in [220, 380, 560, 750] {
        ui.dispatch_frame(view, Duration::from_millis(ms))?;
        present(&mut ui)?;
    }
    let settled = present(&mut ui)?;
    assert!(!settled.requests_animation_frame());

    // Under live reduced motion, pointer down must not spawn expanding ripple waves.
    runtime.set_reduced_motion(&mut ui.context(), true)?;
    present(&mut ui)?;
    ui.dispatch_pointer(view, PointerInput::Down(point, PointerButton::Primary))?;
    let reduced = present(&mut ui)?;
    assert_eq!(count_ripple_circles(&reduced), 0);

    // When mounted under reduced motion, pressing requests no animation frames at all.
    let reduced_view = ui.mount(component(move |_| {
        provide_theme(
            runtime,
            div()
                .p(px(16.0))
                .child(Button::new("Save").variant("filled")),
        )
    }))?;
    ui.flush()?;
    ui.layout(reduced_view, viewport)?;
    let pointer = ui.prepare_pointer_frame(reduced_view)?;
    ui.accept_pointer_frame(pointer)?;
    ui.record_frame(reduced_view)?;
    ui.dispatch_pointer(
        reduced_view,
        PointerInput::Down(point, PointerButton::Primary),
    )?;
    ui.flush()?;
    ui.layout(reduced_view, viewport)?;
    assert!(!ui.record_frame(reduced_view)?.requests_animation_frame());
    Ok(())
}

#[test]
fn material3_selection_recipes_match_expressive_metrics() -> Result<()> {
    use solor::px;
    use solor_widgets::{MaterialMode, RippleMode, State, StateSelector};

    let pack = DesignPack::material3(SchemeOptions::default());
    pack.validate()?;
    let ctx = ResolveContext::new(&pack.theme, "light", &pack.style_set)?;

    // Checkbox: 18x18, 2dp corner, 2dp border, unbounded ripple, 3dp focus ring.
    let cb = pack.styles.recipe("checkbox")?;
    let cb_ind = cb.resolve_layers(
        None,
        MaterialMode::Plain,
        &[],
        &ctx,
        &StateSelector::from(State::FocusVisible),
        Some("indicator"),
    )?;
    assert_eq!(cb_ind.width.value().copied(), Some(px(18.0)));
    assert_eq!(cb_ind.radius.value().copied(), Some(px(2.0)));
    assert_eq!(cb_ind.border_width.value().copied(), Some(px(2.0)));
    assert_eq!(cb_ind.ripple, Some(RippleMode::Unbounded));
    assert_eq!(cb_ind.focus_ring_width.value().copied(), Some(px(3.0)));

    // Radio: 20x20 outline ring, transparent selected bg, 10x10 primary inner dot.
    let radio = pack.styles.recipe("radio")?;
    let radio_ind = radio.resolve_layers(
        None,
        MaterialMode::Plain,
        &[],
        &ctx,
        &StateSelector::from(State::Selected),
        Some("indicator"),
    )?;
    let radio_dot = radio.resolve_layers(
        None,
        MaterialMode::Plain,
        &[],
        &ctx,
        &StateSelector::from(State::Selected),
        Some("dot"),
    )?;
    assert_eq!(radio_ind.width.value().copied(), Some(px(20.0)));
    assert_eq!(radio_ind.background.value().map(|c| c.alpha), Some(0));
    assert_eq!(radio_dot.width.value().copied(), Some(px(10.0)));
    assert_eq!(radio_ind.ripple, Some(RippleMode::Unbounded));

    // Switch: 52x32 track, thumb grows 16 -> 24 (selected) -> 28 (pressed).
    let sw = pack.styles.recipe("switch")?;
    let sw_root = sw.resolve_layers(
        None,
        MaterialMode::Plain,
        &[],
        &ctx,
        &StateSelector::default(),
        None,
    )?;
    assert_eq!(sw_root.width.value().copied(), Some(px(52.0)));
    assert_eq!(sw_root.height.value().copied(), Some(px(32.0)));
    let thumb_off = sw.resolve_layers(
        None,
        MaterialMode::Plain,
        &[],
        &ctx,
        &StateSelector::default(),
        Some("thumb"),
    )?;
    let thumb_on = sw.resolve_layers(
        None,
        MaterialMode::Plain,
        &[],
        &ctx,
        &StateSelector::from(State::Selected),
        Some("thumb"),
    )?;
    let thumb_pressed = sw.resolve_layers(
        None,
        MaterialMode::Plain,
        &[],
        &ctx,
        &(State::Selected & State::Pressed),
        Some("thumb"),
    )?;
    assert_eq!(thumb_off.width.value().copied(), Some(px(16.0)));
    assert_eq!(thumb_on.width.value().copied(), Some(px(24.0)));
    assert_eq!(thumb_pressed.width.value().copied(), Some(px(28.0)));

    // Slider: 16dp track, 4x44dp vertical bar handle narrowing to 2dp on press.
    let sl = pack.styles.recipe("slider")?;
    let sl_track = sl.resolve_layers(
        None,
        MaterialMode::Plain,
        &[],
        &ctx,
        &StateSelector::default(),
        Some("track"),
    )?;
    let sl_thumb = sl.resolve_layers(
        None,
        MaterialMode::Plain,
        &[],
        &ctx,
        &StateSelector::default(),
        Some("thumb"),
    )?;
    let sl_pressed = sl.resolve_layers(
        None,
        MaterialMode::Plain,
        &[],
        &ctx,
        &StateSelector::from(State::Pressed),
        Some("thumb"),
    )?;
    assert_eq!(sl_track.height.value().copied(), Some(px(16.0)));
    assert_eq!(sl_thumb.width.value().copied(), Some(px(4.0)));
    assert_eq!(sl_thumb.height.value().copied(), Some(px(44.0)));
    assert_eq!(sl_pressed.width.value().copied(), Some(px(2.0)));
    Ok(())
}

#[test]
fn material3_slider_renders_split_track_and_bar_handle() -> Result<()> {
    use solor::{Draw, Styled, component, div, layout::Size, px};
    use solor_widgets::{Slider, provide_theme};

    let mut ui = Ui::new();
    let runtime = ThemeRuntime::from_design(
        &mut ui.context(),
        DesignPack::material3(SchemeOptions::default()),
        "light",
    )?;
    let view = ui.mount(component(move |_| {
        provide_theme(runtime, div().p(px(12.0)).child(Slider::new(50.0)))
    }))?;
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(320.0),
            height: px(80.0),
        },
    )?;
    let frame = ui.record_frame(view)?;
    // Expect active segment, inactive segment, end-stop dot, and 4x44 bar handle.
    let bar_handle = frame.draws().iter().any(|draw| {
        matches!(
            draw,
            Draw::Fill { size, .. }
                if (size.width.get() - 4.0).abs() < 0.2 && (size.height.get() - 44.0).abs() < 0.2
        )
    });
    let track_segments = frame
        .draws()
        .iter()
        .filter(|draw| {
            matches!(
                draw,
                Draw::Fill { size, .. }
                    if (size.height.get() - 16.0).abs() < 0.2 && size.width.get() > 80.0
            )
        })
        .count();
    assert!(bar_handle, "expected 4x44 M3 vertical bar handle");
    assert_eq!(
        track_segments, 2,
        "expected split active + inactive 16dp track segments"
    );
    Ok(())
}

#[test]
fn material3_input_filled_and_outlined_recipes_and_corners() -> Result<()> {
    use solor::{Draw, Styled, component, div, layout::Size, px, text::TextInputState};
    use solor_widgets::{MaterialMode, State, StateSelector, TextInput, provide_theme};

    let pack = DesignPack::material3(SchemeOptions::default());
    pack.validate()?;
    let ctx = ResolveContext::new(&pack.theme, "light", &pack.style_set)?;
    let input = pack.styles.recipe("input")?;

    // Filled: 56dp height, 1dp indicator at rest -> 2dp primary on focus.
    let filled_root = input.resolve_layers(
        Some("filled"),
        MaterialMode::Plain,
        &[],
        &ctx,
        &StateSelector::default(),
        None,
    )?;
    let filled_ind_rest = input.resolve_layers(
        Some("filled"),
        MaterialMode::Plain,
        &[],
        &ctx,
        &StateSelector::default(),
        Some("indicator"),
    )?;
    let filled_ind_focus = input.resolve_layers(
        Some("filled"),
        MaterialMode::Plain,
        &[],
        &ctx,
        &StateSelector::from(State::FocusVisible),
        Some("indicator"),
    )?;
    assert_eq!(filled_root.height.value().copied(), Some(px(56.0)));
    assert_eq!(filled_ind_rest.height.value().copied(), Some(px(1.0)));
    assert_eq!(filled_ind_focus.height.value().copied(), Some(px(2.0)));
    assert_eq!(
        filled_ind_focus.background.value().copied(),
        Some(resolve(&pack, "light", "m3_primary"))
    );

    // Outlined: 1dp -> 2dp border on focus, indicator height 0.
    let outlined_rest = input.resolve_layers(
        Some("outlined"),
        MaterialMode::Plain,
        &[],
        &ctx,
        &StateSelector::default(),
        None,
    )?;
    let outlined_focus = input.resolve_layers(
        Some("outlined"),
        MaterialMode::Plain,
        &[],
        &ctx,
        &StateSelector::from(State::FocusVisible),
        None,
    )?;
    let outlined_ind = input.resolve_layers(
        Some("outlined"),
        MaterialMode::Plain,
        &[],
        &ctx,
        &StateSelector::from(State::FocusVisible),
        Some("indicator"),
    )?;
    assert_eq!(outlined_rest.border_width.value().copied(), Some(px(1.0)));
    assert_eq!(outlined_focus.border_width.value().copied(), Some(px(2.0)));
    assert_eq!(outlined_ind.height.value().copied(), Some(px(0.0)));

    // Mounted Filled TextInput renders top-only 4dp corners and a 1dp bottom indicator bar.
    let mut ui = Ui::new();
    let runtime = ThemeRuntime::from_design(&mut ui.context(), pack, "light")?;
    let state = ui.context().signal(TextInputState::new(""));
    let view = ui.mount(component(move |_| {
        provide_theme(
            runtime,
            div()
                .p(px(12.0))
                .child(TextInput::new(state).variant("filled").placeholder("Name")),
        )
    }))?;
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(320.0),
            height: px(100.0),
        },
    )?;
    let frame = ui.record_frame(view)?;
    let top_only_corners = frame.draws().iter().any(|draw| {
        matches!(
            draw,
            Draw::Fill {
                size,
                corner_radii,
                ..
            } if (size.height.get() - 56.0).abs() < 0.2
                && (corner_radii.top_left.get() - 4.0).abs() < 0.2
                && (corner_radii.top_right.get() - 4.0).abs() < 0.2
                && corner_radii.bottom_left.get() == 0.0
                && corner_radii.bottom_right.get() == 0.0
        )
    });
    let bottom_indicator = frame.draws().iter().any(|draw| {
        matches!(
            draw,
            Draw::Fill { size, .. }
                if (size.height.get() - 1.0).abs() < 0.1 && size.width.get() > 200.0
        )
    });
    assert!(top_only_corners, "Filled field must round only top corners");
    assert!(
        bottom_indicator,
        "Filled field must render 1dp bottom active indicator"
    );
    Ok(())
}
