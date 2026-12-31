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
