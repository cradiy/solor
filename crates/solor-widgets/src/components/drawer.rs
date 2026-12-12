//! Edge-docked [`Drawer`] / sheet overlay with slide-in animation, modal/non-modal modes,
//! and optional edge resize handle.
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

use crate::{Interactive, Pressable};
use anyhow::Result;
use solor::{
    AbsoluteLength, AnyElement, Context, Div, Fill, Instant, IntoElement, Length, Overlay,
    OverlayPosition, ParentElement, Pixels, ReadContext, Render, Rgba, ScrollHandle, SharedString,
    Signal, Styled, Transition, TransitionProperty, component, div, percent,
    platform::WindowInsets,
    pointer::{TouchPanEvent, TouchPanPhase, TouchPanResponse},
    provide_context, px,
    semantics::Role,
    style::{
        Background, BorderStyle, Cursor, Display, PointerEvents, Property, StyleRefinement,
        Transform,
    },
    text,
};

use super::{ThemedScrollbar, dialog::DialogDefaultActionRegistry, shared::key_context};
use crate::{
    appearance::{
        DrawerSpec, DrawerStyle, FocusRingStyle, WidgetThemeRuntime, resolve_widget_theme,
    },
    icon::{BuiltinIcon, IconContext, WidgetIcons, resolve_icons},
    style::ControlSize,
    theme::resolve_window_insets,
};

type SlotFactory = Rc<dyn Fn() -> AnyElement>;
type ActionCallback = Rc<dyn Fn(&mut Context<'_>) -> Result<()>>;
type OpenChangeCallback = Rc<dyn Fn(bool, &mut Context<'_>) -> Result<()>>;
type ResizeCallback = Rc<dyn Fn(Pixels, &mut Context<'_>) -> Result<()>>;
type DrawerStyleFn = Rc<dyn Fn(&mut DrawerStyle)>;
type DrawerStyleCxFn = Rc<dyn Fn(&mut DrawerStyle, &ReadContext<'_>) -> Result<()>>;
type DrawerDecoratorFn = Rc<dyn Fn(Div, &mut Context<'_>) -> Div>;

const DEFAULT_BODY_CLIP_INSET: f32 = 6.0;

/// Viewport edge where a [`Drawer`] docks and slides in from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DrawerSide {
    /// Dock along the left edge (`x = 0`, full height).
    Left,
    /// Dock along the right edge (`x = viewport_width - extent`, full height).
    #[default]
    Right,
    /// Dock along the top edge (`y = 0`, full width).
    Top,
    /// Dock along the bottom edge (`y = viewport_height - extent`, full width).
    Bottom,
}

impl DrawerSide {
    fn is_horizontal(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }

    fn outward_delta(self, dx: f32, dy: f32) -> f32 {
        match self {
            Self::Right => dx,
            Self::Left => -dx,
            Self::Bottom => dy,
            Self::Top => -dy,
        }
    }

    fn cross_delta(self, dx: f32, dy: f32) -> f32 {
        if self.is_horizontal() { dy } else { dx }
    }

    fn slide_transform(self, progress: f32) -> Rc<[Transform]> {
        let remaining = (1.0 - progress.clamp(0.0, 1.0)) * 100.0;
        if remaining <= 0.05 {
            return Rc::from([]);
        }
        let zero = Length::from(px(0.0));
        let shift = match self {
            Self::Right => (percent(remaining), zero),
            Self::Left => (percent(-remaining), zero),
            Self::Bottom => (zero, percent(remaining)),
            Self::Top => (zero, percent(-remaining)),
        };
        Rc::from([Transform::Translate(shift.0, shift.1)])
    }
}

#[derive(Clone, Debug, PartialEq)]
struct DrawerVisual {
    style: DrawerStyle,
    focus_ring: FocusRingStyle,
    animations_enabled: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct CloseButtonVisual {
    size: Pixels,
    radius: Pixels,
    bg: Fill,
    fg: Rgba,
    focus_ring: FocusRingStyle,
}

#[derive(Clone, Debug, PartialEq)]
struct ResizeHandleVisual {
    thickness: Pixels,
    bg: Rgba,
}

#[derive(Clone, Copy)]
struct DragSession {
    start_coord: f32,
    start_extent: f32,
}

const DRAWER_SWIPE_SLOP_PX: f32 = 8.0;
const DRAWER_DISMISS_RATIO: f32 = 0.35;
const DRAWER_FLING_MIN_DRAG_PX: f32 = 16.0;
const DRAWER_FLING_MIN_VELOCITY_PX_PER_SEC: f32 = 450.0;
const DRAWER_VELOCITY_STALE: Duration = Duration::from_millis(100);
const DRAWER_VELOCITY_WINDOW: Duration = Duration::from_millis(120);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct DrawerInsets {
    backdrop_top: f32,
    backdrop_right: f32,
    backdrop_bottom: f32,
    backdrop_left: f32,
    surface_top: f32,
    surface_right: f32,
    surface_bottom: f32,
    surface_left: f32,
    extent_bonus: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct DrawerLayoutPaddings {
    backdrop_top: AbsoluteLength,
    backdrop_right: AbsoluteLength,
    backdrop_bottom: AbsoluteLength,
    backdrop_left: AbsoluteLength,
    surface_top: AbsoluteLength,
    surface_bottom: AbsoluteLength,
    section_left: AbsoluteLength,
    section_right: AbsoluteLength,
    body_left: AbsoluteLength,
    body_right: AbsoluteLength,
    extent_bonus: Pixels,
}

fn compute_drawer_insets(
    side: DrawerSide,
    backdrop_padding: f32,
    insets: WindowInsets,
) -> DrawerInsets {
    let eff = insets.effective();
    let top = eff.top.get();
    let right = eff.right.get();
    let bottom = eff.bottom.get();
    let left = eff.left.get();
    if backdrop_padding > 0.0 {
        return DrawerInsets {
            backdrop_top: top,
            backdrop_right: right,
            backdrop_bottom: bottom,
            backdrop_left: left,
            ..DrawerInsets::default()
        };
    }
    match side {
        DrawerSide::Left => DrawerInsets {
            backdrop_right: right,
            surface_top: top,
            surface_bottom: bottom,
            surface_left: left,
            extent_bonus: left,
            ..DrawerInsets::default()
        },
        DrawerSide::Right => DrawerInsets {
            backdrop_left: left,
            surface_top: top,
            surface_bottom: bottom,
            surface_right: right,
            extent_bonus: right,
            ..DrawerInsets::default()
        },
        DrawerSide::Top => DrawerInsets {
            backdrop_bottom: bottom,
            surface_top: top,
            surface_left: left,
            surface_right: right,
            extent_bonus: top,
            ..DrawerInsets::default()
        },
        DrawerSide::Bottom => DrawerInsets {
            backdrop_top: top,
            surface_bottom: bottom,
            surface_left: left,
            surface_right: right,
            extent_bonus: bottom,
            ..DrawerInsets::default()
        },
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DrawerMotionPhase {
    Opening,
    Idle,
    Dragging,
    Settling { dismissing: bool },
}

struct DrawerMotionState {
    phase: DrawerMotionPhase,
    anim_start: Option<Duration>,
    anim_from: f32,
    anim_to: f32,
    anim_duration: Duration,
    drag_start: solor::layout::Origin,
    drag_claimed: bool,
    drag_outward: f32,
    samples: [(f32, Instant); 4],
    sample_len: usize,
}

impl DrawerMotionState {
    fn new(animated: bool, duration: Duration) -> Self {
        let animate_open = animated && !duration.is_zero();
        Self {
            phase: if animate_open {
                DrawerMotionPhase::Opening
            } else {
                DrawerMotionPhase::Idle
            },
            anim_start: None,
            anim_from: if animate_open { 0.0 } else { 1.0 },
            anim_to: 1.0,
            anim_duration: duration,
            drag_start: solor::layout::Origin::default(),
            drag_claimed: false,
            drag_outward: 0.0,
            samples: [(0.0, Instant::now()); 4],
            sample_len: 0,
        }
    }

    fn record_sample(&mut self, outward: f32, now: Instant) {
        if self.sample_len < self.samples.len() {
            self.samples[self.sample_len] = (outward, now);
            self.sample_len += 1;
        } else {
            self.samples.copy_within(1.., 0);
            self.samples[self.samples.len() - 1] = (outward, now);
        }
    }

    fn release_velocity(&self, now: Instant) -> f32 {
        if self.sample_len < 2 {
            return 0.0;
        }
        let (newest, newest_at) = self.samples[self.sample_len - 1];
        if now.saturating_duration_since(newest_at) > DRAWER_VELOCITY_STALE {
            return 0.0;
        }
        let mut oldest = None;
        for &(pos, at) in &self.samples[..self.sample_len - 1] {
            if newest_at.saturating_duration_since(at) <= DRAWER_VELOCITY_WINDOW {
                oldest = Some((pos, at));
                break;
            }
        }
        let Some((oldest_pos, oldest_at)) = oldest else {
            return 0.0;
        };
        let dt = newest_at.saturating_duration_since(oldest_at).as_secs_f32();
        if dt < 0.002 {
            return 0.0;
        }
        (newest - oldest_pos) / dt
    }

    fn is_animating(&self) -> bool {
        matches!(
            self.phase,
            DrawerMotionPhase::Opening | DrawerMotionPhase::Settling { .. }
        )
    }

    fn start_settle(&mut self, from: f32, dismissing: bool, base_duration: Duration) {
        let to = if dismissing { 0.0 } else { 1.0 };
        let dist = (to - from).abs().clamp(0.0, 1.0);
        let millis = (base_duration.as_secs_f32() * 1000.0 * dist.max(0.35)).clamp(80.0, 240.0);
        self.phase = DrawerMotionPhase::Settling { dismissing };
        self.anim_start = None;
        self.anim_from = from;
        self.anim_to = to;
        self.anim_duration = Duration::from_millis(millis.round() as u64);
    }
}

fn step_drawer_motion(
    now: Duration,
    motion: &RefCell<DrawerMotionState>,
    slide_progress: Signal<f32>,
    backdrop_opacity: Signal<f32>,
    motion_active: Signal<bool>,
    close_drawer: &ActionCallback,
    cx: &mut Context<'_>,
) -> Result<()> {
    const FIRST_FRAME_LEAD: Duration = Duration::from_millis(16);
    let (next_progress, fade_backdrop, finished, dismiss_now) = {
        let mut state = motion.borrow_mut();
        if !state.is_animating() {
            cx.set(motion_active, false)?;
            return Ok(());
        }
        let elapsed = match state.anim_start {
            Some(t) => now.saturating_sub(t).saturating_add(FIRST_FRAME_LEAD),
            None => {
                state.anim_start = Some(now);
                FIRST_FRAME_LEAD
            }
        };
        let duration_secs = state.anim_duration.as_secs_f32();
        let raw_t = if duration_secs <= 0.0 {
            1.0
        } else {
            (elapsed.as_secs_f32() / duration_secs).clamp(0.0, 1.0)
        };
        let eased = 1.0 - (1.0 - raw_t).powi(3);
        let progress = state.anim_from + (state.anim_to - state.anim_from) * eased;
        let is_settling = matches!(state.phase, DrawerMotionPhase::Settling { .. });
        if raw_t >= 1.0 {
            let dismissing = matches!(
                state.phase,
                DrawerMotionPhase::Settling { dismissing: true }
            );
            state.phase = DrawerMotionPhase::Idle;
            state.anim_start = None;
            (state.anim_to, is_settling, true, dismissing)
        } else {
            (progress, is_settling, false, false)
        }
    };
    cx.set(slide_progress, next_progress)?;
    if fade_backdrop {
        cx.set(backdrop_opacity, next_progress)?;
    }
    if finished {
        cx.set(motion_active, false)?;
        if dismiss_now {
            close_drawer(cx)?;
        }
    }
    Ok(())
}

fn clamp_extent(val: Pixels, min_ext: Pixels, max_ext: Pixels) -> Pixels {
    let lo = min_ext.max(px(120.0));
    let hi = max_ext.max(lo);
    px(val.get().clamp(lo.get(), hi.get()))
}

fn apply_surface_borders(
    surface: solor::Div,
    side: DrawerSide,
    visual: Signal<DrawerVisual>,
) -> solor::Div {
    surface.bind_base_style(visual, true, move |v, s| {
        let st = &v.style;
        let is_floating = st.surface_radius.get() > 0.0;
        let bw = |target: DrawerSide| {
            if is_floating || side == target {
                st.surface_border_width
            } else {
                px(0.0)
            }
        };
        let bs = if st.surface_border_width.get() > 0.0 {
            st.surface_border_style
        } else {
            BorderStyle::None
        };
        s.border_l(bw(DrawerSide::Right))
            .border_r(bw(DrawerSide::Left))
            .border_t(bw(DrawerSide::Bottom))
            .border_b(bw(DrawerSide::Top))
            .border_left_style(bs)
            .border_right_style(bs)
            .border_top_style(bs)
            .border_bottom_style(bs)
            .border_left_color(st.surface_border_color)
            .border_right_color(st.surface_border_color)
            .border_top_color(st.surface_border_color)
            .border_bottom_color(st.surface_border_color)
    })
}

struct ResizeHandleSpec {
    side: DrawerSide,
    extent_sig: Signal<Pixels>,
    external_extent: Option<Signal<Pixels>>,
    internal_extent: Signal<Option<Pixels>>,
    min_extent: Pixels,
    max_extent: Pixels,
    on_resize: Option<ResizeCallback>,
}

fn build_resize_handle(
    drawer_visual: Signal<DrawerVisual>,
    spec: ResizeHandleSpec,
    cx: &mut Context<'_>,
) -> solor::Div {
    let hovered = cx.signal(false);
    let dragging = cx.signal(false);
    let drag_session: Rc<Cell<Option<DragSession>>> = Rc::new(Cell::new(None));

    let handle_visual = cx
        .derived(move |r| {
            let st = &r.read(drawer_visual)?.style;
            let hov = *r.read(hovered)?;
            let drg = *r.read(dragging)?;
            Ok(ResizeHandleVisual {
                thickness: st.resize_handle_thickness.max(px(1.0)),
                bg: if drg {
                    st.resize_handle_active_bg
                } else if hov {
                    st.resize_handle_hover_bg
                } else {
                    st.resize_handle_bg
                },
            })
        })
        .expect("drawer resize handle visual");

    let side = spec.side;
    let is_horiz = side.is_horizontal();

    let inner_bar = if is_horiz {
        div().h_full().bind_base_style(handle_visual, true, |v, s| {
            s.w(v.thickness).bg(Background::from(v.bg))
        })
    } else {
        div().w_full().bind_base_style(handle_visual, true, |v, s| {
            s.h(v.thickness).bg(Background::from(v.bg))
        })
    };

    let mut hit_strip = div().absolute().flex().items_center().justify_center();
    hit_strip = match side {
        DrawerSide::Right => hit_strip
            .left(px(0.0))
            .top(px(0.0))
            .bottom(px(0.0))
            .w(px(8.0))
            .cursor(Cursor::ColResize),
        DrawerSide::Left => hit_strip
            .right(px(0.0))
            .top(px(0.0))
            .bottom(px(0.0))
            .w(px(8.0))
            .cursor(Cursor::ColResize),
        DrawerSide::Bottom => hit_strip
            .top(px(0.0))
            .left(px(0.0))
            .right(px(0.0))
            .h(px(8.0))
            .cursor(Cursor::RowResize),
        DrawerSide::Top => hit_strip
            .bottom(px(0.0))
            .left(px(0.0))
            .right(px(0.0))
            .h(px(8.0))
            .cursor(Cursor::RowResize),
    };

    let extent_sig = spec.extent_sig;
    let external_extent = spec.external_extent;
    let internal_extent = spec.internal_extent;
    let min_ext = spec.min_extent;
    let max_ext = spec.max_extent;
    let on_resize = spec.on_resize;

    hit_strip
        .on_hover(move |entered, cx| cx.set(hovered, entered))
        .on_pointer_down({
            let drag_session = Rc::clone(&drag_session);
            move |event, cx| {
                if !event.is_primary_action() {
                    return Ok(());
                }
                let start_coord = if is_horiz {
                    event.sample.position.x.get()
                } else {
                    event.sample.position.y.get()
                };
                let start_extent = cx.read(extent_sig)?.get();
                drag_session.set(Some(DragSession {
                    start_coord,
                    start_extent,
                }));
                cx.capture_pointer();
                cx.set(dragging, true)
            }
        })
        .on_pointer_move({
            let drag_session = Rc::clone(&drag_session);
            move |event, cx| {
                let Some(session) = drag_session.get() else {
                    return Ok(());
                };
                let cur = if is_horiz {
                    event.sample.position.x.get()
                } else {
                    event.sample.position.y.get()
                };
                let delta = cur - session.start_coord;
                let signed_delta = match side {
                    DrawerSide::Left | DrawerSide::Top => delta,
                    DrawerSide::Right | DrawerSide::Bottom => -delta,
                };
                let prev = *cx.read(extent_sig)?;
                let next = clamp_extent(px(session.start_extent + signed_delta), min_ext, max_ext);
                if (next.get() - prev.get()).abs() > 0.01 {
                    if let Some(ext) = external_extent {
                        cx.set(ext, next)?;
                    } else {
                        cx.set(internal_extent, Some(next))?;
                    }
                    if let Some(cb) = &on_resize {
                        cb(next, cx)?;
                    }
                }
                Ok(())
            }
        })
        .on_pointer_up({
            let drag_session = Rc::clone(&drag_session);
            move |_, cx| {
                drag_session.set(None);
                cx.set(dragging, false)
            }
        })
        .on_pointer_cancel({
            let drag_session = Rc::clone(&drag_session);
            move |_, cx| {
                drag_session.set(None);
                cx.set(dragging, false)
            }
        })
        .child(inner_bar)
}

/// Edge-docked sheet / drawer overlay sliding in from any edge of the viewport.
///
/// Supports modal and non-modal overlays, optional resize dragging along the inward edge,
/// scrollable body content, slide-in motion via `Style::transform`, and `Enter` default action
/// confirmation (with explicit `.confirm_on_enter(false)` opt-out).
pub struct Drawer {
    open: Signal<bool>,
    side: DrawerSide,
    title: Option<Property<SharedString>>,
    description: Option<Property<SharedString>>,
    body: Option<SlotFactory>,
    footer: Option<SlotFactory>,
    modal: bool,
    extent: Option<Pixels>,
    extent_signal: Option<Signal<Pixels>>,
    resizable: bool,
    min_extent: Option<Pixels>,
    max_extent: Pixels,
    on_resize: Option<ResizeCallback>,
    on_open_change: Option<OpenChangeCallback>,
    on_close: Option<ActionCallback>,
    on_confirm: Option<ActionCallback>,
    confirm_on_enter: bool,
    close_on_escape: bool,
    close_on_backdrop: bool,
    dismiss_on_swipe: bool,
    show_close_button: bool,
    auto_focus_surface: Option<bool>,
    role: Role,
    accessible_label: Option<Property<SharedString>>,
    size: Option<ControlSize>,
    variant: Option<String>,
    icons: WidgetIcons,
    theme: Option<WidgetThemeRuntime>,
    insets: Option<Signal<WindowInsets>>,
    user_style: StyleRefinement,
    style_override: Option<DrawerStyleFn>,
    style_cx_override: Option<DrawerStyleCxFn>,
    decorator: Option<DrawerDecoratorFn>,
    transition_duration: Duration,
}

impl Drawer {
    /// Creates an edge-docked drawer whose open state is controlled by `open`.
    pub fn new(open: Signal<bool>) -> Self {
        Self {
            open,
            side: DrawerSide::Right,
            title: None,
            description: None,
            body: None,
            footer: None,
            modal: true,
            extent: None,
            extent_signal: None,
            resizable: false,
            min_extent: None,
            max_extent: px(960.0),
            on_resize: None,
            on_open_change: None,
            on_close: None,
            on_confirm: None,
            confirm_on_enter: true,
            close_on_escape: true,
            close_on_backdrop: true,
            dismiss_on_swipe: true,
            show_close_button: true,
            auto_focus_surface: None,
            role: Role::Dialog,
            accessible_label: None,
            size: None,
            variant: None,
            icons: WidgetIcons::default(),
            theme: None,
            insets: None,
            user_style: StyleRefinement::default(),
            style_override: None,
            style_cx_override: None,
            decorator: None,
            transition_duration: Duration::from_millis(160),
        }
    }

    /// Chooses which viewport edge the drawer docks to (`Right` by default).
    pub fn side(mut self, side: DrawerSide) -> Self {
        self.side = side;
        self
    }

    /// Sets the heading text rendered at the top of the drawer.
    pub fn title(mut self, title: impl Into<Property<SharedString>>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Sets the descriptive subtitle rendered beneath [`Self::title`].
    pub fn description(mut self, description: impl Into<Property<SharedString>>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Supplies a factory building the scrollable main body content each time the drawer opens.
    pub fn body<T: IntoElement>(mut self, content: impl Fn() -> T + 'static) -> Self {
        self.body = Some(Rc::new(move || content().into_element()));
        self
    }

    /// Supplies a factory building the bottom action footer each time the drawer opens.
    pub fn footer<T: IntoElement>(mut self, content: impl Fn() -> T + 'static) -> Self {
        self.footer = Some(Rc::new(move || content().into_element()));
        self
    }

    /// Configures whether the drawer blocks background interactions with a scrim (`true` by default).
    pub fn modal(mut self, modal: bool) -> Self {
        self.modal = modal;
        self
    }

    /// Sets an initial/fixed extent (width for Left/Right, height for Top/Bottom).
    pub fn extent(mut self, extent: Pixels) -> Self {
        self.extent = Some(extent.max(px(120.0)));
        self
    }

    /// Binds a two-way reactive extent signal (`Pixels`), synchronized during edge resize drags.
    pub fn extent_signal(mut self, extent: Signal<Pixels>) -> Self {
        self.extent_signal = Some(extent);
        self
    }

    /// Enables dragging the inward-facing edge to resize the drawer (`false` by default).
    pub fn resizable(mut self, resizable: bool) -> Self {
        self.resizable = resizable;
        self
    }

    /// Sets the minimum clamped extent during resizing (defaults to `min(240px, initial_extent)`).
    pub fn min_extent(mut self, min: Pixels) -> Self {
        self.min_extent = Some(min.max(px(120.0)));
        self
    }

    /// Sets the maximum clamped extent during resizing (`960px` by default).
    pub fn max_extent(mut self, max: Pixels) -> Self {
        self.max_extent = max.max(px(120.0));
        self
    }

    /// Registers a callback invoked whenever drag resizing changes the drawer extent.
    pub fn on_resize(
        mut self,
        handler: impl Fn(Pixels, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_resize = Some(Rc::new(handler));
        self
    }

    /// Registers a callback invoked when user dismissal changes the drawer's open state.
    pub fn on_open_change(
        mut self,
        handler: impl Fn(bool, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_open_change = Some(Rc::new(handler));
        self
    }

    /// Registers a callback invoked when the drawer is dismissed via Escape, backdrop/outside click, or close button.
    pub fn on_close(mut self, handler: impl Fn(&mut Context<'_>) -> Result<()> + 'static) -> Self {
        self.on_close = Some(Rc::new(handler));
        self
    }

    /// Registers an explicit confirmation callback invoked when pressing `Enter` while
    /// [`Self::confirm_on_enter`] is enabled, taking precedence over auto-discovered footer buttons.
    pub fn on_confirm(
        mut self,
        handler: impl Fn(&mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_confirm = Some(Rc::new(handler));
        self
    }

    /// Controls whether an unhandled `Enter` key press triggers [`Self::on_confirm`] or the
    /// default footer action button (`true` by default; pass `false` to disable explicitly).
    pub fn confirm_on_enter(mut self, confirm: bool) -> Self {
        self.confirm_on_enter = confirm;
        self
    }

    /// Controls whether pressing `Escape` dismisses the drawer (`true` by default).
    pub fn close_on_escape(mut self, close: bool) -> Self {
        self.close_on_escape = close;
        self
    }

    /// Controls whether clicking outside the drawer (scrim when modal, outside viewport when non-modal)
    /// dismisses the drawer (`true` by default).
    pub fn close_on_backdrop(mut self, close: bool) -> Self {
        self.close_on_backdrop = close;
        self
    }

    /// Controls whether swiping the drawer back toward its docked edge via touch dismisses it
    /// (`true` by default).
    pub fn dismiss_on_swipe(mut self, dismiss: bool) -> Self {
        self.dismiss_on_swipe = dismiss;
        self
    }

    /// Controls whether the top-right close button is shown (`true` by default).
    pub fn show_close_button(mut self, show: bool) -> Self {
        self.show_close_button = show;
        self
    }

    /// Overrides whether opening automatically focuses the drawer surface (defaults to [`Self::modal`]).
    pub fn auto_focus_surface(mut self, auto_focus: bool) -> Self {
        self.auto_focus_surface = Some(auto_focus);
        self
    }

    /// Overrides the semantic role (`Role::Dialog` by default).
    pub fn role(mut self, role: Role) -> Self {
        self.role = role;
        self
    }

    /// Sets an explicit accessible label on the drawer surface (falls back to `title` or `"Drawer"`).
    pub fn accessible_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }

    /// Applies a [`ControlSize`] density layer (`Sm`, `Md`, or `Lg`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = Some(size);
        self
    }

    /// Selects a named `"drawer"` recipe variant (`"default"`, `"floating"`, `"compact"`, or `"wide"`).
    pub fn variant(mut self, name: impl Into<String>) -> Self {
        self.variant = Some(name.into());
        self
    }

    /// Overrides built-in icons used by the drawer (close button glyph).
    pub fn icons(mut self, icons: WidgetIcons) -> Self {
        self.icons = icons;
        self
    }

    /// Overrides slide-in and button transition duration (`Duration::ZERO` disables animation).
    pub fn transition_duration(mut self, duration: Duration) -> Self {
        self.transition_duration = duration;
        self
    }

    /// Overrides the [`WidgetThemeRuntime`] instead of reading the nearest ancestor
    /// [`crate::provide_widget_theme`].
    pub fn theme(mut self, runtime: WidgetThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Overrides the [`WindowInsets`] signal used for safe-area and software-keyboard avoidance
    /// instead of reading the nearest ancestor [`crate::provide_window_insets`].
    pub fn insets(mut self, insets: Signal<WindowInsets>) -> Self {
        self.insets = Some(insets);
        self
    }

    /// Customizes the resolved [`DrawerStyle`] in pure Rust.
    pub fn style_with(mut self, f: impl Fn(&mut DrawerStyle) + 'static) -> Self {
        self.style_override = Some(Rc::new(f));
        self
    }

    /// Customizes the resolved [`DrawerStyle`] with reactive [`ReadContext`] access.
    pub fn style_with_cx(
        mut self,
        f: impl Fn(&mut DrawerStyle, &ReadContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.style_cx_override = Some(Rc::new(f));
        self
    }

    /// Applies a structural or custom-paint decorator to the drawer surface [`Div`].
    pub fn decorate(mut self, f: impl Fn(Div, &mut Context<'_>) -> Div + 'static) -> Self {
        self.decorator = Some(Rc::new(f));
        self
    }
}

impl Styled for Drawer {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.user_style
    }
}

impl Render for Drawer {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let theme_runtime = resolve_widget_theme(cx, self.theme);
        let resolved_icons = Rc::new(resolve_icons(cx, &self.icons));
        let variant: Option<Rc<str>> = self.variant.map(Rc::from);
        let size = self.size.unwrap_or(ControlSize::Md);
        let style_override = self.style_override;
        let style_cx_override = self.style_cx_override;
        let decorator = self.decorator;
        let user_style = Rc::new(self.user_style);

        let open = self.open;
        let on_close = self.on_close;
        let on_confirm = self.on_confirm;
        let on_open_change = self.on_open_change;
        let close_drawer: ActionCallback = Rc::new(move |cx| {
            if *cx.read(open)? {
                cx.set(open, false)?;
                if let Some(cb) = &on_close {
                    cb(cx)?;
                }
                if let Some(cb) = &on_open_change {
                    cb(false, cx)?;
                }
            }
            Ok(())
        });

        let side = self.side;
        let is_modal = self.modal;
        let auto_focus_surface = self.auto_focus_surface.unwrap_or(is_modal);
        let close_on_backdrop = self.close_on_backdrop;
        let dismiss_on_swipe = self.dismiss_on_swipe;
        let insets_sig = resolve_window_insets(cx, self.insets);
        let show_close_button = self.show_close_button;
        let confirm_on_enter = self.confirm_on_enter;
        let role = self.role;
        let transition_duration = self.transition_duration;
        let resizable = self.resizable;
        let min_extent = self.min_extent.unwrap_or_else(|| {
            if resizable {
                self.extent.map_or(px(240.0), |e| px(240.0).min(e))
            } else {
                px(120.0)
            }
        });
        let max_extent = self.max_extent;
        let external_extent = self.extent_signal;
        let internal_extent = cx.signal(self.extent);
        let on_resize = self.on_resize;

        let title = self.title;
        let description = self.description;
        let body = self.body;
        let footer = self.footer;
        let surface_label = self
            .accessible_label
            .or_else(|| title.clone())
            .unwrap_or_else(|| SharedString::from("Drawer").into());

        let registry_holder: Rc<RefCell<Option<DialogDefaultActionRegistry>>> =
            Rc::new(RefCell::new(None));

        let mut drawer_overlay = Overlay::new(Property::from_signal(open, |&v| v), {
            let resolved_icons = Rc::clone(&resolved_icons);
            let close_drawer = Rc::clone(&close_drawer);
            let registry_holder = Rc::clone(&registry_holder);
            let on_resize = on_resize.clone();
            move || {
                let variant = variant.clone();
                let style_override = style_override.clone();
                let style_cx_override = style_cx_override.clone();
                let decorator = decorator.clone();
                let user_style = Rc::clone(&user_style);
                let resolved_icons = Rc::clone(&resolved_icons);
                let close_drawer = Rc::clone(&close_drawer);
                let registry_holder = Rc::clone(&registry_holder);
                let on_resize = on_resize.clone();
                let title = title.clone();
                let description = description.clone();
                let body = body.clone();
                let footer = footer.clone();
                let surface_label = surface_label.clone();

                component(move |cx| {
                    let footer_registry = DialogDefaultActionRegistry::new();
                    *registry_holder.borrow_mut() = Some(footer_registry.clone());
                    let surface_focus_visible = cx.signal(false);
                    let drawer_visual = cx
                        .derived(move |r| {
                            let is_focus = *r.read(surface_focus_visible)?;
                            let spec = DrawerSpec {
                                variant: variant.as_deref(),
                                size,
                                side,
                            };
                            let (mut resolved, reduced) = match theme_runtime {
                                Some(rt) => {
                                    let st = r.read(rt.state_signal())?;
                                    (st.theme.drawer_style(spec), st.reduced_motion)
                                }
                                None => (DrawerStyle::unstyled(spec), false),
                            };
                            if let Some(f) = &style_override {
                                f(&mut resolved);
                            }
                            if let Some(f) = &style_cx_override {
                                f(&mut resolved, r)?;
                            }
                            let focus_ring = if is_focus {
                                resolved.focus_ring
                            } else {
                                FocusRingStyle::NONE
                            };
                            Ok(DrawerVisual {
                                style: resolved,
                                focus_ring,
                                animations_enabled: !reduced && !transition_duration.is_zero(),
                            })
                        })
                        .expect("drawer visual");

                    let animations_enabled = cx
                        .read(drawer_visual)
                        .expect("drawer visual")
                        .animations_enabled;
                    let timing = if animations_enabled {
                        transition_duration
                    } else {
                        Duration::ZERO
                    };

                    let animate_open = animations_enabled && !transition_duration.is_zero();
                    let slide_progress = cx.signal(if animate_open { 0.0_f32 } else { 1.0_f32 });
                    let backdrop_opacity = cx.signal(1.0_f32);
                    let motion = Rc::new(RefCell::new(DrawerMotionState::new(
                        animations_enabled,
                        transition_duration,
                    )));
                    let motion_active = cx.signal(animate_open);
                    let measured_extent = Rc::new(Cell::new(0.0_f32));

                    let has_header = title.is_some() || description.is_some() || show_close_button;
                    let has_body = body.is_some();
                    let has_footer = footer.is_some();
                    let body_scroll = has_body.then(ScrollHandle::new);

                    let paddings = cx
                        .derived(move |r| {
                            let st = &r.read(drawer_visual)?.style;
                            let bp = st.backdrop_padding.get();
                            let wi = *r.read(insets_sig)?;
                            let di = compute_drawer_insets(side, bp, wi);
                            let base_top = if has_body && !has_header {
                                (st.surface_padding.top.get()
                                    - st.body_padding.top.get().min(DEFAULT_BODY_CLIP_INSET))
                                .max(0.0)
                            } else {
                                st.surface_padding.top.get()
                            };
                            let base_bottom = if has_body && !has_footer {
                                (st.surface_padding.bottom.get()
                                    - st.body_padding.bottom.get().min(DEFAULT_BODY_CLIP_INSET))
                                .max(0.0)
                            } else {
                                st.surface_padding.bottom.get()
                            };
                            Ok(DrawerLayoutPaddings {
                                backdrop_top: AbsoluteLength::from(px(bp + di.backdrop_top)),
                                backdrop_right: AbsoluteLength::from(px(bp + di.backdrop_right)),
                                backdrop_bottom: AbsoluteLength::from(px(bp + di.backdrop_bottom)),
                                backdrop_left: AbsoluteLength::from(px(bp + di.backdrop_left)),
                                surface_top: AbsoluteLength::from(px(base_top + di.surface_top)),
                                surface_bottom: AbsoluteLength::from(px(
                                    base_bottom + di.surface_bottom
                                )),
                                section_left: AbsoluteLength::from(px(st
                                    .surface_padding
                                    .left
                                    .get()
                                    + di.surface_left)),
                                section_right: AbsoluteLength::from(px(st
                                    .surface_padding
                                    .right
                                    .get()
                                    + di.surface_right)),
                                body_left: AbsoluteLength::from(px(st.surface_padding.left.get()
                                    + st.body_padding.left.get()
                                    + di.surface_left)),
                                body_right: AbsoluteLength::from(px(st
                                    .surface_padding
                                    .right
                                    .get()
                                    + st.body_padding.right.get()
                                    + di.surface_right)),
                                extent_bonus: px(di.extent_bonus),
                            })
                        })
                        .expect("drawer layout paddings");

                    let effective_extent = cx
                        .derived(move |r| {
                            let raw = match external_extent {
                                Some(sig) => *r.read(sig)?,
                                None => match *r.read(internal_extent)? {
                                    Some(px) => px,
                                    None => r.read(drawer_visual)?.style.default_extent,
                                },
                            };
                            Ok(clamp_extent(raw, min_extent, max_extent))
                        })
                        .expect("drawer effective extent");

                    let rendered_extent = cx
                        .derived(move |r| {
                            Ok(px(r.read(effective_extent)?.get()
                                + r.read(paddings)?.extent_bonus.get()))
                        })
                        .expect("drawer rendered extent");

                    let mut surface = div()
                        .relative()
                        .overflow_hidden()
                        .pointer_events(PointerEvents::Auto)
                        .pt(Property::from_signal(paddings, |p| p.surface_top))
                        .pb(Property::from_signal(paddings, |p| p.surface_bottom))
                        .bind_base_style(drawer_visual, true, move |v, s| {
                            let st = &v.style;
                            s.gap(if has_body { px(0.0) } else { st.surface_gap })
                                .rounded(st.surface_radius)
                                .bg(Background::Fixed(st.surface_bg.clone()))
                                .shadow(Rc::clone(&st.surface_shadows))
                                .outline_style(v.focus_ring.style)
                                .outline_width(v.focus_ring.width)
                                .outline_offset(v.focus_ring.offset)
                                .outline_color(v.focus_ring.color)
                        })
                        .transform(Property::from_signal(slide_progress, move |&p| {
                            side.slide_transform(p)
                        }))
                        .on_frame_when(motion_active, {
                            let motion = Rc::clone(&motion);
                            let close_drawer = Rc::clone(&close_drawer);
                            move |now, cx| {
                                step_drawer_motion(
                                    now,
                                    &motion,
                                    slide_progress,
                                    backdrop_opacity,
                                    motion_active,
                                    &close_drawer,
                                    cx,
                                )
                            }
                        })
                        .paint({
                            let measured_extent = Rc::clone(&measured_extent);
                            move |paint_cx| {
                                let extent = if side.is_horizontal() {
                                    paint_cx.size.width.get()
                                } else {
                                    paint_cx.size.height.get()
                                };
                                if extent > 1.0 {
                                    measured_extent.set(extent);
                                }
                                Ok(())
                            }
                        })
                        .flex()
                        .flex_col()
                        .items_stretch()
                        .key_context(key_context::DRAWER)
                        .role(role)
                        .label(surface_label)
                        .on_focus_visible(move |visible, cx| cx.set(surface_focus_visible, visible))
                        .on_blur(move |cx| cx.set(surface_focus_visible, false))
                        .on_pointer_down(|_, _| Ok(()));

                    if dismiss_on_swipe {
                        let motion = Rc::clone(&motion);
                        let measured_extent = Rc::clone(&measured_extent);
                        let close_drawer = Rc::clone(&close_drawer);
                        let body_scroll = body_scroll.clone();
                        surface = surface.on_touch_pan(move |event: &TouchPanEvent, cx| {
                            let extent = {
                                let measured = measured_extent.get();
                                if measured > 1.0 {
                                    measured
                                } else {
                                    cx.read(rendered_extent)?.get().max(120.0)
                                }
                            };
                            let animated = cx.read(drawer_visual)?.animations_enabled
                                && !transition_duration.is_zero();
                            let now = Instant::now();
                            match event.phase {
                                TouchPanPhase::Start => {
                                    let mut state = motion.borrow_mut();
                                    if matches!(
                                        state.phase,
                                        DrawerMotionPhase::Settling { dismissing: true }
                                    ) {
                                        return Ok(TouchPanResponse::Ignore);
                                    }
                                    state.drag_start = event.sample.position;
                                    state.drag_claimed = false;
                                    state.drag_outward = 0.0;
                                    state.sample_len = 0;
                                    Ok(TouchPanResponse::Pending)
                                }
                                TouchPanPhase::Move => {
                                    let mut state = motion.borrow_mut();
                                    let dx = (event.sample.position.x - state.drag_start.x).get();
                                    let dy = (event.sample.position.y - state.drag_start.y).get();
                                    let outward = side.outward_delta(dx, dy);
                                    let cross = side.cross_delta(dx, dy);
                                    if !state.drag_claimed {
                                        if dx.hypot(dy) < DRAWER_SWIPE_SLOP_PX {
                                            return Ok(TouchPanResponse::Pending);
                                        }
                                        if outward <= 0.0 || cross.abs() >= outward.abs() {
                                            return Ok(TouchPanResponse::Ignore);
                                        }
                                        if let Some(metrics) =
                                            body_scroll.as_ref().and_then(ScrollHandle::metrics)
                                        {
                                            let blocked_by_scroll = match side {
                                                DrawerSide::Bottom => metrics.offset.y.get() > 0.5,
                                                DrawerSide::Top => {
                                                    metrics.offset.y.get() + 0.5
                                                        < metrics.max_offset.height.get()
                                                }
                                                DrawerSide::Left | DrawerSide::Right => false,
                                            };
                                            if blocked_by_scroll {
                                                return Ok(TouchPanResponse::Ignore);
                                            }
                                        }
                                        state.drag_claimed = true;
                                        state.phase = DrawerMotionPhase::Dragging;
                                        drop(state);
                                        cx.set(motion_active, false)?;
                                        state = motion.borrow_mut();
                                    }
                                    let clamped = outward.clamp(0.0, extent);
                                    state.drag_outward = clamped;
                                    state.record_sample(outward, now);
                                    let progress = (1.0 - clamped / extent).clamp(0.0, 1.0);
                                    drop(state);
                                    cx.set(slide_progress, progress)?;
                                    cx.set(backdrop_opacity, progress)?;
                                    Ok(TouchPanResponse::Claim)
                                }
                                TouchPanPhase::End => {
                                    let (was_claimed, should_dismiss, current_progress) = {
                                        let mut state = motion.borrow_mut();
                                        if !state.drag_claimed {
                                            return Ok(TouchPanResponse::Ignore);
                                        }
                                        state.drag_claimed = false;
                                        let dx =
                                            (event.sample.position.x - state.drag_start.x).get();
                                        let dy =
                                            (event.sample.position.y - state.drag_start.y).get();
                                        let outward = side.outward_delta(dx, dy).clamp(0.0, extent);
                                        state.drag_outward = outward;
                                        let velocity = state.release_velocity(now);
                                        let dismiss = outward >= extent * DRAWER_DISMISS_RATIO
                                            || (outward >= DRAWER_FLING_MIN_DRAG_PX
                                                && velocity
                                                    >= DRAWER_FLING_MIN_VELOCITY_PX_PER_SEC);
                                        let progress = (1.0 - outward / extent).clamp(0.0, 1.0);
                                        if animated {
                                            state.start_settle(
                                                progress,
                                                dismiss,
                                                transition_duration,
                                            );
                                        } else {
                                            state.phase = DrawerMotionPhase::Idle;
                                        }
                                        (true, dismiss, progress)
                                    };
                                    if !was_claimed {
                                        return Ok(TouchPanResponse::Ignore);
                                    }
                                    if animated {
                                        cx.set(slide_progress, current_progress)?;
                                        cx.set(backdrop_opacity, current_progress)?;
                                        cx.set(motion_active, true)?;
                                    } else if should_dismiss {
                                        cx.set(slide_progress, 0.0)?;
                                        cx.set(backdrop_opacity, 0.0)?;
                                        close_drawer(cx)?;
                                    } else {
                                        cx.set(slide_progress, 1.0)?;
                                        cx.set(backdrop_opacity, 1.0)?;
                                    }
                                    Ok(TouchPanResponse::Claim)
                                }
                                TouchPanPhase::Cancel => {
                                    let was_claimed = {
                                        let mut state = motion.borrow_mut();
                                        if !state.drag_claimed {
                                            false
                                        } else {
                                            state.drag_claimed = false;
                                            let progress =
                                                (1.0 - state.drag_outward / extent).clamp(0.0, 1.0);
                                            if animated {
                                                state.start_settle(
                                                    progress,
                                                    false,
                                                    transition_duration,
                                                );
                                            } else {
                                                state.phase = DrawerMotionPhase::Idle;
                                            }
                                            true
                                        }
                                    };
                                    if !was_claimed {
                                        return Ok(TouchPanResponse::Ignore);
                                    }
                                    if animated {
                                        cx.set(motion_active, true)?;
                                    } else {
                                        cx.set(slide_progress, 1.0)?;
                                        cx.set(backdrop_opacity, 1.0)?;
                                    }
                                    Ok(TouchPanResponse::Claim)
                                }
                            }
                        });
                    }

                    surface = if side.is_horizontal() {
                        surface
                            .w(Property::from_signal(rendered_extent, |&e| Length::from(e)))
                            .max_w(percent(100.0))
                            .h_full()
                    } else {
                        surface
                            .w_full()
                            .h(Property::from_signal(rendered_extent, |&e| Length::from(e)))
                            .max_h(percent(100.0))
                    };

                    surface = apply_surface_borders(surface, side, drawer_visual);

                    if auto_focus_surface {
                        surface = surface.focusable().auto_focus();
                    }

                    if has_header {
                        let mut text_col = div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w(px(0.0))
                            .bind_base_style(drawer_visual, true, |v, s| s.gap(v.style.header_gap));
                        if let Some(title_prop) = title {
                            text_col = text_col.child(text(title_prop).bind_base_style(
                                drawer_visual,
                                true,
                                |v, s| {
                                    let st = &v.style;
                                    s.text_size(st.title_size)
                                        .font_weight(st.title_weight)
                                        .text_color(st.title_color)
                                },
                            ));
                        }
                        if let Some(desc_prop) = description {
                            text_col = text_col.child(text(desc_prop).bind_base_style(
                                drawer_visual,
                                true,
                                |v, s| {
                                    let st = &v.style;
                                    s.text_size(st.description_size)
                                        .font_weight(st.description_weight)
                                        .text_color(st.description_color)
                                },
                            ));
                        }

                        let mut header_row = div()
                            .flex()
                            .items_start()
                            .justify_between()
                            .gap(px(12.0))
                            .pl(Property::from_signal(paddings, |p| p.section_left))
                            .pr(Property::from_signal(paddings, |p| p.section_right))
                            .flex_shrink(0.0)
                            .child(text_col);

                        if has_body {
                            header_row = header_row.bind_base_style(drawer_visual, true, |v, s| {
                                let st = &v.style;
                                let gap = (st.surface_gap.get()
                                    - st.body_padding.top.get().min(DEFAULT_BODY_CLIP_INSET))
                                .max(0.0);
                                s.pb(px(gap))
                            });
                        }

                        if show_close_button {
                            let close_hovered = cx.signal(false);
                            let close_pressed = cx.signal(false);
                            let close_focus_visible = cx.signal(false);
                            let close_visual = cx
                                .derived(move |r| {
                                    let st = &r.read(drawer_visual)?.style;
                                    let hov = *r.read(close_hovered)?;
                                    let prs = *r.read(close_pressed)?;
                                    let foc = *r.read(close_focus_visible)?;
                                    Ok(CloseButtonVisual {
                                        size: st.close_size,
                                        radius: st.close_radius,
                                        bg: Fill::Solid(if prs {
                                            st.close_press_bg
                                        } else if hov {
                                            st.close_hover_bg
                                        } else {
                                            st.close_bg
                                        }),
                                        fg: if hov || prs {
                                            st.close_hover_fg
                                        } else {
                                            st.close_fg
                                        },
                                        focus_ring: if foc {
                                            st.close_focus_ring
                                        } else {
                                            FocusRingStyle::NONE
                                        },
                                    })
                                })
                                .expect("close button visual");
                            let icon_fg = cx
                                .derived(move |r| Ok(r.read(close_visual)?.fg))
                                .expect("close icon color");
                            let clear_icon = resolved_icons.resolve(BuiltinIcon::Clear).render(
                                &IconContext {
                                    size: Length::from(px(14.0)).into(),
                                    color: icon_fg,
                                },
                                cx,
                            );
                            let press_close = Pressable::new({
                                let close_drawer = Rc::clone(&close_drawer);
                                move |cx| close_drawer(cx)
                            })
                            .pressed_signal(close_pressed);

                            let close_btn = div()
                                .bind_base_style(close_visual, true, |v, s| {
                                    s.w(v.size)
                                        .h(v.size)
                                        .rounded(v.radius)
                                        .bg(Background::Fixed(v.bg.clone()))
                                        .outline_style(v.focus_ring.style)
                                        .outline_width(v.focus_ring.width)
                                        .outline_offset(v.focus_ring.offset)
                                        .outline_color(v.focus_ring.color)
                                })
                                .cursor(Cursor::Pointer)
                                .flex()
                                .items_center()
                                .justify_center()
                                .flex_shrink(0.0)
                                .transition(
                                    [TransitionProperty::BackgroundColor],
                                    Transition::new(timing),
                                )
                                .role(Role::Button)
                                .label("Close")
                                .pressable(press_close)
                                .on_hover(move |entered, cx| cx.set(close_hovered, entered))
                                .on_focus_visible(move |vis, cx| cx.set(close_focus_visible, vis))
                                .on_blur(move |cx| cx.set(close_focus_visible, false))
                                .child(clear_icon);
                            header_row = header_row.child(close_btn);
                        }

                        surface = surface.child(header_row);
                    }

                    if let Some(body_factory) = body {
                        let body_scroll = body_scroll.expect("drawer body scroll");
                        let body_viewport = div()
                            .flex()
                            .flex_col()
                            .items_stretch()
                            .flex_1()
                            .min_h(px(0.0))
                            .overflow_y_scroll()
                            .track_scroll(&body_scroll)
                            .bind_base_style(drawer_visual, true, |v, s| {
                                let st = &v.style;
                                s.pt(st.body_padding.top)
                                    .pb(st.body_padding.bottom)
                                    .gap(st.body_gap)
                            })
                            .text_color(Property::from_signal(drawer_visual, |v| {
                                v.style.body_color
                            }))
                            .pl(Property::from_signal(paddings, |p| p.body_left))
                            .pr(Property::from_signal(paddings, |p| p.body_right))
                            .child(body_factory());

                        let body_container = div()
                            .relative()
                            .flex()
                            .flex_col()
                            .items_stretch()
                            .flex_1()
                            .min_h(px(0.0))
                            .child(body_viewport)
                            .child(
                                ThemedScrollbar::vertical(&body_scroll)
                                    .variant("thin")
                                    .overlay_vertical(px(4.0), px(4.0), px(2.0)),
                            );

                        surface = surface.child(body_container);
                    }

                    if let Some(footer_factory) = footer {
                        let footer_row = div()
                            .flex()
                            .items_center()
                            .justify_end()
                            .bind_base_style(drawer_visual, true, move |v, s| {
                                let st = &v.style;
                                let pt = if has_body {
                                    (st.surface_gap.get()
                                        - st.body_padding.bottom.get().min(DEFAULT_BODY_CLIP_INSET))
                                    .max(0.0)
                                } else {
                                    0.0
                                };
                                s.gap(st.footer_gap).pt(px(pt))
                            })
                            .pl(Property::from_signal(paddings, |p| p.section_left))
                            .pr(Property::from_signal(paddings, |p| p.section_right))
                            .flex_shrink(0.0)
                            .child(provide_context(footer_registry, footer_factory()));
                        surface = surface.child(footer_row);
                    }

                    if resizable {
                        surface = surface.child(build_resize_handle(
                            drawer_visual,
                            ResizeHandleSpec {
                                side,
                                extent_sig: effective_extent,
                                external_extent,
                                internal_extent,
                                min_extent,
                                max_extent,
                                on_resize: on_resize.clone(),
                            },
                            cx,
                        ));
                    }

                    if let Some(decorator) = decorator {
                        surface = decorator(surface, cx);
                    }
                    surface.style().refine(&user_style);

                    let backdrop_bg = cx
                        .derived(move |r| {
                            if !is_modal {
                                return Ok(Rgba::new(0, 0, 0, 0));
                            }
                            let base = r.read(drawer_visual)?.style.backdrop_bg;
                            let opacity = r.read(backdrop_opacity)?.clamp(0.0, 1.0);
                            if opacity >= 0.999 {
                                return Ok(base);
                            }
                            let alpha =
                                (f32::from(base.alpha) * opacity).round().clamp(0.0, 255.0) as u8;
                            Ok(Rgba::new(base.red, base.green, base.blue, alpha))
                        })
                        .expect("drawer backdrop bg");

                    let mut backdrop = div()
                        .w_full()
                        .h_full()
                        .pt(Property::from_signal(paddings, |p| p.backdrop_top))
                        .pr(Property::from_signal(paddings, |p| p.backdrop_right))
                        .pb(Property::from_signal(paddings, |p| p.backdrop_bottom))
                        .pl(Property::from_signal(paddings, |p| p.backdrop_left))
                        .flex()
                        .items_stretch()
                        .bg(Property::from_signal(backdrop_bg, |&c| Background::from(c)))
                        .pointer_events(if is_modal {
                            PointerEvents::Auto
                        } else {
                            PointerEvents::None
                        });

                    backdrop = match side {
                        DrawerSide::Right => backdrop.flex_row().justify_end(),
                        DrawerSide::Left => backdrop.flex_row().justify_start(),
                        DrawerSide::Top => backdrop.flex_col().justify_start(),
                        DrawerSide::Bottom => backdrop.flex_col().justify_end(),
                    };

                    if is_modal {
                        backdrop = backdrop.on_pointer_down({
                            let close_drawer = Rc::clone(&close_drawer);
                            move |event, cx| {
                                if close_on_backdrop && event.is_primary_action() {
                                    close_drawer(cx)?;
                                }
                                Ok(())
                            }
                        });
                    }

                    backdrop.child(surface)
                })
            }
        })
        .position(OverlayPosition::Viewport)
        .modal(is_modal)
        .restore_focus(is_modal)
        .dismiss_on_escape(self.close_on_escape)
        .dismiss_on_outside_pointer(!is_modal && close_on_backdrop)
        .consume_outside_pointer(is_modal)
        .on_dismiss({
            let close_drawer = Rc::clone(&close_drawer);
            move |cx| close_drawer(cx)
        });

        if confirm_on_enter {
            drawer_overlay = drawer_overlay.on_enter(move |cx| {
                if !*cx.read(open)? {
                    return Ok(false);
                }
                if let Some(cb) = &on_confirm {
                    cb(cx)?;
                    return Ok(true);
                }
                let registry = registry_holder.borrow().clone();
                if let Some(registry) = registry {
                    return registry.invoke_default(cx);
                }
                Ok(false)
            });
        }

        div().display(Display::None).overlay(drawer_overlay)
    }
}
