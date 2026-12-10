//! Animated, draggable modal [`BottomSheet`] styled through the `"bottom_sheet"` recipe.
//!
//! Follows GPUI / Material 3 modal sheet ergonomics:
//! - Smooth damped-spring slide-up on open and slide-down before unmount on close;
//! - Interactive drag handle with 1:1 downward tracking, elastic upward resistance, velocity /
//!   distance dismiss threshold (`72px`), and spring snap-back when released early;
//! - Viewport-anchored modal [`Overlay`] with focus restoration, backdrop dismissal, `Escape`
//!   dismissal, header title/description/close button, clamped body, and optional footer slot.
use std::{cell::RefCell, rc::Rc, time::Duration};

use anyhow::Result;
use solor::{
    AbsoluteLength, AnyElement, Context, Fill, IntoElement, Length, Overlay, OverlayPosition,
    ParentElement, Pressable, ReadContext, Render, Rgba, ScrollHandle, SharedString, Signal,
    Styled, component, div, percent,
    pointer::PointerId,
    px, rgb,
    semantics::Role,
    style::{
        Background, BorderStyle, BoxShadow, Cursor, Display, PointerEvents, Property, Transform,
    },
    text,
};

use super::{
    ThemedScrollbar,
    shared::{build_resolve_context, resolve_with_layers, resolved_color, resolved_px},
};
use crate::{
    icon::{BuiltinIcon, IconContext, WidgetIcons, resolve_icons},
    style::{Resolved, State, StateSelector, StylePatch},
    theme::{ThemeRuntime, ThemeScope, resolve_runtime, resolve_scope_stack},
};

type CloseCallback = Rc<dyn Fn(&mut Context<'_>) -> Result<()>>;
type OpenChangeCallback = Rc<dyn Fn(bool, &mut Context<'_>) -> Result<()>>;
type SlotBuilder = Rc<dyn Fn(&mut Context<'_>) -> AnyElement>;

const SHEET_SLIDE_DISTANCE: f32 = 360.0;
const DISMISS_DRAG_THRESHOLD: f32 = 72.0;
const SPRING_STIFFNESS: f32 = 380.0;
const SPRING_DAMPING_RATIO: f32 = 0.88;

#[derive(Clone, Copy, Debug)]
struct SheetDrag {
    pointer_id: PointerId,
    start_y: f32,
}

#[derive(Clone, Copy, Debug)]
struct SheetSpring {
    pos: f32, // 0.0 = open at rest, 1.0 = slid completely off-screen bottom
    vel: f32,
    last_time: Option<Duration>,
}

impl SheetSpring {
    fn step(&mut self, target: f32, dt: f32) -> bool {
        let damping = 2.0 * SPRING_DAMPING_RATIO * SPRING_STIFFNESS.sqrt();
        let substeps = ((dt / 0.008).ceil() as usize).clamp(1, 8);
        let h = dt / substeps as f32;
        for _ in 0..substeps {
            let accel = -SPRING_STIFFNESS * (self.pos - target) - damping * self.vel;
            self.vel += accel * h;
            self.pos += self.vel * h;
        }
        if (self.pos - target).abs() < 0.002 && self.vel.abs() < 0.005 {
            self.pos = target;
            self.vel = 0.0;
            false
        } else {
            true
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct BottomSheetVisual {
    padding: f32,
    gap: f32,
    top_radius: f32,
    bg: Rgba,
    fg: Rgba,
    border_width: f32,
    border_color: Rgba,
    shadows: Rc<[BoxShadow]>,
    backdrop_bg: Rgba,
    handle_w: f32,
    handle_h: f32,
    handle_radius: f32,
    handle_bg: Rgba,
    title_fg: Rgba,
    title_size: f32,
    title_weight: u16,
    desc_fg: Rgba,
    desc_size: f32,
    desc_weight: u16,
    close_fg: Rgba,
    close_hover_fg: Rgba,
    close_hover_bg: Rgba,
    close_radius: f32,
    animations_enabled: bool,
}

fn compute_bottom_sheet_visual(
    r: &ReadContext<'_>,
    runtime: ThemeRuntime,
    scopes: &[ThemeScope],
) -> Result<BottomSheetVisual> {
    let state = r.read(runtime.state_signal())?;
    let fallback = BottomSheetVisual {
        padding: 20.0,
        gap: 12.0,
        top_radius: 16.0,
        bg: rgb(0xffffff),
        fg: rgb(0x202126),
        border_width: 1.0,
        border_color: rgb(0xdadce0),
        shadows: Rc::from([]),
        backdrop_bg: Rgba::new(0, 0, 0, 96),
        handle_w: 32.0,
        handle_h: 4.0,
        handle_radius: 999.0,
        handle_bg: Rgba::new(120, 120, 130, 120),
        title_fg: rgb(0x202126),
        title_size: 18.0,
        title_weight: 600,
        desc_fg: rgb(0x5f6368),
        desc_size: 13.0,
        desc_weight: 400,
        close_fg: rgb(0x5f6368),
        close_hover_fg: rgb(0x202126),
        close_hover_bg: Rgba::new(0, 0, 0, 18),
        close_radius: 8.0,
        animations_enabled: !state.reduced_motion,
    };
    let (Ok(recipe), Ok(ctx)) = (
        state.styles.recipe("bottom_sheet"),
        build_resolve_context(state, scopes, &[]),
    ) else {
        return Ok(fallback);
    };
    let sel = StateSelector::default();
    let mut hover_sel = StateSelector::default();
    hover_sel.0.insert(State::Hovered);
    let resolve = |part: Option<&str>, s: &StateSelector| {
        resolve_with_layers(
            recipe,
            None,
            None,
            &StylePatch::default(),
            None,
            &ctx,
            s,
            part,
        )
    };
    let (Ok(root), Ok(backdrop), Ok(handle), Ok(title), Ok(desc), Ok(close_rest), Ok(close_hov)) = (
        resolve(None, &sel),
        resolve(Some("backdrop"), &sel),
        resolve(Some("handle"), &sel),
        resolve(Some("title"), &sel),
        resolve(Some("description"), &sel),
        resolve(Some("close_button"), &sel),
        resolve(Some("close_button"), &hover_sel),
    ) else {
        return Ok(fallback);
    };
    let shadows = match &root.shadows {
        Resolved::Value(s) => Rc::clone(s),
        Resolved::Clear | Resolved::Unset => Rc::from([]),
    };
    let close_fg = resolved_color(&close_rest.foreground, rgb(0x5f6368));
    Ok(BottomSheetVisual {
        padding: resolved_px(&root.padding_top, 20.0).get(),
        gap: resolved_px(&root.gap, 12.0).get(),
        top_radius: resolved_px(&root.radius, 16.0).get(),
        bg: resolved_color(&root.background, rgb(0xffffff)),
        fg: resolved_color(&root.foreground, rgb(0x202126)),
        border_width: resolved_px(&root.border_width, 0.0).get(),
        border_color: resolved_color(&root.border_color, Rgba::new(0, 0, 0, 0)),
        shadows,
        backdrop_bg: resolved_color(&backdrop.background, Rgba::new(0, 0, 0, 96)),
        handle_w: resolved_px(&handle.width, 32.0).get(),
        handle_h: resolved_px(&handle.height, 4.0).get(),
        handle_radius: resolved_px(&handle.radius, 999.0).get(),
        handle_bg: resolved_color(&handle.background, Rgba::new(120, 120, 130, 120)),
        title_fg: resolved_color(&title.foreground, rgb(0x202126)),
        title_size: resolved_px(&title.font_size, 18.0).get(),
        title_weight: title.font_weight.unwrap_or(600),
        desc_fg: resolved_color(&desc.foreground, rgb(0x5f6368)),
        desc_size: resolved_px(&desc.font_size, 13.0).get(),
        desc_weight: desc.font_weight.unwrap_or(400),
        close_fg,
        close_hover_fg: resolved_color(&close_hov.foreground, rgb(0x202126)),
        close_hover_bg: resolved_color(&close_hov.background, Rgba::new(0, 0, 0, 18)),
        close_radius: resolved_px(&close_rest.radius, 8.0).get(),
        animations_enabled: !state.reduced_motion,
    })
}

/// Modal bottom sheet adapting to the active design pack (`"bottom_sheet"` recipe).
pub struct BottomSheet {
    open: Signal<bool>,
    title: Option<Property<SharedString>>,
    description: Option<Property<SharedString>>,
    show_drag_handle: bool,
    show_close_button: bool,
    close_on_backdrop: bool,
    close_on_escape: bool,
    max_width: f32,
    body: Option<SlotBuilder>,
    footer: Option<SlotBuilder>,
    on_close: Option<CloseCallback>,
    on_open_change: Option<OpenChangeCallback>,
    icons: WidgetIcons,
    theme: Option<ThemeRuntime>,
}

impl BottomSheet {
    /// Creates a bottom sheet controlled by `open`.
    pub fn new(open: Signal<bool>) -> Self {
        Self {
            open,
            title: None,
            description: None,
            show_drag_handle: true,
            show_close_button: true,
            close_on_backdrop: true,
            close_on_escape: true,
            max_width: 640.0,
            body: None,
            footer: None,
            on_close: None,
            on_open_change: None,
            icons: WidgetIcons::default(),
            theme: None,
        }
    }

    /// Sets an optional title displayed in the sheet header.
    pub fn title(mut self, title: impl Into<Property<SharedString>>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Sets an optional descriptive subtitle displayed beneath the title.
    pub fn description(mut self, description: impl Into<Property<SharedString>>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Controls whether the draggable centered pill handle is shown (`true` by default).
    pub fn show_drag_handle(mut self, show: bool) -> Self {
        self.show_drag_handle = show;
        self
    }

    /// Controls whether a header close (`×`) button is shown (`true` by default).
    pub fn show_close_button(mut self, show: bool) -> Self {
        self.show_close_button = show;
        self
    }

    /// Controls whether clicking the scrim backdrop closes the sheet (`true` by default).
    pub fn close_on_backdrop(mut self, close: bool) -> Self {
        self.close_on_backdrop = close;
        self
    }

    /// Controls whether pressing `Escape` closes the sheet (`true` by default).
    pub fn close_on_escape(mut self, close: bool) -> Self {
        self.close_on_escape = close;
        self
    }

    /// Alias for [`Self::close_on_backdrop`].
    pub fn dismiss_on_backdrop(self, dismiss: bool) -> Self {
        self.close_on_backdrop(dismiss)
    }

    /// Alias for [`Self::close_on_escape`].
    pub fn dismiss_on_escape(self, dismiss: bool) -> Self {
        self.close_on_escape(dismiss)
    }

    /// Sets the maximum width of the sheet surface in logical pixels (defaults to `640.0`).
    pub fn max_width(mut self, width: f32) -> Self {
        self.max_width = width.max(240.0);
        self
    }

    /// Sets the body builder invoked each time the sheet mounts.
    pub fn content<E: IntoElement>(mut self, f: impl Fn(&mut Context<'_>) -> E + 'static) -> Self {
        self.body = Some(Rc::new(move |cx| f(cx).into_element()));
        self
    }

    /// Sets an optional footer action row builder pinned below the sheet body.
    pub fn footer<E: IntoElement>(mut self, f: impl Fn(&mut Context<'_>) -> E + 'static) -> Self {
        self.footer = Some(Rc::new(move |cx| f(cx).into_element()));
        self
    }

    /// Registers a callback invoked whenever the sheet is dismissed.
    pub fn on_close(mut self, f: impl Fn(&mut Context<'_>) -> Result<()> + 'static) -> Self {
        self.on_close = Some(Rc::new(f));
        self
    }

    /// Registers a callback invoked when user dismissal changes the open state to `false`.
    pub fn on_open_change(
        mut self,
        f: impl Fn(bool, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_open_change = Some(Rc::new(f));
        self
    }

    /// Binds this bottom sheet to an explicit [`ThemeRuntime`].
    pub fn theme(mut self, theme: ThemeRuntime) -> Self {
        self.theme = Some(theme);
        self
    }
}

impl Render for BottomSheet {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_runtime(cx, self.theme);
        let ancestor_scopes = resolve_scope_stack(cx).unwrap_or_else(|| Rc::from([]));
        let resolved_icons = Rc::new(resolve_icons(cx, &self.icons));
        let open_sig = self.open;
        let visual = cx
            .derived(move |r| compute_bottom_sheet_visual(r, runtime, &ancestor_scopes))
            .expect("bottom sheet visual");

        let on_close = self.on_close;
        let on_open_change = self.on_open_change;
        let close_sheet: CloseCallback = Rc::new(move |cx| {
            if *cx.read(open_sig)? {
                cx.set(open_sig, false)?;
                if let Some(cb) = &on_open_change {
                    cb(false, cx)?;
                }
                if let Some(cb) = &on_close {
                    cb(cx)?;
                }
            }
            Ok(())
        });

        // Keep the overlay mounted while the slide-down exit animation finishes.
        let initial_open = *cx.read(open_sig).unwrap_or(&false);
        let exit_settled = cx.signal(!initial_open);
        let mounted = cx
            .derived(move |r| {
                let is_open = *r.read(open_sig)?;
                if is_open {
                    return Ok(true);
                }
                if !r.read(visual)?.animations_enabled {
                    return Ok(false);
                }
                Ok(!*r.read(exit_settled)?)
            })
            .expect("bottom sheet mounted");

        let show_handle = self.show_drag_handle;
        let show_close = self.show_close_button;
        let dismiss_backdrop = self.close_on_backdrop;
        let dismiss_escape = self.close_on_escape;
        let max_width = self.max_width;
        let title = self.title;
        let description = self.description;
        let body = self.body;
        let footer = self.footer;
        let surface_label = title
            .clone()
            .unwrap_or_else(|| Property::from(SharedString::from_static("Bottom sheet")));

        let overlay = Overlay::new(Property::from_signal(mounted, |&v| v), {
            let resolved_icons = Rc::clone(&resolved_icons);
            let close_sheet = Rc::clone(&close_sheet);
            move || {
                let resolved_icons = Rc::clone(&resolved_icons);
                let close_sheet = Rc::clone(&close_sheet);
                let title = title.clone();
                let description = description.clone();
                let body = body.clone();
                let footer = footer.clone();
                let surface_label = surface_label.clone();

                component(move |cx| {
                    let initial_vis = cx.read(visual).expect("bottom sheet visual").clone();
                    let start_pos = if initial_vis.animations_enabled {
                        1.0_f32
                    } else {
                        0.0_f32
                    };
                    let _ = cx.set(exit_settled, false);

                    let slide_pos = cx.signal(start_pos);
                    let drag_offset = cx.signal(0.0_f32);
                    let dragging = cx.signal(false);
                    let drag_state: Rc<RefCell<Option<SheetDrag>>> = Rc::new(RefCell::new(None));
                    let spring = Rc::new(RefCell::new(SheetSpring {
                        pos: start_pos,
                        vel: 0.0,
                        last_time: None,
                    }));

                    let needs_tick = cx
                        .derived(move |r| {
                            let anim = r.read(visual)?.animations_enabled;
                            if !anim || *r.read(dragging)? {
                                return Ok(false);
                            }
                            let is_open = *r.read(open_sig)?;
                            if !is_open && !*r.read(exit_settled)? {
                                return Ok(true);
                            }
                            let target = if is_open { 0.0_f32 } else { 1.0_f32 };
                            Ok((*r.read(slide_pos)? - target).abs() > 0.002)
                        })
                        .expect("bottom sheet needs tick");

                    let sheet_transform = cx
                        .derived(move |r| {
                            let p = *r.read(slide_pos)?;
                            let drag = *r.read(drag_offset)?;
                            let y = p * SHEET_SLIDE_DISTANCE + drag;
                            Ok(Rc::from([Transform::Translate(
                                Length::from(px(0.0)),
                                Length::from(px(y)),
                            )]) as Rc<[Transform]>)
                        })
                        .expect("sheet transform");

                    let backdrop_color = cx
                        .derived(move |r| {
                            let base = r.read(visual)?.backdrop_bg;
                            let p = *r.read(slide_pos)?;
                            let drag =
                                (*r.read(drag_offset)? / SHEET_SLIDE_DISTANCE).clamp(0.0, 1.0);
                            let alpha_factor = (1.0 - p - drag * 0.6).clamp(0.0, 1.0);
                            Ok(Rgba::new(
                                base.red,
                                base.green,
                                base.blue,
                                (f32::from(base.alpha) * alpha_factor).round() as u8,
                            ))
                        })
                        .expect("sheet backdrop color");

                    let mut sheet = div()
                        .flex()
                        .flex_col()
                        .items_stretch()
                        .w_full()
                        .max_w(px(max_width))
                        .max_h(percent(82.0))
                        .overflow_hidden()
                        .pointer_events(PointerEvents::Auto)
                        .pt(Property::from_signal(visual, move |v| {
                            AbsoluteLength::from(px(if show_handle {
                                (v.padding * 0.5).max(10.0)
                            } else {
                                v.padding
                            }))
                        }))
                        .px(Property::from_signal(visual, |v| {
                            AbsoluteLength::from(px(v.padding))
                        }))
                        .pb(Property::from_signal(visual, |v| {
                            AbsoluteLength::from(px(v.padding))
                        }))
                        .gap(Property::from_signal(visual, |v| {
                            AbsoluteLength::from(px(v.gap))
                        }))
                        .rounded_tl(Property::from_signal(visual, |v| {
                            AbsoluteLength::from(px(v.top_radius))
                        }))
                        .rounded_tr(Property::from_signal(visual, |v| {
                            AbsoluteLength::from(px(v.top_radius))
                        }))
                        .rounded_bl(px(0.0))
                        .rounded_br(px(0.0))
                        .bg(Property::from_signal(visual, |v| {
                            Background::Fixed(Fill::Solid(v.bg))
                        }))
                        .text_color(Property::from_signal(visual, |v| v.fg))
                        .border_t(Property::from_signal(visual, |v| {
                            AbsoluteLength::from(px(v.border_width))
                        }))
                        .border_l(Property::from_signal(visual, |v| {
                            AbsoluteLength::from(px(v.border_width))
                        }))
                        .border_r(Property::from_signal(visual, |v| {
                            AbsoluteLength::from(px(v.border_width))
                        }))
                        .border_b(px(0.0))
                        .border_style(BorderStyle::Solid)
                        .border_color(Property::from_signal(visual, |v| v.border_color))
                        .shadow(Property::from_signal(visual, |v| Rc::clone(&v.shadows)))
                        .transform(Property::from_signal(sheet_transform, Rc::clone))
                        .role(Role::Dialog)
                        .label(surface_label)
                        .focusable()
                        .auto_focus()
                        .on_pointer_down(|_, _| Ok(()))
                        .on_frame_when(needs_tick, {
                            let spring = Rc::clone(&spring);
                            move |now, cx| {
                                let is_open = *cx.read(open_sig)?;
                                let target = if is_open { 0.0_f32 } else { 1.0_f32 };
                                let mut s = spring.borrow_mut();
                                let dt = s
                                    .last_time
                                    .map(|prev| {
                                        now.saturating_sub(prev).as_secs_f32().clamp(0.001, 0.05)
                                    })
                                    .unwrap_or(1.0 / 60.0);
                                s.last_time = Some(now);
                                let moving = s.step(target, dt);
                                cx.set(slide_pos, s.pos)?;
                                if !moving {
                                    s.last_time = None;
                                    if !is_open {
                                        cx.set(exit_settled, true)?;
                                    }
                                }
                                Ok(())
                            }
                        });

                    let has_header = title.is_some() || description.is_some() || show_close;
                    let mut top_section = div()
                        .flex()
                        .flex_col()
                        .items_stretch()
                        .gap(px(8.0))
                        .flex_shrink(0.0);

                    if show_handle {
                        let handle_hovered = cx.signal(false);
                        let drag_down = Rc::clone(&drag_state);
                        let drag_move = Rc::clone(&drag_state);
                        let drag_up = Rc::clone(&drag_state);
                        let spring_up = Rc::clone(&spring);
                        let close_on_drag = Rc::clone(&close_sheet);

                        top_section = top_section.child(
                            div()
                                .w_full()
                                .h(px(20.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .flex_shrink(0.0)
                                .cursor(Property::from_signal(dragging, |&d| {
                                    if d { Cursor::Grabbing } else { Cursor::Grab }
                                }))
                                .on_hover(move |entered, cx| cx.set(handle_hovered, entered))
                                .on_pointer_down(move |event, cx| {
                                    if !event.is_primary_action() {
                                        return Ok(());
                                    }
                                    cx.capture_pointer();
                                    *drag_down.borrow_mut() = Some(SheetDrag {
                                        pointer_id: event.pointer_id(),
                                        start_y: event.sample.position.y.get(),
                                    });
                                    cx.set(dragging, true)
                                })
                                .on_pointer_move(move |event, cx| {
                                    let Some(d) = *drag_move.borrow() else {
                                        return Ok(());
                                    };
                                    if d.pointer_id != event.pointer_id() {
                                        return Ok(());
                                    }
                                    let raw_dy = event.sample.position.y.get() - d.start_y;
                                    // 1:1 tracking downward; soft rubber-band resistance upward.
                                    let offset = if raw_dy >= 0.0 {
                                        raw_dy
                                    } else {
                                        -(-raw_dy).sqrt() * 2.5
                                    };
                                    cx.set(drag_offset, offset)
                                })
                                .on_pointer_up(move |event, cx| {
                                    let Some(d) = *drag_up.borrow() else {
                                        return Ok(());
                                    };
                                    if d.pointer_id != event.pointer_id() {
                                        return Ok(());
                                    }
                                    *drag_up.borrow_mut() = None;
                                    let released_y = *cx.read(drag_offset)?;
                                    cx.set(dragging, false)?;
                                    cx.set(drag_offset, 0.0)?;
                                    // Transfer dragged offset seamlessly into spring position.
                                    let animations_enabled = cx.read(visual)?.animations_enabled;
                                    if released_y >= DISMISS_DRAG_THRESHOLD {
                                        let norm =
                                            (released_y / SHEET_SLIDE_DISTANCE).clamp(0.0, 1.0);
                                        {
                                            let mut s = spring_up.borrow_mut();
                                            s.pos = norm;
                                            s.vel = 0.0;
                                            s.last_time = None;
                                        }
                                        cx.set(slide_pos, norm)?;
                                        if norm >= 0.998 || !animations_enabled {
                                            cx.set(exit_settled, true)?;
                                        }
                                        close_on_drag(cx)?;
                                    } else {
                                        let norm = if animations_enabled {
                                            (released_y / SHEET_SLIDE_DISTANCE).clamp(-0.15, 1.0)
                                        } else {
                                            0.0
                                        };
                                        {
                                            let mut s = spring_up.borrow_mut();
                                            s.pos = norm;
                                            s.vel = 0.0;
                                            s.last_time = None;
                                        }
                                        cx.set(slide_pos, norm)?;
                                    }
                                    Ok(())
                                })
                                .child(
                                    div()
                                        .w(Property::from_signal(visual, |v| {
                                            Length::from(px(v.handle_w))
                                        }))
                                        .h(Property::from_signal(visual, |v| {
                                            Length::from(px(v.handle_h))
                                        }))
                                        .rounded(Property::from_signal(visual, |v| {
                                            AbsoluteLength::from(px(v.handle_radius))
                                        }))
                                        .bg(Property::from_signal(visual, |v| {
                                            Background::Fixed(Fill::Solid(v.handle_bg))
                                        }))
                                        .opacity(Property::from_signal(handle_hovered, |&h| {
                                            if h { 1.0 } else { 0.85 }
                                        })),
                                ),
                        );
                    }

                    if has_header {
                        let mut text_col =
                            div().flex().flex_col().flex_1().min_w(px(0.0)).gap(px(4.0));
                        if let Some(title) = title {
                            text_col = text_col.child(
                                text(title)
                                    .text_color(Property::from_signal(visual, |v| v.title_fg))
                                    .text_size(Property::from_signal(visual, |v| {
                                        AbsoluteLength::from(px(v.title_size))
                                    }))
                                    .font_weight(Property::from_signal(visual, |v| v.title_weight)),
                            );
                        }
                        if let Some(desc) = description {
                            text_col = text_col.child(
                                text(desc)
                                    .text_color(Property::from_signal(visual, |v| v.desc_fg))
                                    .text_size(Property::from_signal(visual, |v| {
                                        AbsoluteLength::from(px(v.desc_size))
                                    }))
                                    .font_weight(Property::from_signal(visual, |v| v.desc_weight)),
                            );
                        }

                        let mut header_row = div()
                            .flex()
                            .flex_row()
                            .items_start()
                            .justify_between()
                            .gap(px(12.0))
                            .flex_shrink(0.0)
                            .child(text_col);

                        if show_close {
                            let close_hovered = cx.signal(false);
                            let close_fg = cx
                                .derived(move |r| {
                                    let v = r.read(visual)?;
                                    Ok(if *r.read(close_hovered)? {
                                        v.close_hover_fg
                                    } else {
                                        v.close_fg
                                    })
                                })
                                .expect("sheet close fg");
                            let close_bg = cx
                                .derived(move |r| {
                                    let v = r.read(visual)?;
                                    Ok(if *r.read(close_hovered)? {
                                        v.close_hover_bg
                                    } else {
                                        Rgba::new(0, 0, 0, 0)
                                    })
                                })
                                .expect("sheet close bg");
                            let close_icon = resolved_icons.resolve(BuiltinIcon::Clear);
                            let icon_ctx = IconContext {
                                size: Property::from(Length::from(px(16.0))),
                                color: close_fg,
                            };
                            let close_press = Pressable::new({
                                let close_sheet = Rc::clone(&close_sheet);
                                move |cx| close_sheet(cx)
                            });
                            header_row = header_row.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .flex_shrink(0.0)
                                    .w(px(32.0))
                                    .h(px(32.0))
                                    .rounded(Property::from_signal(visual, |v| {
                                        AbsoluteLength::from(px(v.close_radius))
                                    }))
                                    .bg(Property::from_signal(close_bg, |&c| {
                                        Background::Fixed(Fill::Solid(c))
                                    }))
                                    .cursor(Cursor::Pointer)
                                    .role(Role::Button)
                                    .label(SharedString::from_static("Close sheet"))
                                    .tab_stop(true)
                                    .on_hover(move |entered, cx| cx.set(close_hovered, entered))
                                    .pressable(close_press)
                                    .child(close_icon.render(&icon_ctx, cx)),
                            );
                        }
                        top_section = top_section.child(header_row);
                    }
                    if show_handle || has_header {
                        sheet = sheet.child(top_section);
                    }

                    if let Some(body) = body {
                        let body_scroll = ScrollHandle::new();
                        let body_viewport = div()
                            .flex()
                            .flex_col()
                            .flex_shrink(1.0)
                            .min_h(px(0.0))
                            .items_stretch()
                            .overflow_y_scroll()
                            .track_scroll(&body_scroll)
                            .child(component(move |cx| body(cx)));
                        sheet = sheet.child(
                            div()
                                .relative()
                                .flex()
                                .flex_col()
                                .flex_shrink(1.0)
                                .min_h(px(0.0))
                                .items_stretch()
                                .child(body_viewport)
                                .child(
                                    ThemedScrollbar::vertical(&body_scroll)
                                        .variant("thin")
                                        .theme(runtime)
                                        .overlay_vertical(px(4.0), px(4.0), px(2.0)),
                                ),
                        );
                    }

                    if let Some(footer) = footer {
                        sheet = sheet.child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_end()
                                .gap(px(8.0))
                                .pt(px(4.0))
                                .flex_shrink(0.0)
                                .child(component(move |cx| footer(cx))),
                        );
                    }

                    div()
                        .w_full()
                        .h_full()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_end()
                        .bg(Property::from_signal(backdrop_color, |&c| {
                            Background::from(c)
                        }))
                        .pointer_events(PointerEvents::Auto)
                        .on_pointer_down({
                            let close_sheet = Rc::clone(&close_sheet);
                            move |event, cx| {
                                if dismiss_backdrop && event.is_primary_action() {
                                    close_sheet(cx)?;
                                }
                                Ok(())
                            }
                        })
                        .child(sheet)
                })
            }
        })
        .position(OverlayPosition::Viewport)
        .modal(true)
        .restore_focus(true)
        .dismiss_on_escape(dismiss_escape)
        .consume_outside_pointer(true)
        .on_dismiss(move |cx| close_sheet(cx));

        div().display(Display::None).overlay(overlay)
    }
}
