//! iPad pointer hover, two-finger trackpad scroll, pinch, and iOS edge-back gesture translation.
use solor::{
    BackEdge, BackEvent,
    layout::Origin,
    pointer::{
        Modifiers, PinchPhase, PointerId, PointerInput, PointerKind, PointerSample, ScrollDelta,
    },
    px,
};

/// Minimum horizontal translation in logical points before a flick can commit an edge-back drag.
const EDGE_BACK_FLICK_MIN_PX: f64 = 32.0;
/// Fraction of view width past which releasing commits an edge-back drag even without velocity.
const EDGE_BACK_COMMIT_PROGRESS: f32 = 0.35;
/// Horizontal velocity threshold in logical points per second to commit (or reject when reversed).
const EDGE_BACK_FLICK_VELOCITY: f64 = 450.0;

/// Dedicated synthetic pointer identifier for indirect mouse/trackpad hover & scroll gestures.
pub(crate) const INDIRECT_POINTER_ID: PointerId = PointerId(u64::MAX - 1);

/// Simplified `UIGestureRecognizerState` phase for pure Rust translation and unit testing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GesturePhase {
    Began,
    Changed,
    Ended,
    Cancelled,
}

fn sanitize(v: f64) -> f32 {
    if v.is_finite() { v as f32 } else { 0.0 }
}

/// Converts a `UIHoverGestureRecognizer` update into a Solor `Move` or `Leave` pointer input.
pub(crate) fn hover_to_pointer_input(phase: GesturePhase, x: f64, y: f64) -> PointerInput {
    match phase {
        GesturePhase::Began | GesturePhase::Changed => PointerInput::Move(PointerSample {
            id: INDIRECT_POINTER_ID,
            kind: PointerKind::Mouse,
            position: Origin {
                x: px(sanitize(x)),
                y: px(sanitize(y)),
            },
            modifiers: Modifiers::default(),
        }),
        GesturePhase::Ended | GesturePhase::Cancelled => PointerInput::Leave(INDIRECT_POINTER_ID),
    }
}

/// Converts an incremental trackpad/wheel scroll translation (`dx`, `dy` in logical points)
/// into a Solor `Scroll` pointer input.
pub(crate) fn scroll_to_pointer_input(x: f64, y: f64, dx: f64, dy: f64) -> Option<PointerInput> {
    let sx = sanitize(dx);
    let sy = sanitize(dy);
    if sx == 0.0 && sy == 0.0 {
        return None;
    }
    Some(PointerInput::Scroll(
        PointerSample {
            id: INDIRECT_POINTER_ID,
            kind: PointerKind::Mouse,
            position: Origin {
                x: px(sanitize(x)),
                y: px(sanitize(y)),
            },
            modifiers: Modifiers::default(),
        },
        ScrollDelta {
            x: px(-sx),
            y: px(-sy),
        },
    ))
}

/// Converts a `UIPinchGestureRecognizer` incremental scale into a Solor `Pinch` pointer input.
pub(crate) fn pinch_to_pointer_input(
    phase: GesturePhase,
    x: f64,
    y: f64,
    relative_scale: f64,
) -> PointerInput {
    let scale = if relative_scale.is_finite() && relative_scale > 0.0 {
        relative_scale as f32
    } else {
        1.0
    };
    let pinch_phase = match phase {
        GesturePhase::Began => PinchPhase::Start,
        GesturePhase::Changed => PinchPhase::Update,
        GesturePhase::Ended => PinchPhase::End,
        GesturePhase::Cancelled => PinchPhase::Cancel,
    };
    PointerInput::Pinch {
        sample: PointerSample {
            id: INDIRECT_POINTER_ID,
            kind: PointerKind::Mouse,
            position: Origin {
                x: px(sanitize(x)),
                y: px(sanitize(y)),
            },
            modifiers: Modifiers::default(),
        },
        scale,
        phase: pinch_phase,
    }
}

/// Computes normalized `[0.0, 1.0]` progress for a left-edge right-swipe gesture.
pub(crate) fn edge_back_progress(translation_x: f64, view_width: f64) -> f32 {
    if !translation_x.is_finite() || !view_width.is_finite() || view_width <= 0.0 {
        return 0.0;
    }
    (translation_x / view_width).clamp(0.0, 1.0) as f32
}

/// Decides whether releasing a left-edge right-swipe gesture should commit Back navigation.
pub(crate) fn should_commit_edge_back(
    translation_x: f64,
    velocity_x: f64,
    view_width: f64,
) -> bool {
    if !translation_x.is_finite() || !velocity_x.is_finite() || translation_x <= 0.0 {
        return false;
    }
    if velocity_x <= -EDGE_BACK_FLICK_VELOCITY {
        return false;
    }
    let progress = edge_back_progress(translation_x, view_width);
    progress >= EDGE_BACK_COMMIT_PROGRESS
        || (translation_x >= EDGE_BACK_FLICK_MIN_PX && velocity_x >= EDGE_BACK_FLICK_VELOCITY)
}

/// Translates a `UIScreenEdgePanGestureRecognizer` state transition into Solor [`BackEvent`]s.
pub(crate) fn edge_back_events(
    phase: GesturePhase,
    translation_x: f64,
    velocity_x: f64,
    view_width: f64,
) -> [Option<BackEvent>; 2] {
    match phase {
        GesturePhase::Began => [
            Some(BackEvent::Started {
                edge: Some(BackEdge::Left),
            }),
            None,
        ],
        GesturePhase::Changed => [
            Some(BackEvent::Progress {
                progress: edge_back_progress(translation_x, view_width),
            }),
            None,
        ],
        GesturePhase::Ended => {
            let progress = edge_back_progress(translation_x, view_width);
            let finish = if should_commit_edge_back(translation_x, velocity_x, view_width) {
                BackEvent::Committed
            } else {
                BackEvent::Cancelled
            };
            [Some(BackEvent::Progress { progress }), Some(finish)]
        }
        GesturePhase::Cancelled => [Some(BackEvent::Cancelled), None],
    }
}

#[cfg(target_os = "ios")]
pub(crate) use native::GestureReceivers;

#[cfg(target_os = "ios")]
mod native {
    use super::{
        GesturePhase, edge_back_events, hover_to_pointer_input, pinch_to_pointer_input,
        scroll_to_pointer_input,
    };
    use objc2::{
        DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained, sel,
    };
    use objc2_core_foundation::CGPoint;
    use objc2_foundation::{NSArray, NSObject, NSObjectProtocol};
    use objc2_ui_kit::{
        UIGestureRecognizerState, UIHoverGestureRecognizer, UIPanGestureRecognizer,
        UIPinchGestureRecognizer, UIRectEdge, UIScreenEdgePanGestureRecognizer, UIScrollTypeMask,
        UIView,
    };
    use solor::{BackEvent, pointer::PointerInput};
    use std::rc::Rc;

    fn map_state(state: UIGestureRecognizerState) -> Option<GesturePhase> {
        match state {
            UIGestureRecognizerState::Began => Some(GesturePhase::Began),
            UIGestureRecognizerState::Changed => Some(GesturePhase::Changed),
            UIGestureRecognizerState::Ended => Some(GesturePhase::Ended),
            UIGestureRecognizerState::Cancelled | UIGestureRecognizerState::Failed => {
                Some(GesturePhase::Cancelled)
            }
            _ => None,
        }
    }

    struct TargetIvars {
        view: Retained<UIView>,
        dispatch: Rc<dyn Fn(PointerInput)>,
        dispatch_back: Rc<dyn Fn(BackEvent)>,
    }

    define_class!(
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[ivars = TargetIvars]
        struct GestureTarget;

        unsafe impl NSObjectProtocol for GestureTarget {}

        impl GestureTarget {
            #[unsafe(method(handleHover:))]
            fn handle_hover(&self, recognizer: &UIHoverGestureRecognizer) {
                let Some(phase) = map_state(recognizer.state()) else {
                    return;
                };
                let loc = recognizer.locationInView(Some(&self.ivars().view));
                (self.ivars().dispatch)(hover_to_pointer_input(phase, loc.x, loc.y));
            }

            #[unsafe(method(handleScroll:))]
            fn handle_scroll(&self, recognizer: &UIPanGestureRecognizer) {
                let Some(phase) = map_state(recognizer.state()) else {
                    return;
                };
                if !matches!(phase, GesturePhase::Began | GesturePhase::Changed) {
                    return;
                }
                let view = &self.ivars().view;
                let loc = recognizer.locationInView(Some(view));
                let delta = recognizer.translationInView(Some(view));
                recognizer.setTranslation_inView(CGPoint::new(0.0, 0.0), Some(view));
                if let Some(input) = scroll_to_pointer_input(loc.x, loc.y, delta.x, delta.y) {
                    (self.ivars().dispatch)(input);
                }
            }

            #[unsafe(method(handlePinch:))]
            fn handle_pinch(&self, recognizer: &UIPinchGestureRecognizer) {
                let Some(phase) = map_state(recognizer.state()) else {
                    return;
                };
                let loc = recognizer.locationInView(Some(&self.ivars().view));
                let scale = recognizer.scale();
                recognizer.setScale(1.0);
                (self.ivars().dispatch)(pinch_to_pointer_input(phase, loc.x, loc.y, scale));
            }

            #[unsafe(method(handleEdgeBack:))]
            fn handle_edge_back(&self, recognizer: &UIScreenEdgePanGestureRecognizer) {
                let Some(phase) = map_state(recognizer.state()) else {
                    return;
                };
                let view = &self.ivars().view;
                let width = view.bounds().size.width;
                let translation = recognizer.translationInView(Some(view));
                let velocity = recognizer.velocityInView(Some(view));
                for event in edge_back_events(phase, translation.x, velocity.x, width)
                    .into_iter()
                    .flatten()
                {
                    (self.ivars().dispatch_back)(event);
                }
            }
        }
    );

    impl GestureTarget {
        fn new(
            view: Retained<UIView>,
            dispatch: Rc<dyn Fn(PointerInput)>,
            dispatch_back: Rc<dyn Fn(BackEvent)>,
            mtm: MainThreadMarker,
        ) -> Retained<Self> {
            let this = mtm.alloc::<Self>().set_ivars(TargetIvars {
                view,
                dispatch,
                dispatch_back,
            });
            #[allow(unsafe_code)]
            // SAFETY: `NSObject::init` initializes a fresh `GestureTarget` instance.
            unsafe {
                msg_send![super(this), init]
            }
        }
    }

    /// Holds UIKit gesture recognizers attached to `SolorView` for iPad hover, scroll, pinch,
    /// and iOS left-edge interactive back navigation.
    pub(crate) struct GestureReceivers {
        _target: Retained<GestureTarget>,
        _hover: Retained<UIHoverGestureRecognizer>,
        _scroll: Retained<UIPanGestureRecognizer>,
        _pinch: Retained<UIPinchGestureRecognizer>,
        edge_back: Retained<UIScreenEdgePanGestureRecognizer>,
    }

    impl GestureReceivers {
        pub(crate) fn attach(
            view: &UIView,
            dispatch: Rc<dyn Fn(PointerInput)>,
            dispatch_back: Rc<dyn Fn(BackEvent)>,
            mtm: MainThreadMarker,
        ) -> Self {
            let target = GestureTarget::new(Retained::from(view), dispatch, dispatch_back, mtm);

            #[allow(unsafe_code)]
            // SAFETY: `target` implements `handleHover:` and is retained in `GestureReceivers`.
            let hover = unsafe {
                UIHoverGestureRecognizer::initWithTarget_action(
                    mtm.alloc(),
                    Some(&target),
                    Some(sel!(handleHover:)),
                )
            };
            view.addGestureRecognizer(&hover);

            #[allow(unsafe_code)]
            // SAFETY: `target` implements `handleScroll:` and is retained in `GestureReceivers`.
            let scroll = unsafe {
                UIPanGestureRecognizer::initWithTarget_action(
                    mtm.alloc(),
                    Some(&target),
                    Some(sel!(handleScroll:)),
                )
            };
            // Restrict this pan recognizer to mouse/trackpad scroll events so finger touches
            // continue directly to `touchesBegan`/`touchesMoved`.
            scroll.setAllowedTouchTypes(&NSArray::new());
            scroll.setAllowedScrollTypesMask(UIScrollTypeMask::All);
            scroll.setCancelsTouchesInView(false);
            view.addGestureRecognizer(&scroll);

            #[allow(unsafe_code)]
            // SAFETY: `target` implements `handlePinch:` and is retained in `GestureReceivers`.
            let pinch = unsafe {
                UIPinchGestureRecognizer::initWithTarget_action(
                    mtm.alloc(),
                    Some(&target),
                    Some(sel!(handlePinch:)),
                )
            };
            pinch.setCancelsTouchesInView(false);
            view.addGestureRecognizer(&pinch);

            #[allow(unsafe_code)]
            // SAFETY: `target` implements `handleEdgeBack:` and is retained in `GestureReceivers`.
            let edge_back = unsafe {
                UIScreenEdgePanGestureRecognizer::initWithTarget_action(
                    mtm.alloc(),
                    Some(&target),
                    Some(sel!(handleEdgeBack:)),
                )
            };
            edge_back.setEdges(UIRectEdge::Left);
            edge_back.setCancelsTouchesInView(true);
            edge_back.setDelaysTouchesBegan(false);
            edge_back.setEnabled(false);
            view.addGestureRecognizer(&edge_back);

            Self {
                _target: target,
                _hover: hover,
                _scroll: scroll,
                _pinch: pinch,
                edge_back,
            }
        }

        /// Enables or disables the left-edge interactive back recognizer when idle.
        pub(crate) fn set_back_gesture_enabled(&self, enabled: bool) {
            if matches!(
                self.edge_back.state(),
                UIGestureRecognizerState::Began | UIGestureRecognizerState::Changed
            ) {
                return;
            }
            if self.edge_back.isEnabled() != enabled {
                self.edge_back.setEnabled(enabled);
            }
        }
    }
}

#[cfg(test)]
#[path = "../tests/unit/gestures.rs"]
mod tests;
