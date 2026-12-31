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
    px,
    semantics::Role,
    style::{
        Background, BorderStyle, Cursor, Display, PointerEvents, Property, StyleRefinement,
        Transform,
    },
    text,
};

use self::{
    gesture::{DEFAULT_ANIMATION_DURATION, SheetController},
    sheet_frame::{SheetFrame, SheetMetrics, SheetPose},
};
use super::ThemedScrollbar;
use crate::{
    appearance::{
        BottomSheetSpec, BottomSheetStyle, WidgetThemeRuntime, resolve_widget_theme,
        resolve_window_insets,
    },
    icon::{BuiltinIcon, IconContext, WidgetIcons, resolve_icons},
};

type CloseCallback = Rc<dyn Fn(&mut Context<'_>) -> Result<()>>;
type OpenChangeCallback = Rc<dyn Fn(bool, &mut Context<'_>) -> Result<()>>;
type SlotBuilder = Rc<dyn Fn(&mut Context<'_>) -> AnyElement>;
type SheetStyleFn = Rc<dyn Fn(&mut BottomSheetStyle)>;
type SheetStyleCxFn = Rc<dyn Fn(&mut BottomSheetStyle, &ReadContext<'_>) -> Result<()>>;
type SheetDecoratorFn = Rc<dyn Fn(Div, &mut Context<'_>) -> Div>;

const SHEET_HANDLE_HIT_HEIGHT: f32 = 36.0;

/// Wraps `child` so touch drags starting inside it keep their own scrolling or dragging
/// without triggering an enclosing [`BottomSheet`]'s surface drag or detent gesture.
pub fn sheet_gesture_exclusion(child: impl IntoElement) -> Div {
    div().touch_pan_exclude(true).child(child)
}

#[derive(Clone, Debug, PartialEq)]
struct BottomSheetVisual {
    style: BottomSheetStyle,
    animations_enabled: bool,
}

/// Modal bottom sheet styled through [`crate::WidgetTheme`].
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
    max_width: Option<f32>,
    variant: Option<String>,
    body: Option<SlotBuilder>,
    footer: Option<SlotBuilder>,
    on_close: Option<CloseCallback>,
    on_open_change: Option<OpenChangeCallback>,
    icons: WidgetIcons,
    insets: Option<Signal<WindowInsets>>,
    theme: Option<WidgetThemeRuntime>,
    user_style: StyleRefinement,
    style_override: Option<SheetStyleFn>,
    style_cx_override: Option<SheetStyleCxFn>,
    decorator: Option<SheetDecoratorFn>,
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
            max_width: None,
            variant: None,
            body: None,
            footer: None,
            on_close: None,
            on_open_change: None,
            icons: WidgetIcons::default(),
            insets: None,
            theme: None,
            user_style: StyleRefinement::default(),
            style_override: None,
            style_cx_override: None,
            decorator: None,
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

    /// Sets the maximum width of the sheet surface in logical pixels (defaults to theme `max_width`, `640.0`).
    pub fn max_width(mut self, width: f32) -> Self {
        self.max_width = Some(width.max(240.0));
        self
    }

    /// Selects a named variant.
    pub fn variant(mut self, variant: impl Into<String>) -> Self {
        self.variant = Some(variant.into());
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

    /// Binds this bottom sheet to an explicit [`WidgetThemeRuntime`].
    pub fn theme(mut self, theme: WidgetThemeRuntime) -> Self {
        self.theme = Some(theme);
        self
    }

    /// Customizes the resolved [`BottomSheetStyle`] in pure Rust.
    pub fn style_with(mut self, f: impl Fn(&mut BottomSheetStyle) + 'static) -> Self {
        self.style_override = Some(Rc::new(f));
        self
    }

    /// Customizes the resolved [`BottomSheetStyle`] with reactive [`ReadContext`] access.
    pub fn style_with_cx(
        mut self,
        f: impl Fn(&mut BottomSheetStyle, &ReadContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.style_cx_override = Some(Rc::new(f));
        self
    }

    /// Applies a structural or custom-paint decorator to the sheet surface [`Div`].
    pub fn decorate(mut self, f: impl Fn(Div, &mut Context<'_>) -> Div + 'static) -> Self {
        self.decorator = Some(Rc::new(f));
        self
    }
}

impl Styled for BottomSheet {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.user_style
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
        let theme_runtime = resolve_widget_theme(cx, self.theme);
        let insets_sig = resolve_window_insets(cx, self.insets);
        let resolved_icons = Rc::new(resolve_icons(cx, &self.icons));
        let variant: Option<Rc<str>> = self.variant.map(Rc::from);
        let style_override = self.style_override;
        let style_cx_override = self.style_cx_override;
        let decorator = self.decorator;
        let user_style = Rc::new(self.user_style);
        let open_sig = self.open;
        let visual = cx
            .derived(move |r| {
                let spec = BottomSheetSpec {
                    variant: variant.as_deref(),
                };
                let (mut resolved, reduced) = match theme_runtime {
                    Some(rt) => {
                        let st = r.read(rt.state_signal())?;
                        (st.theme.bottom_sheet_style(spec), st.reduced_motion)
                    }
                    None => (BottomSheetStyle::unstyled(spec), false),
                };
                if let Some(f) = &style_override {
                    f(&mut resolved);
                }
                if let Some(f) = &style_cx_override {
                    f(&mut resolved, r)?;
                }
                Ok(BottomSheetVisual {
                    style: resolved,
                    animations_enabled: !reduced,
                })
            })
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
                let decorator = decorator.clone();
                let user_style = Rc::clone(&user_style);
                let title = title.clone();
                let description = description.clone();
                let body = body.clone();
                let footer = footer.clone();
                let surface_label = surface_label.clone();

                component(move |cx| {
                    let initial_vis = cx.read(visual).expect("bottom sheet visual").clone();
                    let effective_max_width =
                        max_width.unwrap_or(initial_vis.style.max_width.get());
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
                            let base = r.read(visual)?.style.backdrop_bg;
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
                    let bottom_extension_height = cx
                        .derived(move |r| {
                            let insets = *r.read(insets_sig)?;
                            let pose = *r.read(signals.pose)?;
                            let ime = insets.ime.bottom.saturating_sub(insets.consumed.bottom);
                            let safe_bottom = if avoid_safe_area {
                                insets
                                    .safe_area
                                    .bottom
                                    .saturating_sub(insets.consumed.bottom)
                                    .saturating_sub(ime)
                                    .get()
                            } else {
                                0.0
                            };
                            Ok(Length::from(px(safe_bottom + pose.overpull.max(0.0))))
                        })
                        .expect("sheet bottom extension height");

                    let dragging_cursor = cx.signal(false);

                    let mut panel = div()
                        .flex()
                        .flex_col()
                        .items_stretch()
                        .w_full()
                        .overflow_hidden()
                        .pointer_events(PointerEvents::Auto)
                        .bind_base_style(visual, true, move |v, s| {
                            let st = &v.style;
                            s.pt(if show_handle { px(0.0) } else { st.padding })
                                .px(st.padding)
                                .pb(st.padding)
                                .rounded_tl(st.top_radius)
                                .rounded_tr(st.top_radius)
                                .rounded_bl(px(0.0))
                                .rounded_br(px(0.0))
                                .bg(Background::Fixed(Fill::Solid(st.bg)))
                                .border_t(st.border_width)
                                .border_l(st.border_width)
                                .border_r(st.border_width)
                                .border_b(px(0.0))
                                .border_style(if st.border_width.get() > 0.0 {
                                    BorderStyle::Solid
                                } else {
                                    BorderStyle::None
                                })
                                .border_color(st.border_color)
                                .shadow(Rc::clone(&st.shadows))
                        })
                        .text_color(Property::from_signal(visual, |v| v.style.fg))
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
                                    .bind_base_style(visual, true, |v, s| {
                                        let st = &v.style;
                                        s.w(st.handle_width)
                                            .h(st.handle_height)
                                            .rounded(st.handle_radius)
                                            .bg(Background::Fixed(Fill::Solid(st.handle_bg)))
                                    })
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
                            text_col = text_col.child(text(title).bind_base_style(
                                visual,
                                true,
                                |v, s| {
                                    let st = &v.style;
                                    s.text_color(st.title_fg)
                                        .text_size(st.title_size)
                                        .font_weight(st.title_weight)
                                },
                            ));
                        }
                        if let Some(desc) = description {
                            text_col =
                                text_col.child(text(desc).bind_base_style(visual, true, |v, s| {
                                    let st = &v.style;
                                    s.text_color(st.description_fg)
                                        .text_size(st.description_size)
                                        .font_weight(st.description_weight)
                                }));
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
                                    let st = &r.read(visual)?.style;
                                    Ok(if *r.read(close_hovered)? {
                                        st.close_hover_fg
                                    } else {
                                        st.close_fg
                                    })
                                })
                                .expect("sheet close fg");
                            let close_bg = cx
                                .derived(move |r| {
                                    let st = &r.read(visual)?.style;
                                    Ok(if *r.read(close_hovered)? {
                                        st.close_hover_bg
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
                                    .bind_base_style(visual, false, |v, s| {
                                        s.rounded(v.style.close_radius)
                                    })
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
                    let mut content_col = div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_h(px(0.0))
                        .items_stretch()
                        .bind_base_style(visual, true, |v, s| s.gap(v.style.gap));

                    if show_handle || has_header {
                        content_col = content_col.child(top_section);
                    }

                    if let (Some(body), Some(body_scroll)) = (body, body_scroll) {
                        let edge_transform = cx
                            .derived(move |r| {
                                let y = *r.read(signals.edge)?;
                                if y.abs() < 0.01 {
                                    Ok(Rc::from([]) as Rc<[Transform]>)
                                } else {
                                    Ok(Rc::from([Transform::Translate(
                                        Length::from(px(0.0)),
                                        Length::from(px(y)),
                                    )]) as Rc<[Transform]>)
                                }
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
                        content_col = content_col.child(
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
                                        .overlay_vertical(px(4.0), px(4.0), px(2.0)),
                                ),
                        );
                    }

                    if let Some(footer) = footer {
                        content_col = content_col.child(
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

                    // Bottom safe-area clearance and upward overpull skirt live inside the sheet
                    // surface (outside `content_col`'s gap) so the panel stays flush edge-to-edge
                    // behind system bottom bars and above the keyboard without phantom gaps.
                    panel = panel.child(content_col).child(
                        div()
                            .flex_shrink(0.0)
                            .h(Property::from_signal(bottom_extension_height, |&h| h))
                            .pointer_events(PointerEvents::None),
                    );

                    if let Some(decorator) = decorator {
                        panel = decorator(panel, cx);
                    }
                    panel.style().refine(&user_style);

                    let framed_sheet = element(SheetFrame {
                        pose_signal: signals.pose,
                        pose: Rc::clone(&pose_cell),
                        metrics: Rc::clone(&metrics),
                        max_width: effective_max_width,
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
