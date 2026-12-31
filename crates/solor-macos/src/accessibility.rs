//! macOS `NSAccessibility` tree bridge, semantic mapping, and live notifications.
use crate::window::WindowRecord;
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, Message as _, define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, Sel},
};
use objc2_app_kit::{
    NSAccessibilityAnnouncementKey, NSAccessibilityAnnouncementRequestedNotification,
    NSAccessibilityButtonRole, NSAccessibilityCellRole, NSAccessibilityCheckBoxRole,
    NSAccessibilityComboBoxRole, NSAccessibilityDialogSubrole, NSAccessibilityElement,
    NSAccessibilityFocusedUIElementChangedNotification, NSAccessibilityGroupRole,
    NSAccessibilityHelpTagRole, NSAccessibilityImageRole, NSAccessibilityIncrementorRole,
    NSAccessibilityLayoutChangedNotification, NSAccessibilityListRole, NSAccessibilityMenuItemRole,
    NSAccessibilityMenuRole, NSAccessibilityOrientation, NSAccessibilityOutlineRole,
    NSAccessibilityOutlineRowSubrole, NSAccessibilityPostNotification,
    NSAccessibilityPostNotificationWithUserInfo, NSAccessibilityPriorityKey,
    NSAccessibilityPriorityLevel, NSAccessibilityProgressIndicatorRole,
    NSAccessibilityRadioButtonRole, NSAccessibilityRole, NSAccessibilityRowRole,
    NSAccessibilityScrollAreaRole, NSAccessibilitySecureTextFieldSubrole,
    NSAccessibilitySelectedTextChangedNotification, NSAccessibilitySliderRole,
    NSAccessibilityStaticTextRole, NSAccessibilitySubrole, NSAccessibilitySwitchSubrole,
    NSAccessibilityTabButtonSubrole, NSAccessibilityTabGroupRole, NSAccessibilityTableRole,
    NSAccessibilityTableRowSubrole, NSAccessibilityTextAreaRole, NSAccessibilityTextFieldRole,
    NSAccessibilityTitleChangedNotification, NSAccessibilityToolbarRole,
    NSAccessibilityUIElementDestroyedNotification, NSAccessibilityValueChangedNotification, NSView,
};
use objc2_foundation::{
    NSArray, NSDictionary, NSInteger, NSNotFound, NSNumber, NSObjectProtocol, NSPoint, NSRange,
    NSRect, NSString,
};
use solor::{
    Checked, LiveRegion, Orientation, Role, SemanticAction, SemanticActionKind, SemanticNode,
    SemanticNodeId, SemanticTree, SemanticUpdate, layout::Origin, platform::SurfaceRect,
    text::TextSelection,
};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    rc::Weak,
};

pub(crate) fn is_redacted(node: &SemanticNode) -> bool {
    node.redacted || node.role == Role::PasswordInput
}

pub(crate) fn is_text_role(role: Role) -> bool {
    matches!(
        role,
        Role::TextInput | Role::TextArea | Role::PasswordInput | Role::TextRun
    )
}

pub(crate) fn checked_to_number(checked: Checked) -> i64 {
    match checked {
        Checked::Unchecked => 0,
        Checked::Checked => 1,
        Checked::Mixed => 2,
    }
}

pub(crate) fn ns_role_and_subrole(
    role: Role,
) -> (
    &'static NSAccessibilityRole,
    Option<&'static NSAccessibilitySubrole>,
) {
    #[allow(unsafe_code)]
    // SAFETY: All `NSAccessibility*Role` and `NSAccessibility*Subrole` statics are immutable AppKit constants.
    unsafe {
        match role {
            Role::Window
            | Role::Application
            | Role::Group
            | Role::Region
            | Role::TabPanel
            | Role::ListItem => (NSAccessibilityGroupRole, None),
            // AppKit only exports NSAccessibilityHeadingRole on macOS 26 and later.
            Role::Heading => (objc2_foundation::ns_string!("AXHeading"), None),
            Role::Button | Role::ColumnHeader => (NSAccessibilityButtonRole, None),
            Role::CheckBox => (NSAccessibilityCheckBoxRole, None),
            Role::Switch => (
                NSAccessibilityCheckBoxRole,
                Some(NSAccessibilitySwitchSubrole),
            ),
            Role::Radio => (NSAccessibilityRadioButtonRole, None),
            Role::TextInput => (NSAccessibilityTextFieldRole, None),
            Role::TextArea => (NSAccessibilityTextAreaRole, None),
            Role::PasswordInput => (
                NSAccessibilityTextFieldRole,
                Some(NSAccessibilitySecureTextFieldSubrole),
            ),
            Role::Slider => (NSAccessibilitySliderRole, None),
            Role::SpinButton => (NSAccessibilityIncrementorRole, None),
            Role::ProgressBar => (NSAccessibilityProgressIndicatorRole, None),
            Role::List | Role::ListBox => (NSAccessibilityListRole, None),
            Role::ListBoxOption | Role::Status | Role::Alert | Role::Label | Role::TextRun => {
                (NSAccessibilityStaticTextRole, None)
            }
            Role::Tree => (NSAccessibilityOutlineRole, None),
            Role::TreeItem => (
                NSAccessibilityRowRole,
                Some(NSAccessibilityOutlineRowSubrole),
            ),
            Role::TabList => (NSAccessibilityTabGroupRole, None),
            Role::Tab => (
                NSAccessibilityRadioButtonRole,
                Some(NSAccessibilityTabButtonSubrole),
            ),
            Role::Table => (NSAccessibilityTableRole, None),
            Role::Row => (NSAccessibilityRowRole, Some(NSAccessibilityTableRowSubrole)),
            Role::Cell => (NSAccessibilityCellRole, None),
            Role::Toolbar => (NSAccessibilityToolbarRole, None),
            Role::Tooltip => (NSAccessibilityHelpTagRole, None),
            Role::Dialog | Role::AlertDialog => {
                (NSAccessibilityGroupRole, Some(NSAccessibilityDialogSubrole))
            }
            Role::Menu => (NSAccessibilityMenuRole, None),
            Role::MenuItem => (NSAccessibilityMenuItemRole, None),
            Role::ComboBox => (NSAccessibilityComboBoxRole, None),
            Role::Image => (NSAccessibilityImageRole, None),
            Role::ScrollView => (NSAccessibilityScrollAreaRole, None),
        }
    }
}

pub(crate) fn utf8_selection_to_utf16_range(text: &str, selection: TextSelection) -> NSRange {
    let range = selection.range();
    let start_byte = range.start.min(text.len());
    let end_byte = range.end.min(text.len()).max(start_byte);

    let mut utf16_start = 0usize;
    let mut utf16_end = 0usize;
    for (idx, ch) in text.char_indices() {
        let len16 = ch.len_utf16();
        if idx < start_byte {
            utf16_start += len16;
        }
        if idx < end_byte {
            utf16_end += len16;
        } else {
            break;
        }
    }
    NSRange::new(utf16_start, utf16_end.saturating_sub(utf16_start))
}

pub(crate) fn utf16_range_to_utf8_selection(text: &str, range: NSRange) -> TextSelection {
    if range.location == NSNotFound as usize {
        return TextSelection::caret(text.len());
    }
    let start_u16 = range.location;
    let end_u16 = start_u16.saturating_add(range.length);
    let mut u16_pos = 0usize;
    let mut start_byte = None;
    let mut end_byte = None;
    for (idx, ch) in text.char_indices() {
        if u16_pos >= start_u16 && start_byte.is_none() {
            start_byte = Some(idx);
        }
        if u16_pos >= end_u16 && end_byte.is_none() {
            end_byte = Some(idx);
            break;
        }
        u16_pos += ch.len_utf16();
    }
    let start = start_byte.unwrap_or(text.len());
    let end = end_byte.unwrap_or(text.len()).max(start);
    TextSelection {
        anchor: start,
        head: end,
    }
}

pub(crate) fn live_region_text(node: &SemanticNode) -> Option<String> {
    if node.live == LiveRegion::Off || is_redacted(node) {
        return None;
    }
    let text = node
        .label
        .as_deref()
        .filter(|s| !s.is_empty())
        .or_else(|| node.value.as_deref().filter(|s| !s.is_empty()))?;
    Some(text.to_owned())
}

pub(crate) fn press_action_for_node(node: &SemanticNode) -> Option<SemanticAction> {
    if node.disabled {
        return None;
    }
    if node.actions.contains(&SemanticActionKind::Click) {
        Some(SemanticAction::Click)
    } else if node.expanded == Some(true) && node.actions.contains(&SemanticActionKind::Collapse) {
        Some(SemanticAction::Collapse)
    } else if node.actions.contains(&SemanticActionKind::Expand) {
        Some(SemanticAction::Expand)
    } else {
        None
    }
}

pub(crate) fn selector_allowed_for_node(node: &SemanticNode, selector_name: &str) -> bool {
    let has = |kind: SemanticActionKind| node.actions.contains(&kind);
    match selector_name {
        "accessibilityPerformPress" => {
            !node.disabled
                && (has(SemanticActionKind::Click)
                    || has(SemanticActionKind::Expand)
                    || has(SemanticActionKind::Collapse))
        }
        "accessibilityPerformIncrement" => !node.disabled && has(SemanticActionKind::Increment),
        "accessibilityPerformDecrement" => !node.disabled && has(SemanticActionKind::Decrement),
        "setAccessibilityFocused:" => {
            !node.disabled
                && (node.focusable
                    || has(SemanticActionKind::Focus)
                    || has(SemanticActionKind::Blur))
        }
        "setAccessibilityValue:" => {
            !node.disabled
                && !node.read_only
                && (has(SemanticActionKind::SetValue) || has(SemanticActionKind::SetNumericValue))
        }
        "setAccessibilitySelectedTextRange:" => {
            !is_redacted(node) && !node.disabled && has(SemanticActionKind::SetTextSelection)
        }
        "accessibilityMinValue" => node.min_value.is_some(),
        "accessibilityMaxValue" => node.max_value.is_some(),
        "accessibilityOrientation" => node.orientation.is_some(),
        "accessibilityDisclosureLevel" => node.level.is_some(),
        "isAccessibilitySelected" => node.selected.is_some(),
        "isAccessibilityExpanded" => node.expanded.is_some(),
        "accessibilityPlaceholderValue" => node.placeholder.is_some(),
        "accessibilityNumberOfCharacters"
        | "accessibilitySelectedText"
        | "accessibilitySelectedTextRange" => is_text_role(node.role) && !is_redacted(node),
        _ => true,
    }
}

fn supports_label_folding(node: &SemanticNode) -> bool {
    node.label.is_none()
        && matches!(
            node.role,
            Role::Button
                | Role::Heading
                | Role::CheckBox
                | Role::Switch
                | Role::Radio
                | Role::Tab
                | Role::MenuItem
        )
}

fn is_foldable_label(
    child: &SemanticNode,
    nodes: &HashMap<SemanticNodeId, SemanticNode>,
    referenced_targets: &HashSet<SemanticNodeId>,
) -> bool {
    child.role == Role::Label
        && !is_redacted(child)
        && !child.focusable
        && child.automation_id.is_none()
        && child.actions.is_empty()
        && child.live == LiveRegion::Off
        && !referenced_targets.contains(&child.id)
        && child.children.iter().all(|grandchild| {
            nodes
                .get(grandchild)
                .is_none_or(|g| g.role == Role::TextRun)
        })
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct AccessibilityDiff {
    pub(crate) added: Vec<SemanticNodeId>,
    pub(crate) removed: Vec<SemanticNodeId>,
    pub(crate) value_changed: Vec<SemanticNodeId>,
    pub(crate) title_changed: Vec<SemanticNodeId>,
    pub(crate) selection_changed: Vec<SemanticNodeId>,
    pub(crate) focus_changed: Option<Option<SemanticNodeId>>,
    pub(crate) announcements: Vec<(String, LiveRegion)>,
    pub(crate) layout_changed: bool,
}

#[derive(Default)]
pub(crate) struct MacAccessibilityState {
    root: Option<SemanticNodeId>,
    nodes: HashMap<SemanticNodeId, SemanticNode>,
    parents: HashMap<SemanticNodeId, SemanticNodeId>,
    folded_into_parent: HashMap<SemanticNodeId, SemanticNodeId>,
    effective_labels: HashMap<SemanticNodeId, String>,
    exposed: HashSet<SemanticNodeId>,
    focused: Option<SemanticNodeId>,
}

impl MacAccessibilityState {
    pub(crate) fn apply_initial(&mut self, tree: SemanticTree) -> AccessibilityDiff {
        self.clear();
        let mut diff = AccessibilityDiff::default();
        self.root = Some(tree.root);
        self.focused = tree.focused;
        self.nodes = tree.nodes;
        self.rebuild_projection();
        if let Some(focused) = self.focused() {
            diff.focus_changed = Some(Some(focused));
        }
        diff.added = self.exposed.iter().copied().collect();
        for &id in &self.exposed {
            if let Some(node) = self.nodes.get(&id)
                && let Some(text) = live_region_text(node)
            {
                diff.announcements.push((text, node.live));
            }
        }
        diff.layout_changed = !self.exposed.is_empty();
        diff
    }

    pub(crate) fn apply_update(&mut self, update: SemanticUpdate) -> AccessibilityDiff {
        let mut diff = AccessibilityDiff::default();
        let prev_exposed = self.exposed.clone();
        let prev_effective_labels = self.effective_labels.clone();
        let prev_focused = self.focused.filter(|id| prev_exposed.contains(id));

        if self.root != Some(update.root) {
            self.root = Some(update.root);
            diff.layout_changed = true;
        }
        for id in &update.removed {
            self.nodes.remove(id);
        }
        if !update.removed.is_empty() {
            diff.layout_changed = true;
        }

        for node in update.updated {
            let id = node.id;
            match self.nodes.get(&id) {
                None => {
                    diff.layout_changed = true;
                    if let Some(text) = live_region_text(&node) {
                        diff.announcements.push((text, node.live));
                    }
                }
                Some(prev) => {
                    if prev.children != node.children || prev.bounds != node.bounds {
                        diff.layout_changed = true;
                    }
                    let value_modified = if is_redacted(&node) {
                        is_redacted(prev) != is_redacted(&node)
                    } else {
                        prev.value != node.value
                            || prev.numeric_value != node.numeric_value
                            || prev.checked != node.checked
                    };
                    if value_modified {
                        diff.value_changed.push(id);
                    }
                    if !is_redacted(&node) && prev.text_selection != node.text_selection {
                        diff.selection_changed.push(id);
                    }
                    if let Some(text) = live_region_text(&node)
                        && live_region_text(prev).as_ref() != Some(&text)
                    {
                        diff.announcements.push((text, node.live));
                    }
                }
            }
            self.nodes.insert(id, node);
        }

        self.rebuild_projection();

        diff.removed = prev_exposed
            .iter()
            .filter(|id| !self.exposed.contains(id))
            .copied()
            .collect();
        diff.added = self
            .exposed
            .iter()
            .filter(|id| !prev_exposed.contains(id))
            .copied()
            .collect();
        if !diff.added.is_empty() || !diff.removed.is_empty() {
            diff.layout_changed = true;
        }
        diff.title_changed = self
            .exposed
            .iter()
            .copied()
            .filter(|id| {
                prev_exposed.contains(id)
                    && prev_effective_labels.get(id) != self.effective_labels.get(id)
            })
            .collect();
        diff.value_changed.retain(|id| self.exposed.contains(id));
        diff.selection_changed
            .retain(|id| self.exposed.contains(id));

        self.focused = update.focused;
        let new_focused = self.focused.filter(|id| self.exposed.contains(id));
        if prev_focused != new_focused {
            diff.focus_changed = Some(new_focused);
        }

        diff
    }

    pub(crate) fn clear(&mut self) -> Vec<SemanticNodeId> {
        let removed = self.exposed.drain().collect();
        self.root = None;
        self.nodes.clear();
        self.parents.clear();
        self.folded_into_parent.clear();
        self.effective_labels.clear();
        self.focused = None;
        removed
    }

    pub(crate) fn effective_label(&self, id: SemanticNodeId) -> Option<&str> {
        self.effective_labels.get(&id).map(String::as_str)
    }

    pub(crate) fn visible_children(&self, id: SemanticNodeId) -> Vec<SemanticNodeId> {
        self.nodes.get(&id).map_or_else(Vec::new, |node| {
            node.children
                .iter()
                .copied()
                .filter(|child_id| self.exposed.contains(child_id))
                .collect()
        })
    }

    pub(crate) fn root_children(&self) -> Vec<SemanticNodeId> {
        let Some(root_id) = self.root else {
            return Vec::new();
        };
        let Some(root_node) = self.nodes.get(&root_id) else {
            return Vec::new();
        };
        if root_node.role == Role::Window {
            root_node
                .children
                .iter()
                .copied()
                .filter(|id| self.exposed.contains(id))
                .collect()
        } else if self.exposed.contains(&root_id) {
            vec![root_id]
        } else {
            Vec::new()
        }
    }

    pub(crate) fn parent_of(&self, id: SemanticNodeId) -> Option<SemanticNodeId> {
        let parent_id = self.parents.get(&id).copied()?;
        let parent_node = self.nodes.get(&parent_id)?;
        (parent_node.role != Role::Window).then_some(parent_id)
    }

    pub(crate) fn node(&self, id: SemanticNodeId) -> Option<&SemanticNode> {
        self.nodes.get(&id)
    }

    pub(crate) fn focused(&self) -> Option<SemanticNodeId> {
        self.focused.filter(|id| self.exposed.contains(id))
    }

    pub(crate) fn hit_test(&self, point: Origin) -> Option<SemanticNodeId> {
        for child_id in self.root_children().into_iter().rev() {
            if let Some(hit) = self.hit_test_subtree(child_id, point) {
                return Some(hit);
            }
        }
        None
    }

    fn hit_test_subtree(&self, id: SemanticNodeId, point: Origin) -> Option<SemanticNodeId> {
        let node = self.nodes.get(&id)?;
        for child_id in node.children.iter().rev().copied() {
            if self.exposed.contains(&child_id)
                && let Some(hit) = self.hit_test_subtree(child_id, point)
            {
                return Some(hit);
            }
        }
        node.bounds
            .is_some_and(|bounds| rect_contains(bounds, point))
            .then_some(id)
    }

    fn rebuild_projection(&mut self) {
        self.parents.clear();
        self.folded_into_parent.clear();
        self.effective_labels.clear();
        self.exposed.clear();

        let mut referenced_targets = HashSet::new();
        for sem in self.nodes.values() {
            for target in [sem.labelled_by, sem.described_by, sem.controls]
                .into_iter()
                .flatten()
            {
                referenced_targets.insert(target);
            }
        }

        for (&id, sem) in &self.nodes {
            if !supports_label_folding(sem) {
                continue;
            }
            for &child_id in &sem.children {
                let Some(child) = self.nodes.get(&child_id) else {
                    continue;
                };
                if is_foldable_label(child, &self.nodes, &referenced_targets) {
                    self.folded_into_parent.insert(child_id, id);
                }
            }
        }

        for (&id, node) in &self.nodes {
            if node.role != Role::TextRun && !self.folded_into_parent.contains_key(&id) {
                self.exposed.insert(id);
            }
        }

        for &parent_id in &self.exposed {
            let Some(node) = self.nodes.get(&parent_id) else {
                continue;
            };
            for &child_id in &node.children {
                if self.exposed.contains(&child_id) {
                    self.parents.insert(child_id, parent_id);
                }
            }
        }

        for &id in &self.exposed {
            let Some(sem) = self.nodes.get(&id) else {
                continue;
            };
            if let Some(label) = sem.label.as_deref().filter(|s| !s.is_empty()) {
                self.effective_labels.insert(id, label.to_owned());
            } else if supports_label_folding(sem) {
                let mut parts = Vec::new();
                for &child_id in &sem.children {
                    if self.folded_into_parent.get(&child_id) == Some(&id)
                        && let Some(child) = self.nodes.get(&child_id)
                        && !is_redacted(child)
                        && let Some(text) = child
                            .label
                            .as_deref()
                            .or(child.value.as_deref())
                            .filter(|s| !s.is_empty())
                    {
                        parts.push(text);
                    }
                }
                if !parts.is_empty() {
                    self.effective_labels.insert(id, parts.join(" "));
                }
            }
        }
    }
}

fn rect_contains(bounds: SurfaceRect, point: Origin) -> bool {
    let x = f64::from(point.x);
    let y = f64::from(point.y);
    let rx = f64::from(bounds.origin.x);
    let ry = f64::from(bounds.origin.y);
    let rw = f64::from(bounds.size.width);
    let rh = f64::from(bounds.size.height);
    x >= rx && x < rx + rw && y >= ry && y < ry + rh
}

pub(crate) struct AccessibilityElementIvars {
    node_id: Cell<SemanticNodeId>,
    record: RefCell<Weak<RefCell<WindowRecord>>>,
}

define_class!(
    #[unsafe(super(NSAccessibilityElement))]
    #[thread_kind = MainThreadOnly]
    #[ivars = AccessibilityElementIvars]
    pub(crate) struct SolorAccessibilityElement;

    unsafe impl NSObjectProtocol for SolorAccessibilityElement {}

    impl SolorAccessibilityElement {
        #[unsafe(method(isAccessibilityElement))]
        fn is_accessibility_element(&self) -> bool {
            self.impl_is_accessibility_element()
        }

        #[unsafe(method_id(accessibilityRole))]
        fn accessibility_role(&self) -> Option<Retained<NSAccessibilityRole>> {
            self.impl_accessibility_role()
        }

        #[unsafe(method_id(accessibilitySubrole))]
        fn accessibility_subrole(&self) -> Option<Retained<NSAccessibilitySubrole>> {
            self.impl_accessibility_subrole()
        }

        #[unsafe(method_id(accessibilityLabel))]
        fn accessibility_label(&self) -> Option<Retained<NSString>> {
            self.impl_accessibility_label()
        }

        #[unsafe(method_id(accessibilityTitle))]
        fn accessibility_title(&self) -> Option<Retained<NSString>> {
            self.impl_accessibility_title()
        }

        #[unsafe(method_id(accessibilityHelp))]
        fn accessibility_help(&self) -> Option<Retained<NSString>> {
            self.impl_accessibility_help()
        }

        #[unsafe(method_id(accessibilityIdentifier))]
        fn accessibility_identifier(&self) -> Option<Retained<NSString>> {
            self.impl_accessibility_identifier()
        }

        #[unsafe(method_id(accessibilityPlaceholderValue))]
        fn accessibility_placeholder_value(&self) -> Option<Retained<NSString>> {
            self.impl_accessibility_placeholder_value()
        }

        #[unsafe(method_id(accessibilityValue))]
        fn accessibility_value(&self) -> Option<Retained<AnyObject>> {
            self.impl_accessibility_value()
        }

        #[unsafe(method_id(accessibilityMinValue))]
        fn accessibility_min_value(&self) -> Option<Retained<AnyObject>> {
            self.impl_accessibility_min_value()
        }

        #[unsafe(method_id(accessibilityMaxValue))]
        fn accessibility_max_value(&self) -> Option<Retained<AnyObject>> {
            self.impl_accessibility_max_value()
        }

        #[unsafe(method(isAccessibilityEnabled))]
        fn is_accessibility_enabled(&self) -> bool {
            self.impl_is_accessibility_enabled()
        }

        #[unsafe(method(isAccessibilityFocused))]
        fn is_accessibility_focused(&self) -> bool {
            self.impl_is_accessibility_focused()
        }

        #[unsafe(method(isAccessibilitySelected))]
        fn is_accessibility_selected(&self) -> bool {
            self.impl_is_accessibility_selected()
        }

        #[unsafe(method(isAccessibilityExpanded))]
        fn is_accessibility_expanded(&self) -> bool {
            self.impl_is_accessibility_expanded()
        }

        #[unsafe(method(accessibilityOrientation))]
        fn accessibility_orientation(&self) -> NSAccessibilityOrientation {
            self.impl_accessibility_orientation()
        }

        #[unsafe(method(accessibilityDisclosureLevel))]
        fn accessibility_disclosure_level(&self) -> NSInteger {
            self.impl_accessibility_disclosure_level()
        }

        #[unsafe(method(accessibilityFrame))]
        fn accessibility_frame(&self) -> NSRect {
            self.impl_accessibility_frame()
        }

        #[unsafe(method_id(accessibilityParent))]
        fn accessibility_parent(&self) -> Option<Retained<AnyObject>> {
            self.impl_accessibility_parent()
        }

        #[unsafe(method_id(accessibilityChildren))]
        fn accessibility_children(&self) -> Option<Retained<NSArray>> {
            self.impl_accessibility_children()
        }

        #[unsafe(method_id(accessibilityWindow))]
        fn accessibility_window(&self) -> Option<Retained<AnyObject>> {
            self.impl_accessibility_window()
        }

        #[unsafe(method_id(accessibilityTopLevelUIElement))]
        fn accessibility_top_level_ui_element(&self) -> Option<Retained<AnyObject>> {
            self.impl_accessibility_window()
        }

        #[unsafe(method_id(accessibilityHitTest:))]
        fn accessibility_hit_test(&self, point: NSPoint) -> Option<Retained<AnyObject>> {
            self.impl_accessibility_hit_test(point)
        }

        #[unsafe(method(accessibilityNumberOfCharacters))]
        fn accessibility_number_of_characters(&self) -> NSInteger {
            self.impl_accessibility_number_of_characters()
        }

        #[unsafe(method_id(accessibilitySelectedText))]
        fn accessibility_selected_text(&self) -> Option<Retained<NSString>> {
            self.impl_accessibility_selected_text()
        }

        #[unsafe(method(accessibilitySelectedTextRange))]
        fn accessibility_selected_text_range(&self) -> NSRange {
            self.impl_accessibility_selected_text_range()
        }

        #[unsafe(method(isAccessibilitySelectorAllowed:))]
        fn is_accessibility_selector_allowed(&self, selector: Sel) -> bool {
            self.impl_is_selector_allowed(selector)
        }

        #[unsafe(method(accessibilityPerformPress))]
        fn accessibility_perform_press(&self) -> bool {
            self.impl_perform_press()
        }

        #[unsafe(method(accessibilityPerformIncrement))]
        fn accessibility_perform_increment(&self) -> bool {
            self.impl_perform_simple_action(SemanticAction::Increment)
        }

        #[unsafe(method(accessibilityPerformDecrement))]
        fn accessibility_perform_decrement(&self) -> bool {
            self.impl_perform_simple_action(SemanticAction::Decrement)
        }

        #[unsafe(method(setAccessibilityFocused:))]
        fn set_accessibility_focused(&self, focused: bool) {
            self.impl_set_focused(focused);
        }

        #[unsafe(method(setAccessibilityValue:))]
        fn set_accessibility_value(&self, value: Option<&AnyObject>) {
            self.impl_set_value(value);
        }

        #[unsafe(method(setAccessibilitySelectedTextRange:))]
        fn set_accessibility_selected_text_range(&self, range: NSRange) {
            self.impl_set_selected_text_range(range);
        }
    }
);

impl SolorAccessibilityElement {
    fn new(
        node_id: SemanticNodeId,
        record: Weak<RefCell<WindowRecord>>,
        mtm: MainThreadMarker,
    ) -> Retained<Self> {
        let allocated = mtm.alloc::<Self>().set_ivars(AccessibilityElementIvars {
            node_id: Cell::new(node_id),
            record: RefCell::new(record),
        });
        #[allow(unsafe_code)]
        // SAFETY: `NSObject::init` initializes a freshly allocated `SolorAccessibilityElement`.
        unsafe {
            msg_send![super(allocated), init]
        }
    }

    fn detach(&self) {
        *self.ivars().record.borrow_mut() = Weak::new();
    }

    fn with_node<R>(&self, f: impl FnOnce(&WindowRecord, &SemanticNode) -> R) -> Option<R> {
        let record = self.ivars().record.borrow().upgrade()?;
        let rec = record.borrow();
        let node = rec.accessibility.state.node(self.ivars().node_id.get())?;
        Some(f(&rec, node))
    }

    fn impl_is_accessibility_element(&self) -> bool {
        self.with_node(|_, node| node.role != Role::Window)
            .unwrap_or(false)
    }

    fn impl_accessibility_role(&self) -> Option<Retained<NSAccessibilityRole>> {
        self.with_node(|_, node| ns_role_and_subrole(node.role).0.retain())
    }

    fn impl_accessibility_subrole(&self) -> Option<Retained<NSAccessibilitySubrole>> {
        self.with_node(|_, node| ns_role_and_subrole(node.role).1.map(|sub| sub.retain()))
            .flatten()
    }

    fn impl_accessibility_label(&self) -> Option<Retained<NSString>> {
        self.with_node(|rec, node| {
            let text = rec
                .accessibility
                .state
                .effective_label(node.id)
                .or_else(|| {
                    (!is_redacted(node)
                        && matches!(
                            node.role,
                            Role::Label | Role::Status | Role::Alert | Role::Heading
                        ))
                    .then_some(node.value.as_deref())
                    .flatten()
                })?;
            Some(NSString::from_str(text))
        })
        .flatten()
    }

    fn impl_accessibility_title(&self) -> Option<Retained<NSString>> {
        self.with_node(|rec, node| {
            let exposes_title = matches!(
                node.role,
                Role::Button
                    | Role::CheckBox
                    | Role::Switch
                    | Role::Radio
                    | Role::Tab
                    | Role::MenuItem
                    | Role::Heading
                    | Role::ColumnHeader
            );
            if !exposes_title {
                return None;
            }
            rec.accessibility
                .state
                .effective_label(node.id)
                .map(NSString::from_str)
        })
        .flatten()
    }

    fn impl_accessibility_help(&self) -> Option<Retained<NSString>> {
        self.with_node(|_, node| node.description.as_deref().map(NSString::from_str))
            .flatten()
    }

    fn impl_accessibility_identifier(&self) -> Option<Retained<NSString>> {
        self.with_node(|_, node| node.automation_id.as_deref().map(NSString::from_str))
            .flatten()
    }

    fn impl_accessibility_placeholder_value(&self) -> Option<Retained<NSString>> {
        self.with_node(|_, node| node.placeholder.as_deref().map(NSString::from_str))
            .flatten()
    }

    fn impl_accessibility_value(&self) -> Option<Retained<AnyObject>> {
        self.with_node(|rec, node| {
            if is_redacted(node) {
                return None;
            }
            if let Some(checked) = node.checked {
                let num = NSNumber::numberWithInteger(checked_to_number(checked) as isize);
                return Some((&*num as &AnyObject).retain());
            }
            if let Some(numeric) = node.numeric_value {
                let num = NSNumber::numberWithDouble(numeric);
                return Some((&*num as &AnyObject).retain());
            }
            if node.role == Role::Tab
                && let Some(selected) = node.selected
            {
                let num = NSNumber::numberWithBool(selected);
                return Some((&*num as &AnyObject).retain());
            }
            if let Some(text) = node.value.as_deref() {
                let ns = NSString::from_str(text);
                return Some((&*ns as &AnyObject).retain());
            }
            if matches!(
                node.role,
                Role::Label | Role::Status | Role::Alert | Role::Heading
            ) && let Some(label) = rec.accessibility.state.effective_label(node.id)
            {
                let ns = NSString::from_str(label);
                return Some((&*ns as &AnyObject).retain());
            }
            None
        })
        .flatten()
    }

    fn impl_accessibility_min_value(&self) -> Option<Retained<AnyObject>> {
        self.with_node(|_, node| {
            node.min_value
                .map(|v| (&*NSNumber::numberWithDouble(v) as &AnyObject).retain())
        })
        .flatten()
    }

    fn impl_accessibility_max_value(&self) -> Option<Retained<AnyObject>> {
        self.with_node(|_, node| {
            node.max_value
                .map(|v| (&*NSNumber::numberWithDouble(v) as &AnyObject).retain())
        })
        .flatten()
    }

    fn impl_is_accessibility_enabled(&self) -> bool {
        self.with_node(|_, node| !node.disabled).unwrap_or(false)
    }

    fn impl_is_accessibility_focused(&self) -> bool {
        self.with_node(|rec, node| rec.accessibility.state.focused() == Some(node.id))
            .unwrap_or(false)
    }

    fn impl_is_accessibility_selected(&self) -> bool {
        self.with_node(|_, node| node.selected.unwrap_or(false))
            .unwrap_or(false)
    }

    fn impl_is_accessibility_expanded(&self) -> bool {
        self.with_node(|_, node| node.expanded.unwrap_or(false))
            .unwrap_or(false)
    }

    fn impl_accessibility_orientation(&self) -> NSAccessibilityOrientation {
        self.with_node(|_, node| match node.orientation {
            Some(Orientation::Horizontal) => NSAccessibilityOrientation::Horizontal,
            Some(Orientation::Vertical) => NSAccessibilityOrientation::Vertical,
            None => NSAccessibilityOrientation::Unknown,
        })
        .unwrap_or(NSAccessibilityOrientation::Unknown)
    }

    fn impl_accessibility_disclosure_level(&self) -> NSInteger {
        self.with_node(|_, node| node.level.unwrap_or(0) as NSInteger)
            .unwrap_or(0)
    }

    fn impl_accessibility_frame(&self) -> NSRect {
        self.with_node(|rec, node| {
            node.bounds
                .map_or(NSRect::ZERO, |bounds| rec.semantic_rect_to_screen(bounds))
        })
        .unwrap_or(NSRect::ZERO)
    }

    fn impl_accessibility_parent(&self) -> Option<Retained<AnyObject>> {
        let record = self.ivars().record.borrow().upgrade()?;
        let rec = record.borrow();
        let node_id = self.ivars().node_id.get();
        if let Some(parent_id) = rec.accessibility.state.parent_of(node_id)
            && let Some(parent_elem) = rec.accessibility.element(parent_id)
        {
            return Some((&*parent_elem as &AnyObject).retain());
        }
        let view = rec.ns_view();
        Some((&*view as &AnyObject).retain())
    }

    fn impl_accessibility_children(&self) -> Option<Retained<NSArray>> {
        let record = self.ivars().record.borrow().upgrade()?;
        let rec = record.borrow();
        let node_id = self.ivars().node_id.get();
        let _ = rec.accessibility.state.node(node_id)?;
        let children = rec.accessibility.state.visible_children(node_id);
        let array = rec.accessibility.children_array(&children);
        Some(array)
    }

    fn impl_accessibility_window(&self) -> Option<Retained<AnyObject>> {
        let record = self.ivars().record.borrow().upgrade()?;
        let window = record.borrow().ns_window();
        Some((&*window as &AnyObject).retain())
    }

    fn impl_accessibility_hit_test(&self, point: NSPoint) -> Option<Retained<AnyObject>> {
        let record = self.ivars().record.borrow().upgrade()?;
        let rec = record.borrow();
        let solor_pt = rec.screen_point_to_solor(point);
        if let Some(hit_id) = rec.accessibility.state.hit_test(solor_pt)
            && let Some(elem) = rec.accessibility.element(hit_id)
        {
            return Some((&*elem as &AnyObject).retain());
        }
        let self_obj: &AnyObject = self;
        Some(self_obj.retain())
    }

    fn impl_accessibility_number_of_characters(&self) -> NSInteger {
        self.with_node(|_, node| {
            if !is_text_role(node.role) || is_redacted(node) {
                0
            } else {
                node.value
                    .as_deref()
                    .map_or(0, |s| s.encode_utf16().count() as NSInteger)
            }
        })
        .unwrap_or(0)
    }

    fn impl_accessibility_selected_text(&self) -> Option<Retained<NSString>> {
        self.with_node(|_, node| {
            if !is_text_role(node.role) || is_redacted(node) {
                return None;
            }
            let text = node.value.as_deref()?;
            let sel = node.text_selection?;
            let range = sel.range();
            let start = range.start.min(text.len());
            let end = range.end.min(text.len()).max(start);
            text.get(start..end).map(NSString::from_str)
        })
        .flatten()
    }

    fn impl_accessibility_selected_text_range(&self) -> NSRange {
        self.with_node(|_, node| {
            if !is_text_role(node.role) || is_redacted(node) {
                return NSRange::new(NSNotFound as usize, 0);
            }
            let Some(text) = node.value.as_deref() else {
                return NSRange::new(0, 0);
            };
            let Some(sel) = node.text_selection else {
                return NSRange::new(0, 0);
            };
            utf8_selection_to_utf16_range(text, sel)
        })
        .unwrap_or_else(|| NSRange::new(NSNotFound as usize, 0))
    }

    fn impl_is_selector_allowed(&self, selector: Sel) -> bool {
        let name = selector.name().to_string_lossy();
        self.with_node(|_, node| selector_allowed_for_node(node, &name))
            .unwrap_or(false)
    }

    fn impl_perform_press(&self) -> bool {
        let Some(record) = self.ivars().record.borrow().upgrade() else {
            return false;
        };
        let action = {
            let rec = record.borrow();
            let Some(node) = rec.accessibility.state.node(self.ivars().node_id.get()) else {
                return false;
            };
            press_action_for_node(node)
        };
        let Some(action) = action else {
            return false;
        };
        WindowRecord::dispatch_semantic_action(
            &record,
            self.ivars().node_id.get(),
            action,
            MainThreadMarker::from(self),
        )
    }

    fn impl_perform_simple_action(&self, action: SemanticAction) -> bool {
        let Some(record) = self.ivars().record.borrow().upgrade() else {
            return false;
        };
        let kind = action.kind();
        let allowed = {
            let rec = record.borrow();
            rec.accessibility
                .state
                .node(self.ivars().node_id.get())
                .is_some_and(|node| !node.disabled && node.actions.contains(&kind))
        };
        if !allowed {
            return false;
        }
        WindowRecord::dispatch_semantic_action(
            &record,
            self.ivars().node_id.get(),
            action,
            MainThreadMarker::from(self),
        )
    }

    fn impl_set_focused(&self, focused: bool) {
        let Some(record) = self.ivars().record.borrow().upgrade() else {
            return;
        };
        let action = if focused {
            SemanticAction::Focus
        } else {
            SemanticAction::Blur
        };
        let allowed = {
            let rec = record.borrow();
            rec.accessibility
                .state
                .node(self.ivars().node_id.get())
                .is_some_and(|node| {
                    !node.disabled && (node.focusable || node.actions.contains(&action.kind()))
                })
        };
        if allowed {
            WindowRecord::dispatch_semantic_action(
                &record,
                self.ivars().node_id.get(),
                action,
                MainThreadMarker::from(self),
            );
        }
    }

    fn impl_set_value(&self, value: Option<&AnyObject>) {
        let Some(value) = value else {
            return;
        };
        let Some(record) = self.ivars().record.borrow().upgrade() else {
            return;
        };
        let action = {
            let rec = record.borrow();
            let Some(node) = rec.accessibility.state.node(self.ivars().node_id.get()) else {
                return;
            };
            if node.disabled || node.read_only {
                return;
            }
            if let Some(text) = value.downcast_ref::<NSString>()
                && node.actions.contains(&SemanticActionKind::SetValue)
            {
                Some(SemanticAction::SetValue(text.to_string().into()))
            } else if let Some(num) = value.downcast_ref::<NSNumber>()
                && node.actions.contains(&SemanticActionKind::SetNumericValue)
            {
                Some(SemanticAction::SetNumericValue(num.doubleValue()))
            } else {
                None
            }
        };
        if let Some(action) = action {
            WindowRecord::dispatch_semantic_action(
                &record,
                self.ivars().node_id.get(),
                action,
                MainThreadMarker::from(self),
            );
        }
    }

    fn impl_set_selected_text_range(&self, range: NSRange) {
        let Some(record) = self.ivars().record.borrow().upgrade() else {
            return;
        };
        let action = {
            let rec = record.borrow();
            let Some(node) = rec.accessibility.state.node(self.ivars().node_id.get()) else {
                return;
            };
            if is_redacted(node)
                || node.disabled
                || !node.actions.contains(&SemanticActionKind::SetTextSelection)
            {
                return;
            }
            let text = node.value.as_deref().unwrap_or("");
            Some(SemanticAction::SetTextSelection(
                utf16_range_to_utf8_selection(text, range),
            ))
        };
        if let Some(action) = action {
            WindowRecord::dispatch_semantic_action(
                &record,
                self.ivars().node_id.get(),
                action,
                MainThreadMarker::from(self),
            );
        }
    }
}

pub(crate) struct PendingNotifications {
    destroyed: Vec<Retained<SolorAccessibilityElement>>,
    focused: Option<Retained<AnyObject>>,
    value_changed: Vec<Retained<SolorAccessibilityElement>>,
    title_changed: Vec<Retained<SolorAccessibilityElement>>,
    selection_changed: Vec<Retained<SolorAccessibilityElement>>,
    announcements: Vec<(String, LiveRegion)>,
    layout_changed: bool,
}

impl PendingNotifications {
    pub(crate) fn post(self, view: &NSView) {
        #[allow(unsafe_code)]
        // SAFETY: All `NSAccessibility*Notification` statics are immutable AppKit constants, and
        // `element` / `view` are live AppKit accessibility objects on the main thread.
        unsafe {
            for elem in &self.destroyed {
                NSAccessibilityPostNotification(
                    elem,
                    NSAccessibilityUIElementDestroyedNotification,
                );
            }
            if self.layout_changed {
                NSAccessibilityPostNotification(view, NSAccessibilityLayoutChangedNotification);
            }
            for elem in &self.title_changed {
                NSAccessibilityPostNotification(elem, NSAccessibilityTitleChangedNotification);
            }
            for elem in &self.value_changed {
                NSAccessibilityPostNotification(elem, NSAccessibilityValueChangedNotification);
            }
            for elem in &self.selection_changed {
                NSAccessibilityPostNotification(
                    elem,
                    NSAccessibilitySelectedTextChangedNotification,
                );
            }
            if let Some(target) = &self.focused {
                NSAccessibilityPostNotification(
                    target,
                    NSAccessibilityFocusedUIElementChangedNotification,
                );
            }
            for (text, region) in &self.announcements {
                let priority = match region {
                    LiveRegion::Assertive => NSAccessibilityPriorityLevel::High,
                    LiveRegion::Polite | LiveRegion::Off => NSAccessibilityPriorityLevel::Medium,
                };
                let announcement = NSString::from_str(text);
                let priority_num = NSNumber::numberWithInteger(priority.0);
                let announcement_obj: &AnyObject = &announcement;
                let priority_obj: &AnyObject = &priority_num;
                let keys = [NSAccessibilityAnnouncementKey, NSAccessibilityPriorityKey];
                let values = [announcement_obj, priority_obj];
                let user_info = NSDictionary::from_slices(&keys, &values);
                NSAccessibilityPostNotificationWithUserInfo(
                    view,
                    NSAccessibilityAnnouncementRequestedNotification,
                    Some(&user_info),
                );
            }
        }
    }
}

#[derive(Default)]
pub(crate) struct AccessibilityBridge {
    enabled: bool,
    pub(crate) state: MacAccessibilityState,
    elements: HashMap<SemanticNodeId, Retained<SolorAccessibilityElement>>,
}

impl AccessibilityBridge {
    pub(crate) fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub(crate) fn apply_initial(
        &mut self,
        tree: SemanticTree,
        record: &Weak<RefCell<WindowRecord>>,
        mtm: MainThreadMarker,
    ) -> PendingNotifications {
        self.clear();
        self.enabled = true;
        let diff = self.state.apply_initial(tree);
        for id in &diff.added {
            self.elements.insert(
                *id,
                SolorAccessibilityElement::new(*id, record.clone(), mtm),
            );
        }
        self.collect_notifications(&diff, Vec::new())
    }

    pub(crate) fn apply_update(
        &mut self,
        update: SemanticUpdate,
        record: &Weak<RefCell<WindowRecord>>,
        mtm: MainThreadMarker,
    ) -> PendingNotifications {
        let diff = self.state.apply_update(update);
        let mut destroyed = Vec::with_capacity(diff.removed.len());
        for id in &diff.removed {
            if let Some(elem) = self.elements.remove(id) {
                elem.detach();
                destroyed.push(elem);
            }
        }
        for id in &diff.added {
            self.elements
                .entry(*id)
                .or_insert_with(|| SolorAccessibilityElement::new(*id, record.clone(), mtm));
        }
        self.collect_notifications(&diff, destroyed)
    }

    pub(crate) fn element(
        &self,
        id: SemanticNodeId,
    ) -> Option<Retained<SolorAccessibilityElement>> {
        self.elements.get(&id).cloned()
    }

    pub(crate) fn root_children_array(&self) -> Retained<NSArray> {
        let ids = self.state.root_children();
        self.children_array(&ids)
    }

    pub(crate) fn children_array(&self, ids: &[SemanticNodeId]) -> Retained<NSArray> {
        let refs: Vec<&AnyObject> = ids
            .iter()
            .filter_map(|id| {
                self.elements
                    .get(id)
                    .map(|elem| elem.as_ref() as &AnyObject)
            })
            .collect();
        NSArray::from_slice(&refs)
    }

    pub(crate) fn focused_element(&self) -> Option<Retained<SolorAccessibilityElement>> {
        self.state
            .focused()
            .and_then(|id| self.elements.get(&id).cloned())
    }

    pub(crate) fn hit_test_element(
        &self,
        point: Origin,
    ) -> Option<Retained<SolorAccessibilityElement>> {
        self.state
            .hit_test(point)
            .and_then(|id| self.elements.get(&id).cloned())
    }

    pub(crate) fn clear(&mut self) {
        self.enabled = false;
        self.state.clear();
        for (_, elem) in self.elements.drain() {
            elem.detach();
        }
    }

    fn collect_notifications(
        &self,
        diff: &AccessibilityDiff,
        destroyed: Vec<Retained<SolorAccessibilityElement>>,
    ) -> PendingNotifications {
        let gather = |ids: &[SemanticNodeId]| -> Vec<Retained<SolorAccessibilityElement>> {
            let mut seen = HashSet::new();
            ids.iter()
                .filter(|id| seen.insert(**id))
                .filter_map(|id| self.elements.get(id).cloned())
                .collect()
        };
        let focused = diff.focus_changed.and_then(|maybe_id| {
            maybe_id
                .and_then(|id| self.elements.get(&id).cloned())
                .map(|elem| (&*elem as &AnyObject).retain())
        });
        PendingNotifications {
            destroyed,
            focused,
            value_changed: gather(&diff.value_changed),
            title_changed: gather(&diff.title_changed),
            selection_changed: gather(&diff.selection_changed),
            announcements: diff.announcements.clone(),
            layout_changed: diff.layout_changed,
        }
    }
}

#[cfg(test)]
#[path = "../tests/unit/accessibility.rs"]
mod tests;
