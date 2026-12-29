//! Shared semantic tree and action translation for native AccessKit adapters.

use solor::{
    Checked, LiveRegion, Orientation, Role, SemanticAction, SemanticActionKind, SemanticNode,
    SemanticNodeId, SemanticTree, SemanticUpdate, platform::SurfaceRect, text::TextSelection,
};
use std::collections::{HashMap, HashSet};

const ROOT_NODE_ID: accesskit::NodeId = accesskit::NodeId(0);

struct IdMap {
    root: Option<SemanticNodeId>,
    to_accesskit: HashMap<SemanticNodeId, accesskit::NodeId>,
    from_accesskit: HashMap<accesskit::NodeId, SemanticNodeId>,
    next_id: u64,
}

impl Default for IdMap {
    fn default() -> Self {
        Self {
            root: None,
            to_accesskit: HashMap::new(),
            from_accesskit: HashMap::new(),
            next_id: 1,
        }
    }
}

impl IdMap {
    fn clear(&mut self) {
        self.root = None;
        self.to_accesskit.clear();
        self.from_accesskit.clear();
    }

    fn set_root(&mut self, root: SemanticNodeId) {
        self.root = Some(root);
        self.to_accesskit.insert(root, ROOT_NODE_ID);
        self.from_accesskit.insert(ROOT_NODE_ID, root);
    }

    fn get_or_insert(&mut self, id: SemanticNodeId) -> accesskit::NodeId {
        if self.root == Some(id) {
            return ROOT_NODE_ID;
        }
        if let Some(&ak_id) = self.to_accesskit.get(&id) {
            return ak_id;
        }
        let raw = self.next_id;
        self.next_id = self
            .next_id
            .checked_add(1)
            .expect("accesskit node IDs exhausted");
        let ak_id = accesskit::NodeId(raw);
        self.to_accesskit.insert(id, ak_id);
        self.from_accesskit.insert(ak_id, id);
        ak_id
    }

    fn get(&self, id: SemanticNodeId) -> Option<accesskit::NodeId> {
        self.to_accesskit.get(&id).copied()
    }

    fn resolve(&self, id: accesskit::NodeId) -> Option<SemanticNodeId> {
        self.from_accesskit.get(&id).copied()
    }

    fn retain_live(&mut self, live: &HashMap<SemanticNodeId, SemanticNode>) {
        self.to_accesskit.retain(|id, ak_id| {
            let keep = live.contains_key(id);
            if !keep {
                self.from_accesskit.remove(ak_id);
            }
            keep
        });
    }

    fn remove(&mut self, id: SemanticNodeId) {
        if let Some(ak_id) = self.to_accesskit.remove(&id) {
            self.from_accesskit.remove(&ak_id);
        }
    }
}

/// Maintains stable node identities and text positions for one window.
#[derive(Default)]
pub struct Translator {
    focus: Option<accesskit::NodeId>,
    ids: IdMap,
    live_nodes: HashMap<SemanticNodeId, SemanticNode>,
    parents: HashMap<SemanticNodeId, SemanticNodeId>,
    last_selections: HashMap<SemanticNodeId, accesskit::TextSelection>,
    title: Option<String>,
}

impl Translator {
    /// Creates a translator with a fallback accessible name for the root.
    pub fn new(title: Option<String>) -> Self {
        Self {
            title,
            ..Default::default()
        }
    }

    /// Releases the current tree without recycling descendant IDs.
    pub fn clear(&mut self) {
        self.focus = None;
        self.ids.clear();
        self.live_nodes.clear();
        self.parents.clear();
        self.last_selections.clear();
    }

    /// Updates the fallback name and returns whether it changed.
    pub fn set_title(&mut self, title: Option<String>) -> bool {
        if self.title == title {
            return false;
        }
        self.title = title;
        true
    }

    /// Translates a full snapshot at the window’s device scale.
    pub fn build_initial(&mut self, tree: SemanticTree, scale: f64) -> accesskit::TreeUpdate {
        self.ids.set_root(tree.root);
        self.live_nodes = tree.nodes;
        self.rebuild_parents();
        self.ids.retain_live(&self.live_nodes);
        self.last_selections.clear();

        let keys: Vec<SemanticNodeId> = self.live_nodes.keys().copied().collect();
        for id in &keys {
            self.ids.get_or_insert(*id);
        }

        let mut nodes = Vec::with_capacity(keys.len());
        for id in keys {
            let ak_id = self.ids.get(id).expect("allocated semantic node id");
            let ak_node = self.translate_node(id, scale);
            if let Some(sel) = ak_node.text_selection().copied() {
                self.last_selections.insert(id, sel);
            }
            nodes.push((ak_id, ak_node));
        }

        accesskit::TreeUpdate {
            nodes,
            tree: Some(accesskit::TreeInfo::new(ROOT_NODE_ID)),
            tree_id: accesskit::TreeId::ROOT,
            focus: self.focus_id(tree.focused),
        }
    }

    /// Applies a semantic diff to the last snapshot at the same device scale.
    pub fn build_incremental(
        &mut self,
        update: SemanticUpdate,
        scale: f64,
    ) -> accesskit::TreeUpdate {
        self.ids.set_root(update.root);
        for id in &update.removed {
            self.live_nodes.remove(id);
            self.last_selections.remove(id);
        }

        let mut emit_ids = Vec::with_capacity(update.updated.len());
        let mut emit_set = HashSet::with_capacity(update.updated.len());
        for node in update.updated {
            let id = node.id;
            self.ids.get_or_insert(id);
            for &child in &node.children {
                self.ids.get_or_insert(child);
            }
            if let Some(rel) = node.labelled_by {
                self.ids.get_or_insert(rel);
            }
            if let Some(rel) = node.described_by {
                self.ids.get_or_insert(rel);
            }
            if let Some(rel) = node.controls {
                self.ids.get_or_insert(rel);
            }
            self.live_nodes.insert(id, node);
            if emit_set.insert(id) {
                emit_ids.push(id);
            }
        }
        self.rebuild_parents();

        // If a descendant TextRun or Label updated, re-emit its ancestor TextInput/TextArea
        // when the translated AccessKit TextSelection changed.
        let candidate_inputs: Vec<SemanticNodeId> = emit_ids
            .iter()
            .filter_map(|id| self.owning_text_input(*id))
            .collect();
        for input_id in candidate_inputs {
            if !emit_set.contains(&input_id) {
                let next_sel = self.compute_accesskit_selection(input_id);
                if self.last_selections.get(&input_id).copied() != next_sel
                    && emit_set.insert(input_id)
                {
                    emit_ids.push(input_id);
                }
            }
        }

        let focus = self.focus_id(update.focused);
        let mut nodes = Vec::with_capacity(emit_ids.len());
        for id in emit_ids {
            if !self.live_nodes.contains_key(&id) {
                continue;
            }
            let ak_id = self.ids.get_or_insert(id);
            let ak_node = self.translate_node(id, scale);
            if let Some(sel) = ak_node.text_selection().copied() {
                self.last_selections.insert(id, sel);
            } else {
                self.last_selections.remove(&id);
            }
            nodes.push((ak_id, ak_node));
        }

        for id in update.removed {
            self.ids.remove(id);
        }

        accesskit::TreeUpdate {
            nodes,
            tree: None,
            tree_id: accesskit::TreeId::ROOT,
            focus,
        }
    }

    /// Refreshes the window name without moving accessibility focus.
    pub fn build_root_title_update(&self, scale: f64) -> Option<accesskit::TreeUpdate> {
        let root = self.ids.root?;
        if !self.live_nodes.contains_key(&root) {
            return None;
        }
        let root_node = self.translate_node(root, scale);
        Some(accesskit::TreeUpdate {
            nodes: vec![(ROOT_NODE_ID, root_node)],
            tree: None,
            tree_id: accesskit::TreeId::ROOT,
            focus: self.focus.unwrap_or(ROOT_NODE_ID),
        })
    }

    fn focus_id(&mut self, focused: Option<SemanticNodeId>) -> accesskit::NodeId {
        let id = focused
            .filter(|id| self.live_nodes.contains_key(id))
            .map_or(ROOT_NODE_ID, |id| self.ids.get_or_insert(id));
        self.focus = Some(id);
        id
    }

    fn rebuild_parents(&mut self) {
        self.parents.clear();
        for (&parent_id, node) in &self.live_nodes {
            for &child in &node.children {
                self.parents.insert(child, parent_id);
            }
        }
    }

    fn owning_text_input(&self, mut id: SemanticNodeId) -> Option<SemanticNodeId> {
        loop {
            if let Some(node) = self.live_nodes.get(&id)
                && matches!(node.role, Role::TextInput | Role::TextArea)
            {
                return Some(id);
            }
            id = *self.parents.get(&id)?;
        }
    }

    fn descendant_text_runs(&self, root: SemanticNodeId) -> Vec<&SemanticNode> {
        let mut runs = Vec::new();
        let mut stack = vec![root];
        while let Some(id) = stack.pop() {
            let Some(node) = self.live_nodes.get(&id) else {
                continue;
            };
            if node.role == Role::TextRun && !node.redacted {
                runs.push(node);
            }
            for &child in node.children.iter().rev() {
                stack.push(child);
            }
        }
        runs
    }

    fn compute_accesskit_selection(
        &self,
        input_id: SemanticNodeId,
    ) -> Option<accesskit::TextSelection> {
        let node = self.live_nodes.get(&input_id)?;
        if node.redacted || !matches!(node.role, Role::TextInput | Role::TextArea) {
            return None;
        }
        let sel = node.text_selection?;
        let text = node.value.as_deref().unwrap_or("");
        let runs = self.descendant_text_runs(input_id);
        let spans = locate_run_byte_spans(text, &runs);
        let anchor = byte_to_text_position(sel.anchor, &spans, &self.ids)?;
        let focus = byte_to_text_position(sel.head, &spans, &self.ids)?;
        Some(accesskit::TextSelection { anchor, focus })
    }

    fn translate_node(&self, id: SemanticNodeId, scale: f64) -> accesskit::Node {
        let sem = &self.live_nodes[&id];
        let mut ak = accesskit::Node::new(map_role(sem.role));

        if let Some(automation_id) = &sem.automation_id {
            ak.set_author_id(automation_id.as_ref());
        }
        if let Some(label) = &sem.label {
            // AccessKit reads `Role::Label` accessible text (and parent `FromDescendants` names)
            // from `Node::value`, not `Node::label`.
            if sem.role == Role::Label && sem.value.is_none() {
                if !sem.redacted {
                    ak.set_value(label.as_ref());
                }
            } else {
                ak.set_label(label.as_ref());
            }
        } else if self.ids.root == Some(id)
            && let Some(title) = &self.title
        {
            ak.set_label(title.as_str());
        }
        if let Some(description) = &sem.description {
            ak.set_description(description.as_ref());
        }
        if let Some(placeholder) = &sem.placeholder {
            ak.set_placeholder(placeholder.as_ref());
        }
        if !sem.redacted {
            if let Some(value) = &sem.value {
                ak.set_value(value.as_ref());
            }
            if let Some(num) = sem.numeric_value {
                ak.set_numeric_value(num);
            }
        }
        if let Some(min) = sem.min_value {
            ak.set_min_numeric_value(min);
        }
        if let Some(max) = sem.max_value {
            ak.set_max_numeric_value(max);
        }
        if let Some(step) = sem.step_value {
            ak.set_numeric_value_step(step);
        }
        if let Some(checked) = sem.checked {
            ak.set_toggled(match checked {
                Checked::Unchecked => accesskit::Toggled::False,
                Checked::Checked => accesskit::Toggled::True,
                Checked::Mixed => accesskit::Toggled::Mixed,
            });
        }
        if let Some(selected) = sem.selected {
            ak.set_selected(selected);
        }
        if let Some(expanded) = sem.expanded {
            ak.set_expanded(expanded);
        }
        if let Some(orientation) = sem.orientation {
            ak.set_orientation(match orientation {
                Orientation::Horizontal => accesskit::Orientation::Horizontal,
                Orientation::Vertical => accesskit::Orientation::Vertical,
            });
        }
        if let Some(level) = sem.level {
            ak.set_level(level);
        }
        if let Some(pos) = sem.position_in_set {
            ak.set_position_in_set(pos);
        }
        if let Some(size) = sem.size_of_set {
            ak.set_size_of_set(size);
        }
        if let Some(row_idx) = sem.row_index {
            ak.set_row_index(row_idx);
        }
        if let Some(col_idx) = sem.column_index {
            ak.set_column_index(col_idx);
        }
        if let Some(row_cnt) = sem.row_count {
            ak.set_row_count(row_cnt);
        }
        if let Some(col_cnt) = sem.column_count {
            ak.set_column_count(col_cnt);
        }
        if sem.live != LiveRegion::Off {
            ak.set_live(match sem.live {
                LiveRegion::Off => accesskit::Live::Off,
                LiveRegion::Polite => accesskit::Live::Polite,
                LiveRegion::Assertive => accesskit::Live::Assertive,
            });
        }
        if sem.modal {
            ak.set_modal();
        }
        if sem.disabled {
            ak.set_disabled();
        }
        if sem.read_only {
            ak.set_read_only();
        }
        if let Some(bounds) = sem.bounds {
            ak.set_bounds(scale_rect(bounds, scale));
        }

        let children: Vec<accesskit::NodeId> = sem
            .children
            .iter()
            .filter_map(|child| self.ids.get(*child))
            .collect();
        if !children.is_empty() {
            ak.set_children(children);
        }
        if let Some(target) = sem.labelled_by.and_then(|id| self.ids.get(id)) {
            ak.push_labelled_by(target);
        }
        if let Some(target) = sem.described_by.and_then(|id| self.ids.get(id)) {
            ak.push_described_by(target);
        }
        if let Some(target) = sem.controls.and_then(|id| self.ids.get(id)) {
            ak.push_controlled(target);
        }
        for &action in &sem.actions {
            ak.add_action(map_action_kind(action));
        }
        if !sem.redacted
            && let Some(run) = &sem.text_run
        {
            let char_lengths: Vec<u8> = run
                .character_lengths
                .iter()
                .map(|&len| u8::try_from(len).unwrap_or(u8::MAX))
                .collect();
            ak.set_character_lengths(char_lengths);
            let scale_f32 = scale as f32;
            ak.set_character_positions(
                run.character_positions
                    .iter()
                    .map(|&x| x * scale_f32)
                    .collect::<Vec<_>>(),
            );
            ak.set_character_widths(
                run.character_widths
                    .iter()
                    .map(|&w| w * scale_f32)
                    .collect::<Vec<_>>(),
            );
            let mut word_starts = Vec::with_capacity(run.word_lengths.len());
            let mut cursor = 0_u32;
            for &len in &run.word_lengths {
                if len > 0 {
                    if let Ok(start) = u8::try_from(cursor) {
                        word_starts.push(start);
                    }
                    cursor = cursor.saturating_add(len);
                }
            }
            ak.set_word_starts(word_starts);
        }
        if let Some(sel) = self.compute_accesskit_selection(id) {
            ak.set_text_selection(sel);
        }
        ak
    }

    /// Looks up a live semantic node by its platform ID.
    pub fn node(&self, id: accesskit::NodeId) -> Option<&SemanticNode> {
        self.live_nodes.get(&self.ids.resolve(id)?)
    }

    /// Resolves an AccessKit request against the current semantic tree.
    pub fn translate_action(
        &self,
        request: &accesskit::ActionRequest,
    ) -> Option<(SemanticNodeId, SemanticAction)> {
        if request.target_tree != accesskit::TreeId::ROOT {
            return None;
        }
        let target = self.node(request.target_node)?.id;
        match request.action {
            accesskit::Action::Click => Some((target, SemanticAction::Click)),
            accesskit::Action::Focus => Some((target, SemanticAction::Focus)),
            accesskit::Action::Blur => Some((target, SemanticAction::Blur)),
            accesskit::Action::Increment => Some((target, SemanticAction::Increment)),
            accesskit::Action::Decrement => Some((target, SemanticAction::Decrement)),
            accesskit::Action::Expand => Some((target, SemanticAction::Expand)),
            accesskit::Action::Collapse => Some((target, SemanticAction::Collapse)),
            accesskit::Action::ScrollIntoView => Some((target, SemanticAction::ScrollIntoView)),
            accesskit::Action::SetValue => match request.data.as_ref()? {
                accesskit::ActionData::Value(text) => {
                    Some((target, SemanticAction::SetValue(text.as_ref().into())))
                }
                accesskit::ActionData::NumericValue(num) => {
                    Some((target, SemanticAction::SetNumericValue(*num)))
                }
                _ => None,
            },
            accesskit::Action::SetTextSelection => {
                let Some(accesskit::ActionData::SetTextSelection(ak_sel)) = request.data.as_ref()
                else {
                    return None;
                };
                self.translate_set_text_selection(target, ak_sel)
            }
            _ => None,
        }
    }

    fn translate_set_text_selection(
        &self,
        target: SemanticNodeId,
        ak_sel: &accesskit::TextSelection,
    ) -> Option<(SemanticNodeId, SemanticAction)> {
        let anchor_id = self.ids.resolve(ak_sel.anchor.node);
        let focus_id = self.ids.resolve(ak_sel.focus.node);
        let input_id = self
            .owning_text_input(target)
            .or_else(|| focus_id.and_then(|id| self.owning_text_input(id)))
            .or_else(|| anchor_id.and_then(|id| self.owning_text_input(id)))?;
        let input_node = self.live_nodes.get(&input_id)?;
        if input_node.redacted {
            return None;
        }
        let text = input_node.value.as_deref().unwrap_or("");
        let runs = self.descendant_text_runs(input_id);
        let spans = locate_run_byte_spans(text, &runs);

        let resolve_pos = |pos: accesskit::TextPosition| -> Option<usize> {
            let sem_id = self.ids.resolve(pos.node)?;
            if sem_id == input_id && pos.character_index == 0 {
                return Some(0);
            }
            spans
                .iter()
                .find(|span| span.node.id == sem_id)
                .map(|span| {
                    let lengths = span
                        .node
                        .text_run
                        .as_ref()
                        .map_or(&[][..], |r| r.character_lengths.as_slice());
                    let count = pos.character_index.min(lengths.len());
                    let rel: usize = lengths[..count].iter().map(|&n| n as usize).sum();
                    span.start + rel
                })
        };

        let anchor = resolve_pos(ak_sel.anchor)?;
        let head = resolve_pos(ak_sel.focus)?;
        Some((
            input_id,
            SemanticAction::SetTextSelection(TextSelection { anchor, head }),
        ))
    }
}

struct RunByteSpan<'a> {
    node: &'a SemanticNode,
    start: usize,
    end: usize,
}

fn locate_run_byte_spans<'a>(text: &str, runs: &[&'a SemanticNode]) -> Vec<RunByteSpan<'a>> {
    let mut spans = Vec::with_capacity(runs.len());
    let mut cursor = 0_usize;
    for &node in runs {
        let run_text = node.value.as_deref().unwrap_or("");
        let start = if run_text.is_empty() {
            cursor
        } else if let Some(rel) = text.get(cursor..).and_then(|rest| rest.find(run_text)) {
            cursor + rel
        } else {
            cursor
        };
        let end = (start + run_text.len()).min(text.len());
        cursor = end;
        spans.push(RunByteSpan { node, start, end });
    }
    spans
}

fn byte_to_text_position(
    byte: usize,
    spans: &[RunByteSpan<'_>],
    ids: &IdMap,
) -> Option<accesskit::TextPosition> {
    if spans.is_empty() {
        return None;
    }
    let span = spans
        .iter()
        .rfind(|span| span.start <= byte)
        .unwrap_or(&spans[0]);
    let node = ids.get(span.node.id)?;
    let character_index = if byte <= span.start {
        0
    } else if byte >= span.end {
        span.node
            .text_run
            .as_ref()
            .map_or(0, |r| r.character_lengths.len())
    } else {
        let target_rel = byte - span.start;
        let lengths = span
            .node
            .text_run
            .as_ref()
            .map_or(&[][..], |r| r.character_lengths.as_slice());
        let mut acc = 0_usize;
        let mut chars = 0_usize;
        for &len in lengths {
            if acc >= target_rel {
                break;
            }
            acc += len as usize;
            chars += 1;
        }
        chars
    };
    Some(accesskit::TextPosition {
        node,
        character_index,
    })
}

fn scale_rect(rect: SurfaceRect, scale: f64) -> accesskit::Rect {
    let x0 = f64::from(rect.origin.x) * scale;
    let y0 = f64::from(rect.origin.y) * scale;
    let x1 = x0 + f64::from(rect.size.width) * scale;
    let y1 = y0 + f64::from(rect.size.height) * scale;
    accesskit::Rect::new(x0, y0, x1, y1)
}

fn map_role(role: Role) -> accesskit::Role {
    match role {
        Role::Window => accesskit::Role::Window,
        Role::Application => accesskit::Role::Application,
        Role::Group => accesskit::Role::Group,
        Role::Region => accesskit::Role::Region,
        Role::Heading => accesskit::Role::Heading,
        Role::Button => accesskit::Role::Button,
        Role::CheckBox => accesskit::Role::CheckBox,
        Role::Switch => accesskit::Role::Switch,
        Role::Radio => accesskit::Role::RadioButton,
        Role::TextInput => accesskit::Role::TextInput,
        Role::TextArea => accesskit::Role::MultilineTextInput,
        Role::PasswordInput => accesskit::Role::PasswordInput,
        Role::Slider => accesskit::Role::Slider,
        Role::SpinButton => accesskit::Role::SpinButton,
        Role::ProgressBar => accesskit::Role::ProgressIndicator,
        Role::List => accesskit::Role::List,
        Role::ListItem => accesskit::Role::ListItem,
        Role::ListBox => accesskit::Role::ListBox,
        Role::ListBoxOption => accesskit::Role::ListBoxOption,
        Role::Tree => accesskit::Role::Tree,
        Role::TreeItem => accesskit::Role::TreeItem,
        Role::TabList => accesskit::Role::TabList,
        Role::Tab => accesskit::Role::Tab,
        Role::TabPanel => accesskit::Role::TabPanel,
        Role::Table => accesskit::Role::Table,
        Role::Row => accesskit::Role::Row,
        Role::Cell => accesskit::Role::Cell,
        Role::ColumnHeader => accesskit::Role::ColumnHeader,
        Role::Toolbar => accesskit::Role::Toolbar,
        Role::Status => accesskit::Role::Status,
        Role::Alert => accesskit::Role::Alert,
        Role::Tooltip => accesskit::Role::Tooltip,
        Role::Dialog => accesskit::Role::Dialog,
        Role::AlertDialog => accesskit::Role::AlertDialog,
        Role::Menu => accesskit::Role::Menu,
        Role::MenuItem => accesskit::Role::MenuItem,
        Role::ComboBox => accesskit::Role::ComboBox,
        Role::Label => accesskit::Role::Label,
        Role::TextRun => accesskit::Role::TextRun,
        Role::Image => accesskit::Role::Image,
        Role::ScrollView => accesskit::Role::ScrollView,
    }
}

fn map_action_kind(kind: SemanticActionKind) -> accesskit::Action {
    match kind {
        SemanticActionKind::Click => accesskit::Action::Click,
        SemanticActionKind::Focus => accesskit::Action::Focus,
        SemanticActionKind::Blur => accesskit::Action::Blur,
        SemanticActionKind::Increment => accesskit::Action::Increment,
        SemanticActionKind::Decrement => accesskit::Action::Decrement,
        SemanticActionKind::SetValue | SemanticActionKind::SetNumericValue => {
            accesskit::Action::SetValue
        }
        SemanticActionKind::Expand => accesskit::Action::Expand,
        SemanticActionKind::Collapse => accesskit::Action::Collapse,
        SemanticActionKind::SetTextSelection => accesskit::Action::SetTextSelection,
        SemanticActionKind::ScrollIntoView => accesskit::Action::ScrollIntoView,
    }
}
