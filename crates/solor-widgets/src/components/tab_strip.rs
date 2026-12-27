//! Standalone, Chrome-inspired customizable [`TabStrip`] component.
//!
//! `TabStrip` manages ordered tabs (with optional pinned partition, close buttons,
//! add trigger, Chrome-style active tab concave wings, critically damped spring
//! reorder animations, horizontal overflow scrolling, and custom tab/icon builders).
//! It does not depend on platform windowing APIs, works across Desktop and Web, and
//! composes naturally inside [`super::TitleBar::center`] or standalone containers while
//! exposing detach and external-hover hooks for platform cross-window drag bridges.
use std::{
    cell::RefCell,
    collections::HashMap,
    rc::Rc,
    task::{Poll, Waker},
    time::Duration,
};

use anyhow::Result;
use solor::{
    AbsoluteLength, AnchorOptions, AnyElement, Context, Div, Fill, FocusHandle, IntoElement,
    Length, Overlay, OverlayAlignment, OverlayPlacement, ParentElement, Pixels, ReadContext,
    Render, Rgba, ScrollHandle, ScrollMetrics, SharedString, Signal, SignalVec, StyleRefinement,
    component, div,
    keyboard::{Key, NamedKey},
    layout::{Origin, Size},
    platform::SurfaceRect,
    pointer::PointerButton,
    px, rgb,
    semantics::{Orientation, Role},
    style::{Background, Cursor, Property, Styled},
    text,
};

use super::shared::{SelectionValue, key_context};
use crate::{
    BuiltinIcon, IntoSelectionValue, WidgetIcons,
    appearance::{
        TabStripSpec, TabStripStyle, TabStripTabPaint, UnstyledTheme, WidgetTheme,
        WidgetThemeRuntime, provide_widget_theme, resolve_widget_theme,
    },
    icon::IconContext,
    resolve_icons,
    style::ControlSize,
};

type TabStripStyleHook = Rc<dyn Fn(&mut TabStripStyle, &ReadContext<'_>) -> Result<()>>;
type TabStripDecorator = Box<dyn FnOnce(Div, &mut Context<'_>) -> Result<AnyElement>>;

const DEFAULT_MIN_TAB_WIDTH_PX: f32 = 110.0;
const DEFAULT_MAX_TAB_WIDTH_PX: f32 = 220.0;
const DEFAULT_PINNED_TAB_WIDTH_PX: f32 = 42.0;
const DEFAULT_DETACH_THRESHOLD_PX: f32 = 28.0;
const DEFAULT_HOVER_PREVIEW_DELAY_MS: u64 = 350;
const HOVER_PREVIEW_GRACE_MS: u64 = 80;
const DRAG_START_THRESHOLD_PX: f32 = 4.0;
const CHROME_WING_SIZE_PX: f32 = 8.0;
const TAB_SPRING_OMEGA: f32 = 64.0;

/// Reactive tab list source accepted by [`TabStrip::new`].
#[derive(Clone, Copy)]
pub struct TabItems(TabItemsSource);

#[derive(Clone, Copy)]
enum TabItemsSource {
    Signal(Signal<Vec<TabItem>>),
    SignalVec(SignalVec<TabItem>),
}

/// Conversion into [`TabItems`] for [`TabStrip::new`].
pub trait IntoTabItems {
    /// Converts this tab list source into a [`TabItems`] handle.
    fn into_tab_items(self) -> TabItems;
}

impl IntoTabItems for TabItems {
    fn into_tab_items(self) -> TabItems {
        self
    }
}

impl IntoTabItems for Signal<Vec<TabItem>> {
    fn into_tab_items(self) -> TabItems {
        TabItems(TabItemsSource::Signal(self))
    }
}

impl IntoTabItems for SignalVec<TabItem> {
    fn into_tab_items(self) -> TabItems {
        TabItems(TabItemsSource::SignalVec(self))
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
enum TabEntryKey {
    Id(SharedString),
    Signal(Signal<TabItem>),
}

struct TabLayoutMeta {
    id: SharedString,
    pinned: bool,
}

impl TabItemsSource {
    fn first_enabled_id(self, cx: &Context<'_>) -> Option<SharedString> {
        match self {
            Self::Signal(sig) => cx
                .read(sig)
                .ok()
                .and_then(|list| list.iter().find(|t| !t.disabled).map(|t| t.id.clone())),
            Self::SignalVec(vec) => vec.items(cx).ok().and_then(|items| {
                items.iter().find_map(|&item| {
                    let tab = cx.read(item).ok()?;
                    (!tab.disabled).then(|| tab.id.clone())
                })
            }),
        }
    }

    fn resolve_active(
        self,
        r: &ReadContext<'_>,
        candidate: Option<SharedString>,
        fallback_to_first: bool,
    ) -> Result<Option<SharedString>> {
        match self {
            Self::Signal(sig) => {
                let items = r.read(sig)?;
                if let Some(id) = candidate
                    && items.iter().any(|t| t.id == id)
                {
                    return Ok(Some(id));
                }
                if !fallback_to_first {
                    return Ok(None);
                }
                Ok(items.iter().find(|t| !t.disabled).map(|t| t.id.clone()))
            }
            Self::SignalVec(vec) => {
                let items = vec.read_items(r)?;
                let mut first_enabled = None;
                for &item in items {
                    let tab = r.read(item)?;
                    if candidate.as_ref() == Some(&tab.id) {
                        return Ok(candidate);
                    }
                    if fallback_to_first && first_enabled.is_none() && !tab.disabled {
                        first_enabled = Some(tab.id.clone());
                    }
                }
                Ok(if fallback_to_first {
                    first_enabled
                } else {
                    None
                })
            }
        }
    }

    fn read_layout_meta(self, r: &ReadContext<'_>) -> Result<Vec<TabLayoutMeta>> {
        match self {
            Self::Signal(sig) => Ok(r
                .read(sig)?
                .iter()
                .map(|t| TabLayoutMeta {
                    id: t.id.clone(),
                    pinned: t.pinned,
                })
                .collect()),
            Self::SignalVec(vec) => {
                let items = vec.read_items(r)?;
                let mut meta = Vec::with_capacity(items.len());
                for &item in items {
                    let tab = r.read(item)?;
                    meta.push(TabLayoutMeta {
                        id: tab.id.clone(),
                        pinned: tab.pinned,
                    });
                }
                Ok(meta)
            }
        }
    }

    fn read_entry_keys(self, r: &ReadContext<'_>) -> Result<Vec<TabEntryKey>> {
        match self {
            Self::Signal(sig) => Ok(r
                .read(sig)?
                .iter()
                .map(|t| TabEntryKey::Id(t.id.clone()))
                .collect()),
            Self::SignalVec(vec) => Ok(vec
                .read_items(r)?
                .iter()
                .copied()
                .map(TabEntryKey::Signal)
                .collect()),
        }
    }

    fn find_by_id_in_read(self, r: &ReadContext<'_>, id: &str) -> Result<Option<TabItem>> {
        match self {
            Self::Signal(sig) => Ok(r.read(sig)?.iter().find(|t| t.id == id).cloned()),
            Self::SignalVec(vec) => {
                for &item in vec.read_items(r)? {
                    let tab = r.read(item)?;
                    if tab.id == id {
                        return Ok(Some(tab.clone()));
                    }
                }
                Ok(None)
            }
        }
    }

    fn find_by_id(self, cx: &Context<'_>, id: &str) -> Result<Option<TabItem>> {
        match self {
            Self::Signal(sig) => Ok(cx.read(sig)?.iter().find(|t| t.id == id).cloned()),
            Self::SignalVec(vec) => {
                for &item in vec.items(cx)? {
                    let tab = cx.read(item)?;
                    if tab.id == id {
                        return Ok(Some(tab.clone()));
                    }
                }
                Ok(None)
            }
        }
    }

    fn find_by_id_with_index(
        self,
        cx: &Context<'_>,
        id: &str,
    ) -> Result<Option<(usize, TabItem, usize)>> {
        match self {
            Self::Signal(sig) => {
                let list = cx.read(sig)?;
                let len = list.len();
                Ok(list
                    .iter()
                    .enumerate()
                    .find(|(_, t)| t.id == id)
                    .map(|(idx, t)| (idx, t.clone(), len)))
            }
            Self::SignalVec(vec) => {
                let items = vec.items(cx)?;
                let len = items.len();
                for (idx, &item) in items.iter().enumerate() {
                    let tab = cx.read(item)?;
                    if tab.id == id {
                        return Ok(Some((idx, tab.clone(), len)));
                    }
                }
                Ok(None)
            }
        }
    }

    fn position_by_id(self, cx: &Context<'_>, id: &str) -> Result<Option<usize>> {
        match self {
            Self::Signal(sig) => Ok(cx.read(sig)?.iter().position(|t| t.id == id)),
            Self::SignalVec(vec) => {
                for (idx, &item) in vec.items(cx)?.iter().enumerate() {
                    if cx.read(item)?.id == id {
                        return Ok(Some(idx));
                    }
                }
                Ok(None)
            }
        }
    }

    fn enabled_ids(self, cx: &Context<'_>) -> Result<Vec<SharedString>> {
        match self {
            Self::Signal(sig) => Ok(cx
                .read(sig)?
                .iter()
                .filter(|t| !t.disabled)
                .map(|t| t.id.clone())
                .collect()),
            Self::SignalVec(vec) => {
                let mut enabled = Vec::new();
                for &item in vec.items(cx)? {
                    let tab = cx.read(item)?;
                    if !tab.disabled {
                        enabled.push(tab.id.clone());
                    }
                }
                Ok(enabled)
            }
        }
    }

    fn move_tab(self, from_idx: usize, to_idx: usize, cx: &mut Context<'_>) -> Result<()> {
        match self {
            Self::Signal(sig) => cx.update_in_place(sig, |list| {
                if from_idx < list.len() && to_idx < list.len() {
                    let moved = list.remove(from_idx);
                    list.insert(to_idx, moved);
                }
            }),
            Self::SignalVec(vec) => {
                let len = vec.items(cx)?.len();
                if from_idx < len && to_idx < len {
                    vec.move_item(from_idx, to_idx, cx)?;
                }
                Ok(())
            }
        }
    }
}

/// Data model for a single item inside [`TabStrip`].
#[derive(Clone, Debug, PartialEq)]
pub struct TabItem {
    /// Stable unique identifier used for selection and keyed child reconciliation.
    pub id: SharedString,
    /// Display title rendered in the default tab body.
    pub title: SharedString,
    /// Optional secondary text (such as a URL host or file path) shown in hover preview cards.
    pub subtitle: Option<SharedString>,
    /// Optional accent dot/tint color shown by the default icon slot.
    pub accent: Option<Rgba>,
    /// Optional hover tooltip text.
    pub tooltip: Option<SharedString>,
    /// Whether this tab allows user closing when not pinned (default: `true`).
    pub closable: bool,
    /// Whether this tab belongs to the leading pinned partition (default: `false`).
    pub pinned: bool,
    /// Optional dirty indicator flag exposed to renderers (default: `false`).
    pub dirty: bool,
    /// Disables selection and dragging when `true` (default: `false`).
    pub disabled: bool,
}

impl TabItem {
    /// Creates an enabled, closable, unpinned [`TabItem`].
    pub fn new(id: impl Into<SharedString>, title: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            subtitle: None,
            accent: None,
            tooltip: None,
            closable: true,
            pinned: false,
            dirty: false,
            disabled: false,
        }
    }

    /// Sets optional secondary metadata (such as a domain or path) displayed in hover preview cards.
    pub fn subtitle(mut self, subtitle: impl Into<SharedString>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    /// Sets an optional accent color rendered when no custom icon builder is supplied.
    pub fn accent(mut self, color: Rgba) -> Self {
        self.accent = Some(color);
        self
    }

    /// Sets tooltip text displayed on hover.
    pub fn tooltip(mut self, tooltip: impl Into<SharedString>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    /// Controls whether the tab displays a close control (unless pinned).
    pub fn closable(mut self, closable: bool) -> Self {
        self.closable = closable;
        self
    }

    /// Places the tab in the leading compact pinned partition.
    pub fn pinned(mut self, pinned: bool) -> Self {
        self.pinned = pinned;
        self
    }

    /// Marks whether the tab represents unsaved/dirty state.
    pub fn dirty(mut self, dirty: bool) -> Self {
        self.dirty = dirty;
        self
    }

    /// Disables pointer and keyboard activation for this tab.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

/// Visibility rule for per-tab close buttons on closable unpinned tabs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TabStripClosePolicy {
    /// Always display the close button on closable unpinned tabs.
    Always,
    /// Show the close button when the tab is hovered or selected (default).
    #[default]
    HoverOrSelected,
    /// Hide per-tab close buttons (middle-click / external actions may still close tabs).
    Never,
}

/// Reactive state passed to [`TabStrip::render_icon`] and [`TabStrip::render_tab`].
#[derive(Clone)]
pub struct TabStripRenderState {
    /// Whether this tab is currently active/selected.
    pub selected: Signal<bool>,
    /// Whether the pointer is hovering this tab.
    pub hovered: Signal<bool>,
    /// Whether primary pointer press is held on this tab.
    pub pressed: Signal<bool>,
    /// Whether this tab is actively being dragged inside the strip.
    pub dragging: Signal<bool>,
    /// Current 0-based order index of this tab inside the strip.
    pub index: Signal<usize>,
    /// Current laid-out width of this tab.
    pub width: Signal<Pixels>,
}

/// Payload emitted when a dragged tab crosses [`TabStrip::detach_threshold`] vertically.
#[derive(Clone, Debug, PartialEq)]
pub struct TabDetachRequest {
    /// Tab snapshot at the moment detachment was requested.
    pub item: TabItem,
    /// Current index of the tab inside this strip.
    pub index: usize,
    /// Laid-out tab width in logical pixels.
    pub tab_width: Pixels,
    /// Laid-out tab height in logical pixels.
    pub tab_height: Pixels,
    /// Pointer coordinates relative to the strip scrollport origin.
    pub pointer_in_strip: Origin,
    /// Pointer coordinates relative to the hosting view origin.
    pub pointer_in_view: Origin,
    /// Grab offset relative to the top-left corner of the dragged tab.
    pub hotspot: Origin,
    /// `true` when this tab is currently the only item in the strip.
    pub is_last_tab: bool,
}

/// Result returned by [`TabStrip::on_detach_drag`] indicating who owns the ongoing drag.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TabDetachOutcome {
    /// External handler took over the drag (e.g. started a native OS window/system drag).
    Taken,
    /// Keep the drag confined inside this local [`TabStrip`].
    KeepLocal,
}

/// External drag preview parameters reserving an insertion gap inside [`TabStrip`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TabExternalHover {
    /// Horizontal pointer coordinate relative to the strip track origin (including scroll offset).
    pub local_x: Pixels,
    /// Width of the gap to reserve; falls back to the strip's computed tab width when `None`.
    pub tab_width: Option<Pixels>,
    /// Whether the hovered dragged tab belongs in the pinned partition.
    pub pinned: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct TabLayoutSlot {
    id: SharedString,
    x: Pixels,
    width: Pixels,
    index: usize,
    pinned: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct TabStripLayoutState {
    slots: Vec<TabLayoutSlot>,
    total_width: Pixels,
    add_button_x: Pixels,
    regular_width: Pixels,
    pinned_width: Pixels,
    pinned_count: usize,
    track_pad_left: Pixels,
    tab_gap: Pixels,
    external_gap: Option<(Pixels, Pixels)>,
    viewport_measured: bool,
}

impl Default for TabStripLayoutState {
    fn default() -> Self {
        Self {
            slots: Vec::new(),
            total_width: px(0.0),
            add_button_x: px(0.0),
            regular_width: px(DEFAULT_MAX_TAB_WIDTH_PX),
            pinned_width: px(DEFAULT_PINNED_TAB_WIDTH_PX),
            pinned_count: 0,
            track_pad_left: px(8.0),
            tab_gap: px(1.0),
            external_gap: None,
            viewport_measured: false,
        }
    }
}

#[derive(Clone)]
struct LayoutInputs {
    track_pad_left: Pixels,
    track_pad_right: Pixels,
    tab_gap: Pixels,
    pinned_tab_width: Pixels,
    min_tab_width: Pixels,
    max_tab_width: Pixels,
    has_add_button: bool,
    add_button_width: Pixels,
    root_gap: Pixels,
}

fn compute_tab_layout(
    items: &[TabLayoutMeta],
    viewport_width: Option<Pixels>,
    inputs: &LayoutInputs,
    external_hover: Option<TabExternalHover>,
) -> TabStripLayoutState {
    let pinned_count = items.iter().filter(|t| t.pinned).count();
    let regular_count = items.len().saturating_sub(pinned_count);

    let ext_pinned = external_hover.is_some_and(|h| h.pinned);
    let ext_regular = external_hover.is_some() && !ext_pinned;

    let min_w = inputs.min_tab_width.get().max(1.0);
    let max_w = inputs.max_tab_width.get().max(min_w);
    let pinned_w = inputs.pinned_tab_width.get().max(1.0);
    let gap = inputs.tab_gap.get().max(0.0);
    let pad_l = inputs.track_pad_left.get().max(0.0);
    let pad_r = inputs.track_pad_right.get().max(0.0);
    let add_reserve = if inputs.has_add_button {
        inputs.add_button_width.get().max(0.0) + inputs.root_gap.get().max(0.0)
    } else {
        0.0
    };

    let gap_count = items.len().saturating_sub(1) + usize::from(external_hover.is_some());
    let pinned_reserve = pinned_count as f32 * pinned_w
        + if ext_pinned {
            external_hover
                .and_then(|h| h.tab_width.map(Pixels::get))
                .unwrap_or(pinned_w)
                .max(1.0)
        } else {
            0.0
        };
    let effective_regular = regular_count + usize::from(ext_regular);

    let regular_w = match viewport_width {
        Some(vp) if vp.get() > 0.0 => {
            if effective_regular == 0 {
                max_w
            } else {
                let avail = (vp.get()
                    - pad_l
                    - pad_r
                    - add_reserve
                    - pinned_reserve
                    - gap_count as f32 * gap)
                    .max(0.0);
                (avail / effective_regular as f32).clamp(min_w, max_w)
            }
        }
        _ => max_w,
    };

    let insert_gap_idx = external_hover.map(|ext| {
        insertion_index_for_local_x_in_bounds(
            ext.local_x.get(),
            items.len(),
            pinned_count,
            pad_l,
            gap,
            pinned_w,
            regular_w,
            ext.pinned,
        )
    });
    let gap_slot_w = external_hover
        .map(|ext| {
            ext.tab_width
                .map_or(if ext.pinned { pinned_w } else { regular_w }, Pixels::get)
                .max(1.0)
        })
        .unwrap_or(0.0);

    let mut slots = Vec::with_capacity(items.len());
    let mut external_gap = None;
    let mut cursor_x = pad_l;
    let mut had_any = false;

    for idx in 0..=items.len() {
        if insert_gap_idx == Some(idx) {
            if had_any {
                cursor_x += gap;
            }
            external_gap = Some((px(cursor_x), px(gap_slot_w)));
            cursor_x += gap_slot_w;
            had_any = true;
        }
        if let Some(item) = items.get(idx) {
            if had_any {
                cursor_x += gap;
            }
            let w = if item.pinned { pinned_w } else { regular_w };
            slots.push(TabLayoutSlot {
                id: item.id.clone(),
                x: px(cursor_x),
                width: px(w),
                index: idx,
                pinned: item.pinned,
            });
            cursor_x += w;
            had_any = true;
        }
    }

    let end_tabs_x = if items.is_empty() && external_hover.is_none() {
        pad_l
    } else {
        cursor_x + pad_r
    };
    let add_button_x = if items.is_empty() && external_hover.is_none() {
        pad_l
    } else {
        cursor_x + inputs.root_gap.get().max(0.0)
    };
    let total_width = if inputs.has_add_button {
        (add_button_x + inputs.add_button_width.get().max(0.0) + pad_r).max(end_tabs_x)
    } else {
        end_tabs_x
    };

    TabStripLayoutState {
        slots,
        total_width: px(total_width),
        add_button_x: px(add_button_x),
        regular_width: px(regular_w),
        pinned_width: px(pinned_w),
        pinned_count,
        track_pad_left: px(pad_l),
        tab_gap: px(gap),
        external_gap,
        viewport_measured: viewport_width.is_some_and(|w| w.get() > 0.0),
    }
}

#[allow(clippy::too_many_arguments)]
fn insertion_index_for_local_x_in_bounds(
    local_x: f32,
    total_len: usize,
    pinned_count: usize,
    pad_l: f32,
    gap: f32,
    pinned_w: f32,
    regular_w: f32,
    pinned: bool,
) -> usize {
    if pinned {
        if pinned_count == 0 {
            return 0;
        }
        let stride = (pinned_w + gap).max(1.0);
        let slot = ((local_x - pad_l + stride * 0.5) / stride).floor() as isize;
        slot.clamp(0, pinned_count as isize) as usize
    } else {
        let regular_count = total_len.saturating_sub(pinned_count);
        if regular_count == 0 {
            return pinned_count;
        }
        let regular_start = pad_l
            + if pinned_count > 0 {
                pinned_count as f32 * (pinned_w + gap)
            } else {
                0.0
            };
        let stride = (regular_w + gap).max(1.0);
        let slot = ((local_x - regular_start + stride * 0.5) / stride).floor() as isize;
        pinned_count + slot.clamp(0, regular_count as isize) as usize
    }
}

fn reorder_target_index(drag_center_x: f32, layout: &TabStripLayoutState, pinned: bool) -> usize {
    let (start, end, part_start_x, tab_w) = if pinned {
        (
            0,
            layout.pinned_count,
            layout.track_pad_left.get(),
            layout.pinned_width.get(),
        )
    } else {
        let regular_start = layout.track_pad_left.get()
            + if layout.pinned_count > 0 {
                layout.pinned_count as f32 * (layout.pinned_width.get() + layout.tab_gap.get())
            } else {
                0.0
            };
        (
            layout.pinned_count,
            layout.slots.len(),
            regular_start,
            layout.regular_width.get(),
        )
    };
    let count = end.saturating_sub(start);
    if count <= 1 {
        return start;
    }
    let stride = (tab_w + layout.tab_gap.get()).max(1.0);
    let slot = ((drag_center_x - part_start_x) / stride).floor() as isize;
    start + slot.clamp(0, count.saturating_sub(1) as isize) as usize
}

fn partition_x_bounds(layout: &TabStripLayoutState, tab_width: f32, pinned: bool) -> (f32, f32) {
    let pad_l = layout.track_pad_left.get();
    let gap = layout.tab_gap.get();
    if pinned {
        let min_x = pad_l;
        let max_x = if layout.pinned_count > 1 {
            pad_l + (layout.pinned_count - 1) as f32 * (layout.pinned_width.get() + gap)
        } else {
            pad_l
        };
        (min_x, max_x.max(min_x))
    } else {
        let regular_start = pad_l
            + if layout.pinned_count > 0 {
                layout.pinned_count as f32 * (layout.pinned_width.get() + gap)
            } else {
                0.0
            };
        let regular_count = layout.slots.len().saturating_sub(layout.pinned_count);
        let max_x = if regular_count > 1 {
            regular_start + (regular_count - 1) as f32 * (tab_width + gap)
        } else {
            regular_start
        };
        (regular_start, max_x.max(regular_start))
    }
}

#[derive(Clone, Copy, Debug)]
struct SpringSlot {
    current: f32,
    velocity: f32,
    target: f32,
}

impl SpringSlot {
    fn settled(target: f32) -> Self {
        Self {
            current: target,
            velocity: 0.0,
            target,
        }
    }

    fn step(&mut self, dt: f32) -> bool {
        let displacement = self.current - self.target;
        let spring = self.velocity + TAB_SPRING_OMEGA * displacement;
        let decay = (-TAB_SPRING_OMEGA * dt).exp();
        self.current = self.target + (displacement + spring * dt) * decay;
        self.velocity = (self.velocity - TAB_SPRING_OMEGA * spring * dt) * decay;

        if (self.target - self.current).abs() < 0.18 && self.velocity.abs() < 20.0 {
            self.current = self.target;
            self.velocity = 0.0;
            false
        } else {
            true
        }
    }
}

#[derive(Default)]
struct TabStripBridge {
    external_hover: Option<TabExternalHover>,
    dirty: bool,
    waker: Option<Waker>,
    strip_bounds: Option<SurfaceRect>,
    scroll_handle: Option<ScrollHandle>,
    layout: TabStripLayoutState,
}

/// Imperative bridge handle for driving or querying a mounted [`TabStrip`].
///
/// Hosts and cross-window drag controllers use this handle outside UI component
/// callbacks to inspect the strip's view-local bounds, map external pointer
/// coordinates into insertion indices, drive hover-gap previews, and scroll
/// overflowing strips.
#[derive(Clone, Default)]
pub struct TabStripHandle(Rc<RefCell<TabStripBridge>>);

impl std::fmt::Debug for TabStripHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TabStripHandle").finish_non_exhaustive()
    }
}

impl TabStripHandle {
    /// Creates an unbound [`TabStripHandle`]. Attach it via [`TabStrip::handle`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets or clears an external hover-gap preview in track-local coordinates.
    pub fn set_external_hover(&self, hover: Option<TabExternalHover>) {
        let mut guard = self.0.borrow_mut();
        if guard.external_hover != hover {
            guard.external_hover = hover;
            guard.dirty = true;
            if let Some(waker) = guard.waker.take() {
                waker.wake();
            }
        }
    }

    /// Maps a view-local horizontal coordinate (plus live scroll offset) to an external hover preview.
    pub fn set_external_hover_view_x(
        &self,
        view_x: Option<Pixels>,
        tab_width: Option<Pixels>,
        pinned: bool,
    ) {
        let hover = view_x.and_then(|vx| {
            let guard = self.0.borrow();
            let bounds = guard.strip_bounds?;
            let scroll_x = guard
                .scroll_handle
                .as_ref()
                .and_then(ScrollHandle::metrics)
                .map_or(0.0, |m| m.offset.x.get());
            Some(TabExternalHover {
                local_x: px(vx.get() - bounds.origin.x.get() + scroll_x),
                tab_width,
                pinned,
            })
        });
        self.set_external_hover(hover);
    }

    /// Returns the latest laid-out scrollport bounds in view-local logical pixels.
    pub fn strip_bounds(&self) -> Option<SurfaceRect> {
        self.0.borrow().strip_bounds
    }

    /// Returns `true` when `point` lies inside the strip bounds expanded vertically by `vertical_hysteresis`.
    pub fn contains_view_point(&self, point: Origin, vertical_hysteresis: Pixels) -> bool {
        let Some(bounds) = self.strip_bounds() else {
            return false;
        };
        let hyst = vertical_hysteresis.get().max(0.0);
        point.x >= bounds.origin.x
            && point.x <= bounds.origin.x + bounds.size.width
            && point.y.get() >= bounds.origin.y.get() - hyst
            && point.y.get() <= bounds.origin.y.get() + bounds.size.height.get() + hyst
    }

    /// Resolves the target insertion index (`0..=len`) for a view-local horizontal coordinate.
    pub fn insertion_index_for_view_x(&self, view_x: Pixels, pinned: bool) -> Option<usize> {
        let guard = self.0.borrow();
        let bounds = guard.strip_bounds?;
        let scroll_x = guard
            .scroll_handle
            .as_ref()
            .and_then(ScrollHandle::metrics)
            .map_or(0.0, |m| m.offset.x.get());
        let local_x = view_x.get() - bounds.origin.x.get() + scroll_x;
        let layout = &guard.layout;
        Some(insertion_index_for_local_x_in_bounds(
            local_x,
            layout.slots.len(),
            layout.pinned_count,
            layout.track_pad_left.get(),
            layout.tab_gap.get(),
            layout.pinned_width.get(),
            layout.regular_width.get(),
            pinned,
        ))
    }

    /// Requests horizontal scrolling to reveal the tab matching `id`.
    pub fn scroll_to_tab(&self, id: &str) -> Result<()> {
        let (handle, rect) = {
            let guard = self.0.borrow();
            let slot = guard.layout.slots.iter().find(|s| s.id == id).cloned();
            (guard.scroll_handle.clone(), slot)
        };
        if let (Some(scroll), Some(slot)) = (handle, rect) {
            scroll.scroll_to_reveal(
                Origin {
                    x: slot.x,
                    y: px(0.0),
                },
                Size {
                    width: slot.width,
                    height: px(1.0),
                },
            )?;
        }
        Ok(())
    }
}

#[derive(Clone)]
struct TabStripStyleResolver {
    runtime: Option<WidgetThemeRuntime>,
    variant: Option<String>,
    size: ControlSize,
    style_hook: Option<TabStripStyleHook>,
}

impl TabStripStyleResolver {
    fn resolve(&self, r: &ReadContext<'_>) -> Result<TabStripStyle> {
        let spec = TabStripSpec {
            variant: self.variant.as_deref(),
            size: self.size,
        };
        let mut style = match self.runtime {
            Some(rt) => r.read(rt.state_signal())?.theme.tab_strip_style(spec),
            None => UnstyledTheme.tab_strip_style(spec),
        };
        if let Some(hook) = &self.style_hook {
            hook(&mut style, r)?;
        }
        Ok(style)
    }
}

struct SpringManager {
    spring_animations: bool,
    springs: HashMap<SharedString, SpringSlot>,
    offsets: HashMap<SharedString, Signal<Pixels>>,
    last_targets: HashMap<SharedString, f32>,
    viewport_was_measured: bool,
    dragging_id: Option<SharedString>,
    pending_sync: bool,
    waker: Option<Waker>,
    last_frame: Option<Duration>,
}

impl SpringManager {
    fn new(spring_animations: bool) -> Self {
        Self {
            spring_animations,
            springs: HashMap::new(),
            offsets: HashMap::new(),
            last_targets: HashMap::new(),
            viewport_was_measured: false,
            dragging_id: None,
            pending_sync: false,
            waker: None,
            last_frame: None,
        }
    }

    fn ensure_offset(&mut self, id: &SharedString, cx: &mut Context<'_>) -> Signal<Pixels> {
        if let Some(&sig) = self.offsets.get(id) {
            return sig;
        }
        let sig = cx.signal(px(0.0));
        self.offsets.insert(id.clone(), sig);
        sig
    }

    fn on_layout_change(&mut self, layout: &TabStripLayoutState) {
        let should_snap = !self.spring_animations || !self.viewport_was_measured;
        if layout.viewport_measured {
            self.viewport_was_measured = true;
        }

        let live_ids: std::collections::HashSet<&SharedString> =
            layout.slots.iter().map(|s| &s.id).collect();
        self.springs.retain(|k, _| live_ids.contains(k));
        self.offsets.retain(|k, _| live_ids.contains(k));
        self.last_targets.retain(|k, _| live_ids.contains(k));

        let mut needs_anim = false;
        for slot in &layout.slots {
            let target = slot.x.get();
            let prev_target = self.last_targets.insert(slot.id.clone(), target);
            let is_dragged = self.dragging_id.as_ref() == Some(&slot.id);
            let entry = self
                .springs
                .entry(slot.id.clone())
                .or_insert_with(|| SpringSlot::settled(target));

            if should_snap || is_dragged || prev_target.is_none() {
                *entry = SpringSlot::settled(target);
            } else if (entry.target - target).abs() > 0.05 {
                entry.target = target;
                needs_anim = true;
            }
        }

        if needs_anim {
            self.last_frame = None;
            self.pending_sync = true;
            if let Some(waker) = self.waker.take() {
                waker.wake();
            }
        }
    }
}

#[derive(Clone)]
struct DragSession {
    id: SharedString,
    pinned: bool,
    start_view: Origin,
    hotspot: Origin,
    tab_width: Pixels,
    tab_height: Pixels,
    active_drag: bool,
}

type TabIdCallback = Rc<dyn Fn(&SharedString, &mut Context<'_>) -> Result<()>>;
type TabReorderCallback = Rc<dyn Fn(usize, usize, &mut Context<'_>) -> Result<()>>;
type TabAddCallback = Rc<dyn Fn(&mut Context<'_>) -> Result<()>>;
type TabDetachCallback = Rc<dyn Fn(TabDetachRequest, &mut Context<'_>) -> Result<TabDetachOutcome>>;

#[derive(Clone)]
struct TabStripCallbacks {
    on_select: Option<TabIdCallback>,
    on_close: Option<TabIdCallback>,
    on_reorder: Option<TabReorderCallback>,
    on_add: Option<TabAddCallback>,
    on_detach_drag: Option<TabDetachCallback>,
}

type IconBuilder = Rc<dyn Fn(&TabItem, &TabStripRenderState, &mut Context<'_>) -> AnyElement>;
type TabBuilder = Rc<dyn Fn(&TabItem, &TabStripRenderState, &mut Context<'_>) -> AnyElement>;
type TabPreviewRenderer = Rc<dyn Fn(&TabItem, &mut Context<'_>) -> AnyElement>;

#[derive(Default)]
struct HoverPreviewState {
    hovered_tab: Option<SharedString>,
    shown_tab: Option<SharedString>,
    generation: u64,
}

fn cubic_bezier(p0: [f32; 2], p1: [f32; 2], p2: [f32; 2], p3: [f32; 2], t: f32) -> Origin {
    let u = 1.0 - t;
    let b0 = u * u * u;
    let b1 = 3.0 * u * u * t;
    let b2 = 3.0 * u * t * t;
    let b3 = t * t * t;
    Origin {
        x: px(b0 * p0[0] + b1 * p1[0] + b2 * p2[0] + b3 * p3[0]),
        y: px(b0 * p0[1] + b1 * p1[1] + b2 * p2[1] + b3 * p3[1]),
    }
}

fn chrome_wing_element(
    left_side: bool,
    selected: Signal<bool>,
    fill_sig: Signal<Fill>,
) -> impl IntoElement {
    let mut container = div()
        .absolute()
        .bottom(px(0.0))
        .w(px(CHROME_WING_SIZE_PX))
        .h(px(CHROME_WING_SIZE_PX));
    if left_side {
        container = container.left(px(-CHROME_WING_SIZE_PX));
    } else {
        container = container.right(px(-CHROME_WING_SIZE_PX));
    }

    container.child_when(selected, move || {
        div().w_full().h_full().paint(move |paint_cx| {
            let w = paint_cx.size.width.get();
            let h = paint_cx.size.height.get();
            if w <= 0.0 || h <= 0.0 {
                return Ok(());
            }
            let fill = paint_cx.read(fill_sig)?.clone();
            let steps = 10_usize;
            let mut pts = Vec::with_capacity(steps + 2);
            if left_side {
                for step in 0..=steps {
                    let t = step as f32 / steps as f32;
                    pts.push(cubic_bezier(
                        [w, 0.0],
                        [w, h * 0.58],
                        [w * 0.42, h],
                        [0.0, h],
                        t,
                    ));
                }
                pts.push(Origin { x: px(w), y: px(h) });
            } else {
                for step in 0..=steps {
                    let t = step as f32 / steps as f32;
                    pts.push(cubic_bezier(
                        [0.0, 0.0],
                        [0.0, h * 0.58],
                        [w * 0.58, h],
                        [w, h],
                        t,
                    ));
                }
                pts.push(Origin {
                    x: px(0.0),
                    y: px(h),
                });
            }
            paint_cx.fill_polygon(pts, fill)
        })
    })
}

/// Independent, Chrome-inspired customizable tab strip component.
///
/// Works on all targets including Web without depending on window handles,
/// and supports drag-reordering, pinned tabs, spring layout animations, custom
/// tab/icon builders, horizontal overflow scrolling, and optional desktop
/// detach / external hover hooks.
pub struct TabStrip {
    tabs: TabItemsSource,
    active: Option<SelectionValue>,
    handle: Option<TabStripHandle>,
    leading: Option<AnyElement>,
    trailing: Option<AnyElement>,
    callbacks: TabStripCallbacks,
    render_icon: Option<IconBuilder>,
    render_tab: Option<TabBuilder>,
    hover_preview: bool,
    hover_preview_delay: Duration,
    render_preview: Option<TabPreviewRenderer>,
    reorderable: bool,
    middle_click_close: bool,
    close_policy: TabStripClosePolicy,
    chrome_wings: Option<bool>,
    min_tab_width: Pixels,
    max_tab_width: Pixels,
    pinned_tab_width: Pixels,
    detach_threshold: Pixels,
    spring_animations: bool,
    accessible_label: Option<SharedString>,
    icons: WidgetIcons,
    theme: Option<WidgetThemeRuntime>,
    variant: Option<String>,
    size: ControlSize,
    user_style: StyleRefinement,
    style_hook: Option<TabStripStyleHook>,
    decorator: Option<TabStripDecorator>,
}

impl TabStrip {
    /// Creates a [`TabStrip`] bound to a reactive list of [`TabItem`] entries
    /// (`Signal<Vec<TabItem>>` or `SignalVec<TabItem>`).
    pub fn new(tabs: impl IntoTabItems) -> Self {
        Self {
            tabs: tabs.into_tab_items().0,
            active: None,
            handle: None,
            leading: None,
            trailing: None,
            callbacks: TabStripCallbacks {
                on_select: None,
                on_close: None,
                on_reorder: None,
                on_add: None,
                on_detach_drag: None,
            },
            render_icon: None,
            render_tab: None,
            hover_preview: false,
            hover_preview_delay: Duration::from_millis(DEFAULT_HOVER_PREVIEW_DELAY_MS),
            render_preview: None,
            reorderable: true,
            middle_click_close: true,
            close_policy: TabStripClosePolicy::HoverOrSelected,
            chrome_wings: None,
            min_tab_width: px(DEFAULT_MIN_TAB_WIDTH_PX),
            max_tab_width: px(DEFAULT_MAX_TAB_WIDTH_PX),
            pinned_tab_width: px(DEFAULT_PINNED_TAB_WIDTH_PX),
            detach_threshold: px(DEFAULT_DETACH_THRESHOLD_PX),
            spring_animations: true,
            accessible_label: None,
            icons: WidgetIcons::default(),
            theme: None,
            variant: None,
            size: ControlSize::Md,
            user_style: StyleRefinement::default(),
            style_hook: None,
            decorator: None,
        }
    }

    /// Controls the active tab identifier reactively (`SharedString`, `Signal<Option<SharedString>>`, etc.).
    ///
    /// When the bound source evaluates to `None` (or an id not present in `tabs`), no tab is
    /// selected so every tab remains inactive and eligible for hover previews. Omit `.active(...)`
    /// for uncontrolled mode, which defaults to the first enabled tab.
    pub fn active(mut self, selected: impl IntoSelectionValue) -> Self {
        self.active = Some(selected.into_selection_value());
        self
    }

    /// Invoked when the user selects a tab via pointer press or keyboard navigation.
    pub fn on_select(
        mut self,
        callback: impl Fn(&SharedString, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.callbacks.on_select = Some(Rc::new(callback));
        self
    }

    /// Invoked when the user clicks a tab's close button or middle-clicks a closable tab.
    pub fn on_close(
        mut self,
        callback: impl Fn(&SharedString, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.callbacks.on_close = Some(Rc::new(callback));
        self
    }

    /// Invoked when local pointer dragging moves a tab from `from_index` to `to_index`.
    ///
    /// If omitted, [`TabStrip`] mutates the provided `tabs` signal directly.
    pub fn on_reorder(
        mut self,
        callback: impl Fn(usize, usize, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.callbacks.on_reorder = Some(Rc::new(callback));
        self
    }

    /// Displays a trailing `+` button right after the last tab and invokes `callback` on activation.
    pub fn on_add(mut self, callback: impl Fn(&mut Context<'_>) -> Result<()> + 'static) -> Self {
        self.callbacks.on_add = Some(Rc::new(callback));
        self
    }

    /// Invoked when dragging a tab vertically outside the strip beyond [`Self::detach_threshold`].
    ///
    /// Returning [`TabDetachOutcome::Taken`] ends the local drag so the host can run a system drag.
    pub fn on_detach_drag(
        mut self,
        callback: impl Fn(TabDetachRequest, &mut Context<'_>) -> Result<TabDetachOutcome> + 'static,
    ) -> Self {
        self.callbacks.on_detach_drag = Some(Rc::new(callback));
        self
    }

    /// Binds a [`TabStripHandle`] for external hover previews, bounds queries, and scrolling.
    pub fn handle(mut self, handle: &TabStripHandle) -> Self {
        self.handle = Some(handle.clone());
        self
    }

    /// Places a leading slot element before the scrollable tab track.
    pub fn leading(mut self, child: impl IntoElement) -> Self {
        self.leading = Some(child.into_element());
        self
    }

    /// Places a trailing slot element after the scrollable tab track and add button.
    pub fn trailing(mut self, child: impl IntoElement) -> Self {
        self.trailing = Some(child.into_element());
        self
    }

    /// Replaces the default tab icon renderer while preserving default layout, label, and close button.
    pub fn render_icon<E: IntoElement>(
        mut self,
        builder: impl Fn(&TabItem, &TabStripRenderState, &mut Context<'_>) -> E + 'static,
    ) -> Self {
        self.render_icon = Some(Rc::new(move |item, state, cx| {
            builder(item, state, cx).into_element()
        }));
        self
    }

    /// Replaces each tab's inner body entirely while [`TabStrip`] retains positioning, drag, and semantics.
    pub fn render_tab<E: IntoElement>(
        mut self,
        builder: impl Fn(&TabItem, &TabStripRenderState, &mut Context<'_>) -> E + 'static,
    ) -> Self {
        self.render_tab = Some(Rc::new(move |item, state, cx| {
            builder(item, state, cx).into_element()
        }));
        self
    }

    /// Enables or disables local pointer drag-reordering (default: `true`).
    pub fn reorderable(mut self, enabled: bool) -> Self {
        self.reorderable = enabled;
        self
    }

    /// Enables or disables closing closable tabs with middle mouse click (default: `true`).
    pub fn middle_click_close(mut self, enabled: bool) -> Self {
        self.middle_click_close = enabled;
        self
    }

    /// Sets when per-tab close buttons are displayed (default: [`TabStripClosePolicy::HoverOrSelected`]).
    pub fn close_policy(mut self, policy: TabStripClosePolicy) -> Self {
        self.close_policy = policy;
        self
    }

    /// Explicitly enables or disables Chrome-style concave bottom wings on the active tab.
    pub fn chrome_wings(mut self, enabled: bool) -> Self {
        self.chrome_wings = Some(enabled);
        self
    }

    /// Sets minimum compressed width for regular tabs before horizontal scrolling activates (default: `110px`).
    pub fn min_tab_width(mut self, width: Pixels) -> Self {
        self.min_tab_width = width.max(px(1.0));
        self
    }

    /// Sets maximum resting width for regular tabs when space permits (default: `220px`).
    pub fn max_tab_width(mut self, width: Pixels) -> Self {
        self.max_tab_width = width.max(px(1.0));
        self
    }

    /// Sets fixed width for pinned tabs (default: `42px`).
    pub fn pinned_tab_width(mut self, width: Pixels) -> Self {
        self.pinned_tab_width = width.max(px(1.0));
        self
    }

    /// Sets vertical pointer travel outside the strip before invoking [`Self::on_detach_drag`] (default: `28px`).
    pub fn detach_threshold(mut self, distance: Pixels) -> Self {
        self.detach_threshold = distance.max(px(0.0));
        self
    }

    /// Enables or disables critically damped spring layout transitions when tab targets shift (default: `true`).
    pub fn spring_animations(mut self, enabled: bool) -> Self {
        self.spring_animations = enabled;
        self
    }

    /// Enables or disables Chrome-style hover preview cards on inactive tabs (default: `false`).
    pub fn hover_preview(mut self, enabled: bool) -> Self {
        self.hover_preview = enabled;
        self
    }

    /// Sets how long the pointer must dwell on an inactive tab before opening a preview card (default: `350ms`).
    ///
    /// While a preview card is already open, moving to another inactive tab switches immediately without waiting.
    pub fn hover_preview_delay(mut self, delay: Duration) -> Self {
        self.hover_preview_delay = delay;
        self
    }

    /// Supplies a custom floating hover preview builder and enables [`Self::hover_preview`].
    pub fn render_preview<E: IntoElement + 'static>(
        mut self,
        renderer: impl Fn(&TabItem, &mut Context<'_>) -> E + 'static,
    ) -> Self {
        self.hover_preview = true;
        self.render_preview = Some(Rc::new(move |item, cx| renderer(item, cx).into_element()));
        self
    }

    /// Sets the accessible label on the outer `TabList` semantic container.
    pub fn accessible_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }

    /// Overrides the close and add icons used by this [`TabStrip`].
    pub fn icons(mut self, icons: WidgetIcons) -> Self {
        self.icons = icons;
        self
    }

    /// Overrides the [`WidgetThemeRuntime`] instead of inheriting from [`crate::provide_widget_theme`].
    pub fn theme(mut self, runtime: WidgetThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Selects a named variant (`"chrome"`, `"default"`, `"pill"`, `"compact"`).
    pub fn variant(mut self, name: impl Into<String>) -> Self {
        self.variant = Some(name.into());
        self
    }

    /// Applies a semantic control size (`Sm`, `Md`, `Lg`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    /// Customizes the resolved [`TabStripStyle`] before rendering.
    pub fn style_with(mut self, f: impl Fn(&mut TabStripStyle) + 'static) -> Self {
        self.style_hook = Some(Rc::new(move |style, _| {
            f(style);
            Ok(())
        }));
        self
    }

    /// Customizes the resolved [`TabStripStyle`] with reactive [`ReadContext`] access.
    pub fn style_with_cx(
        mut self,
        f: impl Fn(&mut TabStripStyle, &ReadContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.style_hook = Some(Rc::new(f));
        self
    }

    /// Wraps or replaces the built root [`Div`] before returning it.
    pub fn decorate(
        mut self,
        f: impl FnOnce(Div, &mut Context<'_>) -> Result<AnyElement> + 'static,
    ) -> Self {
        self.decorator = Some(Box::new(f));
        self
    }
}

impl Styled for TabStrip {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.user_style
    }
}

impl Render for TabStrip {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let explicit_theme = self.theme;
        let runtime = resolve_widget_theme(cx, explicit_theme);
        let icons = resolve_icons(cx, &self.icons);
        let resolver = Rc::new(TabStripStyleResolver {
            runtime,
            variant: self.variant,
            size: self.size,
            style_hook: self.style_hook,
        });

        let visual = cx
            .derived({
                let resolver = Rc::clone(&resolver);
                move |r| resolver.resolve(r)
            })
            .expect("tab_strip visual");

        let use_wings = self
            .chrome_wings
            .unwrap_or_else(|| cx.read(visual).map(|v| v.chrome_wings).unwrap_or(true));

        let tabs = self.tabs;
        let internal_active = cx.signal(tabs.first_enabled_id(cx));
        let active_source = self.active;
        let has_external_active = active_source.is_some();
        let effective_active: Signal<Option<SharedString>> = cx
            .derived(move |r| {
                let (candidate, fallback_to_first) = match &active_source {
                    Some(sel) => (sel.read(r)?, false),
                    None => (r.read(internal_active)?.clone(), true),
                };
                tabs.resolve_active(r, candidate, fallback_to_first)
            })
            .expect("tab_strip effective active");

        let bridge = self.handle.as_ref().map_or_else(
            || Rc::new(RefCell::new(TabStripBridge::default())),
            |h| Rc::clone(&h.0),
        );
        let (scroll_handle, scroll_metrics_sig): (ScrollHandle, Signal<Option<ScrollMetrics>>) =
            ScrollHandle::with_metrics_signal(cx);
        bridge.borrow_mut().scroll_handle = Some(scroll_handle.clone());

        let hover_preview_enabled = self.hover_preview;
        let hover_preview_delay = self.hover_preview_delay;
        let custom_preview = self.render_preview;
        let preview_tab_id: Signal<Option<SharedString>> = cx.signal(None);
        let preview_ctrl: Rc<RefCell<HoverPreviewState>> =
            Rc::new(RefCell::new(HoverPreviewState::default()));
        let dismiss_preview: TabAddCallback = {
            let preview_ctrl = Rc::clone(&preview_ctrl);
            Rc::new(move |cx| {
                {
                    let mut st = preview_ctrl.borrow_mut();
                    st.generation = st.generation.wrapping_add(1);
                    st.hovered_tab = None;
                    st.shown_tab = None;
                }
                if cx.read(preview_tab_id)?.is_some() {
                    cx.set(preview_tab_id, None)?;
                }
                Ok(())
            })
        };

        let initial_ext = bridge.borrow().external_hover;
        let external_hover_sig = cx.signal(initial_ext);
        {
            let bridge_sync = Rc::clone(&bridge);
            let preview_sync = Rc::clone(&preview_ctrl);
            cx.spawn(move |async_cx| async move {
                loop {
                    let next = std::future::poll_fn(|task_cx| {
                        let mut guard = bridge_sync.borrow_mut();
                        if guard.dirty {
                            guard.dirty = false;
                            Poll::Ready(guard.external_hover)
                        } else {
                            guard.waker = Some(task_cx.waker().clone());
                            Poll::Pending
                        }
                    })
                    .await;
                    if next.is_some() {
                        let mut st = preview_sync.borrow_mut();
                        st.generation = st.generation.wrapping_add(1);
                        st.hovered_tab = None;
                        st.shown_tab = None;
                        let _ = async_cx.set(preview_tab_id, None);
                    }
                    if async_cx.set(external_hover_sig, next).is_err() {
                        break;
                    }
                }
                Ok(())
            })
            .detach();
        }

        let has_add_button = self.callbacks.on_add.is_some();
        let min_tab_w = self.min_tab_width;
        let max_tab_w = self.max_tab_width;
        let pinned_tab_w = self.pinned_tab_width;

        let layout_sig = cx
            .derived(move |r| {
                let items = tabs.read_layout_meta(r)?;
                let vis = r.read(visual)?;
                let metrics = r.read(scroll_metrics_sig)?;
                let ext = *r.read(external_hover_sig)?;
                let inputs = LayoutInputs {
                    track_pad_left: vis.track_padding_x,
                    track_pad_right: vis.track_padding_x,
                    tab_gap: vis.track_gap,
                    pinned_tab_width: pinned_tab_w,
                    min_tab_width: min_tab_w,
                    max_tab_width: max_tab_w,
                    has_add_button,
                    add_button_width: vis.add_size,
                    root_gap: vis.root_gap,
                };
                Ok(compute_tab_layout(
                    &items,
                    metrics.map(|m| m.viewport.width),
                    &inputs,
                    ext,
                ))
            })
            .expect("tab_strip layout");

        let animating_sig = cx.signal(false);
        let initial_reduced_motion = runtime
            .and_then(|rt| cx.read(rt.state_signal()).ok().map(|s| s.reduced_motion))
            .unwrap_or(false);
        let spring_enabled = self.spring_animations && !initial_reduced_motion;
        let spring_mgr = Rc::new(RefCell::new(SpringManager::new(spring_enabled)));
        if let Ok(initial_layout) = cx.read(layout_sig).cloned() {
            bridge.borrow_mut().layout = initial_layout.clone();
            spring_mgr.borrow_mut().on_layout_change(&initial_layout);
        }

        let _layout_sub = cx
            .subscribe(layout_sig, {
                let bridge_l = Rc::clone(&bridge);
                let spring_l = Rc::clone(&spring_mgr);
                move |next| {
                    bridge_l.borrow_mut().layout = next.clone();
                    spring_l.borrow_mut().on_layout_change(next);
                }
            })
            .expect("tab_strip layout sub");

        {
            let spring_task = Rc::clone(&spring_mgr);
            cx.spawn(move |async_cx| async move {
                loop {
                    let updates = std::future::poll_fn(|task_cx| {
                        let mut mgr = spring_task.borrow_mut();
                        if mgr.pending_sync {
                            mgr.pending_sync = false;
                            let pairs: Vec<(Signal<Pixels>, Pixels)> = mgr
                                .springs
                                .iter()
                                .filter_map(|(id, slot)| {
                                    mgr.offsets
                                        .get(id)
                                        .map(|sig| (*sig, px(slot.current - slot.target)))
                                })
                                .collect();
                            Poll::Ready(pairs)
                        } else {
                            mgr.waker = Some(task_cx.waker().clone());
                            Poll::Pending
                        }
                    })
                    .await;

                    if async_cx.set(animating_sig, true).is_err() {
                        break;
                    }
                    for (sig, offset) in updates {
                        if async_cx.set(sig, offset).is_err() {
                            return Ok(());
                        }
                    }
                }
                Ok(())
            })
            .detach();
        }

        let hovered_tab: Signal<Option<SharedString>> = cx.signal(None);
        let drag_session: Rc<RefCell<Option<DragSession>>> = Rc::new(RefCell::new(None));
        let dragging_tab_id: Signal<Option<SharedString>> = cx.signal(None);
        let dragged_tab_x: Signal<Pixels> = cx.signal(px(0.0));
        let focus_handles: Rc<RefCell<HashMap<SharedString, FocusHandle>>> =
            Rc::new(RefCell::new(HashMap::new()));

        let entries_sig = cx
            .derived(move |r| tabs.read_entry_keys(r))
            .expect("tab_strip entries");

        let tab_bottom = cx
            .derived(move |r| {
                if use_wings {
                    return Ok(px(0.0));
                }
                let vis = r.read(visual)?;
                Ok(px(
                    ((vis.height.get() - vis.tab_height.get()) * 0.5).max(0.0)
                ))
            })
            .expect("tab_strip bottom");

        let callbacks = Rc::new(self.callbacks);
        let custom_icon = self.render_icon;
        let custom_tab = self.render_tab;
        let reorderable = self.reorderable;
        let middle_click_close = self.middle_click_close;
        let close_policy = self.close_policy;
        let detach_threshold = self.detach_threshold;
        let close_icon_src = icons.resolve(BuiltinIcon::Clear);
        let add_icon_src = icons.resolve(BuiltinIcon::Plus);

        let select_tab = Rc::new({
            let callbacks = Rc::clone(&callbacks);
            move |id: &SharedString, cx: &mut Context<'_>| -> Result<()> {
                if !has_external_active {
                    cx.set(internal_active, Some(id.clone()))?;
                }
                if let Some(cb) = &callbacks.on_select {
                    cb(id, cx)?;
                }
                Ok(())
            }
        });

        let move_focus_tab = Rc::new({
            let focus_handles = Rc::clone(&focus_handles);
            let select_tab = Rc::clone(&select_tab);
            move |current_id: &SharedString,
                  step: isize,
                  jump_edge: Option<bool>,
                  cx: &mut Context<'_>|
                  -> Result<()> {
                let enabled = tabs.enabled_ids(cx)?;
                if enabled.is_empty() {
                    return Ok(());
                }
                let target_id = match jump_edge {
                    Some(true) => enabled.first().cloned(),
                    Some(false) => enabled.last().cloned(),
                    None => {
                        let cur = enabled.iter().position(|id| id == current_id).unwrap_or(0);
                        let len = enabled.len() as isize;
                        let next = (cur as isize + step).rem_euclid(len) as usize;
                        enabled.get(next).cloned()
                    }
                };
                if let Some(next_id) = target_id {
                    if let Some(fh) = focus_handles.borrow().get(&next_id).copied() {
                        let _ = cx.focus(fh);
                    }
                    select_tab(&next_id, cx)?;
                }
                Ok(())
            }
        });

        let mut track = div()
            .relative()
            .h_full()
            .w(Property::from_signal(layout_sig, |l| {
                Length::from(l.total_width)
            }))
            .on_frame_when(animating_sig, {
                let spring_f = Rc::clone(&spring_mgr);
                move |now, cx| {
                    let mut updates: Vec<(Signal<Pixels>, Pixels)> = Vec::new();
                    let still_running = {
                        let mut mgr = spring_f.borrow_mut();
                        let dt = match mgr.last_frame {
                            Some(prev) => now.saturating_sub(prev).as_secs_f32(),
                            None => 1.0 / 60.0,
                        }
                        .clamp(0.001, 0.05);
                        mgr.last_frame = Some(now);
                        let mut any = false;
                        let drag_id = mgr.dragging_id.clone();
                        let mut next_offsets = Vec::new();
                        for (id, slot) in &mut mgr.springs {
                            if drag_id.as_ref() == Some(id) {
                                *slot = SpringSlot::settled(slot.target);
                                next_offsets.push((id.clone(), px(0.0)));
                                continue;
                            }
                            if slot.step(dt) {
                                any = true;
                            }
                            next_offsets.push((id.clone(), px(slot.current - slot.target)));
                        }
                        for (id, delta) in next_offsets {
                            if let Some(&sig) = mgr.offsets.get(&id) {
                                updates.push((sig, delta));
                            }
                        }
                        if !any {
                            mgr.last_frame = None;
                        }
                        any
                    };
                    for (sig, val) in updates {
                        cx.set(sig, val)?;
                    }
                    cx.set(animating_sig, still_running)
                }
            })
            .keyed_children(entries_sig, {
                let select_tab = Rc::clone(&select_tab);
                let move_focus_tab = Rc::clone(&move_focus_tab);
                let callbacks = Rc::clone(&callbacks);
                let bridge = Rc::clone(&bridge);
                let spring_mgr = Rc::clone(&spring_mgr);
                let drag_session = Rc::clone(&drag_session);
                let focus_handles = Rc::clone(&focus_handles);
                let preview_ctrl = Rc::clone(&preview_ctrl);
                let dismiss_preview = Rc::clone(&dismiss_preview);
                let custom_icon = custom_icon.clone();
                let custom_tab = custom_tab.clone();
                let close_icon_src = close_icon_src.clone();
                move |entry_key| {
                    let select_tab = Rc::clone(&select_tab);
                    let move_focus_tab = Rc::clone(&move_focus_tab);
                    let callbacks = Rc::clone(&callbacks);
                    let bridge = Rc::clone(&bridge);
                    let spring_mgr = Rc::clone(&spring_mgr);
                    let drag_session = Rc::clone(&drag_session);
                    let focus_handles = Rc::clone(&focus_handles);
                    let preview_ctrl = Rc::clone(&preview_ctrl);
                    let dismiss_preview = Rc::clone(&dismiss_preview);
                    let custom_icon = custom_icon.clone();
                    let custom_tab = custom_tab.clone();
                    let close_icon_src = close_icon_src.clone();

                    component(move |cx| {
                        let (tab_id, item_sig) = match entry_key {
                            TabEntryKey::Signal(sig) => {
                                let id = cx.read(sig).map(|t| t.id.clone()).unwrap_or_default();
                                (id, sig)
                            }
                            TabEntryKey::Id(id) => {
                                let sig = cx
                                    .derived({
                                        let id = id.clone();
                                        move |r| {
                                            Ok(tabs
                                                .find_by_id_in_read(r, &id)?
                                                .unwrap_or_else(|| TabItem::new(id.clone(), "")))
                                        }
                                    })
                                    .expect("tab item signal");
                                (id, sig)
                            }
                        };
                        let focus_handle = FocusHandle::new();
                        focus_handles
                            .borrow_mut()
                            .insert(tab_id.clone(), focus_handle);
                        let spring_offset = spring_mgr.borrow_mut().ensure_offset(&tab_id, cx);
                        let pressed = cx.signal(false);
                        let initial_item = cx.read(item_sig).expect("tab item").clone();

                        let is_selected = cx
                            .derived({
                                let id = tab_id.clone();
                                move |r| Ok(r.read(effective_active)?.as_ref() == Some(&id))
                            })
                            .expect("tab selected");

                        let is_hovered = cx
                            .derived({
                                let id = tab_id.clone();
                                move |r| Ok(r.read(hovered_tab)?.as_ref() == Some(&id))
                            })
                            .expect("tab hovered");

                        let is_dragging = cx
                            .derived({
                                let id = tab_id.clone();
                                move |r| Ok(r.read(dragging_tab_id)?.as_ref() == Some(&id))
                            })
                            .expect("tab dragging");

                        let tab_index = cx
                            .derived({
                                let id = tab_id.clone();
                                move |r| {
                                    Ok(r.read(layout_sig)?
                                        .slots
                                        .iter()
                                        .position(|s| s.id == id)
                                        .unwrap_or(0))
                                }
                            })
                            .expect("tab index");

                        let tab_w = cx
                            .derived({
                                let id = tab_id.clone();
                                move |r| {
                                    Ok(r.read(layout_sig)?
                                        .slots
                                        .iter()
                                        .find(|s| s.id == id)
                                        .map_or(px(0.0), |s| s.width))
                                }
                            })
                            .expect("tab width");

                        let displayed_x = cx
                            .derived({
                                let id = tab_id.clone();
                                move |r| {
                                    if r.read(dragging_tab_id)?.as_ref() == Some(&id) {
                                        return Ok(*r.read(dragged_tab_x)?);
                                    }
                                    let target = r
                                        .read(layout_sig)?
                                        .slots
                                        .iter()
                                        .find(|s| s.id == id)
                                        .map_or(px(0.0), |s| s.x);
                                    let offset = *r.read(spring_offset)?;
                                    Ok(px(target.get() + offset.get()))
                                }
                            })
                            .expect("tab x");

                        let show_divider = cx
                            .derived({
                                let id = tab_id.clone();
                                move |r| {
                                    let layout = r.read(layout_sig)?;
                                    let Some(idx) = layout.slots.iter().position(|s| s.id == id)
                                    else {
                                        return Ok(false);
                                    };
                                    let Some(next_slot) = layout.slots.get(idx + 1) else {
                                        return Ok(false);
                                    };
                                    let active_id = r.read(effective_active)?;
                                    let hover_id = r.read(hovered_tab)?;
                                    let drag_id = r.read(dragging_tab_id)?;
                                    let busy = |check: &SharedString| {
                                        active_id.as_ref() == Some(check)
                                            || hover_id.as_ref() == Some(check)
                                            || drag_id.as_ref() == Some(check)
                                    };
                                    Ok(!busy(&id) && !busy(&next_slot.id))
                                }
                            })
                            .expect("tab divider");

                        let paint_state = cx
                            .derived(move |r| {
                                let vis = r.read(visual)?;
                                let item = r.read(item_sig)?;
                                let sel = *r.read(is_selected)?;
                                let hov = *r.read(is_hovered)?;
                                let state = if sel {
                                    &vis.tab_selected
                                } else if hov && !item.disabled {
                                    &vis.tab_hover
                                } else {
                                    &vis.tab_rest
                                };
                                Ok(TabStripTabPaint {
                                    bg: state.bg.clone(),
                                    fg: state.fg,
                                    opacity: if item.disabled {
                                        vis.tab_disabled_opacity
                                    } else {
                                        state.opacity
                                    },
                                })
                            })
                            .expect("tab paint state");

                        let z_sig = cx
                            .derived(move |r| {
                                if *r.read(is_dragging)? {
                                    Ok(20)
                                } else if *r.read(is_selected)? {
                                    Ok(10)
                                } else if *r.read(is_hovered)? {
                                    Ok(5)
                                } else {
                                    Ok(1)
                                }
                            })
                            .expect("tab z");

                        let render_state = TabStripRenderState {
                            selected: is_selected,
                            hovered: is_hovered,
                            pressed,
                            dragging: is_dragging,
                            index: tab_index,
                            width: tab_w,
                        };

                        let tab_tooltip = if !hover_preview_enabled {
                            initial_item.tooltip.clone()
                        } else {
                            None
                        };

                        let mut tab_box = div()
                            .w(Property::from_signal(tab_w, |w| Length::from(*w)))
                            .h(Property::from_signal(visual, |v| {
                                Length::from(v.tab_height)
                            }))
                            .bg(Property::from_signal(paint_state, |p| {
                                Background::from(p.bg.clone())
                            }))
                            .opacity(Property::from_signal(paint_state, |p| p.opacity))
                            .cursor(Property::from_signal(item_sig, |item| {
                                if item.disabled {
                                    Cursor::Default
                                } else {
                                    Cursor::Pointer
                                }
                            }))
                            .focusable()
                            .track_focus(focus_handle)
                            .role(Role::Tab)
                            .selected(Property::from_signal(is_selected, |s| *s))
                            .label(Property::from_signal(item_sig, |i| i.title.clone()))
                            .disabled(Property::from_signal(item_sig, |i| i.disabled));

                        if use_wings {
                            tab_box = tab_box
                                .rounded_tl(Property::from_signal(visual, |v| {
                                    AbsoluteLength::from(v.tab_radius)
                                }))
                                .rounded_tr(Property::from_signal(visual, |v| {
                                    AbsoluteLength::from(v.tab_radius)
                                }))
                                .rounded_bl(px(0.0))
                                .rounded_br(px(0.0));
                            let wing_fill = cx
                                .derived(move |r| Ok(r.read(paint_state)?.bg.clone()))
                                .expect("tab wing fill");
                            tab_box = tab_box
                                .child(chrome_wing_element(true, is_selected, wing_fill))
                                .child(chrome_wing_element(false, is_selected, wing_fill));
                        } else {
                            tab_box = tab_box.rounded(Property::from_signal(visual, |v| {
                                AbsoluteLength::from(v.tab_radius)
                            }));
                        }

                        if let Some(builder) = custom_tab {
                            tab_box = tab_box.child(builder(&initial_item, &render_state, cx));
                        } else {
                            let tab_fg = cx
                                .derived(move |r| Ok(r.read(paint_state)?.fg))
                                .expect("tab fg");
                            let show_pinned_compact = cx
                                .derived(move |r| Ok(r.read(item_sig)?.pinned))
                                .expect("tab pinned");
                            let show_title = cx
                                .derived(move |r| Ok(!r.read(show_pinned_compact)?))
                                .expect("tab show title");

                            let mut inner = div()
                                .w_full()
                                .h_full()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_center()
                                .pl(Property::from_signal(visual, |v| {
                                    AbsoluteLength::from(v.tab_padding_x)
                                }))
                                .pr(Property::from_signal(visual, |v| {
                                    AbsoluteLength::from(v.tab_padding_x)
                                }))
                                .gap(Property::from_signal(visual, |v| {
                                    AbsoluteLength::from(v.tab_gap)
                                }));

                            if let Some(icon_builder) = custom_icon {
                                inner = inner.child(icon_builder(&initial_item, &render_state, cx));
                            } else if initial_item.accent.is_some() || initial_item.dirty {
                                let dot_color = cx
                                    .derived(move |r| {
                                        let item = r.read(item_sig)?;
                                        Ok(item.accent.unwrap_or_else(|| {
                                            r.read(tab_fg).copied().unwrap_or(rgb(0x1677ff))
                                        }))
                                    })
                                    .expect("tab accent dot");
                                inner = inner.child(
                                    div()
                                        .w(px(8.0))
                                        .h(px(8.0))
                                        .rounded(px(4.0))
                                        .flex_shrink(0.0)
                                        .bg(Property::from_signal(dot_color, |c| {
                                            Background::from(*c)
                                        })),
                                );
                            }

                            let label_weight =
                                cx.read(visual).map(|v| v.label_font_weight).unwrap_or(500);
                            inner = inner.child_when(show_title, move || {
                                div().flex_1().min_w(px(0.0)).child(
                                    text(Property::from_signal(item_sig, |i| i.title.clone()))
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .text_size(Property::from_signal(visual, |v| {
                                            AbsoluteLength::from(v.label_font_size)
                                        }))
                                        .font_weight(label_weight)
                                        .text_color(Property::from_signal(tab_fg, |c| *c)),
                                )
                            });

                            let show_close = cx
                                .derived(move |r| {
                                    let item = r.read(item_sig)?;
                                    if item.pinned || !item.closable {
                                        return Ok(false);
                                    }
                                    Ok(match close_policy {
                                        TabStripClosePolicy::Always => true,
                                        TabStripClosePolicy::Never => false,
                                        TabStripClosePolicy::HoverOrSelected => {
                                            *r.read(is_selected)? || *r.read(is_hovered)?
                                        }
                                    })
                                })
                                .expect("tab show close");

                            let on_close_cb = callbacks.on_close.clone();
                            let close_id = tab_id.clone();
                            let close_icon_for_btn = close_icon_src.clone();
                            let close_dismiss_preview = Rc::clone(&dismiss_preview);
                            inner = inner.child_when(show_close, move || {
                                let on_close_cb = on_close_cb.clone();
                                let close_id = close_id.clone();
                                let close_icon_for_btn = close_icon_for_btn.clone();
                                let dismiss_preview = Rc::clone(&close_dismiss_preview);
                                component(move |cx| {
                                    let close_hovered = cx.signal(false);
                                    let close_paint = cx
                                        .derived(move |r| {
                                            let vis = r.read(visual)?;
                                            Ok(if *r.read(close_hovered)? {
                                                vis.close_hover.clone()
                                            } else {
                                                vis.close_rest.clone()
                                            })
                                        })
                                        .expect("tab close paint");
                                    let close_fg = cx
                                        .derived(move |r| Ok(r.read(close_paint)?.fg))
                                        .expect("tab close fg");
                                    let icon_cx = IconContext {
                                        size: Property::from(Length::from(px(10.0))),
                                        color: close_fg,
                                    };
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .justify_center()
                                        .flex_shrink(0.0)
                                        .w(Property::from_signal(visual, |v| {
                                            Length::from(v.close_size)
                                        }))
                                        .h(Property::from_signal(visual, |v| {
                                            Length::from(v.close_size)
                                        }))
                                        .rounded(Property::from_signal(visual, |v| {
                                            AbsoluteLength::from(v.close_radius)
                                        }))
                                        .bg(Property::from_signal(close_paint, |p| {
                                            Background::from(p.bg.clone())
                                        }))
                                        .cursor_pointer()
                                        .role(Role::Button)
                                        .label("Close tab")
                                        .on_hover(move |inside, cx| cx.set(close_hovered, inside))
                                        .on_pointer_down({
                                            let dismiss_preview = Rc::clone(&dismiss_preview);
                                            move |_, cx| {
                                                // Being the deepest hit target prevents the parent tab from
                                                // selecting or starting a drag while keeping `on_click` eligible.
                                                if hover_preview_enabled {
                                                    dismiss_preview(cx)?;
                                                }
                                                Ok(())
                                            }
                                        })
                                        .on_click({
                                            let close_id = close_id.clone();
                                            let on_close_cb = on_close_cb.clone();
                                            move |cx| {
                                                let cur_item = cx.read(item_sig)?.clone();
                                                if !cur_item.disabled
                                                    && let Some(cb) = &on_close_cb
                                                {
                                                    cb(&close_id, cx)?;
                                                }
                                                Ok(())
                                            }
                                        })
                                        .child(close_icon_for_btn.render(&icon_cx, cx))
                                })
                            });

                            tab_box = tab_box.child(inner);
                        }

                        // Divider on trailing edge between adjacent resting inactive tabs.
                        tab_box = tab_box.child_when(show_divider, move || {
                            div()
                                .absolute()
                                .right(px(-1.0))
                                .top(px(8.0))
                                .w(Property::from_signal(visual, |v| {
                                    Length::from(v.divider_width)
                                }))
                                .h(Property::from_signal(visual, |v| {
                                    Length::from(v.divider_height)
                                }))
                                .bg(Property::from_signal(visual, |v| {
                                    Background::from(v.divider_bg)
                                }))
                        });

                        // Hover, pointer drag/reorder/detach/middle-click, and keyboard nav.
                        let id_hover = tab_id.clone();
                        let id_down = tab_id.clone();
                        let id_move = tab_id.clone();
                        let id_up = tab_id.clone();
                        let id_key = tab_id.clone();

                        tab_box = tab_box
                            .on_hover({
                                let preview_ctrl = Rc::clone(&preview_ctrl);
                                let dismiss_preview = Rc::clone(&dismiss_preview);
                                let drag_session = Rc::clone(&drag_session);
                                move |inside, cx| {
                                    if inside {
                                        cx.set(hovered_tab, Some(id_hover.clone()))?;
                                    } else if cx.read(hovered_tab)?.as_ref() == Some(&id_hover) {
                                        cx.set(hovered_tab, None)?;
                                    }
                                    if !hover_preview_enabled {
                                        return Ok(());
                                    }
                                    if inside {
                                        if drag_session.borrow().is_some()
                                            || cx.read(external_hover_sig)?.is_some()
                                            || cx.read(effective_active)?.as_ref()
                                                == Some(&id_hover)
                                        {
                                            return dismiss_preview(cx);
                                        }
                                        let (my_gen, immediate) = {
                                            let mut st = preview_ctrl.borrow_mut();
                                            st.generation = st.generation.wrapping_add(1);
                                            st.hovered_tab = Some(id_hover.clone());
                                            let immediate = st.shown_tab.is_some()
                                                || hover_preview_delay.is_zero();
                                            if immediate {
                                                st.shown_tab = Some(id_hover.clone());
                                            }
                                            (st.generation, immediate)
                                        };
                                        if immediate {
                                            cx.set(preview_tab_id, Some(id_hover.clone()))?;
                                        } else {
                                            let preview_ctrl_t = Rc::clone(&preview_ctrl);
                                            let drag_t = Rc::clone(&drag_session);
                                            let id_t = id_hover.clone();
                                            cx.spawn(move |async_cx| async move {
                                                solor::sleep(hover_preview_delay).await?;
                                                let should_open = {
                                                    let mut st = preview_ctrl_t.borrow_mut();
                                                    if st.generation == my_gen
                                                        && st.hovered_tab.as_ref() == Some(&id_t)
                                                        && drag_t.borrow().is_none()
                                                    {
                                                        st.shown_tab = Some(id_t.clone());
                                                        true
                                                    } else {
                                                        false
                                                    }
                                                };
                                                if should_open {
                                                    let _ =
                                                        async_cx.set(preview_tab_id, Some(id_t));
                                                }
                                                Ok(())
                                            })
                                            .detach();
                                        }
                                    } else {
                                        let my_gen = {
                                            let mut st = preview_ctrl.borrow_mut();
                                            if st.hovered_tab.as_ref() != Some(&id_hover) {
                                                return Ok(());
                                            }
                                            st.hovered_tab = None;
                                            st.generation = st.generation.wrapping_add(1);
                                            if st.shown_tab.is_none()
                                                || hover_preview_delay.is_zero()
                                            {
                                                st.shown_tab = None;
                                                None
                                            } else {
                                                Some(st.generation)
                                            }
                                        };
                                        if let Some(expected_gen) = my_gen {
                                            let preview_ctrl_t = Rc::clone(&preview_ctrl);
                                            cx.spawn(move |async_cx| async move {
                                                solor::sleep(Duration::from_millis(
                                                    HOVER_PREVIEW_GRACE_MS,
                                                ))
                                                .await?;
                                                let should_close = {
                                                    let mut st = preview_ctrl_t.borrow_mut();
                                                    if st.generation == expected_gen {
                                                        st.shown_tab = None;
                                                        true
                                                    } else {
                                                        false
                                                    }
                                                };
                                                if should_close {
                                                    let _ = async_cx.set(preview_tab_id, None);
                                                }
                                                Ok(())
                                            })
                                            .detach();
                                        } else if cx.read(preview_tab_id)?.is_some() {
                                            cx.set(preview_tab_id, None)?;
                                        }
                                    }
                                    Ok(())
                                }
                            })
                            .on_pointer_down({
                                let drag_session = Rc::clone(&drag_session);
                                let select_tab = Rc::clone(&select_tab);
                                let callbacks = Rc::clone(&callbacks);
                                let dismiss_preview = Rc::clone(&dismiss_preview);
                                move |event, cx| {
                                    if hover_preview_enabled {
                                        dismiss_preview(cx)?;
                                    }
                                    let item = cx.read(item_sig)?.clone();
                                    if item.disabled {
                                        return Ok(());
                                    }
                                    if event.button == Some(PointerButton::Middle) {
                                        if middle_click_close
                                            && !item.pinned
                                            && item.closable
                                            && let Some(cb) = &callbacks.on_close
                                        {
                                            cb(&id_down, cx)?;
                                        }
                                        return Ok(());
                                    }
                                    if !event.is_primary_action() {
                                        return Ok(());
                                    }
                                    cx.capture_pointer();
                                    cx.set(pressed, true)?;
                                    select_tab(&id_down, cx)?;
                                    let bounds = event.bounds();
                                    let local = event.local_position();
                                    *drag_session.borrow_mut() = Some(DragSession {
                                        id: id_down.clone(),
                                        pinned: item.pinned,
                                        start_view: event.sample.position,
                                        hotspot: Origin {
                                            x: px(local
                                                .x
                                                .get()
                                                .clamp(0.0, bounds.size.width.get().max(1.0))),
                                            y: px(local
                                                .y
                                                .get()
                                                .clamp(0.0, bounds.size.height.get().max(1.0))),
                                        },
                                        tab_width: bounds.size.width,
                                        tab_height: bounds.size.height,
                                        active_drag: false,
                                    });
                                    Ok(())
                                }
                            })
                            .on_pointer_move({
                                let drag_session = Rc::clone(&drag_session);
                                let spring_mgr = Rc::clone(&spring_mgr);
                                let bridge = Rc::clone(&bridge);
                                let callbacks = Rc::clone(&callbacks);
                                move |event, cx| {
                                    let mut session = match drag_session.borrow().clone() {
                                        Some(s) if s.id == id_move => s,
                                        _ => return Ok(()),
                                    };
                                    if !reorderable {
                                        return Ok(());
                                    }
                                    let dx = (event.sample.position.x - session.start_view.x).get();
                                    let dy = (event.sample.position.y - session.start_view.y).get();
                                    if !session.active_drag
                                        && dx.hypot(dy) < DRAG_START_THRESHOLD_PX
                                    {
                                        return Ok(());
                                    }

                                    let (strip_bounds, scroll_x, layout_snapshot) = {
                                        let b = bridge.borrow();
                                        let scroll_x = b
                                            .scroll_handle
                                            .as_ref()
                                            .and_then(ScrollHandle::metrics)
                                            .map_or(0.0, |m| m.offset.x.get());
                                        (b.strip_bounds, scroll_x, b.layout.clone())
                                    };

                                    // Check vertical detach threshold against live strip bounds.
                                    if let (Some(sb), Some(on_detach)) =
                                        (strip_bounds, callbacks.on_detach_drag.as_ref())
                                    {
                                        let py = event.sample.position.y.get();
                                        let top = sb.origin.y.get();
                                        let bottom = top + sb.size.height.get();
                                        let thresh = detach_threshold.get();
                                        if (py < top - thresh || py > bottom + thresh)
                                            && let Some((idx, item, total_len)) =
                                                tabs.find_by_id_with_index(cx, &session.id)?
                                        {
                                            let req = TabDetachRequest {
                                                item,
                                                index: idx,
                                                tab_width: session.tab_width,
                                                tab_height: session.tab_height,
                                                pointer_in_strip: Origin {
                                                    x: px(event.sample.position.x.get()
                                                        - sb.origin.x.get()),
                                                    y: px(py - top),
                                                },
                                                pointer_in_view: event.sample.position,
                                                hotspot: session.hotspot,
                                                is_last_tab: total_len <= 1,
                                            };
                                            if on_detach(req, cx)? == TabDetachOutcome::Taken {
                                                *drag_session.borrow_mut() = None;
                                                spring_mgr.borrow_mut().dragging_id = None;
                                                cx.set(dragging_tab_id, None)?;
                                                cx.set(pressed, false)?;
                                                return Ok(());
                                            }
                                        }
                                    }

                                    if !session.active_drag {
                                        session.active_drag = true;
                                        if let Some(guard) = drag_session.borrow_mut().as_mut() {
                                            guard.active_drag = true;
                                        }
                                        spring_mgr.borrow_mut().dragging_id =
                                            Some(session.id.clone());
                                        cx.set(dragging_tab_id, Some(session.id.clone()))?;
                                    }

                                    let strip_origin_x =
                                        strip_bounds.map_or(0.0, |sb| sb.origin.x.get());
                                    let pointer_in_track_x =
                                        event.sample.position.x.get() - strip_origin_x + scroll_x;
                                    let desired_left = pointer_in_track_x - session.hotspot.x.get();
                                    let (min_x, max_x) = partition_x_bounds(
                                        &layout_snapshot,
                                        session.tab_width.get(),
                                        session.pinned,
                                    );
                                    let clamped_left = desired_left.clamp(min_x, max_x);
                                    cx.set(dragged_tab_x, px(clamped_left))?;

                                    let drag_center_x =
                                        clamped_left + session.tab_width.get() * 0.5;
                                    let target_idx = reorder_target_index(
                                        drag_center_x,
                                        &layout_snapshot,
                                        session.pinned,
                                    );
                                    let current_idx = tabs.position_by_id(cx, &session.id)?;
                                    if let Some(from_idx) = current_idx
                                        && target_idx != from_idx
                                    {
                                        if let Some(on_reorder) = &callbacks.on_reorder {
                                            on_reorder(from_idx, target_idx, cx)?;
                                        } else {
                                            tabs.move_tab(from_idx, target_idx, cx)?;
                                        }
                                    }
                                    Ok(())
                                }
                            })
                            .on_pointer_up({
                                let drag_session = Rc::clone(&drag_session);
                                let spring_mgr = Rc::clone(&spring_mgr);
                                move |_, cx| {
                                    cx.set(pressed, false)?;
                                    if drag_session
                                        .borrow()
                                        .as_ref()
                                        .is_some_and(|s| s.id == id_up)
                                    {
                                        let was_drag = drag_session
                                            .borrow()
                                            .as_ref()
                                            .is_some_and(|s| s.active_drag);
                                        let drag_left = cx.read(dragged_tab_x)?.get();
                                        *drag_session.borrow_mut() = None;
                                        {
                                            let mut mgr = spring_mgr.borrow_mut();
                                            mgr.dragging_id = None;
                                            if was_drag
                                                && mgr.spring_animations
                                                && let Some(slot) = mgr.springs.get_mut(&id_up)
                                                && (slot.target - drag_left).abs() > 0.5
                                            {
                                                slot.current = drag_left;
                                                slot.velocity = 0.0;
                                                mgr.last_frame = None;
                                                mgr.pending_sync = true;
                                                if let Some(waker) = mgr.waker.take() {
                                                    waker.wake();
                                                }
                                            }
                                        }
                                        cx.set(dragging_tab_id, None)?;
                                    }
                                    Ok(())
                                }
                            })
                            .on_pointer_cancel({
                                let drag_session = Rc::clone(&drag_session);
                                let spring_mgr = Rc::clone(&spring_mgr);
                                move |_, cx| {
                                    cx.set(pressed, false)?;
                                    *drag_session.borrow_mut() = None;
                                    spring_mgr.borrow_mut().dragging_id = None;
                                    cx.set(dragging_tab_id, None)
                                }
                            })
                            .on_key_down(move |event, cx| {
                                if cx.read(item_sig)?.disabled {
                                    return Ok(());
                                }
                                match &event.key {
                                    Key::Named(NamedKey::ArrowLeft) => {
                                        move_focus_tab(&id_key, -1, None, cx)?;
                                        cx.prevent_default();
                                    }
                                    Key::Named(NamedKey::ArrowRight) => {
                                        move_focus_tab(&id_key, 1, None, cx)?;
                                        cx.prevent_default();
                                    }
                                    Key::Named(NamedKey::Home) => {
                                        move_focus_tab(&id_key, 0, Some(true), cx)?;
                                        cx.prevent_default();
                                    }
                                    Key::Named(NamedKey::End) => {
                                        move_focus_tab(&id_key, 0, Some(false), cx)?;
                                        cx.prevent_default();
                                    }
                                    Key::Named(NamedKey::Enter) | Key::Character(' ') => {
                                        select_tab(&id_key, cx)?;
                                        cx.prevent_default();
                                    }
                                    _ => {}
                                }
                                Ok(())
                            });

                        if let Some(tip) = tab_tooltip {
                            let mut tooltip = crate::Tooltip::new(tip, tab_box);
                            if let Some(rt) = explicit_theme {
                                tooltip = tooltip.theme(rt);
                            }
                            div()
                                .absolute()
                                .left(Property::from_signal(displayed_x, |x| Length::from(*x)))
                                .bottom(Property::from_signal(tab_bottom, |b| Length::from(*b)))
                                .z_index(Property::from_signal(z_sig, |z| *z))
                                .child(tooltip)
                                .into_element()
                        } else {
                            tab_box
                                .absolute()
                                .left(Property::from_signal(displayed_x, |x| Length::from(*x)))
                                .bottom(Property::from_signal(tab_bottom, |b| Length::from(*b)))
                                .z_index(Property::from_signal(z_sig, |z| *z))
                                .into_element()
                        }
                    })
                }
            });

        let has_external_gap = cx
            .derived(move |r| Ok(r.read(layout_sig)?.external_gap.is_some()))
            .expect("tab drop gap presence");
        track = track.child_when(has_external_gap, move || {
            let gap_x = Property::from_signal(layout_sig, |l| {
                Length::from(l.external_gap.map_or(px(0.0), |(x, _)| x))
            });
            let gap_w = Property::from_signal(layout_sig, |l| {
                Length::from(l.external_gap.map_or(px(0.0), |(_, w)| w))
            });
            let bar_color =
                Property::from_signal(visual, |v| Background::from(v.drop_border_color));
            div()
                .absolute()
                .left(gap_x)
                .bottom(Property::from_signal(tab_bottom, |b| Length::from(*b)))
                .w(gap_w)
                .h(Property::from_signal(visual, |v| {
                    Length::from(v.tab_height)
                }))
                .rounded(Property::from_signal(visual, |v| {
                    AbsoluteLength::from(v.drop_radius)
                }))
                .bg(Property::from_signal(visual, |v| {
                    Background::from(v.drop_bg)
                }))
                .border(Property::from_signal(visual, |v| {
                    AbsoluteLength::from(v.drop_border_width)
                }))
                .border_style(Property::from_signal(visual, |v| v.drop_border_style))
                .border_color(Property::from_signal(visual, |v| v.drop_border_color))
                .z_index(15)
                .flex()
                .flex_row()
                .items_center()
                .px(px(6.0))
                .child(div().w(px(3.0)).h(px(16.0)).rounded(px(1.5)).bg(bar_color))
        });

        // Append trailing `+` button directly after the last tab inside the track.
        if let Some(on_add) = callbacks.on_add.clone() {
            let add_btn = component(move |cx| {
                let add_hovered = cx.signal(false);
                let add_pressed = cx.signal(false);
                let add_paint = cx
                    .derived(move |r| {
                        let vis = r.read(visual)?;
                        Ok(if *r.read(add_pressed)? {
                            vis.add_pressed.clone()
                        } else if *r.read(add_hovered)? {
                            vis.add_hover.clone()
                        } else {
                            vis.add_rest.clone()
                        })
                    })
                    .expect("tab add paint");
                let add_fg = cx
                    .derived(move |r| Ok(r.read(add_paint)?.fg))
                    .expect("tab add fg");
                let add_bottom = cx
                    .derived(move |r| {
                        let vis = r.read(visual)?;
                        Ok(px(((vis.height.get() - vis.add_size.get()) * 0.5).max(0.0)))
                    })
                    .expect("tab add bottom");
                let icon_cx = IconContext {
                    size: Property::from(Length::from(px(12.0))),
                    color: add_fg,
                };
                let add_button = div()
                    .w(Property::from_signal(visual, |v| Length::from(v.add_size)))
                    .h(Property::from_signal(visual, |v| Length::from(v.add_size)))
                    .rounded(Property::from_signal(visual, |v| {
                        AbsoluteLength::from(v.add_radius)
                    }))
                    .bg(Property::from_signal(add_paint, |p| {
                        Background::from(p.bg.clone())
                    }))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .focusable()
                    .role(Role::Button)
                    .label("New tab")
                    .on_hover(move |inside, cx| {
                        if !inside {
                            let _ = cx.set(add_pressed, false);
                        }
                        cx.set(add_hovered, inside)
                    })
                    .on_pointer_down(move |event, cx| {
                        if event.is_primary_action() {
                            cx.set(add_pressed, true)?;
                        }
                        Ok(())
                    })
                    .on_pointer_up(move |_, cx| cx.set(add_pressed, false))
                    .on_pointer_cancel(move |_, cx| cx.set(add_pressed, false))
                    .on_click(move |cx| on_add(cx))
                    .child(add_icon_src.render(&icon_cx, cx));
                let mut add_tooltip = crate::Tooltip::new("New tab", add_button);
                if let Some(rt) = explicit_theme {
                    add_tooltip = add_tooltip.theme(rt);
                }
                div()
                    .absolute()
                    .left(Property::from_signal(layout_sig, |l| {
                        Length::from(l.add_button_x)
                    }))
                    .bottom(Property::from_signal(add_bottom, |b| Length::from(*b)))
                    .child(add_tooltip)
            });
            track = track.child(add_btn);
        }

        let scrollport_bridge = Rc::clone(&bridge);
        let scrollport = div()
            .flex_1()
            .min_w(px(0.0))
            .h_full()
            .overflow_x_auto()
            .scrollbar_width(px(0.0))
            .track_scroll(&scroll_handle)
            .paint(move |paint_cx| {
                scrollport_bridge.borrow_mut().strip_bounds = Some(paint_cx.view_bounds());
                Ok(())
            })
            .child(track);

        let mut root = div()
            .bind_base_style(visual, true, |v, s| {
                s.w_full()
                    .h(v.height)
                    .bg(Background::from(v.root_bg.clone()))
                    .pl(v.root_padding_x)
                    .pr(v.root_padding_x)
                    .gap(v.root_gap)
            })
            .flex()
            .flex_row()
            .items_center()
            .key_context(key_context::TAB_STRIP)
            .role(Role::TabList)
            .orientation(Orientation::Horizontal);

        if let Some(a11y) = self.accessible_label {
            root = root.label(a11y);
        }
        if let Some(leading) = self.leading {
            root = root.child(div().flex_shrink(0.0).flex().items_center().child(leading));
        }
        root = root.child(scrollport);
        if let Some(trailing) = self.trailing {
            root = root.child(div().flex_shrink(0.0).flex().items_center().child(trailing));
        }

        if hover_preview_enabled {
            let preview_item_sig: Signal<Option<TabItem>> = cx
                .derived(move |r| {
                    if r.read(external_hover_sig)?.is_some() {
                        return Ok(None);
                    }
                    let id_opt = r.read(preview_tab_id)?;
                    let Some(id) = id_opt.as_ref() else {
                        return Ok(None);
                    };
                    if r.read(effective_active)?.as_ref() == Some(id) {
                        return Ok(None);
                    }
                    tabs.find_by_id_in_read(r, id)
                })
                .expect("tab_strip preview item");
            let preview_open = cx
                .derived(move |r| Ok(r.read(preview_item_sig)?.is_some()))
                .expect("tab_strip preview open");
            let bridge_anchor = Rc::clone(&bridge);
            let preview_anchor_point = cx
                .derived(move |r| {
                    let id_opt = r.read(preview_tab_id)?;
                    let Some(id) = id_opt.as_ref() else {
                        return Ok(Origin::default());
                    };
                    let layout = r.read(layout_sig)?;
                    let Some(slot) = layout.slots.iter().find(|s| &s.id == id) else {
                        return Ok(Origin::default());
                    };
                    let scroll_x = r
                        .read(scroll_metrics_sig)?
                        .map_or(0.0, |m| m.offset.x.get());
                    Ok(bridge_anchor
                        .borrow()
                        .strip_bounds
                        .map_or(Origin::default(), |bounds| Origin {
                            x: px((bounds.origin.x.get() + slot.x.get() - scroll_x)
                                .max(bounds.origin.x.get())),
                            y: px(bounds.origin.y.get() + bounds.size.height.get()),
                        }))
                })
                .expect("tab_strip preview anchor");

            let preview_key_sig = cx
                .derived(move |r| {
                    Ok(r.read(preview_item_sig)?
                        .as_ref()
                        .map(|t| vec![t.id.clone()])
                        .unwrap_or_default())
                })
                .expect("tab_strip preview keys");
            let preview_has_subtitle = cx
                .derived(move |r| {
                    Ok(r.read(preview_item_sig)?
                        .as_ref()
                        .and_then(|t| t.subtitle.as_ref())
                        .is_some())
                })
                .expect("tab_strip preview subtitle flag");
            let preview_has_accent = cx
                .derived(move |r| {
                    Ok(r.read(preview_item_sig)?
                        .as_ref()
                        .and_then(|t| t.accent)
                        .is_some())
                })
                .expect("tab_strip preview accent flag");

            let custom_preview = custom_preview.clone();
            let preview_overlay =
                Overlay::new(Property::from_signal(preview_open, |&v| v), move || {
                    let mut card = div()
                        .w(Property::from_signal(visual, |v| {
                            Length::from(v.preview_width)
                        }))
                        .rounded(Property::from_signal(visual, |v| {
                            AbsoluteLength::from(v.preview_radius)
                        }))
                        .bg(Property::from_signal(visual, |v| {
                            Background::from(v.preview_bg.clone())
                        }))
                        .border(Property::from_signal(visual, |v| {
                            AbsoluteLength::from(v.preview_border_width)
                        }))
                        .border_solid()
                        .border_color(Property::from_signal(visual, |v| v.preview_border_color))
                        .shadow(Property::from_signal(visual, |v| v.preview_shadows.clone()))
                        .overflow_hidden()
                        .flex()
                        .flex_col();

                    if let Some(renderer) = custom_preview.clone() {
                        card = card.keyed_children(preview_key_sig, move |tid| {
                            let tid = tid.clone();
                            let renderer = Rc::clone(&renderer);
                            component(move |cx| {
                                let item = tabs.find_by_id(cx, &tid).ok().flatten();
                                if let Some(item) = item {
                                    renderer(&item, cx)
                                } else {
                                    div().into_element()
                                }
                            })
                        });
                    } else {
                        card = card
                            .p(Property::from_signal(visual, |v| {
                                AbsoluteLength::from(v.preview_padding)
                            }))
                            .gap(Property::from_signal(visual, |v| {
                                AbsoluteLength::from(v.preview_gap)
                            }))
                            .child(
                                div()
                                    .w_full()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child_when(preview_has_accent, move || {
                                        div()
                                            .w(px(8.0))
                                            .h(px(8.0))
                                            .rounded(px(4.0))
                                            .flex_shrink(0.0)
                                            .bg(Property::from_signal(preview_item_sig, |item| {
                                                Background::from(
                                                    item.as_ref()
                                                        .and_then(|t| t.accent)
                                                        .unwrap_or(rgb(0x3b82f6)),
                                                )
                                            }))
                                    })
                                    .child(
                                        div().flex_1().min_w(px(0.0)).overflow_hidden().child(
                                            text(Property::from_signal(preview_item_sig, |item| {
                                                item.as_ref()
                                                    .map_or_else(SharedString::default, |t| {
                                                        t.title.clone()
                                                    })
                                            }))
                                            .text_size(px(13.0))
                                            .font_weight(600)
                                            .text_color(Property::from_signal(visual, |v| {
                                                v.preview_fg
                                            })),
                                        ),
                                    ),
                            )
                            .child_when(preview_has_subtitle, move || {
                                div().w_full().overflow_hidden().child(
                                    text(Property::from_signal(preview_item_sig, |item| {
                                        item.as_ref()
                                            .and_then(|t| t.subtitle.clone())
                                            .unwrap_or_default()
                                    }))
                                    .text_size(px(12.0))
                                    .text_color(
                                        Property::from_signal(visual, |v| v.preview_muted_fg),
                                    ),
                                )
                            });
                    }

                    if let Some(rt) = runtime {
                        provide_widget_theme(rt, card).into_element()
                    } else {
                        card.into_element()
                    }
                })
                .at_point(
                    Property::from_signal(preview_anchor_point, |&p| p),
                    AnchorOptions::new()
                        .placement(OverlayPlacement::Below)
                        .alignment(OverlayAlignment::Start)
                        .gap(px(6.0))
                        .viewport_padding(px(8.0))
                        .flip(true)
                        .clamp(true),
                )
                .modal(false)
                .restore_focus(false)
                .dismiss_on_escape(true)
                .dismiss_on_outside_pointer(false)
                .consume_outside_pointer(false)
                .on_dismiss({
                    let dismiss = Rc::clone(&dismiss_preview);
                    move |cx| dismiss(cx)
                });

            root = root.overlay(preview_overlay);
        }

        root.style().refine(&self.user_style);
        if let Some(decorator) = self.decorator {
            return decorator(root, cx).unwrap_or_else(|_| div().into_element());
        }
        root.into_element()
    }
}
