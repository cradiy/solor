//! UIKit VoiceOver bridge exposing projected Solor semantic nodes as `UIAccessibilityElement`s.
use crate::accessibility_model::{VoiceOverNode, VoiceOverProjection, VoiceOverTraits};
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained,
    runtime::AnyObject,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSArray, NSString};
use objc2_ui_kit::{
    UIAccessibilityAnnouncementNotification, UIAccessibilityElement,
    UIAccessibilityLayoutChangedNotification, UIAccessibilityPostNotification,
    UIAccessibilityTraitAdjustable, UIAccessibilityTraitButton, UIAccessibilityTraitHeader,
    UIAccessibilityTraitImage, UIAccessibilityTraitNone, UIAccessibilityTraitNotEnabled,
    UIAccessibilityTraitSelected, UIAccessibilityTraitStaticText, UIAccessibilityTraitTabBar,
    UIAccessibilityTraitToggleButton, UIAccessibilityTraitUpdatesFrequently, UIAccessibilityTraits,
    UIView,
};
use solor::{SemanticAction, SemanticNodeId, SemanticTree, SemanticUpdate};
use std::{cell::Cell, collections::HashMap, rc::Rc};

pub(crate) type SemanticActionDispatcher = Rc<dyn Fn(SemanticNodeId, SemanticAction) -> bool>;

fn to_uikit_traits(flags: VoiceOverTraits) -> UIAccessibilityTraits {
    #[allow(unsafe_code)]
    // SAFETY: All `UIAccessibilityTrait*` values are immutable UIKit static constants.
    unsafe {
        let mut mask = UIAccessibilityTraitNone;
        if flags.button {
            mask |= UIAccessibilityTraitButton;
        }
        if flags.header {
            mask |= UIAccessibilityTraitHeader;
        }
        if flags.image {
            mask |= UIAccessibilityTraitImage;
        }
        if flags.selected {
            mask |= UIAccessibilityTraitSelected;
        }
        if flags.static_text {
            mask |= UIAccessibilityTraitStaticText;
        }
        if flags.not_enabled {
            mask |= UIAccessibilityTraitNotEnabled;
        }
        if flags.adjustable {
            mask |= UIAccessibilityTraitAdjustable;
        }
        if flags.toggle_button {
            mask |= UIAccessibilityTraitToggleButton;
        }
        if flags.tab_bar {
            mask |= UIAccessibilityTraitTabBar;
        }
        if flags.updates_frequently {
            mask |= UIAccessibilityTraitUpdatesFrequently;
        }
        mask
    }
}

struct ElementIvars {
    node_id: SemanticNodeId,
    can_increment: Cell<bool>,
    can_decrement: Cell<bool>,
    can_focus: Cell<bool>,
    can_scroll_into_view: Cell<bool>,
    dispatch: SemanticActionDispatcher,
    resolve_activate: Rc<dyn Fn(SemanticNodeId) -> Option<SemanticAction>>,
}

define_class!(
    #[unsafe(super(UIAccessibilityElement))]
    #[thread_kind = MainThreadOnly]
    #[ivars = ElementIvars]
    #[name = "SolorAccessibilityElement"]
    struct SolorAccessibilityElement;

    impl SolorAccessibilityElement {
        #[unsafe(method(accessibilityActivate))]
        fn accessibility_activate(&self) -> bool {
            let ivars = self.ivars();
            match (ivars.resolve_activate)(ivars.node_id) {
                Some(action) => (ivars.dispatch)(ivars.node_id, action),
                None => false,
            }
        }

        #[unsafe(method(accessibilityIncrement))]
        fn accessibility_increment(&self) {
            let ivars = self.ivars();
            if ivars.can_increment.get() {
                let _ = (ivars.dispatch)(ivars.node_id, SemanticAction::Increment);
            }
        }

        #[unsafe(method(accessibilityDecrement))]
        fn accessibility_decrement(&self) {
            let ivars = self.ivars();
            if ivars.can_decrement.get() {
                let _ = (ivars.dispatch)(ivars.node_id, SemanticAction::Decrement);
            }
        }

        #[unsafe(method(accessibilityElementDidBecomeFocused))]
        fn accessibility_element_did_become_focused(&self) {
            let ivars = self.ivars();
            if ivars.can_scroll_into_view.get() {
                let _ = (ivars.dispatch)(ivars.node_id, SemanticAction::ScrollIntoView);
            }
            if ivars.can_focus.get() {
                let _ = (ivars.dispatch)(ivars.node_id, SemanticAction::Focus);
            }
        }
    }
);

impl SolorAccessibilityElement {
    fn new(
        container: &UIView,
        node_id: SemanticNodeId,
        dispatch: SemanticActionDispatcher,
        resolve_activate: Rc<dyn Fn(SemanticNodeId) -> Option<SemanticAction>>,
        mtm: MainThreadMarker,
    ) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(ElementIvars {
            node_id,
            can_increment: Cell::new(false),
            can_decrement: Cell::new(false),
            can_focus: Cell::new(false),
            can_scroll_into_view: Cell::new(false),
            dispatch,
            resolve_activate,
        });
        let container_obj: &AnyObject = container;
        #[allow(unsafe_code)]
        // SAFETY: `container` is the live owning `UIView` hosting this accessibility element.
        let element: Retained<Self> =
            unsafe { msg_send![super(this), initWithAccessibilityContainer: container_obj] };
        element.setIsAccessibilityElement(true);
        element
    }

    fn apply_node(&self, node: &VoiceOverNode) {
        let ivars = self.ivars();
        ivars.can_increment.set(node.can_increment);
        ivars.can_decrement.set(node.can_decrement);
        ivars.can_focus.set(node.can_focus);
        ivars.can_scroll_into_view.set(node.can_scroll_into_view);

        let label = node.label.as_deref().map(NSString::from_str);
        self.setAccessibilityLabel(label.as_deref());
        let value = node.value.as_deref().map(NSString::from_str);
        self.setAccessibilityValue(value.as_deref());
        let hint = node.hint.as_deref().map(NSString::from_str);
        self.setAccessibilityHint(hint.as_deref());
        self.setAccessibilityTraits(to_uikit_traits(node.traits));

        let frame = CGRect::new(
            CGPoint::new(
                f64::from(node.bounds.origin.x),
                f64::from(node.bounds.origin.y),
            ),
            CGSize::new(
                f64::from(node.bounds.size.width),
                f64::from(node.bounds.size.height),
            ),
        );
        self.setAccessibilityFrameInContainerSpace(frame);
    }
}

/// Manages live `UIAccessibilityElement` instances synchronized with Solor's semantic tree.
#[derive(Default)]
pub(crate) struct VoiceOverBridge {
    projection: VoiceOverProjection,
    elements: HashMap<SemanticNodeId, Retained<SolorAccessibilityElement>>,
    ordered: Vec<Retained<SolorAccessibilityElement>>,
    enabled: bool,
}

impl VoiceOverBridge {
    pub(crate) fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub(crate) fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        if !enabled {
            self.projection.clear();
            self.elements.clear();
            self.ordered.clear();
        }
    }

    pub(crate) fn resolve_activation(&self, id: SemanticNodeId) -> Option<SemanticAction> {
        self.projection.activation_action(id)
    }

    pub(crate) fn sync_tree(
        &mut self,
        container: &UIView,
        tree: SemanticTree,
        dispatch: &SemanticActionDispatcher,
        resolve_activate: &Rc<dyn Fn(SemanticNodeId) -> Option<SemanticAction>>,
        mtm: MainThreadMarker,
    ) {
        let diff = self.projection.apply_tree(tree);
        self.reconcile_uikit_elements(container, diff, dispatch, resolve_activate, mtm);
    }

    pub(crate) fn sync_update(
        &mut self,
        container: &UIView,
        update: SemanticUpdate,
        dispatch: &SemanticActionDispatcher,
        resolve_activate: &Rc<dyn Fn(SemanticNodeId) -> Option<SemanticAction>>,
        mtm: MainThreadMarker,
    ) {
        let diff = self.projection.apply_update(update);
        self.reconcile_uikit_elements(container, diff, dispatch, resolve_activate, mtm);
    }

    pub(crate) fn accessibility_elements_array(&self) -> Retained<NSArray> {
        let refs: Vec<&AnyObject> = self.ordered.iter().map(|el| &**el as &AnyObject).collect();
        NSArray::from_slice(&refs)
    }

    fn reconcile_uikit_elements(
        &mut self,
        container: &UIView,
        diff: crate::accessibility_model::AccessibilityDiff,
        dispatch: &SemanticActionDispatcher,
        resolve_activate: &Rc<dyn Fn(SemanticNodeId) -> Option<SemanticAction>>,
        mtm: MainThreadMarker,
    ) {
        let nodes = self.projection.elements();
        let mut next_ordered = Vec::with_capacity(nodes.len());
        let mut next_map = HashMap::with_capacity(nodes.len());

        for node in nodes {
            let elem = if let Some(existing) = self.elements.remove(&node.id) {
                existing
            } else {
                SolorAccessibilityElement::new(
                    container,
                    node.id,
                    dispatch.clone(),
                    resolve_activate.clone(),
                    mtm,
                )
            };
            elem.apply_node(node);
            next_ordered.push(elem.clone());
            next_map.insert(node.id, elem);
        }

        self.elements = next_map;
        self.ordered = next_ordered;

        if diff.structure_changed || diff.focus_changed.is_some() {
            let focus_arg: Option<&AnyObject> = diff
                .focus_changed
                .and_then(|id| self.elements.get(&id))
                .map(|el| &**el as &AnyObject);
            #[allow(unsafe_code)]
            // SAFETY: Posting `UIAccessibilityLayoutChangedNotification` on the main thread.
            unsafe {
                UIAccessibilityPostNotification(
                    UIAccessibilityLayoutChangedNotification,
                    focus_arg,
                );
            }
        }

        for announcement in diff.announcements {
            let ns = NSString::from_str(&announcement);
            let obj: &AnyObject = &ns;
            #[allow(unsafe_code)]
            // SAFETY: Posting `UIAccessibilityAnnouncementNotification` with an `NSString` argument.
            unsafe {
                UIAccessibilityPostNotification(UIAccessibilityAnnouncementNotification, Some(obj));
            }
        }
    }
}
