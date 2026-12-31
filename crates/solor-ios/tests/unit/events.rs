use super::*;

#[test]
fn tracks_multitouch_contacts_independently() {
    let mut tracker = TouchTracker::default();

    let down_a = tracker
        .handle(0x1000, TouchPhase::Began, TouchKind::Touch, 10.0, 20.0)
        .expect("down A");
    let down_b = tracker
        .handle(0x2000, TouchPhase::Began, TouchKind::Pen, 50.0, 60.0)
        .expect("down B");

    let (id_a, id_b) = match (down_a, down_b) {
        (
            PointerInput::Down(a, PointerButton::Primary),
            PointerInput::Down(b, PointerButton::Primary),
        ) => {
            assert_eq!(a.kind, PointerKind::Touch);
            assert_eq!(b.kind, PointerKind::Pen);
            assert_eq!(
                a.position,
                Origin {
                    x: px(10.0),
                    y: px(20.0)
                }
            );
            assert_eq!(
                b.position,
                Origin {
                    x: px(50.0),
                    y: px(60.0)
                }
            );
            assert_ne!(a.id, b.id);
            (a.id, b.id)
        }
        other => panic!("unexpected down events: {other:?}"),
    };
    assert_eq!(tracker.active_count(), 2);

    let move_a = tracker
        .handle(0x1000, TouchPhase::Moved, TouchKind::Touch, 15.0, 25.0)
        .expect("move A");
    assert_eq!(
        move_a,
        PointerInput::Move(PointerSample {
            id: id_a,
            kind: PointerKind::Touch,
            position: Origin {
                x: px(15.0),
                y: px(25.0)
            },
            modifiers: Modifiers::default(),
        })
    );

    let up_b = tracker
        .handle(0x2000, TouchPhase::Ended, TouchKind::Pen, 55.0, 65.0)
        .expect("up B");
    assert_eq!(
        up_b,
        PointerInput::Up(
            PointerSample {
                id: id_b,
                kind: PointerKind::Pen,
                position: Origin {
                    x: px(55.0),
                    y: px(65.0)
                },
                modifiers: Modifiers::default(),
            },
            PointerButton::Primary,
        )
    );
    assert_eq!(tracker.active_count(), 1);

    let cancelled = tracker.cancel_all();
    assert_eq!(cancelled, vec![PointerInput::Cancel(id_a)]);
    assert_eq!(tracker.active_count(), 0);
}

#[test]
fn ignores_untracked_move_end_and_cancel() {
    let mut tracker = TouchTracker::default();
    assert!(
        tracker
            .handle(0x9999, TouchPhase::Moved, TouchKind::Touch, 1.0, 2.0)
            .is_none()
    );
    assert!(
        tracker
            .handle(0x9999, TouchPhase::Ended, TouchKind::Touch, 1.0, 2.0)
            .is_none()
    );
    assert!(
        tracker
            .handle(0x9999, TouchPhase::Cancelled, TouchKind::Touch, 1.0, 2.0)
            .is_none()
    );
}

#[test]
fn sanitizes_non_finite_coordinates() {
    let mut tracker = TouchTracker::default();
    let event = tracker
        .handle(
            0x42,
            TouchPhase::Began,
            TouchKind::Touch,
            f64::NAN,
            f64::INFINITY,
        )
        .expect("down");
    match event {
        PointerInput::Down(sample, PointerButton::Primary) => {
            assert_eq!(
                sample.position,
                Origin {
                    x: px(0.0),
                    y: px(0.0)
                }
            );
        }
        other => panic!("unexpected event: {other:?}"),
    }
}
