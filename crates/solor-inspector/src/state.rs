//! Reactive state and controller for [`crate::InspectorHost`].
use std::collections::HashSet;
use std::rc::Rc;

use anyhow::Result;
use solor::{
    Context, InspectorOverrides, InspectorSnapshot, InspectorStyleOverride, ListScrollHandle,
    NodeId, ReadContext, ScrollAlignment, SharedString, Signal, text::TextInputState,
};

use crate::{
    console::{InspectorLogBuffer, InspectorLogLevel},
    palette::InspectorPalette,
};

pub(crate) type DetachTriggerFn = Rc<dyn Fn(&mut Context<'_>) -> Result<()>>;

/// Active top-level tool panel in the inspector.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InspectorTab {
    /// Virtualized UI tree, box model, computed properties, and Live Styles editor.
    #[default]
    Elements,
    /// Active signals list with subscriber counts, write counts, and refresh-source tracking.
    Signals,
    /// Bounded console log stream with level filters and quick debug actions.
    Console,
}

/// Active sub-tab in the inspector's Details sidebar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum DetailsTab {
    /// Interactive Live Styles editor.
    #[default]
    Styles,
    /// Read-only nested Box Model and Computed properties.
    Computed,
}

/// Dock position for the in-view inspector panel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InspectorDock {
    /// Docked to the right side of the application viewport.
    #[default]
    Right,
    /// Docked to the bottom edge of the application viewport.
    Bottom,
}

/// Flattened visible row rendered inside the virtualized Elements tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct VisibleTreeRow {
    pub(crate) node_id: NodeId,
    pub(crate) node_idx: usize,
    pub(crate) depth: usize,
    pub(crate) has_children: bool,
    pub(crate) expanded: bool,
    pub(crate) is_match: bool,
}

/// Imperative handle for opening, closing, docking, and selecting nodes in an [`crate::InspectorHost`].
#[derive(Clone)]
pub struct InspectorController {
    pub(crate) open: Signal<bool>,
    pub(crate) detached: Signal<bool>,
    pub(crate) picking: Signal<bool>,
    pub(crate) dock: Signal<InspectorDock>,
    pub(crate) dark: Signal<bool>,
    pub(crate) panel_extent: Signal<f32>,
    pub(crate) details_extent: Signal<f32>,
    pub(crate) snapshot: Signal<Option<Rc<InspectorSnapshot>>>,
    pub(crate) selected: Signal<Option<NodeId>>,
    pub(crate) hovered: Signal<Option<NodeId>>,
    pub(crate) expanded: Signal<HashSet<NodeId>>,
    pub(crate) initialized_expansion: Signal<bool>,
    pub(crate) search_input: Signal<TextInputState>,
    pub(crate) match_cursor: Signal<usize>,
    pub(crate) overrides: Signal<InspectorOverrides>,
    pub(crate) flash_layout: Signal<bool>,
    pub(crate) flash_paint: Signal<bool>,
    pub(crate) details_tab: Signal<DetailsTab>,
    pub(crate) active_tab: Signal<InspectorTab>,
    pub(crate) signals_filter: Signal<TextInputState>,
    pub(crate) signals_only_changed: Signal<bool>,
    pub(crate) signals_only_derived: Signal<bool>,
    pub(crate) signals_sort_writes: Signal<bool>,
    pub(crate) signals_scroll: ListScrollHandle,
    pub(crate) console_filter: Signal<TextInputState>,
    pub(crate) console_show_error: Signal<bool>,
    pub(crate) console_show_warn: Signal<bool>,
    pub(crate) console_show_info: Signal<bool>,
    pub(crate) console_show_debug: Signal<bool>,
    pub(crate) console_rev: Signal<u64>,
    pub(crate) console_scroll: ListScrollHandle,
    pub(crate) log_buffer: InspectorLogBuffer,
    pub(crate) custom_palette: Option<InspectorPalette>,
    pub(crate) tree_scroll: ListScrollHandle,
    pub(crate) detach_trigger: Option<DetachTriggerFn>,
}

impl PartialEq for InspectorController {
    fn eq(&self, other: &Self) -> bool {
        self.open == other.open
    }
}

impl Eq for InspectorController {}

impl InspectorController {
    pub(crate) fn new(
        cx: &mut Context<'_>,
        default_open: bool,
        default_dock: InspectorDock,
        default_dark: bool,
        custom_palette: Option<InspectorPalette>,
        log_buffer: InspectorLogBuffer,
    ) -> Self {
        let initial_log_rev = log_buffer.version();
        Self {
            open: cx.signal(default_open),
            detached: cx.signal(false),
            picking: cx.signal(false),
            dock: cx.signal(default_dock),
            dark: cx.signal(default_dark),
            panel_extent: cx.signal(match default_dock {
                InspectorDock::Right => 540.0_f32,
                InspectorDock::Bottom => 340.0_f32,
            }),
            details_extent: cx.signal(match default_dock {
                InspectorDock::Right => 340.0_f32,
                InspectorDock::Bottom => 360.0_f32,
            }),
            snapshot: cx.signal(None),
            selected: cx.signal(None),
            hovered: cx.signal(None),
            expanded: cx.signal(HashSet::new()),
            initialized_expansion: cx.signal(false),
            search_input: cx.signal(TextInputState::new("")),
            match_cursor: cx.signal(0_usize),
            overrides: cx.signal(Vec::new()),
            flash_layout: cx.signal(false),
            flash_paint: cx.signal(false),
            details_tab: cx.signal(DetailsTab::Styles),
            active_tab: cx.signal(InspectorTab::Elements),
            signals_filter: cx.signal(TextInputState::new("")),
            signals_only_changed: cx.signal(false),
            signals_only_derived: cx.signal(false),
            signals_sort_writes: cx.signal(true),
            signals_scroll: ListScrollHandle::new(),
            console_filter: cx.signal(TextInputState::new("")),
            console_show_error: cx.signal(true),
            console_show_warn: cx.signal(true),
            console_show_info: cx.signal(true),
            console_show_debug: cx.signal(true),
            console_rev: cx.signal(initial_log_rev),
            console_scroll: ListScrollHandle::new(),
            log_buffer,
            custom_palette,
            tree_scroll: ListScrollHandle::new(),
            detach_trigger: None,
        }
    }

    /// Returns the signal tracking whether the inspector is currently popped out into a detached window.
    pub fn detached_signal(&self) -> Signal<bool> {
        self.detached
    }

    /// Pops the inspector out into a detached window when [`crate::InspectorHost::on_detach`] is configured.
    ///
    /// Returns `Ok(true)` if a detached window session was launched, or `Ok(false)` if no detach
    /// handler is configured or the inspector is already detached.
    pub fn detach(&self, cx: &mut Context<'_>) -> Result<bool> {
        if *cx.read(self.detached)? {
            return Ok(false);
        }
        if let Some(trigger) = &self.detach_trigger {
            trigger(cx)?;
            return Ok(true);
        }
        Ok(false)
    }

    /// Docks a detached inspector back into its host view while preserving current selection and overrides.
    pub fn redock(&self, cx: &mut Context<'_>) -> Result<()> {
        cx.set(self.detached, false)
    }

    /// Returns the signal tracking the active top-level inspector tab.
    pub fn active_tab_signal(&self) -> Signal<InspectorTab> {
        self.active_tab
    }

    /// Switches the active top-level inspector tab (`Elements`, `Signals`, or `Console`).
    pub fn set_tab(&self, cx: &mut Context<'_>, tab: InspectorTab) -> Result<()> {
        if tab == InspectorTab::Console {
            cx.set(self.console_rev, self.log_buffer.version())?;
        }
        cx.set(self.active_tab, tab)
    }

    /// Returns the shared bounded console log buffer attached to this inspector.
    pub fn log_buffer(&self) -> &InspectorLogBuffer {
        &self.log_buffer
    }

    /// Appends a log message directly to the inspector Console and refreshes the Console view.
    pub fn log(
        &self,
        cx: &mut Context<'_>,
        level: InspectorLogLevel,
        target: impl Into<SharedString>,
        message: impl Into<SharedString>,
    ) -> Result<()> {
        self.log_buffer.push(level, target, message);
        cx.set(self.console_rev, self.log_buffer.version())
    }

    /// Clears all entries in the inspector Console buffer and refreshes the Console view.
    pub fn clear_logs(&self, cx: &mut Context<'_>) -> Result<()> {
        self.log_buffer.clear();
        cx.set(self.console_rev, self.log_buffer.version())
    }

    /// Synchronizes external log pushes from [`Self::log_buffer`] into the Console UI.
    pub fn sync_logs(&self, cx: &mut Context<'_>) -> Result<()> {
        cx.set(self.console_rev, self.log_buffer.version())
    }

    /// Returns the signal holding active live style overrides.
    pub fn overrides_signal(&self) -> Signal<InspectorOverrides> {
        self.overrides
    }

    /// Returns the signal controlling whether Layout Flash rectangles are painted.
    pub fn flash_layout_signal(&self) -> Signal<bool> {
        self.flash_layout
    }

    /// Returns the signal controlling whether Paint Flash rectangles are painted.
    pub fn flash_paint_signal(&self) -> Signal<bool> {
        self.flash_paint
    }

    /// Enables or disables Layout Flash overlay highlighting.
    pub fn set_flash_layout(&self, cx: &mut Context<'_>, enabled: bool) -> Result<()> {
        cx.set(self.flash_layout, enabled)
    }

    /// Enables or disables Paint Flash overlay highlighting.
    pub fn set_flash_paint(&self, cx: &mut Context<'_>, enabled: bool) -> Result<()> {
        cx.set(self.flash_paint, enabled)
    }

    /// Mutates the live style override for `node`, removing the entry automatically if empty.
    pub fn edit_override(
        &self,
        cx: &mut Context<'_>,
        node: NodeId,
        edit: impl FnOnce(&mut InspectorStyleOverride),
    ) -> Result<()> {
        let mut next = cx.read(self.overrides)?.clone();
        if let Some(pos) = next.iter().position(|(id, _)| *id == node) {
            edit(&mut next[pos].1);
            if next[pos].1.is_empty() {
                next.remove(pos);
            }
        } else {
            let mut ov = InspectorStyleOverride::default();
            edit(&mut ov);
            if !ov.is_empty() {
                next.push((node, ov));
            }
        }
        cx.set(self.overrides, next)
    }

    /// Restores the live style override for a single `node`.
    pub fn reset_node_override(&self, cx: &mut Context<'_>, node: NodeId) -> Result<()> {
        let mut next = cx.read(self.overrides)?.clone();
        let before = next.len();
        next.retain(|(id, _)| *id != node);
        if next.len() != before {
            cx.set(self.overrides, next)?;
        }
        Ok(())
    }

    /// Clears all active live style overrides across the view.
    pub fn reset_all_overrides(&self, cx: &mut Context<'_>) -> Result<()> {
        if !cx.read(self.overrides)?.is_empty() {
            cx.set(self.overrides, Vec::new())?;
        }
        Ok(())
    }

    /// Returns the signal controlling whether the inspector panel is open.
    pub fn open_signal(&self) -> Signal<bool> {
        self.open
    }

    /// Returns the signal tracking whether interactive Pick Element mode is active.
    pub fn picking_signal(&self) -> Signal<bool> {
        self.picking
    }

    /// Returns the signal holding the currently selected node, if any.
    pub fn selected_signal(&self) -> Signal<Option<NodeId>> {
        self.selected
    }

    /// Returns the signal holding the latest read-only [`InspectorSnapshot`].
    pub fn snapshot_signal(&self) -> Signal<Option<Rc<InspectorSnapshot>>> {
        self.snapshot
    }

    /// Opens the inspector panel.
    pub fn open(&self, cx: &mut Context<'_>) -> Result<()> {
        cx.set(self.open, true)
    }

    /// Closes the inspector panel, exits Pick Element mode, and restores live style overrides.
    pub fn close(&self, cx: &mut Context<'_>) -> Result<()> {
        cx.set(self.picking, false)?;
        cx.set(self.hovered, None)?;
        self.reset_all_overrides(cx)?;
        cx.set(self.detached, false)?;
        cx.set(self.open, false)
    }

    /// Toggles the inspector panel open or closed.
    pub fn toggle(&self, cx: &mut Context<'_>) -> Result<()> {
        let is_open = *cx.read(self.open)?;
        if is_open {
            self.close(cx)
        } else {
            self.open(cx)
        }
    }

    /// Starts or stops Pick Element mode (automatically opening the inspector when enabled).
    pub fn set_picking(&self, cx: &mut Context<'_>, enabled: bool) -> Result<()> {
        if enabled {
            cx.set(self.open, true)?;
        } else {
            cx.set(self.hovered, None)?;
        }
        cx.set(self.picking, enabled)
    }

    /// Switches the inspector dock position (`Right` or `Bottom`).
    pub fn set_dock(&self, cx: &mut Context<'_>, dock: InspectorDock) -> Result<()> {
        let prev = *cx.read(self.dock)?;
        if prev != dock {
            cx.set(self.dock, dock)?;
            let (next_panel, next_details) = match dock {
                InspectorDock::Right => (540.0, 340.0),
                InspectorDock::Bottom => (340.0, 360.0),
            };
            cx.set(self.panel_extent, next_panel)?;
            cx.set(self.details_extent, next_details)?;
        }
        Ok(())
    }

    /// Selects `node`, expands its ancestor chain in the Elements tree, and scrolls it into view.
    pub fn select(&self, cx: &mut Context<'_>, node: Option<NodeId>) -> Result<()> {
        cx.set(self.selected, node)?;
        let Some(target) = node else {
            return Ok(());
        };
        let snapshot = cx.read(self.snapshot)?.clone();
        let Some(snapshot) = snapshot else {
            return Ok(());
        };
        let ancestors = snapshot.ancestors(target);
        if !ancestors.is_empty() {
            cx.update_in_place(self.expanded, |set| {
                // Expand every ancestor above `target` so `target` becomes visible.
                for &anc in ancestors.iter().take(ancestors.len().saturating_sub(1)) {
                    set.insert(anc);
                }
            })?;
            cx.set(self.initialized_expansion, true)?;
        }
        let query = cx.read(self.search_input)?.text().to_string();
        let rows = build_visible_rows(
            &snapshot,
            cx.read(self.expanded)?,
            *cx.read(self.initialized_expansion)?,
            &query,
        );
        if let Some(pos) = rows.iter().position(|r| r.node_id == target) {
            self.tree_scroll.scroll_to(pos, ScrollAlignment::Center);
        }
        Ok(())
    }

    pub(crate) fn toggle_expanded(&self, cx: &mut Context<'_>, node: NodeId) -> Result<()> {
        let snapshot = cx.read(self.snapshot)?.clone();
        let was_init = *cx.read(self.initialized_expansion)?;
        cx.update_in_place(self.expanded, |set| {
            if !was_init && let Some(snap) = snapshot.as_deref() {
                seed_initial_expansion(snap, set);
            }
            if !set.remove(&node) {
                set.insert(node);
            }
        })?;
        cx.set(self.initialized_expansion, true)
    }

    pub(crate) fn expand_all(&self, cx: &mut Context<'_>) -> Result<()> {
        let snapshot = cx.read(self.snapshot)?.clone();
        if let Some(snap) = snapshot.as_deref() {
            cx.update_in_place(self.expanded, |set| {
                set.clear();
                for n in &snap.nodes {
                    if !n.children.is_empty() {
                        set.insert(n.id);
                    }
                }
            })?;
            cx.set(self.initialized_expansion, true)?;
        }
        Ok(())
    }

    pub(crate) fn collapse_all(&self, cx: &mut Context<'_>) -> Result<()> {
        let snapshot = cx.read(self.snapshot)?.clone();
        cx.update_in_place(self.expanded, |set| {
            set.clear();
            if let Some(snap) = snapshot.as_deref() {
                for &root_idx in &snap.roots {
                    if let Some(root) = snap.nodes.get(root_idx) {
                        set.insert(root.id);
                    }
                }
            }
        })?;
        cx.set(self.initialized_expansion, true)
    }

    pub(crate) fn step_search_match(&self, cx: &mut Context<'_>, delta: isize) -> Result<()> {
        let snapshot = cx.read(self.snapshot)?.clone();
        let Some(snap) = snapshot.as_deref() else {
            return Ok(());
        };
        let query = cx.read(self.search_input)?.text().to_string();
        let matches = snap.search(&query);
        if matches.is_empty() {
            return Ok(());
        }
        let cur = *cx.read(self.match_cursor)?;
        let len = matches.len() as isize;
        let next = ((cur as isize + delta).rem_euclid(len)) as usize;
        cx.set(self.match_cursor, next)?;
        let target_id = snap.nodes[matches[next]].id;
        self.select(cx, Some(target_id))
    }

    pub(crate) fn palette_in(&self, r: &ReadContext<'_>) -> Result<InspectorPalette> {
        if let Some(custom) = self.custom_palette {
            return Ok(custom);
        }
        Ok(if *r.read(self.dark)? {
            InspectorPalette::dark()
        } else {
            InspectorPalette::light()
        })
    }
}

pub(crate) fn seed_initial_expansion(snapshot: &InspectorSnapshot, out: &mut HashSet<NodeId>) {
    for node in &snapshot.nodes {
        if node.depth < 3 && !node.children.is_empty() {
            out.insert(node.id);
        }
    }
}

pub(crate) fn build_visible_rows(
    snapshot: &InspectorSnapshot,
    expanded: &HashSet<NodeId>,
    initialized: bool,
    query: &str,
) -> Vec<VisibleTreeRow> {
    let trimmed = query.trim();
    if !trimmed.is_empty() {
        let matches = snapshot.search(trimmed);
        if matches.is_empty() {
            return Vec::new();
        }
        let match_set: HashSet<usize> = matches.iter().copied().collect();
        let mut keep: HashSet<usize> = HashSet::new();
        for &idx in &matches {
            let mut cur = Some(idx);
            while let Some(i) = cur {
                if !keep.insert(i) {
                    break;
                }
                cur = snapshot.nodes[i].parent;
            }
        }
        let mut out = Vec::with_capacity(keep.len());
        for &root in &snapshot.roots {
            collect_filtered(snapshot, root, &keep, &match_set, &mut out);
        }
        return out;
    }

    let mut out = Vec::with_capacity(snapshot.nodes.len().min(256));
    for &root in &snapshot.roots {
        collect_expanded(snapshot, root, expanded, initialized, &mut out);
    }
    out
}

fn collect_expanded(
    snapshot: &InspectorSnapshot,
    idx: usize,
    expanded: &HashSet<NodeId>,
    initialized: bool,
    out: &mut Vec<VisibleTreeRow>,
) {
    let node = &snapshot.nodes[idx];
    let has_children = !node.children.is_empty();
    let is_expanded = if initialized {
        expanded.contains(&node.id)
    } else {
        node.depth < 3
    };
    out.push(VisibleTreeRow {
        node_id: node.id,
        node_idx: idx,
        depth: node.depth,
        has_children,
        expanded: is_expanded,
        is_match: false,
    });
    if has_children && is_expanded {
        for &child in &node.children {
            collect_expanded(snapshot, child, expanded, initialized, out);
        }
    }
}

fn collect_filtered(
    snapshot: &InspectorSnapshot,
    idx: usize,
    keep: &HashSet<usize>,
    matches: &HashSet<usize>,
    out: &mut Vec<VisibleTreeRow>,
) {
    if !keep.contains(&idx) {
        return;
    }
    let node = &snapshot.nodes[idx];
    let has_children = node.children.iter().any(|c| keep.contains(c));
    out.push(VisibleTreeRow {
        node_id: node.id,
        node_idx: idx,
        depth: node.depth,
        has_children,
        expanded: has_children,
        is_match: matches.contains(&idx),
    });
    for &child in &node.children {
        collect_filtered(snapshot, child, keep, matches, out);
    }
}
