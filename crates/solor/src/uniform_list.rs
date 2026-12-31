//! Retained rows in a bounded vertical viewport.
mod measured;
mod scroll;
use crate::ListScrollPosition;
use measured::{HeightIndex, MeasuredWindow};
pub use scroll::{ListScrollHandle, ScrollAlignment};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    hash::Hash,
    ops::Range,
    rc::Rc,
};

use anyhow::{Context as _, ensure};

use crate::{
    Attachment, Child, Element, Instance, IntoElement, NodeId, Path, Pixels, Result, Signal,
    StyleRefinement, Styled, StyledBody, component, element,
    layout::{
        self, LayoutContext, LayoutNode, LayoutOutput, MeasureContext, Metrics, Origin, Query, Size,
    },
    pointer::ScrollDelta,
    px,
    state::{Runtime, SignalId},
    style::Property,
};

/// The ordered, unique row keys of a uniform list. A count represents the keys
/// `0..count` without storing them. A vector signal publishes insertions, removals and reorders.
pub struct ListItems<K>(Source<K>);

enum Input<T> {
    Fixed(T),
    Bound(Signal<T>),
}

impl<T: 'static> Input<T> {
    fn read<'a>(&'a self, state: &'a Runtime<()>) -> Result<&'a T> {
        match self {
            Self::Fixed(value) => Ok(value),
            Self::Bound(signal) => Ok(state.read(*signal)?),
        }
    }

    fn signal(&self) -> Option<SignalId> {
        match self {
            Self::Bound(signal) => Some(signal.id()),
            Self::Fixed(_) => None,
        }
    }
}

enum Source<K> {
    Indices(Input<usize>, fn(usize) -> K),
    Keys(Input<Vec<K>>),
}

impl From<usize> for ListItems<usize> {
    fn from(count: usize) -> Self {
        Self(Source::Indices(Input::Fixed(count), |i| i))
    }
}

impl From<Signal<usize>> for ListItems<usize> {
    fn from(count: Signal<usize>) -> Self {
        Self(Source::Indices(Input::Bound(count), |i| i))
    }
}

impl<K> From<Vec<K>> for ListItems<K> {
    fn from(keys: Vec<K>) -> Self {
        Self(Source::Keys(Input::Fixed(keys)))
    }
}

impl<K> From<Signal<Vec<K>>> for ListItems<K> {
    fn from(keys: Signal<Vec<K>>) -> Self {
        Self(Source::Keys(Input::Bound(keys)))
    }
}

impl<T: 'static> From<crate::SignalVec<T>> for ListItems<Signal<T>> {
    fn from(rows: crate::SignalVec<T>) -> Self {
        rows.order.into()
    }
}

impl<K: Clone + 'static> ListItems<K> {
    fn signal(&self) -> Option<SignalId> {
        match &self.0 {
            Source::Indices(count, _) => count.signal(),
            Source::Keys(keys) => keys.signal(),
        }
    }

    fn len(&self, state: &Runtime<()>) -> Result<usize> {
        Ok(match &self.0 {
            Source::Indices(count, _) => *count.read(state)?,
            Source::Keys(keys) => keys.read(state)?.len(),
        })
    }

    fn keys(&self, state: &Runtime<()>, range: Range<usize>) -> Result<Vec<K>> {
        Ok(match &self.0 {
            Source::Indices(_, key) => range.map(key).collect(),
            Source::Keys(keys) => keys.read(state)?[range].to_vec(),
        })
    }
}

pub(crate) struct RowLayout {
    measured: bool,
    height: Pixels,
    first_y: Pixels,
    pub(crate) total_count: usize,
    pub(crate) range_start: usize,
}

impl Element for RowLayout {
    fn prepare_content(&mut self, _: &crate::Style) -> Result<()> {
        ensure!(
            self.height.is_extent() && self.height.get() > 0.0,
            "row height must be positive and finite"
        );
        Ok(())
    }
}

impl LayoutNode for RowLayout {
    fn measure(&mut self, _: &mut MeasureContext<'_, '_>, query: Query) -> layout::Result<Metrics> {
        Ok(Metrics {
            size: Size {
                width: query.resolve(px(0.0)),
                height: px(0.0),
            },
            baseline: None,
        })
    }

    fn layout(
        &mut self,
        cx: &mut LayoutContext<'_, '_>,
        size: Size,
    ) -> layout::Result<LayoutOutput> {
        let mut y = f64::from(self.first_y);
        for i in 0..cx.child_count() {
            let height = if self.measured {
                cx.measure_child(i, Query::Exact(size.width))?.size.height
            } else {
                self.height
            };
            cx.layout_child(
                i,
                Size {
                    width: size.width,
                    height,
                },
            )?;
            cx.place_child(
                i,
                Origin {
                    x: px(0.0),
                    y: px(y as f32),
                },
            )?;
            y += f64::from(height);
        }
        Ok(LayoutOutput {
            content: size,
            baseline: None,
        })
    }

    fn inspect(
        &self,
        _inline_width: Option<crate::Pixels>,
    ) -> Option<crate::inspect::LayoutInspectInfo> {
        Some(crate::inspect::LayoutInspectInfo {
            kind: crate::inspect::InspectorNodeKind::VirtualList,
            ..Default::default()
        })
    }
}

/// Creates a vertical list with a uniform row height in logical pixels (fixed or reactive via
/// [`Property<Pixels>`] / [`Signal<Pixels>`]). Give the list a viewport through layout, for example
/// with `.h(px(300.0))` or `.flex_1()`. The builder runs once when a key enters the visible range
/// or its one-row buffer. Keys retained across a scroll, reorder, or row-height change keep their
/// nodes and local signals. Keep state that must survive leaving the buffer in the parent or
/// application.
pub fn uniform_list<K, E>(
    items: impl Into<ListItems<K>>,
    height: impl Into<Property<Pixels>>,
    row: impl Fn(K) -> E + 'static,
) -> VirtualList<K, impl Fn(K) -> E>
where
    K: Clone + Eq + Hash + 'static,
    E: IntoElement + 'static,
{
    VirtualList {
        scroll: None,
        range_listener: None,
        follow_tail: false,
        anchor_to_item: false,
        measured: false,
        items: items.into(),
        height: height.into(),
        row,
        style: StyleRefinement::default(),
        semantics: None,
        scroll_remainder: None,
        touch_fling: None,
        touch_fling_friction: None,
    }
    .overflow_hidden()
}

/// Creates a vertical virtual list whose rows measure their own positive heights at the
/// available width. Supply a typical height (fixed or reactive) for locating rows outside the
/// mounted window. Reflow preserves the top row and its within-row distance, subject to the
/// scroll bounds. Keyed edits retain the top visible key when it is still present.
pub fn variable_list<K, E>(
    items: impl Into<ListItems<K>>,
    estimated_height: impl Into<Property<Pixels>>,
    row: impl Fn(K) -> E + 'static,
) -> VirtualList<K, impl Fn(K) -> E>
where
    K: Clone + Eq + Hash + 'static,
    E: IntoElement + 'static,
{
    VirtualList {
        scroll: None,
        range_listener: None,
        follow_tail: false,
        anchor_to_item: true,
        items: items.into(),
        height: estimated_height.into(),
        row,
        measured: true,
        style: StyleRefinement::default(),
        semantics: None,
        scroll_remainder: None,
        touch_fling: None,
        touch_fling_friction: None,
    }
    .overflow_hidden()
}

/// A stylable virtual list declaration with an optional scroll handle.
pub struct VirtualList<K, F> {
    scroll: Option<ListScrollHandle>,
    range_listener: Option<RangeListener>,
    follow_tail: bool,
    anchor_to_item: bool,
    measured: bool,
    items: ListItems<K>,
    height: Property<Pixels>,
    row: F,
    style: StyleRefinement,
    semantics: Option<Box<crate::semantics::NodeSemantics>>,
    scroll_remainder: Option<crate::pointer::ScrollHandler>,
    touch_fling: Option<crate::style::Property<crate::TouchFlingConfig>>,
    touch_fling_friction: Option<crate::style::Property<f32>>,
}

impl<K, F> VirtualList<K, F> {
    fn semantics_mut(&mut self) -> &mut crate::semantics::NodeSemantics {
        self.semantics.get_or_insert_with(Default::default)
    }

    /// Assigns an application-defined identifier for semantic lookup and automation.
    pub fn automation_id(
        mut self,
        id: impl Into<crate::style::Property<crate::SharedString>>,
    ) -> Self {
        self.semantics_mut().automation_id = Some(id.into());
        self
    }

    /// Assigns the semantic role for the list container (defaults to `Role::List`).
    pub fn role(mut self, role: crate::semantics::Role) -> Self {
        self.semantics_mut().role = Some(role);
        self
    }

    /// Assigns the accessible label for this list container.
    pub fn label(mut self, label: impl Into<crate::style::Property<crate::SharedString>>) -> Self {
        self.semantics_mut().label = Some(label.into());
        self
    }

    /// Assigns a supplemental accessible description for this list container.
    pub fn description(
        mut self,
        description: impl Into<crate::style::Property<crate::SharedString>>,
    ) -> Self {
        self.semantics_mut().description = Some(description.into());
        self
    }

    /// Associates a [`SemanticHandle`](crate::SemanticHandle) with this list container.
    pub fn semantic_handle(mut self, handle: crate::semantics::SemanticHandle) -> Self {
        self.semantics_mut().handle = Some(handle);
        self
    }

    /// References another element in the same view as this list container's label.
    pub fn labelled_by(mut self, handle: crate::semantics::SemanticHandle) -> Self {
        self.semantics_mut().labelled_by = Some(handle);
        self
    }

    /// References another element in the same view as this list container's description.
    pub fn described_by(mut self, handle: crate::semantics::SemanticHandle) -> Self {
        self.semantics_mut().described_by = Some(handle);
        self
    }

    /// References another element in the same view controlled by this list container.
    pub fn controls(mut self, handle: crate::semantics::SemanticHandle) -> Self {
        self.semantics_mut().controls = Some(handle);
        self
    }

    /// Assigns the live-region announcement policy for this list container.
    pub fn live(
        mut self,
        region: impl Into<crate::style::Property<crate::semantics::LiveRegion>>,
    ) -> Self {
        self.semantics_mut().live = Some(region.into());
        self
    }

    /// Hides this list subtree from the semantic tree while preserving visuals and pointer input.
    pub fn exclude_semantics(mut self) -> Self {
        self.semantics_mut().exclude = true;
        self
    }

    /// Declares additional semantic action kinds supported by this list container.
    pub fn semantic_actions(
        mut self,
        actions: impl IntoIterator<Item = crate::semantics::SemanticActionKind>,
    ) -> Self {
        let existing = &mut self.semantics_mut().actions;
        for action in actions {
            if !existing.contains(&action) {
                existing.push(action);
            }
        }
        self
    }

    /// Handles semantic actions dispatched to this list container.
    pub fn on_semantic_action(
        mut self,
        handler: impl Fn(&crate::semantics::SemanticAction, &mut crate::Context<'_>) -> Result<bool>
        + 'static,
    ) -> Self {
        self.semantics_mut().on_action = Some(Box::new(handler));
        self
    }
    /// Keeps the first visible keyed row at its within-row offset when items change.
    /// Variable-height lists already use this behavior. If the key disappears, the
    /// row at its former index is aligned to the top, subject to the scroll bounds.
    pub fn anchor_to_item(mut self) -> Self {
        self.anchor_to_item = true;
        self
    }

    /// Calls the handler with the visible row indices after layout settles.
    ///
    /// Fires on first display (including an empty list), when the range changes,
    /// and when the viewport becomes visible again. State edits in the handler
    /// are processed by the next flush.
    pub fn on_visible_range_change(
        mut self,
        callback: impl FnMut(Range<usize>, &mut crate::Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.range_listener = Some(RangeListener {
            callback: Box::new(callback),
            delivered: None,
        });
        self
    }

    /// Opens the list at its end and keeps the last row in view as content grows.
    /// Scrolling away pauses following. Returning to the bottom resumes it.
    pub fn follow_tail(mut self) -> Self {
        self.follow_tail = true;
        self
    }

    /// Attaches a handle for programmatic row positioning.
    pub fn scroll_handle(mut self, handle: &ListScrollHandle) -> Self {
        self.scroll = Some(handle.clone());
        self
    }

    /// Handles excess scroll distance at the list bounds, as in [`crate::Node::on_scroll_remainder`].
    pub fn on_scroll_remainder(
        mut self,
        handler: impl Fn(
            &crate::pointer::ScrollEvent,
            &mut crate::pointer::ScrollContext<'_>,
        ) -> Result<()>
        + 'static,
    ) -> Self {
        self.scroll_remainder = Some(Box::new(handler));
        self
    }

    /// Overrides touch-fling momentum configuration for this virtual list.
    pub fn touch_fling(
        mut self,
        config: impl Into<crate::style::Property<crate::TouchFlingConfig>>,
    ) -> Self {
        self.touch_fling = Some(config.into());
        self.touch_fling_friction = None;
        self
    }

    /// Overrides the touch-fling damping constant (`1 / s`) for this virtual list.
    pub fn touch_fling_friction(
        mut self,
        friction_per_sec: impl Into<crate::style::Property<f32>>,
    ) -> Self {
        self.touch_fling_friction = Some(friction_per_sec.into());
        self
    }
}

impl<K, F> Styled for VirtualList<K, F> {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

type Reconcile = Box<dyn FnMut(&mut Instance, NodeId, &Path, &mut Attachment<'_>) -> Result<()>>;
type RangeCallback = Box<dyn FnMut(Range<usize>, &mut crate::Context<'_>) -> Result<()>>;

struct RangeListener {
    callback: RangeCallback,
    delivered: Option<Range<usize>>,
}

pub(super) struct UpdateList {
    pub(super) scroll: Option<ListScrollHandle>,
    range_listener: Option<RangeListener>,
    pub(super) dirty: Rc<Cell<bool>>,
    reconcile: Reconcile,
}

struct Viewport<K> {
    scroll: Option<ListScrollHandle>,
    // When tail following is enabled, compare user input with the previous scroll limit.
    previous_limit: Option<f64>,
    measured: Option<MeasuredWindow>,
    previous_count: usize,
    anchor_keys: Option<Vec<K>>,
    items: Rc<ListItems<K>>,
    height_prop: Property<Pixels>,
    height: Pixels,
    offset: Signal<f64>,
    keys_changed: Rc<Cell<bool>>,
    range: Range<usize>,
    rows: MountedRows<K>,
}

impl<K, F, E> IntoElement for VirtualList<K, F>
where
    K: Clone + Eq + Hash + 'static,
    F: Fn(K) -> E + 'static,
    E: IntoElement + 'static,
{
    fn into_element(self) -> crate::AnyElement {
        component(move |cx| {
            let height_prop = self.height;
            let initial_height = height_prop.read(cx.state).unwrap_or(px(0.0));
            let scroll_height = height_prop.clone();
            let watch_height = height_prop.source_id();
            let offset = cx.signal(0_f64);
            let items = Rc::new(self.items);
            let scroll_items = items.clone();
            let scroll = Some(self.scroll.unwrap_or_default());
            let wheel_handle = scroll.clone();
            let index = self
                .measured
                .then(|| Rc::new(RefCell::new(HeightIndex::default())));
            let scroll_index = index.clone();
            let mut node = element(RowLayout {
                measured: self.measured,
                height: initial_height,
                first_y: px(0.0),
                total_count: 0,
                range_start: 0,
            })
            .on_scroll(move |event, cx| {
                let height = scroll_height.read(cx.state)?;
                ensure!(
                    height.is_extent() && height.get() > 0.0,
                    "row height must be positive and finite"
                );
                let count = scroll_items.len(cx.state)?;
                let extent = scroll_index.as_ref().map_or_else(
                    || count as f64 * f64::from(height),
                    |index| index.borrow().top(count, f64::from(height)),
                );
                let limit = (extent - f64::from(event.pointer.content_size().height)).max(0.0);
                let delta = f64::from(event.delta.y);
                let used = scroll::apply_delta(cx, offset, limit, delta, wheel_handle.as_ref())?;
                cx.propagate_remaining(ScrollDelta {
                    x: event.delta.x,
                    y: px((delta - used) as f32),
                })
            });
            node.handlers
                .get_or_insert_with(Default::default)
                .scroll_remainder = self.scroll_remainder;
            *node.style() = self.style;
            node.semantics = self.semantics;
            if let Some(config) = self.touch_fling {
                node = node.touch_fling(config);
            }
            if let Some(friction) = self.touch_fling_friction {
                node = node.touch_fling_friction(friction);
            }
            let dirty = Rc::new(Cell::new(true));
            let viewport_dirty = dirty.clone();
            let keys_changed = Rc::new(Cell::new(true));
            let source_changed = keys_changed.clone();
            let source = items.signal();
            let handle = scroll.clone();
            node.watches.push(Box::new(move |cx, target, _, _, _| {
                if let Some(handle) = handle {
                    handle.attach(&viewport_dirty, offset, cx.state)?;
                }
                let scrolled = viewport_dirty.clone();
                cx.state
                    .observe(offset.id(), target, move || scrolled.set(true))?;
                if let Some(height_signal) = watch_height {
                    let height_dirty = viewport_dirty.clone();
                    cx.state
                        .observe(height_signal, target, move || height_dirty.set(true))?;
                }
                if let Some(source) = source {
                    cx.state.observe(source, target, move || {
                        source_changed.set(true);
                        viewport_dirty.set(true);
                    })?;
                }
                Ok(())
            }));
            let mut viewport = Viewport {
                scroll: scroll.clone(),
                previous_limit: self.follow_tail.then_some(0.0),
                previous_count: 0,
                anchor_keys: (self.anchor_to_item
                    && matches!(&items.0, Source::Keys(Input::Bound(_))))
                .then(Vec::new),
                measured: index.map(|index| MeasuredWindow {
                    index,
                    height: px(0.0),
                }),
                items,
                height_prop,
                height: initial_height,
                offset,
                keys_changed,
                range: 0..0,
                rows: MountedRows::default(),
            };
            node.children.0.push(Child::List(UpdateList {
                scroll,
                range_listener: self.range_listener,
                dirty,
                reconcile: Box::new(move |instance, id, path, cx| {
                    viewport.update(instance, id, path, cx, &self.row)
                }),
            }));
            node
        })
        .into_element()
    }
}

struct Window {
    offset: f64,
    limit: f64,
    range: Range<usize>,
    first_y: Pixels,
}

impl Window {
    fn resolve(
        count: usize,
        size: Size,
        visible: bool,
        distance_from_top: Option<f64>,
        estimate: f64,
        measured: Option<&HeightIndex>,
        handle: Option<&ListScrollHandle>,
    ) -> Self {
        let top = |i| measured.map_or(i as f64 * estimate, |index| index.top(i, estimate));
        let viewport = f64::from(size.height);
        let limit = (top(count) - viewport).max(0.0);
        let mut offset = distance_from_top.unwrap_or(limit).min(limit);
        let active = visible && size.width.get() > 0.0 && viewport > 0.0;
        let is_estimated = measured.is_some_and(|index| !index.covers(count));

        if count == 0 || !active {
            if let Some(handle) = handle {
                handle.stage(active.then_some(ListScrollPosition {
                    first_visible_index: 0,
                    offset_in_row_px: 0.0,
                    visible_count: 0,
                    offset_px: offset,
                    max_offset_px: limit,
                    viewport_height: size.height,
                    is_estimated,
                }));
            }
            return Self {
                offset,
                limit,
                range: 0..0,
                first_y: px(0.0),
            };
        }
        if let Some(handle) = handle {
            offset = handle
                .resolve(offset, viewport, count, limit, top)
                .clamp(0.0, limit);
        }
        let row_at = |y: f64| {
            measured.map_or_else(
                || ((y / estimate).floor() as usize).min(count),
                |index| index.row_at(y, count, estimate),
            )
        };
        let first = row_at(offset);
        let bottom = offset + viewport;
        let last = row_at(bottom);
        let end = last
            .saturating_add(usize::from(top(last) < bottom))
            .min(count);
        let range = first.saturating_sub(1)..end.saturating_add(1).min(count);
        if let Some(handle) = handle {
            let within = (offset - top(first)).max(0.0);
            handle.stage(Some(ListScrollPosition {
                first_visible_index: first,
                offset_in_row_px: within,
                visible_count: end - first,
                offset_px: offset,
                max_offset_px: limit,
                viewport_height: size.height,
                is_estimated,
            }));
            if measured.is_some() && range != (0..count) && offset > 0.0 && offset < limit {
                handle.anchor_estimated_target(first, within);
            }
        }
        let first_y = px((top(range.start) - offset) as f32);
        Self {
            offset,
            limit,
            range,
            first_y,
        }
    }
}

impl<K: Clone + Eq + Hash + 'static> Viewport<K> {
    fn relocated_row(
        &self,
        old_row: usize,
        within: f64,
        previous: &[K],
        keys: &[K],
    ) -> (usize, f64) {
        let fallback = old_row.min(keys.len().saturating_sub(1));
        let Some(key) = old_row
            .checked_sub(self.range.start)
            .and_then(|i| previous.get(i))
        else {
            return (fallback, within);
        };
        if keys.get(old_row) == Some(key) {
            return (old_row, within);
        }
        // A splice above the reading row preserves its distance from the end.
        let shifted = keys
            .len()
            .checked_sub(self.previous_count - old_row)
            .filter(|&index| keys.get(index) == Some(key));
        match shifted.or_else(|| keys.iter().position(|candidate| candidate == key)) {
            Some(index) => (index, within),
            None => (fallback, 0.0),
        }
    }

    fn update<E: IntoElement>(
        &mut self,
        instance: &mut Instance,
        id: NodeId,
        path: &Path,
        cx: &mut Attachment<'_>,
        build: &impl Fn(K) -> E,
    ) -> Result<()> {
        let body = instance.scene.body::<StyledBody<RowLayout>>(id)?;
        let prev_first_y = body.content.first_y;
        let prev_total_count = body.content.total_count;
        let prev_range_start = body.content.range_start;
        let size = body.content_size(
            instance
                .scene
                .geometry(id)
                .context("missing list geometry")?
                .metrics
                .size,
        );
        let next_height = self.height_prop.read(cx.state)?;
        ensure!(
            next_height.is_extent() && next_height.get() > 0.0,
            "row height must be positive and finite"
        );
        let prev_height = self.height;
        let height_changed = next_height != prev_height;
        let count = self.items.len(cx.state)?;
        let distance = *cx.state.read(self.offset)?;
        let at_tail = self.previous_limit.is_some_and(|limit| distance >= limit);
        let edit = match (&self.anchor_keys, &self.items.0) {
            (Some(previous), Source::Keys(keys))
                if self.keys_changed.get() && !previous.is_empty() =>
            {
                Some((previous.as_slice(), keys.read(cx.state)?.as_slice()))
            }
            _ => None,
        };
        let (distance, index) = if self.measured.is_some() {
            let (anchored, index) = self.measured_offset(
                instance,
                id,
                size,
                edit,
                count,
                distance,
                prev_height,
                next_height,
            )?;
            (anchored, Some(index))
        } else if let Some((previous, keys)) = edit
            && !at_tail
        {
            let old_h = f64::from(prev_height);
            let new_h = f64::from(next_height);
            let old_row = (distance / old_h).floor() as usize;
            let (row, within) =
                self.relocated_row(old_row, distance - old_row as f64 * old_h, previous, keys);
            let scaled_within = if height_changed {
                within * (new_h / old_h)
            } else {
                within
            };
            (row as f64 * new_h + scaled_within, None)
        } else if height_changed && !at_tail {
            (
                distance * (f64::from(next_height) / f64::from(prev_height)),
                None,
            )
        } else {
            (distance, None)
        };
        self.height = next_height;
        let Window {
            offset,
            limit,
            range,
            first_y,
        } = Window::resolve(
            count,
            size,
            instance.bodies[&id].visible,
            (!at_tail).then_some(distance),
            f64::from(self.height),
            index.as_ref(),
            self.scroll.as_ref(),
        );
        let request = self.scroll.as_ref().and_then(ListScrollHandle::pending);
        let refresh_measurements = self.measured.is_some() && self.keys_changed.get();
        let moved = prev_first_y != first_y;
        if range != self.range || self.keys_changed.get() {
            let keys = self.items.keys(cx.state, range.clone())?;
            self.rows.reconcile(instance, path, cx, &keys, build)?;
            if let Some(previous) = &mut self.anchor_keys {
                *previous = keys;
            }
            self.keys_changed.set(false);
            self.range = range;
        }
        if let (Some(measured), Some(index)) = (&mut self.measured, index) {
            *measured.index.borrow_mut() = index;
            measured.height = size.height;
        }
        self.previous_count = count;
        cx.state.set(self.offset, offset)?;
        if let Some(previous) = &mut self.previous_limit {
            *previous = limit;
        }
        let metadata_changed = prev_total_count != count || prev_range_start != self.range.start;
        if moved || refresh_measurements || height_changed {
            instance
                .scene
                .edit_layout::<StyledBody<RowLayout>>(id, |body| {
                    body.content.height = self.height;
                    body.content.first_y = first_y;
                    body.content.total_count = count;
                    body.content.range_start = self.range.start;
                })?;
        } else if metadata_changed
            && let Ok(body) = instance.scene.body_mut::<StyledBody<RowLayout>>(id)
        {
            body.content.total_count = count;
            body.content.range_start = self.range.start;
        }
        if moved || metadata_changed {
            instance.semantic_state.mark_structure_dirty();
        }
        // Retain the target through all passes that mount or remeasure destination rows.
        if let Some(handle) = &self.scroll
            && request.is_some()
            && request == handle.pending()
            && !self.range.is_empty()
            && !instance.scene.is_pending()
        {
            handle.clear();
        }
        Ok(())
    }
}

const KEYED_SLOT_BASE: usize = 1 << 30;

pub(crate) fn keyed_children_update<K, E>(
    items: ListItems<K>,
    list_offset: usize,
    build: impl Fn(K) -> E + 'static,
) -> (crate::element::Watch, UpdateList)
where
    K: Clone + Eq + Hash + 'static,
    E: IntoElement + 'static,
{
    let dirty = Rc::new(Cell::new(true));
    let source = items.signal();
    let source_dirty = dirty.clone();
    let watch: crate::element::Watch = Box::new(move |cx, target, _, _, _| {
        if let Some(source) = source {
            cx.state
                .observe(source, target, move || source_dirty.set(true))?;
        }
        Ok(())
    });
    let mut rows = MountedRows {
        slots: HashMap::new(),
        next: KEYED_SLOT_BASE,
        list_offset: Some(list_offset),
    };
    let update = UpdateList {
        scroll: None,
        range_listener: None,
        dirty,
        reconcile: Box::new(move |instance, _id, path, cx| {
            let count = items.len(cx.state)?;
            let keys = items.keys(cx.state, 0..count)?;
            rows.reconcile(instance, path, cx, &keys, &build)
        }),
    };
    (watch, update)
}

struct MountedRows<K> {
    slots: HashMap<K, usize>,
    next: usize,
    list_offset: Option<usize>,
}

impl<K> Default for MountedRows<K> {
    fn default() -> Self {
        Self {
            slots: HashMap::new(),
            next: 0,
            list_offset: None,
        }
    }
}

impl<K: Eq + Hash + Clone> MountedRows<K> {
    fn reconcile<E: IntoElement>(
        &mut self,
        instance: &mut Instance,
        path: &Path,
        cx: &mut Attachment<'_>,
        keys: &[K],
        build: &impl Fn(K) -> E,
    ) -> Result<()> {
        let wanted: HashSet<_> = keys.iter().collect();
        ensure!(wanted.len() == keys.len(), "duplicate visible list key");
        let parent = instance.nodes[path];
        let mut added = Vec::new();
        let mut child = path.clone();
        child.push(0);
        let depth = path.len();
        self.next
            .checked_add(keys.len())
            .context("list row identity exhausted")?;
        for key in keys {
            if !self.slots.contains_key(key) {
                child[depth] = self.next;
                self.next += 1;
                let end = instance.scene.children(parent)?.len();
                if let Err(error) =
                    instance.insert(parent, end, &child, build(key.clone()).into_element(), cx)
                {
                    for (key, slot) in added {
                        self.slots.remove(key);
                        child[depth] = slot;
                        instance.remove(&child, cx)?;
                    }
                    return Err(error);
                }
                self.slots.insert(key.clone(), child[depth]);
                added.push((key, child[depth]));
            }
        }
        let mut removed = false;
        for (_, slot) in self.slots.extract_if(|key, _| !wanted.contains(key)) {
            removed = true;
            child[depth] = slot;
            instance.remove(&child, cx)?;
        }
        let order: HashMap<_, _> = keys
            .iter()
            .enumerate()
            .map(|(i, k)| (self.slots[k], i))
            .collect();
        let mut structure_changed = !added.is_empty() || removed;
        if let Some(anchor_offset) = self.list_offset {
            let rank = |id: NodeId| -> usize {
                let offset = instance.bodies[&id].offset;
                if let Some(&pos) = order.get(&offset) {
                    KEYED_SLOT_BASE + pos
                } else if offset < KEYED_SLOT_BASE && offset < anchor_offset {
                    offset
                } else {
                    (2usize << 30) + offset
                }
            };
            if !instance.scene.children(parent)?.is_sorted_by_key(rank) {
                instance.scene.sort_children_by_key(parent, rank)?;
                instance.tab_order = None;
                structure_changed = true;
            }
        } else {
            let rank = |id: NodeId| order[&instance.bodies[&id].offset];
            if !instance.scene.children(parent)?.is_sorted_by_key(rank) {
                instance.scene.sort_children_by_key(parent, rank)?;
                instance.tab_order = None;
                structure_changed = true;
            }
        }
        if structure_changed {
            instance.semantic_state.mark_structure_dirty();
        }
        Ok(())
    }
}

impl Instance {
    pub(super) fn notify_list_ranges(
        &mut self,
        state: &mut Runtime<()>,
        engine: &crate::TextSystem,
        tasks: &crate::Tasks,
    ) -> Result<()> {
        let mut request = None;
        for (path, list) in &mut self.lists {
            let Some(listener) = &mut list.range_listener else {
                continue;
            };
            let range = list
                .scroll
                .as_ref()
                .and_then(ListScrollHandle::position)
                .map(ListScrollPosition::visible_range);
            if listener.delivered == range {
                continue;
            }
            listener.delivered = range.clone();
            if let Some(range) = range {
                let node = self
                    .bodies
                    .get_mut(&self.nodes[path])
                    .expect("mounted list");
                (listener.callback)(
                    range,
                    &mut crate::Context {
                        focus: Some(self.pointer.callback_focus(self.focused, &mut request)),
                        tasks,
                        state,
                        engine,
                        owned: Some(&mut node.owned),
                    },
                )?;
            }
        }
        self.apply_focus_request(request, state, engine, tasks);
        Ok(())
    }

    pub(super) fn update_lists(
        &mut self,
        cx: &mut Attachment<'_>,
        layout_changed: bool,
    ) -> Result<()> {
        // Parent updates may retire child lists; newly attached ones need their first allocation.
        let paths: Vec<_> = self
            .lists
            .iter()
            .filter(|(_, list)| layout_changed || list.dirty.get())
            .map(|(path, _)| path.clone())
            .collect();
        for path in paths {
            let Some(mut update) = self.lists.remove(&path) else {
                continue;
            };
            let node = self.nodes[&path];
            let result = if self.scene.geometry(node).is_some() {
                update.dirty.set(false);
                let result = (update.reconcile)(self, node, &path, cx);
                if result.is_err() {
                    update.dirty.set(true);
                }
                result
            } else {
                Ok(())
            };
            self.lists.insert(path, update);
            result?;
        }
        Ok(())
    }
}
