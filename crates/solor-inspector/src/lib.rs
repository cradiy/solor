//! Web-DevTools-style in-view UI inspector for Solor applications.
//!
//! Wrap any Solor root view in [`InspectorHost::new`] to add zero-overhead-when-closed
//! inspection triggered by `F12` / `Ctrl+Shift+I` (toggle panel) and `Ctrl+Shift+C`
//! (interactive Pick Element mode with Chrome-style 4-color box model highlight).
mod console;
mod console_panel;
mod detached;
mod details;
mod overlay;
mod palette;
mod signals_panel;
mod state;
mod styles_editor;
mod tree_view;

use std::{cell::RefCell, rc::Rc};

use anyhow::Result;
use solor::{
    AnyElement, Context, Element, InspectorBinding, IntoElement, ParentElement, Render,
    SharedString, Signal, Styled, component, div, element,
    keyboard::{Key, KeyEvent},
    layout::{
        LayoutContext, LayoutNode, LayoutOutput, MeasureContext, Metrics, Origin, Query, Size,
    },
    pointer::PointerId,
    px,
    style::{Cursor, FlexDirection, Property},
    text,
};
use solor_widgets::TextInput;

pub use console::{
    DEFAULT_LOG_CAPACITY, InspectorLogBuffer, InspectorLogEntry, InspectorLogLevel,
    InspectorLogSink,
};
pub use detached::{DetachedInspectorSession, DetachedInspectorView};
pub use palette::InspectorPalette;
pub use state::{InspectorController, InspectorDock, InspectorTab};

type OnControllerFn = Box<dyn FnOnce(InspectorController, &mut Context<'_>) -> Result<()>>;
type OnDetachFn = Rc<dyn Fn(DetachedInspectorSession, &mut Context<'_>) -> Result<()>>;

/// Wraps an application root element with a docked Web-DevTools-style inspector.
///
/// When closed, neither the panel nor the highlight overlay mounts, and Solor's core
/// inspection pass performs zero per-frame work.
pub struct InspectorHost {
    content: AnyElement,
    default_open: bool,
    default_dock: InspectorDock,
    default_dark: bool,
    custom_palette: Option<InspectorPalette>,
    log_buffer: Option<InspectorLogBuffer>,
    quick_actions: Vec<console::QuickAction>,
    on_detach: Option<OnDetachFn>,
    on_controller: Option<OnControllerFn>,
}

impl InspectorHost {
    /// Wraps `content` in an inspector host (closed by default; press `F12` or `Ctrl+Shift+I`).
    pub fn new(content: impl IntoElement) -> Self {
        Self {
            content: content.into_element(),
            default_open: false,
            default_dock: InspectorDock::Right,
            default_dark: true,
            custom_palette: None,
            log_buffer: None,
            quick_actions: Vec::new(),
            on_detach: None,
            on_controller: None,
        }
    }

    /// Sets whether the inspector panel starts open (`false` by default).
    pub fn default_open(mut self, open: bool) -> Self {
        self.default_open = open;
        self
    }

    /// Sets the initial dock edge (`Right` by default).
    pub fn default_dock(mut self, dock: InspectorDock) -> Self {
        self.default_dock = dock;
        self
    }

    /// Sets whether the built-in DevTools palette starts in dark mode (`true` by default).
    pub fn default_dark(mut self, dark: bool) -> Self {
        self.default_dark = dark;
        self
    }

    /// Overrides the built-in dark/light DevTools chrome palette with a custom palette.
    pub fn palette(mut self, palette: InspectorPalette) -> Self {
        self.custom_palette = Some(palette);
        self
    }

    /// Attaches a shared [`InspectorLogBuffer`] displayed in the inspector Console tab.
    pub fn log_buffer(mut self, buffer: InspectorLogBuffer) -> Self {
        self.log_buffer = Some(buffer);
        self
    }

    /// Registers a custom quick-action button rendered in the Console action bar.
    pub fn quick_action(
        mut self,
        label: impl Into<SharedString>,
        callback: impl Fn(&mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.quick_actions.push(console::QuickAction {
            label: label.into(),
            callback: Rc::new(callback),
        });
        self
    }

    /// Registers a desktop pop-out handler invoked when the user clicks `Pop Out` or calls
    /// [`InspectorController::detach`].
    ///
    /// Pass `session.into_view().with_window(win)` to `solor_platform::Application::open_window_with`
    /// to run the inspector in a synchronized standalone desktop window.
    pub fn on_detach(
        mut self,
        handler: impl Fn(DetachedInspectorSession, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_detach = Some(Rc::new(handler));
        self
    }

    /// Receives the live [`InspectorController`] during mount so the application or tests can
    /// open, close, pick, or select nodes programmatically.
    pub fn on_controller(
        mut self,
        callback: impl FnOnce(InspectorController, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_controller = Some(Box::new(callback));
        self
    }
}

fn is_toggle_inspector_shortcut(event: &KeyEvent) -> bool {
    if event.key == Key::F12
        && !event.modifiers.control
        && !event.modifiers.alt
        && !event.modifiers.meta
    {
        return true;
    }
    if let Key::Character(ch) = &event.key
        && ch.eq_ignore_ascii_case(&'i')
    {
        let ctrl_shift = event.modifiers.control && event.modifiers.shift && !event.modifiers.alt;
        let cmd_alt = event.modifiers.meta && event.modifiers.alt && !event.modifiers.control;
        return ctrl_shift || cmd_alt;
    }
    false
}

fn is_pick_element_shortcut(event: &KeyEvent) -> bool {
    if let Key::Character(ch) = &event.key
        && ch.eq_ignore_ascii_case(&'c')
    {
        let primary = event.modifiers.control || event.modifiers.meta;
        return primary && event.modifiers.shift && !event.modifiers.alt;
    }
    false
}

/// Layout slot that passes its exact assigned bounds directly to the wrapped application root,
/// matching Solor's root `ViewportHost` behavior regardless of whether the app declares `h_full()`.
#[derive(Default)]
struct ViewportSlot;

impl LayoutNode for ViewportSlot {
    fn measure(
        &mut self,
        cx: &mut MeasureContext<'_, '_>,
        query: Query,
    ) -> solor::layout::Result<Metrics> {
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
    ) -> solor::layout::Result<LayoutOutput> {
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
        _inline_width: Option<solor::Pixels>,
    ) -> Option<solor::inspect::LayoutInspectInfo> {
        Some(solor::inspect::LayoutInspectInfo {
            kind: solor::InspectorNodeKind::Div,
            ..Default::default()
        })
    }
}

impl Element for ViewportSlot {}

impl Render for InspectorHost {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let mut ctrl = InspectorController::new(
            cx,
            self.default_open,
            self.default_dock,
            self.default_dark,
            self.custom_palette,
            self.log_buffer.unwrap_or_default(),
        );
        let quick_actions = Rc::new(self.quick_actions);
        let active_session: Rc<RefCell<Option<DetachedInspectorSession>>> =
            Rc::new(RefCell::new(None));
        let can_detach = self.on_detach.is_some();

        if let Some(detach_handler) = self.on_detach {
            let trigger_ctrl = ctrl.clone();
            let trigger_actions = Rc::clone(&quick_actions);
            let trigger_slot = Rc::clone(&active_session);
            let trigger: state::DetachTriggerFn = Rc::new(move |cx: &mut Context<'_>| {
                if *cx.read(trigger_ctrl.detached)? {
                    return Ok(());
                }
                cx.set(trigger_ctrl.open, true)?;
                cx.set(trigger_ctrl.detached, true)?;

                let initial = detached::SyncedInspectorState {
                    open: *cx.read(trigger_ctrl.open)?,
                    detached: true,
                    picking: *cx.read(trigger_ctrl.picking)?,
                    dark: *cx.read(trigger_ctrl.dark)?,
                    flash_layout: *cx.read(trigger_ctrl.flash_layout)?,
                    flash_paint: *cx.read(trigger_ctrl.flash_paint)?,
                    active_tab: *cx.read(trigger_ctrl.active_tab)?,
                    selected: *cx.read(trigger_ctrl.selected)?,
                    hovered: *cx.read(trigger_ctrl.hovered)?,
                    overrides: cx.read(trigger_ctrl.overrides)?.clone(),
                    snapshot: cx.read(trigger_ctrl.snapshot)?.clone(),
                    console_rev: *cx.read(trigger_ctrl.console_rev)?,
                };
                let session = DetachedInspectorSession::new(
                    initial,
                    trigger_ctrl.log_buffer.clone(),
                    trigger_ctrl.custom_palette,
                    Rc::clone(&trigger_actions),
                );
                if let Some(prev) = trigger_slot.borrow_mut().replace(session.clone()) {
                    prev.mark_host_dropped();
                }

                // Spawn inbound sync task on host UI to receive edits from the detached window.
                let poll_session = session.clone();
                let poll_ctrl = trigger_ctrl.clone();
                let poll_slot = Rc::clone(&trigger_slot);
                let host_drop_guard = detached::HostBridgeDropGuard {
                    slot: Rc::clone(&trigger_slot),
                };
                cx.spawn(move |async_cx| async move {
                    let _guard = host_drop_guard;
                    let mut seen_rev = poll_session.inner.borrow().detached_rev;
                    loop {
                        let next = std::future::poll_fn(|task_cx| {
                            let mut g = poll_session.inner.borrow_mut();
                            if g.detached_rev != seen_rev {
                                seen_rev = g.detached_rev;
                                return std::task::Poll::Ready(Some(g.synced.clone()));
                            }
                            if !g.detached_alive || !g.synced.detached || !g.synced.open {
                                return std::task::Poll::Ready(None);
                            }
                            g.host_waker = Some(task_cx.waker().clone());
                            std::task::Poll::Pending
                        })
                        .await;

                        match next {
                            Some(st) => {
                                let _ = async_cx.set(poll_ctrl.picking, st.picking);
                                let _ = async_cx.set(poll_ctrl.dark, st.dark);
                                let _ = async_cx.set(poll_ctrl.flash_layout, st.flash_layout);
                                let _ = async_cx.set(poll_ctrl.flash_paint, st.flash_paint);
                                let _ = async_cx.set(poll_ctrl.active_tab, st.active_tab);
                                let _ = async_cx.set(poll_ctrl.selected, st.selected);
                                let _ = async_cx.set(poll_ctrl.hovered, st.hovered);
                                let _ = async_cx.set(poll_ctrl.overrides, st.overrides);
                                let _ = async_cx.set(poll_ctrl.console_rev, st.console_rev);
                                let _ = async_cx.set(poll_ctrl.detached, st.detached);
                                let _ = async_cx.set(poll_ctrl.open, st.open);
                                if !st.detached || !st.open {
                                    break;
                                }
                            }
                            None => {
                                let _ = async_cx.set(poll_ctrl.detached, false);
                                break;
                            }
                        }
                    }
                    let mut slot = poll_slot.borrow_mut();
                    if slot
                        .as_ref()
                        .is_some_and(|s| Rc::ptr_eq(&s.inner, &poll_session.inner))
                    {
                        *slot = None;
                    }
                    Ok(())
                });

                if let Err(err) = detach_handler(session, cx) {
                    if let Some(prev) = trigger_slot.borrow_mut().take() {
                        prev.mark_host_dropped();
                    }
                    cx.set(trigger_ctrl.detached, false)?;
                    return Err(err);
                }
                Ok(())
            });
            ctrl.detach_trigger = Some(trigger);
        }

        if let Some(cb) = self.on_controller {
            let _ = cb(ctrl.clone(), cx);
        }

        let key_ctrl = ctrl.clone();
        let binding = InspectorBinding::new(ctrl.open, ctrl.snapshot)
            .with_overrides(ctrl.overrides)
            .on_key_down(move |event, cx| {
                if is_toggle_inspector_shortcut(event) {
                    key_ctrl.toggle(cx)?;
                    return Ok(true);
                }
                if is_pick_element_shortcut(event) {
                    let next = !*cx.read(key_ctrl.picking)?;
                    key_ctrl.set_picking(cx, next)?;
                    return Ok(true);
                }
                if event.key == Key::Escape && *cx.read(key_ctrl.picking)? {
                    key_ctrl.set_picking(cx, false)?;
                    return Ok(true);
                }
                Ok(false)
            });

        let root_direction = cx
            .derived({
                let dock = ctrl.dock;
                move |r| {
                    Ok(match *r.read(dock)? {
                        InspectorDock::Right => FlexDirection::Row,
                        InspectorDock::Bottom => FlexDirection::Column,
                    })
                }
            })
            .expect("inspector host flex direction");

        let docked_open = cx
            .derived({
                let open = ctrl.open;
                let detached = ctrl.detached;
                move |r| Ok(*r.read(open)? && !*r.read(detached)?)
            })
            .expect("inspector docked open");

        let host_sync_state = cx
            .derived({
                let ctrl = ctrl.clone();
                move |r| detached::SyncedInspectorState::from_controller(&ctrl, r)
            })
            .expect("inspector host sync state");

        let host_sync_slot = Rc::clone(&active_session);
        let host_sync_node = div().inspector_ignored().w(px(0.0)).h(px(0.0)).bind_style(
            host_sync_state,
            false,
            move |st, s| {
                let maybe_session = host_sync_slot.borrow().clone();
                if let Some(session) = maybe_session {
                    session.push_from_host(st.clone());
                    if !st.open || !st.detached {
                        let mut slot = host_sync_slot.borrow_mut();
                        if slot
                            .as_ref()
                            .is_some_and(|cur| Rc::ptr_eq(&cur.inner, &session.inner))
                        {
                            *slot = None;
                        }
                    }
                }
                s
            },
        );

        let panel_ctrl = ctrl.clone();
        let splitter_ctrl = ctrl.clone();

        div()
            .w_full()
            .h_full()
            .flex()
            .items_stretch()
            .flex_direction(Property::from_signal(root_direction, |d| *d))
            .attach_inspector(binding)
            .child(host_sync_node)
            .child(
                element(ViewportSlot)
                    .debug_name("Viewport")
                    .flex_1()
                    .min_w(px(0.0))
                    .min_h(px(0.0))
                    .overflow_hidden()
                    .child(self.content),
            )
            .child_when(docked_open, move || resize_handle(splitter_ctrl.clone()))
            .child_when(docked_open, move || {
                inspector_panel(
                    panel_ctrl.clone(),
                    Rc::clone(&quick_actions),
                    false,
                    can_detach,
                    panel_ctrl.detach_trigger.clone(),
                )
            })
            .overlay(overlay::highlight_overlay(ctrl.clone()))
            .overlay(overlay::pick_capture_overlay(ctrl))
    }
}

#[derive(Clone, Copy)]
struct DragResize {
    pointer: PointerId,
    start_pos: f32,
    start_extent: f32,
    dock: InspectorDock,
}

fn resize_handle(ctrl: InspectorController) -> impl IntoElement {
    component(move |cx: &mut Context<'_>| {
        let palette = cx
            .derived({
                let ctrl = ctrl.clone();
                move |r| ctrl.palette_in(r)
            })
            .expect("splitter palette");
        let hovered = cx.signal(false);
        let drag: Rc<RefCell<Option<DragResize>>> = Rc::new(RefCell::new(None));

        let bar_bg = cx
            .derived(move |r| {
                let p = *r.read(palette)?;
                Ok(if *r.read(hovered)? {
                    p.accent
                } else {
                    p.border
                })
            })
            .expect("splitter bg");

        let dock = ctrl.dock;
        let down_drag = Rc::clone(&drag);
        let move_drag = Rc::clone(&drag);
        let up_drag = Rc::clone(&drag);
        let cancel_drag = Rc::clone(&drag);
        let down_ctrl = ctrl.clone();
        let move_ctrl = ctrl.clone();

        div()
            .inspector_ignored()
            .flex_shrink(0.0)
            .bind_style(dock, true, |d, s| match d {
                InspectorDock::Right => s.w(px(4.0)).h_full().cursor(Cursor::EwResize),
                InspectorDock::Bottom => s.w_full().h(px(4.0)).cursor(Cursor::NsResize),
            })
            .bg(bar_bg)
            .on_hover(move |entered, cx| cx.set(hovered, entered))
            .on_pointer_down(move |event, cx| {
                if !event.is_primary_action() {
                    return Ok(());
                }
                cx.capture_pointer();
                let cur_dock = *cx.read(down_ctrl.dock)?;
                let start_pos = match cur_dock {
                    InspectorDock::Right => event.sample.position.x.get(),
                    InspectorDock::Bottom => event.sample.position.y.get(),
                };
                *down_drag.borrow_mut() = Some(DragResize {
                    pointer: event.pointer_id(),
                    start_pos,
                    start_extent: *cx.read(down_ctrl.panel_extent)?,
                    dock: cur_dock,
                });
                Ok(())
            })
            .on_pointer_move(move |event, cx| {
                let Some(state) = *move_drag.borrow() else {
                    return Ok(());
                };
                if state.pointer != event.pointer_id() {
                    return Ok(());
                }
                let (cur_pos, max_extent) = match state.dock {
                    InspectorDock::Right => {
                        let vp = cx
                            .read(move_ctrl.snapshot)?
                            .as_ref()
                            .map_or(1000.0, |s| s.viewport.width.get());
                        (event.sample.position.x.get(), (vp * 0.78).max(280.0))
                    }
                    InspectorDock::Bottom => {
                        let vp = cx
                            .read(move_ctrl.snapshot)?
                            .as_ref()
                            .map_or(700.0, |s| s.viewport.height.get());
                        (event.sample.position.y.get(), (vp * 0.78).max(180.0))
                    }
                };
                let delta = state.start_pos - cur_pos;
                let min_extent = match state.dock {
                    InspectorDock::Right => 260.0,
                    InspectorDock::Bottom => 160.0,
                };
                let next = (state.start_extent + delta).clamp(min_extent, max_extent);
                cx.set(move_ctrl.panel_extent, next)
            })
            .on_pointer_up(move |event, _| {
                let mut guard = up_drag.borrow_mut();
                if guard.is_some_and(|d| d.pointer == event.pointer_id()) {
                    *guard = None;
                }
                Ok(())
            })
            .on_pointer_cancel(move |pointer_id, _| {
                let mut guard = cancel_drag.borrow_mut();
                if guard.is_some_and(|d| d.pointer == pointer_id) {
                    *guard = None;
                }
                Ok(())
            })
    })
}

fn inner_resize_handle(ctrl: InspectorController) -> impl IntoElement {
    component(move |cx: &mut Context<'_>| {
        let palette = cx
            .derived({
                let ctrl = ctrl.clone();
                move |r| ctrl.palette_in(r)
            })
            .expect("inner splitter palette");
        let hovered = cx.signal(false);
        let drag: Rc<RefCell<Option<DragResize>>> = Rc::new(RefCell::new(None));

        let bar_bg = cx
            .derived(move |r| {
                let p = *r.read(palette)?;
                Ok(if *r.read(hovered)? {
                    p.accent
                } else {
                    p.border
                })
            })
            .expect("inner splitter bg");

        let dock = ctrl.dock;
        let down_drag = Rc::clone(&drag);
        let move_drag = Rc::clone(&drag);
        let up_drag = Rc::clone(&drag);
        let cancel_drag = Rc::clone(&drag);
        let down_ctrl = ctrl.clone();
        let move_ctrl = ctrl.clone();

        div()
            .inspector_ignored()
            .flex_shrink(0.0)
            .bind_style(dock, true, |d, s| match d {
                InspectorDock::Right => s.w_full().h(px(4.0)).cursor(Cursor::NsResize),
                InspectorDock::Bottom => s.w(px(4.0)).h_full().cursor(Cursor::EwResize),
            })
            .bg(bar_bg)
            .on_hover(move |entered, cx| cx.set(hovered, entered))
            .on_pointer_down(move |event, cx| {
                if !event.is_primary_action() {
                    return Ok(());
                }
                cx.capture_pointer();
                let cur_dock = *cx.read(down_ctrl.dock)?;
                let start_pos = match cur_dock {
                    InspectorDock::Right => event.sample.position.y.get(),
                    InspectorDock::Bottom => event.sample.position.x.get(),
                };
                *down_drag.borrow_mut() = Some(DragResize {
                    pointer: event.pointer_id(),
                    start_pos,
                    start_extent: *cx.read(down_ctrl.details_extent)?,
                    dock: cur_dock,
                });
                Ok(())
            })
            .on_pointer_move(move |event, cx| {
                let Some(state) = *move_drag.borrow() else {
                    return Ok(());
                };
                if state.pointer != event.pointer_id() {
                    return Ok(());
                }
                let (cur_pos, max_extent) = match state.dock {
                    InspectorDock::Right => {
                        let vp = cx
                            .read(move_ctrl.snapshot)?
                            .as_ref()
                            .map_or(700.0, |s| s.viewport.height.get());
                        (event.sample.position.y.get(), (vp - 180.0).max(200.0))
                    }
                    InspectorDock::Bottom => {
                        let vp = cx
                            .read(move_ctrl.snapshot)?
                            .as_ref()
                            .map_or(1000.0, |s| s.viewport.width.get());
                        (event.sample.position.x.get(), (vp * 0.72).max(240.0))
                    }
                };
                let delta = state.start_pos - cur_pos;
                let min_extent = match state.dock {
                    InspectorDock::Right => 160.0,
                    InspectorDock::Bottom => 220.0,
                };
                let next = (state.start_extent + delta).clamp(min_extent, max_extent);
                cx.set(move_ctrl.details_extent, next)
            })
            .on_pointer_up(move |event, _| {
                let mut guard = up_drag.borrow_mut();
                if guard.is_some_and(|d| d.pointer == event.pointer_id()) {
                    *guard = None;
                }
                Ok(())
            })
            .on_pointer_cancel(move |pointer_id, _| {
                let mut guard = cancel_drag.borrow_mut();
                if guard.is_some_and(|d| d.pointer == pointer_id) {
                    *guard = None;
                }
                Ok(())
            })
    })
}

pub(crate) fn inspector_panel(
    ctrl: InspectorController,
    quick_actions: Rc<Vec<console::QuickAction>>,
    is_detached_window: bool,
    can_detach: bool,
    on_pop_out: Option<state::DetachTriggerFn>,
) -> impl IntoElement {
    component(move |cx: &mut Context<'_>| {
        let palette = cx
            .derived({
                let ctrl = ctrl.clone();
                move |r| ctrl.palette_in(r)
            })
            .expect("inspector panel palette");

        let panel_dims = cx
            .derived({
                let dock = ctrl.dock;
                let extent = ctrl.panel_extent;
                move |r| Ok((*r.read(dock)?, *r.read(extent)?))
            })
            .expect("inspector panel dims");

        let details_dims = cx
            .derived({
                let dock = ctrl.dock;
                let extent = ctrl.details_extent;
                move |r| Ok((*r.read(dock)?, *r.read(extent)?))
            })
            .expect("inspector details dims");

        let body_direction = cx
            .derived({
                let dock = ctrl.dock;
                move |r| {
                    Ok(if is_detached_window {
                        FlexDirection::Column
                    } else {
                        match *r.read(dock)? {
                            InspectorDock::Right => FlexDirection::Column,
                            InspectorDock::Bottom => FlexDirection::Row,
                        }
                    })
                }
            })
            .expect("inspector body direction");

        let is_elements = cx
            .derived({
                let tab = ctrl.active_tab;
                move |r| Ok(*r.read(tab)? == InspectorTab::Elements)
            })
            .expect("inspector elements tab");
        let is_signals = cx
            .derived({
                let tab = ctrl.active_tab;
                move |r| Ok(*r.read(tab)? == InspectorTab::Signals)
            })
            .expect("inspector signals tab");
        let is_console = cx
            .derived({
                let tab = ctrl.active_tab;
                move |r| Ok(*r.read(tab)? == InspectorTab::Console)
            })
            .expect("inspector console tab");

        let top_bar = inspector_top_bar(
            ctrl.clone(),
            palette,
            is_elements,
            is_signals,
            is_console,
            is_detached_window,
            can_detach,
            on_pop_out.clone(),
            cx,
        );
        let status_bar = details::status_footer_bar(ctrl.clone(), palette, cx);

        let elements_ctrl = ctrl.clone();
        let signals_ctrl = ctrl.clone();
        let console_ctrl = ctrl.clone();
        let console_actions = Rc::clone(&quick_actions);

        let mut outer = div()
            .inspector_ignored()
            .flex()
            .flex_col()
            .items_stretch()
            .overflow_hidden()
            .bind_style(palette, false, |p, s| s.bg(p.surface));
        if is_detached_window {
            outer = outer.w_full().h_full().flex_1();
        } else {
            outer = outer
                .flex_shrink(0.0)
                .bind_style(panel_dims, true, |(dock, extent), s| match dock {
                    InspectorDock::Right => s.w(px(*extent)).h_full(),
                    InspectorDock::Bottom => s.w_full().h(px(*extent)),
                });
        }

        outer
            .child(top_bar)
            .child_when(is_elements, move || {
                let ctrl = elements_ctrl.clone();
                component(move |cx: &mut Context<'_>| {
                    let search_bar = elements_search_bar(ctrl.clone(), palette, cx);
                    let elements = tree_view::elements_pane(ctrl.clone(), palette, cx);
                    let details_view = details::details_pane(ctrl.clone(), palette, cx);
                    let details_box = div()
                        .inspector_ignored()
                        .flex_shrink(0.0)
                        .flex()
                        .flex_col()
                        .items_stretch()
                        .overflow_hidden()
                        .bind_style(details_dims, true, move |(dock, extent), s| {
                            if is_detached_window || *dock == InspectorDock::Right {
                                s.w_full().h(px(*extent))
                            } else {
                                s.w(px(*extent)).h_full()
                            }
                        })
                        .child(details_view);

                    div()
                        .inspector_ignored()
                        .w_full()
                        .flex_1()
                        .min_w(px(0.0))
                        .min_h(px(0.0))
                        .flex()
                        .flex_col()
                        .items_stretch()
                        .overflow_hidden()
                        .child(search_bar)
                        .child(
                            div()
                                .inspector_ignored()
                                .w_full()
                                .flex_1()
                                .min_w(px(0.0))
                                .min_h(px(0.0))
                                .flex()
                                .items_stretch()
                                .overflow_hidden()
                                .flex_direction(Property::from_signal(body_direction, |d| *d))
                                .child(elements)
                                .child(inner_resize_handle(ctrl))
                                .child(details_box),
                        )
                })
            })
            .child_when(is_signals, move || {
                let ctrl = signals_ctrl.clone();
                component(move |cx: &mut Context<'_>| {
                    signals_panel::signals_pane(ctrl.clone(), palette, cx)
                })
            })
            .child_when(is_console, move || {
                let ctrl = console_ctrl.clone();
                let actions = (*console_actions).clone();
                component(move |cx: &mut Context<'_>| {
                    console_panel::console_pane(ctrl.clone(), palette, actions.clone(), cx)
                })
            })
            .child(status_bar)
    })
}

pub(crate) fn styled_scrollbar(
    handle: &solor::ListScrollHandle,
    palette: Signal<InspectorPalette>,
) -> impl IntoElement + 'static {
    let handle = handle.clone();
    component(move |cx: &mut Context<'_>| {
        let p = cx.read(palette).ok().copied().unwrap_or_default();
        solor_widgets::scrollbar(&handle)
            .w(px(7.0))
            .p(px(2.0))
            .thumb_style(solor_widgets::ScrollbarThumbStyle {
                fill: p.scrollbar_thumb().into(),
                hover_fill: p.scrollbar_thumb_hover().into(),
                drag_fill: p.scrollbar_thumb_drag().into(),
                idle_width: px(3.0),
                radius: px(99.0),
                min_length: px(24.0),
            })
    })
}

fn toolbar_button(
    label: impl Into<Property<SharedString>>,
    active: Option<Signal<bool>>,
    palette: Signal<InspectorPalette>,
    on_click: impl Fn(&mut Context<'_>) -> Result<()> + 'static,
) -> impl IntoElement {
    let label_prop: Property<SharedString> = label.into();
    component(move |cx: &mut Context<'_>| {
        let hovered = cx.signal(false);
        let bg = cx
            .derived(move |r| {
                let p = *r.read(palette)?;
                if active.is_some_and(|sig| r.read(sig).ok().copied().unwrap_or(false)) {
                    Ok(p.accent_soft())
                } else if *r.read(hovered)? {
                    Ok(p.hovered_row)
                } else {
                    Ok(solor::Rgba::new(0, 0, 0, 0))
                }
            })
            .expect("toolbar button bg");
        let border = cx
            .derived(move |r| {
                let p = *r.read(palette)?;
                if active.is_some_and(|sig| r.read(sig).ok().copied().unwrap_or(false)) {
                    Ok(p.accent_border())
                } else {
                    Ok(solor::Rgba::new(0, 0, 0, 0))
                }
            })
            .expect("toolbar button border");
        let fg = cx
            .derived(move |r| {
                let p = *r.read(palette)?;
                if active.is_some_and(|sig| r.read(sig).ok().copied().unwrap_or(false)) {
                    Ok(p.accent)
                } else if *r.read(hovered)? {
                    Ok(p.text)
                } else {
                    Ok(p.muted)
                }
            })
            .expect("toolbar button fg");

        div()
            .inspector_ignored()
            .h(px(22.0))
            .px(px(6.0))
            .rounded(px(4.0))
            .border(px(1.0))
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink(0.0)
            .cursor(Cursor::Pointer)
            .bg(bg)
            .border_color(border)
            .on_hover(move |entered, cx| cx.set(hovered, entered))
            .on_pointer_down(move |event, cx| {
                if event.is_primary_action() {
                    on_click(cx)?;
                }
                Ok(())
            })
            .child(
                text(label_prop)
                    .text_size(px(11.0))
                    .line_height(px(14.0))
                    .whitespace_nowrap()
                    .text_color(fg),
            )
    })
}

fn top_tab_button(
    label: &'static str,
    active: Signal<bool>,
    palette: Signal<InspectorPalette>,
    on_click: impl Fn(&mut Context<'_>) -> Result<()> + 'static,
) -> impl IntoElement {
    component(move |cx: &mut Context<'_>| {
        let hovered = cx.signal(false);
        let bg = cx
            .derived(move |r| {
                let p = *r.read(palette)?;
                Ok(if !*r.read(active)? && *r.read(hovered)? {
                    p.hovered_row
                } else {
                    solor::Rgba::new(0, 0, 0, 0)
                })
            })
            .expect("top tab bg");
        let fg = cx
            .derived(move |r| {
                let p = *r.read(palette)?;
                Ok(if *r.read(active)? || *r.read(hovered)? {
                    p.text
                } else {
                    p.muted
                })
            })
            .expect("top tab fg");
        let underline = cx
            .derived(move |r| {
                let p = *r.read(palette)?;
                Ok(if *r.read(active)? {
                    p.accent
                } else {
                    solor::Rgba::new(0, 0, 0, 0)
                })
            })
            .expect("top tab underline");

        div()
            .inspector_ignored()
            .h(px(30.0))
            .px(px(8.0))
            .border_b(px(2.0))
            .border_color(underline)
            .bg(bg)
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink(0.0)
            .cursor(Cursor::Pointer)
            .on_hover(move |entered, cx| cx.set(hovered, entered))
            .on_pointer_down(move |event, cx| {
                if event.is_primary_action() {
                    on_click(cx)?;
                }
                Ok(())
            })
            .child(
                text(label)
                    .text_size(px(11.0))
                    .font_weight(600)
                    .line_height(px(14.0))
                    .whitespace_nowrap()
                    .text_color(fg),
            )
    })
}

fn flash_toggle_button(
    label: &'static str,
    active: Signal<bool>,
    dot_color: fn(&InspectorPalette) -> solor::Rgba,
    palette: Signal<InspectorPalette>,
    on_click: impl Fn(&mut Context<'_>) -> Result<()> + 'static,
) -> impl IntoElement {
    component(move |cx: &mut Context<'_>| {
        let hovered = cx.signal(false);
        let bg = cx
            .derived(move |r| {
                let p = *r.read(palette)?;
                if *r.read(active)? {
                    Ok(p.surface_elevated)
                } else if *r.read(hovered)? {
                    Ok(p.hovered_row)
                } else {
                    Ok(solor::Rgba::new(0, 0, 0, 0))
                }
            })
            .expect("flash toggle bg");
        let border = cx
            .derived(move |r| {
                let p = *r.read(palette)?;
                if *r.read(active)? {
                    Ok(p.border)
                } else {
                    Ok(solor::Rgba::new(0, 0, 0, 0))
                }
            })
            .expect("flash toggle border");
        let fg = cx
            .derived(move |r| {
                let p = *r.read(palette)?;
                Ok(if *r.read(active)? || *r.read(hovered)? {
                    p.text
                } else {
                    p.muted
                })
            })
            .expect("flash toggle fg");
        let dot = cx
            .derived(move |r| {
                let p = *r.read(palette)?;
                let c = dot_color(&p);
                Ok(if *r.read(active)? {
                    solor::Rgba::new(c.red, c.green, c.blue, 255)
                } else {
                    solor::Rgba::new(p.muted.red, p.muted.green, p.muted.blue, 96)
                })
            })
            .expect("flash toggle dot");

        div()
            .inspector_ignored()
            .h(px(21.0))
            .px(px(6.0))
            .rounded(px(4.0))
            .border(px(1.0))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(4.0))
            .flex_shrink(0.0)
            .cursor(Cursor::Pointer)
            .bg(bg)
            .border_color(border)
            .on_hover(move |entered, cx| cx.set(hovered, entered))
            .on_pointer_down(move |event, cx| {
                if event.is_primary_action() {
                    on_click(cx)?;
                }
                Ok(())
            })
            .child(
                div()
                    .inspector_ignored()
                    .w(px(6.0))
                    .h(px(6.0))
                    .rounded(px(99.0))
                    .bg(dot),
            )
            .child(
                text(label)
                    .text_size(px(10.5))
                    .line_height(px(13.0))
                    .whitespace_nowrap()
                    .text_color(fg),
            )
    })
}

fn toolbar_divider(palette: Signal<InspectorPalette>) -> impl IntoElement {
    div()
        .inspector_ignored()
        .w(px(1.0))
        .h(px(14.0))
        .mx(px(2.0))
        .flex_shrink(0.0)
        .bind_style(palette, false, |p, s| s.bg(p.border))
}

#[allow(clippy::too_many_arguments)]
fn inspector_top_bar(
    ctrl: InspectorController,
    palette: Signal<InspectorPalette>,
    is_elements: Signal<bool>,
    is_signals: Signal<bool>,
    is_console: Signal<bool>,
    is_detached_window: bool,
    can_detach: bool,
    on_pop_out: Option<state::DetachTriggerFn>,
    cx: &mut Context<'_>,
) -> impl IntoElement + 'static {
    let dock_label = cx
        .derived({
            let dock = ctrl.dock;
            move |r| {
                Ok(match *r.read(dock)? {
                    InspectorDock::Right => SharedString::from_static("Bottom"),
                    InspectorDock::Bottom => SharedString::from_static("Right"),
                })
            }
        })
        .expect("dock button label");

    let theme_label = cx
        .derived({
            let dark = ctrl.dark;
            move |r| {
                Ok(if *r.read(dark)? {
                    SharedString::from_static("Light")
                } else {
                    SharedString::from_static("Dark")
                })
            }
        })
        .expect("theme button label");

    let pick_ctrl = ctrl.clone();
    let tab_elem = ctrl.clone();
    let tab_sig = ctrl.clone();
    let tab_con = ctrl.clone();
    let layout_flash_ctrl = ctrl.clone();
    let paint_flash_ctrl = ctrl.clone();
    let dock_ctrl = ctrl.clone();
    let redock_ctrl = ctrl.clone();
    let theme_ctrl = ctrl.clone();
    let close_ctrl = ctrl.clone();

    let mut right_tools = div()
        .inspector_ignored()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(2.0))
        .child(flash_toggle_button(
            "Layout",
            ctrl.flash_layout,
            |p| p.flash_layout,
            palette,
            move |cx| {
                let next = !*cx.read(layout_flash_ctrl.flash_layout)?;
                layout_flash_ctrl.set_flash_layout(cx, next)
            },
        ))
        .child(flash_toggle_button(
            "Paint",
            ctrl.flash_paint,
            |p| p.flash_paint,
            palette,
            move |cx| {
                let next = !*cx.read(paint_flash_ctrl.flash_paint)?;
                paint_flash_ctrl.set_flash_paint(cx, next)
            },
        ))
        .child(toolbar_divider(palette));

    if is_detached_window {
        right_tools = right_tools.child(toolbar_button("Dock", None, palette, move |cx| {
            redock_ctrl.redock(cx)
        }));
    } else {
        right_tools = right_tools.child(toolbar_button(
            Property::from_signal(dock_label, Clone::clone),
            None,
            palette,
            move |cx| {
                let next = match *cx.read(dock_ctrl.dock)? {
                    InspectorDock::Right => InspectorDock::Bottom,
                    InspectorDock::Bottom => InspectorDock::Right,
                };
                dock_ctrl.set_dock(cx, next)
            },
        ));
        if can_detach && let Some(pop_out) = on_pop_out {
            right_tools = right_tools.child(toolbar_button("Pop Out", None, palette, move |cx| {
                pop_out(cx)
            }));
        }
    }

    right_tools = right_tools
        .child(toolbar_button(
            Property::from_signal(theme_label, Clone::clone),
            None,
            palette,
            move |cx| {
                let next = !*cx.read(theme_ctrl.dark)?;
                cx.set(theme_ctrl.dark, next)
            },
        ))
        .child(toolbar_button("×", None, palette, move |cx| {
            close_ctrl.close(cx)
        }));

    div()
        .inspector_ignored()
        .w_full()
        .h(px(30.0))
        .flex_shrink(0.0)
        .px(px(6.0))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(4.0))
        .overflow_hidden()
        .border_b(px(1.0))
        .bind_style(palette, false, |p, s| s.bg(p.chrome).border_color(p.border))
        .child(
            div()
                .inspector_ignored()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(2.0))
                .child(toolbar_button(
                    "⌖ Pick",
                    Some(ctrl.picking),
                    palette,
                    move |cx| {
                        let next = !*cx.read(pick_ctrl.picking)?;
                        pick_ctrl.set_picking(cx, next)
                    },
                ))
                .child(toolbar_divider(palette))
                .child(top_tab_button(
                    "Elements",
                    is_elements,
                    palette,
                    move |cx| tab_elem.set_tab(cx, InspectorTab::Elements),
                ))
                .child(top_tab_button("Signals", is_signals, palette, move |cx| {
                    tab_sig.set_tab(cx, InspectorTab::Signals)
                }))
                .child(top_tab_button("Console", is_console, palette, move |cx| {
                    tab_con.set_tab(cx, InspectorTab::Console)
                })),
        )
        .child(right_tools)
}

fn elements_search_bar(
    ctrl: InspectorController,
    palette: Signal<InspectorPalette>,
    cx: &mut Context<'_>,
) -> impl IntoElement + 'static {
    let match_summary = cx
        .derived({
            let ctrl = ctrl.clone();
            move |r| {
                let query = r.read(ctrl.search_input)?.text();
                if query.trim().is_empty() {
                    return Ok(SharedString::from_static(""));
                }
                let count = r
                    .read(ctrl.snapshot)?
                    .as_ref()
                    .map_or(0, |snap| snap.search(query).len());
                if count == 0 {
                    Ok(SharedString::from_static("0"))
                } else {
                    let cur = (*r.read(ctrl.match_cursor)? % count) + 1;
                    Ok(SharedString::from(format!("{cur}/{count}")))
                }
            }
        })
        .expect("search match summary");

    let has_query = cx
        .derived({
            let search = ctrl.search_input;
            move |r| Ok(!r.read(search)?.text().trim().is_empty())
        })
        .expect("has search query");

    let expand_ctrl = ctrl.clone();
    let collapse_ctrl = ctrl.clone();
    let prev_ctrl = ctrl.clone();
    let next_ctrl = ctrl.clone();

    let search_input = TextInput::new(ctrl.search_input)
        .placeholder("Filter by tag, #id, role, name, or text…")
        .accessible_label("Filter elements")
        .style_with_cx(move |s, state, r| {
            let p = *r.read(palette)?;
            s.width = solor::percent(100.0);
            s.height = px(24.0).into();
            s.min_width = px(60.0).into();
            s.font_size = px(11.0);
            s.line_height = px(15.0);
            s.padding = solor::Edges {
                top: px(0.0),
                right: px(6.0),
                bottom: px(0.0),
                left: px(6.0),
            };
            s.bg = solor::Fill::Solid(p.surface);
            s.text_color = p.text;
            s.placeholder_color = p.muted;
            s.caret_color = p.accent;
            s.border_width = px(1.0);
            s.border_fill = solor::Fill::Solid(if state.focused { p.accent } else { p.border });
            s.radius = solor::style::Corners::all(px(4.0));
            Ok(())
        });

    div()
        .inspector_ignored()
        .w_full()
        .h(px(30.0))
        .flex_shrink(0.0)
        .px(px(6.0))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(4.0))
        .border_b(px(1.0))
        .bind_style(palette, false, |p, s| s.bg(p.chrome).border_color(p.border))
        .child(
            div()
                .inspector_ignored()
                .flex_1()
                .min_w(px(0.0))
                .child(search_input),
        )
        .child_when(has_query, move || {
            let prev_ctrl = prev_ctrl.clone();
            let next_ctrl = next_ctrl.clone();
            div()
                .inspector_ignored()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(2.0))
                .child(
                    text(Property::from_signal(match_summary, Clone::clone))
                        .text_size(px(10.5))
                        .line_height(px(14.0))
                        .whitespace_nowrap()
                        .bind_style(palette, false, |p, s| s.text_color(p.muted)),
                )
                .child(toolbar_button("↑", None, palette, move |cx| {
                    prev_ctrl.step_search_match(cx, -1)
                }))
                .child(toolbar_button("↓", None, palette, move |cx| {
                    next_ctrl.step_search_match(cx, 1)
                }))
        })
        .child(toolbar_button("+", None, palette, move |cx| {
            expand_ctrl.expand_all(cx)
        }))
        .child(toolbar_button("-", None, palette, move |cx| {
            collapse_ctrl.collapse_all(cx)
        }))
}
