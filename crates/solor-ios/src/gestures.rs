//! iPad pointer hover, two-finger trackpad scroll, and pinch gesture translation.
use solor::{
    layout::Origin,
    pointer::{
        Modifiers, PinchPhase, PointerId, PointerInput, PointerKind, PointerSample, ScrollDelta,
    },
    px,
};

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

#[cfg(target_os = "ios")]
pub(crate) use native::GestureReceivers;

#[cfg(target_os = "ios")]
mod native {
    use super::{
        GesturePhase, hover_to_pointer_input, pinch_to_pointer_input, scroll_to_pointer_input,
    };
    use objc2::{
        DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained, sel,
    };
    use objc2_core_foundation::CGPoint;
    use objc2_foundation::{NSArray, NSObject, NSObjectProtocol};
    use objc2_ui_kit::{
        UIGestureRecognizerState, UIHoverGestureRecognizer, UIPanGestureRecognizer,
        UIPinchGestureRecognizer, UIScrollTypeMask, UIView,
    };
    use solor::pointer::PointerInput;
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
        }
    );

    impl GestureTarget {
        fn new(
            view: Retained<UIView>,
            dispatch: Rc<dyn Fn(PointerInput)>,
            mtm: MainThreadMarker,
        ) -> Retained<Self> {
            let this = mtm
                .alloc::<Self>()
                .set_ivars(TargetIvars { view, dispatch });
            #[allow(unsafe_code)]
            // SAFETY: `NSObject::init` initializes a fresh `GestureTarget` instance.
            unsafe {
                msg_send![super(this), init]
            }
        }
    }

    /// Holds UIKit gesture recognizers attached to `SolorView` for iPad hover, scroll, and pinch.
    pub(crate) struct GestureReceivers {
        _target: Retained<GestureTarget>,
        _hover: Retained<UIHoverGestureRecognizer>,
        _scroll: Retained<UIPanGestureRecognizer>,
        _pinch: Retained<UIPinchGestureRecognizer>,
    }

    impl GestureReceivers {
        pub(crate) fn attach(
            view: &UIView,
            dispatch: Rc<dyn Fn(PointerInput)>,
            mtm: MainThreadMarker,
        ) -> Self {
            let target = GestureTarget::new(Retained::from(view), dispatch, mtm);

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

            Self {
                _target: target,
                _hover: hover,
                _scroll: scroll,
                _pinch: pinch,
            }
        }
    }
}

#[cfg(test)]
#[path = "../tests/unit/gestures.rs"]
mod tests;
