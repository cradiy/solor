use super::{Paragraph, TextSelection};
use crate::{
    Context, SharedString, Signal, Transform2D,
    layout::{Origin, Size},
    platform::SurfaceRect,
    px,
    state::Runtime,
};
use anyhow::Result;
use std::{cell::RefCell, ops::Range, rc::Rc};
use unicode_segmentation::UnicodeSegmentation;

/// Read-only snapshot of an interactive text node's selection in UTF-8 byte offsets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextSelectionSnapshot {
    /// Displayed UTF-8 text corresponding to `anchor` and `head`.
    pub text: SharedString,
    /// Fixed endpoint in UTF-8 byte offsets.
    pub anchor: usize,
    /// Moving endpoint in UTF-8 byte offsets.
    pub head: usize,
}

impl TextSelectionSnapshot {
    /// Ordered UTF-8 byte range. A collapsed selection returns an empty range.
    pub fn range(&self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }

    /// Borrowed UTF-8 slice covered by this selection.
    pub fn selected_text(&self) -> &str {
        self.text.get(self.range()).unwrap_or("")
    }

    /// Returns `true` when `anchor == head`.
    pub fn is_empty(&self) -> bool {
        self.anchor == self.head
    }
}

/// One visual fragment of a text byte range in logical window pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct TextRangeFragment {
    /// Axis-aligned bounds in logical window coordinates before clipping.
    pub bounds: SurfaceRect,
    /// Clipped bounds in logical window coordinates, or `None` when completely clipped.
    /// Occlusion by sibling elements is not included.
    pub visible_bounds: Option<SurfaceRect>,
}

/// Summary of the focused read-only text selection (single label or selection scope)
/// for platform selection handles and floating menus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReadOnlySelectionState {
    /// Selection direction: `1` forward (`anchor < head`), `-1` backward (`anchor > head`), `0` empty.
    pub direction: i8,
    /// Whether the focused selectable label or scope contains any non-empty text.
    pub has_text: bool,
    /// Whether all participating text is currently selected.
    pub all_selected: bool,
}

/// Platform touch-handle selection operation on read-only selectable text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadOnlySelectionOp {
    /// Select the word at the given view position.
    Word,
    /// Move the anchor endpoint to the given view position while preserving head.
    Anchor,
    /// Move the head endpoint to the given view position while preserving anchor.
    Head,
}

pub(crate) struct PublishedClip {
    pub(crate) transform: Transform2D,
    pub(crate) x: Option<Range<crate::Pixels>>,
    pub(crate) y: Option<Range<crate::Pixels>>,
}

pub(crate) struct PublishedTextGeometry {
    pub(crate) paragraph: Rc<Paragraph>,
    pub(crate) origin: Origin,
    pub(crate) content_size: Size,
    pub(crate) world: Transform2D,
    pub(crate) clips: Vec<PublishedClip>,
    pub(crate) viewport: SurfaceRect,
    pub(crate) selectable: bool,
}

#[derive(Default)]
struct SelectionHandleState {
    geometry: RefCell<Option<PublishedTextGeometry>>,
    selection: RefCell<Option<TextSelectionSnapshot>>,
    signal: Option<Signal<Option<TextSelectionSnapshot>>>,
}

/// Read-only handle querying a text element's selection snapshot and range geometry.
///
/// Attach one handle per text element via `text(...).selection_handle(&handle)`.
/// Querying never alters focus or selection. Returns `None` before the first frame
/// or after the text element unmounts.
#[derive(Clone, Default)]
pub struct TextSelectionHandle(Rc<SelectionHandleState>);

impl TextSelectionHandle {
    /// Creates an unattached read-only selection handle.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a handle paired with a context-owned signal mirroring [`Self::selection`].
    pub fn with_selection_signal(
        cx: &mut Context<'_>,
    ) -> (Self, Signal<Option<TextSelectionSnapshot>>) {
        let signal = cx.signal(None);
        let handle = Self(Rc::new(SelectionHandleState {
            geometry: RefCell::new(None),
            selection: RefCell::new(None),
            signal: Some(signal),
        }));
        (handle, signal)
    }

    /// Returns the current selection snapshot, or `None` if selection is disabled,
    /// the element is unmounted, or its displayed text no longer matches.
    pub fn selection(&self) -> Option<TextSelectionSnapshot> {
        let geometry = self.0.geometry.borrow();
        let geo = geometry.as_ref()?;
        if !geo.selectable {
            return None;
        }
        let snapshot = self.0.selection.borrow().clone()?;
        (snapshot.text == geo.paragraph.text).then_some(snapshot)
    }

    /// Returns visual fragments in logical window pixels for a UTF-8 byte `range` in the
    /// displayed text, accounting for wrapped lines, bidirectional runs, 2D ancestor
    /// transforms, ancestor clips, and the viewport.
    ///
    /// Available even when selection is disabled. Empty ranges return `Some(Vec::new())`.
    /// Invalid UTF-8 ranges, unmounted/unlaid-out text, or singular transforms return `None`.
    pub fn range_geometry(&self, range: Range<usize>) -> Option<Vec<TextRangeFragment>> {
        let geometry = self.0.geometry.borrow();
        let geo = geometry.as_ref()?;
        geo.paragraph.text.get(range.clone())?;
        if range.is_empty() {
            return Some(Vec::new());
        }
        geo.world.inverse()?;
        let mut fragments = Vec::new();
        geo.paragraph
            .visit_range_bounds(range, geo.content_size, |local, frag_size| {
                let local_origin = Origin {
                    x: geo.origin.x + local.x,
                    y: geo.origin.y + local.y,
                };
                let (origin, size) = geo.world.map_rect(local_origin, frag_size);
                let bounds = SurfaceRect { origin, size };
                let mut visible = intersect_rects(bounds, geo.viewport);
                for clip in &geo.clips {
                    let Some(cur) = visible else {
                        break;
                    };
                    visible = apply_published_clip(cur, clip, geo.viewport);
                }
                fragments.push(TextRangeFragment {
                    bounds,
                    visible_bounds: visible,
                });
            });
        Some(fragments)
    }

    pub(crate) fn publish_geometry(
        &self,
        geometry: PublishedTextGeometry,
        selection: Option<TextSelectionSnapshot>,
        state: Option<&mut Runtime<()>>,
    ) {
        let next_selection = geometry.selectable.then_some(selection).flatten();
        *self.0.geometry.borrow_mut() = Some(geometry);
        self.publish_selection(next_selection, state);
    }

    pub(crate) fn publish_selection(
        &self,
        selection: Option<TextSelectionSnapshot>,
        state: Option<&mut Runtime<()>>,
    ) {
        let changed = {
            let mut slot = self.0.selection.borrow_mut();
            if *slot != selection {
                *slot = selection.clone();
                true
            } else {
                false
            }
        };
        if changed && let (Some(signal), Some(runtime)) = (self.0.signal, state) {
            let _ = runtime.set(signal, selection);
        }
    }

    pub(crate) fn clear_mount(&self) {
        *self.0.geometry.borrow_mut() = None;
        *self.0.selection.borrow_mut() = None;
    }
}

fn apply_published_clip(
    rect: SurfaceRect,
    clip: &PublishedClip,
    viewport: SurfaceRect,
) -> Option<SurfaceRect> {
    if clip.transform == Transform2D::IDENTITY {
        let mut left = rect.origin.x;
        let mut right = rect.origin.x + rect.size.width;
        let mut top = rect.origin.y;
        let mut bottom = rect.origin.y + rect.size.height;
        if let Some(x) = &clip.x {
            left = left.max(x.start);
            right = right.min(x.end);
        }
        if let Some(y) = &clip.y {
            top = top.max(y.start);
            bottom = bottom.min(y.end);
        }
        if right <= left || bottom <= top {
            return None;
        }
        return Some(SurfaceRect {
            origin: Origin { x: left, y: top },
            size: Size {
                width: right - left,
                height: bottom - top,
            },
        });
    }
    let (x0, x1) = clip.x.as_ref().map_or(
        (viewport.origin.x, viewport.origin.x + viewport.size.width),
        |r| (r.start, r.end),
    );
    let (y0, y1) = clip.y.as_ref().map_or(
        (viewport.origin.y, viewport.origin.y + viewport.size.height),
        |r| (r.start, r.end),
    );
    let (origin, size) = clip.transform.map_rect(
        Origin { x: x0, y: y0 },
        Size {
            width: x1 - x0,
            height: y1 - y0,
        },
    );
    intersect_rects(rect, SurfaceRect { origin, size })
}

fn intersect_rects(a: SurfaceRect, b: SurfaceRect) -> Option<SurfaceRect> {
    let left = a.origin.x.max(b.origin.x);
    let top = a.origin.y.max(b.origin.y);
    let right = (a.origin.x + a.size.width).min(b.origin.x + b.size.width);
    let bottom = (a.origin.y + a.size.height).min(b.origin.y + b.size.height);
    if right <= left || bottom <= top {
        return None;
    }
    Some(SurfaceRect {
        origin: Origin { x: left, y: top },
        size: Size {
            width: right - left,
            height: bottom - top,
        },
    })
}

type RangeClickCallback = Box<dyn Fn(usize, &mut Context<'_>) -> Result<()>>;

pub(crate) struct TextRangeClick {
    pub(crate) ranges: Vec<Range<usize>>,
    pub(crate) callback: RangeClickCallback,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ReadOnlySelection {
    pub(crate) text: SharedString,
    pub(crate) anchor: usize,
    pub(crate) head: usize,
}

impl ReadOnlySelection {
    pub(crate) fn range(&self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }

    pub(crate) fn snapshot(&self) -> TextSelectionSnapshot {
        TextSelectionSnapshot {
            text: self.text.clone(),
            anchor: self.anchor,
            head: self.head,
        }
    }
}

pub(crate) struct SelectableLabel {
    pub(crate) selectable: bool,
    pub(crate) selection_color: Option<crate::Rgba>,
    pub(crate) handle: Option<TextSelectionHandle>,
    pub(crate) range_click: Option<TextRangeClick>,
    pub(crate) state: RefCell<ReadOnlySelection>,
}

impl SelectableLabel {
    pub(crate) fn new(
        initial_text: SharedString,
        selectable: bool,
        handle: Option<TextSelectionHandle>,
        range_click: Option<TextRangeClick>,
    ) -> Self {
        Self {
            selectable,
            selection_color: None,
            handle,
            range_click,
            state: RefCell::new(ReadOnlySelection {
                text: initial_text,
                anchor: 0,
                head: 0,
            }),
        }
    }

    pub(crate) fn sync_text(&self, text: SharedString) {
        let mut state = self.state.borrow_mut();
        if state.text != text {
            state.text = text;
            state.anchor = 0;
            state.head = 0;
            let snapshot = self.selectable.then(|| state.snapshot());
            drop(state);
            if let Some(handle) = &self.handle {
                handle.publish_selection(snapshot, None);
            }
        }
    }

    pub(crate) fn set_selection(
        &self,
        selection: TextSelection,
        runtime: Option<&mut Runtime<()>>,
    ) -> bool {
        let mut state = self.state.borrow_mut();
        let len = state.text.len();
        let anchor = state.text.floor_char_boundary(selection.anchor.min(len));
        let head = state.text.floor_char_boundary(selection.head.min(len));
        if state.anchor == anchor && state.head == head {
            return false;
        }
        state.anchor = anchor;
        state.head = head;
        let snapshot = self.selectable.then(|| state.snapshot());
        drop(state);
        if let Some(handle) = &self.handle {
            handle.publish_selection(snapshot, runtime);
        }
        true
    }

    pub(crate) fn clear_selection(&self, runtime: Option<&mut Runtime<()>>) -> bool {
        self.set_selection(TextSelection::caret(0), runtime)
    }

    pub(crate) fn select_all(&self, runtime: Option<&mut Runtime<()>>) -> bool {
        let len = self.state.borrow().text.len();
        self.set_selection(
            TextSelection {
                anchor: 0,
                head: len,
            },
            runtime,
        )
    }

    pub(crate) fn sync_signal(&self, runtime: &mut Runtime<()>) {
        if let Some(handle) = &self.handle {
            let snapshot = self.selectable.then(|| self.snapshot());
            handle.publish_selection(snapshot, Some(runtime));
        }
    }

    pub(crate) fn snapshot(&self) -> TextSelectionSnapshot {
        self.state.borrow().snapshot()
    }

    pub(crate) fn range_index_at(&self, byte: usize) -> Option<usize> {
        self.range_click
            .as_ref()?
            .ranges
            .iter()
            .position(|range| range.contains(&byte))
    }
}

impl Drop for SelectableLabel {
    fn drop(&mut self) {
        if let Some(handle) = &self.handle {
            handle.clear_mount();
        }
    }
}

/// Finds the Unicode word selection covering `offset`, matching editable text word clicks.
pub(crate) fn word_range_at(text: &str, offset: usize) -> Range<usize> {
    let offset = text.floor_char_boundary(offset.min(text.len()));
    let probe = offset.min(text.len().saturating_sub(1));
    let mut previous = None;
    for (anchor, word) in text.split_word_bound_indices() {
        let head = anchor + word.len();
        let whitespace = word.trim().is_empty();
        if probe < head {
            if probe == anchor
                && whitespace
                && let Some(prev) = previous
            {
                return prev;
            }
            return anchor..head;
        }
        previous = (!whitespace).then_some(anchor..head);
    }
    offset..offset
}

/// Finds the logical line segment containing `offset`, excluding trailing `\r`/`\n`.
pub(crate) fn line_range_at(text: &str, offset: usize) -> Range<usize> {
    let offset = text.floor_char_boundary(offset.min(text.len()));
    let start = text[..offset].rfind('\n').map_or(0, |i| i + 1);
    let raw_end = text[offset..].find('\n').map_or(text.len(), |i| offset + i);
    let end = text[start..raw_end]
        .strip_suffix('\r')
        .map_or(raw_end, |s| start + s.len());
    start..end
}

pub(crate) fn clipped_viewport(size: Size) -> SurfaceRect {
    SurfaceRect {
        origin: Origin {
            x: px(0.0),
            y: px(0.0),
        },
        size,
    }
}
