//! System haptic feedback using UIKit feedback generators.
use objc2::MainThreadMarker;
use objc2_ui_kit::{
    UIImpactFeedbackGenerator, UIImpactFeedbackStyle, UINotificationFeedbackGenerator,
    UINotificationFeedbackType, UISelectionFeedbackGenerator,
};
use solor::platform::HapticFeedback;

/// Triggers the closest UIKit haptic generator for `feedback` on the main thread.
pub(crate) fn perform_haptic(feedback: HapticFeedback, mtm: MainThreadMarker) -> bool {
    match feedback {
        HapticFeedback::Selection => {
            let generator = UISelectionFeedbackGenerator::new(mtm);
            generator.prepare();
            generator.selectionChanged();
        }
        HapticFeedback::Confirm => {
            let generator = UINotificationFeedbackGenerator::new(mtm);
            generator.prepare();
            generator.notificationOccurred(UINotificationFeedbackType::Success);
        }
        HapticFeedback::Reject => {
            let generator = UINotificationFeedbackGenerator::new(mtm);
            generator.prepare();
            generator.notificationOccurred(UINotificationFeedbackType::Error);
        }
        HapticFeedback::LongPress => {
            #[allow(deprecated)]
            let generator =
                UIImpactFeedbackGenerator::initWithStyle(mtm.alloc(), UIImpactFeedbackStyle::Heavy);
            generator.prepare();
            generator.impactOccurred();
        }
        HapticFeedback::GestureStart => {
            #[allow(deprecated)]
            let generator =
                UIImpactFeedbackGenerator::initWithStyle(mtm.alloc(), UIImpactFeedbackStyle::Light);
            generator.prepare();
            generator.impactOccurred();
        }
        HapticFeedback::GestureEnd => {
            #[allow(deprecated)]
            let generator = UIImpactFeedbackGenerator::initWithStyle(
                mtm.alloc(),
                UIImpactFeedbackStyle::Medium,
            );
            generator.prepare();
            generator.impactOccurred();
        }
    }
    true
}
