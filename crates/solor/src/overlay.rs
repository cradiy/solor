//! Viewport-level overlay portals, anchor positioning, and LIFO dismiss options.
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::Result;

use crate::{
    AnyElement, Context, IntoElement, Pixels,
    layout::{
        LayoutContext, LayoutNode, LayoutOutput, MeasureContext, Metrics, Origin, Query,
        Result as LayoutResult, Size,
    },
    platform::SurfaceRect,
    px,
    style::Property,
};

pub(crate) type DismissHandler = Rc<dyn Fn(&mut Context<'_>) -> Result<()>>;
pub(crate) type EnterHandler = Rc<dyn Fn(&mut Context<'_>) -> Result<bool>>;

static NEXT_ANCHOR_ID: AtomicU64 = AtomicU64::new(1);

/// Identifies a trigger or reference element in a mounted view for anchored overlay placement.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AnchorHandle(u64);

impl AnchorHandle {
    /// Creates a unique handle that can be attached to one element at a time via `Node::track_anchor`.
    pub fn new() -> Self {
        Self(NEXT_ANCHOR_ID.fetch_add(1, Ordering::Relaxed))
    }
}

impl Default for AnchorHandle {
    fn default() -> Self {
        Self::new()
    }
}

/// Preferred side of the anchor on which to position an anchored overlay.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OverlayPlacement {
    /// Place the overlay above the anchor element.
    Above,
    /// Place the overlay below the anchor element.
    #[default]
    Below,
    /// Place the overlay to the left of the anchor element.
    Left,
    /// Place the overlay to the right of the anchor element.
    Right,
}

/// Cross-axis alignment relative to the anchor edge.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OverlayAlignment {
    /// Align the overlay start edge with the anchor start edge.
    #[default]
    Start,
    /// Center the overlay relative to the anchor along the cross axis.
    Center,
    /// Align the overlay end edge with the anchor end edge.
    End,
}

/// Configuration for positioning an overlay relative to an `AnchorHandle`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AnchorOptions {
    /// Preferred side relative to the anchor element.
    pub placement: OverlayPlacement,
    /// Cross-axis alignment against the anchor edge.
    pub alignment: OverlayAlignment,
    /// Spacing between the anchor and overlay along the placement axis.
    pub gap: Pixels,
    /// Minimum inset from viewport edges when flipping, clamping, or constraining size.
    pub viewport_padding: Pixels,
    /// Flip to the opposite side when the preferred side overflows viewport padding.
    pub flip: bool,
    /// Clamp the overlay bounds within the padded viewport.
    pub clamp: bool,
    /// Match overlay width to the anchor's laid-out width (capped by padded viewport width).
    pub match_anchor_width: bool,
    /// Ensure overlay width is at least the anchor's laid-out width while allowing wider content
    /// up to the padded viewport width (ignored when `match_anchor_width` is true).
    pub min_anchor_width: bool,
}

impl Default for AnchorOptions {
    fn default() -> Self {
        Self {
            placement: OverlayPlacement::Below,
            alignment: OverlayAlignment::Start,
            gap: px(4.0),
            viewport_padding: px(8.0),
            flip: true,
            clamp: true,
            match_anchor_width: false,
            min_anchor_width: false,
        }
    }
}

impl AnchorOptions {
    /// Creates default anchor options (`Below`, `Start`, `4px` gap, `8px` viewport padding, flip & clamp enabled).
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the preferred side relative to the anchor element.
    pub fn placement(mut self, placement: OverlayPlacement) -> Self {
        self.placement = placement;
        self
    }

    /// Sets cross-axis alignment against the anchor edge.
    pub fn alignment(mut self, alignment: OverlayAlignment) -> Self {
        self.alignment = alignment;
        self
    }

    /// Sets spacing between the anchor and overlay along the placement axis.
    pub fn gap(mut self, gap: Pixels) -> Self {
        self.gap = gap;
        self
    }

    /// Sets minimum inset from viewport edges when flipping, clamping, or constraining size.
    pub fn viewport_padding(mut self, padding: Pixels) -> Self {
        self.viewport_padding = padding;
        self
    }

    /// Enables or disables flipping to the opposite side when space is constrained.
    pub fn flip(mut self, flip: bool) -> Self {
        self.flip = flip;
        self
    }

    /// Enables or disables clamping the overlay bounds within the padded viewport.
    pub fn clamp(mut self, clamp: bool) -> Self {
        self.clamp = clamp;
        self
    }

    /// Matches the overlay width to the anchor's laid-out width (capped by viewport bounds).
    pub fn match_anchor_width(mut self, match_width: bool) -> Self {
        self.match_anchor_width = match_width;
        self
    }

    /// Ensures the overlay is at least as wide as its anchor while letting wider content expand
    /// up to the padded viewport width.
    pub fn min_anchor_width(mut self, min_width: bool) -> Self {
        self.min_anchor_width = min_width;
        self
    }
}

/// Viewport placement strategy for an `Overlay`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum OverlayPosition {
    /// Gives the overlay the full viewport bounds at `(0, 0)`.
    #[default]
    Viewport,
    /// Measures the overlay content within the viewport and centers its bounding box.
    Centered,
    /// Positions the overlay relative to an element tracked with `AnchorHandle`.
    Anchor(AnchorHandle, AnchorOptions),
    /// Positions the overlay relative to a viewport-space point.
    Point(Origin, AnchorOptions),
}

/// Declares a viewport-level portal whose open state is driven by a reactive boolean property.
pub struct Overlay {
    pub(crate) open: Property<bool>,
    pub(crate) make: Box<dyn Fn() -> AnyElement>,
    pub(crate) position: OverlayPosition,
    pub(crate) point: Option<Property<Origin>>,
    pub(crate) modal: bool,
    pub(crate) restore_focus: Option<bool>,
    pub(crate) dismiss_on_escape: bool,
    pub(crate) dismiss_on_outside_pointer: bool,
    pub(crate) consume_outside_pointer: Option<bool>,
    pub(crate) ignore_declarer_on_outside_pointer: bool,
    pub(crate) on_dismiss: Option<DismissHandler>,
    pub(crate) on_enter: Option<EnterHandler>,
}

impl Overlay {
    /// Declares an overlay portal mounted above the main view content whenever `open` is true.
    pub fn new<T: IntoElement>(
        open: impl Into<Property<bool>>,
        content: impl Fn() -> T + 'static,
    ) -> Self {
        Self {
            open: open.into(),
            make: Box::new(move || content().into_element()),
            position: OverlayPosition::Viewport,
            point: None,
            modal: false,
            restore_focus: None,
            dismiss_on_escape: true,
            dismiss_on_outside_pointer: true,
            consume_outside_pointer: None,
            ignore_declarer_on_outside_pointer: false,
            on_dismiss: None,
            on_enter: None,
        }
    }

    /// Sets how the overlay is positioned in the viewport.
    pub fn position(mut self, position: OverlayPosition) -> Self {
        self.position = position;
        self.point = None;
        self
    }

    /// Positions the overlay relative to an anchored element handle.
    pub fn anchored(mut self, handle: AnchorHandle, options: AnchorOptions) -> Self {
        self.position = OverlayPosition::Anchor(handle, options);
        self.point = None;
        self
    }

    /// Positions the overlay relative to a viewport-space point (such as a pointer click position).
    /// Supports reactive `Signal<Origin>` updates with automatic viewport flip and clamp.
    pub fn at_point(mut self, point: impl Into<Property<Origin>>, options: AnchorOptions) -> Self {
        self.position = OverlayPosition::Point(Origin::default(), options);
        self.point = Some(point.into());
        self
    }

    /// Configures modal focus trapping, background interaction blocking, and semantic isolation.
    pub fn modal(mut self, modal: bool) -> Self {
        self.modal = modal;
        self
    }

    /// Overrides whether focus is restored on close (defaults to `true` for modal overlays).
    pub fn restore_focus(mut self, restore: bool) -> Self {
        self.restore_focus = Some(restore);
        self
    }

    /// Controls whether an unhandled Escape key press triggers `on_dismiss` when topmost.
    pub fn dismiss_on_escape(mut self, dismiss: bool) -> Self {
        self.dismiss_on_escape = dismiss;
        self
    }

    /// Controls whether a pointer press outside the overlay triggers `on_dismiss`.
    pub fn dismiss_on_outside_pointer(mut self, dismiss: bool) -> Self {
        self.dismiss_on_outside_pointer = dismiss;
        self
    }

    /// Controls whether an outside pointer press that dismisses a non-modal overlay is consumed.
    /// Modal overlays always consume outside pointer events.
    pub fn consume_outside_pointer(mut self, consume: bool) -> Self {
        self.consume_outside_pointer = Some(consume);
        self
    }

    /// Keeps the overlay open when an outside pointer press lands inside the declaring subtree.
    pub fn ignore_declarer_on_outside_pointer(mut self, ignore: bool) -> Self {
        self.ignore_declarer_on_outside_pointer = ignore;
        self
    }

    /// Registers a callback invoked when the dismiss stack triggers dismissal for this overlay.
    pub fn on_dismiss(
        mut self,
        handler: impl Fn(&mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_dismiss = Some(Rc::new(handler));
        self
    }

    /// Registers a callback invoked when an unhandled plain `Enter` key press reaches this overlay while topmost.
    ///
    /// Returning `Ok(true)` marks the key press as consumed; returning `Ok(false)` leaves it unhandled.
    pub fn on_enter(
        mut self,
        handler: impl Fn(&mut Context<'_>) -> Result<bool> + 'static,
    ) -> Self {
        self.on_enter = Some(Rc::new(handler));
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum OverlaySlotLayout {
    Viewport,
    Centered,
    Anchored {
        origin: Origin,
        max_width: Pixels,
        max_height: Pixels,
        match_width: Option<Pixels>,
        min_width: Option<Pixels>,
    },
}

impl From<OverlayPosition> for OverlaySlotLayout {
    fn from(position: OverlayPosition) -> Self {
        match position {
            OverlayPosition::Viewport => Self::Viewport,
            OverlayPosition::Centered => Self::Centered,
            OverlayPosition::Anchor(_, _) | OverlayPosition::Point(_, _) => Self::Anchored {
                origin: Origin::default(),
                max_width: px(0.0),
                max_height: px(0.0),
                match_width: None,
                min_width: None,
            },
        }
    }
}

pub(crate) struct ViewportHost {
    pub(crate) content_visible: bool,
    pub(crate) placements: Vec<OverlaySlotLayout>,
}

impl Default for ViewportHost {
    fn default() -> Self {
        Self {
            content_visible: true,
            placements: Vec::new(),
        }
    }
}

impl LayoutNode for ViewportHost {
    fn measure(&mut self, cx: &mut MeasureContext<'_, '_>, query: Query) -> LayoutResult<Metrics> {
        if self.content_visible && cx.child_count() > 0 {
            cx.measure_child(0, query)
        } else {
            Ok(Metrics {
                size: Size::default(),
                baseline: None,
            })
        }
    }

    fn layout(
        &mut self,
        cx: &mut LayoutContext<'_, '_>,
        assigned: Size,
    ) -> LayoutResult<LayoutOutput> {
        let mut flow_idx = 0;
        if self.content_visible && flow_idx < cx.child_count() {
            cx.layout_child(flow_idx, assigned)?;
            cx.place_child(flow_idx, Origin::default())?;
            flow_idx += 1;
        }
        for &slot in &self.placements {
            if flow_idx >= cx.child_count() {
                break;
            }
            match slot {
                OverlaySlotLayout::Viewport => {
                    cx.layout_child(flow_idx, assigned)?;
                    cx.place_child(flow_idx, Origin::default())?;
                }
                OverlaySlotLayout::Centered => {
                    let measured = cx.measure_child(flow_idx, Query::AtMost(assigned.width))?;
                    let size = Size {
                        width: measured.size.width.min(assigned.width),
                        height: measured.size.height.min(assigned.height),
                    };
                    cx.layout_child(flow_idx, size)?;
                    cx.place_child(
                        flow_idx,
                        Origin {
                            x: (assigned.width - size.width) / 2.0,
                            y: (assigned.height - size.height) / 2.0,
                        },
                    )?;
                }
                OverlaySlotLayout::Anchored {
                    origin,
                    max_width,
                    max_height,
                    match_width,
                    min_width,
                } => {
                    let query = match_width.map_or(Query::AtMost(max_width), Query::Exact);
                    let measured = cx.measure_child(flow_idx, query)?;
                    let size = Size {
                        width: match_width.unwrap_or_else(|| {
                            measured
                                .size
                                .width
                                .max(min_width.unwrap_or(px(0.0)))
                                .min(max_width)
                        }),
                        height: measured.size.height.min(max_height),
                    };
                    cx.layout_child(flow_idx, size)?;
                    cx.place_child(flow_idx, origin)?;
                }
            }
            flow_idx += 1;
        }
        Ok(LayoutOutput {
            baseline: None,
            content: Size::default(),
        })
    }
}

#[derive(Default)]
pub(crate) struct OverlaySlot;

impl LayoutNode for OverlaySlot {
    fn measure(&mut self, cx: &mut MeasureContext<'_, '_>, query: Query) -> LayoutResult<Metrics> {
        if cx.child_count() == 0 {
            return Ok(Metrics {
                size: Size::default(),
                baseline: None,
            });
        }
        cx.measure_child(0, query)
    }

    fn layout(
        &mut self,
        cx: &mut LayoutContext<'_, '_>,
        assigned: Size,
    ) -> LayoutResult<LayoutOutput> {
        if cx.child_count() > 0 {
            cx.layout_child(0, assigned)?;
            cx.place_child(0, Origin::default())?;
        }
        Ok(LayoutOutput {
            baseline: None,
            content: assigned,
        })
    }

    fn inspect(
        &self,
        _inline_width: Option<crate::Pixels>,
    ) -> Option<crate::inspect::LayoutInspectInfo> {
        Some(crate::inspect::LayoutInspectInfo {
            kind: crate::inspect::InspectorNodeKind::Overlay,
            ..Default::default()
        })
    }
}

pub(crate) fn resolve_anchor_layout(
    anchor: SurfaceRect,
    overlay_size: Size,
    viewport: Size,
    options: &AnchorOptions,
) -> OverlaySlotLayout {
    let min_x = options.viewport_padding.min(viewport.width / 2.0);
    let max_x = (viewport.width - options.viewport_padding).max(min_x);
    let min_y = options.viewport_padding.min(viewport.height / 2.0);
    let max_y = (viewport.height - options.viewport_padding).max(min_y);

    let max_width = (max_x - min_x).max(px(0.0));
    let max_height = (max_y - min_y).max(px(0.0));
    let match_width = options
        .match_anchor_width
        .then_some(anchor.size.width.min(max_width));
    let min_width = (!options.match_anchor_width && options.min_anchor_width)
        .then_some(anchor.size.width.min(max_width));

    let eff_w = match_width
        .unwrap_or_else(|| overlay_size.width.max(min_width.unwrap_or(px(0.0))))
        .min(max_width);
    let eff_h = overlay_size.height.min(max_height);

    let align_coord = |start: Pixels, span: Pixels, extent: Pixels| match options.alignment {
        OverlayAlignment::Start => start,
        OverlayAlignment::Center => start + (span - extent) / 2.0,
        OverlayAlignment::End => start + span - extent,
    };

    let side_coord = |start: Pixels,
                      span: Pixels,
                      extent: Pixels,
                      min_edge: Pixels,
                      max_edge: Pixels,
                      after: bool| {
        let before = start - options.gap - extent;
        let beyond = start + span + options.gap;
        let space_before = start - options.gap - min_edge;
        let space_after = max_edge - (start + span + options.gap);
        if after {
            if !options.flip || beyond + extent <= max_edge {
                beyond
            } else if before >= min_edge || space_before > space_after {
                before
            } else {
                beyond
            }
        } else if !options.flip || before >= min_edge {
            before
        } else if beyond + extent <= max_edge || space_after > space_before {
            beyond
        } else {
            before
        }
    };

    let (mut x, mut y) = match options.placement {
        OverlayPlacement::Above | OverlayPlacement::Below => (
            align_coord(anchor.origin.x, anchor.size.width, eff_w),
            side_coord(
                anchor.origin.y,
                anchor.size.height,
                eff_h,
                min_y,
                max_y,
                options.placement == OverlayPlacement::Below,
            ),
        ),
        OverlayPlacement::Left | OverlayPlacement::Right => (
            side_coord(
                anchor.origin.x,
                anchor.size.width,
                eff_w,
                min_x,
                max_x,
                options.placement == OverlayPlacement::Right,
            ),
            align_coord(anchor.origin.y, anchor.size.height, eff_h),
        ),
    };

    if options.clamp {
        x = x.min((max_x - eff_w).max(min_x)).max(min_x);
        y = y.min((max_y - eff_h).max(min_y)).max(min_y);
    }

    OverlaySlotLayout::Anchored {
        origin: Origin { x, y },
        max_width,
        max_height,
        match_width,
        min_width,
    }
}
