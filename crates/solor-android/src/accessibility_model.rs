#![allow(dead_code)]

use solor::{
    Checked, LiveRegion, Role, SemanticAction, SemanticActionKind, SemanticNode, SemanticNodeId,
    SemanticTree, SemanticUpdate, SharedString, platform::SurfaceRect, text::TextSelection,
};
use std::collections::{HashMap, HashSet};

pub(crate) const FLAG_ENABLED: i32 = 1 << 0;
pub(crate) const FLAG_CLICKABLE: i32 = 1 << 1;
pub(crate) const FLAG_FOCUSABLE: i32 = 1 << 2;
pub(crate) const FLAG_FOCUSED: i32 = 1 << 3;
pub(crate) const FLAG_CHECKABLE: i32 = 1 << 4;
pub(crate) const FLAG_CHECKED: i32 = 1 << 5;
pub(crate) const FLAG_SELECTED: i32 = 1 << 6;
pub(crate) const FLAG_PASSWORD: i32 = 1 << 7;
pub(crate) const FLAG_EDITABLE: i32 = 1 << 8;
pub(crate) const FLAG_MULTILINE: i32 = 1 << 9;
pub(crate) const FLAG_HEADING: i32 = 1 << 10;
pub(crate) const FLAG_SCROLLABLE: i32 = 1 << 11;
pub(crate) const FLAG_LIVE_POLITE: i32 = 1 << 12;
pub(crate) const FLAG_LIVE_ASSERTIVE: i32 = 1 << 13;
pub(crate) const FLAG_ACTION_SET_TEXT: i32 = 1 << 14;
pub(crate) const FLAG_ACTION_INCREMENT: i32 = 1 << 15;
pub(crate) const FLAG_ACTION_DECREMENT: i32 = 1 << 16;
pub(crate) const FLAG_ACTION_SET_PROGRESS: i32 = 1 << 17;
pub(crate) const FLAG_ACTION_EXPAND: i32 = 1 << 18;
pub(crate) const FLAG_ACTION_COLLAPSE: i32 = 1 << 19;
pub(crate) const FLAG_ACTION_SCROLL_INTO_VIEW: i32 = 1 << 20;
pub(crate) const FLAG_ACTION_SET_SELECTION: i32 = 1 << 21;

pub(crate) const ACTION_FOCUS: i32 = 1;
pub(crate) const ACTION_CLEAR_FOCUS: i32 = 2;
pub(crate) const ACTION_CLICK: i32 = 16;
pub(crate) const ACTION_SCROLL_FORWARD: i32 = 4096;
pub(crate) const ACTION_SCROLL_BACKWARD: i32 = 8192;
pub(crate) const ACTION_SET_SELECTION: i32 = 131072;
pub(crate) const ACTION_EXPAND: i32 = 262144;
pub(crate) const ACTION_COLLAPSE: i32 = 524288;
pub(crate) const ACTION_SET_TEXT: i32 = 2097152;
pub(crate) const ACTION_SHOW_ON_SCREEN: i32 = 16908342;
pub(crate) const ACTION_SET_PROGRESS: i32 = 16908349;

pub(crate) const EVENT_VIEW_FOCUSED: i32 = 8;
pub(crate) const EVENT_WINDOW_CONTENT_CHANGED: i32 = 2048;
pub(crate) const EVENT_VIEW_TEXT_SELECTION_CHANGED: i32 = 8192;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct AndroidNode {
    pub virtual_id: i32,
    pub parent_id: i32,
    pub children: Vec<i32>,
    pub class_name: &'static str,
    pub text: Option<String>,
    pub content_description: Option<String>,
    pub hint_text: Option<String>,
    pub state_description: Option<String>,
    pub view_id_resource_name: Option<String>,
    pub bounds_px: [i32; 4],
    pub flags: i32,
    /// `[labelled_by, row_count, col_count, row_index, col_index, sel_start_utf16, sel_end_utf16]`
    pub extras: [i32; 7],
    /// `[min, max, current]` for range controls when not redacted.
    pub range: Option<[f32; 3]>,
}

pub(crate) struct AndroidAccessibilityState {
    next_id: i32,
    title: Option<String>,
    root: Option<SemanticNodeId>,
    focused: Option<SemanticNodeId>,
    ids: HashMap<SemanticNodeId, i32>,
    by_virtual_id: HashMap<i32, SemanticNodeId>,
    live_nodes: HashMap<SemanticNodeId, SemanticNode>,
    projected: HashMap<i32, AndroidNode>,
    parent_of: HashMap<SemanticNodeId, SemanticNodeId>,
    folded_into_parent: HashMap<SemanticNodeId, SemanticNodeId>,
}

impl AndroidAccessibilityState {
    pub(crate) fn new(title: Option<String>) -> Self {
        Self {
            next_id: 1,
            title,
            root: None,
            focused: None,
            ids: HashMap::new(),
            by_virtual_id: HashMap::new(),
            live_nodes: HashMap::new(),
            projected: HashMap::new(),
            parent_of: HashMap::new(),
            folded_into_parent: HashMap::new(),
        }
    }

    pub(crate) fn clear(&mut self) {
        self.root = None;
        self.focused = None;
        self.ids.clear();
        self.by_virtual_id.clear();
        self.live_nodes.clear();
        self.projected.clear();
        self.parent_of.clear();
        self.folded_into_parent.clear();
    }

    pub(crate) fn root_id(&self) -> i32 {
        self.root
            .and_then(|id| self.ids.get(&id).copied())
            .unwrap_or(-1)
    }

    pub(crate) fn focused_id(&self) -> i32 {
        self.focused
            .and_then(|id| self.ids.get(&id).copied())
            .unwrap_or(-1)
    }

    pub(crate) fn node(&self, virtual_id: i32) -> Option<&AndroidNode> {
        self.projected.get(&virtual_id)
    }

    pub(crate) fn set_title(&mut self, title: Option<String>, density: f32) -> Vec<(i32, i32)> {
        if self.title == title {
            return Vec::new();
        }
        self.title = title;
        let Some(root) = self.root else {
            return Vec::new();
        };
        let Some(&root_vid) = self.ids.get(&root) else {
            return Vec::new();
        };
        let next = self.build_android_node(root, density);
        if self.projected.get(&root_vid) == Some(&next) {
            return Vec::new();
        }
        self.projected.insert(root_vid, next);
        vec![(EVENT_WINDOW_CONTENT_CHANGED, root_vid)]
    }

    pub(crate) fn apply_initial(&mut self, tree: SemanticTree, density: f32) -> Vec<(i32, i32)> {
        self.clear();
        self.root = Some(tree.root);
        self.focused = tree.focused;
        self.live_nodes = tree.nodes;
        self.rebuild_topology();

        let ordered = self.collect_preorder(tree.root);
        for &id in &ordered {
            self.allocate_id(id);
        }

        let mut events = Vec::new();
        for id in ordered {
            let vid = self.ids[&id];
            let node = self.build_android_node(id, density);
            self.projected.insert(vid, node);
        }
        let root_vid = self.root_id();
        if root_vid > 0 {
            events.push((EVENT_WINDOW_CONTENT_CHANGED, root_vid));
        }
        let focused_vid = self.focused_id();
        if focused_vid > 0 {
            events.push((EVENT_VIEW_FOCUSED, focused_vid));
        }
        events
    }

    pub(crate) fn apply_update(&mut self, update: SemanticUpdate, density: f32) -> Vec<(i32, i32)> {
        let prev_focused = self.focused_id();
        self.root = Some(update.root);
        self.focused = update.focused;

        for id in update.removed {
            self.live_nodes.remove(&id);
        }
        for node in update.updated {
            self.live_nodes.insert(node.id, node);
        }

        self.rebuild_topology();

        let live_visible = self.collect_preorder(update.root);
        let live_visible_set: HashSet<SemanticNodeId> = live_visible.iter().copied().collect();

        let stale_ids: Vec<SemanticNodeId> = self
            .ids
            .keys()
            .copied()
            .filter(|id| !live_visible_set.contains(id))
            .collect();
        let mut parent_changed = HashSet::new();
        for id in stale_ids {
            if let Some(vid) = self.ids.remove(&id) {
                self.by_virtual_id.remove(&vid);
                if let Some(old) = self.projected.remove(&vid)
                    && old.parent_id > 0
                {
                    parent_changed.insert(old.parent_id);
                }
            }
        }

        for &id in &live_visible {
            self.allocate_id(id);
        }

        let mut events = Vec::new();
        let mut changed_vids = HashSet::new();
        for id in live_visible {
            let vid = self.ids[&id];
            let next = self.build_android_node(id, density);
            let prev = self.projected.get(&vid);
            if prev != Some(&next) {
                if let Some(prev_node) = prev
                    && (prev_node.extras[5] != next.extras[5]
                        || prev_node.extras[6] != next.extras[6])
                    && (next.flags & FLAG_PASSWORD) == 0
                {
                    events.push((EVENT_VIEW_TEXT_SELECTION_CHANGED, vid));
                }
                self.projected.insert(vid, next);
                changed_vids.insert(vid);
                events.push((EVENT_WINDOW_CONTENT_CHANGED, vid));
            }
        }

        for p_vid in parent_changed {
            if self.projected.contains_key(&p_vid) && changed_vids.insert(p_vid) {
                events.push((EVENT_WINDOW_CONTENT_CHANGED, p_vid));
            }
        }

        let next_focused = self.focused_id();
        if next_focused > 0 && next_focused != prev_focused {
            events.push((EVENT_VIEW_FOCUSED, next_focused));
        }

        events
    }

    pub(crate) fn hit_test(&self, x_px: f32, y_px: f32) -> i32 {
        let root_vid = self.root_id();
        if root_vid <= 0 {
            return -1;
        }
        let x = x_px.round() as i32;
        let y = y_px.round() as i32;
        self.hit_test_node(root_vid, x, y)
    }

    fn hit_test_node(&self, vid: i32, x: i32, y: i32) -> i32 {
        let Some(node) = self.projected.get(&vid) else {
            return -1;
        };
        let [l, t, r, b] = node.bounds_px;
        let inside = r > l && b > t && x >= l && x < r && y >= t && y < b;
        for &child in node.children.iter().rev() {
            let hit = self.hit_test_node(child, x, y);
            if hit > 0 {
                return hit;
            }
        }
        if inside && vid != self.root_id() {
            vid
        } else {
            -1
        }
    }

    pub(crate) fn decode_action(
        &self,
        virtual_id: i32,
        action: i32,
        text: Option<&str>,
        num: f64,
        arg1: i32,
        arg2: i32,
    ) -> Option<(SemanticNodeId, SemanticAction)> {
        let sem_id = self.by_virtual_id.get(&virtual_id).copied()?;
        let sem = self.live_nodes.get(&sem_id)?;
        if sem.disabled {
            return None;
        }
        let semantic_action = match action {
            ACTION_CLICK => SemanticAction::Click,
            ACTION_FOCUS => SemanticAction::Focus,
            ACTION_CLEAR_FOCUS => SemanticAction::Blur,
            ACTION_EXPAND => SemanticAction::Expand,
            ACTION_COLLAPSE => SemanticAction::Collapse,
            ACTION_SHOW_ON_SCREEN => SemanticAction::ScrollIntoView,
            ACTION_SCROLL_FORWARD => SemanticAction::Increment,
            ACTION_SCROLL_BACKWARD => SemanticAction::Decrement,
            ACTION_SET_TEXT => {
                if sem.read_only {
                    return None;
                }
                SemanticAction::SetValue(SharedString::from(text?.to_owned()))
            }
            ACTION_SET_PROGRESS => {
                if sem.read_only || !num.is_finite() {
                    return None;
                }
                SemanticAction::SetNumericValue(num)
            }
            ACTION_SET_SELECTION => {
                if sem.redacted {
                    return None;
                }
                let value = sem.value.as_deref().unwrap_or("");
                let start_utf16 = usize::try_from(arg1).ok()?;
                let end_utf16 = usize::try_from(arg2).ok()?;
                let anchor = utf16_to_utf8_offset(value, start_utf16)?;
                let head = utf16_to_utf8_offset(value, end_utf16)?;
                SemanticAction::SetTextSelection(TextSelection { anchor, head })
            }
            _ => return None,
        };
        let allowed = match semantic_action.kind() {
            SemanticActionKind::Focus => {
                sem.focusable || sem.actions.contains(&SemanticActionKind::Focus)
            }
            SemanticActionKind::Blur => {
                self.focused == Some(sem_id) || sem.actions.contains(&SemanticActionKind::Blur)
            }
            kind => sem.actions.contains(&kind),
        };
        allowed.then_some((sem_id, semantic_action))
    }

    fn allocate_id(&mut self, id: SemanticNodeId) -> i32 {
        if let Some(&vid) = self.ids.get(&id) {
            return vid;
        }
        let vid = self.next_id;
        self.next_id = self
            .next_id
            .checked_add(1)
            .expect("Android virtual accessibility IDs exhausted");
        self.ids.insert(id, vid);
        self.by_virtual_id.insert(vid, id);
        vid
    }

    fn rebuild_topology(&mut self) {
        self.parent_of.clear();
        self.folded_into_parent.clear();

        let mut referenced_targets = HashSet::new();
        for sem in self.live_nodes.values() {
            for target in [sem.labelled_by, sem.described_by, sem.controls]
                .into_iter()
                .flatten()
            {
                referenced_targets.insert(target);
            }
            for &child in &sem.children {
                if let Some(child_sem) = self.live_nodes.get(&child)
                    && child_sem.role != Role::TextRun
                {
                    self.parent_of.insert(child, sem.id);
                }
            }
        }

        for (&id, sem) in &self.live_nodes {
            if !supports_label_folding(sem) {
                continue;
            }
            for &child_id in &sem.children {
                let Some(child) = self.live_nodes.get(&child_id) else {
                    continue;
                };
                if is_foldable_label(child, &self.live_nodes, &referenced_targets) {
                    self.folded_into_parent.insert(child_id, id);
                }
            }
        }
    }

    fn collect_preorder(&self, root: SemanticNodeId) -> Vec<SemanticNodeId> {
        let mut visited = HashSet::new();
        let mut out = Vec::new();
        let mut stack = vec![root];
        while let Some(id) = stack.pop() {
            if !visited.insert(id) {
                continue;
            }
            let Some(node) = self.live_nodes.get(&id) else {
                continue;
            };
            if node.role == Role::TextRun || self.folded_into_parent.contains_key(&id) {
                continue;
            }
            out.push(id);
            for &child in node.children.iter().rev() {
                stack.push(child);
            }
        }
        out
    }

    fn build_android_node(&self, id: SemanticNodeId, density: f32) -> AndroidNode {
        let sem = &self.live_nodes[&id];
        let virtual_id = self.ids[&id];
        let parent_id = self
            .parent_of
            .get(&id)
            .and_then(|p| self.ids.get(p).copied())
            .unwrap_or(-1);

        let mut children = Vec::new();
        for &child_id in &sem.children {
            if self.folded_into_parent.contains_key(&child_id) {
                continue;
            }
            if let Some(&child_vid) = self.ids.get(&child_id) {
                children.push(child_vid);
            }
        }

        let folded_text = if sem.label.is_none() && supports_label_folding(sem) {
            let mut parts = Vec::new();
            for &child_id in &sem.children {
                if self.folded_into_parent.get(&child_id) == Some(&id)
                    && let Some(child) = self.live_nodes.get(&child_id)
                    && !child.redacted
                    && let Some(text) = child.label.as_deref().or(child.value.as_deref())
                    && !text.is_empty()
                {
                    parts.push(text);
                }
            }
            (!parts.is_empty()).then(|| parts.join(" "))
        } else {
            None
        };

        let effective_label = sem
            .label
            .as_deref()
            .map(ToOwned::to_owned)
            .or(folded_text)
            .or_else(|| {
                (self.root == Some(id))
                    .then(|| self.title.clone())
                    .flatten()
            });

        let is_text_input = matches!(
            sem.role,
            Role::TextInput | Role::TextArea | Role::PasswordInput
        );
        let (text, content_description) = if is_text_input {
            let txt = (!sem.redacted)
                .then(|| sem.value.as_ref().map(|v| v.to_string()))
                .flatten();
            let desc = effective_label.or_else(|| sem.description.as_ref().map(|d| d.to_string()));
            (txt, desc)
        } else if prefers_content_description(sem.role) {
            let txt = (!sem.redacted)
                .then(|| sem.value.as_ref().map(|v| v.to_string()))
                .flatten();
            let desc = match (effective_label, sem.description.as_deref()) {
                (Some(lbl), Some(d)) => Some(format!("{lbl}. {d}")),
                (Some(lbl), None) => Some(lbl),
                (None, Some(d)) => Some(d.to_string()),
                (None, None) => None,
            };
            (txt, desc)
        } else {
            let txt = if !sem.redacted {
                effective_label.or_else(|| sem.value.as_ref().map(|v| v.to_string()))
            } else {
                None
            };
            let desc = sem.description.as_ref().map(|d| d.to_string());
            (txt, desc)
        };

        let hint_text = sem.placeholder.as_ref().map(|p| p.to_string());
        let state_description = match sem.checked {
            Some(Checked::Mixed) => Some("Partially checked".into()),
            _ => None,
        };
        let view_id_resource_name = sem.automation_id.as_ref().map(|a| a.to_string());

        let bounds_px = scale_bounds(sem.bounds, density);

        let mut flags = 0_i32;
        if !sem.disabled {
            flags |= FLAG_ENABLED;
        }
        if sem.actions.contains(&SemanticActionKind::Click) {
            flags |= FLAG_CLICKABLE;
        }
        if sem.focusable || sem.actions.contains(&SemanticActionKind::Focus) {
            flags |= FLAG_FOCUSABLE;
        }
        if self.focused == Some(id) {
            flags |= FLAG_FOCUSED;
        }
        if let Some(checked) = sem.checked {
            flags |= FLAG_CHECKABLE;
            if checked == Checked::Checked {
                flags |= FLAG_CHECKED;
            }
        }
        if sem.selected == Some(true) {
            flags |= FLAG_SELECTED;
        }
        if sem.redacted || sem.role == Role::PasswordInput {
            flags |= FLAG_PASSWORD;
        }
        if is_text_input && !sem.read_only {
            flags |= FLAG_EDITABLE;
        }
        if sem.role == Role::TextArea {
            flags |= FLAG_MULTILINE;
        }
        if sem.role == Role::Heading {
            flags |= FLAG_HEADING;
        }
        if matches!(
            sem.role,
            Role::ScrollView | Role::List | Role::ListBox | Role::Tree
        ) {
            flags |= FLAG_SCROLLABLE;
        }
        match sem.live {
            LiveRegion::Off => {}
            LiveRegion::Polite => flags |= FLAG_LIVE_POLITE,
            LiveRegion::Assertive => flags |= FLAG_LIVE_ASSERTIVE,
        }
        if !sem.read_only && sem.actions.contains(&SemanticActionKind::SetValue) {
            flags |= FLAG_ACTION_SET_TEXT;
        }
        if sem.actions.contains(&SemanticActionKind::Increment) {
            flags |= FLAG_ACTION_INCREMENT;
        }
        if sem.actions.contains(&SemanticActionKind::Decrement) {
            flags |= FLAG_ACTION_DECREMENT;
        }
        if !sem.read_only && sem.actions.contains(&SemanticActionKind::SetNumericValue) {
            flags |= FLAG_ACTION_SET_PROGRESS;
        }
        if sem.actions.contains(&SemanticActionKind::Expand) {
            flags |= FLAG_ACTION_EXPAND;
        }
        if sem.actions.contains(&SemanticActionKind::Collapse) {
            flags |= FLAG_ACTION_COLLAPSE;
        }
        if sem.actions.contains(&SemanticActionKind::ScrollIntoView) {
            flags |= FLAG_ACTION_SCROLL_INTO_VIEW;
        }
        if !sem.redacted && sem.actions.contains(&SemanticActionKind::SetTextSelection) {
            flags |= FLAG_ACTION_SET_SELECTION;
        }

        let labelled_by_id = sem
            .labelled_by
            .and_then(|target| {
                self.ids.get(&target).copied().or_else(|| {
                    self.folded_into_parent
                        .get(&target)
                        .and_then(|p| self.ids.get(p).copied())
                })
            })
            .unwrap_or(-1);

        let (sel_start_utf16, sel_end_utf16) = if !sem.redacted
            && let Some(sel) = sem.text_selection
        {
            let val = sem.value.as_deref().unwrap_or("");
            (
                utf8_to_utf16_offset(val, sel.anchor)
                    .and_then(|n| i32::try_from(n).ok())
                    .unwrap_or(-1),
                utf8_to_utf16_offset(val, sel.head)
                    .and_then(|n| i32::try_from(n).ok())
                    .unwrap_or(-1),
            )
        } else {
            (-1, -1)
        };

        let extras = [
            labelled_by_id,
            sem.row_count
                .or(sem.size_of_set)
                .and_then(|v| i32::try_from(v).ok())
                .unwrap_or(-1),
            sem.column_count
                .and_then(|v| i32::try_from(v).ok())
                .unwrap_or(-1),
            sem.row_index
                .or_else(|| sem.position_in_set.map(|p| p.saturating_sub(1)))
                .and_then(|v| i32::try_from(v).ok())
                .unwrap_or(-1),
            sem.column_index
                .and_then(|v| i32::try_from(v).ok())
                .unwrap_or(-1),
            sel_start_utf16,
            sel_end_utf16,
        ];

        let range = if !sem.redacted
            && matches!(
                sem.role,
                Role::Slider | Role::ProgressBar | Role::SpinButton
            )
            && let (Some(min), Some(max), Some(cur)) =
                (sem.min_value, sem.max_value, sem.numeric_value)
        {
            Some([min as f32, max as f32, cur as f32])
        } else {
            None
        };

        AndroidNode {
            virtual_id,
            parent_id,
            children,
            class_name: map_class_name(sem.role),
            text,
            content_description,
            hint_text,
            state_description,
            view_id_resource_name,
            bounds_px,
            flags,
            extras,
            range,
        }
    }
}

fn supports_label_folding(sem: &SemanticNode) -> bool {
    sem.label.is_none()
        && matches!(
            sem.role,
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
    live_nodes: &HashMap<SemanticNodeId, SemanticNode>,
    referenced_targets: &HashSet<SemanticNodeId>,
) -> bool {
    child.role == Role::Label
        && !child.redacted
        && child.automation_id.is_none()
        && child.actions.is_empty()
        && child.live == LiveRegion::Off
        && !referenced_targets.contains(&child.id)
        && child.children.iter().all(|grandchild| {
            live_nodes
                .get(grandchild)
                .is_none_or(|g| g.role == Role::TextRun)
        })
}

fn prefers_content_description(role: Role) -> bool {
    matches!(
        role,
        Role::Window
            | Role::Application
            | Role::Group
            | Role::Region
            | Role::ScrollView
            | Role::List
            | Role::ListBox
            | Role::Tree
            | Role::TabPanel
            | Role::Table
            | Role::Toolbar
            | Role::Dialog
            | Role::AlertDialog
            | Role::Menu
            | Role::Image
    )
}

fn map_class_name(role: Role) -> &'static str {
    match role {
        Role::Button | Role::MenuItem => "android.widget.Button",
        Role::CheckBox => "android.widget.CheckBox",
        Role::Switch => "android.widget.Switch",
        Role::Radio => "android.widget.RadioButton",
        Role::TextInput | Role::TextArea | Role::PasswordInput => "android.widget.EditText",
        Role::Slider => "android.widget.SeekBar",
        Role::ProgressBar => "android.widget.ProgressBar",
        Role::List | Role::ListBox | Role::Tree => "android.widget.ListView",
        Role::ScrollView => "android.widget.ScrollView",
        Role::Image => "android.widget.ImageView",
        Role::Label | Role::Heading => "android.widget.TextView",
        Role::TabList => "android.widget.TabWidget",
        Role::Table => "android.widget.GridView",
        _ => "android.view.View",
    }
}

fn scale_bounds(bounds: Option<SurfaceRect>, density: f32) -> [i32; 4] {
    let Some(rect) = bounds else {
        return [0, 0, 0, 0];
    };
    let scale = if density.is_finite() && density > 0.0 {
        f64::from(density)
    } else {
        1.0
    };
    let x = f64::from(rect.origin.x);
    let y = f64::from(rect.origin.y);
    let w = f64::from(rect.size.width).max(0.0);
    let h = f64::from(rect.size.height).max(0.0);
    let left = (x * scale).round() as i32;
    let top = (y * scale).round() as i32;
    let right = ((x + w) * scale).round() as i32;
    let bottom = ((y + h) * scale).round() as i32;
    [left, top, right.max(left), bottom.max(top)]
}

fn utf8_to_utf16_offset(text: &str, utf8_byte: usize) -> Option<usize> {
    let clamped = utf8_byte.min(text.len());
    text.get(..clamped)
        .map(|prefix| prefix.encode_utf16().count())
}

fn utf16_to_utf8_offset(text: &str, utf16_units: usize) -> Option<usize> {
    if utf16_units == 0 {
        return Some(0);
    }
    let mut count = 0_usize;
    for (byte_idx, ch) in text.char_indices() {
        if count == utf16_units {
            return Some(byte_idx);
        }
        count += ch.len_utf16();
        if count == utf16_units {
            return Some(byte_idx + ch.len_utf8());
        }
    }
    None
}
