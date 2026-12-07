use solor::{
    Checked, LiveRegion, Orientation, Role, SemanticAction, SemanticActionKind, SemanticNode,
    SemanticNodeId, SemanticTree, SemanticUpdate, SharedString, platform::SurfaceRect,
};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ElementTag {
    Div,
    Span,
    Button,
    InputText,
    InputPassword,
    InputRange,
    TextArea,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ImeAriaMirror {
    pub label: Option<String>,
    pub description: Option<String>,
    pub placeholder: Option<String>,
    pub labelled_by: Option<String>,
    pub described_by: Option<String>,
    pub read_only: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ProjectedNode {
    pub dom_id: String,
    pub tag: ElementTag,
    pub attributes: Vec<(&'static str, String)>,
    pub text_content: Option<String>,
    pub input_value: Option<String>,
    pub bounds: Option<SurfaceRect>,
    pub children: Vec<SemanticNodeId>,
    pub is_text_input: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum DomPatch {
    Create {
        id: SemanticNodeId,
        node: ProjectedNode,
    },
    Replace {
        id: SemanticNodeId,
        node: ProjectedNode,
    },
    UpdateAttrs {
        id: SemanticNodeId,
        set: Vec<(&'static str, String)>,
        remove: Vec<&'static str>,
    },
    SetText {
        id: SemanticNodeId,
        text: Option<String>,
    },
    SetValue {
        id: SemanticNodeId,
        value: Option<String>,
    },
    SetBounds {
        id: SemanticNodeId,
        bounds: Option<SurfaceRect>,
    },
    SetChildren {
        id: SemanticNodeId,
        children: Vec<SemanticNodeId>,
    },
    Remove {
        id: SemanticNodeId,
    },
    SetRoot {
        id: SemanticNodeId,
    },
    SetFocus {
        id: Option<SemanticNodeId>,
        is_text_input: bool,
    },
}

pub(crate) struct AriaState {
    scope_id: u64,
    next_id: u64,
    title: Option<String>,
    root: Option<SemanticNodeId>,
    focused: Option<SemanticNodeId>,
    dom_ids: HashMap<SemanticNodeId, String>,
    by_dom_id: HashMap<String, SemanticNodeId>,
    live_nodes: HashMap<SemanticNodeId, SemanticNode>,
    projected: HashMap<SemanticNodeId, ProjectedNode>,
}

impl AriaState {
    pub(crate) fn new(scope_id: u64, title: Option<String>) -> Self {
        Self {
            scope_id,
            next_id: 1,
            title,
            root: None,
            focused: None,
            dom_ids: HashMap::new(),
            by_dom_id: HashMap::new(),
            live_nodes: HashMap::new(),
            projected: HashMap::new(),
        }
    }

    pub(crate) fn apply_initial(&mut self, tree: SemanticTree) -> Vec<DomPatch> {
        let mut patches = self.clear();
        self.root = Some(tree.root);
        self.focused = tree.focused;
        self.live_nodes = tree.nodes;

        let ordered_ids = collect_preorder_ids(&self.live_nodes, tree.root);
        for &id in &ordered_ids {
            self.allocate_dom_id(id);
        }

        let mut root_ready = false;
        let mut pending_children = Vec::new();
        for id in ordered_ids {
            let node = self.project_node(id);
            if Some(id) == self.root {
                root_ready = true;
            }
            if !node.children.is_empty() {
                pending_children.push((id, node.children.clone()));
            }
            self.projected.insert(id, node.clone());
            patches.push(DomPatch::Create { id, node });
        }
        for (id, children) in pending_children {
            patches.push(DomPatch::SetChildren { id, children });
        }

        if root_ready && let Some(root) = self.root {
            patches.push(DomPatch::SetRoot { id: root });
        }
        if self.focused.is_some() {
            patches.push(self.focus_patch());
        }
        patches
    }

    pub(crate) fn apply_update(&mut self, update: SemanticUpdate) -> Vec<DomPatch> {
        let mut patches = Vec::new();
        let prev_root = self.root;
        let prev_focused = self.focused;
        self.root = Some(update.root);
        self.focused = update.focused;

        let mut newly_added = HashSet::new();
        let mut removed_ids = HashSet::new();
        let mut touched_seen = HashSet::new();
        let mut ordered_touched = Vec::new();
        let mut push_touched = |id: SemanticNodeId| {
            if touched_seen.insert(id) {
                ordered_touched.push(id);
            }
        };

        for id in update.removed {
            self.live_nodes.remove(&id);
            self.release_dom_id(id);
            if self.projected.remove(&id).is_some() {
                patches.push(DomPatch::Remove { id });
                removed_ids.insert(id);
            }
        }

        for node in update.updated {
            let id = node.id;
            let included = include_in_aria_tree(&node);
            let existed = self.dom_ids.contains_key(&id);
            self.live_nodes.insert(id, node);
            if included {
                if !existed {
                    self.allocate_dom_id(id);
                    newly_added.insert(id);
                }
                push_touched(id);
            } else {
                self.release_dom_id(id);
                if self.projected.remove(&id).is_some() {
                    patches.push(DomPatch::Remove { id });
                    removed_ids.insert(id);
                }
            }
        }

        if prev_root != self.root {
            if let Some(old) = prev_root
                && self.projected.contains_key(&old)
            {
                push_touched(old);
            }
            if let Some(new_root) = self.root
                && self.live_nodes.contains_key(&new_root)
            {
                push_touched(new_root);
            }
        }

        // Re-project live nodes whose relation targets or children changed across IDs.
        if !newly_added.is_empty() || !removed_ids.is_empty() {
            for (&id, sem) in &self.live_nodes {
                if !self.dom_ids.contains_key(&id) {
                    continue;
                }
                let references_changed = [sem.labelled_by, sem.described_by, sem.controls]
                    .into_iter()
                    .flatten()
                    .any(|target| newly_added.contains(&target) || removed_ids.contains(&target))
                    || sem
                        .children
                        .iter()
                        .any(|child| newly_added.contains(child) || removed_ids.contains(child));
                if references_changed {
                    push_touched(id);
                }
            }
        }

        let mut deferred_children = Vec::new();
        for id in ordered_touched {
            if !self.dom_ids.contains_key(&id) {
                continue;
            }
            let next = self.project_node(id);
            match self.projected.get(&id).cloned() {
                None => {
                    if !next.children.is_empty() {
                        deferred_children.push((id, next.children.clone()));
                    }
                    self.projected.insert(id, next.clone());
                    patches.push(DomPatch::Create { id, node: next });
                }
                Some(prev) if prev == next => {}
                Some(prev) if prev.tag != next.tag => {
                    if !next.children.is_empty() {
                        deferred_children.push((id, next.children.clone()));
                    }
                    self.projected.insert(id, next.clone());
                    patches.push(DomPatch::Replace { id, node: next });
                }
                Some(prev) => {
                    let mut node_patches = Vec::new();
                    diff_node_fields(id, &prev, &next, &mut node_patches);
                    for patch in node_patches {
                        if let DomPatch::SetChildren { id, children } = patch {
                            deferred_children.push((id, children));
                        } else {
                            patches.push(patch);
                        }
                    }
                    self.projected.insert(id, next);
                }
            }
        }
        for (id, children) in deferred_children {
            patches.push(DomPatch::SetChildren { id, children });
        }

        if prev_root != self.root
            && let Some(root) = self.root
            && self.projected.contains_key(&root)
        {
            patches.push(DomPatch::SetRoot { id: root });
        }
        if prev_focused != self.focused {
            patches.push(self.focus_patch());
        }

        patches
    }

    pub(crate) fn set_title(&mut self, title: Option<String>) -> Vec<DomPatch> {
        if self.title == title {
            return Vec::new();
        }
        self.title = title;
        let mut patches = Vec::new();
        if let Some(root) = self.root
            && let Some(prev) = self.projected.get(&root).cloned()
        {
            let next = self.project_node(root);
            if prev != next {
                diff_node_fields(root, &prev, &next, &mut patches);
                self.projected.insert(root, next);
            }
        }
        patches
    }

    pub(crate) fn clear(&mut self) -> Vec<DomPatch> {
        let mut patches: Vec<DomPatch> = self
            .projected
            .keys()
            .copied()
            .map(|id| DomPatch::Remove { id })
            .collect();
        if self.focused.is_some() {
            patches.push(DomPatch::SetFocus {
                id: None,
                is_text_input: false,
            });
        }
        self.root = None;
        self.focused = None;
        self.dom_ids.clear();
        self.by_dom_id.clear();
        self.live_nodes.clear();
        self.projected.clear();
        patches
    }

    pub(crate) fn resolve_dom_id(&self, dom_id: &str) -> Option<SemanticNodeId> {
        self.by_dom_id.get(dom_id).copied()
    }

    pub(crate) fn focused(&self) -> Option<SemanticNodeId> {
        self.focused
    }

    pub(crate) fn ime_mirror_attrs(&self) -> Option<ImeAriaMirror> {
        let focused = self.focused?;
        let projected = self.projected.get(&focused)?;
        if !projected.is_text_input {
            return None;
        }
        let sem = self.live_nodes.get(&focused)?;
        Some(ImeAriaMirror {
            label: sem.label.as_ref().map(|s| s.to_string()),
            description: sem.description.as_ref().map(|s| s.to_string()),
            placeholder: sem.placeholder.as_ref().map(|s| s.to_string()),
            labelled_by: sem
                .labelled_by
                .and_then(|id| self.dom_ids.get(&id).cloned()),
            described_by: sem
                .described_by
                .and_then(|id| self.dom_ids.get(&id).cloned()),
            read_only: sem.read_only,
        })
    }

    pub(crate) fn translate_click(&self, target: SemanticNodeId) -> Option<SemanticAction> {
        let node = self.live_nodes.get(&target)?;
        if node.disabled || !node.actions.contains(&SemanticActionKind::Click) {
            return None;
        }
        Some(SemanticAction::Click)
    }

    pub(crate) fn translate_focus(&self, target: SemanticNodeId) -> Option<SemanticAction> {
        let node = self.live_nodes.get(&target)?;
        if node.disabled || (!node.focusable && !node.actions.contains(&SemanticActionKind::Focus))
        {
            return None;
        }
        Some(SemanticAction::Focus)
    }

    pub(crate) fn translate_input_value(
        &self,
        target: SemanticNodeId,
        raw: &str,
    ) -> Option<SemanticAction> {
        let node = self.live_nodes.get(&target)?;
        if node.disabled || node.read_only {
            return None;
        }
        match node.role {
            Role::Slider | Role::SpinButton => {
                let value = raw.trim().parse::<f64>().ok()?;
                if value.is_finite() && node.actions.contains(&SemanticActionKind::SetNumericValue)
                {
                    Some(SemanticAction::SetNumericValue(value))
                } else {
                    None
                }
            }
            Role::TextInput | Role::TextArea | Role::PasswordInput => {
                if node.actions.contains(&SemanticActionKind::SetValue) {
                    Some(SemanticAction::SetValue(SharedString::from(raw.to_owned())))
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    fn focus_patch(&self) -> DomPatch {
        let is_text_input = self
            .focused
            .and_then(|id| self.projected.get(&id))
            .is_some_and(|node| node.is_text_input);
        DomPatch::SetFocus {
            id: self.focused,
            is_text_input,
        }
    }

    fn allocate_dom_id(&mut self, id: SemanticNodeId) -> &str {
        if !self.dom_ids.contains_key(&id) {
            let seq = self.next_id;
            self.next_id = self.next_id.checked_add(1).expect("ARIA DOM IDs exhausted");
            let dom_id = format!("solor-a11y-{}-{seq}", self.scope_id);
            self.by_dom_id.insert(dom_id.clone(), id);
            self.dom_ids.insert(id, dom_id);
        }
        &self.dom_ids[&id]
    }

    fn release_dom_id(&mut self, id: SemanticNodeId) {
        if let Some(dom_id) = self.dom_ids.remove(&id) {
            self.by_dom_id.remove(&dom_id);
        }
    }

    fn project_node(&self, id: SemanticNodeId) -> ProjectedNode {
        let sem = &self.live_nodes[&id];
        let dom_id = self.dom_ids[&id].clone();
        let tag = map_element_tag(sem.role);
        let is_void_control = matches!(
            tag,
            ElementTag::InputText
                | ElementTag::InputPassword
                | ElementTag::InputRange
                | ElementTag::TextArea
        );
        let is_text_input = matches!(
            sem.role,
            Role::TextInput | Role::TextArea | Role::PasswordInput
        );
        let has_window_name =
            sem.label.is_some() || (self.root == Some(id) && self.title.is_some());

        let mut attributes: Vec<(&'static str, String)> = Vec::new();
        match tag {
            ElementTag::Button => attributes.push(("type", "button".into())),
            ElementTag::InputText => attributes.push(("type", "text".into())),
            ElementTag::InputPassword => attributes.push(("type", "password".into())),
            ElementTag::InputRange => attributes.push(("type", "range".into())),
            ElementTag::TextArea => attributes.push(("aria-multiline", "true".into())),
            ElementTag::Div => {
                let aria_role = map_aria_role(sem.role, has_window_name);
                attributes.push(("role", aria_role.into()));
            }
            ElementTag::Span => {}
        }

        if let Some(automation_id) = &sem.automation_id {
            attributes.push(("data-solor-automation-id", automation_id.to_string()));
        }

        if sem.role != Role::Label {
            if let Some(label) = &sem.label {
                attributes.push(("aria-label", label.to_string()));
            } else if self.root == Some(id)
                && let Some(title) = &self.title
            {
                attributes.push(("aria-label", title.clone()));
            }
        }

        if let Some(description) = &sem.description {
            attributes.push(("aria-description", description.to_string()));
        }
        if let Some(placeholder) = &sem.placeholder {
            attributes.push(("aria-placeholder", placeholder.to_string()));
            if is_text_input {
                attributes.push(("placeholder", placeholder.to_string()));
            }
        }

        if let Some(checked) = sem.checked {
            attributes.push((
                "aria-checked",
                match checked {
                    Checked::Unchecked => "false",
                    Checked::Checked => "true",
                    Checked::Mixed => "mixed",
                }
                .into(),
            ));
        }
        if let Some(selected) = sem.selected {
            attributes.push(("aria-selected", bool_str(selected).into()));
        }
        if let Some(expanded) = sem.expanded {
            attributes.push(("aria-expanded", bool_str(expanded).into()));
        }
        if let Some(orientation) = sem.orientation {
            attributes.push((
                "aria-orientation",
                match orientation {
                    Orientation::Horizontal => "horizontal",
                    Orientation::Vertical => "vertical",
                }
                .into(),
            ));
        }
        if let Some(level) = sem.level {
            attributes.push(("aria-level", level.to_string()));
        }
        if let Some(pos) = sem.position_in_set {
            attributes.push(("aria-posinset", pos.to_string()));
        }
        if let Some(size) = sem.size_of_set {
            attributes.push(("aria-setsize", size.to_string()));
        }
        if let Some(row_idx) = sem.row_index {
            attributes.push(("aria-rowindex", row_idx.to_string()));
        }
        if let Some(col_idx) = sem.column_index {
            attributes.push(("aria-colindex", col_idx.to_string()));
        }
        if let Some(row_cnt) = sem.row_count {
            attributes.push(("aria-rowcount", row_cnt.to_string()));
        }
        if let Some(col_cnt) = sem.column_count {
            attributes.push(("aria-colcount", col_cnt.to_string()));
        }

        match sem.live {
            LiveRegion::Off => {}
            LiveRegion::Polite => attributes.push(("aria-live", "polite".into())),
            LiveRegion::Assertive => attributes.push(("aria-live", "assertive".into())),
        }
        if sem.modal {
            attributes.push(("aria-modal", "true".into()));
        }
        if sem.disabled {
            attributes.push(("aria-disabled", "true".into()));
            if matches!(
                tag,
                ElementTag::Button
                    | ElementTag::InputText
                    | ElementTag::InputPassword
                    | ElementTag::InputRange
                    | ElementTag::TextArea
            ) {
                attributes.push(("disabled", String::new()));
            }
        }
        if sem.read_only {
            attributes.push(("aria-readonly", "true".into()));
            if is_text_input {
                attributes.push(("readonly", String::new()));
            }
        }

        if let Some(target_dom) = sem.labelled_by.and_then(|t| self.dom_ids.get(&t)) {
            attributes.push(("aria-labelledby", target_dom.clone()));
        }
        if let Some(target_dom) = sem.described_by.and_then(|t| self.dom_ids.get(&t)) {
            attributes.push(("aria-describedby", target_dom.clone()));
        }
        if let Some(target_dom) = sem.controls.and_then(|t| self.dom_ids.get(&t)) {
            attributes.push(("aria-controls", target_dom.clone()));
        }

        if let Some(min) = sem.min_value {
            let formatted = format!("{min}");
            attributes.push(("aria-valuemin", formatted.clone()));
            if tag == ElementTag::InputRange {
                attributes.push(("min", formatted));
            }
        }
        if let Some(max) = sem.max_value {
            let formatted = format!("{max}");
            attributes.push(("aria-valuemax", formatted.clone()));
            if tag == ElementTag::InputRange {
                attributes.push(("max", formatted));
            }
        }
        if let Some(step) = sem.step_value
            && tag == ElementTag::InputRange
        {
            attributes.push(("step", format!("{step}")));
        }
        if !sem.redacted
            && let Some(num) = sem.numeric_value
        {
            attributes.push(("aria-valuenow", format!("{num}")));
        }

        if (sem.focusable || sem.actions.contains(&SemanticActionKind::Focus)) && !sem.disabled {
            attributes.push(("tabindex", "-1".into()));
        }

        let text_content = if sem.role == Role::Label && !sem.redacted {
            sem.label
                .as_ref()
                .or(sem.value.as_ref())
                .map(|s| s.to_string())
        } else {
            None
        };

        let input_value = match tag {
            ElementTag::InputText | ElementTag::TextArea => {
                if sem.redacted {
                    Some(String::new())
                } else {
                    Some(
                        sem.value
                            .as_ref()
                            .map(|v| v.to_string())
                            .unwrap_or_default(),
                    )
                }
            }
            ElementTag::InputPassword => Some(String::new()),
            ElementTag::InputRange => (!sem.redacted).then(|| {
                sem.numeric_value
                    .map(|v| format!("{v}"))
                    .unwrap_or_default()
            }),
            ElementTag::Div | ElementTag::Span | ElementTag::Button => None,
        };

        let children = if is_void_control {
            Vec::new()
        } else {
            sem.children
                .iter()
                .copied()
                .filter(|child| self.dom_ids.contains_key(child))
                .collect()
        };

        ProjectedNode {
            dom_id,
            tag,
            attributes,
            text_content,
            input_value,
            bounds: sem.bounds,
            children,
            is_text_input,
        }
    }
}

fn diff_node_fields(
    id: SemanticNodeId,
    prev: &ProjectedNode,
    next: &ProjectedNode,
    patches: &mut Vec<DomPatch>,
) {
    if prev.attributes != next.attributes {
        let mut set = Vec::new();
        let mut remove = Vec::new();
        for (k, v) in &next.attributes {
            let changed = prev
                .attributes
                .iter()
                .find(|(pk, _)| pk == k)
                .is_none_or(|(_, pv)| pv != v);
            if changed {
                set.push((*k, v.clone()));
            }
        }
        for (pk, _) in &prev.attributes {
            if !next.attributes.iter().any(|(nk, _)| nk == pk) {
                remove.push(*pk);
            }
        }
        if !set.is_empty() || !remove.is_empty() {
            patches.push(DomPatch::UpdateAttrs { id, set, remove });
        }
    }
    if prev.text_content != next.text_content {
        patches.push(DomPatch::SetText {
            id,
            text: next.text_content.clone(),
        });
    }
    if prev.input_value != next.input_value {
        patches.push(DomPatch::SetValue {
            id,
            value: next.input_value.clone(),
        });
    }
    if prev.bounds != next.bounds {
        patches.push(DomPatch::SetBounds {
            id,
            bounds: next.bounds,
        });
    }
    if prev.children != next.children {
        patches.push(DomPatch::SetChildren {
            id,
            children: next.children.clone(),
        });
    }
}

fn include_in_aria_tree(node: &SemanticNode) -> bool {
    node.role != Role::TextRun
}

fn map_element_tag(role: Role) -> ElementTag {
    match role {
        Role::Button => ElementTag::Button,
        Role::TextInput => ElementTag::InputText,
        Role::PasswordInput => ElementTag::InputPassword,
        Role::TextArea => ElementTag::TextArea,
        Role::Slider => ElementTag::InputRange,
        Role::Label => ElementTag::Span,
        _ => ElementTag::Div,
    }
}

fn map_aria_role(role: Role, has_window_name: bool) -> &'static str {
    match role {
        Role::Window => {
            if has_window_name {
                "region"
            } else {
                "group"
            }
        }
        Role::Application => "application",
        Role::Group | Role::ScrollView => "group",
        Role::Region => "region",
        Role::Heading => "heading",
        Role::Button => "button",
        Role::CheckBox => "checkbox",
        Role::Switch => "switch",
        Role::Radio => "radio",
        Role::TextInput | Role::TextArea | Role::PasswordInput => "textbox",
        Role::Slider => "slider",
        Role::SpinButton => "spinbutton",
        Role::ProgressBar => "progressbar",
        Role::List => "list",
        Role::ListItem => "listitem",
        Role::ListBox => "listbox",
        Role::ListBoxOption => "option",
        Role::Tree => "tree",
        Role::TreeItem => "treeitem",
        Role::TabList => "tablist",
        Role::Tab => "tab",
        Role::TabPanel => "tabpanel",
        Role::Table => "table",
        Role::Row => "row",
        Role::Cell => "cell",
        Role::ColumnHeader => "columnheader",
        Role::Toolbar => "toolbar",
        Role::Status => "status",
        Role::Alert => "alert",
        Role::Tooltip => "tooltip",
        Role::Dialog => "dialog",
        Role::AlertDialog => "alertdialog",
        Role::Menu => "menu",
        Role::MenuItem => "menuitem",
        Role::ComboBox => "combobox",
        Role::Label | Role::TextRun => "none",
        Role::Image => "img",
    }
}

fn bool_str(value: bool) -> &'static str {
    if value { "true" } else { "false" }
}

fn collect_preorder_ids(
    nodes: &HashMap<SemanticNodeId, SemanticNode>,
    root: SemanticNodeId,
) -> Vec<SemanticNodeId> {
    let mut visited = HashSet::new();
    let mut out = Vec::new();
    let mut stack = vec![root];
    while let Some(id) = stack.pop() {
        if !visited.insert(id) {
            continue;
        }
        let Some(node) = nodes.get(&id) else {
            continue;
        };
        if include_in_aria_tree(node) {
            out.push(id);
        }
        for &child in node.children.iter().rev() {
            stack.push(child);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::Result;
    use solor::{
        SemanticHandle, Styled, Ui, ViewFrame, component, div,
        layout::Size,
        platform::{Presentation, UiWindow, ViewRenderer, WindowHandler},
        px,
        raster::{DeviceSize, RasterFrame, RasterScale, Rgba8},
        text,
        text::TextInputState,
        uniform_list,
    };

    struct NullRenderer;

    impl ViewRenderer for NullRenderer {
        type Target = Rgba8;

        fn render(
            &mut self,
            _frame: ViewFrame,
            _size: Size,
            _scale: RasterScale,
            _reset: bool,
        ) -> Result<<Rgba8 as Presentation>::Frame<'_>> {
            Ok(RasterFrame {
                size: DeviceSize {
                    width: 1,
                    height: 1,
                },
                rgba: &[0, 0, 0, 0],
                damage: Default::default(),
                request_callback: false,
            })
        }
    }

    fn find_created(
        patches: &[DomPatch],
        predicate: impl Fn(&ProjectedNode) -> bool,
    ) -> Option<(SemanticNodeId, &ProjectedNode)> {
        patches.iter().find_map(|patch| match patch {
            DomPatch::Create { id, node } if predicate(node) => Some((*id, node)),
            _ => None,
        })
    }

    fn attr<'a>(node: &'a ProjectedNode, key: &str) -> Option<&'a str> {
        node.attributes
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, v)| v.as_str())
    }

    #[test]
    fn initial_projection_and_incremental_updates_cover_roles_relations_and_redaction() -> Result<()>
    {
        let mut ui = Ui::new();
        let heading = ui.context().signal(SharedString::from_static("Volume"));
        let checked = ui.context().signal(Checked::Mixed);
        let value = ui.context().signal(42.0_f64);
        let secret = ui.context().signal(TextInputState::new("hunter2"));
        let note = ui.context().signal(TextInputState::new("hello"));
        let show_panel = ui.context().signal(true);
        let heading_handle = SemanticHandle::new();
        let panel_handle = SemanticHandle::new();

        let mut window = UiWindow::with_renderer(
            ui,
            component(move |_| {
                div()
                    .size(px(240.0))
                    .child(
                        div()
                            .role(Role::Heading)
                            .level(2)
                            .track_semantics(heading_handle)
                            .child(text(heading)),
                    )
                    .child(
                        div()
                            .role(Role::Button)
                            .label("Action")
                            .controls(panel_handle)
                            .labelled_by(heading_handle)
                            .focusable()
                            .on_click(move |cx| {
                                cx.set(checked, Checked::Checked)?;
                                cx.set(value, 75.0)
                            }),
                    )
                    .child(div().role(Role::CheckBox).checked(checked).focusable())
                    .child(
                        div()
                            .role(Role::Slider)
                            .label("Master")
                            .numeric_value(value)
                            .value_range(0.0, 100.0)
                            .value_step(5.0)
                            .semantic_actions([SemanticActionKind::SetNumericValue])
                            .on_semantic_action(move |action, cx| {
                                if let SemanticAction::SetNumericValue(v) = action {
                                    cx.set(value, *v)?;
                                    Ok(true)
                                } else {
                                    Ok(false)
                                }
                            }),
                    )
                    .child(
                        div()
                            .role(Role::PasswordInput)
                            .label("Password")
                            .placeholder("Enter password")
                            .text_input(secret)
                            .child(text(secret)),
                    )
                    .child(
                        div()
                            .role(Role::TextInput)
                            .label("Note")
                            .text_input(note)
                            .child(text(note)),
                    )
                    .child(
                        uniform_list(3_usize, px(20.0), |idx| {
                            div().h(px(20.0)).child(text(format!("Item {idx}")))
                        })
                        .h(px(40.0))
                        .w(px(120.0)),
                    )
                    .child_when(show_panel, move || {
                        div().role(Role::TabPanel).track_semantics(panel_handle)
                    })
                    .child(
                        div()
                            .role(Role::Button)
                            .label("Hide panel")
                            .on_click(move |cx| cx.set(show_panel, false)),
                    )
            }),
            NullRenderer,
        )?;
        let _ = window.frame(
            Size {
                width: px(240.0),
                height: px(240.0),
            },
            RasterScale(1.0),
        )?;
        window.frame_submitted()?;

        // Incremental semantic diffs are disabled until enabled by the host.
        assert!(window.take_semantic_updates()?.is_none());
        window.set_semantics_enabled(true)?;
        let tree = window
            .semantic_tree()?
            .expect("semantic tree after activation");

        let mut aria = AriaState::new(7, Some("Demo Web App".into()));
        let patches = aria.apply_initial(tree);

        let (root_id, root_node) = find_created(&patches, |n| attr(n, "role") == Some("region"))
            .expect("root region with title");
        assert!(patches.iter().any(|p| matches!(p, DomPatch::SetChildren { id, children } if *id == root_id && !children.is_empty())));
        assert_eq!(attr(root_node, "aria-label"), Some("Demo Web App"));

        let (heading_id, heading_node) =
            find_created(&patches, |n| attr(n, "role") == Some("heading")).expect("heading");
        assert_eq!(attr(heading_node, "aria-level"), Some("2"));

        let (_, label_node) = find_created(&patches, |n| {
            n.tag == ElementTag::Span && n.text_content.as_deref() == Some("Volume")
        })
        .expect("label span");
        assert_eq!(attr(label_node, "aria-label"), None);

        let (button_id, button_node) = find_created(&patches, |n| {
            n.tag == ElementTag::Button && attr(n, "aria-label") == Some("Action")
        })
        .expect("button");
        assert_eq!(attr(button_node, "type"), Some("button"));
        assert_eq!(attr(button_node, "aria-label"), Some("Action"));
        assert_eq!(
            attr(button_node, "aria-labelledby"),
            Some(heading_node.dom_id.as_str())
        );
        assert_eq!(attr(button_node, "tabindex"), Some("-1"));
        assert!(attr(button_node, "aria-controls").is_some());

        let (hide_button_id, _) = find_created(&patches, |n| {
            n.tag == ElementTag::Button && attr(n, "aria-label") == Some("Hide panel")
        })
        .expect("hide button");
        let (panel_id, _) =
            find_created(&patches, |n| attr(n, "role") == Some("tabpanel")).expect("tabpanel");
        assert_eq!(
            attr(button_node, "aria-controls"),
            Some(aria.projected[&panel_id].dom_id.as_str())
        );

        let (_, checkbox_node) =
            find_created(&patches, |n| attr(n, "role") == Some("checkbox")).expect("checkbox");
        assert_eq!(attr(checkbox_node, "aria-checked"), Some("mixed"));

        let (slider_id, slider_node) =
            find_created(&patches, |n| n.tag == ElementTag::InputRange).expect("slider");
        assert_eq!(attr(slider_node, "min"), Some("0"));
        assert_eq!(attr(slider_node, "max"), Some("100"));
        assert_eq!(attr(slider_node, "step"), Some("5"));
        assert_eq!(attr(slider_node, "aria-valuenow"), Some("42"));
        assert_eq!(slider_node.input_value.as_deref(), Some("42"));

        let (_, pw_node) =
            find_created(&patches, |n| n.tag == ElementTag::InputPassword).expect("password");
        assert_eq!(attr(pw_node, "aria-label"), Some("Password"));
        assert_eq!(attr(pw_node, "placeholder"), Some("Enter password"));
        assert_eq!(pw_node.input_value.as_deref(), Some(""));
        assert!(pw_node.is_text_input);
        assert!(pw_node.children.is_empty());

        let (note_id, note_node) =
            find_created(&patches, |n| n.tag == ElementTag::InputText).expect("note text input");
        assert_eq!(note_node.input_value.as_deref(), Some("hello"));
        assert!(note_node.children.is_empty());
        assert!(
            !aria
                .dom_ids
                .values()
                .any(
                    |id| aria.projected[&aria.by_dom_id[id]].tag == ElementTag::Div
                        && attr(&aria.projected[&aria.by_dom_id[id]], "role") == Some("none")
                )
        );

        let (_, list_node) =
            find_created(&patches, |n| attr(n, "role") == Some("list")).expect("list");
        assert_eq!(attr(list_node, "aria-setsize"), Some("3"));

        assert_eq!(aria.resolve_dom_id(&button_node.dom_id), Some(button_id));
        assert_ne!(heading_id, root_id);

        // No-op diff produces zero patches.
        assert!(window.take_semantic_updates()?.is_none());

        // Action translation + incremental update round-trip.
        let click = aria.translate_click(button_id).expect("click action");
        assert!(window.dispatch_semantic_action(button_id, click)?);
        let _ = window.frame(
            Size {
                width: px(240.0),
                height: px(240.0),
            },
            RasterScale(1.0),
        )?;
        window.frame_submitted()?;
        let update = window.take_semantic_updates()?.expect("semantic diff");
        let diff_patches = aria.apply_update(update);
        assert!(diff_patches.iter().any(|p| matches!(
            p,
            DomPatch::UpdateAttrs { set, .. }
                if set.iter().any(|(k, v)| *k == "aria-checked" && v == "true")
        )));
        assert!(diff_patches.iter().any(|p| matches!(
            p,
            DomPatch::SetValue { id, value } if *id == slider_id && value.as_deref() == Some("75")
        )));

        // Range numeric update via DOM input translation.
        let set_slider = aria
            .translate_input_value(slider_id, "88.5")
            .expect("slider value action");
        assert_eq!(set_slider, SemanticAction::SetNumericValue(88.5));
        assert!(window.dispatch_semantic_action(slider_id, set_slider)?);

        // Dynamic focus & IME aria mirror.
        window.event(solor::platform::WindowEvent::KeyboardFocus(true))?;
        let focus_note = aria.translate_focus(note_id).expect("focus action");
        assert!(window.dispatch_semantic_action(note_id, focus_note)?);
        let _ = window.frame(
            Size {
                width: px(240.0),
                height: px(240.0),
            },
            RasterScale(1.0),
        )?;
        window.frame_submitted()?;
        let update = window.take_semantic_updates()?.expect("focus diff");
        let focus_patches = aria.apply_update(update);
        assert!(focus_patches.iter().any(|p| matches!(
            p,
            DomPatch::SetFocus {
                id: Some(focused),
                is_text_input: true,
            } if *focused == note_id
        )));
        assert_eq!(aria.focused(), Some(note_id));
        let mirror = aria.ime_mirror_attrs().expect("ime mirror");
        assert_eq!(mirror.label.as_deref(), Some("Note"));
        assert!(!mirror.read_only);

        // Title change updates root aria-label incrementally.
        let title_patches = aria.set_title(Some("Renamed Title".into()));
        assert!(title_patches.iter().any(|p| matches!(
            p,
            DomPatch::UpdateAttrs { id, set, .. }
                if *id == root_id && set.iter().any(|(k, v)| *k == "aria-label" && v == "Renamed Title")
        )));

        // Removing the controlled panel removes both the node and stale `aria-controls`.
        let hide_click = aria.translate_click(hide_button_id).expect("hide click");
        assert!(window.dispatch_semantic_action(hide_button_id, hide_click)?);
        let _ = window.frame(
            Size {
                width: px(240.0),
                height: px(240.0),
            },
            RasterScale(1.0),
        )?;
        window.frame_submitted()?;
        let remove_update = window.take_semantic_updates()?.expect("removal diff");
        let remove_patches = aria.apply_update(remove_update);
        assert!(
            remove_patches
                .iter()
                .any(|p| matches!(p, DomPatch::Remove { id } if *id == panel_id))
        );
        assert!(remove_patches.iter().any(|p| matches!(
            p,
            DomPatch::UpdateAttrs { id, remove, .. }
                if *id == button_id && remove.contains(&"aria-controls")
        )));

        Ok(())
    }

    #[test]
    fn disabled_and_password_inputs_preserve_redaction_and_clear_resets_dom() -> Result<()> {
        let mut ui = Ui::new();
        let secret = ui.context().signal(TextInputState::new("s3cr3t"));
        let editable = ui.context().signal(TextInputState::new("alpha"));

        let mut window = UiWindow::with_renderer(
            ui,
            component(move |_| {
                div()
                    .size(px(200.0))
                    .child(
                        div()
                            .role(Role::PasswordInput)
                            .label("PIN")
                            .placeholder("Digits")
                            .text_input(secret)
                            .child(text(secret)),
                    )
                    .child(
                        div()
                            .role(Role::TextInput)
                            .label("Search")
                            .text_input(editable)
                            .child(text(editable)),
                    )
                    .child(
                        div()
                            .role(Role::Button)
                            .label("Locked")
                            .focusable()
                            .disabled(true),
                    )
            }),
            NullRenderer,
        )?;
        let _ = window.frame(
            Size {
                width: px(200.0),
                height: px(200.0),
            },
            RasterScale(1.0),
        )?;
        window.frame_submitted()?;
        window.set_semantics_enabled(true)?;
        window.event(solor::platform::WindowEvent::KeyboardFocus(true))?;

        let mut aria = AriaState::new(9, None);
        let init = aria.apply_initial(window.semantic_tree()?.expect("tree"));

        let (pw_id, pw_node) =
            find_created(&init, |n| n.tag == ElementTag::InputPassword).expect("password input");
        assert_eq!(pw_node.input_value.as_deref(), Some(""));

        let (search_id, _) =
            find_created(&init, |n| n.tag == ElementTag::InputText).expect("text input");
        let (locked_id, locked_node) =
            find_created(&init, |n| n.tag == ElementTag::Button).expect("locked button");
        assert_eq!(attr(locked_node, "aria-disabled"), Some("true"));
        assert_eq!(attr(locked_node, "tabindex"), None);
        assert!(aria.translate_click(locked_id).is_none());
        assert!(aria.translate_focus(locked_id).is_none());

        // Focus password input -> IME mirror receives label/placeholder without leaking secret text.
        let focus_pw = aria.translate_focus(pw_id).expect("focus password");
        assert!(window.dispatch_semantic_action(pw_id, focus_pw)?);
        let _ = window.frame(
            Size {
                width: px(200.0),
                height: px(200.0),
            },
            RasterScale(1.0),
        )?;
        window.frame_submitted()?;
        let diff = window.take_semantic_updates()?.expect("pw focus diff");
        let _ = aria.apply_update(diff);
        let mirror = aria.ime_mirror_attrs().expect("pw ime mirror");
        assert_eq!(mirror.label.as_deref(), Some("PIN"));
        assert_eq!(mirror.placeholder.as_deref(), Some("Digits"));

        // TextInput SetValue round-trip through semantic dispatch.
        let set_search = aria
            .translate_input_value(search_id, "beta")
            .expect("set value");
        assert!(window.dispatch_semantic_action(search_id, set_search)?);
        let _ = window.frame(
            Size {
                width: px(200.0),
                height: px(200.0),
            },
            RasterScale(1.0),
        )?;
        window.frame_submitted()?;
        let search_diff = window.take_semantic_updates()?.expect("search diff");
        let search_patches = aria.apply_update(search_diff);
        assert!(search_patches.iter().any(|p| matches!(
            p,
            DomPatch::SetValue { id, value } if *id == search_id && value.as_deref() == Some("beta")
        )));

        let cleared = aria.clear();
        assert!(
            cleared
                .iter()
                .any(|p| matches!(p, DomPatch::Remove { id } if *id == pw_id))
        );
        assert!(cleared.iter().any(|p| matches!(
            p,
            DomPatch::SetFocus {
                id: None,
                is_text_input: false
            }
        )));
        assert!(aria.ime_mirror_attrs().is_none());
        assert!(aria.resolve_dom_id(&pw_node.dom_id).is_none());

        Ok(())
    }
}
