//! iPadOS external mouse/trackpad pointer style mapping via `UIPointerInteraction`.
use solor::style::Cursor;

/// Normalized iPadOS pointer style derived from [`Cursor`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum IosPointerStyle {
    /// Use the default system iPadOS pointer.
    #[default]
    Default,
    /// Hide the hardware pointer while hovering this view.
    Hidden,
    /// Vertical I-beam for horizontal text selection.
    BeamVertical,
    /// Horizontal I-beam for vertical text selection.
    BeamHorizontal,
}

/// Maps a Solor [`Cursor`] to an [`IosPointerStyle`].
pub(crate) const fn map_cursor(cursor: Cursor) -> IosPointerStyle {
    match cursor {
        Cursor::None => IosPointerStyle::Hidden,
        Cursor::Text => IosPointerStyle::BeamVertical,
        Cursor::VerticalText => IosPointerStyle::BeamHorizontal,
        _ => IosPointerStyle::Default,
    }
}

/// Tracks the last applied [`IosPointerStyle`] and reports when invalidation is required.
#[derive(Default)]
pub(crate) struct PointerCursorState {
    applied: IosPointerStyle,
}

impl PointerCursorState {
    /// Updates the desired cursor and returns `true` if the iPadOS pointer style changed.
    pub(crate) fn update(&mut self, cursor: Cursor) -> bool {
        let next = map_cursor(cursor);
        if self.applied == next {
            false
        } else {
            self.applied = next;
            true
        }
    }

    /// Returns the currently applied [`IosPointerStyle`].
    #[cfg_attr(not(target_os = "ios"), allow(dead_code))]
    pub(crate) fn style(&self) -> IosPointerStyle {
        self.applied
    }
}

#[cfg(target_os = "ios")]
pub(crate) use native::PointerCursorBridge;

#[cfg(target_os = "ios")]
mod native {
    use super::{IosPointerStyle, PointerCursorState};
    use objc2::{
        DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained,
        runtime::ProtocolObject,
    };
    use objc2_foundation::{NSObject, NSObjectProtocol};
    use objc2_ui_kit::{
        UIAxis, UIPointerInteraction, UIPointerInteractionDelegate, UIPointerRegion,
        UIPointerRegionRequest, UIPointerShape, UIPointerStyle, UIView,
    };
    use solor::style::Cursor;
    use std::cell::Cell;

    const DEFAULT_BEAM_LENGTH: f64 = 20.0;

    struct DelegateIvars {
        style: Cell<IosPointerStyle>,
    }

    define_class!(
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[ivars = DelegateIvars]
        struct PointerDelegate;

        unsafe impl NSObjectProtocol for PointerDelegate {}

        unsafe impl UIPointerInteractionDelegate for PointerDelegate {
            #[unsafe(method_id(pointerInteraction:regionForRequest:defaultRegion:))]
            fn region_for_request(
                &self,
                _interaction: &UIPointerInteraction,
                _request: &UIPointerRegionRequest,
                default_region: &UIPointerRegion,
            ) -> Option<Retained<UIPointerRegion>> {
                Some(Retained::from(default_region))
            }

            #[unsafe(method_id(pointerInteraction:styleForRegion:))]
            fn style_for_region(
                &self,
                _interaction: &UIPointerInteraction,
                _region: &UIPointerRegion,
            ) -> Option<Retained<UIPointerStyle>> {
                build_pointer_style(self.ivars().style.get(), MainThreadMarker::from(self))
            }
        }
    );

    fn build_pointer_style(
        style: IosPointerStyle,
        mtm: MainThreadMarker,
    ) -> Option<Retained<UIPointerStyle>> {
        match style {
            IosPointerStyle::Default => None,
            IosPointerStyle::Hidden => Some(UIPointerStyle::hiddenPointerStyle(mtm)),
            IosPointerStyle::BeamVertical => {
                let shape = UIPointerShape::beamWithPreferredLength_axis(
                    DEFAULT_BEAM_LENGTH,
                    UIAxis::Vertical,
                    mtm,
                );
                Some(UIPointerStyle::styleWithShape_constrainedAxes(
                    &shape,
                    UIAxis::Neither,
                ))
            }
            IosPointerStyle::BeamHorizontal => {
                let shape = UIPointerShape::beamWithPreferredLength_axis(
                    DEFAULT_BEAM_LENGTH,
                    UIAxis::Horizontal,
                    mtm,
                );
                Some(UIPointerStyle::styleWithShape_constrainedAxes(
                    &shape,
                    UIAxis::Neither,
                ))
            }
        }
    }

    impl PointerDelegate {
        fn new(mtm: MainThreadMarker) -> Retained<Self> {
            let this = mtm.alloc::<Self>().set_ivars(DelegateIvars {
                style: Cell::new(IosPointerStyle::Default),
            });
            #[allow(unsafe_code)]
            // SAFETY: `NSObject::init` initializes a freshly allocated `PointerDelegate`.
            unsafe {
                msg_send![super(this), init]
            }
        }
    }

    /// Owns the `UIPointerInteraction` attached to `SolorView` for iPadOS cursor updates.
    pub(crate) struct PointerCursorBridge {
        delegate: Retained<PointerDelegate>,
        interaction: Retained<UIPointerInteraction>,
        state: PointerCursorState,
    }

    impl PointerCursorBridge {
        /// Attaches a `UIPointerInteraction` to `view`.
        pub(crate) fn attach(view: &UIView, mtm: MainThreadMarker) -> Self {
            let delegate = PointerDelegate::new(mtm);
            let proto: &ProtocolObject<dyn UIPointerInteractionDelegate> =
                ProtocolObject::from_ref(&*delegate);
            let interaction = UIPointerInteraction::initWithDelegate(mtm.alloc(), Some(proto));
            view.addInteraction(ProtocolObject::from_ref(&*interaction));
            Self {
                delegate,
                interaction,
                state: PointerCursorState::default(),
            }
        }

        /// Syncs the requested Solor [`Cursor`] to iPadOS, invalidating only on style changes.
        pub(crate) fn sync(&mut self, cursor: Cursor) {
            if self.state.update(cursor) {
                self.delegate.ivars().style.set(self.state.style());
                self.interaction.invalidate();
            }
        }
    }
}

#[cfg(test)]
#[path = "../tests/unit/cursor.rs"]
mod tests;
