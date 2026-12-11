//! Animated, draggable modal [`BottomSheet`] styled through the `"bottom_sheet"` recipe.
//!
//! Features:
//! - Two-pass [`SheetFrame`] layout that measures intrinsic content height, fits a collapsed
//!   detent (capped at `72%` of the safe viewport when [`BottomSheet::expandable`] is enabled,
//!   or `90%` otherwise), and slides by the sheet's true rendered height;
//! - Safe-area and IME keyboard avoidance ([`BottomSheet::avoid_safe_area`]): top/side safe areas
//!   and keyboard bottom lift apply to the overlay container, while the bottom safe area sits
//!   inside the sheet panel so its surface flows edge-to-edge behind system gesture bars;
//! - Generous `36px` drag handle, blank-surface mouse dragging, and three-route touch-scroll
//!   coordination (`Continuous`, `List`, `Sheet`) with velocity snapping, reversal-safe dismissal,
//!   coordinated list inertia, and elastic rubber-band overscroll at list edges;
//! - Closing input shield, focus restoration, backdrop/Escape dismissal, and opt-out exclusions
//!   via [`sheet_gesture_exclusion`].
mod gesture;
mod sheet_frame;

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

use crate::{Interactive, Pressable};
use anyhow::Result;
use solor::{
    AbsoluteLength, AnyElement, Context, Div, Fill, Instant, IntoElement, Length, Overlay,
    OverlayPosition, ParentElement, ReadContext, Render, Rgba, ScrollHandle, SharedString, Signal,
    Styled, component, div, element,
    platform::WindowInsets,
    pointer::PointerKind,
    px, rgb,
    semantics::Role,
    style::{
        Background, BorderStyle, BoxShadow, Cursor, Display, PointerEvents, Property, Transform,
    },
    text,
};

use self::{
    gesture::{DEFAULT_ANIMATION_DURATION, SheetController},
    sheet_frame::{SheetFrame, SheetMetrics, SheetPose},
};
use super::{
    ThemedScrollbar,
    shared::{build_resolve_context, resolve_with_layers, resolved_color, resolved_px},
};
use crate::{
    icon::{BuiltinIcon, IconContext, WidgetIcons, resolve_icons},
    style::{Resolved, State, StateSelector, StylePatch},
    theme::{
        ThemeRuntime, ThemeScope, resolve_runtime, resolve_scope_stack, resolve_window_insets,
    },
};

type CloseCallback = Rc<dyn Fn(&mut Context<'_>) -> Result<()>>;
type OpenChangeCallback = Rc<dyn Fn(bool, &mut Context<'_>) -> Result<()>>;
type SlotBuilder = Rc<dyn Fn(&mut Context<'_>) -> AnyElement>;

const SHEET_HANDLE_HIT_HEIGHT: f32 = 36.0;

/// Wraps `child` so touch drags starting inside it keep their own scrolling or dragging
/// without triggering an enclosing [`BottomSheet`]'s surface drag or detent gesture.
pub fn sheet_gesture_exclusion(child: impl IntoElement) -> Div {
    div().touch_pan_exclude(true).child(child)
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
        handle_w: 36.0,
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
        handle_w: resolved_px(&handle.width, 36.0).get(),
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
    avoid_safe_area: bool,
    drag_to_dismiss: bool,
    expandable: bool,
    initial_expanded: bool,
    animation_duration: Duration,
    max_width: f32,
    body: Option<SlotBuilder>,
    footer: Option<SlotBuilder>,
    on_close: Option<CloseCallback>,
    on_open_change: Option<OpenChangeCallback>,
    icons: WidgetIcons,
    insets: Option<Signal<WindowInsets>>,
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
            avoid_safe_area: true,
            drag_to_dismiss: true,
            expandable: false,
            initial_expanded: false,
            animation_duration: DEFAULT_ANIMATION_DURATION,
            max_width: 640.0,
            body: None,
            footer: None,
            on_close: None,
            on_open_change: None,
            icons: WidgetIcons::default(),
            insets: None,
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

    /// Avoids system bars and display cutouts (`true` by default). Keyboard avoidance stays active.
    ///
    /// Bottom safe-area clearance is placed inside the sheet panel so the sheet surface flows
    /// seamlessly edge-to-edge behind system gesture bars while interactive content sits above them.
    pub fn avoid_safe_area(mut self, enabled: bool) -> Self {
        self.avoid_safe_area = enabled;
        self
    }

    /// Allows downward dragging from the handle or sheet surface to dismiss (`true` by default).
    pub fn drag_to_dismiss(mut self, enabled: bool) -> Self {
        self.drag_to_dismiss = enabled;
        self
    }

    /// Enables two-detent expansion (`false` by default).
    ///
    /// Fits intrinsic content (capped at `72%` of the safe viewport) on presentation; dragging
    /// upward expands smoothly to fill the safe viewport, and dragging downward returns to the
    /// content detent before dismissing.
    pub fn expandable(mut self, enabled: bool) -> Self {
        self.expandable = enabled;
        self
    }

    /// Starts an [`Self::expandable`] sheet in its expanded full-viewport detent (`false` by default).
    pub fn initial_expanded(mut self, expanded: bool) -> Self {
        self.initial_expanded = expanded;
        self
    }

    /// Configures presentation, dismissal, and detent transition duration (`260ms` by default).
    /// Passing [`Duration::ZERO`] makes transitions immediate.
    pub fn animation_duration(mut self, duration: Duration) -> Self {
        self.animation_duration = duration;
        self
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

    /// Binds this bottom sheet to an explicit [`WindowInsets`] signal instead of scoped context.
    pub fn insets(mut self, insets: Signal<WindowInsets>) -> Self {
        self.insets = Some(insets);
        self
    }

    /// Binds this bottom sheet to an explicit [`ThemeRuntime`].
    pub fn theme(mut self, theme: ThemeRuntime) -> Self {
        self.theme = Some(theme);
        self
    }
}

#[derive(Clone, Copy)]
struct SheetSignals {
    pose: Signal<SheetPose>,
    edge: Signal<f32>,
    backdrop_alpha: Signal<f32>,
    anim_active: Signal<bool>,
    closing: Signal<bool>,
    exit_settled: Signal<bool>,
}

fn sync_controller(
    ctrl: &SheetController,
    pose_cell: &Cell<SheetPose>,
    signals: SheetSignals,
    animations_enabled: bool,
    cx: &mut Context<'_>,
) -> Result<()> {
    let pose = ctrl.current_pose();
    pose_cell.set(pose);
    cx.set(signals.pose, pose)?;
    cx.set(signals.edge, ctrl.edge_visual())?;
    cx.set(signals.backdrop_alpha, ctrl.backdrop_alpha_factor())?;
    cx.set(signals.closing, ctrl.closing)?;
    cx.set(
        signals.anim_active,
        ctrl.needs_animation_frame(animations_enabled),
    )?;
    Ok(())
}

impl Render for BottomSheet {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_runtime(cx, self.theme);
        let insets_sig = resolve_window_insets(cx, self.insets);
        let ancestor_scopes = resolve_scope_stack(cx).unwrap_or_else(|| Rc::from([]));
        let resolved_icons = Rc::new(resolve_icons(cx, &self.icons));
        let open_sig = self.open;
        let visual = cx
            .derived(move |r| compute_bottom_sheet_visual(r, runtime, &ancestor_scopes))
            .expect("bottom sheet visual");

        let on_close = self.on_close;
        let on_open_change = self.on_open_change;
        let notify_closed: CloseCallback = Rc::new(move |cx| {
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

        let anim_duration = self.animation_duration;
        let initial_open = *cx.read(open_sig).unwrap_or(&false);
        let exit_settled = cx.signal(!initial_open);
        let mounted = cx
            .derived(move |r| {
                let is_open = *r.read(open_sig)?;
                if is_open {
                    return Ok(true);
                }
                if !r.read(visual)?.animations_enabled || anim_duration.is_zero() {
                    return Ok(false);
                }
                Ok(!*r.read(exit_settled)?)
            })
            .expect("bottom sheet mounted");

        let show_handle = self.show_drag_handle;
        let show_close = self.show_close_button;
        let dismiss_backdrop = self.close_on_backdrop;
        let dismiss_escape = self.close_on_escape;
        let avoid_safe_area = self.avoid_safe_area;
        let drag_to_dismiss = self.drag_to_dismiss;
        let expandable = self.expandable;
        let initial_expanded = self.initial_expanded;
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
            let notify_closed = Rc::clone(&notify_closed);
            move || {
                let resolved_icons = Rc::clone(&resolved_icons);
                let notify_closed = Rc::clone(&notify_closed);
                let title = title.clone();
                let description = description.clone();
                let body = body.clone();
                let footer = footer.clone();
                let surface_label = surface_label.clone();

                component(move |cx| {
                    let initial_vis = cx.read(visual).expect("bottom sheet visual").clone();
                    let _ = cx.set(exit_settled, false);

                    let metrics = Rc::new(Cell::new(SheetMetrics::default()));
                    let body_scroll = body.as_ref().map(|_| ScrollHandle::new());

                    let controller = Rc::new(RefCell::new(SheetController::new(
                        expandable,
                        drag_to_dismiss,
                        initial_expanded,
                        anim_duration,
                        initial_vis.animations_enabled,
                        Rc::clone(&metrics),
                        body_scroll.clone(),
                    )));

                    let initial_pose = controller.borrow().current_pose();
                    let pose_cell = Rc::new(Cell::new(initial_pose));
                    let signals = SheetSignals {
                        pose: cx.signal(initial_pose),
                        edge: cx.signal(0.0_f32),
                        backdrop_alpha: cx.signal(controller.borrow().backdrop_alpha_factor()),
                        anim_active: cx.signal(
                            controller
                                .borrow()
                                .needs_animation_frame(initial_vis.animations_enabled),
                        ),
                        closing: cx.signal(false),
                        exit_settled,
                    };

                    let begin_dismiss: CloseCallback = {
                        let controller = Rc::clone(&controller);
                        let pose_cell = Rc::clone(&pose_cell);
                        let notify_closed = Rc::clone(&notify_closed);
                        Rc::new(move |cx| {
                            let animations_enabled = cx.read(visual)?.animations_enabled;
                            let settled = {
                                let mut ctrl = controller.borrow_mut();
                                if ctrl.closing {
                                    false
                                } else {
                                    ctrl.begin_close(animations_enabled)
                                }
                            };
                            sync_controller(
                                &controller.borrow(),
                                &pose_cell,
                                signals,
                                animations_enabled,
                                cx,
                            )?;
                            if settled {
                                cx.set(signals.exit_settled, true)?;
                            }
                            notify_closed(cx)
                        })
                    };

                    let needs_tick = cx
                        .derived(move |r| {
                            let is_open = *r.read(open_sig)?;
                            let is_closing = *r.read(signals.closing)?;
                            if is_open == is_closing {
                                // open_sig changed externally (or reopened mid-close).
                                return Ok(true);
                            }
                            if !is_open && !*r.read(signals.exit_settled)? {
                                return Ok(true);
                            }
                            Ok(*r.read(signals.anim_active)?)
                        })
                        .expect("bottom sheet needs tick");

                    let backdrop_color = cx
                        .derived(move |r| {
                            let base = r.read(visual)?.backdrop_bg;
                            let factor = *r.read(signals.backdrop_alpha)?;
                            Ok(Rgba::new(
                                base.red,
                                base.green,
                                base.blue,
                                (f32::from(base.alpha) * factor).round() as u8,
                            ))
                        })
                        .expect("sheet backdrop color");

                    let ime_bottom = Property::from_signal(insets_sig, |insets| {
                        AbsoluteLength::from(
                            insets.ime.bottom.saturating_sub(insets.consumed.bottom),
                        )
                    });
                    let safe_top = Property::from_signal(insets_sig, move |insets| {
                        AbsoluteLength::from(if avoid_safe_area {
                            insets.effective().top
                        } else {
                            px(0.0)
                        })
                    });
                    let safe_left = Property::from_signal(insets_sig, move |insets| {
                        AbsoluteLength::from(if avoid_safe_area {
                            insets.effective().left
                        } else {
                            px(0.0)
                        })
                    });
                    let safe_right = Property::from_signal(insets_sig, move |insets| {
                        AbsoluteLength::from(if avoid_safe_area {
                            insets.effective().right
                        } else {
                            px(0.0)
                        })
                    });
                    let safe_bottom_height = Property::from_signal(insets_sig, move |insets| {
                        let ime = insets.ime.bottom.saturating_sub(insets.consumed.bottom);
                        let bottom = if avoid_safe_area {
                            insets
                                .safe_area
                                .bottom
                                .saturating_sub(insets.consumed.bottom)
                                .saturating_sub(ime)
                        } else {
                            px(0.0)
                        };
                        Length::from(bottom)
                    });

                    let dragging_cursor = cx.signal(false);

                    let mut panel = div()
                        .flex()
                        .flex_col()
                        .items_stretch()
                        .w_full()
                        .overflow_hidden()
                        .pointer_events(PointerEvents::Auto)
                        .pt(Property::from_signal(visual, move |v| {
                            AbsoluteLength::from(px(if show_handle { 0.0 } else { v.padding }))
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
                        .role(Role::Dialog)
                        .label(surface_label)
                        .focusable()
                        .auto_focus()
                        // Blank surface mouse drag (when expandable) + stop backdrop clicks.
                        .on_pointer_down({
                            let controller = Rc::clone(&controller);
                            let pose_cell = Rc::clone(&pose_cell);
                            move |event, cx| {
                                if expandable
                                    && event.is_primary_action()
                                    && event.sample.kind != PointerKind::Touch
                                {
                                    let animations_enabled = cx.read(visual)?.animations_enabled;
                                    let started = controller.borrow_mut().begin_handle_drag(
                                        event.pointer_id(),
                                        event.sample.position.y.get(),
                                        Instant::now(),
                                    );
                                    if started {
                                        cx.capture_pointer();
                                        cx.set(dragging_cursor, true)?;
                                        sync_controller(
                                            &controller.borrow(),
                                            &pose_cell,
                                            signals,
                                            animations_enabled,
                                            cx,
                                        )?;
                                    }
                                }
                                Ok(())
                            }
                        })
                        .on_pointer_move({
                            let controller = Rc::clone(&controller);
                            let pose_cell = Rc::clone(&pose_cell);
                            move |event, cx| {
                                let animations_enabled = cx.read(visual)?.animations_enabled;
                                let updated = controller.borrow_mut().update_handle_drag(
                                    event.pointer_id(),
                                    event.sample.position.y.get(),
                                    Instant::now(),
                                );
                                if updated {
                                    sync_controller(
                                        &controller.borrow(),
                                        &pose_cell,
                                        signals,
                                        animations_enabled,
                                        cx,
                                    )?;
                                }
                                Ok(())
                            }
                        })
                        .on_pointer_up({
                            let controller = Rc::clone(&controller);
                            let pose_cell = Rc::clone(&pose_cell);
                            let begin_dismiss = Rc::clone(&begin_dismiss);
                            move |event, cx| {
                                let animations_enabled = cx.read(visual)?.animations_enabled;
                                let (handled, should_dismiss) =
                                    controller.borrow_mut().finish_handle_drag(
                                        event.pointer_id(),
                                        Some(event.sample.position.y.get()),
                                        false,
                                        animations_enabled,
                                        Instant::now(),
                                    );
                                if handled {
                                    cx.set(dragging_cursor, false)?;
                                    if should_dismiss {
                                        begin_dismiss(cx)?;
                                    } else {
                                        sync_controller(
                                            &controller.borrow(),
                                            &pose_cell,
                                            signals,
                                            animations_enabled,
                                            cx,
                                        )?;
                                    }
                                }
                                Ok(())
                            }
                        })
                        .on_pointer_cancel({
                            let controller = Rc::clone(&controller);
                            let pose_cell = Rc::clone(&pose_cell);
                            move |id, cx| {
                                let animations_enabled = cx.read(visual)?.animations_enabled;
                                let (handled, _) = controller.borrow_mut().finish_handle_drag(
                                    id,
                                    None,
                                    true,
                                    animations_enabled,
                                    Instant::now(),
                                );
                                if handled {
                                    cx.set(dragging_cursor, false)?;
                                    sync_controller(
                                        &controller.borrow(),
                                        &pose_cell,
                                        signals,
                                        animations_enabled,
                                        cx,
                                    )?;
                                }
                                Ok(())
                            }
                        })
                        // Coordinated single-finger touch pan across surface and scrollable body.
                        .on_touch_pan({
                            let controller = Rc::clone(&controller);
                            let pose_cell = Rc::clone(&pose_cell);
                            let begin_dismiss = Rc::clone(&begin_dismiss);
                            move |event, cx| {
                                let animations_enabled = cx.read(visual)?.animations_enabled;
                                let (response, should_dismiss) = controller
                                    .borrow_mut()
                                    .on_touch_pan(event, animations_enabled, Instant::now());
                                if should_dismiss {
                                    begin_dismiss(cx)?;
                                } else {
                                    sync_controller(
                                        &controller.borrow(),
                                        &pose_cell,
                                        signals,
                                        animations_enabled,
                                        cx,
                                    )?;
                                }
                                Ok(response)
                            }
                        });

                    let has_header = title.is_some() || description.is_some() || show_close;
                    let mut top_section = div()
                        .flex()
                        .flex_col()
                        .items_stretch()
                        .gap(px(4.0))
                        .flex_shrink(0.0);

                    if show_handle {
                        let handle_hovered = cx.signal(false);
                        let handle_draggable = expandable || drag_to_dismiss;
                        let mut handle_box = div()
                            .w_full()
                            .h(px(SHEET_HANDLE_HIT_HEIGHT))
                            .flex()
                            .items_center()
                            .justify_center()
                            .flex_shrink(0.0)
                            .on_hover(move |entered, cx| cx.set(handle_hovered, entered));

                        if handle_draggable {
                            handle_box = handle_box
                                .cursor(Property::from_signal(dragging_cursor, |&d| {
                                    if d { Cursor::Grabbing } else { Cursor::Grab }
                                }))
                                .on_pointer_down({
                                    let controller = Rc::clone(&controller);
                                    let pose_cell = Rc::clone(&pose_cell);
                                    move |event, cx| {
                                        if !event.is_primary_action() {
                                            return Ok(());
                                        }
                                        let animations_enabled =
                                            cx.read(visual)?.animations_enabled;
                                        let started = controller.borrow_mut().begin_handle_drag(
                                            event.pointer_id(),
                                            event.sample.position.y.get(),
                                            Instant::now(),
                                        );
                                        if started {
                                            cx.capture_pointer();
                                            cx.set(dragging_cursor, true)?;
                                            sync_controller(
                                                &controller.borrow(),
                                                &pose_cell,
                                                signals,
                                                animations_enabled,
                                                cx,
                                            )?;
                                        }
                                        Ok(())
                                    }
                                })
                                .on_pointer_move({
                                    let controller = Rc::clone(&controller);
                                    let pose_cell = Rc::clone(&pose_cell);
                                    move |event, cx| {
                                        let animations_enabled =
                                            cx.read(visual)?.animations_enabled;
                                        let updated = controller.borrow_mut().update_handle_drag(
                                            event.pointer_id(),
                                            event.sample.position.y.get(),
                                            Instant::now(),
                                        );
                                        if updated {
                                            sync_controller(
                                                &controller.borrow(),
                                                &pose_cell,
                                                signals,
                                                animations_enabled,
                                                cx,
                                            )?;
                                        }
                                        Ok(())
                                    }
                                })
                                .on_pointer_up({
                                    let controller = Rc::clone(&controller);
                                    let pose_cell = Rc::clone(&pose_cell);
                                    let begin_dismiss = Rc::clone(&begin_dismiss);
                                    move |event, cx| {
                                        let animations_enabled =
                                            cx.read(visual)?.animations_enabled;
                                        let (handled, should_dismiss) =
                                            controller.borrow_mut().finish_handle_drag(
                                                event.pointer_id(),
                                                Some(event.sample.position.y.get()),
                                                false,
                                                animations_enabled,
                                                Instant::now(),
                                            );
                                        if handled {
                                            cx.set(dragging_cursor, false)?;
                                            if should_dismiss {
                                                begin_dismiss(cx)?;
                                            } else {
                                                sync_controller(
                                                    &controller.borrow(),
                                                    &pose_cell,
                                                    signals,
                                                    animations_enabled,
                                                    cx,
                                                )?;
                                            }
                                        }
                                        Ok(())
                                    }
                                })
                                .on_pointer_cancel({
                                    let controller = Rc::clone(&controller);
                                    let pose_cell = Rc::clone(&pose_cell);
                                    move |id, cx| {
                                        let animations_enabled =
                                            cx.read(visual)?.animations_enabled;
                                        let (handled, _) =
                                            controller.borrow_mut().finish_handle_drag(
                                                id,
                                                None,
                                                true,
                                                animations_enabled,
                                                Instant::now(),
                                            );
                                        if handled {
                                            cx.set(dragging_cursor, false)?;
                                            sync_controller(
                                                &controller.borrow(),
                                                &pose_cell,
                                                signals,
                                                animations_enabled,
                                                cx,
                                            )?;
                                        }
                                        Ok(())
                                    }
                                });
                        }

                        top_section = top_section.child(
                            handle_box.child(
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
                                let begin_dismiss = Rc::clone(&begin_dismiss);
                                move |cx| begin_dismiss(cx)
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
                        panel = panel.child(top_section);
                    }

                    if let (Some(body), Some(body_scroll)) = (body, body_scroll) {
                        let edge_transform = cx
                            .derived(move |r| {
                                let y = *r.read(signals.edge)?;
                                Ok(Rc::from([Transform::Translate(
                                    Length::from(px(0.0)),
                                    Length::from(px(y)),
                                )]) as Rc<[Transform]>)
                            })
                            .expect("sheet edge transform");
                        let body_viewport = div()
                            .flex()
                            .flex_col()
                            .flex_grow(1.0)
                            .flex_shrink(1.0)
                            .min_h(px(0.0))
                            .items_stretch()
                            .overflow_y_scroll()
                            .track_scroll(&body_scroll)
                            .transform(Property::from_signal(edge_transform, Rc::clone))
                            .child(component(move |cx| body(cx)));
                        panel = panel.child(
                            div()
                                .relative()
                                .flex()
                                .flex_col()
                                .flex_grow(1.0)
                                .flex_shrink(1.0)
                                .min_h(px(0.0))
                                .items_stretch()
                                .overflow_hidden()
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
                        panel = panel.child(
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

                    // Bottom safe-area clearance lives inside the sheet so its surface fills
                    // edge-to-edge behind system gesture bars while content clears them.
                    panel = panel.child(div().flex_shrink(0.0).h(safe_bottom_height));

                    let framed_sheet = element(SheetFrame {
                        pose_signal: signals.pose,
                        pose: Rc::clone(&pose_cell),
                        metrics: Rc::clone(&metrics),
                        max_width,
                        expandable,
                    })
                    .w_full()
                    .h_full()
                    .overflow_hidden()
                    .child(panel);

                    let closing_shield = div()
                        .absolute()
                        .top(px(0.0))
                        .right(px(0.0))
                        .bottom(px(0.0))
                        .left(px(0.0))
                        .display(Property::from_signal(signals.closing, |&is_closing| {
                            if is_closing {
                                Display::Flex
                            } else {
                                Display::None
                            }
                        }))
                        .pointer_events(PointerEvents::Auto)
                        .on_pointer_down(|_, _| Ok(()));

                    div()
                        .relative()
                        .w_full()
                        .h_full()
                        .flex()
                        .flex_col()
                        .items_stretch()
                        .overflow_hidden()
                        .pt(safe_top)
                        .pl(safe_left)
                        .pr(safe_right)
                        .pb(ime_bottom)
                        .bg(Property::from_signal(backdrop_color, |&c| {
                            Background::from(c)
                        }))
                        .pointer_events(PointerEvents::Auto)
                        .on_pointer_down({
                            let begin_dismiss = Rc::clone(&begin_dismiss);
                            move |event, cx| {
                                if dismiss_backdrop && event.is_primary_action() {
                                    begin_dismiss(cx)?;
                                }
                                Ok(())
                            }
                        })
                        .on_frame_when(needs_tick, {
                            let controller = Rc::clone(&controller);
                            let pose_cell = Rc::clone(&pose_cell);
                            move |now, cx| {
                                let is_open = *cx.read(open_sig)?;
                                let animations_enabled = cx.read(visual)?.animations_enabled;
                                let (settled, still_animating) = {
                                    let mut ctrl = controller.borrow_mut();
                                    if !is_open && !ctrl.closing {
                                        let done = ctrl.begin_close(animations_enabled);
                                        (done, !done)
                                    } else {
                                        if is_open && ctrl.closing {
                                            ctrl.cancel_close(animations_enabled);
                                        }
                                        let (moving, exit_done) =
                                            ctrl.tick(now, animations_enabled);
                                        (exit_done, moving)
                                    }
                                };
                                sync_controller(
                                    &controller.borrow(),
                                    &pose_cell,
                                    signals,
                                    animations_enabled,
                                    cx,
                                )?;
                                if settled && !is_open {
                                    cx.set(signals.exit_settled, true)?;
                                } else if !still_animating && is_open {
                                    cx.set(signals.anim_active, false)?;
                                }
                                Ok(())
                            }
                        })
                        .child(framed_sheet)
                        .child(closing_shield)
                })
            }
        })
        .position(OverlayPosition::Viewport)
        .modal(true)
        .restore_focus(true)
        .dismiss_on_escape(dismiss_escape)
        .consume_outside_pointer(true)
        .on_dismiss(move |cx| notify_closed(cx));

        div().display(Display::None).overlay(overlay)
    }
}
