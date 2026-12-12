//! Integration tests for Material 3 dynamic color and the Material 3 design pack.
use anyhow::Result;
use material_colors::{
    color::Rgb,
    dynamic_color::{DynamicScheme, Platform, SpecVersion, Variant},
    hct::Hct,
};
use solor::{Rgba, Ui, rgb};
use solor_material3::{
    self as material3, ColorSpec, M3ButtonExt, M3CardExt, M3InputExt, M3TagExt,
    MATERIAL3_RECIPE_CONTRACTS, Material3DesignPackExt, Material3Theme, SchemeOptions,
    SchemeVariant,
};
use solor_widgets::{DesignPack, ResolveContext, StyleValue, ThemeRuntime, Token};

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
    use solor_widgets::{ControlSize, RippleMode, State, StateSelector};

    let pack = DesignPack::material3(SchemeOptions::default());
    let ctx = ResolveContext::new(&pack.theme, "light", &pack.style_set)?;
    let recipe = pack.styles.recipe("button")?;

    // Base (Filled): 40dp tall, full pill, bounded ripple, on_primary state layer.
    let base = recipe.resolve_layers(Some("filled"), &[], &ctx, &StateSelector::default(), None)?;
    assert_eq!(base.height.value().copied(), Some(px(40.0)));
    assert_eq!(base.radius.value().copied(), Some(px(9999.0)));
    assert_eq!(base.ripple, Some(RippleMode::Bounded));

    // Expressive size presets: Sm = 32dp, Lg = 56dp.
    let sm = recipe.resolve_layers(
        Some("filled"),
        &[recipe.size(Some(ControlSize::Sm)).expect("Sm preset")],
        &ctx,
        &StateSelector::default(),
        None,
    )?;
    let lg = recipe.resolve_layers(
        Some("filled"),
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
    let elev_rest =
        recipe.resolve_layers(Some("elevated"), &[], &ctx, &StateSelector::default(), None)?;
    let elev_hover = recipe.resolve_layers(
        Some("elevated"),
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
    use solor_widgets::Button;

    let mut ui = Ui::new();
    let m3_theme = material3::Material3Theme::light();
    let on_primary = m3_theme.roles().on_primary;
    let runtime = solor_widgets::WidgetThemeRuntime::new(&mut ui.context(), m3_theme);
    let view = ui.mount(component(move |_| {
        solor_widgets::provide_widget_theme(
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
        solor_widgets::provide_widget_theme(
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
    use solor_widgets::{RippleMode, State, StateSelector};

    let pack = DesignPack::material3(SchemeOptions::default());
    pack.validate()?;
    let ctx = ResolveContext::new(&pack.theme, "light", &pack.style_set)?;

    // Checkbox: 18x18, 2dp corner, 2dp border, unbounded ripple, 3dp focus ring.
    let cb = pack.styles.recipe("checkbox")?;
    let cb_ind = cb.resolve_layers(
        None,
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
        &[],
        &ctx,
        &StateSelector::from(State::Selected),
        Some("indicator"),
    )?;
    let radio_dot = radio.resolve_layers(
        None,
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
    let sw_root = sw.resolve_layers(None, &[], &ctx, &StateSelector::default(), None)?;
    assert_eq!(sw_root.width.value().copied(), Some(px(52.0)));
    assert_eq!(sw_root.height.value().copied(), Some(px(32.0)));
    let thumb_off = sw.resolve_layers(None, &[], &ctx, &StateSelector::default(), Some("thumb"))?;
    let thumb_on = sw.resolve_layers(
        None,
        &[],
        &ctx,
        &StateSelector::from(State::Selected),
        Some("thumb"),
    )?;
    let thumb_pressed = sw.resolve_layers(
        None,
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
    let sl_track = sl.resolve_layers(None, &[], &ctx, &StateSelector::default(), Some("track"))?;
    let sl_thumb = sl.resolve_layers(None, &[], &ctx, &StateSelector::default(), Some("thumb"))?;
    let sl_pressed = sl.resolve_layers(
        None,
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
    use solor_widgets::{Slider, WidgetThemeRuntime, provide_widget_theme};

    let mut ui = Ui::new();
    let runtime = WidgetThemeRuntime::new(&mut ui.context(), Material3Theme::light());
    let view = ui.mount(component(move |_| {
        provide_widget_theme(runtime, div().p(px(12.0)).child(Slider::new(50.0)))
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
    use solor_widgets::{State, StateSelector, TextInput};

    let pack = DesignPack::material3(SchemeOptions::default());
    pack.validate()?;
    let ctx = ResolveContext::new(&pack.theme, "light", &pack.style_set)?;
    let input = pack.styles.recipe("input")?;

    // Filled: 56dp height, 1dp indicator at rest -> 2dp primary on focus.
    let filled_root =
        input.resolve_layers(Some("filled"), &[], &ctx, &StateSelector::default(), None)?;
    let filled_ind_rest = input.resolve_layers(
        Some("filled"),
        &[],
        &ctx,
        &StateSelector::default(),
        Some("indicator"),
    )?;
    let filled_ind_focus = input.resolve_layers(
        Some("filled"),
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
    let outlined_rest =
        input.resolve_layers(Some("outlined"), &[], &ctx, &StateSelector::default(), None)?;
    let outlined_focus = input.resolve_layers(
        Some("outlined"),
        &[],
        &ctx,
        &StateSelector::from(State::FocusVisible),
        None,
    )?;
    let outlined_ind = input.resolve_layers(
        Some("outlined"),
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
    let runtime = solor_widgets::WidgetThemeRuntime::new(
        &mut ui.context(),
        material3::Material3Theme::light(),
    );
    let state = ui.context().signal(TextInputState::new(""));
    let view = ui.mount(component(move |_| {
        solor_widgets::provide_widget_theme(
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

#[test]
fn material3_surface_navigation_and_feedback_recipes_match_specs() -> Result<()> {
    use solor::px;
    use solor_widgets::StateSelector;

    let pack = DesignPack::material3(SchemeOptions::default());
    pack.validate()?;
    let ctx = ResolveContext::new(&pack.theme, "light", &pack.style_set)?;
    let empty = StateSelector::default();

    // Dialog: 28dp ExtraLarge corners, surface_container_high, Level 3 shadow pair.
    let dialog =
        pack.styles
            .recipe("dialog")?
            .resolve_layers(None, &[], &ctx, &empty, Some("surface"))?;
    assert_eq!(dialog.radius.value().copied(), Some(px(28.0)));
    assert_eq!(
        dialog.background.value().copied(),
        Some(resolve(&pack, "light", "m3_surface_container_high"))
    );
    assert_eq!(dialog.shadows.value().map(|s| s.len()), Some(2));

    // Menu: 4dp ExtraSmall corners, surface_container, 48dp item min-height.
    let menu_popup =
        pack.styles
            .recipe("menu")?
            .resolve_layers(None, &[], &ctx, &empty, Some("popup"))?;
    let menu_item =
        pack.styles
            .recipe("menu")?
            .resolve_layers(None, &[], &ctx, &empty, Some("item"))?;
    assert_eq!(menu_popup.radius.value().copied(), Some(px(4.0)));
    assert_eq!(menu_item.min_height.value().copied(), Some(px(48.0)));

    // Tabs: 48dp tall tab, 3dp primary indicator.
    let tab = pack
        .styles
        .recipe("tabs")?
        .resolve_layers(None, &[], &ctx, &empty, Some("tab"))?;
    let tab_ind =
        pack.styles
            .recipe("tabs")?
            .resolve_layers(None, &[], &ctx, &empty, Some("indicator"))?;
    assert_eq!(tab.height.value().copied(), Some(px(48.0)));
    assert_eq!(tab_ind.height.value().copied(), Some(px(3.0)));
    assert_eq!(
        tab_ind.background.value().copied(),
        Some(resolve(&pack, "light", "m3_primary"))
    );

    // Segmented button: 40dp full pill, secondary_container indicator.
    let seg = pack
        .styles
        .recipe("segmented")?
        .resolve_layers(None, &[], &ctx, &empty, None)?;
    let seg_ind = pack.styles.recipe("segmented")?.resolve_layers(
        None,
        &[],
        &ctx,
        &empty,
        Some("indicator"),
    )?;
    assert_eq!(seg.height.value().copied(), Some(px(40.0)));
    assert_eq!(
        seg_ind.background.value().copied(),
        Some(resolve(&pack, "light", "m3_secondary_container"))
    );

    // Chip (Tag): 32dp height, 8dp Small corners, filter variant uses secondary_container.
    let chip =
        pack.styles
            .recipe("tag")?
            .resolve_layers(Some("filter"), &[], &ctx, &empty, None)?;
    assert_eq!(chip.height.value().copied(), Some(px(32.0)));
    assert_eq!(chip.radius.value().copied(), Some(px(8.0)));
    assert_eq!(
        chip.background.value().copied(),
        Some(resolve(&pack, "light", "m3_secondary_container"))
    );

    // Snackbar (Toast): inverse_surface + inverse_on_surface, 4dp corners, Level 3 shadow.
    let toast = pack
        .styles
        .recipe("toast")?
        .resolve_layers(None, &[], &ctx, &empty, None)?;
    assert_eq!(toast.radius.value().copied(), Some(px(4.0)));
    assert_eq!(
        toast.background.value().copied(),
        Some(resolve(&pack, "light", "m3_inverse_surface"))
    );
    assert_eq!(
        toast.foreground.value().copied(),
        Some(resolve(&pack, "light", "m3_inverse_on_surface"))
    );
    assert_eq!(toast.shadows.value().map(|s| s.len()), Some(2));

    // Badge: 16dp error pill, on_error label.
    let badge = pack
        .styles
        .recipe("badge")?
        .resolve_layers(None, &[], &ctx, &empty, None)?;
    assert_eq!(badge.height.value().copied(), Some(px(16.0)));
    assert_eq!(
        badge.background.value().copied(),
        Some(resolve(&pack, "light", "m3_error"))
    );

    // Progress: 4dp secondary_container track.
    let track =
        pack.styles
            .recipe("progress")?
            .resolve_layers(None, &[], &ctx, &empty, Some("track"))?;
    assert_eq!(track.height.value().copied(), Some(px(4.0)));
    assert_eq!(
        track.background.value().copied(),
        Some(resolve(&pack, "light", "m3_secondary_container"))
    );
    Ok(())
}

#[test]
fn material3_wavy_progress_renders_polyline_wave_and_stops_when_complete() -> Result<()> {
    use solor::{Draw, Styled, component, div, layout::Size, px};
    use solor_widgets::{Progress, ProgressShape, provide_theme};

    let mut ui = Ui::new();
    let runtime = ThemeRuntime::from_design(
        &mut ui.context(),
        DesignPack::material3(SchemeOptions::default()),
        "light",
    )?;
    let value = ui.context().signal(0.6_f32);
    let playing = ui.context().signal(true);
    let view = ui.mount(component(move |_| {
        provide_theme(
            runtime,
            div().p(px(12.0)).child(
                Progress::new(value)
                    .shape(ProgressShape::Wavy)
                    .animated(playing),
            ),
        )
    }))?;
    let viewport = Size {
        width: px(320.0),
        height: px(64.0),
    };
    ui.flush()?;
    ui.layout(view, viewport)?;
    let frame = ui.record_frame(view)?;
    assert!(
        frame.requests_animation_frame(),
        "in-progress wavy bar should animate its wave phase"
    );
    let has_wave = frame.draws().iter().any(|draw| {
        matches!(
            draw,
            Draw::Polyline { contours, .. } if contours.iter().any(|c| c.len() > 10)
        )
    });
    assert!(has_wave, "expected wavy polyline for active segment");

    // Pausing flattens the wave into a straight bar and stops animation frames.
    ui.context().set(playing, false)?;
    ui.flush()?;
    ui.layout(view, viewport)?;
    let paused = ui.record_frame(view)?;
    assert!(
        !paused.requests_animation_frame(),
        "paused wavy bar must not request animation frames"
    );
    assert!(
        !paused
            .draws()
            .iter()
            .any(|draw| matches!(draw, Draw::Polyline { .. })),
        "paused wavy bar should flatten to a straight bar"
    );

    // Resuming and reaching 100% stops requesting animation frames.
    ui.context().set(playing, true)?;
    ui.context().set(value, 1.0)?;
    ui.flush()?;
    ui.layout(view, viewport)?;
    let done = ui.record_frame(view)?;
    assert!(
        !done.requests_animation_frame(),
        "completed wavy bar must not request animation frames"
    );
    Ok(())
}

#[test]
fn material3_wavy_slider_renders_wave_and_scrubs_with_pointer() -> Result<()> {
    use solor::{
        Draw, Styled, component, div,
        keyboard::Modifiers,
        layout::{Origin, Size},
        pointer::{PointerButton, PointerId, PointerInput, PointerKind, PointerSample},
        px,
    };
    use solor_widgets::{Slider, provide_theme};

    let mut ui = Ui::new();
    let runtime = ThemeRuntime::from_design(
        &mut ui.context(),
        DesignPack::material3(SchemeOptions::default()),
        "light",
    )?;
    let value = ui.context().signal(40.0_f64);
    let playing = ui.context().signal(true);
    let view = ui.mount(component(move |_| {
        provide_theme(
            runtime,
            div().p(px(12.0)).child(
                Slider::new(value)
                    .wavy(true)
                    .wavy_animated(playing)
                    .on_change(move |next, cx| cx.set(value, next)),
            ),
        )
    }))?;
    let viewport = Size {
        width: px(320.0),
        height: px(80.0),
    };
    let present = |ui: &mut Ui| -> Result<solor::ViewFrame> {
        ui.flush()?;
        ui.layout(view, viewport)?;
        let pointer = ui.prepare_pointer_frame(view)?;
        ui.accept_pointer_frame(pointer)?;
        ui.record_frame(view)
    };

    let frame = present(&mut ui)?;
    let has_wave = frame.draws().iter().any(|draw| {
        matches!(
            draw,
            Draw::Polyline { contours, .. } if contours.iter().any(|c| c.len() > 10)
        )
    });
    assert!(
        has_wave,
        "wavy slider should draw sine wave on active track"
    );
    assert!(
        frame.requests_animation_frame(),
        "playing wavy slider should request animation frames"
    );

    // Pausing flattens the wavy slider and stops requesting animation frames.
    ui.context().set(playing, false)?;
    let paused = present(&mut ui)?;
    assert!(
        !paused.requests_animation_frame(),
        "paused wavy slider must not request animation frames"
    );
    assert!(
        !paused
            .draws()
            .iter()
            .any(|draw| matches!(draw, Draw::Polyline { .. })),
        "paused wavy slider should flatten to a straight bar"
    );

    // Clicking while paused still scrubs the value cleanly.
    let target = PointerSample {
        id: PointerId(1),
        kind: PointerKind::Mouse,
        position: Origin {
            x: px(240.0),
            y: px(34.0),
        },
        modifiers: Modifiers::default(),
    };
    ui.dispatch_pointer(view, PointerInput::Down(target, PointerButton::Primary))?;
    ui.dispatch_pointer(view, PointerInput::Up(target, PointerButton::Primary))?;
    present(&mut ui)?;
    let updated = *ui.context().read(value)?;
    assert!(
        updated > 70.0,
        "expected scrubbed value > 70, got {updated}"
    );
    Ok(())
}

#[test]
fn material3_input_floating_label_floats_on_focus_and_masks_outlined_border() -> Result<()> {
    use solor::{
        Draw, Styled, component, div,
        keyboard::Modifiers,
        layout::{Origin, Size},
        pointer::{PointerButton, PointerId, PointerInput, PointerKind, PointerSample},
        px,
        text::TextInputState,
    };
    use solor_widgets::TextInput;

    let mut ui = Ui::new();
    let runtime = solor_widgets::WidgetThemeRuntime::new(
        &mut ui.context(),
        material3::Material3Theme::light(),
    );
    runtime.set_reduced_motion(&mut ui.context(), true)?;
    let input_state = ui.context().signal(TextInputState::new(""));
    let view = ui.mount(component(move |_| {
        solor_widgets::provide_widget_theme(
            runtime,
            div().p(px(20.0)).child(
                TextInput::new(input_state)
                    .variant("outlined")
                    .label("Email"),
            ),
        )
    }))?;
    let viewport = Size {
        width: px(320.0),
        height: px(120.0),
    };
    let present = |ui: &mut Ui| -> Result<solor::ViewFrame> {
        ui.flush()?;
        ui.layout(view, viewport)?;
        let pointer = ui.prepare_pointer_frame(view)?;
        ui.accept_pointer_frame(pointer)?;
        ui.record_frame(view)
    };

    let text_y = |frame: &solor::ViewFrame| -> Option<f32> {
        frame.draws().iter().rev().find_map(|draw| match draw {
            Draw::Text { origin, .. } => Some(origin.y.get()),
            _ => None,
        })
    };

    let resting = present(&mut ui)?;
    let resting_y = text_y(&resting).expect("resting floating label text draw");

    let click = PointerSample {
        id: PointerId(1),
        kind: PointerKind::Mouse,
        position: Origin {
            x: px(60.0),
            y: px(48.0),
        },
        modifiers: Modifiers::default(),
    };
    ui.dispatch_pointer(view, PointerInput::Down(click, PointerButton::Primary))?;
    ui.dispatch_pointer(view, PointerInput::Up(click, PointerButton::Primary))?;
    let focused = present(&mut ui)?;
    let focused_y = text_y(&focused).expect("focused floating label text draw");

    assert!(
        focused_y < resting_y - 10.0,
        "floating label should rise onto top border when focused (resting={resting_y}, focused={focused_y})"
    );
    Ok(())
}

#[test]
fn material3_button_group_and_split_button_handle_selection_and_actions() -> Result<()> {
    use solor::{
        SharedString, Styled, component, div,
        keyboard::Modifiers,
        layout::{Origin, Size},
        pointer::{PointerButton, PointerId, PointerInput, PointerKind, PointerSample},
        px,
    };
    use solor_widgets::{ButtonGroup, ButtonGroupItem, SplitButton, provide_theme};

    let mut ui = Ui::new();
    let runtime = ThemeRuntime::from_design(
        &mut ui.context(),
        DesignPack::material3(SchemeOptions::default()),
        "light",
    )?;
    let selected = ui.context().signal(SharedString::from("day"));
    let split_open = ui.context().signal(false);
    let primary_clicks = ui.context().signal(0_u32);

    let view = ui.mount(component(move |_| {
        provide_theme(
            runtime,
            div()
                .p(px(16.0))
                .gap(px(12.0))
                .child(ButtonGroup::new(
                    selected,
                    [
                        ButtonGroupItem::new(SharedString::from("day"), "Day"),
                        ButtonGroupItem::new(SharedString::from("week"), "Week"),
                        ButtonGroupItem::new(SharedString::from("month"), "Month"),
                    ],
                ))
                .child(
                    SplitButton::new("Publish")
                        .open(split_open)
                        .on_press(move |cx| {
                            let n = *cx.read(primary_clicks)?;
                            cx.set(primary_clicks, n + 1)
                        })
                        .on_menu_press(move |cx| {
                            let next = !*cx.read(split_open)?;
                            cx.set(split_open, next)
                        }),
                ),
        )
    }))?;
    let viewport = Size {
        width: px(400.0),
        height: px(160.0),
    };
    let present = |ui: &mut Ui| -> Result<solor::ViewFrame> {
        ui.flush()?;
        ui.layout(view, viewport)?;
        let pointer = ui.prepare_pointer_frame(view)?;
        ui.accept_pointer_frame(pointer)?;
        ui.record_frame(view)
    };
    let click = |ui: &mut Ui, x: f32, y: f32| -> Result<()> {
        let sample = PointerSample {
            id: PointerId(1),
            kind: PointerKind::Mouse,
            position: Origin { x: px(x), y: px(y) },
            modifiers: Modifiers::default(),
        };
        ui.dispatch_pointer(view, PointerInput::Down(sample, PointerButton::Primary))?;
        ui.dispatch_pointer(view, PointerInput::Up(sample, PointerButton::Primary))?;
        Ok(())
    };

    present(&mut ui)?;
    // Click second segment ("Week") of the ButtonGroup (first row y ~ 36, x ~ 95).
    click(&mut ui, 95.0, 36.0)?;
    present(&mut ui)?;
    assert_eq!(ui.context().read(selected)?.as_ref(), "week");

    // Click leading primary half of SplitButton (second row y ~ 88, x ~ 50).
    click(&mut ui, 50.0, 88.0)?;
    present(&mut ui)?;
    assert_eq!(*ui.context().read(primary_clicks)?, 1);

    // Click trailing chevron half of SplitButton (second row y ~ 88, x ~ 118).
    click(&mut ui, 118.0, 88.0)?;
    present(&mut ui)?;
    assert!(*ui.context().read(split_open)?);
    Ok(())
}

#[test]
fn material3_bento_loading_toolbar_fab_menu_and_rail_work() -> Result<()> {
    use solor::{
        Draw, SharedString, Styled, component, div,
        keyboard::Modifiers,
        layout::{Origin, Size},
        pointer::{PointerButton, PointerId, PointerInput, PointerKind, PointerSample},
        px,
    };
    use solor_material3::{FabMenu, FabMenuItem, LoadingIndicator};
    use solor_widgets::{
        FloatingToolbar, NavigationRail, NavigationRailItem, ToolbarItem, WidgetThemeRuntime,
        provide_widget_theme,
    };

    let mut ui = Ui::new();
    let runtime = WidgetThemeRuntime::new(&mut ui.context(), Material3Theme::light());
    let anim = ui.context().signal(true);
    let tool = ui.context().signal(SharedString::from("draw"));
    let fab_open = ui.context().signal(false);
    let rail = ui.context().signal(SharedString::from("friends"));

    let view = ui.mount(component(move |_| {
        provide_widget_theme(
            runtime,
            div()
                .p(px(16.0))
                .gap(px(12.0))
                .child(LoadingIndicator::new().animated(anim))
                .child(FloatingToolbar::new(
                    tool,
                    [
                        ToolbarItem::new(SharedString::from("draw"), "Draw"),
                        ToolbarItem::new(SharedString::from("crop"), "Crop"),
                    ],
                ))
                .child(FabMenu::new(
                    fab_open,
                    [FabMenuItem::new("Select"), FabMenuItem::new("Search")],
                ))
                .child(NavigationRail::new(
                    rail,
                    [
                        NavigationRailItem::new(SharedString::from("friends"), "Friends"),
                        NavigationRailItem::new(SharedString::from("alarms"), "Alarms"),
                    ],
                )),
        )
    }))?;
    let viewport = Size {
        width: px(420.0),
        height: px(460.0),
    };
    let present = |ui: &mut Ui| -> Result<solor::ViewFrame> {
        ui.flush()?;
        ui.layout(view, viewport)?;
        let pointer = ui.prepare_pointer_frame(view)?;
        ui.accept_pointer_frame(pointer)?;
        ui.record_frame(view)
    };
    let click = |ui: &mut Ui, x: f32, y: f32| -> Result<()> {
        let sample = PointerSample {
            id: PointerId(1),
            kind: PointerKind::Mouse,
            position: Origin { x: px(x), y: px(y) },
            modifiers: Modifiers::default(),
        };
        ui.dispatch_pointer(view, PointerInput::Down(sample, PointerButton::Primary))?;
        ui.dispatch_pointer(view, PointerInput::Up(sample, PointerButton::Primary))?;
        Ok(())
    };

    let running = present(&mut ui)?;
    assert!(
        running.requests_animation_frame(),
        "active loading indicator should request animation frames"
    );
    assert!(
        running
            .draws()
            .iter()
            .any(|d| matches!(d, Draw::Polygon { .. })),
        "loading indicator should draw morphed polygon"
    );

    // Pausing stops animation frames.
    ui.context().set(anim, false)?;
    let paused = present(&mut ui)?;
    assert!(
        !paused.requests_animation_frame(),
        "paused loading indicator must not request animation frames"
    );

    // Click second toolbar item ("Crop"): y ~ 16 + 48 + 12 + 26 = 102, x ~ 105.
    click(&mut ui, 105.0, 102.0)?;
    present(&mut ui)?;
    assert_eq!(ui.context().read(tool)?.as_ref(), "crop");

    // Click FAB trigger (y ~ 16 + 48 + 12 + 54 + 12 + 28 = 170, x ~ 44).
    click(&mut ui, 44.0, 170.0)?;
    present(&mut ui)?;
    assert!(*ui.context().read(fab_open)?);

    // Collapse FAB menu again so rail coordinates stay predictable.
    ui.context().set(fab_open, false)?;
    present(&mut ui)?;

    // Click second NavigationRail destination ("Alarms"): y ~ 16 + 48 + 12 + 54 + 12 + 56 + 12 + 12 + 48 + 6 + 24 = 300, x ~ 80.
    click(&mut ui, 80.0, 300.0)?;
    present(&mut ui)?;
    assert_eq!(ui.context().read(rail)?.as_ref(), "alarms");
    Ok(())
}

#[test]
fn card_list_item_navigation_bar_and_app_bar_adapt_across_packs() -> Result<()> {
    use solor::{
        SharedString, Styled, component, div,
        keyboard::Modifiers,
        layout::{Origin, Size},
        pointer::{PointerButton, PointerId, PointerInput, PointerKind, PointerSample},
        px,
    };
    use solor_widgets::{AppBar, Card, ListItem, NavigationBar, NavigationBarItem, provide_theme};

    let mut ui = Ui::new();
    let runtime = ThemeRuntime::from_design(
        &mut ui.context(),
        DesignPack::material3(SchemeOptions::default()),
        "light",
    )?;
    let card_clicks = ui.context().signal(0_u32);
    let item_selected = ui.context().signal(false);
    let nav_dest = ui.context().signal(SharedString::from("home"));
    let scrolled = ui.context().signal(false);

    let view = ui.mount(component(move |_| {
        provide_theme(
            runtime,
            div()
                .items_stretch()
                .p(px(12.0))
                .gap(px(10.0))
                .child(AppBar::new("Studio").scrolled(scrolled))
                .child(
                    Card::new()
                        .variant("elevated")
                        .title("Summary")
                        .on_press(move |cx| cx.update(card_clicks, |n| *n += 1)),
                )
                .child(
                    ListItem::new("Notifications")
                        .supporting("Manage alert preferences")
                        .selected(item_selected)
                        .on_press(move |cx| cx.update(item_selected, |v| *v = !*v)),
                )
                .child(NavigationBar::new(
                    nav_dest,
                    [
                        NavigationBarItem::new(SharedString::from("home"), "Home"),
                        NavigationBarItem::new(SharedString::from("explore"), "Explore"),
                    ],
                )),
        )
    }))?;
    let viewport = Size {
        width: px(360.0),
        height: px(420.0),
    };
    let present = |ui: &mut Ui| -> Result<solor::ViewFrame> {
        ui.flush()?;
        ui.layout(view, viewport)?;
        let pointer = ui.prepare_pointer_frame(view)?;
        ui.accept_pointer_frame(pointer)?;
        ui.record_frame(view)
    };
    let click = |ui: &mut Ui, x: f32, y: f32| -> Result<()> {
        let sample = PointerSample {
            id: PointerId(1),
            kind: PointerKind::Mouse,
            position: Origin { x: px(x), y: px(y) },
            modifiers: Modifiers::default(),
        };
        ui.dispatch_pointer(view, PointerInput::Down(sample, PointerButton::Primary))?;
        ui.dispatch_pointer(view, PointerInput::Up(sample, PointerButton::Primary))?;
        Ok(())
    };

    present(&mut ui)?;
    // Click Card (y ~ 12 + 64 + 10 + 25 = 111).
    click(&mut ui, 100.0, 111.0)?;
    present(&mut ui)?;
    assert_eq!(*ui.context().read(card_clicks)?, 1);

    // Click ListItem (y ~ 12 + 64 + 10 + 54 + 10 + 28 = 178).
    click(&mut ui, 100.0, 178.0)?;
    present(&mut ui)?;
    assert!(*ui.context().read(item_selected)?);

    // Click second NavigationBar item ("Explore", right half x ~ 260, y ~ 255).
    click(&mut ui, 260.0, 255.0)?;
    present(&mut ui)?;
    assert_eq!(ui.context().read(nav_dest)?.as_ref(), "explore");

    // Switching to Neutral design pack and toggling scrolled AppBar stays valid.
    ui.context().set(scrolled, true)?;
    runtime.apply_design(&mut ui.context(), DesignPack::neutral())?;
    present(&mut ui)?;
    Ok(())
}

#[test]
fn search_bar_bottom_sheet_and_wavy_ring_work_across_packs() -> Result<()> {
    use solor::{
        Draw, Styled, component, div,
        keyboard::Modifiers,
        layout::{Origin, Size},
        pointer::{PointerButton, PointerId, PointerInput, PointerKind, PointerSample},
        px,
        text::TextInputState,
    };
    use solor_widgets::{BottomSheet, Progress, ProgressShape, SearchBar, provide_theme};

    let mut ui = Ui::new();
    let runtime = ThemeRuntime::from_design(
        &mut ui.context(),
        DesignPack::material3(SchemeOptions::default()),
        "light",
    )?;
    let query = ui.context().signal(TextInputState::new("tokens"));
    let sheet_open = ui.context().signal(true);
    let playing = ui.context().signal(true);

    let view = ui.mount(component(move |_| {
        provide_theme(
            runtime,
            div()
                .items_stretch()
                .p(px(12.0))
                .gap(px(12.0))
                .child(SearchBar::new(query).placeholder("Search"))
                .child(
                    Progress::new(0.65)
                        .shape(ProgressShape::WavyRing)
                        .animated(playing),
                )
                .child(BottomSheet::new(sheet_open).title("Actions")),
        )
    }))?;
    let viewport = Size {
        width: px(360.0),
        height: px(320.0),
    };
    let present = |ui: &mut Ui| -> Result<solor::ViewFrame> {
        ui.flush()?;
        ui.layout(view, viewport)?;
        let pointer = ui.prepare_pointer_frame(view)?;
        ui.accept_pointer_frame(pointer)?;
        ui.record_frame(view)
    };

    let running = present(&mut ui)?;
    assert!(
        running.requests_animation_frame(),
        "playing wavy ring should request animation frames"
    );
    assert!(
        running
            .draws()
            .iter()
            .any(|d| matches!(d, Draw::Polyline { contours, .. } if contours.iter().any(|c| c.len() > 20))),
        "wavy ring should draw sampled radial wave polyline"
    );

    // Clicking the open backdrop area (y = 80) dismisses BottomSheet without hovering SearchBar.
    let backdrop_click = PointerSample {
        id: PointerId(1),
        kind: PointerKind::Mouse,
        position: Origin {
            x: px(180.0),
            y: px(80.0),
        },
        modifiers: Modifiers::default(),
    };
    ui.dispatch_pointer(
        view,
        PointerInput::Down(backdrop_click, PointerButton::Primary),
    )?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(backdrop_click, PointerButton::Primary),
    )?;
    // Advance frames so the spring exit settles and unmounts cleanly.
    let mut t = std::time::Duration::from_millis(16);
    for _ in 0..40 {
        ui.dispatch_frame(view, t)?;
        let frame = present(&mut ui)?;
        if !frame.requests_animation_frame() {
            break;
        }
        t += std::time::Duration::from_millis(16);
    }
    assert!(!*ui.context().read(sheet_open)?);

    // Pausing WavyRing stops requesting animation frames.
    ui.context().set(playing, false)?;
    let paused = present(&mut ui)?;
    assert!(
        !paused.requests_animation_frame(),
        "paused wavy ring must not request animation frames"
    );

    // Switching to Neutral pack validates cleanly.
    runtime.apply_design(&mut ui.context(), DesignPack::neutral())?;
    present(&mut ui)?;
    Ok(())
}

#[test]
fn bottom_sheet_supports_drag_dismiss_snap_back_and_close_button() -> Result<()> {
    use solor::{
        Styled, component, div,
        keyboard::Modifiers,
        layout::{Origin, Size},
        pointer::{PointerButton, PointerId, PointerInput, PointerKind, PointerSample},
        px, text,
    };
    use solor_widgets::{BottomSheet, WidgetThemeRuntime, provide_widget_theme};

    let mut ui = Ui::new();
    let runtime = WidgetThemeRuntime::new(&mut ui.context(), material3::Material3Theme::light());
    // Disable motion so sheet starts settled at rest for deterministic drag coordinates.
    runtime.set_reduced_motion(&mut ui.context(), true)?;
    let sheet_open = ui.context().signal(true);
    let close_count = ui.context().signal(0_u32);

    let view = ui.mount(component(move |_| {
        provide_widget_theme(
            runtime,
            div().w_full().h_full().child(
                BottomSheet::new(sheet_open)
                    .title("Sheet title")
                    .description("Helpful subtitle")
                    .content(|_| div().h(px(90.0)).child(text("Body")))
                    .footer(|_| div().h(px(32.0)).child(text("Footer")))
                    .on_close(move |cx| cx.update(close_count, |n| *n += 1)),
            ),
        )
    }))?;
    let viewport = Size {
        width: px(420.0),
        height: px(400.0),
    };
    let present = |ui: &mut Ui| -> Result<solor::ViewFrame> {
        ui.flush()?;
        ui.layout(view, viewport)?;
        let pointer = ui.prepare_pointer_frame(view)?;
        ui.accept_pointer_frame(pointer)?;
        ui.record_frame(view)
    };
    let sample = |x: f32, y: f32| PointerSample {
        id: PointerId(1),
        kind: PointerKind::Mouse,
        position: Origin { x: px(x), y: px(y) },
        modifiers: Modifiers::default(),
    };

    let frame = present(&mut ui)?;
    // Locate the rendered drag handle pill (32x4) inside nested transform/opacity Draw::Groups.
    fn find_handle_center(draws: &[solor::Draw]) -> Option<(f32, f32)> {
        for draw in draws {
            match draw {
                solor::Draw::Fill { origin, size, .. }
                    if (size.width.get() - 32.0).abs() < 1.0
                        && (size.height.get() - 4.0).abs() < 1.0 =>
                {
                    return Some((
                        origin.x.get() + size.width.get() * 0.5,
                        origin.y.get() + size.height.get() * 0.5,
                    ));
                }
                solor::Draw::Group { draws, .. } => {
                    if let Some(hit) = find_handle_center(draws) {
                        return Some(hit);
                    }
                }
                _ => {}
            }
        }
        None
    }
    let (handle_x, handle_y) = find_handle_center(frame.draws())
        .expect("bottom sheet should render a 32x4 drag handle pill");

    // 1) Short drag (< 72px) snaps back and keeps sheet open.
    ui.dispatch_pointer(
        view,
        PointerInput::Down(sample(handle_x, handle_y), PointerButton::Primary),
    )?;
    ui.dispatch_pointer(view, PointerInput::Move(sample(handle_x, handle_y + 30.0)))?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(sample(handle_x, handle_y + 30.0), PointerButton::Primary),
    )?;
    present(&mut ui)?;
    assert!(
        *ui.context().read(sheet_open)?,
        "short pull below dismiss threshold must snap back and stay open"
    );
    assert_eq!(*ui.context().read(close_count)?, 0);

    // 2) Pull down >= 72px dismisses sheet and fires on_close.
    ui.dispatch_pointer(
        view,
        PointerInput::Down(sample(handle_x, handle_y), PointerButton::Primary),
    )?;
    ui.dispatch_pointer(view, PointerInput::Move(sample(handle_x, handle_y + 96.0)))?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(sample(handle_x, handle_y + 96.0), PointerButton::Primary),
    )?;
    present(&mut ui)?;
    assert!(
        !*ui.context().read(sheet_open)?,
        "pulling handle down past dismiss threshold must close sheet"
    );
    assert_eq!(*ui.context().read(close_count)?, 1);

    // 3) Reopen and click header close button found via semantic tree.
    ui.context().set(sheet_open, true)?;
    present(&mut ui)?;
    let tree = ui.semantic_tree(view)?;
    let close_rect = tree
        .nodes
        .values()
        .find(|n| {
            n.role == solor::semantics::Role::Button && n.label.as_deref() == Some("Close sheet")
        })
        .and_then(|n| n.bounds)
        .expect("bottom sheet should expose semantic Close sheet button with bounds");
    let close_x = close_rect.origin.x.get() + close_rect.size.width.get() * 0.5;
    let close_y = close_rect.origin.y.get() + close_rect.size.height.get() * 0.5;
    ui.dispatch_pointer(
        view,
        PointerInput::Down(sample(close_x, close_y), PointerButton::Primary),
    )?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(sample(close_x, close_y), PointerButton::Primary),
    )?;
    present(&mut ui)?;
    assert!(
        !*ui.context().read(sheet_open)?,
        "clicking header close button must dismiss sheet"
    );
    assert_eq!(*ui.context().read(close_count)?, 2);
    Ok(())
}

#[test]
fn contracts_invalid_state_and_dialog_default_action_work() -> Result<()> {
    use solor::{
        Styled, component, div,
        keyboard::{Key, KeyEvent, KeyState, Modifiers},
        layout::Size,
        px,
        text::TextInputState,
    };
    use solor_widgets::{
        Button, Dialog, FieldChrome, State, StateSelector, TextInput, provide_theme,
    };

    // 1) DesignPack::validate enforces CORE_RECIPE_CONTRACTS (missing recipe or unsupported part fails).
    let mut missing = DesignPack::neutral();
    missing.styles.recipes.remove("button");
    assert!(
        missing.validate().is_err(),
        "pack missing a required core recipe must fail validation"
    );

    let mut bad_part = DesignPack::neutral();
    bad_part
        .styles
        .recipe_mut("button")?
        .parts
        .insert("bogus_part".into());
    assert!(
        bad_part.validate().is_err(),
        "pack declaring an unsupported component part must fail validation"
    );

    // 2) Material 3 Outlined + Invalid keeps FieldChrome::Outlined, 0dp bottom indicator, and error border.
    let m3 = DesignPack::material3(SchemeOptions::default());
    m3.validate()?;
    let ctx = ResolveContext::new(&m3.theme, "light", &m3.style_set)?;
    let input_recipe = m3.styles.recipe("input")?;
    let inv_sel = StateSelector::from(State::Invalid);
    let outlined_inv = input_recipe.resolve_layers(Some("outlined"), &[], &ctx, &inv_sel, None)?;
    let outlined_inv_ind =
        input_recipe.resolve_layers(Some("outlined"), &[], &ctx, &inv_sel, Some("indicator"))?;
    assert_eq!(outlined_inv.field_chrome, Some(FieldChrome::Outlined));
    assert_eq!(
        outlined_inv.border_color.value().copied(),
        Some(resolve(&m3, "light", "m3_error"))
    );
    assert_eq!(outlined_inv_ind.height.value().copied(), Some(px(0.0)));

    // Mounted M3 Outlined + .invalid(true) renders all 4 corners rounded (not top-only Filled corners).
    let mut ui = Ui::new();
    let runtime = ThemeRuntime::from_design(&mut ui.context(), m3, "light")?;
    let text_state = ui.context().signal(TextInputState::new("bad@"));
    let dialog_open = ui.context().signal(true);
    let confirmed = ui.context().signal(0_u32);
    let cancelled = ui.context().signal(0_u32);

    let view = ui.mount(component(move |_| {
        provide_theme(
            runtime,
            div()
                .p(px(12.0))
                .child(
                    TextInput::new(text_state)
                        .variant("outlined")
                        .invalid(true)
                        .label("Email"),
                )
                .child(
                    Dialog::new(dialog_open)
                        .title("Publish changes?")
                        .confirm_on_enter(true)
                        .footer(move || {
                            div()
                                .flex_row()
                                .gap(px(8.0))
                                .child(
                                    Button::new("Cancel")
                                        .variant("text")
                                        .on_press(move |cx| cx.update(cancelled, |n| *n += 1)),
                                )
                                .child(
                                    Button::new("Publish")
                                        .variant("filled")
                                        .on_press(move |cx| cx.update(confirmed, |n| *n += 1)),
                                )
                        }),
                ),
        )
    }))?;
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(420.0),
            height: px(320.0),
        },
    )?;
    let pointer = ui.prepare_pointer_frame(view)?;
    ui.accept_pointer_frame(pointer)?;

    // 3) Pressing Enter inside Dialog invokes M3 "filled" confirm button over "text" cancel button.
    let enter = KeyEvent {
        state: KeyState::Down,
        repeat: false,
        key: Key::Enter,
        modifiers: Modifiers::default(),
    };
    ui.dispatch_key(view, &enter)?;
    assert_eq!(*ui.context().read(confirmed)?, 1);
    assert_eq!(*ui.context().read(cancelled)?, 0);
    Ok(())
}

#[test]
fn typed_extensions_and_exclusive_widgets_adapt_across_m3_and_neutral() -> Result<()> {
    use solor::{Draw, Fill, Styled, component, div, layout::Size, px, rgb, text::TextInputState};
    use solor_material3::{FabMenu, FabMenuItem, LoadingIndicator};
    use solor_widgets::{
        Button, Card, Tag, TextInput, ThemeMode, ThemePalette, WidgetTheme, WidgetThemeRuntime,
        provide_widget_theme,
    };

    struct CustomToneTheme {
        mode: ThemeMode,
        primary: solor::Rgba,
    }
    impl WidgetTheme for CustomToneTheme {
        fn name(&self) -> &str {
            "custom"
        }
        fn mode(&self) -> ThemeMode {
            self.mode
        }
        fn palette(&self) -> ThemePalette {
            ThemePalette {
                primary: self.primary,
                on_selection: self.primary,
                ..ThemePalette::default()
            }
        }
    }

    let m3 = DesignPack::material3(SchemeOptions::default());
    m3.styles.validate_contracts(MATERIAL3_RECIPE_CONTRACTS)?;

    let mut ui = Ui::new();
    let m3_theme = Material3Theme::light();
    let m3_shape = m3_theme.roles().on_secondary_container;
    let runtime = WidgetThemeRuntime::new(&mut ui.context(), m3_theme);
    let input = ui.context().signal(TextInputState::new("hello"));
    let fab_open = ui.context().signal(true);

    let view = ui.mount(component(move |_| {
        provide_widget_theme(
            runtime,
            div()
                .p(px(16.0))
                .gap(px(12.0))
                .child(Button::new("Save").m3_tonal())
                .child(Card::new().m3_elevated().title("Overview"))
                .child(TextInput::new(input).m3_outlined().label("Project"))
                .child(Tag::new("Expressive").m3_filter())
                .child(LoadingIndicator::new())
                .child(FabMenu::new(fab_open, [FabMenuItem::new("Compose")])),
        )
    }))?;
    let viewport = Size {
        width: px(420.0),
        height: px(460.0),
    };
    let present = |ui: &mut Ui| -> Result<solor::ViewFrame> {
        ui.flush()?;
        ui.layout(view, viewport)?;
        let pointer = ui.prepare_pointer_frame(view)?;
        ui.accept_pointer_frame(pointer)?;
        ui.record_frame(view)
    };

    let m3_frame = present(&mut ui)?;
    let m3_poly_color = m3_frame
        .draws()
        .iter()
        .find_map(|d| match d {
            Draw::Polygon {
                fill: Fill::Solid(color),
                ..
            } => Some(*color),
            _ => None,
        })
        .expect("loading indicator polygon in Material 3");
    assert_eq!(m3_poly_color, m3_shape);

    // Switching to another WidgetTheme seamlessly adapts LoadingIndicator and FabMenu in light and dark.
    let custom_light = rgb(0x1677ff);
    runtime.set(
        &mut ui.context(),
        CustomToneTheme {
            mode: ThemeMode::Light,
            primary: custom_light,
        },
    )?;
    let neutral_light = present(&mut ui)?;
    let neutral_light_poly = neutral_light
        .draws()
        .iter()
        .find_map(|d| match d {
            Draw::Polygon {
                fill: Fill::Solid(color),
                ..
            } => Some(*color),
            _ => None,
        })
        .expect("loading indicator polygon in custom light theme");
    assert_eq!(neutral_light_poly, custom_light);
    assert_ne!(neutral_light_poly, m3_poly_color);

    let custom_dark = rgb(0x4096ff);
    runtime.set(
        &mut ui.context(),
        CustomToneTheme {
            mode: ThemeMode::Dark,
            primary: custom_dark,
        },
    )?;
    let neutral_dark = present(&mut ui)?;
    let neutral_dark_poly = neutral_dark
        .draws()
        .iter()
        .find_map(|d| match d {
            Draw::Polygon {
                fill: Fill::Solid(color),
                ..
            } => Some(*color),
            _ => None,
        })
        .expect("loading indicator polygon in custom dark theme");
    assert_eq!(neutral_dark_poly, custom_dark);
    Ok(())
}

#[test]
fn calendar_date_picker_and_year_calendar_recipes_adapt_for_material3() -> Result<()> {
    use solor::{Draw, Fill, Styled, component, div, layout::Size, px};
    use solor_widgets::{
        CalendarSpec, CalendarState, ControlSize, DatePicker, DatePickerSpec, DatePickerState,
        ThemeMode, UnstyledTheme, WidgetTheme, WidgetThemeRuntime, YearCalendarSpec, YearMonth,
        provide_widget_theme,
    };

    for mode in [ThemeMode::Light, ThemeMode::Dark] {
        let theme = material3::Material3Theme::new(SchemeOptions::default(), mode);
        let roles = theme.roles();

        let cal_default = theme.calendar_style(CalendarSpec {
            variant: Some("default"),
        });
        assert_eq!(cal_default.width, px(328.0));
        assert_eq!(
            cal_default.radius,
            material3::ShapeScale::ExtraLarge.radius()
        );
        assert_eq!(cal_default.bg, Fill::Solid(roles.surface_container_high));
        assert_eq!(cal_default.cell_height, px(40.0));
        assert_eq!(
            cal_default.cell_radius,
            material3::ShapeScale::Full.radius()
        );
        assert_eq!(cal_default.cell_selected_bg, Fill::Solid(roles.primary));
        assert_eq!(cal_default.cell_selected_fg, roles.on_primary);
        assert_eq!(
            cal_default.cell_range_bg,
            Fill::Solid(roles.secondary_container)
        );

        let cal_plain = theme.calendar_style(CalendarSpec {
            variant: Some("plain"),
        });
        assert_eq!(cal_plain.width, px(296.0));
        let cal_compact = theme.calendar_style(CalendarSpec {
            variant: Some("compact"),
        });
        assert_eq!(cal_compact.width, px(288.0));
        assert_eq!(cal_compact.cell_height, px(36.0));

        for variant in ["default", "outlined", "filled", "subtle", "ghost"] {
            for size in [ControlSize::Sm, ControlSize::Md, ControlSize::Lg] {
                let st = theme.date_picker_style(
                    DatePickerSpec {
                        variant: Some(variant),
                        size,
                    },
                    DatePickerState::default(),
                );
                assert_eq!(st.popup_bg, Fill::Solid(roles.surface_container_high));
                assert_eq!(st.popup_radius, material3::ShapeScale::ExtraLarge.radius());
                assert!(!st.popup_shadows.is_empty());
            }
        }

        let trig_rest = theme.date_picker_style(
            DatePickerSpec {
                variant: Some("outlined"),
                size: ControlSize::Md,
            },
            DatePickerState::default(),
        );
        assert_eq!(trig_rest.height, px(48.0));
        assert_eq!(trig_rest.border_color, roles.outline);
        let trig_open = theme.date_picker_style(
            DatePickerSpec {
                variant: Some("outlined"),
                size: ControlSize::Md,
            },
            DatePickerState {
                open: true,
                ..DatePickerState::default()
            },
        );
        assert_eq!(trig_open.border_width, px(2.0));
        assert_eq!(trig_open.border_color, roles.primary);

        let year = theme.year_calendar_style(YearCalendarSpec {
            variant: Some("default"),
        });
        assert_eq!(year.card_bg, Fill::Solid(roles.surface_container));
        assert_eq!(year.card_radius, material3::ShapeScale::Large.radius());
    }

    // Verify open DatePicker popup updates live when switching from Material 3 to Unstyled.
    let mut ui = Ui::new();
    let june_2026 = YearMonth::new(2026, 6).unwrap();
    let state = CalendarState::new(&mut ui.context(), june_2026);
    let m3_theme = material3::Material3Theme::light();
    let m3_popup_bg = m3_theme.roles().surface_container_high;
    let unstyled_popup_bg = UnstyledTheme.palette().surface_raised;
    assert_ne!(m3_popup_bg, unstyled_popup_bg);

    let runtime = WidgetThemeRuntime::new(&mut ui.context(), m3_theme);
    runtime.set_reduced_motion(&mut ui.context(), true)?;
    let open = ui.context().signal(true);
    let view = ui.mount(component(move |_| {
        provide_widget_theme(
            runtime,
            div()
                .p(px(16.0))
                .child(DatePicker::new(state.clone()).open(open)),
        )
    }))?;
    let viewport = Size {
        width: px(420.0),
        height: px(540.0),
    };
    let present = |ui: &mut Ui| -> Result<solor::ViewFrame> {
        ui.flush()?;
        ui.layout(view, viewport)?;
        let pointer = ui.prepare_pointer_frame(view)?;
        ui.accept_pointer_frame(pointer)?;
        ui.record_frame(view)
    };

    let m3_frame = present(&mut ui)?;
    assert!(
        m3_frame.draws().iter().any(|d| matches!(
            d,
            Draw::Fill {
                fill: Fill::Solid(color),
                ..
            } if *color == m3_popup_bg
        )),
        "expected Material 3 surface_container_high popup fill"
    );

    runtime.set(&mut ui.context(), UnstyledTheme)?;
    let unstyled_frame = present(&mut ui)?;
    assert!(
        unstyled_frame.draws().iter().any(|d| matches!(
            d,
            Draw::Fill {
                fill: Fill::Solid(color),
                ..
            } if *color == unstyled_popup_bg
        )),
        "expected DatePicker popup to switch reactively when theme changes"
    );
    Ok(())
}

#[test]
fn material3_widget_theme_renders_all_flagship_widgets_and_switches_live() -> Result<()> {
    use solor::{Draw, Fill, Styled, component, div, layout::Size, px, rgb, text::TextInputState};
    use solor_widgets::{
        Button, Card, Checkbox, ListItem, SearchBar, Switch, TextInput, ThemeMode, WidgetTheme,
        WidgetThemeRuntime, provide_widget_theme,
    };

    let light = material3::Material3Theme::light();
    let dark_teal = material3::Material3Theme::new(
        SchemeOptions {
            seed: rgb(0x006a6a),
            ..SchemeOptions::default()
        },
        ThemeMode::Dark,
    );
    assert_eq!(light.name(), "material3");
    assert_eq!(light.mode(), ThemeMode::Light);
    assert_eq!(dark_teal.mode(), ThemeMode::Dark);
    assert_ne!(light.roles().primary, dark_teal.roles().primary);

    let light_primary = light.roles().primary;
    let dark_primary = dark_teal.roles().primary;
    let light_search_bg = light.roles().surface_container_high;
    let dark_search_bg = dark_teal.roles().surface_container_high;

    let mut ui = Ui::new();
    let runtime = WidgetThemeRuntime::new(&mut ui.context(), light);
    runtime.set_reduced_motion(&mut ui.context(), true)?;
    let checked = ui.context().signal(true);
    let switched = ui.context().signal(true);
    let query = ui.context().signal(TextInputState::new(""));
    let field = ui.context().signal(TextInputState::new("hello"));

    let view = ui.mount(component(move |_| {
        provide_widget_theme(
            runtime,
            div()
                .w(px(400.0))
                .p(px(12.0))
                .flex_col()
                .gap(px(8.0))
                .child(Button::new("Save").variant("filled"))
                .child(
                    Card::new()
                        .variant("elevated")
                        .title("Project")
                        .subtitle("Active"),
                )
                .child(ListItem::new("Workspace").selected(true))
                .child(Checkbox::new(checked).label("Notify"))
                .child(Switch::new(switched).label("Sync"))
                .child(TextInput::new(field).variant("outlined").label("Name"))
                .child(SearchBar::new(query).placeholder("Search")),
        )
    }))?;
    let viewport = Size {
        width: px(420.0),
        height: px(540.0),
    };
    let present = |ui: &mut Ui| -> Result<solor::ViewFrame> {
        ui.flush()?;
        ui.layout(view, viewport)?;
        let pointer = ui.prepare_pointer_frame(view)?;
        ui.accept_pointer_frame(pointer)?;
        ui.record_frame(view)
    };

    let light_frame = present(&mut ui)?;
    assert!(light_frame.draws().iter().any(|d| matches!(
        d,
        Draw::Fill { fill: Fill::Solid(c), .. } if *c == light_primary
    )));
    assert!(light_frame.draws().iter().any(|d| matches!(
        d,
        Draw::Fill { fill: Fill::Solid(c), .. } if *c == light_search_bg
    )));

    // Switch live to dark teal theme: mounted widgets re-paint with new roles without remounting.
    runtime.set(&mut ui.context(), dark_teal)?;
    let dark_frame = present(&mut ui)?;
    assert!(dark_frame.draws().iter().any(|d| matches!(
        d,
        Draw::Fill { fill: Fill::Solid(c), .. } if *c == dark_primary
    )));
    assert!(dark_frame.draws().iter().any(|d| matches!(
        d,
        Draw::Fill { fill: Fill::Solid(c), .. } if *c == dark_search_bg
    )));
    Ok(())
}

#[test]
fn material3_widget_theme_covers_m3b_overlay_specs_and_live_switching() -> Result<()> {
    use solor::{Draw, Fill, SharedString, Styled, component, div, layout::Size, px, rgb};
    use solor_widgets::{
        BottomSheet, BottomSheetSpec, ControlSize, Dialog, DialogSpec, DrawerSide, DrawerSpec,
        DropdownMenu, MenuItem, MenuItemState, MenuSpec, PopoverSpec, RippleMode, Select,
        SelectOption, SelectOptionState, SelectSpec, SelectTriggerState, ThemeMode, Toast,
        ToastHandle, ToastHost, ToastKind, ToastSpec, TooltipSpec, WidgetTheme, WidgetThemeRuntime,
        provide_widget_theme,
    };

    let light = material3::Material3Theme::light();
    let dark_med = material3::Material3Theme::new(
        SchemeOptions {
            seed: rgb(0x006a6a),
            contrast: 0.5,
            ..SchemeOptions::default()
        },
        ThemeMode::Dark,
    );
    let r = light.roles();

    // Verify official M3 Expressive specs on all M3b style methods.
    let tip = light.tooltip_style(TooltipSpec { variant: None });
    assert_eq!(tip.radius, material3::ShapeScale::ExtraSmall.radius());
    assert_eq!(tip.bg, Fill::Solid(r.inverse_surface));
    assert_eq!(tip.text_color, r.inverse_on_surface);

    let pop = light.popover_style(PopoverSpec {
        variant: None,
        size: ControlSize::Md,
    });
    assert_eq!(pop.radius, material3::ShapeScale::Medium.radius());
    assert_eq!(pop.bg, Fill::Solid(r.surface_container));
    assert!(!pop.shadows.is_empty());

    let menu = light.menu_style(MenuSpec {
        variant: None,
        size: ControlSize::Md,
    });
    assert_eq!(menu.radius, material3::ShapeScale::Medium.radius());
    assert_eq!(menu.bg, Fill::Solid(r.surface_container));
    let menu_sel = light.menu_item_style(
        MenuSpec {
            variant: None,
            size: ControlSize::Md,
        },
        MenuItemState {
            selected: true,
            ..Default::default()
        },
    );
    assert_eq!(menu_sel.bg, Fill::Solid(r.secondary_container));
    assert_eq!(menu_sel.fg, r.on_secondary_container);
    assert_eq!(menu_sel.feedback.ripple, Some(RippleMode::Bounded));

    let sel_trig = light.select_trigger_style(
        SelectSpec {
            variant: None,
            size: ControlSize::Md,
            full_width: false,
        },
        SelectTriggerState {
            open: true,
            ..Default::default()
        },
    );
    assert_eq!(sel_trig.border_width, px(2.0));
    assert_eq!(sel_trig.border_color, r.primary);

    // Medium/High contrast selected Select option description must remain legible against
    // secondary_container (derived from on_secondary_container, never on_surface_variant).
    let med_opt = dark_med.select_option_style(
        SelectSpec {
            variant: None,
            size: ControlSize::Md,
            full_width: false,
        },
        SelectOptionState {
            selected: true,
            ..Default::default()
        },
    );
    assert_eq!(
        med_opt.bg,
        Fill::Solid(dark_med.roles().secondary_container)
    );
    assert_eq!(med_opt.fg, dark_med.roles().on_secondary_container);
    assert_eq!(
        med_opt.description_fg.red,
        dark_med.roles().on_secondary_container.red
    );
    assert_eq!(med_opt.feedback.ripple, Some(RippleMode::Bounded));

    let dlg = light.dialog_style(DialogSpec {
        variant: None,
        size: ControlSize::Md,
    });
    assert_eq!(
        dlg.surface_radius,
        material3::ShapeScale::ExtraLarge.radius()
    );
    assert_eq!(dlg.surface_bg, Fill::Solid(r.surface_container_high));

    let drw = light.drawer_style(DrawerSpec {
        variant: None,
        size: ControlSize::Md,
        side: DrawerSide::Right,
    });
    assert_eq!(drw.surface_radius, material3::ShapeScale::Large.radius());
    assert_eq!(drw.surface_bg, Fill::Solid(r.surface_container_low));

    let sheet = light.bottom_sheet_style(BottomSheetSpec { variant: None });
    assert_eq!(sheet.top_radius, material3::ShapeScale::ExtraLarge.radius());
    assert_eq!(sheet.max_width, px(640.0));
    assert_eq!(sheet.handle_width, px(32.0));
    assert_eq!(sheet.handle_height, px(4.0));

    let toast = light.toast_style(ToastSpec {
        variant: None,
        kind: ToastKind::Info,
        size: ControlSize::Md,
    });
    assert_eq!(toast.radius, material3::ShapeScale::ExtraSmall.radius());
    assert_eq!(toast.bg, Fill::Solid(r.inverse_surface));
    assert_eq!(toast.message_fg, r.inverse_on_surface);

    // Mount live M3b overlays and verify live theme switching updates surface fills cleanly.
    let light_dialog_bg = light.roles().surface_container_high;
    let dark_dialog_bg = dark_med.roles().surface_container_high;
    let light_toast_bg = light.roles().inverse_surface;
    let dark_toast_bg = dark_med.roles().inverse_surface;

    let mut ui = Ui::new();
    let runtime = WidgetThemeRuntime::new(&mut ui.context(), light);
    runtime.set_reduced_motion(&mut ui.context(), true)?;
    let dlg_open = ui.context().signal(true);
    let sheet_open = ui.context().signal(false);
    let sel_val = ui.context().signal(Some(SharedString::from("a")));
    let toast_handle = ToastHandle::new(&mut ui.context());
    toast_handle.show(Toast::new("Saved workspace"), &mut ui.context())?;

    let view = ui.mount(component(move |_| {
        provide_widget_theme(
            runtime,
            div()
                .w(px(640.0))
                .h(px(480.0))
                .child(Select::new(
                    sel_val,
                    vec![
                        SelectOption::new("a", "Alpha").description("Primary option"),
                        SelectOption::new("b", "Beta"),
                    ],
                ))
                .child(DropdownMenu::new(
                    "Actions",
                    vec![MenuItem::action("Rename", |_| Ok(()))],
                ))
                .child(Dialog::new(dlg_open).title("Confirm"))
                .child(BottomSheet::new(sheet_open).title("Sheet"))
                .child(ToastHost::new(toast_handle.clone()).animated(false)),
        )
    }))?;
    let viewport = Size {
        width: px(640.0),
        height: px(480.0),
    };
    let present = |ui: &mut Ui| -> Result<solor::ViewFrame> {
        ui.flush()?;
        ui.layout(view, viewport)?;
        let pointer = ui.prepare_pointer_frame(view)?;
        ui.accept_pointer_frame(pointer)?;
        ui.record_frame(view)
    };
    fn has_fill(draws: &[Draw], target: solor::Rgba) -> bool {
        draws.iter().any(|d| match d {
            Draw::Fill {
                fill: Fill::Solid(c),
                ..
            } => *c == target,
            Draw::Group { draws, .. } => has_fill(draws, target),
            _ => false,
        })
    }

    let f_light = present(&mut ui)?;
    assert!(has_fill(f_light.draws(), light_dialog_bg));
    assert!(has_fill(f_light.draws(), light_toast_bg));

    runtime.set(&mut ui.context(), dark_med)?;
    let f_dark = present(&mut ui)?;
    assert!(has_fill(f_dark.draws(), dark_dialog_bg));
    assert!(has_fill(f_dark.draws(), dark_toast_bg));
    Ok(())
}

#[test]
fn material3_navigation_indicators_animate_horizontal_flip_without_invalid_size() -> Result<()> {
    use std::time::Duration;

    use solor::{Draw, SharedString, Styled, component, div, layout::Size, px};
    use solor_widgets::{
        BuiltinIcon, IconSource, NavigationBar, NavigationBarItem, NavigationRail,
        NavigationRailItem, Tab, Tabs, WidgetThemeRuntime, provide_widget_theme,
    };

    let mut ui = Ui::new();
    // Animations ENABLED (reduced_motion = false): reproduces the live gallery click path.
    let runtime = WidgetThemeRuntime::new(&mut ui.context(), material3::Material3Theme::dark());
    let nav = ui.context().signal("explore");
    let tab = ui.context().signal(SharedString::from("overview"));

    let view = ui.mount(component(move |_| {
        provide_widget_theme(
            runtime,
            div()
                .w(px(560.0))
                .h(px(360.0))
                .p(px(16.0))
                .flex_row()
                .gap(px(16.0))
                .child(NavigationRail::new(
                    nav,
                    [
                        NavigationRailItem::new("explore", "Explore")
                            .icon(IconSource::builtin(BuiltinIcon::Search)),
                        NavigationRailItem::new("media", "Media")
                            .icon(IconSource::builtin(BuiltinIcon::Calendar)),
                        NavigationRailItem::new("library", "Library")
                            .icon(IconSource::builtin(BuiltinIcon::Info)),
                    ],
                ))
                .child(
                    div()
                        .flex_col()
                        .flex_1()
                        .gap(px(16.0))
                        .child(Tabs::new(
                            [
                                Tab::new("overview", "Overview"),
                                Tab::new("activity", "Activity"),
                            ],
                            tab,
                        ))
                        .child(NavigationBar::new(
                            nav,
                            [
                                NavigationBarItem::new("explore", "Explore")
                                    .icon(IconSource::builtin(BuiltinIcon::Search)),
                                NavigationBarItem::new("media", "Media")
                                    .icon(IconSource::builtin(BuiltinIcon::Calendar)),
                                NavigationBarItem::new("library", "Library")
                                    .icon(IconSource::builtin(BuiltinIcon::Info)),
                            ],
                        )),
                ),
        )
    }))?;

    let viewport = Size {
        width: px(560.0),
        height: px(360.0),
    };
    let present = |ui: &mut Ui| -> Result<solor::ViewFrame> {
        ui.flush()?;
        ui.layout(view, viewport)?;
        let pointer = ui.prepare_pointer_frame(view)?;
        ui.accept_pointer_frame(pointer)?;
        ui.record_frame(view)
    };
    fn has_horizontal_scale_group(draws: &[Draw]) -> bool {
        draws.iter().any(|d| match d {
            Draw::Group {
                transform: Some(t),
                draws,
                ..
            } => {
                // Transform2D matrix [a, b, c, d, tx, ty]: scaleX != 1 while scaleY == 1.
                ((t.a - 1.0).abs() > 0.02 && (t.d - 1.0).abs() < 1e-3)
                    || has_horizontal_scale_group(draws)
            }
            Draw::Group { draws, .. } => has_horizontal_scale_group(draws),
            _ => false,
        })
    }

    let idle = present(&mut ui)?;
    assert!(
        !idle.requests_animation_frame(),
        "settled navigation indicators must not request idle frames"
    );

    // Switch destination & tab live (same transition as clicking in solor-gallery).
    ui.context().set(nav, "media")?;
    ui.context().set(tab, SharedString::from("activity"))?;
    let _ = present(&mut ui)?;

    let mut saw_mid_flip = false;
    let mut final_active = true;
    for step in 0..45 {
        ui.dispatch_frame(view, Duration::from_millis(step * 16))?;
        let frame = present(&mut ui)?;
        if step > 0 && step < 12 && has_horizontal_scale_group(frame.draws()) {
            saw_mid_flip = true;
        }
        final_active = frame.requests_animation_frame();
    }
    assert!(
        saw_mid_flip,
        "expected active indicators to animate horizontal scaleX unfold/fold mid-transition"
    );
    assert!(
        !final_active,
        "active indicator animations must stop requesting frames after settling"
    );
    Ok(())
}

#[test]
fn material3_m3d_structural_widgets_use_expressive_roles_and_switch_live() -> Result<()> {
    use solor::{Draw, Fill, Styled, component, div, layout::Size, px};
    use solor_widgets::{
        Accordion, AccordionItem, Avatar, AvatarGroup, Breadcrumb, BreadcrumbItem, Disclosure,
        EmptyState, Pagination, ScrollArea, Skeleton, SplitPane, TitleBar, TitleBarPlatform,
        TitleBarWindowControls, WidgetThemeRuntime, ZoomState, ZoomView, provide_widget_theme,
    };

    let mut ui = Ui::new();
    let light = Material3Theme::light();
    let dark = Material3Theme::dark();
    let light_primary = light.roles().primary;
    let light_secondary_container = light.roles().secondary_container;
    let light_surface_container = light.roles().surface_container;
    let dark_primary = dark.roles().primary;
    let dark_secondary_container = dark.roles().secondary_container;
    let dark_surface_container = dark.roles().surface_container;
    assert_ne!(light_surface_container, dark_surface_container);

    let runtime = WidgetThemeRuntime::new(&mut ui.context(), light);
    runtime.set_reduced_motion(&mut ui.context(), true)?;
    let zoom_state = ZoomState::new(
        &mut ui.context(),
        Size {
            width: px(400.0),
            height: px(240.0),
        },
    )?;

    let view = ui.mount(component(move |_| {
        provide_widget_theme(
            runtime,
            div()
                .w(px(880.0))
                .p(px(16.0))
                .flex_col()
                .gap(px(12.0))
                .child(
                    TitleBar::new()
                        .platform(TitleBarPlatform::Linux)
                        .window_controls(TitleBarWindowControls::Always)
                        .title("Material 3 Studio"),
                )
                .child(Breadcrumb::new([
                    BreadcrumbItem::new("home", "Home"),
                    BreadcrumbItem::new("design", "Design"),
                    BreadcrumbItem::new("tokens", "Tokens").current(true),
                ]))
                .child(
                    AvatarGroup::new([
                        Avatar::from_name("Ada Lovelace"),
                        Avatar::from_name("Grace Hopper").variant("primary"),
                        Avatar::from_name("Alan Turing"),
                    ])
                    .max_visible(2),
                )
                .child(Skeleton::text(2))
                .child(
                    EmptyState::new("Nothing scheduled")
                        .description("Add an event to populate this view.")
                        .variant("card"),
                )
                .child(
                    Disclosure::new("Appearance", div().child("M3 Expressive surface"))
                        .variant("card")
                        .default_open(true),
                )
                .child(
                    Accordion::new([
                        AccordionItem::new("a", "Color Roles", div().child("HCT tonal palettes")),
                        AccordionItem::new(
                            "b",
                            "Shape Scale",
                            div().child("16dp Large containers"),
                        ),
                    ])
                    .variant("card")
                    .default_expanded(["a"]),
                )
                .child(Pagination::new(12).default_page(4).show_edges(true))
                .child(
                    ScrollArea::new(div().h(px(200.0)).child("Scrollable"))
                        .h(px(72.0))
                        .w(px(300.0)),
                )
                .child(
                    div().w(px(360.0)).h(px(72.0)).child(
                        SplitPane::horizontal(div().child("Left"), div().child("Right"))
                            .variant("grip"),
                    ),
                )
                .child(
                    div()
                        .w(px(240.0))
                        .h(px(120.0))
                        .child(ZoomView::new(zoom_state.clone(), div().w_full().h_full())),
                ),
        )
    }))?;

    let viewport = Size {
        width: px(880.0),
        height: px(1200.0),
    };
    let present = |ui: &mut Ui| -> Result<solor::ViewFrame> {
        ui.flush()?;
        ui.layout(view, viewport)?;
        ui.record_frame(view)
    };
    fn has_fill(draws: &[Draw], target: solor::Rgba) -> bool {
        draws.iter().any(|d| match d {
            Draw::Fill {
                fill: Fill::Solid(c),
                ..
            } => *c == target,
            Draw::Group { draws, .. } => has_fill(draws, target),
            _ => false,
        })
    }

    let f_light = present(&mut ui)?;
    assert!(has_fill(f_light.draws(), light_primary));
    assert!(has_fill(f_light.draws(), light_secondary_container));
    assert!(has_fill(f_light.draws(), light_surface_container));

    runtime.set(&mut ui.context(), dark)?;
    let f_dark = present(&mut ui)?;
    assert!(has_fill(f_dark.draws(), dark_primary));
    assert!(has_fill(f_dark.draws(), dark_secondary_container));
    assert!(has_fill(f_dark.draws(), dark_surface_container));
    Ok(())
}

#[test]
fn material3_theme_renders_m3e_data_widgets_and_switches_live() -> Result<()> {
    use solor::{Draw, Fill, SharedString, Styled, component, div, layout::Size, px, rgb};
    use solor_widgets::{
        AlphaSlider, ColorPicker, ColorPickerState, ColorPickerTrigger, Combobox, ComboboxOption,
        CommandItem, CommandPalette, NumberInput, ReorderState, ReorderableList, TabItem, TabStrip,
        Table, TableColumn, TableRow, TagsInput, TagsInputState, TreeNode, TreeView,
        WidgetThemeRuntime, provide_widget_theme,
    };

    let mut ui = Ui::new();
    let light = Material3Theme::light();
    let dark = Material3Theme::dark();
    let light_secondary_container = light.roles().secondary_container;
    let light_surface_container = light.roles().surface_container;
    let light_surface_container_high = light.roles().surface_container_high;
    let dark_secondary_container = dark.roles().secondary_container;
    let dark_surface_container = dark.roles().surface_container;
    let dark_surface_container_high = dark.roles().surface_container_high;
    assert_ne!(light_surface_container, dark_surface_container);

    let runtime = WidgetThemeRuntime::new(&mut ui.context(), light);
    runtime.set_reduced_motion(&mut ui.context(), true)?;

    let color_state = ColorPickerState::new(&mut ui.context(), rgb(0x6750a4));
    let tags_state = TagsInputState::new(&mut ui.context());
    let _ = tags_state.set_tags(&mut ui.context(), ["material3", "expressive"])?;
    let reorder_state = ReorderState::new(&mut ui.context());
    let reorder_items = ui.context().signal(vec![
        SharedString::from("Layer 1"),
        SharedString::from("Layer 2"),
    ]);
    let tabs = ui.context().signal(vec![
        TabItem::new("tokens", "Tokens"),
        TabItem::new("components", "Components"),
    ]);

    let view = ui.mount(component(move |_| {
        provide_widget_theme(
            runtime,
            div()
                .w(px(960.0))
                .p(px(16.0))
                .flex_col()
                .gap(px(12.0))
                .child(TabStrip::new(tabs))
                .child(
                    NumberInput::new()
                        .variant("filled")
                        .default_value(24.0)
                        .prefix("Pad")
                        .suffix("dp"),
                )
                .child(Combobox::new(
                    Some("tonal"),
                    vec![ComboboxOption::new("tonal", "Tonal Spot")],
                ))
                .child(CommandPalette::inline(vec![
                    CommandItem::new("theme", "Switch Theme"),
                    CommandItem::new("contrast", "Toggle Contrast"),
                ]))
                .child(ColorPickerTrigger::from_state(color_state))
                .child(ColorPicker::new(color_state))
                .child(AlphaSlider::new(color_state))
                .child(TagsInput::new(tags_state.clone()))
                .child(
                    ReorderableList::new(reorder_state.clone(), reorder_items, |id, _| {
                        div().h(px(36.0)).px(px(10.0)).child(id.clone())
                    })
                    .h(px(100.0)),
                )
                .child(
                    Table::new(
                        [
                            TableColumn::new("role", "Role").width(px(180.0)),
                            TableColumn::new("tone", "Tone").width(px(100.0)),
                        ],
                        [
                            TableRow::new("r1", ["primary", "40"]),
                            TableRow::new("r2", ["secondaryContainer", "90"]),
                        ],
                    )
                    .default_selected(["r1"])
                    .checkable(true)
                    .h(px(120.0)),
                )
                .child(
                    TreeView::new(vec![
                        TreeNode::new("m3", "Material 3")
                            .children([TreeNode::new("shape", "ShapeScale")]),
                    ])
                    .default_expand_all(true)
                    .selected("m3")
                    .h(px(120.0)),
                ),
        )
    }))?;

    let viewport = Size {
        width: px(960.0),
        height: px(1600.0),
    };
    let present = |ui: &mut Ui| -> Result<solor::ViewFrame> {
        for _ in 0..2 {
            ui.flush()?;
            ui.layout(view, viewport)?;
        }
        ui.record_frame(view)
    };
    fn has_fill(draws: &[Draw], target: solor::Rgba) -> bool {
        draws.iter().any(|d| match d {
            Draw::Fill {
                fill: Fill::Solid(c),
                ..
            } => *c == target,
            Draw::Group { draws, .. } => has_fill(draws, target),
            _ => false,
        })
    }

    let f_light = present(&mut ui)?;
    assert!(has_fill(f_light.draws(), light_secondary_container));
    assert!(has_fill(f_light.draws(), light_surface_container));
    assert!(has_fill(f_light.draws(), light_surface_container_high));

    runtime.set(&mut ui.context(), dark)?;
    let f_dark = present(&mut ui)?;
    assert!(has_fill(f_dark.draws(), dark_secondary_container));
    assert!(has_fill(f_dark.draws(), dark_surface_container));
    assert!(has_fill(f_dark.draws(), dark_surface_container_high));
    Ok(())
}
