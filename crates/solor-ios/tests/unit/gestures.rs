use super::*;

#[test]
fn translates_hover_scroll_and_pinch_gestures() {
    let move_ev = hover_to_pointer_input(GesturePhase::Changed, 120.0, 240.0);
    assert_eq!(
        move_ev,
        PointerInput::Move(PointerSample {
            id: INDIRECT_POINTER_ID,
            kind: PointerKind::Mouse,
            position: Origin {
                x: px(120.0),
                y: px(240.0),
            },
            modifiers: Modifiers::default(),
        })
    );
    assert_eq!(
        hover_to_pointer_input(GesturePhase::Ended, 120.0, 240.0),
        PointerInput::Leave(INDIRECT_POINTER_ID)
    );

    assert!(scroll_to_pointer_input(10.0, 20.0, 0.0, 0.0).is_none());
    let scroll = scroll_to_pointer_input(10.0, 20.0, 4.0, -12.0).expect("scroll");
    assert_eq!(
        scroll,
        PointerInput::Scroll(
            PointerSample {
                id: INDIRECT_POINTER_ID,
                kind: PointerKind::Mouse,
                position: Origin {
                    x: px(10.0),
                    y: px(20.0),
                },
                modifiers: Modifiers::default(),
            },
            ScrollDelta {
                x: px(-4.0),
                y: px(12.0),
            },
        )
    );

    let pinch = pinch_to_pointer_input(GesturePhase::Changed, 100.0, 150.0, 1.25);
    assert_eq!(
        pinch,
        PointerInput::Pinch {
            sample: PointerSample {
                id: INDIRECT_POINTER_ID,
                kind: PointerKind::Mouse,
                position: Origin {
                    x: px(100.0),
                    y: px(150.0),
                },
                modifiers: Modifiers::default(),
            },
            scale: 1.25,
            phase: PinchPhase::Update,
        }
    );
}

#[test]
fn translates_left_edge_back_gesture_phases_and_commit_thresholds() {
    assert_eq!(
        edge_back_events(GesturePhase::Began, 0.0, 0.0, 400.0),
        [
            Some(BackEvent::Started {
                edge: Some(BackEdge::Left),
            }),
            None,
        ]
    );
    assert_eq!(
        edge_back_events(GesturePhase::Changed, 100.0, 50.0, 400.0),
        [Some(BackEvent::Progress { progress: 0.25 }), None]
    );
    assert_eq!(edge_back_progress(-20.0, 400.0), 0.0);
    assert_eq!(edge_back_progress(600.0, 400.0), 1.0);
    assert_eq!(edge_back_progress(f64::NAN, 400.0), 0.0);
    assert_eq!(edge_back_progress(100.0, 0.0), 0.0);

    // Past 35% width commits even with zero release velocity.
    assert_eq!(
        edge_back_events(GesturePhase::Ended, 140.0, 0.0, 400.0),
        [
            Some(BackEvent::Progress { progress: 0.35 }),
            Some(BackEvent::Committed),
        ]
    );
    // Fast rightward flick past minimum distance commits before 35%.
    assert_eq!(
        edge_back_events(GesturePhase::Ended, 40.0, 500.0, 400.0),
        [
            Some(BackEvent::Progress { progress: 0.1 }),
            Some(BackEvent::Committed),
        ]
    );
    // Short slow drag cancels.
    assert_eq!(
        edge_back_events(GesturePhase::Ended, 80.0, 100.0, 400.0),
        [
            Some(BackEvent::Progress { progress: 0.2 }),
            Some(BackEvent::Cancelled),
        ]
    );
    // Fast reverse flick back toward left edge cancels even past 35%.
    assert_eq!(
        edge_back_events(GesturePhase::Ended, 200.0, -500.0, 400.0),
        [
            Some(BackEvent::Progress { progress: 0.5 }),
            Some(BackEvent::Cancelled),
        ]
    );
    assert_eq!(
        edge_back_events(GesturePhase::Cancelled, 100.0, 0.0, 400.0),
        [Some(BackEvent::Cancelled), None]
    );
}
