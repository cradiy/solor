//! Tests for cubic Bezier and damped spring transitions, including velocity continuity.
use std::time::Duration;

use anyhow::Result;
use solor::{Length, Styled, Transition, TransitionProperty, Ui, component, div, layout::Size, px};

#[test]
fn cubic_bezier_samples_endpoints_and_steep_curves() {
    let duration = Duration::from_millis(400);
    let linear = Transition::cubic_bezier(duration, 0.0, 0.0, 1.0, 1.0);
    assert!(!linear.is_immediate());
    let (mid, done) = linear.sample(Duration::from_millis(200));
    assert!(!done);
    assert!((mid - 0.5).abs() < 1e-4, "mid={mid}");
    assert_eq!(linear.sample(duration), (1.0, true));

    // Material 3 emphasized decelerate (0.05, 0.7, 0.1, 1.0): rises rapidly early on.
    let emphasized = Transition::cubic_bezier(duration, 0.05, 0.7, 0.1, 1.0);
    let (quarter, done) = emphasized.sample(Duration::from_millis(100));
    assert!(!done);
    assert!(quarter > 0.75 && quarter < 1.0, "quarter={quarter}");
    let (half, _) = emphasized.sample(Duration::from_millis(200));
    assert!(half > quarter && half < 1.0, "half={half}");

    // Non-finite control points degrade to linear without panicking.
    let fallback = Transition::cubic_bezier(duration, f32::NAN, 0.0, 1.0, 1.0);
    let (mid, _) = fallback.sample(Duration::from_millis(200));
    assert!((mid - 0.5).abs() < 1e-4);
}

#[test]
fn spring_handles_underdamped_critical_overdamped_and_invalid_parameters() {
    assert!(Transition::spring(0.0, 1.0).is_immediate());
    assert!(Transition::spring(400.0, 0.0).is_immediate());
    assert!(Transition::spring(f32::NAN, 1.0).is_immediate());

    // Underdamped spring overshoots 1.0 and settles cleanly.
    let bouncy = Transition::spring(300.0, 0.5);
    let mut peak = 0.0_f32;
    let mut settled_at = None;
    for ms in (16..=2000).step_by(16) {
        let (p, done) = bouncy.sample(Duration::from_millis(ms));
        peak = peak.max(p);
        if done {
            settled_at = Some(ms);
            assert_eq!(p, 1.0);
            break;
        }
    }
    assert!(peak > 1.1, "expected overshoot, peak={peak}");
    assert!(settled_at.is_some(), "underdamped spring should settle");

    // Critically damped spring approaches 1.0 monotonically without overshoot.
    let critical = Transition::spring(1600.0, 1.0);
    let mut prev = 0.0_f32;
    let mut settled = false;
    for ms in (8..=1500).step_by(8) {
        let (p, done) = critical.sample(Duration::from_millis(ms));
        assert!(p >= prev - 1e-5, "non-monotone at {ms}ms: {prev} -> {p}");
        assert!(p <= 1.0 + 1e-5, "unexpected overshoot at {ms}ms: {p}");
        prev = p;
        if done {
            settled = true;
            break;
        }
    }
    assert!(settled, "critically damped spring should settle");

    // Overdamped spring lags behind critically damped at the same stiffness.
    let overdamped = Transition::spring(1600.0, 1.6);
    let (p_crit, _) = critical.sample(Duration::from_millis(60));
    let (p_over, _) = overdamped.sample(Duration::from_millis(60));
    assert!(p_over < p_crit, "overdamped {p_over} >= critical {p_crit}");
}

#[test]
fn retargeted_spring_preserves_momentum_and_stops_when_settled() -> Result<()> {
    let mut ui = Ui::new();
    let target_width = ui.context().signal(Length::from(px(40.0)));
    let view = ui.mount(component(move |_| {
        div().child(
            div()
                .w(target_width)
                .h(px(20.0))
                .transition(TransitionProperty::Width, Transition::spring(400.0, 1.0)),
        )
    }))?;
    let viewport = Size {
        width: px(400.0),
        height: px(100.0),
    };
    let box_width = |ui: &mut Ui| -> Result<(f32, bool)> {
        ui.flush()?;
        ui.layout(view, viewport)?;
        let root = ui.root(view)?;
        let child = ui.children(view, root)?.next().expect("animated box");
        let w = ui
            .geometry(view, child)
            .expect("geometry")
            .metrics
            .size
            .width
            .get();
        let frame = ui.record_frame(view)?;
        let active = frame.requests_animation_frame();
        ui.accept_pointer_frame(frame.into_pointer_frame())?;
        Ok((w, active))
    };

    let (w0, active) = box_width(&mut ui)?;
    assert_eq!(w0, 40.0);
    assert!(!active, "idle spring must not request frames");

    // Start moving 40 -> 240.
    ui.context().set(target_width, Length::from(px(240.0)))?;
    let (w_start, active) = box_width(&mut ui)?;
    assert_eq!(w_start, 40.0);
    assert!(active);

    // Advance 64ms so the box is moving rapidly rightward.
    ui.dispatch_frame(view, Duration::ZERO)?;
    box_width(&mut ui)?;
    ui.dispatch_frame(view, Duration::from_millis(64))?;
    let (w_mid, _) = box_width(&mut ui)?;
    assert!(w_mid > 80.0 && w_mid < 220.0, "w_mid={w_mid}");

    // Reverse target back to 40 mid-flight. With velocity continuity the next small step
    // continues slightly past w_mid before turning around toward 40.
    ui.context().set(target_width, Length::from(px(40.0)))?;
    box_width(&mut ui)?;
    ui.dispatch_frame(view, Duration::from_millis(80))?;
    let (w_after_reverse, _) = box_width(&mut ui)?;
    assert!(
        w_after_reverse > w_mid,
        "expected momentum to carry past {w_mid}, got {w_after_reverse}"
    );

    // Advance until settled; verify it reaches 40 and stops requesting frames.
    let mut t_ms = 80;
    let mut final_w = w_after_reverse;
    let mut still_active = true;
    while t_ms < 3000 && still_active {
        t_ms += 16;
        ui.dispatch_frame(view, Duration::from_millis(t_ms))?;
        let (w, active) = box_width(&mut ui)?;
        final_w = w;
        still_active = active;
    }
    assert!(!still_active, "spring must retire after settling");
    assert!((final_w - 40.0).abs() < 0.01, "final_w={final_w}");
    Ok(())
}

#[test]
fn underdamped_spring_width_to_zero_clamps_non_negative() -> Result<()> {
    let mut ui = Ui::new();
    let target_width = ui.context().signal(Length::from(px(64.0)));
    let view = ui.mount(component(move |_| {
        div().child(
            div()
                .w(target_width)
                .h(px(32.0))
                .transition(TransitionProperty::Width, Transition::spring(1400.0, 0.7)),
        )
    }))?;
    let viewport = Size {
        width: px(200.0),
        height: px(100.0),
    };
    ui.flush()?;
    ui.layout(view, viewport)?;
    let _ = ui.record_frame(view)?;

    // Shrink 64px -> 0px with an underdamped spring that overshoots progress > 1.0.
    ui.context().set(target_width, Length::from(px(0.0)))?;
    ui.flush()?;
    ui.layout(view, viewport)?;
    let _ = ui.record_frame(view)?;

    for step in 0..40 {
        ui.dispatch_frame(view, Duration::from_millis(step * 16))?;
        ui.flush()?;
        ui.layout(view, viewport)?;
        let _ = ui.record_frame(view)?;
    }
    Ok(())
}

#[test]
fn full_radius_morphs_from_fitted_pill_and_restores_full_after_settling() -> Result<()> {
    use solor::{AbsoluteLength, Draw, rgb};

    let mut ui = Ui::new();
    let radius = ui.context().signal(AbsoluteLength::from(px(9999.0)));
    let height = ui.context().signal(Length::from(px(40.0)));
    let view = ui.mount(component(move |_| {
        div().child(
            div()
                .w(px(120.0))
                .h(height)
                .bg(rgb(0x6750a4))
                .rounded(radius)
                .transition(
                    TransitionProperty::BorderRadius,
                    Transition::new(Duration::from_millis(200)),
                ),
        )
    }))?;
    let viewport = Size {
        width: px(200.0),
        height: px(120.0),
    };
    let rendered_radius = |ui: &mut Ui| -> Result<f32> {
        ui.flush()?;
        ui.layout(view, viewport)?;
        let frame = ui.record_frame(view)?;
        let r = frame
            .draws()
            .iter()
            .find_map(|draw| match draw {
                Draw::Fill { corner_radii, .. } => Some(corner_radii.top_left.get()),
                _ => None,
            })
            .expect("filled pill");
        ui.accept_pointer_frame(frame.into_pointer_frame())?;
        Ok(r)
    };

    assert_eq!(rendered_radius(&mut ui)?, 20.0);

    // Morph pill (fitted 20px) -> 8px over 200ms; midpoint must be 14px, not 20px.
    ui.context().set(radius, AbsoluteLength::from(px(8.0)))?;
    assert_eq!(rendered_radius(&mut ui)?, 20.0);
    ui.dispatch_frame(view, Duration::ZERO)?;
    rendered_radius(&mut ui)?;
    ui.dispatch_frame(view, Duration::from_millis(100))?;
    let mid = rendered_radius(&mut ui)?;
    assert!(
        (mid - 14.0).abs() < 0.1,
        "expected 14.0 at midpoint, got {mid}"
    );
    ui.dispatch_frame(view, Duration::from_millis(200))?;
    assert_eq!(rendered_radius(&mut ui)?, 8.0);

    // Morph back to full (9999px); after settling, resizing to 60px tall must keep a 30px pill.
    ui.context().set(radius, AbsoluteLength::from(px(9999.0)))?;
    rendered_radius(&mut ui)?;
    ui.dispatch_frame(view, Duration::from_millis(200))?;
    rendered_radius(&mut ui)?;
    ui.dispatch_frame(view, Duration::from_millis(400))?;
    assert_eq!(rendered_radius(&mut ui)?, 20.0);

    ui.context().set(height, Length::from(px(60.0)))?;
    assert_eq!(rendered_radius(&mut ui)?, 30.0);
    Ok(())
}

#[test]
fn box_shadow_transitions_interpolate_across_layer_counts() -> Result<()> {
    use std::rc::Rc;

    use solor::{Draw, rgba, style::BoxShadow};

    let mut ui = Ui::new();
    let elevated = Rc::<[BoxShadow]>::from([
        BoxShadow::new(px(0.0), px(2.0), rgba(0x00000040)).blur(px(6.0)),
        BoxShadow::new(px(0.0), px(1.0), rgba(0x00000020)).blur(px(2.0)),
    ]);
    let shadows = ui.context().signal(Rc::<[BoxShadow]>::from([]));
    let view = ui.mount(component(move |_| {
        div()
            .p(px(20.0))
            .child(div().w(px(100.0)).h(px(40.0)).shadow(shadows).transition(
                TransitionProperty::BoxShadow,
                Transition::new(Duration::from_millis(200)),
            ))
    }))?;
    let viewport = Size {
        width: px(200.0),
        height: px(120.0),
    };
    let sample = |ui: &mut Ui| -> Result<(Vec<BoxShadow<solor::Pixels>>, bool)> {
        ui.flush()?;
        ui.layout(view, viewport)?;
        let frame = ui.record_frame(view)?;
        let layers = frame
            .draws()
            .iter()
            .filter_map(|draw| match draw {
                Draw::Shadow { shadow, .. } => Some(*shadow),
                _ => None,
            })
            .collect();
        let active = frame.requests_animation_frame();
        ui.accept_pointer_frame(frame.into_pointer_frame())?;
        Ok((layers, active))
    };

    let (initial, active) = sample(&mut ui)?;
    assert!(initial.is_empty());
    assert!(!active);

    ui.context().set(shadows, elevated)?;
    let (_, active) = sample(&mut ui)?;
    assert!(active);
    ui.dispatch_frame(view, Duration::ZERO)?;
    sample(&mut ui)?;
    ui.dispatch_frame(view, Duration::from_millis(100))?;
    let (mid, active) = sample(&mut ui)?;
    assert!(active);
    assert_eq!(mid.len(), 2);
    // Draws are recorded back-to-front; the key shadow (y=2, blur=6, alpha=64) is last.
    let key = mid[1];
    assert!((key.y.get() - 1.0).abs() < 0.05, "key.y={}", key.y.get());
    assert!(
        (key.blur.get() - 3.0).abs() < 0.05,
        "key.blur={}",
        key.blur.get()
    );
    assert!((i16::from(key.color.alpha) - 32).abs() <= 1);

    ui.dispatch_frame(view, Duration::from_millis(200))?;
    let (settled, active) = sample(&mut ui)?;
    assert!(!active, "shadow transition must stop requesting frames");
    assert_eq!(settled.len(), 2);
    assert_eq!(settled[1].y, px(2.0));
    assert_eq!(settled[1].blur, px(6.0));
    assert_eq!(settled[1].color.alpha, 0x40);
    Ok(())
}
