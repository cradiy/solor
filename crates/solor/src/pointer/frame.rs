//! Immutable hit geometry paired with a host submission.
use std::{collections::HashMap, ops::Range, rc::Rc, sync::Arc};

use anyhow::{Context as _, ensure};
use smallvec::SmallVec;

use super::{
    PointerButton, PointerEvent, PointerKind, PointerSample,
    scroll_rows::{PlacedRowTargets, RowBatch, RowWindow},
};
use crate::clip::{ClipBox, NodeClips, OverflowClip};
use crate::{
    ContentClip, Instance, NodeId, Result, Transform2D, Ui, ViewId,
    element::{FramePaint, MountedNode},
    layout::{Geometry, Origin, Size},
    platform::{SurfaceRect, TextInputScrollBounds},
    px,
    styled_body::{ContentInsets, StyledBody},
    text::{InputHorizontalScroll, Text},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SelectionGranularity {
    Character,
    Cell,
    Word,
    Line,
}

pub(super) fn drag_selection(
    text: &str,
    anchor: Range<usize>,
    target: Range<usize>,
) -> crate::text::TextSelection {
    let clamp = |byte: usize| text.floor_char_boundary(byte.min(text.len()));
    let (anchor, head) = if target.start < anchor.start {
        (anchor.end, target.start)
    } else {
        (anchor.start, target.end.max(anchor.end))
    };
    crate::text::TextSelection {
        anchor: clamp(anchor),
        head: clamp(head),
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Recipients<T = Option<NodeId>> {
    pub focus: T,
    pub pointer: T,
    pub selection_scope: T,
    pub context_menu: T,
    pub scroll: T,
    pub pinch: T,
    pub touch_pan: T,
    pub file_drop: T,
    pub file_handle_drop: T,
    pub(super) hover: T,
    pub(super) cursor: Option<crate::style::Cursor>,
}

impl<T> Recipients<T> {
    fn map<U>(self, map: impl Fn(T) -> U) -> Recipients<U> {
        Recipients {
            focus: map(self.focus),
            pointer: map(self.pointer),
            selection_scope: map(self.selection_scope),
            context_menu: map(self.context_menu),
            scroll: map(self.scroll),
            pinch: map(self.pinch),
            touch_pan: map(self.touch_pan),
            file_drop: map(self.file_drop),
            file_handle_drop: map(self.file_handle_drop),
            hover: map(self.hover),
            cursor: self.cursor,
        }
    }
}

pub(super) type LocalRecipients = Recipients<Option<crate::tree::NodeKey>>;

impl LocalRecipients {
    pub(super) fn route_handlers(
        &mut self,
        handlers: &super::Handlers,
        disabled: bool,
        key: crate::tree::NodeKey,
    ) {
        if !disabled {
            if handlers.context_menu.is_some() {
                self.context_menu = Some(key);
            }
            if handlers.touch_pan_exclude {
                self.touch_pan = None;
            } else if handlers.touch_pan.is_some()
                || handlers.back.as_ref().is_some_and(|h| h.swipe.is_some())
            {
                self.touch_pan = Some(key);
            }
            if handlers.file_drop.is_some() || handlers.file_handle_drop.is_some() {
                self.file_drop = Some(key);
            }
            if handlers.file_handle_drop.is_some() {
                self.file_handle_drop = Some(key);
            }
        }
        if handlers.handles_pointer() {
            self.pointer = (!disabled).then_some(key);
        }
    }
}

struct InteractiveBox {
    entry: usize,
    padding: ContentInsets,
}

struct TouchSlopEntry {
    entry: usize,
    expanded: SurfaceRect,
}

enum EntryArea {
    HitOnly(SurfaceRect),
    Painted(SurfaceRect),
    Reflow { slot: usize, painted: bool },
    Rows { slot: usize, batch: usize },
}

impl EntryArea {
    fn painted(&self) -> bool {
        matches!(
            self,
            Self::Painted(_) | Self::Reflow { painted: true, .. } | Self::Rows { .. }
        )
    }

    fn resolve(&self, reflow_boxes: &[SurfaceRect]) -> SurfaceRect {
        match self {
            Self::HitOnly(area) | Self::Painted(area) => *area,
            Self::Reflow { slot, .. } | Self::Rows { slot, .. } => reflow_boxes[*slot],
        }
    }
}

#[derive(Clone, Copy)]
enum ClipSlot {
    Fixed(usize),
    Owner(usize),
    Child(usize),
}

#[derive(Clone)]
struct ClipPair {
    owner: NodeClips,
    children: NodeClips,
}

struct ClipOwner {
    entry: usize,
    parent: Option<usize>,
    blocked: bool,
    dirty: bool,
}

struct ClipBuilder {
    owners: Vec<ClipOwner>,
    fixed: Vec<NodeClips>,
    reflow: Vec<ClipPair>,
}

impl ClipPair {
    fn new(owner: NodeClips) -> Self {
        let children = NodeClips {
            inherited: owner.content.clone(),
            content: owner.content.clone(),
            hit_rounded: None,
        };
        Self { owner, children }
    }
}

impl ClipSlot {
    fn resolve<'a>(self, fixed: &'a [NodeClips], reflow: &'a [ClipPair]) -> &'a NodeClips {
        match self {
            Self::Fixed(index) => &fixed[index],
            Self::Owner(index) => &reflow[index].owner,
            Self::Child(index) => &reflow[index].children,
        }
    }
}

struct Entry {
    area: EntryArea,
    node: NodeId,
    recipients: LocalRecipients,
    clips: ClipSlot,
    transform: usize,
}

pub(crate) struct PaintEntry<'a> {
    frame: &'a PointerFrame,
    entry: &'a Entry,
}

impl PaintEntry<'_> {
    pub fn node(&self) -> NodeId {
        self.entry.node
    }

    pub fn has_dynamic_clip(&self) -> bool {
        !matches!(self.entry.clips, ClipSlot::Fixed(_))
    }

    pub(crate) fn rows(&self) -> Option<impl Iterator<Item = (NodeId, SurfaceRect)> + '_> {
        let EntryArea::Rows { batch, .. } = self.entry.area else {
            return None;
        };
        Some(self.frame.batches[batch].paint_order())
    }

    pub fn placement(&self) -> (SurfaceRect, &NodeClips) {
        (
            self.entry.area.resolve(&self.frame.reflow_boxes),
            self.frame.clips(self.entry),
        )
    }
}

impl MountedNode {
    pub(crate) fn intersects_clip(
        &self,
        instance: &Instance,
        area: SurfaceRect,
        clip: &ContentClip,
    ) -> Result<bool> {
        if clip.intersects(area.origin, area.size) {
            return Ok(true);
        }
        if self.frame_paint != FramePaint::FixedLabel {
            return Ok(false);
        }
        // Padding can put the text command outside the label's border box.
        let label = instance.scene.body::<StyledBody<Text>>(self.id)?;
        let origin = area
            .origin
            .checked_add(label.origin())
            .context("paint origin outside layout range")?;
        Ok(clip.intersects(origin, label.content_size(area.size)))
    }
}

struct TransformNode {
    parent: usize,
    clip: ClipSlot,
    world: Transform2D,
    inv_world: Option<Transform2D>,
}

#[derive(Clone)]
pub(crate) enum GroupEvent {
    Open {
        node: NodeId,
        clip: Option<Arc<ContentClip>>,
        transform: Option<Transform2D>,
    },
    PairInputs,
    SecondInput,
    Close,
}

/// Immutable input geometry prepared alongside a view's pending presentation.
#[derive(Clone)]
pub struct PointerFrame {
    pub(super) view: ViewId,
    geometry: Arc<HitGeometry>,
    reflow_boxes: Rc<[SurfaceRect]>,
    batches: Rc<[RowBatch]>,
    reflow_clips: Rc<[ClipPair]>,
    scroll_viewports: Rc<HashMap<NodeId, ScrollViewport>>,
    text_hits: Option<Rc<HashMap<NodeId, TextHit>>>,
    selectable_hits: Option<Rc<HashMap<NodeId, SelectableHit>>>,
}

struct SelectableEntry {
    label: NodeId,
    entry: usize,
    selectable: bool,
    has_handle: bool,
    has_range_click: bool,
}

struct SelectableHit {
    paragraph: Rc<crate::text::Paragraph>,
    origin: Origin,
    entry: usize,
    ranges: Vec<Range<usize>>,
}

struct Field {
    label: NodeId,
    source: crate::Signal<crate::text::TextInputState>,
    entry: usize,
}

pub(super) struct TextInputScroll {
    pub(super) bounds: TextInputScrollBounds,
    pub(super) horizontal: Option<(NodeId, InputHorizontalScroll)>,
    pub(super) above: Option<TextInputScrollTarget>,
    pub(super) below: Option<TextInputScrollTarget>,
}

pub(super) struct TextInputScrollTarget {
    pub(super) node: NodeId,
    pub(super) viewport: ScrollViewport,
    pub(super) distance: crate::Pixels,
}

struct TextHit {
    paragraph: Rc<crate::text::Paragraph>,
    origin: Origin,
    composing: bool,
    horizontal: Option<InputHorizontalScroll>,
}

impl TextHit {
    fn matches(&self, input: &crate::text::TextInputState) -> bool {
        if self.composing != input.preedit().is_some() {
            return false;
        }
        let [prefix, preedit, suffix] = input.display_segments();
        self.paragraph
            .text
            .strip_prefix(prefix)
            .and_then(|s| s.strip_prefix(preedit))
            == Some(suffix)
    }
}

#[derive(Clone, Copy)]
pub(super) struct ScrollViewport {
    pub limit: Size,
    pub wheel: super::scroll::WheelPolicy,
    pub listener: bool,
    pub remainder: bool,
    vertical_bounds: [crate::Pixels; 2],
}

pub(super) struct CachedGeometry {
    fixed_draws: crate::frame::FixedDraws,
    next_placement: usize,
    clip_owners: Vec<ClipOwner>,
    scrolls: Vec<ScrollContent>,
    first_dirty_clip: usize,
    geometry: Arc<HitGeometry>,
    reflow_boxes: Rc<[SurfaceRect]>,
    batches: Rc<[RowBatch]>,
    reflow_clips: Rc<[ClipPair]>,
    scroll_viewports: Rc<HashMap<NodeId, ScrollViewport>>,
}

struct ReflowPlacement {
    key: crate::tree::NodeKey,
    slot: usize,
    parent: PlacementParent,
    clips: ClipSlot,
}

enum PlacementParent {
    Fixed(Origin),
    Scroll { content: usize, child: usize },
}

struct ScrollContent {
    owner: NodeId,
    clip: usize,
    origin: Origin,
    root: usize,
    rows: Option<RowWindow>,
    // Descendants occupy consecutive reflow slots in parent-first order.
    children: Vec<(usize, Origin)>,
}

struct HitGeometry {
    placements: SmallVec<[ReflowPlacement; 4]>,
    fields: HashMap<NodeId, Field>,
    selectables: HashMap<NodeId, SelectableEntry>,
    selection_scopes: HashMap<NodeId, Vec<NodeId>>,
    frame_listeners: Vec<NodeId>,
    entries: Vec<Entry>,
    hit_ranges: Vec<Range<usize>>,
    group_events: Vec<(usize, GroupEvent)>,
    clips: Vec<NodeClips>,
    transforms: Vec<TransformNode>,
    interactive: HashMap<NodeId, InteractiveBox>,
    row_targets: Vec<PlacedRowTargets>,
    // Entry indices sorted by node identity, independent of paint order.
    focus_only: Vec<usize>,
    touch_slop: Vec<TouchSlopEntry>,
    hover_parents: HashMap<NodeId, Option<NodeId>>,
    scroll_parents: HashMap<NodeId, NodeId>,
    pinch_parents: HashMap<NodeId, NodeId>,
    has_cursor: bool,
}

impl PointerFrame {
    pub(crate) fn focused_caret(
        &self,
        instance: &Instance,
        state: &crate::state::Runtime<()>,
    ) -> Option<crate::text::FrameSelection> {
        let focused = instance.effective_focus()?;
        if let Some(field) = self.geometry.fields.get(&focused) {
            let label = instance.scene.body::<StyledBody<Text>>(field.label).ok()?;
            let input_label = label.content.input.as_ref()?;
            return Some(crate::text::FrameSelection::Single(
                crate::text::FrameCaret::new(
                    field.label,
                    state.read(field.source).ok()?,
                    input_label,
                ),
            ));
        }
        if let Some(labels) = self.geometry.selection_scopes.get(&focused) {
            let mut carets = HashMap::new();
            let mut first_selected: Option<(NodeId, bool)> = None;
            let mut last_selected: Option<NodeId> = None;
            for &label_id in labels {
                let Ok(label) = instance.scene.body::<StyledBody<Text>>(label_id) else {
                    continue;
                };
                let Some(sel) = label.content.selection.as_ref() else {
                    continue;
                };
                if !sel.selectable {
                    continue;
                }
                let sel_state = sel.state.borrow();
                if sel_state.anchor == sel_state.head {
                    continue;
                }
                let forward = sel_state.anchor <= sel_state.head;
                if first_selected.is_none() {
                    first_selected = Some((label_id, forward));
                }
                last_selected = Some(label_id);
                let color = sel.selection_color.unwrap_or(crate::rgba(0x3684eb60));
                carets.insert(
                    label_id,
                    crate::text::FrameCaret::read_only(
                        label_id,
                        sel_state.anchor,
                        sel_state.head,
                        color,
                    ),
                );
            }
            if let (Some((first_id, forward)), Some(last_id)) = (first_selected, last_selected) {
                let (anchor_label, head_label) = if first_id == last_id || forward {
                    (first_id, last_id)
                } else {
                    (last_id, first_id)
                };
                return Some(crate::text::FrameSelection::Scoped {
                    carets,
                    anchor_label,
                    head_label,
                });
            }
            return None;
        }
        let selectable = self.geometry.selectables.get(&focused)?;
        if !selectable.selectable {
            return None;
        }
        let label = instance
            .scene
            .body::<StyledBody<Text>>(selectable.label)
            .ok()?;
        let sel = label.content.selection.as_ref()?;
        let state = sel.state.borrow();
        let color = sel.selection_color.unwrap_or(crate::rgba(0x3684eb60));
        Some(crate::text::FrameSelection::Single(
            crate::text::FrameCaret::read_only(selectable.label, state.anchor, state.head, color),
        ))
    }

    pub(super) fn has_text_field(&self, owner: NodeId) -> bool {
        self.geometry.fields.contains_key(&owner)
    }

    pub(super) fn has_selectable_text(&self, owner: NodeId) -> bool {
        self.geometry
            .selectables
            .get(&owner)
            .is_some_and(|entry| entry.selectable)
    }

    pub(crate) fn has_selection_scope(&self, owner: NodeId) -> bool {
        self.geometry.selection_scopes.contains_key(&owner)
    }

    pub(crate) fn selection_scope_labels(&self, owner: NodeId) -> &[NodeId] {
        self.geometry
            .selection_scopes
            .get(&owner)
            .map_or(&[], Vec::as_slice)
    }

    pub(super) fn scope_position_at(
        &self,
        scope: NodeId,
        point: Origin,
    ) -> Option<(NodeId, usize, usize)> {
        let labels = self.geometry.selection_scopes.get(&scope)?;
        if labels.is_empty() {
            return None;
        }
        let hits = self.selectable_hits.as_ref()?;
        // Exact bounds hit first (reverse order respects stacking).
        for (index, &label_id) in labels.iter().enumerate().rev() {
            let Some(hit) = hits.get(&label_id) else {
                continue;
            };
            let entry = &self.geometry.entries[hit.entry];
            if self.entry_contains(entry, point)
                && let Some(byte) = self.selectable_closest_caret(label_id, point)
            {
                return Some((label_id, index, byte));
            }
        }
        // Outside exact bounds (gaps, margins, above/below): resolve against view-space bands.
        let mut min_top = f32::INFINITY;
        let mut max_bottom = f32::NEG_INFINITY;
        let mut first_valid: Option<(NodeId, usize)> = None;
        let mut last_valid: Option<(NodeId, usize, usize)> = None;
        let mut best: Option<(f32, f32, NodeId, usize, SurfaceRect)> = None;
        for (index, &label_id) in labels.iter().enumerate() {
            let Some(hit) = hits.get(&label_id) else {
                continue;
            };
            let rect = self.entry_view_bounds(&self.geometry.entries[hit.entry]);
            let top = rect.origin.y.get();
            let bottom = (rect.origin.y + rect.size.height).get();
            let left = rect.origin.x.get();
            let right = (rect.origin.x + rect.size.width).get();
            if first_valid.is_none() {
                first_valid = Some((label_id, index));
            }
            last_valid = Some((label_id, index, hit.paragraph.text.len()));
            min_top = min_top.min(top);
            max_bottom = max_bottom.max(bottom);
            let dy = (top - point.y.get()).max(0.0).max(point.y.get() - bottom);
            let dx = (left - point.x.get()).max(0.0).max(point.x.get() - right);
            let better = match best {
                None => true,
                Some((best_dy, best_dx, ..)) => {
                    dy + 0.01 < best_dy || ((dy - best_dy).abs() <= 0.01 && dx < best_dx)
                }
            };
            if better {
                best = Some((dy, dx, label_id, index, rect));
            }
        }
        if point.y.get() < min_top
            && let Some((label_id, index)) = first_valid
        {
            return Some((label_id, index, 0));
        }
        if point.y.get() > max_bottom
            && let Some((label_id, index, len)) = last_valid
        {
            return Some((label_id, index, len));
        }
        let (_, _, label_id, index, rect) = best?;
        let top = rect.origin.y.get();
        let bottom = (rect.origin.y + rect.size.height).get();
        let clamped_y = if bottom - top <= 1.0 {
            (top + bottom) * 0.5
        } else {
            point.y.get().clamp(top + 0.5, bottom - 0.5)
        };
        let target_point = Origin {
            x: point.x,
            y: px(clamped_y),
        };
        let byte = self.selectable_closest_caret(label_id, target_point)?;
        Some((label_id, index, byte))
    }

    pub(super) fn has_range_click(&self, owner: NodeId) -> bool {
        self.geometry
            .selectables
            .get(&owner)
            .is_some_and(|entry| entry.has_range_click)
    }

    fn selectable_local_point(&self, hit: &SelectableHit, point: Origin) -> Option<Origin> {
        let entry = &self.geometry.entries[hit.entry];
        let local = self.map_view_point(entry.transform, point)?;
        Some(Origin {
            x: local.x - hit.origin.x,
            y: local.y - hit.origin.y,
        })
    }

    pub(super) fn selectable_closest_caret(&self, owner: NodeId, point: Origin) -> Option<usize> {
        let hit = self.selectable_hits.as_ref()?.get(&owner)?;
        let local = self.selectable_local_point(hit, point)?;
        hit.paragraph.closest_caret(local)
    }

    pub(super) fn selectable_character_at(&self, owner: NodeId, point: Origin) -> Option<usize> {
        let hit = self.selectable_hits.as_ref()?.get(&owner)?;
        let local = self.selectable_local_point(hit, point)?;
        hit.paragraph.character_at(local)
    }

    pub(super) fn selectable_drag_range(
        &self,
        owner: NodeId,
        point: Origin,
        byte: usize,
        granularity: SelectionGranularity,
    ) -> Range<usize> {
        let Some(hit) = self
            .selectable_hits
            .as_ref()
            .and_then(|hits| hits.get(&owner))
        else {
            return byte..byte;
        };
        match granularity {
            SelectionGranularity::Character => byte..byte,
            SelectionGranularity::Cell => self
                .selectable_local_point(hit, point)
                .and_then(|local| hit.paragraph.character_range_at(local))
                .unwrap_or(byte..byte),
            SelectionGranularity::Word => crate::text::word_range_at(&hit.paragraph.text, byte),
            SelectionGranularity::Line => crate::text::line_range_at(&hit.paragraph.text, byte),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn begin_text_selection(
        &self,
        owner: NodeId,
        point: Origin,
        shift: bool,
        already_focused: bool,
        click_count: u8,
        allow_drag: bool,
        cells: bool,
        state: &mut crate::state::Runtime<()>,
    ) -> Result<Option<(Range<usize>, SelectionGranularity)>> {
        let Some(field) = self.geometry.fields.get(&owner) else {
            return Ok(None);
        };
        let Ok(input) = state.read(field.source) else {
            return Ok(None);
        };
        let Some(display_byte) = self.display_offset(owner, input, point) else {
            return Ok(None);
        };
        if input.preedit().is_some() {
            let visible = input.display_selection();
            let anchor = if shift && already_focused {
                visible.map_or(display_byte, |s| s.anchor)
            } else {
                display_byte
            };
            let selection = crate::text::TextSelection {
                anchor,
                head: display_byte,
            };
            if visible != Some(selection) {
                state.update_in_place(field.source, |s| s.set_display_selection(selection))??;
            }
            return Ok(None);
        }
        let Some(byte) = input.display_offset_to_text_offset(display_byte) else {
            return Ok(None);
        };
        let (selection, anchor_range, granularity) = if shift && already_focused {
            let anchor = input.selection().anchor;
            (
                crate::text::TextSelection { anchor, head: byte },
                anchor..anchor,
                SelectionGranularity::Character,
            )
        } else if click_count == 2 {
            let range = if input.is_masked() {
                0..input.text().len()
            } else {
                input
                    .word_selection_at(byte)
                    .map_or(byte..byte, crate::text::TextSelection::range)
            };
            (
                crate::text::TextSelection {
                    anchor: range.start,
                    head: range.end,
                },
                range,
                SelectionGranularity::Word,
            )
        } else if click_count >= 3 {
            let range = if input.is_masked() {
                0..input.text().len()
            } else {
                input
                    .line_selection_at(byte)
                    .map_or(byte..byte, crate::text::TextSelection::range)
            };
            (
                crate::text::TextSelection {
                    anchor: range.start,
                    head: range.end,
                },
                range,
                SelectionGranularity::Line,
            )
        } else if cells {
            (
                crate::text::TextSelection::caret(byte),
                self.input_cell(owner, input, point).unwrap_or(byte..byte),
                SelectionGranularity::Cell,
            )
        } else {
            (
                crate::text::TextSelection::caret(byte),
                byte..byte,
                SelectionGranularity::Character,
            )
        };
        if input.selection() != selection {
            state.update_in_place(field.source, |s| s.select(selection))??;
        }
        Ok(allow_drag.then_some((anchor_range, granularity)))
    }

    pub(super) fn extend_text_selection(
        &self,
        owner: NodeId,
        point: Origin,
        anchor_range: Range<usize>,
        granularity: SelectionGranularity,
        state: &mut crate::state::Runtime<()>,
    ) -> Result<()> {
        let Some(field) = self.geometry.fields.get(&owner) else {
            return Ok(());
        };
        let Ok(input) = state.read(field.source) else {
            return Ok(());
        };
        let Some(byte) = self.text_input_offset(owner, input, point) else {
            return Ok(());
        };
        let target = match granularity {
            SelectionGranularity::Character => byte..byte,
            SelectionGranularity::Cell => {
                self.input_cell(owner, input, point).unwrap_or(byte..byte)
            }
            _ if input.is_masked() => 0..input.text().len(),
            SelectionGranularity::Word => input
                .word_selection_at(byte)
                .map_or(byte..byte, crate::text::TextSelection::range),
            SelectionGranularity::Line => input
                .line_selection_at(byte)
                .map_or(byte..byte, crate::text::TextSelection::range),
        };
        let selection = drag_selection(input.text(), anchor_range, target);
        if input.selection() != selection {
            state.update_in_place(field.source, |s| s.select(selection))??;
        }
        Ok(())
    }

    pub(super) fn text_input_offset(
        &self,
        owner: NodeId,
        input: &crate::text::TextInputState,
        point: Origin,
    ) -> Option<usize> {
        input.display_offset_to_text_offset(self.display_offset(owner, input, point)?)
    }

    fn display_offset(
        &self,
        owner: NodeId,
        input: &crate::text::TextInputState,
        point: Origin,
    ) -> Option<usize> {
        let (paragraph, local) = self.input_point(owner, input, point)?;
        paragraph.closest_caret(local)
    }

    fn input_cell(
        &self,
        owner: NodeId,
        input: &crate::text::TextInputState,
        point: Origin,
    ) -> Option<Range<usize>> {
        let (paragraph, local) = self.input_point(owner, input, point)?;
        let range = paragraph.character_range_at(local)?;
        Some(
            input.display_offset_to_text_offset(range.start)?
                ..input.display_offset_to_text_offset(range.end)?,
        )
    }

    fn input_point(
        &self,
        owner: NodeId,
        input: &crate::text::TextInputState,
        point: Origin,
    ) -> Option<(&crate::text::Paragraph, Origin)> {
        let field = self.geometry.fields.get(&owner)?;
        let local = self.map_view_point(self.geometry.entries[field.entry].transform, point)?;
        let hit = self.text_hits.as_ref()?.get(&owner)?;
        if !hit.matches(input) {
            return None;
        }
        Some((
            &hit.paragraph,
            Origin {
                x: local.x - hit.origin.x,
                y: local.y - hit.origin.y,
            },
        ))
    }

    pub(crate) fn move_text_input_vertical(
        &self,
        focused: NodeId,
        source: crate::Signal<crate::text::TextInputState>,
        input: &mut crate::text::TextInputState,
        delta_lines: isize,
        extend: bool,
        preferred_x: Option<f32>,
    ) -> Result<Option<f32>> {
        let Some((owner, _)) = self
            .geometry
            .fields
            .get(&focused)
            .filter(|field| field.source == source)
            .map(|field| (focused, field))
            .or_else(|| {
                self.geometry
                    .fields
                    .iter()
                    .find(|(_, field)| field.source == source)
                    .map(|(&owner, field)| (owner, field))
            })
        else {
            return Ok(None);
        };
        let Some(hit) = self.text_hits.as_ref().and_then(|hits| hits.get(&owner)) else {
            return Ok(None);
        };
        if !hit.matches(input) {
            return Ok(None);
        }
        let Some(selection) = input.display_selection() else {
            return Ok(None);
        };
        let Some((target, kept_x)) =
            hit.paragraph
                .vertical_caret(selection.head, delta_lines, preferred_x)
        else {
            return Ok(None);
        };
        if hit.composing {
            input.set_display_selection(crate::text::TextSelection {
                anchor: if extend { selection.anchor } else { target },
                head: target,
            })?;
        } else if let Some(head) = input.display_offset_to_text_offset(target) {
            input.select(crate::text::TextSelection {
                anchor: if extend {
                    input.selection().anchor
                } else {
                    head
                },
                head,
            })?;
        } else {
            return Ok(None);
        }
        Ok(Some(kept_x))
    }

    pub(crate) fn frame_listeners(&self) -> &[NodeId] {
        &self.geometry.frame_listeners
    }

    // Group boundaries use indices in paint_order, including when the group owner
    // has no commands of its own. Siblings are traversed in stacking order.
    pub(crate) fn group_events(&self) -> &[(usize, GroupEvent)] {
        &self.geometry.group_events
    }

    fn clips(&self, entry: &Entry) -> &NodeClips {
        entry
            .clips
            .resolve(&self.geometry.clips, &self.reflow_clips)
    }

    pub(crate) fn paint_order(&self) -> impl Iterator<Item = PaintEntry<'_>> {
        self.paint_slots().map(|(_, entry)| entry)
    }

    pub(crate) fn paint_slots(&self) -> impl Iterator<Item = (usize, PaintEntry<'_>)> {
        self.geometry
            .entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.area.painted())
            .map(|(slot, entry)| (slot, PaintEntry { frame: self, entry }))
    }

    pub(crate) fn paint_range(&self, range: Range<usize>) -> impl Iterator<Item = PaintEntry<'_>> {
        self.geometry.entries[range]
            .iter()
            .filter(|entry| entry.area.painted())
            .map(|entry| PaintEntry { frame: self, entry })
    }

    pub(super) fn has_recipient(&self, node: NodeId) -> bool {
        self.target_geometry(node)
            .is_some_and(|(_, padding)| padding.is_some())
    }

    fn map_view_point(&self, transform_idx: usize, view_point: Origin) -> Option<Origin> {
        if transform_idx == 0 {
            Some(view_point)
        } else {
            self.geometry.transforms[transform_idx]
                .inv_world
                .map(|inv| inv.map_point(view_point))
        }
    }

    fn entry_clips_contain(&self, entry: &Entry, view_point: Origin, local_point: Origin) -> bool {
        if !self.clips(entry).contains(local_point) {
            return false;
        }
        let mut cur = entry.transform;
        while cur != 0 {
            let node = &self.geometry.transforms[cur];
            let Some(parent_point) = self.map_view_point(node.parent, view_point) else {
                return false;
            };
            if !node
                .clip
                .resolve(&self.geometry.clips, &self.reflow_clips)
                .contains(parent_point)
            {
                return false;
            }
            cur = node.parent;
        }
        true
    }

    fn entry_contains(&self, entry: &Entry, view_point: Origin) -> bool {
        let Some(local_point) = self.map_view_point(entry.transform, view_point) else {
            return false;
        };
        entry.area.resolve(&self.reflow_boxes).contains(local_point)
            && self.entry_clips_contain(entry, view_point, local_point)
    }

    fn entry_view_bounds(&self, entry: &Entry) -> SurfaceRect {
        let area = entry.area.resolve(&self.reflow_boxes);
        if entry.transform == 0 {
            area
        } else {
            let (origin, size) = self.geometry.transforms[entry.transform]
                .world
                .map_rect(area.origin, area.size);
            SurfaceRect { origin, size }
        }
    }

    fn hit_entry(&self, entry: &Entry, p: Origin) -> Option<(NodeId, LocalRecipients)> {
        if let EntryArea::Rows { batch, .. } = entry.area {
            if !self.clips(entry).contains(p) {
                return None;
            }
            return self.batches[batch].hit(p);
        }
        self.entry_contains(entry, p)
            .then_some((entry.node, entry.recipients))
    }

    pub(super) fn hit(&self, p: Origin) -> Option<(NodeId, Recipients)> {
        if !self.entry_contains(self.geometry.entries.first()?, p) {
            return None;
        }
        let (node, route) = self.geometry.hit_ranges.iter().rev().find_map(|range| {
            self.geometry.entries[range.clone()]
                .iter()
                .rev()
                .find_map(|entry| self.hit_entry(entry, p))
        })?;
        Some((node, route.map(|key| key.map(|key| node.in_same_tree(key)))))
    }

    pub(super) fn hit_for_kind(
        &self,
        p: Origin,
        kind: PointerKind,
    ) -> Option<(NodeId, Recipients)> {
        let exact = self.hit(p);
        if kind != PointerKind::Touch || self.geometry.touch_slop.is_empty() {
            return exact;
        }
        if exact
            .as_ref()
            .is_some_and(|(_, r)| r.pointer.is_some() || r.focus.is_some())
        {
            return exact;
        }
        if !self.entry_contains(self.geometry.entries.first()?, p) {
            return exact;
        }
        let mut best: Option<(&Entry, f64)> = None;
        for slop in self.geometry.touch_slop.iter().rev() {
            let entry = &self.geometry.entries[slop.entry];
            let Some(p_local) = self.map_view_point(entry.transform, p) else {
                continue;
            };
            if !slop.expanded.contains(p_local) {
                continue;
            }
            if !self.entry_clips_contain(entry, p, p_local) {
                continue;
            }
            let area = entry.area.resolve(&self.reflow_boxes);
            let dx = f64::from(
                (area.origin.x - p_local.x)
                    .max(px(0.0))
                    .max(p_local.x - (area.origin.x + area.size.width)),
            );
            let dy = f64::from(
                (area.origin.y - p_local.y)
                    .max(px(0.0))
                    .max(p_local.y - (area.origin.y + area.size.height)),
            );
            let dist_sq = dx * dx + dy * dy;
            if best.is_none_or(|(_, best_dist)| dist_sq < best_dist) {
                best = Some((entry, dist_sq));
            }
        }
        if let Some((hit, _)) = best {
            Some((
                hit.node,
                hit.recipients
                    .map(|key| key.map(|key| hit.node.in_same_tree(key))),
            ))
        } else {
            exact
        }
    }

    pub(super) fn same_hover_geometry(&self, other: &Self) -> bool {
        if !Arc::ptr_eq(&self.geometry, &other.geometry)
            || !Rc::ptr_eq(&self.reflow_boxes, &other.reflow_boxes)
        {
            return false;
        }
        // A link can move under a stationary mouse inside the same border box.
        let (Some(old), Some(new)) = (&self.selectable_hits, &other.selectable_hits) else {
            return true;
        };
        self.geometry.selectables.iter().all(|(id, entry)| {
            !entry.has_range_click
                || match (old.get(id), new.get(id)) {
                    (Some(a), Some(b)) => {
                        a.origin == b.origin && Rc::ptr_eq(&a.paragraph, &b.paragraph)
                    }
                    (None, None) => true,
                    _ => false,
                }
        })
    }

    pub(super) fn mouse_target(&self, at: Origin, live: impl Fn(NodeId) -> bool) -> Recipients {
        if (self.geometry.has_cursor || !self.geometry.hover_parents.is_empty())
            && let Some((leaf, mut target)) = self.hit(at)
            && live(leaf)
        {
            if let Some(hit) = self
                .selectable_hits
                .as_ref()
                .and_then(|hits| hits.get(&leaf))
                && !hit.ranges.is_empty()
                && let Some(local) = self.selectable_local_point(hit, at)
                && let Some(byte) = hit.paragraph.character_at(local)
                && hit.ranges.iter().any(|range| range.contains(&byte))
            {
                target.cursor = Some(crate::style::Cursor::Pointer);
            }
            return target;
        }
        Recipients::default()
    }

    pub(super) fn hover_path(&self, owner: Option<NodeId>) -> impl Iterator<Item = NodeId> + '_ {
        std::iter::successors(owner, |id| self.geometry.hover_parents[id])
    }

    pub(super) fn node_cursor(&self, node: NodeId) -> Option<crate::style::Cursor> {
        if let Some(target) = self.geometry.interactive.get(&node) {
            return self.geometry.entries.get(target.entry)?.recipients.cursor;
        }
        self.batched_target(node)?.0.recipients.cursor
    }

    pub(super) fn scroll_viewport(&self, owner: NodeId) -> Option<ScrollViewport> {
        self.scroll_viewports
            .get(&owner)
            .copied()
            .filter(|v| v.limit != Size::default())
    }

    // Keep the route stable when wrapping adds or removes overflow.
    pub(super) fn scroll_target(&self, mut owner: NodeId) -> Option<NodeId> {
        while self
            .scroll_viewports
            .get(&owner)
            .is_some_and(|v| !v.listener && !v.remainder && v.limit == Size::default())
        {
            owner = *self.geometry.scroll_parents.get(&owner)?;
        }
        Some(owner)
    }

    pub(super) fn is_current(&self, router: &super::PointerRouter) -> bool {
        router.geometry.get().is_some_and(|g| {
            Arc::ptr_eq(&g.geometry, &self.geometry)
                && Rc::ptr_eq(&g.reflow_boxes, &self.reflow_boxes)
                && Rc::ptr_eq(&g.scroll_viewports, &self.scroll_viewports)
        })
    }

    pub(super) fn scroll_parent(&self, owner: NodeId) -> Option<NodeId> {
        self.scroll_target(*self.geometry.scroll_parents.get(&owner)?)
    }

    pub(super) fn pinch_parent(&self, owner: NodeId) -> Option<NodeId> {
        self.geometry.pinch_parents.get(&owner).copied()
    }

    pub(super) fn text_input_scroll(&self, owner: NodeId) -> Option<TextInputScroll> {
        let field = self.geometry.fields.get(&owner)?;
        let entry = &self.geometry.entries[field.entry];
        let area = entry.area.resolve(&self.reflow_boxes);
        let clip = self.clips(entry).content.as_deref();
        let y = clip.and_then(|clip| clip.y.as_ref());
        let x = clip.and_then(|clip| clip.x.as_ref());
        let horizontal = self
            .text_hits
            .as_ref()
            .and_then(|hits| hits.get(&owner))
            .and_then(|hit| {
                hit.horizontal
                    .map(|scroll| (hit.origin.x + scroll.offset, scroll))
            });
        if y.is_none() && x.is_none() && horizontal.is_none() {
            return None;
        }
        let editor = self.bounds(owner)?;
        let (mut top, mut bottom) = (editor.origin.y, editor.origin.y + editor.size.height);
        if let Some(y) = y {
            top = top.max(y.start);
            bottom = bottom.min(y.end);
        }
        let (mut left, mut right) = (editor.origin.x, editor.origin.x + editor.size.width);
        if let Some(x) = x {
            left = left.max(x.start);
            right = right.min(x.end);
        }
        if let Some((viewport_x, scroll)) = horizontal {
            left = left.max(viewport_x);
            right = right.min(viewport_x + scroll.width);
        }
        let bounds = SurfaceRect::new(
            left,
            top,
            right.saturating_sub(left),
            bottom.saturating_sub(top),
        );
        if left >= right || top >= bottom {
            return Some(TextInputScroll {
                bounds: TextInputScrollBounds {
                    bounds,
                    left: false,
                    right: false,
                    above: false,
                    below: false,
                },
                above: None,
                below: None,
                horizontal: None,
            });
        }
        let mut above = None;
        let mut below = None;
        let scroll = y
            .and(entry.recipients.scroll)
            .map(|key| entry.node.in_same_tree(key));
        for node in std::iter::successors(scroll, |node| self.scroll_parent(*node)) {
            let Some(viewport) = self
                .scroll_viewport(node)
                .filter(|v| v.limit.height.get() > 0.)
            else {
                continue;
            };
            let [start, end] = viewport.vertical_bounds;
            if above.is_none() && top == start && area.origin.y < top {
                above = Some(TextInputScrollTarget {
                    node,
                    viewport,
                    distance: top - area.origin.y,
                });
            }
            let field_bottom = area.origin.y + area.size.height;
            if below.is_none() && bottom == end && field_bottom > bottom {
                below = Some(TextInputScrollTarget {
                    node,
                    viewport,
                    distance: field_bottom - bottom,
                });
            }
        }
        Some(TextInputScroll {
            bounds: TextInputScrollBounds {
                bounds,
                left: horizontal.is_some_and(|(_, scroll)| scroll.offset > crate::px(0.)),
                right: horizontal.is_some_and(|(_, scroll)| scroll.offset < scroll.limit),
                above: above.is_some(),
                below: below.is_some(),
            },
            above,
            below,
            horizontal: horizontal.map(|(_, scroll)| (field.label, scroll)),
        })
    }

    pub(super) fn readonly_text_scroll(&self, owner: NodeId) -> Option<TextInputScroll> {
        let entry_idx = if let Some(sel) = self.geometry.selectables.get(&owner) {
            sel.entry
        } else if self.geometry.selection_scopes.contains_key(&owner) {
            if let Some(target) = self.geometry.interactive.get(&owner) {
                target.entry
            } else {
                let idx = self
                    .geometry
                    .focus_only
                    .binary_search_by_key(&owner.sort_key(), |&i| {
                        self.geometry.entries[i].node.sort_key()
                    })
                    .ok()?;
                self.geometry.focus_only[idx]
            }
        } else {
            return None;
        };
        let entry = &self.geometry.entries[entry_idx];
        let editor = self.entry_view_bounds(entry);
        let clip = self.clips(entry).inherited.as_ref();
        let y = clip.and_then(|clip| clip.y.as_ref());
        let x = clip.and_then(|clip| clip.x.as_ref());
        let (mut top, mut bottom) = (editor.origin.y, editor.origin.y + editor.size.height);
        if let Some(y) = y {
            top = top.max(y.start);
            bottom = bottom.min(y.end);
        }
        let (mut left, mut right) = (editor.origin.x, editor.origin.x + editor.size.width);
        if let Some(x) = x {
            left = left.max(x.start);
            right = right.min(x.end);
        }
        let bounds = SurfaceRect::new(
            left,
            top,
            right.saturating_sub(left),
            bottom.saturating_sub(top),
        );
        if left >= right || top >= bottom {
            return Some(TextInputScroll {
                bounds: TextInputScrollBounds {
                    bounds,
                    left: false,
                    right: false,
                    above: false,
                    below: false,
                },
                above: None,
                below: None,
                horizontal: None,
            });
        }
        let mut above = None;
        let mut below = None;
        let scroll = y
            .and(entry.recipients.scroll)
            .map(|key| entry.node.in_same_tree(key));
        for node in std::iter::successors(scroll, |node| self.scroll_parent(*node)) {
            let Some(viewport) = self
                .scroll_viewport(node)
                .filter(|v| v.limit.height.get() > 0.)
            else {
                continue;
            };
            let [start, end] = viewport.vertical_bounds;
            if above.is_none() && top == start && editor.origin.y < top {
                above = Some(TextInputScrollTarget {
                    node,
                    viewport,
                    distance: top - editor.origin.y,
                });
            }
            let editor_bottom = editor.origin.y + editor.size.height;
            if below.is_none() && bottom == end && editor_bottom > bottom {
                below = Some(TextInputScrollTarget {
                    node,
                    viewport,
                    distance: editor_bottom - bottom,
                });
            }
        }
        Some(TextInputScroll {
            bounds: TextInputScrollBounds {
                bounds,
                left: false,
                right: false,
                above: above.is_some(),
                below: below.is_some(),
            },
            above,
            below,
            horizontal: None,
        })
    }

    pub(crate) fn anchor_bounds(&self, node: NodeId) -> Option<crate::platform::AnchorBounds> {
        let (entry, bounds) = if let Some(target) = self.geometry.interactive.get(&node) {
            let entry = &self.geometry.entries[target.entry];
            (entry, self.entry_view_bounds(entry))
        } else {
            self.batched_target(node)?
        };
        let (mut left, mut top) = (bounds.origin.x, bounds.origin.y);
        let mut right = left + bounds.size.width;
        let mut bottom = top + bounds.size.height;
        let mut clip = self.clips(entry).inherited.as_deref();
        let mut index = entry.transform;
        loop {
            let transform = &self.geometry.transforms[index];
            let m = transform.world;
            if m.b != 0.0 || m.c != 0.0 || m.a <= 0.0 || m.d <= 0.0 {
                return None;
            }
            if let Some(x) = clip.and_then(|c| c.x.as_ref()) {
                left = left.max(x.start * m.a + px(m.tx));
                right = right.min(x.end * m.a + px(m.tx));
            }
            if let Some(y) = clip.and_then(|c| c.y.as_ref()) {
                top = top.max(y.start * m.d + px(m.ty));
                bottom = bottom.min(y.end * m.d + px(m.ty));
            }
            if index == 0 {
                break;
            }
            clip = transform
                .clip
                .resolve(&self.geometry.clips, &self.reflow_clips)
                .content
                .as_deref();
            index = transform.parent;
        }
        (left < right && top < bottom).then(|| crate::platform::AnchorBounds {
            bounds,
            visible: SurfaceRect::new(left, top, right - left, bottom - top),
        })
    }

    pub(crate) fn bounds(&self, node: NodeId) -> Option<SurfaceRect> {
        let geometry = &self.geometry;
        if let Some(target) = geometry.interactive.get(&node) {
            return Some(self.entry_view_bounds(&self.geometry.entries[target.entry]));
        }
        if let Some((bounds, _)) = self.row_target(node) {
            return Some(bounds);
        }
        let index = geometry
            .focus_only
            .binary_search_by_key(&node.sort_key(), |&i| geometry.entries[i].node.sort_key())
            .ok()?;
        Some(self.entry_view_bounds(&geometry.entries[geometry.focus_only[index]]))
    }

    fn target_geometry(&self, node: NodeId) -> Option<(SurfaceRect, Option<ContentInsets>)> {
        if let Some(target) = self.geometry.interactive.get(&node) {
            return Some((
                self.geometry.entries[target.entry]
                    .area
                    .resolve(&self.reflow_boxes),
                Some(target.padding),
            ));
        }
        self.row_target(node)
    }

    fn batched_target(&self, node: NodeId) -> Option<(&Entry, SurfaceRect)> {
        self.geometry.row_targets.iter().find_map(|rows| {
            let entry = &self.geometry.entries[rows.batch_entry?];
            let (bounds, _) = rows.get(node, &self.reflow_boxes)?;
            Some((entry, bounds))
        })
    }

    fn row_target(&self, node: NodeId) -> Option<(SurfaceRect, Option<ContentInsets>)> {
        self.geometry
            .row_targets
            .iter()
            .find_map(|rows| rows.get(node, &self.reflow_boxes))
    }

    pub(super) fn event(
        &self,
        node: NodeId,
        sample: PointerSample,
        button: Option<PointerButton>,
    ) -> Option<PointerEvent> {
        if let Some(target) = self.geometry.interactive.get(&node) {
            let entry = &self.geometry.entries[target.entry];
            let inv_transform = (entry.transform != 0)
                .then(|| self.geometry.transforms[entry.transform].inv_world)
                .flatten();
            return Some(PointerEvent {
                sample,
                button,
                bounds: self.entry_view_bounds(entry),
                local_bounds: entry.area.resolve(&self.reflow_boxes),
                inv_transform,
                padding: target.padding,
            });
        }
        let (bounds, padding) = self.row_target(node)?;
        Some(PointerEvent {
            sample,
            button,
            bounds,
            local_bounds: bounds,
            inv_transform: None,
            padding: padding?,
        })
    }
}

impl Ui {
    /// Snapshots the laid-out border boxes in paint order for one submission.
    pub fn prepare_pointer_frame(&self, view: ViewId) -> Result<PointerFrame> {
        self.prepare_recording(view).map(|(pointer, _)| pointer)
    }

    pub(crate) fn prepare_recording(
        &self,
        view: ViewId,
    ) -> Result<(PointerFrame, &crate::frame::FixedDraws)> {
        let instance = self.instance(view)?;
        ensure!(!instance.scene.is_pending(), "layout pending");
        let cache = &instance.pointer.geometry;
        let CachedGeometry {
            fixed_draws,
            geometry,
            batches,
            reflow_boxes,
            reflow_clips,
            scroll_viewports,
            ..
        } = match cache.get() {
            Some(cached) => cached,
            None => {
                let built = HitGeometry::from_layout(instance)?;
                cache.get_or_init(|| built)
            }
        };
        for batch in batches.iter() {
            batch.prepare(instance, reflow_boxes)?;
        }
        let mut frame = PointerFrame {
            batches: batches.clone(),
            view,
            geometry: geometry.clone(),
            reflow_boxes: reflow_boxes.clone(),
            reflow_clips: reflow_clips.clone(),
            scroll_viewports: scroll_viewports.clone(),
            text_hits: None,
            selectable_hits: None,
        };
        if !geometry.fields.is_empty() {
            let state = self.state.try_borrow()?;
            let mut hits = HashMap::with_capacity(geometry.fields.len());
            for (&owner, field) in &geometry.fields {
                let hit = (|| -> Result<TextHit> {
                    let body = instance.scene.body::<StyledBody<Text>>(field.label)?;
                    let area = geometry.entries[field.entry].area.resolve(reflow_boxes);
                    let size = body.content_size(area.size);
                    let paragraph = body
                        .content
                        .resolve(crate::layout::Query::Exact(size.width))?;
                    let input = state.read(field.source)?;
                    let position = input.reveal_offset();
                    let horizontal = body
                        .content
                        .scroll_for_caret(&paragraph, size.width, position);
                    let mut origin = area
                        .origin
                        .checked_add(body.origin())
                        .context("invalid text origin")?;
                    if let Some(scroll) = horizontal {
                        origin.x = origin.x - scroll.offset;
                    }
                    Ok(TextHit {
                        paragraph,
                        origin,
                        composing: input.preedit().is_some(),
                        horizontal,
                    })
                })();
                match hit {
                    Ok(hit) => {
                        hits.insert(owner, hit);
                    }
                    Err(error) => {
                        log::warn!("preparing text geometry for element {owner:?}: {error:#}")
                    }
                }
            }
            frame.text_hits = Some(Rc::new(hits));
        }
        if !geometry.selectables.is_empty() {
            let viewport = crate::text::clipped_viewport(
                geometry.entries.first().map_or(Size::default(), |entry| {
                    entry.area.resolve(reflow_boxes).size
                }),
            );
            let mut hits = HashMap::with_capacity(geometry.selectables.len());
            for (&owner, sel_entry) in &geometry.selectables {
                let prepared = (|| -> Result<()> {
                    let body = instance.scene.body::<StyledBody<Text>>(sel_entry.label)?;
                    let Some(sel) = body.content.selection.as_ref() else {
                        return Ok(());
                    };
                    let area = geometry.entries[sel_entry.entry].area.resolve(reflow_boxes);
                    let content_size = body.content_size(area.size);
                    let paragraph = body
                        .content
                        .resolve(crate::layout::Query::Exact(content_size.width))?;
                    let origin = area
                        .origin
                        .checked_add(body.origin())
                        .context("invalid selectable text origin")?;
                    if sel_entry.has_handle
                        && let Some(handle) = &sel.handle
                    {
                        let entry = &geometry.entries[sel_entry.entry];
                        let world = geometry.transforms[entry.transform].world;
                        let mut clips = Vec::new();
                        if let Some(content) = &frame.clips(entry).content
                            && (content.x.is_some() || content.y.is_some())
                        {
                            clips.push(crate::text::PublishedClip {
                                transform: world,
                                x: content.x.clone(),
                                y: content.y.clone(),
                            });
                        }
                        let mut cur = entry.transform;
                        while cur != 0 {
                            let node = &geometry.transforms[cur];
                            let parent_world = geometry.transforms[node.parent].world;
                            if let Some(content) =
                                &node.clip.resolve(&geometry.clips, reflow_clips).content
                                && (content.x.is_some() || content.y.is_some())
                            {
                                clips.push(crate::text::PublishedClip {
                                    transform: parent_world,
                                    x: content.x.clone(),
                                    y: content.y.clone(),
                                });
                            }
                            cur = node.parent;
                        }
                        let snapshot = sel.selectable.then(|| sel.snapshot());
                        handle.publish_geometry(
                            crate::text::PublishedTextGeometry {
                                paragraph: Rc::clone(&paragraph),
                                origin,
                                content_size,
                                world,
                                clips,
                                viewport,
                                selectable: sel.selectable,
                            },
                            snapshot,
                            None,
                        );
                    }
                    let ranges = sel
                        .range_click
                        .as_ref()
                        .map_or_else(Vec::new, |rc| rc.ranges.clone());
                    hits.insert(
                        owner,
                        SelectableHit {
                            paragraph,
                            origin,
                            entry: sel_entry.entry,
                            ranges,
                        },
                    );
                    Ok(())
                })();
                if let Err(error) = prepared {
                    log::warn!("preparing selectable text for element {owner:?}: {error:#}");
                }
            }
            frame.selectable_hits = Some(Rc::new(hits));
        }
        Ok((frame, fixed_draws))
    }
}

impl super::PointerRouter {
    pub(crate) fn clear_fixed_draws(&mut self) {
        if let Some(cache) = self.geometry.get_mut() {
            cache.fixed_draws.clear_commands();
        }
    }

    pub(crate) fn update_scroll_limit(&mut self, id: NodeId, limit: Size) -> bool {
        let Some(cache) = self.geometry.get_mut() else {
            return false;
        };
        let Some(viewport) = cache.scroll_viewports.get(&id) else {
            return false;
        };
        if viewport.limit == limit {
            return true;
        }
        if self.scroll_rows.get_mut().is_indexed(id) {
            return false;
        }
        if let Some(&offset) = self.scroll_offsets.get(&id) {
            let next = Origin {
                x: offset.x.min(limit.width),
                y: offset.y.min(limit.height),
            };
            if next != offset && !cache.move_scroll(id, next) {
                return false;
            }
        }
        Rc::make_mut(&mut cache.scroll_viewports)
            .get_mut(&id)
            .expect("cached viewport")
            .limit = limit;
        true
    }

    pub(crate) fn try_refresh_clips(&mut self, bodies: &crate::MountedNodes) -> bool {
        self.geometry
            .get_mut()
            .is_none_or(|cache| cache.refresh_clips(bodies).is_ok())
    }

    pub(crate) fn update_reflow_box(&mut self, body: &MountedNode, new: Geometry) -> bool {
        self.geometry
            .get_mut()
            .is_some_and(|cache| cache.update_reflow(body, new))
    }
}

impl CachedGeometry {
    pub(super) fn move_scroll(&mut self, id: NodeId, offset: Origin) -> bool {
        if let Some(index) = self.batches.iter().position(|batch| batch.owner == id) {
            Rc::make_mut(&mut self.batches)[index]
                .move_to(offset, Rc::make_mut(&mut self.reflow_boxes));
            return true;
        }
        let Some(content) = self.scrolls.iter().find(|content| content.owner == id) else {
            return false;
        };
        let clip = &mut self.clip_owners[content.clip];
        if clip.blocked {
            return false;
        }
        let origin = Origin {
            x: content.origin.x - offset.x,
            y: content.origin.y - offset.y,
        };
        if content
            .rows
            .as_ref()
            .is_some_and(|window| !window.covers(origin.y))
        {
            return false;
        }
        let boxes = Rc::make_mut(&mut self.reflow_boxes);
        boxes[content.root].origin = origin;
        // Resolve from layout coordinates so repeated fractional scrolling cannot drift.
        for (i, &(parent, local)) in content.children.iter().enumerate() {
            let Some(origin) = boxes[parent].origin.checked_add(local) else {
                return false;
            };
            boxes[content.root + 1 + i].origin = origin;
        }
        clip.dirty = true;
        self.first_dirty_clip = self.first_dirty_clip.min(content.clip);
        true
    }

    fn update_reflow(&mut self, body: &MountedNode, new: Geometry) -> bool {
        let placements = &self.geometry.placements;
        // Siblings often move together in tree order.
        let key = body.id.local_key();
        let index = if placements
            .get(self.next_placement)
            .is_some_and(|p| p.key == key)
        {
            self.next_placement
        } else if let Ok(index) = placements.binary_search_by_key(&key, |p| p.key) {
            index
        } else {
            return false;
        };
        self.next_placement = index + 1;
        let placement = &placements[index];
        let parent_origin = match placement.parent {
            PlacementParent::Fixed(origin) => origin,
            PlacementParent::Scroll { content, child } => {
                let (parent, local) = &mut self.scrolls[content].children[child];
                *local = new.origin;
                self.reflow_boxes[*parent].origin
            }
        };
        let Some(origin) = parent_origin.checked_add(new.origin) else {
            return false;
        };
        let size = new.metrics.size;
        let old = self.reflow_boxes[placement.slot];
        let previous = placement
            .clips
            .resolve(&self.geometry.clips, &self.reflow_clips);
        let dynamic_parent = match placement.clips {
            ClipSlot::Fixed(_) => false,
            ClipSlot::Owner(index) => self.clip_owners[index].parent.is_some(),
            ClipSlot::Child(_) => true,
        };
        if !dynamic_parent
            && let Some(clip) = &previous.inherited
            && clip.intersects(old.origin, old.size) != clip.intersects(origin, size)
        {
            return false;
        }
        if let ClipSlot::Owner(index) = placement.clips {
            let owner = &mut self.clip_owners[index];
            if owner.blocked {
                return false;
            }
            owner.dirty = true;
            self.first_dirty_clip = self.first_dirty_clip.min(index);
        }
        // Submitted frames keep the positions at which they were painted.
        Rc::make_mut(&mut self.reflow_boxes)[placement.slot] = SurfaceRect { origin, size };
        true
    }

    // Layout can publish a child before its parent. Resolve clips in paint order
    // once all boxes are final, including descendants whose own size stayed fixed.
    fn refresh_clips(&mut self, bodies: &crate::MountedNodes) -> Result<()> {
        let first = self.first_dirty_clip;
        if first == self.clip_owners.len() {
            return Ok(());
        }
        let pairs = Rc::make_mut(&mut self.reflow_clips);
        for index in first..self.clip_owners.len() {
            let (ancestors, rest) = self.clip_owners.split_at_mut(index);
            let owner = &mut rest[0];
            if let Some(parent) = owner.parent {
                owner.dirty |= ancestors[parent].dirty;
            }
            if !owner.dirty {
                continue;
            }
            let inherited = match owner.parent {
                Some(parent) => pairs[parent].owner.content.clone(),
                None => pairs[index].owner.inherited.clone(),
            };
            let entry = &self.geometry.entries[owner.entry];
            let area = entry.area.resolve(&self.reflow_boxes);
            let body = &bodies[&entry.node];
            pairs[index] = ClipPair::new(body.overflow_clip.resolve(
                inherited,
                ClipBox {
                    origin: area.origin,
                    viewport: body.scroll_axes.viewport(area.size),
                    size: area.size,
                    border: body.border_widths(),
                    radii: body.corner_radii,
                    corner_curve: body.corner_curve,
                },
            )?);
        }
        for owner in &mut self.clip_owners[first..] {
            owner.dirty = false;
        }
        self.first_dirty_clip = self.clip_owners.len();
        Ok(())
    }
}

impl HitGeometry {
    fn finish(
        mut self,
        reflow_boxes: &[SurfaceRect],
        clips: ClipBuilder,
        scroll_viewports: HashMap<NodeId, ScrollViewport>,
        scrolls: Vec<ScrollContent>,
        batches: Vec<RowBatch>,
    ) -> CachedGeometry {
        self.clips = clips.fixed;
        self.placements
            .sort_unstable_by_key(|placement| placement.key);
        CachedGeometry {
            fixed_draws: Default::default(),
            batches: batches.into(),
            next_placement: 0,
            first_dirty_clip: clips.owners.len(),
            clip_owners: clips.owners,
            scrolls,
            scroll_viewports: Rc::new(scroll_viewports),
            geometry: Arc::new(self),
            reflow_boxes: Rc::from(reflow_boxes),
            reflow_clips: clips.reflow.into(),
        }
    }

    fn from_layout(instance: &Instance) -> Result<CachedGeometry> {
        let mut row_indices = instance.pointer.scroll_rows.borrow_mut();
        let indexed = row_indices.indexed();
        let mut scroll_viewports = HashMap::new();
        let mut batches = Vec::new();
        let mut scrolls = Vec::<ScrollContent>::new();
        let mut clips = ClipBuilder {
            owners: Vec::new(),
            fixed: vec![NodeClips::default()],
            reflow: Vec::new(),
        };
        let mut reflow_boxes = SmallVec::<[SurfaceRect; 4]>::new();
        let mut frame = Self {
            placements: SmallVec::new(),
            fields: HashMap::new(),
            selectables: HashMap::new(),
            selection_scopes: HashMap::new(),
            frame_listeners: Vec::new(),
            group_events: Vec::new(),
            entries: Vec::with_capacity(instance.visible_nodes - indexed),
            hit_ranges: Vec::new(),
            clips: Vec::new(),
            transforms: vec![TransformNode {
                parent: 0,
                clip: ClipSlot::Fixed(0),
                world: Transform2D::IDENTITY,
                inv_world: Some(Transform2D::IDENTITY),
            }],
            interactive: HashMap::new(),
            row_targets: Vec::new(),
            focus_only: Vec::new(),
            touch_slop: Vec::new(),
            hover_parents: HashMap::new(),
            scroll_parents: HashMap::new(),
            pinch_parents: HashMap::new(),
            has_cursor: false,
        };
        let root = &instance.bodies[&instance.scene.root()];
        if !root.visible {
            return Ok(frame.finish(&reflow_boxes, clips, scroll_viewports, scrolls, batches));
        }
        let mut pending = vec![root];
        let mut branches = vec![(
            0,
            Origin::default(),
            Recipients::default(),
            ClipSlot::Fixed(0),
            0_usize,
            false,
            false,
            None::<(usize, usize)>,
        )];
        let mut paint_index = 0;
        while let Some(&(
            start,
            offset,
            inherited,
            inherited_clip,
            transform_idx,
            group,
            indexed_row,
            scroll_parent,
        )) = branches.last()
        {
            if pending.len() == start {
                if group {
                    frame.group_events.push((paint_index, GroupEvent::Close));
                }
                branches.pop();
                continue;
            }
            let body = pending.pop().expect("pending sibling");
            let id = body.id;
            if instance.frame_handlers.contains_key(&id) {
                frame.frame_listeners.push(id);
            }
            let geometry = instance
                .scene
                .geometry(id)
                .context("missing pointer geometry")?;
            let origin = offset
                .checked_add(geometry.origin)
                .context("pointer origin outside layout range")?;
            let area = SurfaceRect {
                origin,
                size: geometry.metrics.size,
            };
            // Keep the inherited clip on the group even as an animation crosses identity.
            let local_transform = body.resolve_transform(area, instance.units)?.or_else(|| {
                (body.transform.is_some() && clips.get(inherited_clip).content.is_some())
                    .then_some(Transform2D::IDENTITY)
            });
            // Transform groups and scroll rows retain the inherited clip.
            if body.transform.is_some() || body.scroll_axes != Default::default() {
                clips.block_ancestors(inherited_clip);
            }
            if local_transform.is_none()
                && body.frame_paint == FramePaint::FixedLabel
                && matches!(inherited_clip, ClipSlot::Fixed(_))
                && let Some(clip) = &clips.get(inherited_clip).content
                && !body.intersects_clip(instance, area, clip)?
            {
                continue;
            }
            let key = id.local_key();
            let node_id = |key| id.in_same_tree(key);
            let mut recipients = if body.inert {
                Recipients::default()
            } else {
                inherited
            };
            let hit_enabled = body.is_hit_enabled();
            if hit_enabled && body.focusable {
                recipients.focus = (!body.disabled).then_some(key);
            }
            if hit_enabled && body.selection_scope {
                if !body.disabled && !body.inert {
                    recipients.selection_scope = Some(key);
                    frame.selection_scopes.entry(id).or_default();
                } else {
                    recipients.selection_scope = None;
                }
            }
            if hit_enabled && body.cursor.is_some() {
                recipients.cursor = body.cursor;
                frame.has_cursor = true;
            }
            let pointer_handlers = body.handlers.as_deref().filter(|_| hit_enabled);
            if let Some(handlers) = pointer_handlers {
                frame.interactive.insert(
                    id,
                    InteractiveBox {
                        entry: frame.entries.len(),
                        padding: handlers.padding,
                    },
                );
                if handlers.hover.is_some() || handlers.hover_position.is_some() {
                    frame
                        .hover_parents
                        .insert(id, recipients.hover.map(node_id));
                    recipients.hover = Some(key);
                }
                recipients.route_handlers(handlers, body.disabled, key);
                if handlers.handles_pointer() {
                    frame.has_cursor |= !body.disabled
                        && matches!(handlers.control, Some(crate::WindowControl::Resize(_)));
                }
            } else if body.can_focus() {
                frame.focus_only.push(frame.entries.len());
            }
            let mut reflow = body.reflow_box;
            // Input, selectable and reactive labels all retain a recorded paint slot.
            if body.frame_paint == FramePaint::Recorded
                && !body.disabled
                && !body.inert
                && let Ok(text_body) = instance.scene.body::<StyledBody<Text>>(id)
            {
                reflow = true;
                if let Some(owner) = recipients.focus.map(node_id)
                    && let Some(input) = instance.bodies[&owner]
                        .handlers
                        .as_deref()
                        .and_then(|h| h.text_input.as_ref())
                    && text_body
                        .content
                        .input
                        .as_ref()
                        .is_some_and(|i| i.source == input.state)
                {
                    frame.fields.entry(owner).or_insert(Field {
                        label: id,
                        source: input.state,
                        entry: frame.entries.len(),
                    });
                } else if let Some(sel) = text_body.content.selection.as_ref() {
                    if sel.range_click.is_some() {
                        frame.has_cursor = true;
                    }
                    if sel.selectable
                        && let Some(scope_id) = recipients.selection_scope.map(node_id)
                    {
                        frame.selection_scopes.entry(scope_id).or_default().push(id);
                    }
                    frame.selectables.insert(
                        id,
                        SelectableEntry {
                            label: id,
                            entry: frame.entries.len(),
                            selectable: sel.selectable,
                            has_handle: sel.handle.is_some(),
                            has_range_click: sel.range_click.is_some(),
                        },
                    );
                }
            }
            let children = instance.scene.children(id)?;
            let mut child_origin = origin;
            let mut rows = None;
            let mut scrolling = false;
            let mut batchable = false;
            let mut scroll_listener = body.handlers.as_deref().is_some_and(|h| h.scroll.is_some());
            if body.scroll_axes != super::ScrollAxes::default() && children.len() != 0 {
                let limit = body.scroll_axes.limit(geometry);
                if limit.height > px(0.) {
                    rows = row_indices.layout(instance, id)?;
                    batchable = transform_idx == 0
                        && body.transform.is_none()
                        && rows.is_some_and(|rows| rows.batchable());
                }
                if let Some(offset) = instance.pointer.scroll_offsets.get(&id) {
                    scrolling = rows.is_none_or(|rows| {
                        transform_idx == 0
                            && local_transform.is_none()
                            && rows.retain_neighbors(body.scroll_axes.viewport(area.size).height)
                    });
                    child_origin.x = origin.x - offset.x.min(limit.width);
                    child_origin.y = origin.y - offset.y.min(limit.height);
                }
                if hit_enabled {
                    scroll_viewports.insert(
                        id,
                        ScrollViewport {
                            limit,
                            wheel: body.scroll_axes.wheel,
                            listener: scroll_listener,
                            remainder: body
                                .handlers
                                .as_ref()
                                .is_some_and(|h| h.scroll_remainder.is_some()),
                            vertical_bounds: [
                                origin.y,
                                origin.y + body.scroll_axes.viewport(area.size).height,
                            ],
                        },
                    );
                    scroll_listener = true;
                }
            }
            if hit_enabled && scroll_listener {
                if let Some(parent) = inherited.scroll {
                    frame.scroll_parents.insert(id, node_id(parent));
                }
                recipients.scroll = Some(key);
            }
            if hit_enabled && body.handlers.as_deref().is_some_and(|h| h.pinch.is_some()) {
                if let Some(parent) = inherited.pinch {
                    frame.pinch_parents.insert(id, node_id(parent));
                }
                recipients.pinch = Some(key);
            }
            let (node_transform_idx, local_inherited_clip, group_clip) =
                if let Some(m) = local_transform {
                    let world = frame.transforms[transform_idx].world.concat(m);
                    let inv_world = world.inverse();
                    let next_idx = frame.transforms.len();
                    frame.transforms.push(TransformNode {
                        parent: transform_idx,
                        clip: inherited_clip,
                        world,
                        inv_world,
                    });
                    (
                        next_idx,
                        ClipSlot::Fixed(0),
                        clips.get(inherited_clip).content.clone(),
                    )
                } else {
                    (transform_idx, inherited_clip, None)
                };
            let track = reflow
                && !indexed_row
                && body.transform.is_none()
                && body.scroll_axes == Default::default()
                && pointer_handlers.is_none_or(|h| {
                    h.touch_min_size.is_none() && h.touch_hit_slop == Default::default()
                })
                && !(body.frame_paint == FramePaint::FixedLabel
                    && matches!(inherited_clip, ClipSlot::Fixed(index) if index != 0));
            let (entry_clip, child_clip) = if body.overflow_clip == OverflowClip::default() {
                (local_inherited_clip, local_inherited_clip)
            } else {
                clips.resolve(
                    local_inherited_clip,
                    body,
                    area,
                    children.len() > 0,
                    track || scrolling || batchable,
                    frame.entries.len(),
                )?
            };
            if body.layer_pair_role == crate::element::LayerPairRole::SecondInput {
                frame
                    .group_events
                    .push((paint_index, GroupEvent::SecondInput));
            }
            let group = body.is_group();
            if group {
                frame.group_events.push((
                    paint_index,
                    GroupEvent::Open {
                        node: id,
                        clip: group_clip,
                        transform: local_transform,
                    },
                ));
            }
            let intersects_clip = clips
                .get(entry_clip)
                .inherited
                .as_ref()
                .is_none_or(|clip| clip.intersects(origin, area.size));
            // A changing clip can reveal a child without moving it. Keep its paint
            // and hit slots in tree order even when this frame hides it.
            let retained = intersects_clip || matches!(local_inherited_clip, ClipSlot::Child(_));
            let painted = match body.frame_paint {
                FramePaint::Empty => false,
                FramePaint::FixedBackground => retained,
                _ => true,
            };
            let scroll_parent =
                scroll_parent.filter(|&(index, _)| !clips.owners[scrolls[index].clip].blocked);
            let mut scroll_children = None;
            let entry_area = if track || scroll_parent.is_some() {
                let slot = reflow_boxes.len();
                let parent = if let Some((index, parent)) = scroll_parent {
                    let child = scrolls[index].children.len();
                    scrolls[index].children.push((parent, geometry.origin));
                    scroll_children = Some((index, slot));
                    PlacementParent::Scroll {
                        content: index,
                        child,
                    }
                } else {
                    PlacementParent::Fixed(offset)
                };
                if track {
                    frame.placements.push(ReflowPlacement {
                        key,
                        slot,
                        parent,
                        clips: entry_clip,
                    });
                }
                reflow_boxes.push(area);
                EntryArea::Reflow { slot, painted }
            } else if painted {
                EntryArea::Painted(area)
            } else {
                EntryArea::HitOnly(area)
            };
            paint_index += usize::from(entry_area.painted());
            if body.layer_pair_role == crate::element::LayerPairRole::Owner {
                frame
                    .group_events
                    .push((paint_index, GroupEvent::PairInputs));
            }
            if hit_enabled && retained {
                let index = frame.entries.len();
                if let Some(last) = frame.hit_ranges.last_mut()
                    && last.end == index
                {
                    last.end += 1;
                } else {
                    frame.hit_ranges.push(index..index + 1);
                }
                if !body.disabled
                    && (recipients.pointer.is_some() || recipients.focus.is_some())
                    && let Some(handlers) = pointer_handlers
                {
                    let pad_x = handlers.touch_min_size.map_or(px(0.0), |min_size| {
                        (min_size.width - area.size.width).max(px(0.0)) / 2.0
                    });
                    let pad_y = handlers.touch_min_size.map_or(px(0.0), |min_size| {
                        (min_size.height - area.size.height).max(px(0.0)) / 2.0
                    });
                    let slop = handlers.touch_hit_slop;
                    let left = slop.left.max(px(0.0)) + pad_x;
                    let right = slop.right.max(px(0.0)) + pad_x;
                    let top = slop.top.max(px(0.0)) + pad_y;
                    let bottom = slop.bottom.max(px(0.0)) + pad_y;
                    if left > px(0.0) || right > px(0.0) || top > px(0.0) || bottom > px(0.0) {
                        if let Some((index, _)) = scroll_parent {
                            clips.owners[scrolls[index].clip].blocked = true;
                        }
                        frame.touch_slop.push(TouchSlopEntry {
                            entry: index,
                            expanded: SurfaceRect {
                                origin: Origin {
                                    x: area.origin.x - left,
                                    y: area.origin.y - top,
                                },
                                size: Size {
                                    width: area.size.width + left + right,
                                    height: area.size.height + top + bottom,
                                },
                            },
                        });
                    }
                }
            }
            frame.entries.push(Entry {
                area: entry_area,
                recipients,
                clips: entry_clip,
                transform: node_transform_idx,
                node: id,
            });
            let start = pending.len();
            let mut sorted = true;
            let mut previous_z = i32::MIN;
            let mut range = 0..children.len();
            let mut indexed_children = indexed_row;
            let mut window = None;
            let mut culled_rows = None;
            if let Some(rows) = rows
                && let Some(clip) = clips
                    .get(child_clip)
                    .content
                    .as_ref()
                    .and_then(|c| c.y.as_ref())
            {
                if batchable {
                    let root = reflow_boxes.len();
                    reflow_boxes.push(SurfaceRect {
                        origin: child_origin,
                        size: area.size,
                    });
                    let index = frame.entries.len();
                    if let Some(targets) = rows.targets_at(child_origin, Some(root), Some(index)) {
                        frame.row_targets.push(targets);
                    }
                    frame.hit_ranges.push(index..index + 1);
                    frame.entries.push(Entry {
                        node: id,
                        area: EntryArea::Rows {
                            slot: root,
                            batch: batches.len(),
                        },
                        recipients,
                        clips: child_clip,
                        transform: 0,
                    });
                    batches.push(RowBatch::new(id, origin, root, clip.clone(), recipients));
                    paint_index += 1;
                    if group {
                        frame.group_events.push((paint_index, GroupEvent::Close));
                    }
                    continue;
                }
                indexed_children = true;
                (range, window) = rows.visible(instance, id, child_origin.y, clip, scrolling)?;
                if range.len() < children.len() {
                    culled_rows = Some(rows);
                }
            }
            for child in children.skip(range.start).take(range.len()) {
                let child = &instance.bodies[&child];
                if child.visible {
                    sorted &= previous_z <= child.z_index;
                    previous_z = child.z_index;
                    pending.push(child);
                }
            }
            let mut row_slot = None;
            if pending.len() != start {
                let siblings = &mut pending[start..];
                if !sorted {
                    siblings.sort_by_key(|child| child.z_index);
                }
                siblings.reverse();
                if scrolling && let ClipSlot::Owner(clip) = entry_clip {
                    let root = reflow_boxes.len();
                    row_slot = Some(root);
                    scroll_children = Some((scrolls.len(), root));
                    scrolls.push(ScrollContent {
                        owner: id,
                        clip,
                        origin,
                        root,
                        rows: window,
                        children: Vec::new(),
                    });
                    reflow_boxes.push(SurfaceRect {
                        origin: child_origin,
                        size: area.size,
                    });
                }
                branches.push((
                    start,
                    child_origin,
                    recipients,
                    child_clip,
                    node_transform_idx,
                    group,
                    indexed_children,
                    scroll_children,
                ));
            } else if group {
                frame.group_events.push((paint_index, GroupEvent::Close));
            }
            if let Some(rows) = culled_rows
                && let Some(targets) = rows.targets_at(child_origin, row_slot, None)
            {
                frame.row_targets.push(targets);
            }
        }
        if row_indices.indexed() > indexed {
            frame.entries.shrink_to_fit();
        }
        frame
            .focus_only
            .sort_unstable_by_key(|&i| frame.entries[i].node.sort_key());
        Ok(frame.finish(&reflow_boxes, clips, scroll_viewports, scrolls, batches))
    }
}

impl ClipBuilder {
    fn block_ancestors(&mut self, inherited: ClipSlot) {
        let ClipSlot::Child(mut index) = inherited else {
            return;
        };
        while !self.owners[index].blocked {
            self.owners[index].blocked = true;
            let Some(parent) = self.owners[index].parent else {
                break;
            };
            index = parent;
        }
    }

    fn get(&self, slot: ClipSlot) -> &NodeClips {
        slot.resolve(&self.fixed, &self.reflow)
    }

    fn resolve(
        &mut self,
        inherited: ClipSlot,
        body: &MountedNode,
        area: SurfaceRect,
        has_children: bool,
        track: bool,
        entry: usize,
    ) -> Result<(ClipSlot, ClipSlot)> {
        let owner = body.overflow_clip.resolve(
            self.get(inherited).content.clone(),
            ClipBox {
                origin: area.origin,
                viewport: body.scroll_axes.viewport(area.size),
                size: area.size,
                border: body.border_widths(),
                radii: body.corner_radii,
                corner_curve: body.corner_curve,
            },
        )?;
        let parent = match inherited {
            ClipSlot::Child(index) if !self.owners[index].blocked => Some(index),
            _ => None,
        };
        if track || parent.is_some() {
            let slot = self.reflow.len();
            self.owners.push(ClipOwner {
                entry,
                parent,
                blocked: false,
                dirty: false,
            });
            self.reflow.push(ClipPair::new(owner));
            return Ok((ClipSlot::Owner(slot), ClipSlot::Child(slot)));
        }
        let own = ClipSlot::Fixed(self.fixed.len());
        if !has_children {
            self.fixed.push(owner);
            return Ok((own, own));
        }
        let pair = ClipPair::new(owner);
        self.fixed.push(pair.owner);
        let child = ClipSlot::Fixed(self.fixed.len());
        self.fixed.push(pair.children);
        Ok((own, child))
    }
}
