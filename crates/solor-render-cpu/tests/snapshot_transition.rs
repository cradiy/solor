//! CPU renderer pixel tests for snapshot transitions and incremental repair.
use std::time::Duration;

use anyhow::Result;
use solor::{
    CpuLayerPair, LayerShader, SnapshotTransition, SnapshotTransitionSpec, Styled, Ui, component,
    div,
    layout::Size,
    platform::{ViewRenderer, WindowBackground},
    px,
    raster::RasterScale,
    rgb, snapshot_transition,
};
use solor_render_cpu::CpuRenderer;

const CROSSFADE_WGSL: &str = r#"
fn compose(uv: vec2f, params: vec4f, size: vec2f) -> vec4f {
    return mix(sample_first(uv), sample_second(uv), params.x);
}
"#;

fn linear(t: f32) -> f32 {
    t
}

fn cpu_crossfade() -> CpuLayerPair {
    CpuLayerPair::new(|first, second, out, _region, params| {
        let t = params[0].clamp(0.0, 1.0);
        let inv = 1.0 - t;
        for ((&a, &b), dst) in first.iter().zip(second.iter()).zip(out.iter_mut()) {
            *dst = [
                (f32::from(a[0]) * inv + f32::from(b[0]) * t).round() as u8,
                (f32::from(a[1]) * inv + f32::from(b[1]) * t).round() as u8,
                (f32::from(a[2]) * inv + f32::from(b[2]) * t).round() as u8,
                (f32::from(a[3]) * inv + f32::from(b[3]) * t).round() as u8,
            ];
        }
    })
}

fn center_pixel(rgba: &[u8], width: u32, height: u32) -> [u8; 4] {
    let idx = ((height / 2) * width + (width / 2)) as usize * 4;
    [rgba[idx], rgba[idx + 1], rgba[idx + 2], rgba[idx + 3]]
}

#[test]
fn cpu_renderer_composites_snapshot_transition_and_repairs_across_frames() -> Result<()> {
    let mut ui = Ui::new();
    let color_sig = ui.context().signal(rgb(0xff0000));
    let ctrl_slot = ui.context().signal(None::<SnapshotTransition>);
    let view = ui.mount(component(move |cx| {
        let ctrl = SnapshotTransition::new(cx);
        let _ = cx.set(ctrl_slot, Some(ctrl.clone()));
        snapshot_transition(ctrl, div().w_full().h_full().bg(color_sig))
    }))?;

    let size = Size {
        width: px(64.0),
        height: px(48.0),
    };
    let mut renderer = CpuRenderer::from(WindowBackground::Opaque);

    // Initial idle frame: solid red.
    ui.flush()?;
    ui.layout(view, size)?;
    let f_init = ui.record_frame(view)?;
    ui.accept_pointer_frame(f_init.pointer_frame().clone())?;
    let r_init = renderer.render(f_init, size, RasterScale::ONE, false)?;
    assert_eq!(
        center_pixel(r_init.rgba, r_init.size.width, r_init.size.height),
        [255, 0, 0, 255]
    );

    // Start crossfade transition to solid blue.
    let ctrl = ui.context().read(ctrl_slot)?.clone().expect("controller");
    {
        let mut cx = ui.context();
        ctrl.start(
            &mut cx,
            SnapshotTransitionSpec::new(
                LayerShader::new(CROSSFADE_WGSL),
                Duration::from_millis(200),
            )
            .with_cpu(cpu_crossfade())
            .easing(linear),
            move |cx| cx.set(color_sig, rgb(0x0000ff)),
        )?;
    }

    // Frame at t = 0.0: still matches old solid red.
    ui.flush()?;
    ui.layout(view, size)?;
    let f0 = ui.record_frame(view)?;
    ui.accept_pointer_frame(f0.pointer_frame().clone())?;
    let r0 = renderer.render(f0, size, RasterScale::ONE, false)?;
    assert_eq!(
        center_pixel(r0.rgba, r0.size.width, r0.size.height),
        [255, 0, 0, 255]
    );

    // Advance to t = 0.5 (100ms / 200ms): incremental CPU repair must blend 50/50 purple.
    ui.dispatch_frame(view, Duration::ZERO)?;
    ui.flush()?;
    ui.dispatch_frame(view, Duration::from_millis(100))?;
    ui.flush()?;
    ui.layout(view, size)?;
    let f_mid = ui.record_frame(view)?;
    let r_mid = renderer.render(f_mid, size, RasterScale::ONE, false)?;
    let mid = center_pixel(r_mid.rgba, r_mid.size.width, r_mid.size.height);
    assert!(
        mid[0].abs_diff(128) <= 1 && mid[1] == 0 && mid[2].abs_diff(128) <= 1 && mid[3] == 255,
        "expected ~50/50 red+blue blend, got {mid:?}"
    );

    // Advance to t = 1.0 (200ms): settles on solid blue and releases snapshot cache.
    ui.dispatch_frame(view, Duration::from_millis(200))?;
    ui.flush()?;
    ui.layout(view, size)?;
    let f_end = ui.record_frame(view)?;
    let r_end = renderer.render(f_end, size, RasterScale::ONE, false)?;
    assert_eq!(
        center_pixel(r_end.rgba, r_end.size.width, r_end.size.height),
        [0, 0, 255, 255]
    );

    Ok(())
}
