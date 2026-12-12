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
