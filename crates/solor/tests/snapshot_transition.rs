//! Snapshot transition recording, commit, and descendant transition snap tests.
use std::time::Duration;

use anyhow::Result;
use solor::{
    Draw, Fill, LayerShader, SnapshotTransition, SnapshotTransitionSpec, Styled, Transition,
    TransitionProperty, Ui, component, div, layout::Size, px, rgb, snapshot_transition,
};

const DUMMY_WGSL: &str = r#"
fn compose(uv: vec2f, params: vec4f, size: vec2f) -> vec4f {
    return mix(sample_first(uv), sample_second(uv), params.x);
}
"#;

fn linear(t: f32) -> f32 {
    t
}

fn find_solid_fills(draws: &[Draw], out: &mut Vec<solor::Rgba>) {
    for draw in draws {
        match draw {
            Draw::Fill {
                fill: Fill::Solid(c),
                ..
            } => out.push(*c),
            Draw::Group { draws, .. } => find_solid_fills(draws, out),
            Draw::LayerPair { inputs, .. } => {
                find_solid_fills(&inputs[0], out);
                find_solid_fills(&inputs[1], out);
            }
            _ => {}
        }
    }
}

#[test]
fn idle_snapshot_transition_emits_no_layer_pair_overhead() -> Result<()> {
    let mut ui = Ui::new();
    let ctrl_slot = ui.context().signal(None::<SnapshotTransition>);
    let view = ui.mount(component(move |cx| {
        let ctrl = SnapshotTransition::new(cx);
        let _ = cx.set(ctrl_slot, Some(ctrl.clone()));
        snapshot_transition(ctrl, div().w_full().h_full().bg(rgb(0x112233)))
    }))?;

    let size = Size {
        width: px(200.0),
        height: px(120.0),
    };
    ui.flush()?;
    ui.layout(view, size)?;
    let frame = ui.record_frame(view)?;
    assert!(!frame.requests_animation_frame());
    assert!(
        !frame
            .draws()
            .iter()
            .any(|d| matches!(d, Draw::LayerPair { .. })),
        "idle snapshot_transition must not emit Draw::LayerPair"
    );
    Ok(())
}

#[test]
fn snapshot_transition_captures_old_commits_new_snaps_descendant_transitions_and_advances()
-> Result<()> {
    let mut ui = Ui::new();
    let color_sig = ui.context().signal(rgb(0x0000ff));
    let ctrl_slot = ui.context().signal(None::<SnapshotTransition>);

    let view = ui.mount(component(move |cx| {
        let ctrl = SnapshotTransition::new(cx);
        let _ = cx.set(ctrl_slot, Some(ctrl.clone()));
        snapshot_transition(
            ctrl,
            div().w_full().h_full().bg(color_sig).transition(
                TransitionProperty::BackgroundColor,
                Transition::new(Duration::from_millis(500)),
            ),
        )
    }))?;

    let size = Size {
        width: px(200.0),
        height: px(120.0),
    };
    ui.flush()?;
    ui.layout(view, size)?;
    let f_init = ui.record_frame(view)?;
    ui.accept_pointer_frame(f_init.into_pointer_frame())?;

    let ctrl = ui.context().read(ctrl_slot)?.clone().expect("controller");
    {
        let mut cx = ui.context();
        ctrl.start(
            &mut cx,
            SnapshotTransitionSpec::new(LayerShader::new(DUMMY_WGSL), Duration::from_millis(300))
                .easing(linear)
                .origin(0.25, 0.75)
                .extra(0.08),
            move |cx| cx.set(color_sig, rgb(0xff0000)),
        )?;
    }

    // Flush performs capture -> commit -> descendant transition snap in one boundary.
    ui.flush()?;
    ui.layout(view, size)?;
    let frame0 = ui.record_frame(view)?;
    assert!(frame0.requests_animation_frame());
    let (key0, params0, old_fills, new_fills) = match frame0.draws() {
        [
            Draw::LayerPair {
                snapshot_key,
                params,
                inputs,
                ..
            },
        ] => {
            let mut old_f = Vec::new();
            let mut new_f = Vec::new();
            find_solid_fills(&inputs[0], &mut old_f);
            find_solid_fills(&inputs[1], &mut new_f);
            (*snapshot_key, *params, old_f, new_f)
        }
        other => panic!("expected single Draw::LayerPair, got {other:?}"),
    };
    assert!(key0.is_some());
    assert_eq!(params0, [0.0, 0.25, 0.75, 0.08]);
    assert_eq!(old_fills, vec![rgb(0x0000ff)]);
    // Descendant 500ms BackgroundColor transition must have snapped directly to red!
    assert_eq!(new_fills, vec![rgb(0xff0000)]);
    ui.accept_pointer_frame(frame0.into_pointer_frame())?;

    // First frame tick anchors start_time at t=0.
    ui.dispatch_frame(view, Duration::ZERO)?;
    ui.flush()?;
    // Halfway tick at 150ms -> progress = 0.5 with identical snapshot key.
    ui.dispatch_frame(view, Duration::from_millis(150))?;
    ui.flush()?;
    ui.layout(view, size)?;
    let frame_mid = ui.record_frame(view)?;
    assert!(frame_mid.requests_animation_frame());
    match frame_mid.draws() {
        [
            Draw::LayerPair {
                snapshot_key,
                params,
                ..
            },
        ] => {
            assert_eq!(*snapshot_key, key0);
            assert!(
                (params[0] - 0.5).abs() < 1e-4,
                "expected 0.5, got {}",
                params[0]
            );
        }
        other => panic!("expected Draw::LayerPair at midpoint, got {other:?}"),
    }

    // Completion tick at 300ms -> returns to Idle with zero LayerPair overhead.
    ui.dispatch_frame(view, Duration::from_millis(300))?;
    ui.flush()?;
    ui.layout(view, size)?;
    let frame_done = ui.record_frame(view)?;
    assert!(!frame_done.requests_animation_frame());
    assert!(!ctrl.is_active());
    assert!(
        !frame_done
            .draws()
            .iter()
            .any(|d| matches!(d, Draw::LayerPair { .. })),
        "completed transition must return to direct rendering"
    );
    let mut final_fills = Vec::new();
    find_solid_fills(frame_done.draws(), &mut final_fills);
    assert_eq!(final_fills, vec![rgb(0xff0000)]);

    Ok(())
}

#[test]
fn zero_duration_and_reentrant_start_stay_bounded_and_clean() -> Result<()> {
    let mut ui = Ui::new();
    let color_sig = ui.context().signal(rgb(0x101010));
    let ctrl_slot = ui.context().signal(None::<SnapshotTransition>);

    let view = ui.mount(component(move |cx| {
        let ctrl = SnapshotTransition::new(cx);
        let _ = cx.set(ctrl_slot, Some(ctrl.clone()));
        snapshot_transition(ctrl, div().w_full().h_full().bg(color_sig))
    }))?;

    let size = Size {
        width: px(160.0),
        height: px(90.0),
    };
    ui.flush()?;
    ui.layout(view, size)?;
    let _ = ui.record_frame(view)?;
    let ctrl = ui.context().read(ctrl_slot)?.clone().expect("controller");

    // 1. Zero duration commits immediately without creating a LayerPair.
    {
        let mut cx = ui.context();
        ctrl.start(
            &mut cx,
            SnapshotTransitionSpec::new(LayerShader::new(DUMMY_WGSL), Duration::ZERO),
            move |cx| cx.set(color_sig, rgb(0x202020)),
        )?;
    }
    ui.flush()?;
    ui.layout(view, size)?;
    let zero_frame = ui.record_frame(view)?;
    assert!(!ctrl.is_active());
    assert!(
        !zero_frame
            .draws()
            .iter()
            .any(|d| matches!(d, Draw::LayerPair { .. }))
    );

    // 2. Start transition 1 (0x202020 -> 0x404040), then interrupt mid-flight with transition 2 (-> 0x808080).
    {
        let mut cx = ui.context();
        ctrl.start(
            &mut cx,
            SnapshotTransitionSpec::new(LayerShader::new(DUMMY_WGSL), Duration::from_millis(200))
                .easing(linear),
            move |cx| cx.set(color_sig, rgb(0x404040)),
        )?;
    }
    ui.flush()?;
    ui.layout(view, size)?;
    let frame1 = ui.record_frame(view)?;
    let key1 = match frame1.draws() {
        [Draw::LayerPair { snapshot_key, .. }] => *snapshot_key,
        other => panic!("expected LayerPair for transition 1, got {other:?}"),
    };

    ui.dispatch_frame(view, Duration::ZERO)?;
    ui.dispatch_frame(view, Duration::from_millis(50))?;
    ui.flush()?;

    // Re-entrant trigger while active: must produce a new key and NOT nest LayerPair inside inputs[0].
    {
        let mut cx = ui.context();
        ctrl.start(
            &mut cx,
            SnapshotTransitionSpec::new(LayerShader::new(DUMMY_WGSL), Duration::from_millis(200))
                .easing(linear),
            move |cx| cx.set(color_sig, rgb(0x808080)),
        )?;
    }
    ui.flush()?;
    ui.layout(view, size)?;
    let frame2 = ui.record_frame(view)?;
    match frame2.draws() {
        [
            Draw::LayerPair {
                snapshot_key,
                inputs,
                ..
            },
        ] => {
            assert_ne!(*snapshot_key, key1);
            assert!(
                !inputs[0]
                    .iter()
                    .any(|d| matches!(d, Draw::LayerPair { .. })),
                "re-entrant snapshot must not recursively nest LayerPair draws"
            );
        }
        other => panic!("expected single LayerPair for transition 2, got {other:?}"),
    }

    Ok(())
}

#[test]
fn overshoot_easing_fn_and_dynamic_params_pass_unclamped_uniforms() -> Result<()> {
    let mut ui = Ui::new();
    let color_sig = ui.context().signal(rgb(0x111111));
    let ctrl_slot = ui.context().signal(None::<SnapshotTransition>);

    let view = ui.mount(component(move |cx| {
        let ctrl = SnapshotTransition::new(cx);
        let _ = cx.set(ctrl_slot, Some(ctrl.clone()));
        snapshot_transition(ctrl, div().w_full().h_full().bg(color_sig))
    }))?;

    let size = Size {
        width: px(160.0),
        height: px(90.0),
    };
    ui.flush()?;
    ui.layout(view, size)?;
    let init = ui.record_frame(view)?;
    ui.accept_pointer_frame(init.into_pointer_frame())?;

    let ctrl = ui.context().read(ctrl_slot)?.clone().expect("controller");
    let overshoot = 0.6_f32;
    {
        let mut cx = ui.context();
        ctrl.start(
            &mut cx,
            SnapshotTransitionSpec::new(LayerShader::new(DUMMY_WGSL), Duration::from_millis(200))
                .easing_fn(move |t| t + overshoot * (t * std::f32::consts::PI).sin())
                .with_params_fn(|linear, eased| [eased, linear * 2.0, 0.25, 0.75]),
            move |cx| cx.set(color_sig, rgb(0xeeeeee)),
        )?;
    }

    ui.flush()?;
    ui.layout(view, size)?;
    let frame0 = ui.record_frame(view)?;
    ui.accept_pointer_frame(frame0.into_pointer_frame())?;

    ui.dispatch_frame(view, Duration::ZERO)?;
    ui.flush()?;
    // At t = 0.75 -> eased = 0.75 + 0.25 * sin(0.75 * pi) ≈ 0.9267; test at t = 0.9 -> eased > 1.0!
    ui.dispatch_frame(view, Duration::from_millis(180))?;
    ui.flush()?;
    ui.layout(view, size)?;
    let frame_over = ui.record_frame(view)?;
    match frame_over.draws() {
        [Draw::LayerPair { params, .. }] => {
            assert!(
                params[0] > 1.0,
                "overshoot easing must not be clamped to 1.0, got {}",
                params[0]
            );
            assert!((params[1] - 1.8).abs() < 1e-4);
            assert_eq!(params[2], 0.25);
            assert_eq!(params[3], 0.75);
        }
        other => panic!("expected Draw::LayerPair, got {other:?}"),
    }
    Ok(())
}

#[test]
fn interactive_scrub_finish_and_revert_with_rollback() -> Result<()> {
    let mut ui = Ui::new();
    let color_sig = ui.context().signal(rgb(0x0000ff));
    let ctrl_slot = ui.context().signal(None::<SnapshotTransition>);

    let view = ui.mount(component(move |cx| {
        let ctrl = SnapshotTransition::new(cx);
        let _ = cx.set(ctrl_slot, Some(ctrl.clone()));
        snapshot_transition(ctrl, div().w_full().h_full().bg(color_sig))
    }))?;

    let size = Size {
        width: px(160.0),
        height: px(90.0),
    };
    ui.flush()?;
    ui.layout(view, size)?;
    let init = ui.record_frame(view)?;
    ui.accept_pointer_frame(init.into_pointer_frame())?;

    let ctrl = ui.context().read(ctrl_slot)?.clone().expect("controller");

    // 1. Start interactive scrub (blue -> red): active, does NOT request vsync frames while stationary.
    {
        let mut cx = ui.context();
        ctrl.start_interactive(
            &mut cx,
            SnapshotTransitionSpec::new(LayerShader::new(DUMMY_WGSL), Duration::from_millis(200))
                .easing(linear),
            move |cx| cx.set(color_sig, rgb(0xff0000)),
        )?;
    }
    ui.flush()?;
    ui.layout(view, size)?;
    let f0 = ui.record_frame(view)?;
    assert!(ctrl.is_active());
    assert!(
        !f0.requests_animation_frame(),
        "interactive scrub must not request vsync frames while stationary"
    );
    ui.accept_pointer_frame(f0.into_pointer_frame())?;

    // Scrub manually to 0.4 -> exact 1:1 progress reflected in params[0].
    {
        let mut cx = ui.context();
        ctrl.set_progress(&mut cx, 0.4)?;
    }
    ui.flush()?;
    ui.layout(view, size)?;
    let f_scrub = ui.record_frame(view)?;
    assert!(!f_scrub.requests_animation_frame());
    match f_scrub.draws() {
        [Draw::LayerPair { params, .. }] => assert!((params[0] - 0.4).abs() < 1e-4),
        other => panic!("expected Draw::LayerPair during scrub, got {other:?}"),
    }
    ui.accept_pointer_frame(f_scrub.into_pointer_frame())?;

    // Revert smoothly back to 0.0 over 200ms and roll back color_sig to blue.
    {
        let mut cx = ui.context();
        ctrl.revert(&mut cx, Duration::from_millis(200), move |cx| {
            cx.set(color_sig, rgb(0x0000ff))
        })?;
    }
    ui.flush()?;
    ui.layout(view, size)?;
    let f_rev_start = ui.record_frame(view)?;
    assert!(f_rev_start.requests_animation_frame());
    ui.accept_pointer_frame(f_rev_start.into_pointer_frame())?;

    // Halfway through revert: progress should move smoothly from 0.4 -> 0.2.
    ui.dispatch_frame(view, Duration::ZERO)?;
    ui.flush()?;
    ui.dispatch_frame(view, Duration::from_millis(100))?;
    ui.flush()?;
    ui.layout(view, size)?;
    let f_rev_mid = ui.record_frame(view)?;
    match f_rev_mid.draws() {
        [Draw::LayerPair { params, .. }] => assert!((params[0] - 0.2).abs() < 1e-4),
        other => panic!("expected Draw::LayerPair mid-revert, got {other:?}"),
    }
    ui.accept_pointer_frame(f_rev_mid.into_pointer_frame())?;

    // Complete revert: rollback runs, snapshot drops, color is back to blue.
    ui.dispatch_frame(view, Duration::from_millis(200))?;
    ui.flush()?;
    ui.layout(view, size)?;
    let f_rev_done = ui.record_frame(view)?;
    assert!(!ctrl.is_active());
    assert!(!f_rev_done.requests_animation_frame());
    assert_eq!(*ui.context().read(color_sig)?, rgb(0x0000ff));
    ui.accept_pointer_frame(f_rev_done.into_pointer_frame())?;

    // 2. Interactive scrub -> finish(200ms) completes forward to green!
    {
        let mut cx = ui.context();
        ctrl.start_interactive(
            &mut cx,
            SnapshotTransitionSpec::new(LayerShader::new(DUMMY_WGSL), Duration::from_millis(200))
                .easing(linear),
            move |cx| cx.set(color_sig, rgb(0x00ff00)),
        )?;
    }
    ui.flush()?;
    ui.layout(view, size)?;
    let f2 = ui.record_frame(view)?;
    ui.accept_pointer_frame(f2.into_pointer_frame())?;
    {
        let mut cx = ui.context();
        ctrl.set_progress(&mut cx, 0.5)?;
        ctrl.finish(&mut cx, Duration::from_millis(200))?;
    }
    ui.flush()?;
    ui.layout(view, size)?;
    let f_fin0 = ui.record_frame(view)?;
    assert!(f_fin0.requests_animation_frame());
    ui.accept_pointer_frame(f_fin0.into_pointer_frame())?;
    ui.dispatch_frame(view, Duration::ZERO)?;
    ui.flush()?;
    ui.dispatch_frame(view, Duration::from_millis(100))?;
    ui.flush()?;
    ui.layout(view, size)?;
    let f_fin_mid = ui.record_frame(view)?;
    match f_fin_mid.draws() {
        [Draw::LayerPair { params, .. }] => assert!((params[0] - 0.75).abs() < 1e-4),
        other => panic!("expected Draw::LayerPair mid-finish, got {other:?}"),
    }
    ui.dispatch_frame(view, Duration::from_millis(200))?;
    ui.flush()?;
    ui.layout(view, size)?;
    let f_fin_done = ui.record_frame(view)?;
    assert!(!ctrl.is_active());
    assert!(!f_fin_done.requests_animation_frame());
    assert_eq!(*ui.context().read(color_sig)?, rgb(0x00ff00));
    Ok(())
}

#[test]
fn snapshot_transition_prewarm_deduplicates_and_publishes_on_mounted_frame() -> Result<()> {
    let mut ui = Ui::new();
    let mounted = ui.context().signal(true);
    let ctrl = SnapshotTransition::new(&mut ui.context());
    let shader = LayerShader::new(DUMMY_WGSL);
    ctrl.prewarm(shader.clone());
    ctrl.prewarm(shader.clone());

    let ctrl_for_view = ctrl.clone();
    let view = ui.mount(component(move |_| {
        let ctrl = ctrl_for_view.clone();
        div().w_full().h_full().child_when(mounted, move || {
            snapshot_transition(ctrl.clone(), div().w_full().h_full().bg(rgb(0x112233)))
        })
    }))?;

    let size = Size {
        width: px(120.0),
        height: px(80.0),
    };
    ui.flush()?;
    ui.layout(view, size)?;
    let frame = ui.record_frame(view)?;
    assert_eq!(frame.warm_layer_shaders(), &[shader]);

    {
        let mut cx = ui.context();
        cx.set(mounted, false)?;
    }
    ui.flush()?;
    ui.layout(view, size)?;
    let unmounted = ui.record_frame(view)?;
    assert!(unmounted.warm_layer_shaders().is_empty());
    Ok(())
}

#[test]
fn snapshot_transition_reuses_old_and_new_draw_arcs_and_invalidates_on_child_edit() -> Result<()> {
    use std::cell::Cell;
    use std::rc::Rc;

    let mut ui = Ui::new();
    let bg = ui.context().signal(rgb(0x112233));
    let child_paint_count = Rc::new(Cell::new(0usize));
    let child_paints = Rc::clone(&child_paint_count);
    let ctrl = SnapshotTransition::new(&mut ui.context());
    let ctrl_for_view = ctrl.clone();

    let view = ui.mount(component(move |_| {
        let paints = Rc::clone(&child_paints);
        snapshot_transition(
            ctrl_for_view.clone(),
            div().w_full().h_full().paint(move |cx| {
                let color = *cx.read(bg)?;
                paints.set(paints.get() + 1);
                cx.fill_rect(solor::layout::Origin::default(), cx.size, color)?;
                Ok(())
            }),
        )
    }))?;

    let size = Size {
        width: px(160.0),
        height: px(120.0),
    };
    ui.flush()?;
    ui.layout(view, size)?;
    let initial = ui.record_frame(view)?;
    ui.accept_pointer_frame(initial.into_pointer_frame())?;
    assert_eq!(child_paint_count.get(), 1);

    {
        let mut cx = ui.context();
        ctrl.start(
            &mut cx,
            SnapshotTransitionSpec::new(LayerShader::new(DUMMY_WGSL), Duration::from_millis(600))
                .easing(|t| t),
            move |cx| cx.set(bg, rgb(0x445566)),
        )?;
    }
    ui.flush()?;
    ui.layout(view, size)?;
    // Frame 1 captures old_draws and records + caches new_draws.
    let f1 = ui.record_frame(view)?;
    let (old1, new1) = match f1.draws() {
        [Draw::LayerPair { inputs, .. }] => (Rc::clone(&inputs[0]), Rc::clone(&inputs[1])),
        other => panic!("expected Draw::LayerPair on f1, got {other:?}"),
    };
    ui.accept_pointer_frame(f1.into_pointer_frame())?;
    let paints_after_f1 = child_paint_count.get();

    // Advance two timed animation frames without modifying any child signal:
    // both old and new Arcs must reuse the exact same allocation, and child paint must be skipped.
    for ms in [100, 200] {
        ui.dispatch_frame(view, Duration::from_millis(ms))?;
        ui.flush()?;
        ui.layout(view, size)?;
        let f = ui.record_frame(view)?;
        match f.draws() {
            [Draw::LayerPair { inputs, .. }] => {
                assert!(
                    Rc::ptr_eq(&old1, &inputs[0]),
                    "old_draws must be shared by Rc without per-frame cloning"
                );
                assert!(
                    Rc::ptr_eq(&new1, &inputs[1]),
                    "unchanged new subtree draws must be reused by Rc across transition frames"
                );
            }
            other => panic!("expected Draw::LayerPair on animation frame, got {other:?}"),
        }
        assert_eq!(
            child_paint_count.get(),
            paints_after_f1,
            "unchanged child subtree must not repaint while only transition progress ticks"
        );
        ui.accept_pointer_frame(f.into_pointer_frame())?;
    }

    // Mutating a signal inside the wrapped subtree mid-transition must invalidate and re-record new_draws
    // while still sharing old_draws by Arc.
    {
        let mut cx = ui.context();
        cx.set(bg, rgb(0x778899))?;
    }
    ui.dispatch_frame(view, Duration::from_millis(300))?;
    ui.flush()?;
    ui.layout(view, size)?;
    let f_dirty = ui.record_frame(view)?;
    match f_dirty.draws() {
        [Draw::LayerPair { inputs, .. }] => {
            assert!(Rc::ptr_eq(&old1, &inputs[0]));
            assert!(!Rc::ptr_eq(&new1, &inputs[1]));
        }
        other => panic!("expected Draw::LayerPair after child mutation, got {other:?}"),
    }
    assert_eq!(child_paint_count.get(), paints_after_f1 + 1);
    Ok(())
}
