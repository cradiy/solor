//! Integration tests for [`Slider`] and [`Progress`] widgets.
use std::time::Duration;

use anyhow::Result;
use solor::{
    Draw, NodeId, Styled, Ui, ViewId, component, div,
    keyboard::{Key, KeyEvent, KeyState, Modifiers},
    layout::Size,
    platform::SurfaceRect,
    pointer::{
        PointerButton::Primary,
        PointerId,
        PointerInput::{Down, Move, Up},
        PointerKind, PointerSample,
    },
    px,
    semantics::{Role, SemanticAction},
    style::BoxShadow,
};
use solor_neutral::NeutralTheme;
use solor_widgets::{
    ControlSize, Progress, ProgressShape, ProgressSpec, ProgressState, Slider, SliderRange,
    SliderSpec, SliderState, SliderStyle, ThemeMode, UnstyledTheme, WidgetTheme,
    WidgetThemeRuntime, provide_widget_theme,
};

fn mouse_sample(id: u64, x: f32, y: f32) -> PointerSample {
    PointerSample {
        id: PointerId(id),
        kind: PointerKind::Mouse,
        position: solor::layout::Origin { x: px(x), y: px(y) },
        modifiers: Modifiers::default(),
    }
}

fn key_event(key: Key, state: KeyState) -> KeyEvent {
    KeyEvent {
        state,
        repeat: false,
        key,
        modifiers: Modifiers::default(),
    }
}

fn accept(ui: &mut Ui, view: ViewId, width: f32, height: f32) -> Result<bool> {
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(width),
            height: px(height),
        },
    )?;
    let frame = ui.record_frame(view)?;
    let wants_anim = frame.requests_animation_frame();
    ui.accept_pointer_frame(frame.into_pointer_frame())?;
    Ok(wants_anim)
}

fn find_nodes_by_role(ui: &Ui, view: ViewId, role: Role) -> Result<Vec<NodeId>> {
    let tree = ui.semantic_tree(view)?;
    let mut out = Vec::new();
    let mut stack = vec![ui.root(view)?];
    while let Some(node) = stack.pop() {
        if let Some(sem) = tree.get(node)
            && sem.role == role
        {
            out.push(node);
        }
        let children: Vec<NodeId> = ui.children(view, node)?.collect();
        stack.extend(children.into_iter().rev());
    }
    Ok(out)
}

fn view_rect(ui: &Ui, view: ViewId, target: NodeId) -> Result<SurfaceRect> {
    let mut stack = vec![(ui.root(view)?, px(0.0), px(0.0))];
    while let Some((node, ox, oy)) = stack.pop() {
        let geom = ui.geometry(view, node).expect("laid-out node geometry");
        let abs_x = ox + geom.origin.x;
        let abs_y = oy + geom.origin.y;
        if node == target {
            return Ok(SurfaceRect {
                origin: solor::layout::Origin { x: abs_x, y: abs_y },
                size: geom.metrics.size,
            });
        }
        let children: Vec<NodeId> = ui.children(view, node)?.collect();
        for child in children.into_iter().rev() {
            stack.push((child, abs_x, abs_y));
        }
    }
    anyhow::bail!("node {target:?} not found in view tree")
}

fn paint_subtree(ui: &Ui, view: ViewId, root: NodeId, draws: &mut Vec<solor::Draw>) -> Result<()> {
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        ui.paint(view, node, draws)?;
        let children: Vec<NodeId> = ui.children(view, node)?.collect();
        stack.extend(children.into_iter().rev());
    }
    Ok(())
}

#[test]
fn slider_range_validation_snapping_and_bounds() {
    assert!(SliderRange::new(10.0, 10.0, Some(1.0)).is_err());
    assert!(SliderRange::new(20.0, 10.0, Some(1.0)).is_err());
    assert!(SliderRange::new(f64::NAN, 10.0, Some(1.0)).is_err());
    assert!(SliderRange::new(0.0, 10.0, Some(0.0)).is_err());
    assert!(SliderRange::new(0.0, 10.0, Some(-1.0)).is_err());
    assert!(SliderRange::new(0.0, 1e16, Some(1e-6)).is_err());

    let stepped = SliderRange::new(10.0, 30.0, Some(5.0)).expect("valid stepped range");
    assert_eq!(stepped.snap(f64::NAN), 10.0);
    assert_eq!(stepped.snap(2.0), 10.0);
    assert_eq!(stepped.snap(99.0), 30.0);
    assert_eq!(stepped.snap(17.4), 15.0);
    assert_eq!(stepped.snap(17.6), 20.0);
    assert!((stepped.fraction(20.0) - 0.5).abs() < 1e-6);
    assert_eq!(stepped.value_at(0.5), 20.0);
    assert_eq!(stepped.increment(), 5.0);

    let continuous = SliderRange::new(0.0, 50.0, None).expect("continuous range");
    assert_eq!(continuous.snap(12.34), 12.34);
    assert!((continuous.increment() - 0.5).abs() < 1e-9);
}

#[test]
fn slider_pointer_jump_drag_keyboard_semantic_and_disabled() -> Result<()> {
    let mut ui = Ui::new();
    let value = ui.context().signal(20.0_f64);
    let disabled = ui.context().signal(false);
    let range = SliderRange::new(0.0, 100.0, Some(5.0))?;

    let view = ui.mount(component(move |_| {
        div().w(px(340.0)).h(px(120.0)).p(px(12.0)).child(
            Slider::new(value)
                .range(range)
                .large_step(20.0)
                .accessible_label("Brightness")
                .disabled(disabled)
                .transition_duration(Duration::ZERO)
                .on_change(move |next, cx| cx.set(value, next)),
        )
    }))?;

    accept(&mut ui, view, 340.0, 120.0)?;
    let slider = find_nodes_by_role(&ui, view, Role::Slider)?[0];
    let sem = ui.semantic_tree(view)?;
    let node_sem = sem.get(slider).expect("slider semantics");
    assert_eq!(node_sem.label.as_deref(), Some("Brightness"));
    assert_eq!(node_sem.numeric_value, Some(20.0));
    assert_eq!(node_sem.min_value, Some(0.0));
    assert_eq!(node_sem.max_value, Some(100.0));

    let rect = view_rect(&ui, view, slider)?;
    let cy = rect.origin.y.get() + rect.size.height.get() * 0.5;
    let center_x = rect.origin.x.get() + rect.size.width.get() * 0.5;

    // Click center of track jumps to ~50.
    ui.dispatch_pointer(view, Down(mouse_sample(1, center_x, cy), Primary))?;
    accept(&mut ui, view, 340.0, 120.0)?;
    assert_eq!(*ui.context().read(value)?, 50.0);

    // Drag right while holding thumb updates value monotonically toward 100.
    ui.dispatch_pointer(
        view,
        Move(mouse_sample(
            1,
            rect.origin.x.get() + rect.size.width.get() * 0.85,
            cy,
        )),
    )?;
    ui.dispatch_pointer(
        view,
        Up(
            mouse_sample(1, rect.origin.x.get() + rect.size.width.get() * 0.85, cy),
            Primary,
        ),
    )?;
    accept(&mut ui, view, 340.0, 120.0)?;
    let dragged = *ui.context().read(value)?;
    assert!((80.0..=95.0).contains(&dragged), "got {dragged}");

    // Keyboard stepping: Home -> 0, ArrowRight -> 5, PageUp -> 25, End -> 100, ArrowLeft -> 95.
    ui.focus(view, slider)?;
    accept(&mut ui, view, 340.0, 120.0)?;
    ui.dispatch_key(view, &key_event(Key::Home, KeyState::Down))?;
    accept(&mut ui, view, 340.0, 120.0)?;
    assert_eq!(*ui.context().read(value)?, 0.0);

    ui.dispatch_key(view, &key_event(Key::ArrowRight, KeyState::Down))?;
    accept(&mut ui, view, 340.0, 120.0)?;
    assert_eq!(*ui.context().read(value)?, 5.0);

    ui.dispatch_key(view, &key_event(Key::PageUp, KeyState::Down))?;
    accept(&mut ui, view, 340.0, 120.0)?;
    assert_eq!(*ui.context().read(value)?, 25.0);

    ui.dispatch_key(view, &key_event(Key::End, KeyState::Down))?;
    accept(&mut ui, view, 340.0, 120.0)?;
    assert_eq!(*ui.context().read(value)?, 100.0);

    ui.dispatch_key(view, &key_event(Key::ArrowLeft, KeyState::Down))?;
    accept(&mut ui, view, 340.0, 120.0)?;
    assert_eq!(*ui.context().read(value)?, 95.0);

    // Semantic actions work and snap to step/bounds.
    assert!(ui.dispatch_semantic_action(view, slider, SemanticAction::Decrement)?);
    accept(&mut ui, view, 340.0, 120.0)?;
    assert_eq!(*ui.context().read(value)?, 90.0);

    assert!(ui.dispatch_semantic_action(view, slider, SemanticAction::SetNumericValue(42.0))?);
    accept(&mut ui, view, 340.0, 120.0)?;
    assert_eq!(*ui.context().read(value)?, 40.0);

    // Paint draws track, fill, focus ring, and thumb without errors.
    let mut draws = Vec::new();
    paint_subtree(&ui, view, slider, &mut draws)?;
    assert!(draws.len() >= 3);

    // Disabled suppresses all input.
    ui.context().set(disabled, true)?;
    accept(&mut ui, view, 340.0, 120.0)?;
    ui.dispatch_pointer(
        view,
        Down(mouse_sample(2, rect.origin.x.get() + 12.0, cy), Primary),
    )?;
    ui.dispatch_pointer(
        view,
        Up(mouse_sample(2, rect.origin.x.get() + 12.0, cy), Primary),
    )?;
    ui.dispatch_key(view, &key_event(Key::Home, KeyState::Down))?;
    assert!(!ui.dispatch_semantic_action(view, slider, SemanticAction::Increment)?);
    accept(&mut ui, view, 340.0, 120.0)?;
    assert_eq!(*ui.context().read(value)?, 40.0);

    Ok(())
}

#[test]
fn progress_bar_and_ring_determinate_indeterminate_variants_and_paint() -> Result<()> {
    let mut ui = Ui::new();
    let value = ui.context().signal(Some(1.4_f32));
    let runtime_sig = ui.context().signal(None::<WidgetThemeRuntime>);

    let view = ui.mount(component(move |cx| {
        let runtime = WidgetThemeRuntime::new(cx, UnstyledTheme);
        let _ = cx.set(runtime_sig, Some(runtime));

        provide_widget_theme(
            runtime,
            div()
                .w(px(360.0))
                .h(px(220.0))
                .flex()
                .flex_col()
                .gap(px(16.0))
                .child(
                    Progress::new(value)
                        .show_value(true)
                        .variant("success")
                        .accessible_label("Upload"),
                )
                .child(
                    Progress::new(0.45_f32)
                        .shape(ProgressShape::Ring)
                        .show_value(true)
                        .accessible_label("Sync ring"),
                ),
        )
    }))?;

    let wants_anim = accept(&mut ui, view, 360.0, 220.0)?;
    assert!(!wants_anim);
    let bars = find_nodes_by_role(&ui, view, Role::ProgressBar)?;
    assert_eq!(bars.len(), 2);

    let tree = ui.semantic_tree(view)?;
    let bar_sem = tree.get(bars[0]).expect("bar semantics");
    assert_eq!(bar_sem.label.as_deref(), Some("Upload"));
    assert_eq!(bar_sem.value.as_deref(), Some("100%"));
    assert_eq!(bar_sem.numeric_value, None);

    let ring_sem = tree.get(bars[1]).expect("ring semantics");
    assert_eq!(ring_sem.label.as_deref(), Some("Sync ring"));
    assert_eq!(ring_sem.value.as_deref(), Some("45%"));
    assert_eq!(ring_sem.numeric_value, Some(f64::from(0.45_f32)));

    // Switch first progress to indeterminate: requests animation frame & hides percentage text.
    ui.context().set(value, None)?;
    let wants_anim = accept(&mut ui, view, 360.0, 220.0)?;
    assert!(wants_anim);
    assert_eq!(
        ui.semantic_tree(view)?
            .get(bars[0])
            .and_then(|s| s.value.as_deref()),
        Some("")
    );

    // Frame dispatch advances indeterminate phase smoothly and both Bar and Ring paint non-empty draws.
    ui.dispatch_frame(view, Duration::from_millis(250))?;
    let mut bar_draws = Vec::new();
    paint_subtree(&ui, view, bars[0], &mut bar_draws)?;
    assert!(!bar_draws.is_empty());

    let mut ring_draws = Vec::new();
    paint_subtree(&ui, view, bars[1], &mut ring_draws)?;
    assert!(!ring_draws.is_empty());

    // Reduced motion stops indeterminate frame requests.
    let runtime = ui.context().read(runtime_sig)?.expect("runtime");
    {
        let mut cx = ui.context();
        runtime.set_reduced_motion(&mut cx, true)?;
    }
    let wants_anim = accept(&mut ui, view, 360.0, 220.0)?;
    assert!(!wants_anim);

    Ok(())
}

#[test]
fn range_recipes_validate_parts_variants_and_sizes() -> Result<()> {
    for theme in [NeutralTheme::light(), NeutralTheme::dark()] {
        let slider_style = theme.slider_style(
            SliderSpec {
                variant: None,
                size: ControlSize::Md,
                wavy: false,
            },
            SliderState::default(),
        );
        assert!(slider_style.track_height.get() > 0.0);
        let progress_style = theme.progress_style(
            ProgressSpec {
                variant: Some("warning"),
                size: ControlSize::Md,
                shape: ProgressShape::Bar,
            },
            ProgressState::default(),
        );
        assert!(progress_style.thickness.get() > 0.0);
    }

    let _sl = Slider::new(50.0).invalid(true).style_with(|s, _| {
        s.track_height = px(8.0);
        s.track_radius = px(4.0);
        s.thumb_width = px(22.0);
        s.thumb_height = px(22.0);
    });

    let _pr = Progress::new(0.5).variant("warning").style_with(|s, _| {
        s.thickness = px(8.0);
        s.label_weight = 600;
    });

    let mut ui = Ui::new();
    let view = ui.mount(component(|_| {
        div()
            .w(px(400.0))
            .h(px(260.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(Slider::new(50.0).size(ControlSize::Sm))
            .child(Slider::new(50.0).size(ControlSize::Lg))
            .child(
                Progress::new(0.5)
                    .shape(ProgressShape::Ring)
                    .size(ControlSize::Sm),
            )
            .child(
                Progress::new(0.5)
                    .shape(ProgressShape::Ring)
                    .size(ControlSize::Lg),
            )
    }))?;

    accept(&mut ui, view, 400.0, 260.0)?;
    let sliders = find_nodes_by_role(&ui, view, Role::Slider)?;
    let sl_sm = view_rect(&ui, view, sliders[0])?;
    let sl_lg = view_rect(&ui, view, sliders[1])?;
    assert!(sl_lg.size.height > sl_sm.size.height);

    let rings = find_nodes_by_role(&ui, view, Role::ProgressBar)?;
    let r_sm = view_rect(&ui, view, rings[0])?;
    let r_lg = view_rect(&ui, view, rings[1])?;
    assert!(r_lg.size.width > r_sm.size.width);
    assert!(r_lg.size.height > r_sm.size.height);

    Ok(())
}

fn collect_shadows(draws: &[Draw], out: &mut Vec<BoxShadow<solor::Pixels>>) {
    for draw in draws {
        match draw {
            Draw::Shadow { shadow, .. } => out.push(*shadow),
            Draw::Group { draws, .. } => collect_shadows(draws, out),
            _ => {}
        }
    }
}

#[test]
fn slider_thumb_paints_theme_aware_shadows_and_clears_when_disabled() -> Result<()> {
    struct ShadowSliderTheme(ThemeMode);
    impl WidgetTheme for ShadowSliderTheme {
        fn mode(&self) -> ThemeMode {
            self.0
        }
        fn slider_style(&self, spec: SliderSpec<'_>, state: SliderState) -> SliderStyle {
            let mut style = SliderStyle::unstyled(spec, state);
            if !state.disabled {
                let alpha = if self.0.is_dark() { 96 } else { 36 };
                style.thumb_shadows = std::rc::Rc::from([BoxShadow::new(
                    px(0.0),
                    px(1.0),
                    solor::Rgba::new(0, 0, 0, alpha),
                )
                .blur(px(3.0))]);
            }
            style
        }
    }

    let mut ui = Ui::new();
    let disabled = ui.context().signal(false);
    let runtime_sig = ui.context().signal(None::<WidgetThemeRuntime>);

    let view = ui.mount(component(move |cx| {
        let runtime = WidgetThemeRuntime::new(cx, ShadowSliderTheme(ThemeMode::Light));
        let _ = cx.set(runtime_sig, Some(runtime));

        provide_widget_theme(
            runtime,
            div().w(px(340.0)).h(px(100.0)).p(px(12.0)).child(
                Slider::new(50.0)
                    .disabled(disabled)
                    .transition_duration(Duration::ZERO),
            ),
        )
    }))?;

    accept(&mut ui, view, 340.0, 100.0)?;
    let slider = find_nodes_by_role(&ui, view, Role::Slider)?[0];

    let mut light_draws = Vec::new();
    paint_subtree(&ui, view, slider, &mut light_draws)?;
    let mut light_shadows = Vec::new();
    collect_shadows(&light_draws, &mut light_shadows);
    assert!(
        !light_shadows.is_empty(),
        "enabled slider thumb should paint shadows in light mode"
    );

    let runtime = ui.context().read(runtime_sig)?.expect("runtime");
    {
        let mut cx = ui.context();
        runtime.set(&mut cx, ShadowSliderTheme(ThemeMode::Dark))?;
    }
    accept(&mut ui, view, 340.0, 100.0)?;
    let mut dark_draws = Vec::new();
    paint_subtree(&ui, view, slider, &mut dark_draws)?;
    let mut dark_shadows = Vec::new();
    collect_shadows(&dark_draws, &mut dark_shadows);
    assert_eq!(dark_shadows.len(), light_shadows.len());
    assert!(dark_shadows[0].color.alpha > light_shadows[0].color.alpha);

    ui.context().set(disabled, true)?;
    accept(&mut ui, view, 340.0, 100.0)?;
    let mut disabled_draws = Vec::new();
    paint_subtree(&ui, view, slider, &mut disabled_draws)?;
    let mut disabled_shadows = Vec::new();
    collect_shadows(&disabled_draws, &mut disabled_shadows);
    assert!(
        disabled_shadows.is_empty(),
        "disabled slider thumb should not paint shadows"
    );

    Ok(())
}
