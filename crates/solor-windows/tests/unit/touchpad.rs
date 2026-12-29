use super::*;

#[test]
fn scroll_then_pinch_does_not_scroll_around_the_zoom_center() {
    let sample = PointerSample {
        id: input::MOUSE,
        kind: PointerKind::Mouse,
        position: Default::default(),
        modifiers: Default::default(),
    };
    let mut gesture = Gesture::default();
    let mut events = Vec::new();
    for (scale, x, y) in [(1., -3., 6.), (1.25, -12., -8.), (1., 3., 5.), (1., 0., 0.)] {
        gesture.update(sample, 1.5, [scale, 0., 0., scale, x, y], |event| {
            events.push(event)
        });
    }
    assert_eq!(
        events,
        [
            PointerInput::Scroll(
                sample,
                ScrollDelta {
                    x: px(2.),
                    y: px(-4.)
                }
            ),
            PointerInput::Pinch {
                sample,
                scale: 1.,
                phase: PinchPhase::Start
            },
            PointerInput::Pinch {
                sample,
                scale: 1.25,
                phase: PinchPhase::Update
            },
            PointerInput::Pinch {
                sample,
                scale: 0.8,
                phase: PinchPhase::Update
            },
        ]
    );
}
