//! Pure Rust projection of Solor's semantic tree into iOS VoiceOver accessibility elements.
use solor::{
    Checked, LiveRegion, Role, SemanticAction, SemanticActionKind, SemanticNode, SemanticNodeId,
    SemanticTree, SemanticUpdate, platform::SurfaceRect,
};
use std::collections::{HashMap, HashSet};

/// Platform-neutral representation of UIKit `UIAccessibilityTraits` flags.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct VoiceOverTraits {
    pub(crate) button: bool,
    pub(crate) header: bool,
    pub(crate) image: bool,
    pub(crate) selected: bool,
    pub(crate) static_text: bool,
    pub(crate) not_enabled: bool,
    pub(crate) adjustable: bool,
    pub(crate) toggle_button: bool,
    pub(crate) tab_bar: bool,
    pub(crate) updates_frequently: bool,
}

/// One projected VoiceOver element exposed by `SolorView.accessibilityElements`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct VoiceOverNode {
    pub(crate) id: SemanticNodeId,
    pub(crate) label: Option<String>,
    pub(crate) value: Option<String>,
    pub(crate) hint: Option<String>,
    pub(crate) bounds: SurfaceRect,
    pub(crate) traits: VoiceOverTraits,
    pub(crate) can_activate: bool,
    pub(crate) can_increment: bool,
    pub(crate) can_decrement: bool,
    pub(crate) can_focus: bool,
    pub(crate) can_scroll_into_view: bool,
}

/// Summary of changes produced when reconciling a semantic tree snapshot or incremental update.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct AccessibilityDiff {
    /// True when the ordered list of exposed VoiceOver elements changed.
    pub(crate) structure_changed: bool,
    /// True when any exposed element's label, value, hint, bounds, or traits changed.
    pub(crate) properties_changed: bool,
    /// Newly focused semantic node if focus moved to an exposed element.
    pub(crate) focus_changed: Option<SemanticNodeId>,
    /// Live-region status/alert messages to announce via `UIAccessibilityAnnouncementNotification`.
    pub(crate) announcements: Vec<String>,
}

/// Incremental VoiceOver projection maintained for a mounted iOS `SolorView`.
#[derive(Default)]
pub(crate) struct VoiceOverProjection {
    root: Option<SemanticNodeId>,
    focused: Option<SemanticNodeId>,
    live_nodes: HashMap<SemanticNodeId, SemanticNode>,
    elements: Vec<VoiceOverNode>,
    live_text_cache: HashMap<SemanticNodeId, String>,
}

impl VoiceOverProjection {
    /// Clears all retained semantic nodes and projected VoiceOver elements.
    pub(crate) fn clear(&mut self) {
        self.root = None;
        self.focused = None;
        self.live_nodes.clear();
        self.elements.clear();
        self.live_text_cache.clear();
    }

    /// Replaces the projection from a full [`SemanticTree`] snapshot.
    pub(crate) fn apply_tree(&mut self, tree: SemanticTree) -> AccessibilityDiff {
        let prev_elements = std::mem::take(&mut self.elements);
        let prev_focus = self.focused;
        self.root = Some(tree.root);
        self.focused = tree.focused;
        self.live_nodes = tree.nodes;
        self.live_text_cache.clear();
        for node in self.live_nodes.values() {
            if node.live != LiveRegion::Off
                && let Some(text) = live_region_text(node)
            {
                self.live_text_cache.insert(node.id, text);
            }
        }
        self.rebuild_elements();
        diff_elements(
            &prev_elements,
            &self.elements,
            prev_focus,
            self.focused,
            Vec::new(),
        )
    }

    /// Reconciles an incremental [`SemanticUpdate`] into the projected VoiceOver list.
    pub(crate) fn apply_update(&mut self, update: SemanticUpdate) -> AccessibilityDiff {
        let prev_elements = std::mem::take(&mut self.elements);
        let prev_focus = self.focused;
        self.root = Some(update.root);
        self.focused = update.focused;

        for removed in &update.removed {
            self.live_nodes.remove(removed);
            self.live_text_cache.remove(removed);
        }

        let mut announcements = Vec::new();
        for node in update.updated {
            if node.live != LiveRegion::Off
                && let Some(text) = live_region_text(&node)
                && self.live_text_cache.get(&node.id) != Some(&text)
            {
                self.live_text_cache.insert(node.id, text.clone());
                announcements.push(text);
            }
            self.live_nodes.insert(node.id, node);
        }

        self.rebuild_elements();
        diff_elements(
            &prev_elements,
            &self.elements,
            prev_focus,
            self.focused,
            announcements,
        )
    }

    /// Returns the ordered VoiceOver elements for the current frame.
    pub(crate) fn elements(&self) -> &[VoiceOverNode] {
        &self.elements
    }

    /// Resolves the best semantic action for VoiceOver `accessibilityActivate` on `id`.
    pub(crate) fn activation_action(&self, id: SemanticNodeId) -> Option<SemanticAction> {
        let node = self.live_nodes.get(&id)?;
        if node.disabled {
            return None;
        }
        if node.actions.contains(&SemanticActionKind::Click) {
            return Some(SemanticAction::Click);
        }
        if node.expanded == Some(false) && node.actions.contains(&SemanticActionKind::Expand) {
            return Some(SemanticAction::Expand);
        }
        if node.expanded == Some(true) && node.actions.contains(&SemanticActionKind::Collapse) {
            return Some(SemanticAction::Collapse);
        }
        if node.actions.contains(&SemanticActionKind::Focus) || node.focusable {
            return Some(SemanticAction::Focus);
        }
        None
    }

    fn rebuild_elements(&mut self) {
        let Some(root) = self.root else {
            return;
        };
        let mut visited = HashSet::new();
        self.collect_node(root, &mut visited);
    }

    fn collect_node(&mut self, id: SemanticNodeId, visited: &mut HashSet<SemanticNodeId>) -> bool {
        if !visited.insert(id) {
            return false;
        }
        let Some(node) = self.live_nodes.get(&id).cloned() else {
            return false;
        };
        if node.role == Role::TextRun {
            return false;
        }

        // For atomic leaf controls (e.g. Button, Switch, Slider, TextInput), expose the control
        // itself rather than splitting its inner label/icon children into duplicate VoiceOver stops.
        let is_atomic = is_atomic_control(node.role);
        let mut exposed_descendant = false;
        if !is_atomic {
            for &child in &node.children {
                if self.collect_node(child, visited) {
                    exposed_descendant = true;
                }
            }
        }

        if should_expose(&node, exposed_descendant)
            && let Some(projected) = self.project_node(&node)
        {
            self.elements.push(projected);
            return true;
        }
        exposed_descendant
    }

    fn project_node(&self, node: &SemanticNode) -> Option<VoiceOverNode> {
        let bounds = node.bounds?;
        if bounds.size.width.get() <= 0.0 || bounds.size.height.get() <= 0.0 {
            return None;
        }

        let label = self.resolve_label(node);
        let value = resolve_value(node);
        let hint = self.resolve_hint(node);
        let traits = map_traits(node);

        let can_activate = !node.disabled
            && (node.actions.contains(&SemanticActionKind::Click)
                || node.actions.contains(&SemanticActionKind::Expand)
                || node.actions.contains(&SemanticActionKind::Collapse)
                || node.actions.contains(&SemanticActionKind::Focus)
                || node.focusable);
        let can_increment = !node.disabled && node.actions.contains(&SemanticActionKind::Increment);
        let can_decrement = !node.disabled && node.actions.contains(&SemanticActionKind::Decrement);
        let can_focus =
            !node.disabled && (node.focusable || node.actions.contains(&SemanticActionKind::Focus));
        let can_scroll_into_view = node.actions.contains(&SemanticActionKind::ScrollIntoView);

        // Skip unnamed non-interactive nodes with no value or hint.
        if label.is_none()
            && value.is_none()
            && hint.is_none()
            && !can_activate
            && !can_increment
            && !can_decrement
        {
            return None;
        }

        Some(VoiceOverNode {
            id: node.id,
            label,
            value,
            hint,
            bounds,
            traits,
            can_activate,
            can_increment,
            can_decrement,
            can_focus,
            can_scroll_into_view,
        })
    }

    fn resolve_label(&self, node: &SemanticNode) -> Option<String> {
        if let Some(label) = non_empty(&node.label) {
            return Some(label);
        }
        if let Some(target_id) = node.labelled_by
            && let Some(target) = self.live_nodes.get(&target_id)
            && let Some(label) = non_empty(&target.label)
        {
            return Some(label);
        }
        if is_atomic_control(node.role) {
            let mut combined = String::new();
            self.collect_child_text(node, &mut combined);
            if !combined.is_empty() {
                return Some(combined);
            }
        }
        if let Some(placeholder) = non_empty(&node.placeholder) {
            return Some(placeholder);
        }
        if matches!(
            node.role,
            Role::Label | Role::Heading | Role::Status | Role::Alert | Role::Tooltip
        ) && !node.redacted
        {
            return non_empty(&node.value);
        }
        None
    }

    fn collect_child_text(&self, node: &SemanticNode, out: &mut String) {
        for &child_id in &node.children {
            if let Some(child) = self.live_nodes.get(&child_id) {
                if child.role == Role::TextRun || child.redacted {
                    continue;
                }
                if let Some(text) = non_empty(&child.label).or_else(|| non_empty(&child.value)) {
                    if !out.is_empty() {
                        out.push(' ');
                    }
                    out.push_str(&text);
                } else {
                    self.collect_child_text(child, out);
                }
            }
        }
    }

    fn resolve_hint(&self, node: &SemanticNode) -> Option<String> {
        if let Some(desc) = non_empty(&node.description) {
            return Some(desc);
        }
        if let Some(target_id) = node.described_by
            && let Some(target) = self.live_nodes.get(&target_id)
        {
            return non_empty(&target.description).or_else(|| non_empty(&target.label));
        }
        None
    }
}

fn non_empty(value: &Option<solor::SharedString>) -> Option<String> {
    value
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
}

fn live_region_text(node: &SemanticNode) -> Option<String> {
    if node.redacted {
        return None;
    }
    non_empty(&node.label).or_else(|| non_empty(&node.value))
}

fn is_atomic_control(role: Role) -> bool {
    matches!(
        role,
        Role::Button
            | Role::CheckBox
            | Role::Switch
            | Role::Radio
            | Role::TextInput
            | Role::TextArea
            | Role::PasswordInput
            | Role::Slider
            | Role::SpinButton
            | Role::ProgressBar
            | Role::Tab
            | Role::MenuItem
            | Role::ListBoxOption
            | Role::ComboBox
    )
}

fn should_expose(node: &SemanticNode, exposed_descendant: bool) -> bool {
    match node.role {
        Role::Window
        | Role::Application
        | Role::Group
        | Role::Region
        | Role::List
        | Role::ListItem
        | Role::ListBox
        | Role::Tree
        | Role::TreeItem
        | Role::TabList
        | Role::TabPanel
        | Role::Table
        | Role::Row
        | Role::Cell
        | Role::Toolbar
        | Role::Dialog
        | Role::AlertDialog
        | Role::Menu
        | Role::ScrollView => {
            !exposed_descendant
                && (!node.actions.is_empty() || node.focusable || non_empty(&node.label).is_some())
        }
        Role::TextRun => false,
        _ => true,
    }
}

fn resolve_value(node: &SemanticNode) -> Option<String> {
    if node.redacted || node.role == Role::PasswordInput {
        return Some("Secure text".to_owned());
    }
    if let Some(checked) = node.checked {
        return Some(match checked {
            Checked::Checked => "1".to_owned(),
            Checked::Unchecked => "0".to_owned(),
            Checked::Mixed => "Mixed".to_owned(),
        });
    }
    if let Some(val) = non_empty(&node.value)
        && !matches!(
            node.role,
            Role::Label | Role::Heading | Role::Status | Role::Alert | Role::Tooltip
        )
    {
        return Some(val);
    }
    if let Some(num) = node.numeric_value
        && num.is_finite()
    {
        if let (Some(min), Some(max)) = (node.min_value, node.max_value)
            && max > min
        {
            let pct = (((num - min) / (max - min)) * 100.0)
                .round()
                .clamp(0.0, 100.0);
            return Some(format!("{pct:.0}%"));
        }
        return Some(format!("{num:.0}"));
    }
    if let Some(expanded) = node.expanded {
        return Some(if expanded { "Expanded" } else { "Collapsed" }.to_owned());
    }
    None
}

fn map_traits(node: &SemanticNode) -> VoiceOverTraits {
    let mut traits = VoiceOverTraits::default();
    match node.role {
        Role::Button | Role::MenuItem | Role::ComboBox | Role::Tab | Role::ListBoxOption => {
            traits.button = true;
        }
        Role::CheckBox | Role::Switch | Role::Radio => {
            traits.button = true;
            traits.toggle_button = true;
        }
        Role::Heading | Role::ColumnHeader => {
            traits.header = true;
            traits.static_text = true;
        }
        Role::Label | Role::Status | Role::Alert | Role::Tooltip => {
            traits.static_text = true;
        }
        Role::Image => {
            traits.image = true;
        }
        Role::Slider | Role::SpinButton => {
            traits.adjustable = true;
        }
        Role::ProgressBar => {
            traits.updates_frequently = true;
        }
        Role::TabList => {
            traits.tab_bar = true;
        }
        _ => {}
    }

    if node.actions.contains(&SemanticActionKind::Increment)
        || node.actions.contains(&SemanticActionKind::Decrement)
    {
        traits.adjustable = true;
    }
    if node.selected == Some(true) || node.checked == Some(Checked::Checked) {
        traits.selected = true;
    }
    if node.disabled {
        traits.not_enabled = true;
    }
    traits
}

fn diff_elements(
    prev: &[VoiceOverNode],
    next: &[VoiceOverNode],
    prev_focus: Option<SemanticNodeId>,
    next_focus: Option<SemanticNodeId>,
    announcements: Vec<String>,
) -> AccessibilityDiff {
    let structure_changed =
        prev.len() != next.len() || prev.iter().zip(next.iter()).any(|(a, b)| a.id != b.id);
    let properties_changed = structure_changed || prev != next;
    let focus_changed = (prev_focus != next_focus)
        .then_some(next_focus)
        .flatten()
        .filter(|focused| next.iter().any(|node| node.id == *focused));

    AccessibilityDiff {
        structure_changed,
        properties_changed,
        focus_changed,
        announcements,
    }
}

#[cfg(test)]
#[path = "../tests/unit/accessibility.rs"]
mod tests;
