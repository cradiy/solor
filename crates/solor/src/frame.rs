//! Immutable output of recording a mounted view.
use std::{
    cell::{Cell, OnceCell, RefCell},
    rc::{Rc, Weak},
    sync::Arc,
};

use anyhow::{Context as _, Result};

use crate::{
    ContentClip, Draw, Fill, Ink, Instance, Pixels, Rgba, Ui, ViewId,
    clip::NodeClips,
    element::MountedNode,
    layout::{Origin, Size},
    pointer::{GroupEvent, PaintEntry, PointerFrame},
    state::Runtime,
    style::Corners,
    text::Paragraph,
};

#[derive(Default)]
pub(super) struct FixedDraws {
    previous_peak: Cell<Option<usize>>,
    commands: OnceCell<FixedCommands>,
}

impl FixedDraws {
    pub(crate) fn clear_commands(&mut self) {
        self.commands.take();
    }
}

#[derive(Default)]
struct FixedCommands {
    runs: Vec<PaintRun>,
    primitives: Vec<FixedDraw>,
    colors: Vec<ColorDraw>,
    fills: Vec<Fill>,
    edges: Option<Rc<FixedEdges>>,
    live: RefCell<LivePaint>,
}

#[derive(Default)]
struct LivePaint {
    epoch: u64,
    slots: Vec<ReplaySlot>,
}

// Replay slots must not keep retired resources alive.
#[derive(Default, Clone)]
struct ReplaySlot(Option<Weak<[Draw]>>);

impl ReplaySlot {
    #[inline]
    fn replay(&mut self, draws: &mut Vec<Draw>) -> bool {
        let Some(commands) = self.0.as_ref().and_then(Weak::upgrade) else {
            self.0 = None;
            return false;
        };
        // Build a solid box in place without copying the full Draw payload.
        if let [
            Draw::Fill {
                clip,
                origin,
                size,
                fill: Fill::Solid(color),
                corner_radii,
                corner_curve,
            },
        ] = commands.as_ref()
        {
            draws.push(Draw::Fill {
                clip: clip.clone(),
                origin: *origin,
                size: *size,
                fill: Fill::Solid(*color),
                corner_radii: *corner_radii,
                corner_curve: *corner_curve,
            });
        } else {
            draws.extend_from_slice(&commands);
        }
        true
    }
}

struct ColorDraw {
    color: Rc<crate::element::BoundColor>,
    clip: Option<Arc<ContentClip>>,
    origin: Origin,
    size: Size,
    corner_radii: Corners<Pixels>,
    corner_curve: crate::CornerCurve,
}

impl ColorDraw {
    fn capture(body: &MountedNode, draws: &[Draw]) -> Option<Self> {
        let color = body.bound_color()?;
        let [
            Draw::Fill {
                clip,
                origin,
                size,
                corner_radii,
                corner_curve,
                ..
            },
        ] = draws
        else {
            return None;
        };
        Some(Self {
            color: color.clone(),
            clip: clip.clone(),
            origin: *origin,
            size: *size,
            corner_radii: *corner_radii,
            corner_curve: *corner_curve,
        })
    }
}

struct FixedEdges {
    prefix: usize,
    suffix: usize,
}

// Fixed ranges address cached commands. Live ranges address the matching geometry and replay slots.
enum PaintRun {
    Fixed(std::ops::Range<usize>),
    Live {
        entries: std::ops::Range<usize>,
        slots: std::ops::Range<usize>,
    },
    Colors(std::ops::Range<usize>),
}

impl FixedCommands {
    fn push(&mut self, run: PaintRun, boundary: bool) {
        if !boundary {
            match (self.runs.last_mut(), &run) {
                (Some(PaintRun::Fixed(prev)), PaintRun::Fixed(next))
                | (Some(PaintRun::Colors(prev)), PaintRun::Colors(next)) => {
                    prev.end = next.end;
                    return;
                }
                (
                    Some(PaintRun::Live {
                        entries: prev_entries,
                        slots: prev_slots,
                    }),
                    PaintRun::Live {
                        entries: next_entries,
                        slots: next_slots,
                    },
                ) => {
                    prev_entries.end = next_entries.end;
                    prev_slots.end = next_slots.end;
                    return;
                }
                _ => {}
            }
        }
        self.runs.push(run);
    }
}

// Keep large brushes out of the common text and solid background records.
struct FixedDraw {
    clip: Option<Arc<ContentClip>>,
    origin: Origin,
    size: Size,
    kind: FixedKind,
}

enum FixedKind {
    Label(Rc<Paragraph>, Ink),
    Solid(Rgba, Corners<Pixels>, crate::CornerCurve),
    Brush(usize, Corners<Pixels>, crate::CornerCurve),
}

impl FixedDraw {
    fn capture(commands: &[Draw], fills: &mut Vec<Fill>) -> Option<Self> {
        let (clip, origin, size, kind) = match commands {
            [
                Draw::Text {
                    clip,
                    origin,
                    size,
                    paragraph,
                    span: None,
                    cell_style: None,
                    color,
                },
            ] => (
                clip,
                origin,
                size,
                FixedKind::Label(paragraph.clone(), color.clone()),
            ),
            [
                Draw::Fill {
                    clip,
                    origin,
                    size,
                    fill,
                    corner_radii,
                    corner_curve,
                },
            ] => {
                let kind = match fill {
                    Fill::Solid(color) => FixedKind::Solid(*color, *corner_radii, *corner_curve),
                    _ => {
                        let index = fills.len();
                        fills.push(fill.clone());
                        FixedKind::Brush(index, *corner_radii, *corner_curve)
                    }
                };
                (clip, origin, size, kind)
            }
            _ => return None,
        };
        Some(Self {
            clip: clip.clone(),
            origin: *origin,
            size: *size,
            kind,
        })
    }

    #[inline(always)]
    fn draw(&self, fills: &[Fill]) -> Draw {
        let clip = self.clip.clone();
        let origin = self.origin;
        let size = self.size;
        let (fill, corner_radii, corner_curve) = match &self.kind {
            FixedKind::Label(paragraph, color) => {
                return Draw::Text {
                    clip,
                    origin,
                    size,
                    paragraph: paragraph.clone(),
                    span: None,
                    cell_style: None,
                    color: color.clone(),
                };
            }
            FixedKind::Solid(color, radii, curve) => (Fill::Solid(*color), *radii, *curve),
            FixedKind::Brush(index, radii, curve) => (fills[*index].clone(), *radii, *curve),
        };
        Draw::Fill {
            clip,
            origin,
            size,
            fill,
            corner_radii,
            corner_curve,
        }
    }
}

/// Commands in view-local logical coordinates and the matching pointer geometry.
pub struct ViewFrame {
    #[cfg(feature = "svg-raster")]
    pub(crate) zoom: Cell<crate::raster::svg::PreparedSvg>,
    pub(crate) sequence: Option<std::num::NonZeroU64>,
    pub(crate) submission: Option<Rc<Cell<Option<crate::platform::SubmissionTiming>>>>,
    draws: Vec<Draw>,
    pointer: PointerFrame,
    next_frame: bool,
    fixed_edges: Option<Rc<FixedEdges>>,
    text_selection: Option<crate::text::TextSelectionBounds>,
    warm_layer_shaders: Vec<crate::LayerShader>,
}

impl ViewFrame {
    /// Matches a mounted window's frame token. Direct recordings have no sequence.
    pub fn sequence(&self) -> Option<u64> {
        self.sequence.map(std::num::NonZeroU64::get)
    }

    /// Returns the visible insertion point for input method placement.
    pub fn caret_bounds(&self) -> Option<crate::text::CaretBounds> {
        self.text_selection?.head
    }

    pub(crate) fn text_selection_bounds(&self) -> Option<crate::text::TextSelectionBounds> {
        self.text_selection
    }

    /// Returns commands in paint order, with each parent before its children.
    pub fn draws(&self) -> &[Draw] {
        &self.draws
    }

    /// Edits the commands for host-specific presentation and invalidates retained draw identities.
    #[doc(hidden)]
    pub fn draws_mut(&mut self) -> &mut [Draw] {
        self.fixed_edges = None;
        &mut self.draws
    }

    /// Counts leading and trailing commands guaranteed identical in both recordings.
    /// The two runs do not overlap. Commands between them may need comparison.
    pub fn common_draw_edges(&self, other: &Self) -> (usize, usize) {
        if let (Some(a), Some(b)) = (&self.fixed_edges, &other.fixed_edges)
            && Rc::ptr_eq(a, b)
        {
            (a.prefix, a.suffix)
        } else {
            (0, 0)
        }
    }

    /// Returns the hit geometry for submission while retaining this recording.
    pub fn pointer_frame(&self) -> &PointerFrame {
        &self.pointer
    }

    /// Whether a painted element requested a subsequent host-paced frame.
    pub fn requests_animation_frame(&self) -> bool {
        self.next_frame
    }

    /// Layer-pair shaders requested by mounted hosts (such as [`crate::SnapshotTransition`]) for
    /// eager GPU pipeline compilation.
    pub fn warm_layer_shaders(&self) -> &[crate::LayerShader] {
        &self.warm_layer_shaders
    }

    /// Separates the recorded commands for retention from the hit geometry for submission.
    pub fn into_parts(self) -> (Vec<Draw>, PointerFrame) {
        (self.draws, self.pointer)
    }

    /// Takes the hit geometry for acceptance after successful presentation.
    pub fn into_pointer_frame(self) -> PointerFrame {
        self.pointer
    }
}

#[derive(Clone, Copy)]
enum SnapshotSecondReuse {
    None,
    Only(crate::NodeId),
    Any,
}

impl SnapshotSecondReuse {
    fn allows(self, owner: crate::NodeId) -> bool {
        match self {
            Self::None => false,
            Self::Only(id) => id == owner,
            Self::Any => true,
        }
    }
}

struct OpenGroup {
    pair_inputs: Option<(usize, Option<usize>)>,
    reused_second: Option<Rc<Vec<Draw>>>,
    child_requested_frame: bool,
    start: usize,
    owner: crate::NodeId,
    clip: Option<Arc<ContentClip>>,
    transform: Option<crate::Transform2D>,
}

/// Wraps completed subtrees after their individual commands have been cached.
struct PaintGroups<'a> {
    events: &'a [(usize, GroupEvent)],
    stack: Vec<OpenGroup>,
    peak: usize,
    warm_layer_shaders: Vec<crate::LayerShader>,
    layout_epoch: u64,
    snapshot_reuse: SnapshotSecondReuse,
}

impl PaintGroups<'_> {
    fn mark_child_frame_request(&mut self) {
        for group in &mut self.stack {
            if group.pair_inputs.is_some() {
                group.child_requested_frame = true;
            }
        }
    }

    // A replay run cannot cross a layer boundary, even when neither side paints a layer owner.
    fn advance(&mut self, index: usize, instance: &Instance, draws: &mut Vec<Draw>) -> bool {
        let pending = self.events.len();
        self.advance_with_skip(index, instance, draws, false);
        self.events.len() != pending
    }

    fn advance_with_skip(
        &mut self,
        index: usize,
        instance: &Instance,
        draws: &mut Vec<Draw>,
        allow_skip: bool,
    ) -> Option<usize> {
        while let Some(((at, event), rest)) = self.events.split_first() {
            if *at > index {
                break;
            }
            self.events = rest;
            match event {
                GroupEvent::Open {
                    node,
                    clip,
                    transform,
                } => {
                    if let Some(host) = instance
                        .bodies
                        .get(node)
                        .and_then(|body| body.snapshot_host.as_ref())
                    {
                        host.append_warm_shaders(&mut self.warm_layer_shaders);
                    }
                    self.stack.push(OpenGroup {
                        pair_inputs: None,
                        reused_second: None,
                        child_requested_frame: false,
                        start: draws.len(),
                        owner: *node,
                        clip: clip.clone(),
                        transform: *transform,
                    });
                }
                GroupEvent::PairInputs => {
                    let group = self.stack.last_mut().expect("open layer pair");
                    group.pair_inputs = Some((draws.len(), None));
                    if allow_skip
                        && self.snapshot_reuse.allows(group.owner)
                        && let Some(Draw::LayerPair {
                            snapshot_key: Some(key),
                            ..
                        }) = draws[group.start..].last()
                        && let Some(host) = instance
                            .bodies
                            .get(&group.owner)
                            .and_then(|body| body.snapshot_host.as_ref())
                        && let Some(cached_second) = host.cached_second_for(*key, self.layout_epoch)
                    {
                        let mut depth = 0usize;
                        let mut close_pos = None;
                        for (pos, (ev_at, ev)) in self.events.iter().enumerate() {
                            match ev {
                                GroupEvent::Open { .. } => depth += 1,
                                GroupEvent::Close if depth == 0 => {
                                    close_pos = Some((pos, *ev_at));
                                    break;
                                }
                                GroupEvent::Close => depth -= 1,
                                _ => {}
                            }
                        }
                        if let Some((pos, close_at)) = close_pos {
                            group.reused_second = Some(cached_second);
                            self.events = &self.events[pos..];
                            if close_at > index {
                                return Some(close_at);
                            }
                        }
                    }
                }
                GroupEvent::SecondInput => {
                    if let Some((_, split)) =
                        self.stack.last_mut().and_then(|g| g.pair_inputs.as_mut())
                    {
                        *split = Some(draws.len());
                    }
                }
                GroupEvent::Close => {
                    let group = self.stack.pop().expect("paired subtree boundaries");
                    // Closing a group moves its children out of the recording buffer.
                    self.peak = self.peak.max(draws.len());
                    if let Some((start, split)) = group.pair_inputs
                        && start > group.start
                    {
                        let second = draws.split_off(split.unwrap_or(draws.len()));
                        let first = draws.split_off(start);
                        match draws[group.start..].last_mut() {
                            Some(
                                Draw::Bloom { content, .. }
                                | Draw::ProgressiveBlur { content, .. }
                                | Draw::Pixelate { content, .. },
                            ) => *content = first,
                            Some(Draw::LayerPair {
                                inputs,
                                snapshot_key,
                                ..
                            }) => {
                                if let Some(key) = *snapshot_key
                                    && let Some(host) = instance
                                        .bodies
                                        .get(&group.owner)
                                        .and_then(|body| body.snapshot_host.as_ref())
                                    && let Some(old_draws) = host.old_draws_for(key)
                                {
                                    let second_rc = match group.reused_second {
                                        Some(reused) => reused,
                                        None => {
                                            let second_rc = Rc::new(first);
                                            host.store_second_for(
                                                key,
                                                self.layout_epoch,
                                                (!group.child_requested_frame)
                                                    .then(|| Rc::clone(&second_rc)),
                                            );
                                            second_rc
                                        }
                                    };
                                    *inputs = [old_draws, second_rc];
                                } else {
                                    *inputs = [Rc::new(first), Rc::new(second)];
                                }
                            }
                            Some(Draw::Masked { mask, content, .. }) => {
                                *mask = first;
                                *content = second;
                            }
                            _ => {}
                        }
                    }
                    let node = &instance.bodies[&group.owner];
                    wrap_group(
                        draws,
                        group.start,
                        node.alpha(),
                        node.gradient_map.as_ref(),
                        node.blend_mode,
                        group.clip,
                        group.transform,
                    );
                }
            }
        }
        None
    }
}

pub(super) fn wrap_group(
    draws: &mut Vec<Draw>,
    start: usize,
    alpha: u8,
    gradient_map: Option<&crate::GradientMap>,
    blend_mode: crate::BlendMode,
    clip: Option<Arc<ContentClip>>,
    transform: Option<crate::Transform2D>,
) {
    if alpha == 0 || transform.is_some_and(|t| !t.is_invertible()) {
        draws.truncate(start);
    } else if (alpha < 255
        || gradient_map.is_some()
        || transform.is_some()
        || blend_mode != crate::BlendMode::Normal)
        && start < draws.len()
    {
        let children = draws.split_off(start);
        draws.push(Draw::Group {
            clip,
            transform,
            gradient_map: gradient_map.cloned(),
            blend_mode,
            alpha,
            draws: children,
        });
    }
}

/// Shifts each element's local primitive origin to view coordinates (clips are already view-space).
fn translate_draws(draws: &mut [Draw], offset: Origin) -> Result<()> {
    for draw in draws {
        let origin = match draw {
            Draw::ProgressiveBlur {
                origin, content, ..
            }
            | Draw::Pixelate {
                origin, content, ..
            }
            | Draw::Bloom {
                origin, content, ..
            } => {
                translate_draws(content, offset)?;
                origin
            }
            Draw::LayerPair { origin, inputs, .. } => {
                for input in inputs {
                    translate_draws(Rc::make_mut(input).as_mut_slice(), offset)?;
                }
                origin
            }
            Draw::Masked { mask, content, .. } => {
                translate_draws(mask, offset)?;
                translate_draws(content, offset)?;
                continue;
            }
            Draw::Group { draws, .. } => {
                translate_draws(draws, offset)?;
                continue;
            }
            Draw::WavyUnderline { origin, .. }
            | Draw::BackdropEffect { origin, .. }
            | Draw::BackdropBlur { origin, .. }
            | Draw::Shadow { origin, .. }
            | Draw::Border { origin, .. }
            | Draw::Host { origin, .. }
            | Draw::ImageBatch { origin, .. }
            | Draw::Fill { origin, .. }
            | Draw::Polygon { origin, .. }
            | Draw::Polyline { origin, .. }
            | Draw::Svg { origin, .. }
            | Draw::Text { origin, .. } => origin,
        };
        *origin = offset
            .checked_add(*origin)
            .context("paint origin outside layout range")?;
    }
    Ok(())
}

struct CachedOccluder {
    run_index: usize,
    in_run_offset: usize,
    paint_index: usize,
    live_offset: usize,
    event_cursor: usize,
}

fn corners_are_square(radii: Corners<Pixels>) -> bool {
    radii.top_left.get() <= 0.0
        && radii.top_right.get() <= 0.0
        && radii.bottom_right.get() <= 0.0
        && radii.bottom_left.get() <= 0.0
}

fn is_opaque_fill(fill: &Fill) -> bool {
    match fill {
        Fill::Solid(color) => color.alpha == 255,
        Fill::Gradient(gradient) => {
            gradient.alpha_multiplier() >= 1.0
                && !gradient.stops().is_empty()
                && gradient.stops().iter().all(|stop| stop.color.alpha == 255)
        }
        _ => false,
    }
}

fn clip_covers_logical_viewport(clip: Option<&ContentClip>, viewport: Size) -> bool {
    let Some(clip) = clip else {
        return true;
    };
    clip.rounded.is_none()
        && clip
            .x
            .as_ref()
            .is_none_or(|r| r.start.get() <= 0.0 && r.end.get() >= viewport.width.get())
        && clip
            .y
            .as_ref()
            .is_none_or(|r| r.start.get() <= 0.0 && r.end.get() >= viewport.height.get())
}

fn covers_logical_viewport(
    origin: Origin,
    size: Size,
    clip: Option<&ContentClip>,
    viewport: Size,
) -> bool {
    if viewport.width.get() <= 0.0 || viewport.height.get() <= 0.0 {
        return false;
    }
    origin.x.get() <= 0.0
        && origin.y.get() <= 0.0
        && origin.x.get() + size.width.get() >= viewport.width.get()
        && origin.y.get() + size.height.get() >= viewport.height.get()
        && clip_covers_logical_viewport(clip, viewport)
}

fn clip_covers_physical_target(
    clip: Option<&ContentClip>,
    scale: crate::raster::RasterScale,
    target: crate::raster::Clip,
) -> bool {
    let Some(clip) = clip else {
        return true;
    };
    let s = scale.0;
    clip.rounded.is_none()
        && clip.x.as_ref().is_none_or(|r| {
            f64::from(r.start) * s <= target.left as f64
                && f64::from(r.end) * s >= target.right as f64
        })
        && clip.y.as_ref().is_none_or(|r| {
            f64::from(r.start) * s <= target.top as f64
                && f64::from(r.end) * s >= target.bottom as f64
        })
}

fn covers_physical_target(
    origin: Origin,
    size: Size,
    clip: Option<&ContentClip>,
    scale: crate::raster::RasterScale,
    target: crate::raster::Clip,
) -> bool {
    if target.empty() {
        return false;
    }
    let s = scale.0;
    let left = f64::from(origin.x) * s;
    let top = f64::from(origin.y) * s;
    let right = (f64::from(origin.x) + f64::from(size.width)) * s;
    let bottom = (f64::from(origin.y) + f64::from(size.height)) * s;
    left <= target.left as f64
        && top <= target.top as f64
        && right >= target.right as f64
        && bottom >= target.bottom as f64
        && clip_covers_physical_target(clip, scale, target)
}

fn uses_alpha_reducing_blend(draw: &Draw) -> bool {
    match draw {
        Draw::Group {
            blend_mode, draws, ..
        } => {
            *blend_mode == crate::BlendMode::DestinationOut
                || draws.iter().any(uses_alpha_reducing_blend)
        }
        Draw::Masked { .. } => true,
        _ => false,
    }
}

fn draw_occludes_logical_viewport(draw: &Draw, viewport: Size) -> bool {
    match draw {
        Draw::Fill {
            clip,
            origin,
            size,
            fill,
            corner_radii,
            ..
        } => {
            is_opaque_fill(fill)
                && corners_are_square(*corner_radii)
                && covers_logical_viewport(*origin, *size, clip.as_deref(), viewport)
        }
        Draw::Group {
            clip,
            transform: None,
            alpha: 255,
            gradient_map: None,
            blend_mode: crate::BlendMode::Normal,
            draws,
        } => {
            clip_covers_logical_viewport(clip.as_deref(), viewport)
                && draws
                    .iter()
                    .rposition(|child| draw_occludes_logical_viewport(child, viewport))
                    .is_some_and(|pos| !draws[pos + 1..].iter().any(uses_alpha_reducing_blend))
        }
        _ => false,
    }
}

fn draw_occludes_physical_target(
    draw: &Draw,
    scale: crate::raster::RasterScale,
    target: crate::raster::Clip,
) -> bool {
    match draw {
        Draw::Fill {
            clip,
            origin,
            size,
            fill,
            corner_radii,
            ..
        } => {
            is_opaque_fill(fill)
                && corners_are_square(*corner_radii)
                && covers_physical_target(*origin, *size, clip.as_deref(), scale, target)
        }
        Draw::Group {
            clip,
            transform: None,
            alpha: 255,
            gradient_map: None,
            blend_mode: crate::BlendMode::Normal,
            draws,
        } => {
            clip_covers_physical_target(clip.as_deref(), scale, target)
                && draws
                    .iter()
                    .rposition(|child| draw_occludes_physical_target(child, scale, target))
                    .is_some_and(|pos| !draws[pos + 1..].iter().any(uses_alpha_reducing_blend))
        }
        _ => false,
    }
}

/// Returns the first top-level draw index that can contribute visible pixels inside `target`.
///
/// Any top-level command preceding a square-cornered, unclipped opaque cover of `target` is
/// completely occluded and may be skipped during rendering.
pub fn visible_draw_start(
    draws: &[Draw],
    scale: crate::raster::RasterScale,
    target: crate::raster::Clip,
) -> usize {
    if target.empty() || !scale.0.is_finite() || scale.0 <= 0.0 {
        return 0;
    }
    draws
        .iter()
        .rposition(|draw| draw_occludes_physical_target(draw, scale, target))
        .unwrap_or(0)
}

fn find_cached_occluder(
    commands: &FixedCommands,
    slots: &[ReplaySlot],
    events: &[(usize, GroupEvent)],
    state: &Runtime<()>,
    viewport: Size,
) -> Option<CachedOccluder> {
    if viewport.width.get() <= 0.0 || viewport.height.get() <= 0.0 {
        return None;
    }
    let mut event_cursor = 0usize;
    let mut group_depth = 0usize;
    let mut paint_index = 0usize;
    let mut live_cursor = 0usize;
    let mut last: Option<CachedOccluder> = None;
    for (run_index, run) in commands.runs.iter().enumerate() {
        while event_cursor < events.len() && events[event_cursor].0 <= paint_index {
            match events[event_cursor].1 {
                GroupEvent::Open { .. } => group_depth += 1,
                GroupEvent::Close => group_depth = group_depth.saturating_sub(1),
                _ => {}
            }
            event_cursor += 1;
        }
        let run_len = match run {
            PaintRun::Fixed(r) | PaintRun::Colors(r) => r.len(),
            PaintRun::Live { slots, .. } => slots.len(),
        };
        if group_depth == 0 {
            match run {
                PaintRun::Fixed(range) => {
                    let slice = &commands.primitives[range.clone()];
                    if let Some(offset) = slice.iter().rposition(|cmd| {
                        let (opaque, radii) = match &cmd.kind {
                            FixedKind::Solid(color, radii, _) => (color.alpha == 255, *radii),
                            FixedKind::Brush(index, radii, _) => {
                                (is_opaque_fill(&commands.fills[*index]), *radii)
                            }
                            FixedKind::Label(..) => (false, Corners::default()),
                        };
                        opaque
                            && corners_are_square(radii)
                            && covers_logical_viewport(
                                cmd.origin,
                                cmd.size,
                                cmd.clip.as_deref(),
                                viewport,
                            )
                    }) {
                        last = Some(CachedOccluder {
                            run_index,
                            in_run_offset: offset,
                            paint_index: paint_index + offset,
                            live_offset: live_cursor,
                            event_cursor,
                        });
                    }
                }
                PaintRun::Colors(range) => {
                    let slice = &commands.colors[range.clone()];
                    if let Some(offset) = slice.iter().rposition(|cmd| {
                        cmd.color
                            .sample(state)
                            .is_some_and(|color| color.alpha == 255)
                            && corners_are_square(cmd.corner_radii)
                            && covers_logical_viewport(
                                cmd.origin,
                                cmd.size,
                                cmd.clip.as_deref(),
                                viewport,
                            )
                    }) {
                        last = Some(CachedOccluder {
                            run_index,
                            in_run_offset: offset,
                            paint_index: paint_index + offset,
                            live_offset: live_cursor,
                            event_cursor,
                        });
                    }
                }
                PaintRun::Live {
                    slots: live_range, ..
                } => {
                    let slice = &slots[live_range.clone()];
                    if let Some(offset) = slice.iter().rposition(|slot| {
                        slot.0.as_ref().and_then(Weak::upgrade).is_some_and(|cmds| {
                            cmds.iter()
                                .rposition(|draw| draw_occludes_logical_viewport(draw, viewport))
                                .is_some_and(|pos| {
                                    !cmds[pos + 1..].iter().any(uses_alpha_reducing_blend)
                                })
                        })
                    }) {
                        last = Some(CachedOccluder {
                            run_index,
                            in_run_offset: offset,
                            paint_index: paint_index + offset,
                            live_offset: live_range.start + offset,
                            event_cursor,
                        });
                    }
                }
            }
        }
        paint_index += run_len;
        if let PaintRun::Live { slots, .. } = run {
            live_cursor = slots.end;
        }
    }
    last.filter(|occluder| occluder.paint_index > 0)
}

/// Compares retained commands for damage tracking. Shaped paragraphs must
/// share the same allocation so comparison does not walk every glyph.
pub fn same_draw(a: &Draw, b: &Draw) -> bool {
    match (a, b) {
        (
            Draw::Group {
                clip,
                transform,
                alpha,
                gradient_map,
                blend_mode,
                draws,
            },
            Draw::Group {
                clip: other_clip,
                transform: other_transform,
                alpha: other,
                blend_mode: other_mode,
                gradient_map: other_map,
                draws: children,
            },
        ) => {
            clip == other_clip
                && transform == other_transform
                && alpha == other
                && blend_mode == other_mode
                && gradient_map == other_map
                && draws.len() == children.len()
                && draws.iter().zip(children).all(|(a, b)| same_draw(a, b))
        }
        (
            Draw::Text {
                origin,
                size,
                color,
                paragraph,
                span,
                cell_style,
                clip,
            },
            Draw::Text {
                origin: at,
                size: extent,
                color: ink,
                paragraph: shaped,
                span: other_span,
                cell_style: other_style,
                clip: other_clip,
            },
        ) => {
            origin == at
                && size == extent
                && color == ink
                && clip == other_clip
                && span == other_span
                && cell_style == other_style
                && Rc::ptr_eq(paragraph, shaped)
        }
        (
            Draw::LayerPair {
                clip,
                origin,
                size,
                shader,
                params,
                cpu,
                snapshot_key,
                inputs,
            },
            Draw::LayerPair {
                clip: other_clip,
                origin: other_origin,
                size: other_size,
                shader: other_shader,
                params: other_params,
                cpu: other_cpu,
                snapshot_key: other_key,
                inputs: other_inputs,
            },
        ) => {
            clip == other_clip
                && origin == other_origin
                && size == other_size
                && shader == other_shader
                && params == other_params
                && cpu == other_cpu
                && snapshot_key == other_key
                && inputs
                    .iter()
                    .zip(other_inputs)
                    .all(|(lhs, rhs)| Rc::ptr_eq(lhs, rhs) || lhs == rhs)
        }
        _ => a == b,
    }
}

/// Shifts already-recorded view-space primitives, clips, and nested group transforms for offscreen rendering.
pub fn shift_draws(draws: &mut [Draw], offset: Origin) -> Result<()> {
    for draw in draws {
        match draw {
            Draw::ProgressiveBlur {
                origin,
                clip,
                content,
                ..
            }
            | Draw::Pixelate {
                origin,
                clip,
                content,
                ..
            }
            | Draw::Bloom {
                origin,
                clip,
                content,
                ..
            } => {
                if let Some(c) = clip {
                    *c = Arc::new(c.translate(offset)?);
                }
                *origin = offset
                    .checked_add(*origin)
                    .context("invalid subtree effect origin")?;
                shift_draws(content, offset)?;
            }
            Draw::LayerPair {
                origin,
                clip,
                inputs,
                ..
            } => {
                if let Some(c) = clip {
                    *c = Arc::new(c.translate(offset)?);
                }
                *origin = offset
                    .checked_add(*origin)
                    .context("invalid layer origin")?;
                for input in inputs {
                    shift_draws(Rc::make_mut(input).as_mut_slice(), offset)?;
                }
            }
            Draw::Masked {
                clip,
                mask,
                content,
            } => {
                if let Some(c) = clip {
                    *c = Arc::new(c.translate(offset)?);
                }
                shift_draws(mask, offset)?;
                shift_draws(content, offset)?;
            }
            Draw::Group {
                clip,
                transform,
                draws,
                ..
            } => {
                if let Some(c) = clip {
                    *c = Arc::new(c.translate(offset)?);
                }
                if let Some(t) = transform {
                    *t = t.translate_origin(offset);
                }
                shift_draws(draws, offset)?;
            }
            Draw::WavyUnderline { clip, origin, .. }
            | Draw::BackdropEffect { clip, origin, .. }
            | Draw::BackdropBlur { clip, origin, .. }
            | Draw::Shadow { clip, origin, .. }
            | Draw::Border { clip, origin, .. }
            | Draw::Host { clip, origin, .. }
            | Draw::ImageBatch { clip, origin, .. }
            | Draw::Fill { clip, origin, .. }
            | Draw::Polygon { clip, origin, .. }
            | Draw::Polyline { clip, origin, .. }
            | Draw::Svg { clip, origin, .. }
            | Draw::Text { clip, origin, .. } => {
                if let Some(c) = clip {
                    *c = Arc::new(c.translate(offset)?);
                }
                *origin = offset
                    .checked_add(*origin)
                    .context("paint origin outside layout range")?;
            }
        }
    }
    Ok(())
}

pub(super) struct CachedPaint {
    draws: Rc<[Draw]>,
    offset: Origin,
    clips: NodeClips,
    measures: usize,
    layouts: usize,
    verified_epoch: Cell<Option<u64>>,
}

impl CachedPaint {
    fn refill(&mut self, draws: &[Draw]) -> Option<Rc<[Draw]>> {
        if self.draws.len() != draws.len() {
            return None;
        }
        Rc::get_mut(&mut self.draws)?.clone_from_slice(draws);
        Some(self.draws.clone())
    }

    pub(super) fn recycle(&mut self) -> bool {
        // Keep only resource-free fills with no live replay slots.
        if Rc::weak_count(&self.draws) != 0
            || !self.draws.iter().all(|draw| {
                matches!(
                    draw,
                    Draw::Fill {
                        clip: None,
                        fill: Fill::Solid(_),
                        ..
                    }
                )
            })
        {
            return false;
        }
        self.clips = NodeClips::default();
        self.verified_epoch.set(None);
        true
    }
}

impl Instance {
    fn replay_commands(
        &self,
        id: crate::NodeId,
        offset: Origin,
        clips: &NodeClips,
        draws: &mut Vec<Draw>,
        slot: Option<&mut ReplaySlot>,
    ) -> bool {
        let paint = self.repaints.borrow();
        let Some(saved) = paint.commands.get(&id) else {
            return false;
        };
        let Some(epoch) = saved.verified_epoch.get() else {
            return false;
        };
        if epoch != paint.layout_epoch {
            // Custom elements may update paint data while measuring or placing, even at the same size.
            let Ok(counts) = self.scene.node_counts(id) else {
                return false;
            };
            if counts.measures != saved.measures
                || counts.layouts != saved.layouts
                || offset != saved.offset
                || *clips != saved.clips
            {
                return false;
            }
            saved.verified_epoch.set(Some(paint.layout_epoch));
        }
        if let Some(slot) = slot {
            slot.0 = Some(Rc::downgrade(&saved.draws));
        }
        draws.extend_from_slice(&saved.draws);
        true
    }

    fn cache_paint(
        &self,
        id: crate::NodeId,
        offset: Origin,
        clips: &NodeClips,
        draws: &[Draw],
    ) -> Result<()> {
        let counts = self.scene.node_counts(id)?;
        let mut paint = self.repaints.borrow_mut();
        let epoch = paint.layout_epoch;
        let mut entry = paint.commands.entry(id);
        let buffer = match &mut entry {
            std::collections::hash_map::Entry::Occupied(saved) => saved.get_mut().refill(draws),
            std::collections::hash_map::Entry::Vacant(_) => None,
        };
        let cached = CachedPaint {
            draws: buffer.unwrap_or_else(|| match draws {
                [draw] => Rc::new([draw.clone()]),
                _ => draws.into(),
            }),
            offset,
            clips: clips.clone(),
            measures: counts.measures,
            layouts: counts.layouts,
            verified_epoch: Cell::new(Some(epoch)),
        };
        entry.insert_entry(cached);
        Ok(())
    }
    #[inline]
    fn paint_at(
        &self,
        entry: &PaintEntry<'_>,
        state: &mut Runtime<()>,
        draws: &mut Vec<Draw>,
        slot: Option<&mut ReplaySlot>,
    ) -> Result<bool> {
        let (area, clips) = entry.placement();
        if let Some(rows) = entry.rows() {
            for (node, bounds) in rows {
                self.paint_node(node, (bounds, clips), true, state, draws, None)?;
            }
            return Ok(false);
        }
        self.paint_node(
            entry.node(),
            (area, clips),
            entry.has_dynamic_clip(),
            state,
            draws,
            slot,
        )
    }

    #[inline]
    fn paint_node(
        &self,
        node: crate::NodeId,
        (area, clips): (crate::platform::SurfaceRect, &NodeClips),
        dynamic_clip: bool,
        state: &mut Runtime<()>,
        draws: &mut Vec<Draw>,
        slot: Option<&mut ReplaySlot>,
    ) -> Result<bool> {
        if self.replay_commands(node, area.origin, clips, draws, slot) {
            return Ok(false);
        }
        let body = &self.bodies[&node];
        if dynamic_clip
            && body.frame_paint.is_fixed_draw()
            && let Some(clip) = &clips.inherited
            && !body.intersects_clip(self, area, clip)?
        {
            return Ok(false);
        }
        body.record_at(area.origin, clips, dynamic_clip, self, state, draws)
    }
}

impl MountedNode {
    fn record_at(
        &self,
        offset: Origin,
        clips: &NodeClips,
        dynamic_clip: bool,
        instance: &Instance,
        state: &mut Runtime<()>,
        draws: &mut Vec<Draw>,
    ) -> Result<bool> {
        let start = draws.len();
        let painted = self
            .paint(instance, state, Some((clips, offset)), draws)
            .and_then(|next_frame| {
                translate_draws(&mut draws[start..], offset)?;
                Ok(next_frame)
            });
        // Reads made before a failure can invalidate the empty paint and let it recover.
        let observed = if self.frame_paint.is_fixed_draw() {
            Ok(())
        } else {
            instance.observe_paint(self, state)
        };
        let next_frame = match (painted, observed) {
            (Ok(next_frame), Ok(())) => next_frame,
            (Err(error), _) | (_, Err(error)) => {
                draws.truncate(start);
                instance.repaints.borrow_mut().forget_commands(self.id);
                instance.cache_paint(self.id, offset, clips, &[])?;
                log::warn!("painting element {:?}: {error:#}", self.id);
                return Ok(false);
            }
        };
        let retained_color = !dynamic_clip && !self.reflow_box && self.bound_color().is_some();
        if !self.frame_paint.is_fixed_draw() && !retained_color {
            if next_frame {
                instance.repaints.borrow_mut().commands.remove(&self.id);
            } else {
                instance.cache_paint(self.id, offset, clips, &draws[start..])?;
            }
        }
        Ok(next_frame)
    }
}

impl Ui {
    /// Advances the live frame listeners from the last accepted view snapshot.
    /// Pending input updates are flushed first so retired or hidden listeners do not run.
    /// Hosts call this once per delivered frame opportunity, before recording its successor.
    pub fn dispatch_frame(&mut self, view: ViewId, now: std::time::Duration) -> Result<()> {
        if self.has_pending_bindings() {
            self.flush()?;
        }
        self.advance_touch_fling(view, now)?;
        let instance = self
            .instances
            .get_mut(&view)
            .context("frame view is no longer mounted")?;
        instance
            .transitions
            .dimensions
            .advance(now, |(id, dimension), value| {
                Ok(instance
                    .scene
                    .set_dimension(id, dimension, value.clamp_non_negative())?)
            })?;
        instance.transitions.gaps.advance(now, |id, value| {
            instance.scene.set_flex_gap(id, value.max(crate::px(0.0)))
        })?;
        instance
            .transitions
            .flex_factors
            .advance(now, |(id, factor), value| {
                Ok(instance.scene.set_flex_factor(id, factor, value.max(0.0))?)
            })?;
        instance
            .transitions
            .box_edges
            .advance_with_data(now, |(id, kind), value, apply| {
                let value = crate::Edges {
                    top: value.top.max(crate::px(0.0)),
                    right: value.right.max(crate::px(0.0)),
                    bottom: value.bottom.max(crate::px(0.0)),
                    left: value.left.max(crate::px(0.0)),
                };
                if let Some(insets) = apply(&mut instance.scene, id, kind, value)? {
                    let node = instance
                        .bodies
                        .get_mut(&id)
                        .expect("mounted transition owner");
                    if kind == crate::styled_body::BoxEdges::Border {
                        node.set_border_widths(value);
                    }
                    if let Some(handlers) = node.handlers.as_mut() {
                        handlers.padding = insets;
                        instance.pointer.invalidate_geometry();
                    }
                    instance.repaints.borrow_mut().invalidate(id);
                }
                Ok(())
            })?;
        instance
            .transitions
            .margins
            .advance_with_data(now, |id, margins, apply| {
                Ok(apply(&mut instance.scene, id, margins)?)
            })?;
        let mut clip_changed = false;
        instance.transitions.radii.advance_with_completion(
            now,
            |id, radii, final_radii, finished| {
                let radii = if finished {
                    final_radii
                } else {
                    crate::style::Corners {
                        top_left: radii.top_left.max(crate::px(0.0)),
                        top_right: radii.top_right.max(crate::px(0.0)),
                        bottom_right: radii.bottom_right.max(crate::px(0.0)),
                        bottom_left: radii.bottom_left.max(crate::px(0.0)),
                    }
                };
                let node = instance
                    .bodies
                    .get_mut(&id)
                    .expect("mounted transition owner");
                if node.set_corner_radii(radii) {
                    clip_changed |= node.overflow_clip.x && node.overflow_clip.y;
                    instance.repaints.borrow_mut().invalidate(id);
                }
                Ok(())
            },
        )?;
        instance.transitions.shadows.advance(now, |id, layers| {
            let node = instance
                .bodies
                .get_mut(&id)
                .expect("mounted transition owner");
            if node.set_shadows(layers) {
                instance.repaints.borrow_mut().invalidate(id);
            }
            Ok(())
        })?;
        if clip_changed {
            instance.invalidate_geometry();
        }
        instance.transitions.transforms.advance(now, |id, ops| {
            let node = instance
                .bodies
                .get_mut(&id)
                .expect("mounted transition owner");
            let spec = node.transform.as_mut().expect("active transform");
            if spec.ops != ops {
                if ops.is_empty() {
                    node.transform = None;
                    instance.repaints.borrow_mut().recheck_clips();
                } else {
                    spec.ops = ops;
                }
                instance.pointer.invalidate_geometry();
                instance.semantic_state.mark_structure_dirty();
                instance.repaints.borrow_mut().dirty.insert(id);
            }
            Ok(())
        })?;
        instance.transitions.opacity.advance(now, |id, opacity| {
            let opacity = opacity.clamp(0.0, 1.0);
            let node = instance
                .bodies
                .get_mut(&id)
                .expect("mounted transition owner");
            let was_group = node.is_group();
            let previous = node.alpha();
            node.opacity = opacity;
            let alpha = node.alpha();
            if previous != alpha {
                instance.repaints.borrow_mut().dirty.insert(id);
                if was_group != node.is_group() {
                    instance.pointer.invalidate_geometry();
                }
            }
            Ok(())
        })?;
        instance
            .transitions
            .colors
            .advance(now, |(id, property), color| {
                let node = instance
                    .bodies
                    .get_mut(&id)
                    .expect("mounted transition owner");
                if node.set_transition_color(property, color) {
                    instance.repaints.borrow_mut().invalidate(id);
                }
                Ok(())
            })?;
        instance
            .transitions
            .lengths
            .advance(now, |(id, property), value| {
                let value = if property == crate::TransitionProperty::OutlineOffset {
                    value
                } else {
                    value.max(crate::px(0.0))
                };
                let node = instance
                    .bodies
                    .get_mut(&id)
                    .expect("mounted transition owner");
                if node.set_transition_length(property, value) {
                    instance.repaints.borrow_mut().invalidate(id);
                }
                Ok(())
            })?;
        instance
            .transitions
            .palette_position
            .advance(now, |id, position| {
                let node = instance
                    .bodies
                    .get_mut(&id)
                    .expect("mounted transition owner");
                if node.set_palette_position(position) {
                    instance.repaints.borrow_mut().invalidate(id);
                }
                Ok(())
            })?;
        instance
            .transitions
            .foregrounds
            .advance_with_data(now, |_, color, displayed| {
                Ok(self
                    .state
                    .get_mut()
                    .publish_for_frame(displayed, crate::Ink::Solid(color))?)
            })?;
        let mut request = None;
        for id in instance.pointer.frame_listeners() {
            if let Some(handler) = instance.frame_handlers.get_mut(id)
                && let Some(node) = instance.bodies.get_mut(id)
                && node.visible
                && handler.is_enabled(self.state.get_mut(), instance.keyboard_active)?
            {
                (handler.callback)(
                    now,
                    &mut crate::Context {
                        focus: Some(
                            instance
                                .pointer
                                .callback_focus(instance.focused, &mut request),
                        ),
                        tasks: &self.tasks,
                        state: self.state.get_mut(),
                        engine: &self.engine,
                        owned: Some(&mut node.owned),
                    },
                )?;
            }
        }
        instance.apply_focus_request(request, self.state.get_mut(), &self.engine, &self.tasks);
        Ok(())
    }

    /// Records the laid-out view, omitting commands from elements whose painting fails.
    /// A content change or relayout can retry their paint. Input continues to use the
    /// last accepted frame until this one is submitted.
    pub fn record_frame(&self, view: ViewId) -> Result<ViewFrame> {
        let instance = self.instance(view)?;
        let paint_start = instance.inspector.as_ref().map(|_| crate::Instant::now());
        #[cfg(any(feature = "gif", feature = "webp"))]
        {
            let mut paint = instance.repaints.borrow_mut();
            if !paint.image_deadlines.is_empty() {
                let now = crate::Instant::now();
                let crate::PaintState {
                    image_deadlines,
                    commands,
                    ..
                } = &mut *paint;
                image_deadlines.retain(|id, deadline| {
                    if *deadline <= now {
                        commands.remove(id);
                        false
                    } else {
                        true
                    }
                });
            }
        }
        let (pointer, cache) = self.prepare_recording(view)?;
        let mut state = self.state.try_borrow_mut()?;
        let mut caret = pointer.focused_caret(instance, &state);
        let mut next_frame =
            instance.transitions.is_active() || instance.pointer.has_active_fling();
        let mut active_listener: Option<crate::NodeId> = None;
        let mut multiple_listeners = false;
        for &id in pointer.frame_listeners() {
            if instance.bodies.get(&id).is_some_and(|body| body.visible)
                && instance.frame_handlers[&id].is_enabled(&state, instance.keyboard_active)?
            {
                next_frame = true;
                match active_listener {
                    None => active_listener = Some(id),
                    Some(existing) if existing != id => multiple_listeners = true,
                    _ => {}
                }
            }
        }
        let (layout_epoch, snapshot_reuse) = {
            let repaints = instance.repaints.borrow();
            let image_idle = {
                #[cfg(any(feature = "gif", feature = "webp"))]
                {
                    repaints.image_deadlines.is_empty()
                }
                #[cfg(not(any(feature = "gif", feature = "webp")))]
                {
                    true
                }
            };
            let reuse = if !instance.transitions.is_active()
                && !instance.pointer.has_active_fling()
                && caret.is_none()
                && image_idle
                && !multiple_listeners
                && repaints.dirty.len() <= 1
            {
                let dirty_only = repaints.dirty.iter().next().copied();
                match (dirty_only, active_listener) {
                    (Some(d), Some(l)) if d == l => SnapshotSecondReuse::Only(d),
                    (Some(d), None) => SnapshotSecondReuse::Only(d),
                    (None, Some(l)) => SnapshotSecondReuse::Only(l),
                    (None, None) => SnapshotSecondReuse::Any,
                    _ => SnapshotSecondReuse::None,
                }
            } else {
                SnapshotSecondReuse::None
            };
            (repaints.layout_epoch, reuse)
        };
        let previous_peak = cache.previous_peak.get();
        let viewport = instance
            .scene
            .geometry(instance.scene.root())
            .map(|g| g.metrics.size);
        let mut draws = Vec::with_capacity(previous_peak.unwrap_or_default());
        let mut groups = PaintGroups {
            events: pointer.group_events(),
            stack: Vec::new(),
            peak: 0,
            warm_layer_shaders: Vec::new(),
            layout_epoch,
            snapshot_reuse,
        };
        let mut culled_prefix = false;
        if let Some(commands) = cache.commands.get() {
            let mut live = commands.live.borrow_mut();
            if live.epoch != layout_epoch {
                // Even unchanged bounds can require revalidating custom layout output.
                live.slots.fill(ReplaySlot::default());
                live.epoch = layout_epoch;
            }
            let occluder = viewport.and_then(|vp| {
                find_cached_occluder(commands, &live.slots, pointer.group_events(), &state, vp)
            });
            let (start_run, first_run_offset, mut index, live_start) = match occluder {
                Some(occ) => {
                    groups.events = &pointer.group_events()[occ.event_cursor..];
                    culled_prefix = true;
                    (
                        occ.run_index,
                        occ.in_run_offset,
                        occ.paint_index,
                        occ.live_offset,
                    )
                }
                None => (0, 0, 0, 0),
            };
            let mut slots = live.slots[live_start..].iter_mut();
            let mut skip_to: Option<usize> = None;
            for (run_offset, run) in commands.runs[start_run..].iter().enumerate() {
                let trim = if run_offset == 0 { first_run_offset } else { 0 };
                let run_len = match run {
                    PaintRun::Fixed(r) | PaintRun::Colors(r) => r.len() - trim,
                    PaintRun::Live { slots, .. } => slots.len() - trim,
                };
                if let Some(target) = skip_to {
                    if index < target {
                        if let PaintRun::Live { .. } = run {
                            for _ in 0..run_len {
                                let _ = slots.next();
                            }
                        }
                        index += run_len;
                        if index >= target {
                            skip_to = None;
                        }
                        continue;
                    }
                    skip_to = None;
                }
                if let Some(target) = groups.advance_with_skip(index, instance, &mut draws, true)
                    && index < target
                {
                    if let PaintRun::Live { .. } = run {
                        for _ in 0..run_len {
                            let _ = slots.next();
                        }
                    }
                    index += run_len;
                    if index < target {
                        skip_to = Some(target);
                    }
                    continue;
                }
                match run {
                    PaintRun::Fixed(range) => {
                        let slice = range.start + trim..range.end;
                        draws.extend(
                            commands.primitives[slice.clone()]
                                .iter()
                                .map(|command| command.draw(&commands.fills)),
                        );
                        index += slice.len();
                    }
                    PaintRun::Colors(range) => {
                        let slice = range.start + trim..range.end;
                        for command in &commands.colors[slice.clone()] {
                            if let Some(value) = command.color.sample(&state) {
                                draws.push(Draw::Fill {
                                    clip: command.clip.clone(),
                                    origin: command.origin,
                                    size: command.size,
                                    fill: Fill::Solid(value),
                                    corner_radii: command.corner_radii,
                                    corner_curve: command.corner_curve,
                                });
                            }
                        }
                        index += slice.len();
                    }
                    PaintRun::Live { entries, .. } => {
                        for (entry, slot) in pointer
                            .paint_range(entries.clone())
                            .skip(trim)
                            .zip(&mut slots)
                        {
                            let start = draws.len();
                            if !slot.replay(&mut draws)
                                && instance.paint_at(&entry, &mut state, &mut draws, Some(slot))?
                            {
                                next_frame = true;
                                groups.mark_child_frame_request();
                            }
                            if let Some(caret) = &mut caret {
                                caret.record(entry.node(), &mut draws, start);
                            }
                            index += 1;
                        }
                    }
                }
            }
        } else if previous_peak.is_some() {
            let mut fixed = FixedCommands::default();
            fixed.live.get_mut().epoch = layout_epoch;
            let mut prefix = None;
            let mut suffix = 0;
            for (index, (slot, entry)) in pointer.paint_slots().enumerate() {
                let boundary = groups.advance(index, instance, &mut draws);
                let start = draws.len();
                let body = &instance.bodies[&entry.node()];
                let mut replay = ReplaySlot::default();
                if instance.paint_at(&entry, &mut state, &mut draws, Some(&mut replay))? {
                    next_frame = true;
                    groups.mark_child_frame_request();
                }
                let stable = !body.reflow_box && !entry.has_dynamic_clip();
                if stable
                    && body.frame_paint.is_fixed_draw()
                    && let Some(command) = FixedDraw::capture(&draws[start..], &mut fixed.fills)
                {
                    let i = fixed.primitives.len();
                    fixed.push(PaintRun::Fixed(i..i + 1), boundary);
                    fixed.primitives.push(command);
                    suffix += 1;
                } else {
                    if stable && let Some(command) = ColorDraw::capture(body, &draws[start..]) {
                        let i = fixed.colors.len();
                        fixed.push(PaintRun::Colors(i..i + 1), boundary);
                        fixed.colors.push(command);
                    } else {
                        let live_index = fixed.live.get_mut().slots.len();
                        fixed.push(
                            PaintRun::Live {
                                entries: slot..slot + 1,
                                slots: live_index..live_index + 1,
                            },
                            boundary,
                        );
                        fixed.live.get_mut().slots.push(replay);
                    }
                    prefix.get_or_insert(index);
                    suffix = 0;
                }
                if let Some(caret) = &mut caret {
                    caret.record(entry.node(), &mut draws, start);
                }
            }
            if pointer.group_events().is_empty() {
                let edges = FixedEdges {
                    prefix: prefix.unwrap_or(suffix),
                    suffix: if prefix.is_some() { suffix } else { 0 },
                };
                if edges.prefix != 0 || edges.suffix != 0 {
                    fixed.edges = Some(Rc::new(edges));
                }
            }
            cache.commands.get_or_init(|| fixed);
        } else {
            // Keep one-off layouts allocation-free with respect to the fixed draw cache.
            for (index, entry) in pointer.paint_order().enumerate() {
                groups.advance(index, instance, &mut draws);
                let start = draws.len();
                next_frame |= instance.paint_at(&entry, &mut state, &mut draws, None)?;
                if let Some(caret) = &mut caret {
                    caret.record(entry.node(), &mut draws, start);
                }
            }
        }
        groups.advance(usize::MAX, instance, &mut draws);
        let warm_layer_shaders = groups.warm_layer_shaders;
        cache.previous_peak.set(Some(groups.peak.max(draws.len())));
        if let Some(reg) = instance.inspector.as_ref()
            && reg.binding.enabled.read(&state).unwrap_or(false)
        {
            let repaints = instance.repaints.borrow();
            let painted: Vec<crate::NodeId> = repaints
                .dirty
                .iter()
                .copied()
                .filter(|id| {
                    instance
                        .bodies
                        .get(id)
                        .is_some_and(|b| !b.inspector_ignored)
                })
                .collect();
            drop(repaints);
            let mut tel = reg.telemetry.borrow_mut();
            if !painted.is_empty() || tel.draw_count == 0 {
                if !painted.is_empty() || !tel.painted_nodes.is_empty() {
                    tel.stable_revisions = None;
                }
                tel.painted_nodes = painted;
                if let Some(start) = paint_start {
                    tel.paint_duration_us = start.elapsed().as_micros() as u64;
                }
            }
            tel.draw_count = draws.len();
            tel.requests_animation_frame = next_frame;
        }
        instance.repaints.borrow_mut().dirty.clear();
        Ok(ViewFrame {
            #[cfg(feature = "svg-raster")]
            zoom: Default::default(),
            sequence: None,
            submission: None,
            fixed_edges: if !culled_prefix && pointer.group_events().is_empty() {
                cache
                    .commands
                    .get()
                    .and_then(|commands| commands.edges.clone())
            } else {
                None
            },
            text_selection: caret.map(crate::text::FrameSelection::into_bounds),
            draws,
            pointer,
            next_frame,
            warm_layer_shaders,
        })
    }

    /// Captures the live subtree, optionally including its current transition.
    pub(crate) fn record_subtree(
        &self,
        view: ViewId,
        owner: crate::NodeId,
        composed: bool,
    ) -> Result<Vec<Draw>> {
        let instance = self.instance(view)?;
        let pointer = self.prepare_pointer_frame(view)?;
        let events = pointer.group_events();
        let Some(open_event_idx) = events
            .iter()
            .position(|(_, ev)| matches!(ev, GroupEvent::Open { node, .. } if *node == owner))
        else {
            return Ok(Vec::new());
        };
        let open_paint_idx = events[open_event_idx].0;
        let mut depth = 1_usize;
        let mut close_event_idx = None;
        for (i, (_, ev)) in events.iter().enumerate().skip(open_event_idx + 1) {
            match ev {
                GroupEvent::Open { .. } => depth += 1,
                GroupEvent::Close => {
                    depth -= 1;
                    if depth == 0 {
                        close_event_idx = Some(i);
                        break;
                    }
                }
                _ => {}
            }
        }
        let Some(close_event_idx) = close_event_idx else {
            return Ok(Vec::new());
        };
        let close_paint_idx = events[close_event_idx].0;
        let mut inner_start = open_event_idx + 1;
        if matches!(events.get(inner_start), Some((_, GroupEvent::PairInputs))) {
            inner_start += 1;
        }
        let (first, inner_events) = if composed {
            (open_paint_idx, &events[open_event_idx..=close_event_idx])
        } else {
            (open_paint_idx + 1, &events[inner_start..close_event_idx])
        };

        let mut state = self.state.try_borrow_mut()?;
        let mut draws = Vec::new();
        let mut groups = PaintGroups {
            events: inner_events,
            stack: Vec::new(),
            peak: 0,
            warm_layer_shaders: Vec::new(),
            layout_epoch: 0,
            snapshot_reuse: SnapshotSecondReuse::None,
        };
        for (index, entry) in pointer
            .paint_order()
            .enumerate()
            .take(close_paint_idx)
            .skip(first)
        {
            groups.advance(index, instance, &mut draws);
            instance.paint_at(&entry, &mut state, &mut draws, None)?;
        }
        groups.advance(usize::MAX, instance, &mut draws);
        Ok(draws)
    }
}
