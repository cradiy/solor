//! Integration tests for `Style::transform` recording, affine resolution, and hit testing.
use std::{cell::RefCell, rc::Rc, task::Waker};

use anyhow::Result;
use solor::{
    Draw, Length, Styled, Transform2D, Ui, component, div,
    layout::{Origin, Size},
    percent,
    pointer::{PointerButton, PointerInput, PointerKind, PointerSample},
    px, rgb,
    semantics::Role,
    style::{Property, Transform},
};

fn mouse_sample(x: f32, y: f32) -> PointerSample {
    PointerSample {
        id: solor::pointer::PointerId(1),
        kind: PointerKind::Mouse,
        position: Origin { x: px(x), y: px(y) },
        modifiers: Default::default(),
    }
}

fn accept(ui: &mut Ui, view: solor::ViewId, width: f32, height: f32) -> Result<()> {
    ui.poll_tasks(Waker::noop())?;
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(width),
            height: px(height),
        },
    )?;
    let (_, pointer) = ui.record_frame(view)?.into_parts();
    ui.accept_pointer_frame(pointer)?;
    Ok(())
}

#[test]
fn transform_records_group_with_origin_percentages_and_left_to_right_order() -> Result<()> {
    let mut ui = Ui::new();
    let ops_sig = ui.context().signal::<Rc<[Transform]>>(Rc::from([
        Transform::Translate(percent(50.0), px(10.0).into()),
        Transform::Scale(2.0, 0.5),
        Transform::RotateDegrees(90.0),
    ]));
    let origin_x_sig = ui.context().signal(Length::Auto);

    let view = ui.mount(component(move |_| {
        div().w_full().h_full().p(px(20.0)).child(
            div()
                .w(px(40.0))
                .h(px(20.0))
                .bg(rgb(0x3b82f6))
                .transform(Property::from_signal(ops_sig, |v| v.clone()))
                .transform_origin_x(Property::from_signal(origin_x_sig, |&v| v)),
        )
    }))?;
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(200.0),
            height: px(120.0),
        },
    )?;
    let frame = ui.record_frame(view)?;
    let [
        Draw::Group {
            transform: Some(m),
            alpha,
            draws,
            ..
        },
    ] = frame.draws()
    else {
        panic!(
            "expected a single transformed Draw::Group, got {:?}",
            frame.draws()
        );
    };
    assert_eq!(*alpha, 255);
    assert_eq!(draws.len(), 1);

    // Box is at (20, 20), size (40, 20), default center origin (40, 30).
    // CSS left-to-right: T(40, 30) * T(20, 10) * S(2, 0.5) * R(90 deg) * T(-40, -30).
    // Local center (40, 30) translates by (20, 10) -> (60, 40).
    let mapped_center = m.map_point(Origin {
        x: px(40.0),
        y: px(30.0),
    });
    assert!((mapped_center.x.get() - 60.0).abs() < 1e-3);
    assert!((mapped_center.y.get() - 40.0).abs() < 1e-3);

    // Local point (+0, +10) relative to center -> rotate +90deg -> (-10, 0) -> scale(2, 0.5) -> (-20, 0)
    // -> centered at (60, 40) -> (40, 40).
    let mapped_bottom = m.map_point(Origin {
        x: px(40.0),
        y: px(40.0),
    });
    assert!((mapped_bottom.x.get() - 40.0).abs() < 1e-3);
    assert!((mapped_bottom.y.get() - 40.0).abs() < 1e-3);

    // Identity transform should collapse without emitting Draw::Group.
    ui.context()
        .set(ops_sig, Rc::from([Transform::Scale(1.0, 1.0)]))?;
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(200.0),
            height: px(120.0),
        },
    )?;
    let id_frame = ui.record_frame(view)?;
    assert!(matches!(id_frame.draws(), [Draw::Fill { .. }]));

    // Singular transform (Scale(0, 0)) omits the group's draws cleanly without panicking.
    ui.context()
        .set(ops_sig, Rc::from([Transform::Scale(0.0, 0.0)]))?;
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(200.0),
            height: px(120.0),
        },
    )?;
    let singular_frame = ui.record_frame(view)?;
    assert!(singular_frame.draws().is_empty());

    // Changing transform origin to (0, 0) rotates around top-left corner (20, 20).
    ui.context().set(origin_x_sig, px(0.0).into())?;
    ui.context()
        .set(ops_sig, Rc::from([Transform::RotateDegrees(90.0)]))?;
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(200.0),
            height: px(120.0),
        },
    )?;
    let origin_frame = ui.record_frame(view)?;
    let [
        Draw::Group {
            transform: Some(m2),
            ..
        },
    ] = origin_frame.draws()
    else {
        panic!("expected transformed group");
    };
    let expected = Transform2D::translation(20.0, 30.0)
        .concat(Transform2D::rotation_degrees(90.0))
        .concat(Transform2D::translation(-20.0, -30.0));
    let p = m2.map_point(Origin {
        x: px(60.0),
        y: px(30.0),
    });
    let ep = expected.map_point(Origin {
        x: px(60.0),
        y: px(30.0),
    });
    assert!((p.x.get() - ep.x.get()).abs() < 1e-3);
    assert!((p.y.get() - ep.y.get()).abs() < 1e-3);

    Ok(())
}

#[test]
fn transform_hit_testing_local_position_nested_transforms_and_clip_separation() -> Result<()> {
    let mut ui = Ui::new();
    let hits: Rc<RefCell<Vec<Origin>>> = Rc::new(RefCell::new(Vec::new()));
    let hits_cb = Rc::clone(&hits);
    let nested_hits = ui.context().signal(0_u32);

    let view = ui.mount(component(move |_| {
        let hits_inner = Rc::clone(&hits_cb);
        div()
            .w_full()
            .h_full()
            .flex()
            .flex_col()
            .child(
                // 1) Clipping parent (60x60 at (0, 0)) clipping a translated child (40x40 at (0, 0) -> (40, 0)).
                // Visible area of child is [40..60] x [0..40]; [60..80] is outside parent clip.
                div().w(px(60.0)).h(px(60.0)).overflow_hidden().child(
                    div()
                        .w(px(40.0))
                        .h(px(40.0))
                        .transform(Rc::from([Transform::Translate(
                            px(40.0).into(),
                            px(0.0).into(),
                        )]))
                        .role(Role::Button)
                        .label("clipped_btn")
                        .on_pointer_down(move |ev, _| {
                            hits_inner.borrow_mut().push(ev.local_position());
                            Ok(())
                        }),
                ),
            )
            .child(
                // 2) Nested transform: parent translates (+50, 0), child rotates 90deg clockwise
                // around its center.
                div()
                    .w(px(80.0))
                    .h(px(40.0))
                    .transform(Rc::from([Transform::Translate(
                        px(50.0).into(),
                        px(0.0).into(),
                    )]))
                    .child(
                        div()
                            .w(px(40.0))
                            .h(px(20.0))
                            .bg(rgb(0x22c55e))
                            .transform(Rc::from([Transform::RotateDegrees(90.0)]))
                            .role(Role::Button)
                            .label("nested_btn")
                            .on_pointer_down(move |_, cx| {
                                cx.update_in_place(nested_hits, |n| {
                                    *n += 1;
                                    *n
                                })?;
                                Ok(())
                            }),
                    ),
            )
    }))?;
    accept(&mut ui, view, 300.0, 200.0)?;

    // Semantic tree must expose the transformed bounds of nested_btn.
    let tree = ui.semantic_tree(view)?;
    let nested_bounds = tree
        .nodes
        .values()
        .find(|n| n.label.as_deref() == Some("nested_btn"))
        .and_then(|n| n.bounds)
        .expect("nested_btn bounds");
    // Un-transformed child is at (0, 60), size (40, 20), center (20, 70).
    // Rotating 90deg around (20, 70) gives [10..30] x [50..90]; parent translates +50x -> [60..80] x [50..90].
    assert!((nested_bounds.origin.x.get() - 60.0).abs() < 1e-2);
    assert!((nested_bounds.origin.y.get() - 50.0).abs() < 1e-2);
    assert!((nested_bounds.size.width.get() - 20.0).abs() < 1e-2);
    assert!((nested_bounds.size.height.get() - 40.0).abs() < 1e-2);

    // Click old untransformed position (10, 10) -> misses clipped_btn.
    ui.dispatch_pointer(
        view,
        PointerInput::Down(mouse_sample(10.0, 10.0), PointerButton::Primary),
    )?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(mouse_sample(10.0, 10.0), PointerButton::Primary),
    )?;
    assert!(hits.borrow().is_empty());

    // Click outside parent clip (70, 10), even though translated child extends to 80 -> misses due to clip!
    ui.dispatch_pointer(
        view,
        PointerInput::Down(mouse_sample(70.0, 10.0), PointerButton::Primary),
    )?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(mouse_sample(70.0, 10.0), PointerButton::Primary),
    )?;
    assert!(hits.borrow().is_empty());

    // Click inside visible transformed region (52, 14) -> hits! local_position should invert Translate(40, 0) -> (12, 14).
    ui.dispatch_pointer(
        view,
        PointerInput::Down(mouse_sample(52.0, 14.0), PointerButton::Primary),
    )?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(mouse_sample(52.0, 14.0), PointerButton::Primary),
    )?;
    {
        let recorded = hits.borrow();
        assert_eq!(recorded.len(), 1);
        assert!((recorded[0].x.get() - 12.0).abs() < 1e-2);
        assert!((recorded[0].y.get() - 14.0).abs() < 1e-2);
    }

    // Click rotated+translated nested_btn near bottom tip (70, 86) (which rotated out of layout (0..40, 60..80))!
    ui.dispatch_pointer(
        view,
        PointerInput::Down(mouse_sample(70.0, 86.0), PointerButton::Primary),
    )?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(mouse_sample(70.0, 86.0), PointerButton::Primary),
    )?;
    assert_eq!(*ui.context().read(nested_hits)?, 1);

    Ok(())
}

#[test]
fn transition_moves_the_painted_and_interactive_box_and_retargets_to_identity() -> Result<()> {
    use solor::{Transition, TransitionProperty};
    use std::time::Duration;

    let mut ui = Ui::new();
    let ops = ui.context().signal::<Rc<[Transform]>>(Rc::from([]));
    let clicked = ui.context().signal(false);
    let view = ui.mount(component(move |_| {
        div().child(
            div()
                .size(px(40.))
                .bg(rgb(0xabcdef))
                .transform(ops)
                .transition(
                    TransitionProperty::Transform,
                    Transition::new(Duration::from_millis(200)),
                )
                .on_click(move |cx| cx.set(clicked, true)),
        )
    }))?;
    accept(&mut ui, view, 300., 100.)?;
    let frame = |ui: &mut Ui, ms| -> Result<_> {
        ui.dispatch_frame(view, Duration::from_millis(ms))?;
        let frame = ui.record_frame(view)?;
        let transform = match frame.draws() {
            [
                Draw::Group {
                    transform: Some(matrix),
                    ..
                },
            ] => *matrix,
            [_] => Transform2D::IDENTITY,
            draws => panic!("unexpected draws {draws:?}"),
        };
        let active = frame.requests_animation_frame();
        ui.accept_pointer_frame(frame.into_pointer_frame())?;
        Ok((transform, active))
    };
    ui.context().set(
        ops,
        Rc::from([
            Transform::Translate(percent(200.), Length::Auto),
            Transform::Scale(2., 1.),
        ]),
    )?;
    assert_eq!(frame(&mut ui, 0)?, (Transform2D::IDENTITY, true));
    let (mid, _) = frame(&mut ui, 100)?;
    assert_eq!((mid.a, mid.tx), (1.5, 30.));
    let hit = mouse_sample(80., 20.);
    ui.dispatch_pointer(view, PointerInput::Down(hit, PointerButton::Primary))?;
    ui.dispatch_pointer(view, PointerInput::Up(hit, PointerButton::Primary))?;
    assert!(*ui.context().read(clicked)?);

    ui.context().set(ops, Rc::from([]))?;
    let (rev, _) = frame(&mut ui, 200)?;
    assert_eq!((rev.a, rev.tx), (1.25, 15.));
    assert_eq!(frame(&mut ui, 300)?, (Transform2D::IDENTITY, false));
    Ok(())
}
