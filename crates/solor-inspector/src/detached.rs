//! Platform-independent bidirectional bridge and standalone view for detached inspector windows.
use std::{
    cell::RefCell,
    rc::Rc,
    task::{Poll, Waker},
};

use anyhow::Result;
use solor::{
    Context, InspectorOverrides, InspectorSnapshot, IntoElement, NodeId, Render, Styled, component,
    div, platform::WindowHandle, px,
};

use crate::{
    InspectorDock, InspectorPalette, InspectorTab,
    console::{InspectorLogBuffer, QuickAction},
    inspector_panel,
    state::InspectorController,
};

#[derive(Clone, PartialEq)]
pub(crate) struct SyncedInspectorState {
    pub(crate) open: bool,
    pub(crate) detached: bool,
    pub(crate) picking: bool,
    pub(crate) dark: bool,
    pub(crate) flash_layout: bool,
    pub(crate) flash_paint: bool,
    pub(crate) active_tab: InspectorTab,
    pub(crate) selected: Option<NodeId>,
    pub(crate) hovered: Option<NodeId>,
    pub(crate) overrides: InspectorOverrides,
    pub(crate) snapshot: Option<Rc<InspectorSnapshot>>,
    pub(crate) console_rev: u64,
}

impl SyncedInspectorState {
    pub(crate) fn from_controller(
        ctrl: &InspectorController,
        r: &solor::ReadContext<'_>,
    ) -> Result<Self> {
        Ok(Self {
            open: *r.read(ctrl.open)?,
            detached: *r.read(ctrl.detached)?,
            picking: *r.read(ctrl.picking)?,
            dark: *r.read(ctrl.dark)?,
            flash_layout: *r.read(ctrl.flash_layout)?,
            flash_paint: *r.read(ctrl.flash_paint)?,
            active_tab: *r.read(ctrl.active_tab)?,
            selected: *r.read(ctrl.selected)?,
            hovered: *r.read(ctrl.hovered)?,
            overrides: r.read(ctrl.overrides)?.clone(),
            snapshot: r.read(ctrl.snapshot)?.clone(),
            console_rev: *r.read(ctrl.console_rev)?,
        })
    }

    fn differs_from_detached_edit(&self, other: &Self) -> bool {
        self.open != other.open
            || self.detached != other.detached
            || self.picking != other.picking
            || self.dark != other.dark
            || self.flash_layout != other.flash_layout
            || self.flash_paint != other.flash_paint
            || self.active_tab != other.active_tab
            || self.selected != other.selected
            || self.hovered != other.hovered
            || self.overrides != other.overrides
            || self.console_rev != other.console_rev
    }
}

pub(crate) struct BridgeInner {
    pub(crate) synced: SyncedInspectorState,
    pub(crate) host_rev: u64,
    pub(crate) detached_rev: u64,
    pub(crate) host_alive: bool,
    pub(crate) detached_alive: bool,
    pub(crate) host_waker: Option<Waker>,
    pub(crate) detached_waker: Option<Waker>,
    pub(crate) log_buffer: InspectorLogBuffer,
    pub(crate) custom_palette: Option<InspectorPalette>,
    pub(crate) quick_actions: Rc<Vec<QuickAction>>,
}

impl BridgeInner {
    pub(crate) fn wake_host(&mut self) {
        if let Some(waker) = self.host_waker.take() {
            waker.wake();
        }
    }

    pub(crate) fn wake_detached(&mut self) {
        if let Some(waker) = self.detached_waker.take() {
            waker.wake();
        }
    }
}

/// Live UI-thread session connecting a host [`crate::InspectorHost`] to a detached window.
///
/// Pass [`Self::into_view`] into `solor_platform::Application::open_window_with` (or a second
/// [`solor::Ui`] in tests) to render the inspector in its own independent window while keeping
/// element selection, hover box-model highlights, live style overrides, and console logs synced.
#[derive(Clone)]
pub struct DetachedInspectorSession {
    pub(crate) inner: Rc<RefCell<BridgeInner>>,
}

impl DetachedInspectorSession {
    pub(crate) fn new(
        initial: SyncedInspectorState,
        log_buffer: InspectorLogBuffer,
        custom_palette: Option<InspectorPalette>,
        quick_actions: Rc<Vec<QuickAction>>,
    ) -> Self {
        Self {
            inner: Rc::new(RefCell::new(BridgeInner {
                synced: initial,
                host_rev: 1,
                detached_rev: 0,
                host_alive: true,
                detached_alive: true,
                host_waker: None,
                detached_waker: None,
                log_buffer,
                custom_palette,
                quick_actions,
            })),
        }
    }

    /// Creates a standalone root [`DetachedInspectorView`] ready to mount in a second window.
    pub fn into_view(self) -> DetachedInspectorView {
        DetachedInspectorView {
            session: self,
            window: None,
            on_controller: None,
        }
    }

    /// Returns `true` while the host inspector remains open in detached mode.
    pub fn is_active(&self) -> bool {
        let g = self.inner.borrow();
        g.host_alive && g.synced.open && g.synced.detached
    }

    /// Requests the host inspector to re-dock inside its host window.
    pub fn request_redock(&self) {
        let mut g = self.inner.borrow_mut();
        if g.synced.detached {
            g.synced.detached = false;
            g.detached_rev = g.detached_rev.saturating_add(1);
            g.wake_host();
            g.wake_detached();
        }
    }

    /// Requests the host inspector to close completely and restore live style overrides.
    pub fn request_close(&self) {
        let mut g = self.inner.borrow_mut();
        if g.synced.open || g.synced.detached {
            g.synced.open = false;
            g.synced.detached = false;
            g.synced.picking = false;
            g.synced.hovered = None;
            g.synced.overrides.clear();
            g.detached_rev = g.detached_rev.saturating_add(1);
            g.wake_host();
            g.wake_detached();
        }
    }

    pub(crate) fn push_from_host(&self, next: SyncedInspectorState) {
        let mut g = self.inner.borrow_mut();
        if g.synced != next {
            g.synced = next;
            g.host_rev = g.host_rev.saturating_add(1);
            g.wake_detached();
        }
    }

    pub(crate) fn push_from_detached(&self, next: &SyncedInspectorState) {
        let mut g = self.inner.borrow_mut();
        if g.synced.differs_from_detached_edit(next) {
            g.synced.open = next.open;
            g.synced.detached = next.detached;
            g.synced.picking = next.picking;
            g.synced.dark = next.dark;
            g.synced.flash_layout = next.flash_layout;
            g.synced.flash_paint = next.flash_paint;
            g.synced.active_tab = next.active_tab;
            g.synced.selected = next.selected;
            g.synced.hovered = next.hovered;
            g.synced.overrides = next.overrides.clone();
            g.synced.console_rev = next.console_rev;
            g.detached_rev = g.detached_rev.saturating_add(1);
            g.wake_host();
        }
    }

    pub(crate) fn mark_host_dropped(&self) {
        let mut g = self.inner.borrow_mut();
        g.host_alive = false;
        g.synced.open = false;
        g.synced.detached = false;
        g.host_rev = g.host_rev.saturating_add(1);
        g.wake_detached();
    }

    pub(crate) fn mark_detached_closed(&self) {
        let mut g = self.inner.borrow_mut();
        g.detached_alive = false;
        if g.synced.detached {
            g.synced.open = false;
            g.synced.detached = false;
            g.synced.picking = false;
            g.synced.hovered = None;
            g.synced.overrides.clear();
            g.detached_rev = g.detached_rev.saturating_add(1);
            g.wake_host();
        }
    }
}

struct DetachedDropGuard {
    session: DetachedInspectorSession,
}

impl Drop for DetachedDropGuard {
    fn drop(&mut self) {
        self.session.mark_detached_closed();
    }
}

pub(crate) struct HostBridgeDropGuard {
    pub(crate) slot: Rc<RefCell<Option<DetachedInspectorSession>>>,
}

impl Drop for HostBridgeDropGuard {
    fn drop(&mut self) {
        if let Some(session) = self.slot.borrow_mut().take() {
            session.mark_host_dropped();
        }
    }
}

type OnDetachedControllerFn = Box<dyn FnOnce(InspectorController, &mut Context<'_>) -> Result<()>>;

/// Standalone full-viewport DevTools view mounted inside a detached desktop window.
pub struct DetachedInspectorView {
    session: DetachedInspectorSession,
    window: Option<WindowHandle>,
    on_controller: Option<OnDetachedControllerFn>,
}

impl DetachedInspectorView {
    /// Binds the native [`WindowHandle`] so clicking `Dock`, `×`, or closing the host inspector
    /// automatically closes this detached window, and OS window close notifies the host.
    pub fn with_window(mut self, window: WindowHandle) -> Self {
        self.window = Some(window);
        self
    }

    /// Receives the detached view's [`InspectorController`] during mount (useful for tests).
    pub fn on_controller(
        mut self,
        callback: impl FnOnce(InspectorController, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_controller = Some(Box::new(callback));
        self
    }
}

impl Render for DetachedInspectorView {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let session = self.session;
        let window = self.window;
        let on_controller = self.on_controller;

        let (initial, log_buffer, custom_palette, quick_actions) = {
            let g = session.inner.borrow();
            (
                g.synced.clone(),
                g.log_buffer.clone(),
                g.custom_palette,
                Rc::clone(&g.quick_actions),
            )
        };

        let ctrl = InspectorController::new(
            cx,
            initial.open,
            InspectorDock::Right,
            initial.dark,
            custom_palette,
            log_buffer,
        );
        let _ = cx.set(ctrl.detached, true);
        let _ = cx.set(ctrl.picking, initial.picking);
        let _ = cx.set(ctrl.flash_layout, initial.flash_layout);
        let _ = cx.set(ctrl.flash_paint, initial.flash_paint);
        let _ = cx.set(ctrl.active_tab, initial.active_tab);
        let _ = cx.set(ctrl.selected, initial.selected);
        let _ = cx.set(ctrl.hovered, initial.hovered);
        let _ = cx.set(ctrl.overrides, initial.overrides);
        let _ = cx.set(ctrl.snapshot, initial.snapshot);
        let _ = cx.set(ctrl.console_rev, initial.console_rev);

        if let Some(win) = &window {
            let close_session = session.clone();
            win.set_close_guard(move || {
                close_session.mark_detached_closed();
                true
            });
        }

        if let Some(cb) = on_controller {
            let _ = cb(ctrl.clone(), cx);
        }

        // Outbound mirror: push local edits in the detached window back to the host.
        let outbound_state = cx
            .derived({
                let ctrl = ctrl.clone();
                move |r| SyncedInspectorState::from_controller(&ctrl, r)
            })
            .expect("detached outbound state");

        let out_session = session.clone();
        let out_window = window.clone();
        let outbound_sync = div().inspector_ignored().w(px(0.0)).h(px(0.0)).bind_style(
            outbound_state,
            false,
            move |st, s| {
                out_session.push_from_detached(st);
                if (!st.open || !st.detached)
                    && let Some(win) = &out_window
                {
                    win.close();
                }
                s
            },
        );

        // Inbound mirror: wake whenever host pushes a snapshot or state change.
        let in_session = session.clone();
        let in_ctrl = ctrl.clone();
        let in_window = window.clone();
        let drop_guard = DetachedDropGuard {
            session: session.clone(),
        };
        cx.spawn(move |async_cx| async move {
            let _guard = drop_guard;
            let mut seen_rev = in_session.inner.borrow().host_rev;
            loop {
                let next = std::future::poll_fn(|task_cx| {
                    let mut g = in_session.inner.borrow_mut();
                    if !g.host_alive || !g.synced.open || !g.synced.detached {
                        return Poll::Ready(None);
                    }
                    if g.host_rev != seen_rev {
                        seen_rev = g.host_rev;
                        return Poll::Ready(Some(g.synced.clone()));
                    }
                    g.detached_waker = Some(task_cx.waker().clone());
                    Poll::Pending
                })
                .await;

                match next {
                    Some(st) => {
                        let _ = async_cx.set(in_ctrl.open, st.open);
                        let _ = async_cx.set(in_ctrl.detached, st.detached);
                        let _ = async_cx.set(in_ctrl.picking, st.picking);
                        let _ = async_cx.set(in_ctrl.dark, st.dark);
                        let _ = async_cx.set(in_ctrl.flash_layout, st.flash_layout);
                        let _ = async_cx.set(in_ctrl.flash_paint, st.flash_paint);
                        let _ = async_cx.set(in_ctrl.active_tab, st.active_tab);
                        let _ = async_cx.set(in_ctrl.selected, st.selected);
                        let _ = async_cx.set(in_ctrl.hovered, st.hovered);
                        let _ = async_cx.set(in_ctrl.overrides, st.overrides);
                        let _ = async_cx.set(in_ctrl.snapshot, st.snapshot);
                        let _ = async_cx.set(in_ctrl.console_rev, st.console_rev);
                    }
                    None => {
                        if let Some(win) = &in_window {
                            win.close();
                        }
                        break;
                    }
                }
            }
            Ok(())
        });

        let panel_ctrl = ctrl.clone();
        component(move |_| {
            div()
                .inspector_ignored()
                .w_full()
                .h_full()
                .flex()
                .flex_col()
                .items_stretch()
                .overflow_hidden()
                .child(outbound_sync)
                .child(inspector_panel(
                    panel_ctrl.clone(),
                    Rc::clone(&quick_actions),
                    true,
                    false,
                    None,
                ))
        })
    }
}
