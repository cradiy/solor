//! `NSApplication` lifecycle, main run-loop integration, and window orchestration.
use crate::{
    drag::{
        ActiveNativeDrag, INTERNAL_DRAG_PASTEBOARD_TYPE, MacDragSession, PendingSystemDrag,
        SolorDragSource, drag_frame_in_view, encode_internal_drag_payload, render_drag_icon_image,
        resolve_drag_end, update_session_icon_image, validate_drag_options,
    },
    life::WindowLife,
    menu::{MenuController, install_prepared_menu_bar},
    popup::{InputRegion, compute_popup_frame},
    wake::{MacWake, RedrawTimer, TickGuard, invoke_main_tick},
    window::{AppHostHooks, WindowRecord},
};
use anyhow::{Context as _, Result, ensure};
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, ProtocolObject},
};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate,
    NSApplicationTerminateReply, NSDragOperation, NSDraggingItem, NSDraggingSource, NSEvent,
    NSEventModifierFlags, NSEventType, NSPasteboardItem,
};
use objc2_foundation::{
    NSArray, NSNotification, NSObject, NSObjectProtocol, NSPoint, NSRect, NSString, NSURL,
};
use solor::{
    layout::Origin,
    platform::{
        ApplicationSender, DisplayInfo, DragSourceWindowPolicy, Platform, PlatformWindow,
        PopupOptions, SurfaceRect, SystemDragEnd, SystemDragEvent, SystemDragId, SystemDragOptions,
        SystemDragSession, WindowHandle, WindowHandler, WindowOptions, WindowSubscription,
        channel::{self, Inbox, Poll},
    },
    raster::Rgba8,
};
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
    sync::Arc,
    task::Waker,
};

type WindowErrorHandler = dyn Fn(WindowHandle, &anyhow::Error);

pub(crate) struct AppState {
    mtm: MainThreadMarker,
    app: Retained<NSApplication>,
    windows: Vec<Rc<RefCell<WindowRecord>>>,
    pending: Vec<Rc<RefCell<WindowRecord>>>,
    inboxes: Vec<Inbox<MacApplication>>,
    #[cfg(feature = "gpu")]
    gpu: Rc<RefCell<crate::gpu::GpuContext>>,
    #[cfg(feature = "gpu")]
    trace_submissions: bool,
    error_handler: Option<Rc<WindowErrorHandler>>,
    first_error: Option<anyhow::Error>,
    display_watcher: Option<Rc<crate::placement::DisplayWatcher>>,
    revisit: Rc<Cell<bool>>,
    wake: Arc<MacWake>,
    redraw_timer: RedrawTimer,
    menu_controller: MenuController,
    host: AppHostHooks,
    grabbing_root: Option<Weak<RefCell<WindowRecord>>>,
    next_drag_id: u64,
    pending_drag: Option<PendingSystemDrag>,
    active_drag: Option<ActiveNativeDrag>,
    stopping: bool,
    ticking: bool,
}

struct WindowOpenEnv {
    modal_parent: Option<Rc<RefCell<WindowRecord>>>,
    host: AppHostHooks,
    revisit: Rc<Cell<bool>>,
    wake: Arc<MacWake>,
    mtm: MainThreadMarker,
}

struct PopupOpenEnv {
    parent: Rc<RefCell<WindowRecord>>,
    parent_is_popup: bool,
    frame: NSRect,
    host: AppHostHooks,
    revisit: Rc<Cell<bool>>,
    wake: Arc<MacWake>,
    mtm: MainThreadMarker,
}

impl AppState {
    fn prepare_window_open(
        state: &Rc<RefCell<Self>>,
        options: WindowOptions<'_>,
    ) -> Result<WindowOpenEnv> {
        ensure!(
            !options.modal || options.parent.is_some(),
            "a modal window requires a parent"
        );
        let modal_parent = options
            .parent
            .map(|handle| state.borrow().find_parent(handle))
            .transpose()?;
        let st = state.borrow();
        Ok(WindowOpenEnv {
            modal_parent,
            host: st.host.clone(),
            revisit: st.revisit.clone(),
            wake: st.wake.clone(),
            mtm: st.mtm,
        })
    }

    fn prepare_popup_open(
        state: &Rc<RefCell<Self>>,
        options: &PopupOptions,
    ) -> Result<PopupOpenEnv> {
        let (parent, parent_is_popup, frame, host, revisit, wake, mtm, prev_grab, prev_child) = {
            let mut st = state.borrow_mut();
            let active_input = st.host.active_input.borrow().clone();
            let parent_handle = options
                .parent
                .as_ref()
                .or(active_input.as_ref())
                .context("a popup needs a parent window or a triggering input event")?
                .clone();
            let parent = st
                .find_open_record(&parent_handle)
                .context("popup parent must be an open window in this application")?;
            let (parent_is_popup, parent_blocked, parent_content_screen, screen_visible) = {
                let p = parent.borrow();
                (
                    p.is_popup(),
                    p.life.blocked(),
                    p.content_screen_rect(),
                    p.screen_visible_frame(st.mtm),
                )
            };
            if !parent_is_popup {
                ensure!(!parent_blocked, "popup parent is blocked by a modal window");
            }
            let frame = compute_popup_frame(options, parent_content_screen, screen_visible)?;
            let prev_grab = (options.grab && !parent_is_popup)
                .then(|| st.grabbing_root.take().and_then(|w| w.upgrade()))
                .flatten();
            let prev_child = parent.borrow_mut().take_popup_child();
            (
                parent,
                parent_is_popup,
                frame,
                st.host.clone(),
                st.revisit.clone(),
                st.wake.clone(),
                st.mtm,
                prev_grab,
                prev_child,
            )
        };
        if let Some(old_grab) = prev_grab {
            WindowRecord::dismiss_popup_tree(&old_grab);
        }
        if let Some(old_child) = prev_child {
            WindowRecord::dismiss_popup_tree(&old_child);
        }
        Ok(PopupOpenEnv {
            parent,
            parent_is_popup,
            frame,
            host,
            revisit,
            wake,
            mtm,
        })
    }

    fn register_window_record(
        state: &Rc<RefCell<Self>>,
        record: Rc<RefCell<WindowRecord>>,
    ) -> WindowHandle {
        let handle = record.borrow().life.handle();
        state.borrow_mut().pending.push(record);
        wake_tick_if_idle(state);
        handle
    }

    fn finish_popup_registration(
        state: &Rc<RefCell<Self>>,
        env: &PopupOpenEnv,
        grab: bool,
        record: Rc<RefCell<WindowRecord>>,
    ) -> WindowHandle {
        env.parent
            .borrow_mut()
            .set_popup_child(Some(Rc::downgrade(&record)));
        if grab && !env.parent_is_popup {
            state.borrow_mut().grabbing_root = Some(Rc::downgrade(&record));
        }
        Self::register_window_record(state, record)
    }

    fn open_window_record(
        state: &Rc<RefCell<Self>>,
        options: WindowOptions<'_>,
        build: impl FnOnce(WindowHandle) -> Result<Box<dyn WindowHandler<Rgba8>>>,
    ) -> Result<WindowHandle> {
        let env = Self::prepare_window_open(state, options)?;
        let record = WindowRecord::create(
            options,
            env.modal_parent.as_ref(),
            env.host,
            env.revisit,
            env.wake,
            env.mtm,
            build,
        )?;
        Ok(Self::register_window_record(state, record))
    }

    #[cfg(feature = "gpu")]
    fn open_gpu_window_record<R: solor::Render>(
        state: &Rc<RefCell<Self>>,
        options: WindowOptions<'_>,
        ui: solor::Ui,
        root: impl FnOnce(WindowHandle) -> R,
    ) -> Result<WindowHandle> {
        let env = Self::prepare_window_open(state, options)?;
        let (gpu, trace_submissions) = {
            let st = state.borrow();
            (st.gpu.clone(), st.trace_submissions)
        };
        let record = WindowRecord::create_gpu(
            &gpu,
            options,
            env.modal_parent.as_ref(),
            env.host,
            env.revisit,
            env.wake,
            env.mtm,
            trace_submissions,
            ui,
            root,
        )?;
        Ok(Self::register_window_record(state, record))
    }

    fn open_popup_record(
        state: &Rc<RefCell<Self>>,
        options: PopupOptions,
        build: impl FnOnce(WindowHandle) -> Result<Box<dyn WindowHandler<Rgba8>>>,
    ) -> Result<WindowHandle> {
        let env = Self::prepare_popup_open(state, &options)?;
        let grab = options.grab;
        let record = WindowRecord::create_popup(
            options,
            env.frame,
            &env.parent,
            env.host.clone(),
            env.revisit.clone(),
            env.wake.clone(),
            env.mtm,
            build,
        )?;
        Ok(Self::finish_popup_registration(state, &env, grab, record))
    }

    #[cfg(feature = "gpu")]
    fn open_gpu_popup_record<R: solor::Render>(
        state: &Rc<RefCell<Self>>,
        options: PopupOptions,
        ui: solor::Ui,
        root: impl FnOnce(WindowHandle) -> R,
    ) -> Result<WindowHandle> {
        let env = Self::prepare_popup_open(state, &options)?;
        let grab = options.grab;
        let (gpu, trace_submissions) = {
            let st = state.borrow();
            (st.gpu.clone(), st.trace_submissions)
        };
        let record = WindowRecord::create_gpu_popup(
            &gpu,
            options,
            env.frame,
            &env.parent,
            env.host.clone(),
            env.revisit.clone(),
            env.wake.clone(),
            env.mtm,
            trace_submissions,
            ui,
            root,
        )?;
        Ok(Self::finish_popup_registration(state, &env, grab, record))
    }

    fn find_open_record(&self, handle: &WindowHandle) -> Option<Rc<RefCell<WindowRecord>>> {
        if !handle.is_open() {
            return None;
        }
        self.windows
            .iter()
            .chain(self.pending.iter())
            .find(|rec| {
                let rec_ref = rec.borrow();
                let life_handle = rec_ref.life.handle();
                &life_handle == handle && rec_ref.life.is_open()
            })
            .cloned()
    }

    fn find_parent(&self, parent: &WindowHandle) -> Result<Rc<RefCell<WindowRecord>>> {
        ensure!(parent.is_open(), "parent window is closed");
        self.find_open_record(parent)
            .context("parent window does not belong to this application")
    }

    fn find_popup(
        &self,
        popup: &WindowHandle,
    ) -> Result<(Rc<RefCell<WindowRecord>>, MainThreadMarker)> {
        let record = self
            .find_open_record(popup)
            .context("popup is closed or belongs to another application")?;
        ensure!(
            record.borrow().is_popup(),
            "window is not an anchored popup"
        );
        Ok((record, self.mtm))
    }

    fn dismiss_grabbing_if_outside(
        state: &Rc<RefCell<Self>>,
        active_window: Option<&WindowHandle>,
    ) {
        let to_dismiss = {
            let mut st = state.borrow_mut();
            let Some(root) = st.grabbing_root.as_ref().and_then(Weak::upgrade) else {
                st.grabbing_root = None;
                return;
            };
            let inside_chain = active_window.is_some_and(|target| {
                let mut cursor = Some(root);
                while let Some(node) = cursor {
                    let rec = node.borrow();
                    if &rec.life.handle() == target {
                        return true;
                    }
                    cursor = rec.popup_child_handle();
                }
                false
            });
            if inside_chain {
                return;
            }
            st.grabbing_root.take().and_then(|w| w.upgrade())
        };
        if let Some(root) = to_dismiss {
            WindowRecord::dismiss_popup_tree(&root);
            invoke_main_tick();
        }
    }

    fn tick(state: &Rc<RefCell<Self>>) {
        {
            let mut st = state.borrow_mut();
            if st.ticking || st.stopping {
                return;
            }
            st.ticking = true;
            st.wake.clear_pending();
        }
        let waker = Waker::from(state.borrow().wake.clone());
        loop {
            let mut inboxes = std::mem::take(&mut state.borrow_mut().inboxes);
            let mut more_messages = false;
            if !inboxes.is_empty() {
                let app_handle = MacApplication(Rc::downgrade(state));
                let mut retained = Vec::with_capacity(inboxes.len());
                for mut inbox in inboxes.drain(..) {
                    match inbox(&app_handle) {
                        Poll::Idle => retained.push(inbox),
                        Poll::More => {
                            more_messages = true;
                            retained.push(inbox);
                        }
                        Poll::Closed => {}
                    }
                }
                let mut st = state.borrow_mut();
                let newly_added = std::mem::take(&mut st.inboxes);
                retained.extend(newly_added);
                st.inboxes = retained;
                if more_messages {
                    st.revisit.set(true);
                }
            }

            let (mut windows, mtm) = {
                let mut st = state.borrow_mut();
                st.revisit.set(false);
                let pending = std::mem::take(&mut st.pending);
                st.windows.extend(pending);
                (st.windows.clone(), st.mtm)
            };

            let mut closed = Vec::new();
            let mut earliest_redraw = None;

            for record in &windows {
                if !record.borrow().life.is_open() {
                    closed.push(Rc::as_ptr(record));
                    continue;
                }
                WindowRecord::cancel_modal_gestures(record);
                WindowRecord::poll_tasks(record, &waker);
                let failure = record.borrow_mut().take_failure();
                if let Some(error) = failure {
                    Self::fail_window(state, record, error);
                }
                if !record.borrow().life.is_open() {
                    closed.push(Rc::as_ptr(record));
                    continue;
                }
                WindowRecord::apply_title_request(record);
                if !WindowRecord::ready_to_show(record, &waker, mtm) {
                    continue;
                }
                WindowRecord::apply_window_requests(record);
                WindowRecord::handle_activation(record);
                WindowRecord::present_if_dirty(record);
                WindowRecord::trim_if_due(record);
                WindowRecord::sync_accessibility(record, mtm);
                let failure = record.borrow_mut().take_failure();
                if let Some(error) = failure {
                    Self::fail_window(state, record, error);
                }
                if !record.borrow().life.is_open() {
                    closed.push(Rc::as_ptr(record));
                    continue;
                }
                {
                    let mut rec = record.borrow_mut();
                    rec.sync_blur_views(mtm);
                    rec.sync_cursor(mtm);
                }
                let deadline = record.borrow().next_wakeup();
                if let Some(deadline) = deadline {
                    earliest_redraw = Some(match earliest_redraw {
                        Some(old) if old <= deadline => old,
                        _ => deadline,
                    });
                }
            }

            if !closed.is_empty() {
                let mut removed = Vec::new();
                {
                    let mut st = state.borrow_mut();
                    st.windows.retain(|rec| {
                        if closed.contains(&Rc::as_ptr(rec)) {
                            removed.push(rec.clone());
                            false
                        } else {
                            true
                        }
                    });
                }
                for rec in removed {
                    WindowRecord::destroy(&rec);
                }
            }
            windows.clear();

            Self::sync_app_menu(state);
            let display_watcher = state.borrow().display_watcher.clone();
            if let Some(watcher) = display_watcher {
                watcher.dispatch(mtm);
            }
            Self::begin_pending_drag(state);
            if let Some(drag_deadline) = Self::sync_active_drag(state, &waker) {
                earliest_redraw = Some(match earliest_redraw {
                    Some(old) if old <= drag_deadline => old,
                    _ => drag_deadline,
                });
            }

            let should_continue = {
                let st = state.borrow();
                st.revisit.get() || !st.pending.is_empty() || st.pending_drag.is_some()
            };
            if !should_continue {
                let mut st = state.borrow_mut();
                st.redraw_timer.update(earliest_redraw, mtm);
                let empty = st.windows.is_empty()
                    && st.pending.is_empty()
                    && st.inboxes.is_empty()
                    && st.pending_drag.is_none()
                    && st.active_drag.is_none();
                st.ticking = false;
                if empty {
                    st.stopping = true;
                    let app = st.app.clone();
                    drop(st);
                    stop_application(&app, mtm);
                }
                break;
            }
        }
    }

    fn sync_app_menu(state: &Rc<RefCell<Self>>) {
        let (app, prepared) = {
            let mut st = state.borrow_mut();
            let candidate = active_menu_window(&st.windows);
            let mtm = st.mtm;
            let prepared = st.menu_controller.prepare_sync(candidate.as_ref(), mtm);
            (st.app.clone(), prepared)
        };
        if let Some(prepared) = prepared {
            install_prepared_menu_bar(&app, prepared);
        }
    }

    fn fail_window(
        state: &Rc<RefCell<Self>>,
        record: &Rc<RefCell<WindowRecord>>,
        error: anyhow::Error,
    ) {
        let handle = record.borrow().life.handle();
        record.borrow().life.close();
        log::error!("{error:#}");
        let handler = state.borrow().error_handler.clone();
        if let Some(handler) = handler {
            handler(handle, &error);
        }
        let mut st = state.borrow_mut();
        st.first_error.get_or_insert(error);
    }

    fn begin_pending_drag(state: &Rc<RefCell<Self>>) {
        let Some(mut pending) = state.borrow_mut().pending_drag.take() else {
            return;
        };
        let (source_record, mtm) = {
            let st = state.borrow();
            if st.active_drag.is_some() {
                drop(st);
                pending.session.deactivate();
                (pending.on_end)(SystemDragEnd::Cancelled);
                return;
            }
            let Some(record) = st.find_open_record(&pending.source) else {
                drop(st);
                pending.session.deactivate();
                (pending.on_end)(SystemDragEnd::Cancelled);
                return;
            };
            (record, st.mtm)
        };
        if source_record.borrow().life.blocked() {
            pending.session.deactivate();
            (pending.on_end)(SystemDragEnd::Cancelled);
            return;
        }
        let (source_view, source_scale) = {
            let rec = source_record.borrow();
            (rec.ns_view(), rec.raster_scale())
        };
        let size = pending.session.icon_size();
        let hotspot = pending.session.icon_hotspot();
        let visible = pending.session.icon_visible();
        let image = match render_drag_icon_image(pending.icon.as_mut(), size, source_scale, visible)
        {
            Ok(image) => image,
            Err(error) => {
                log::warn!("initial macOS drag icon render failed: {error:#}");
                pending.session.deactivate();
                (pending.on_end)(SystemDragEnd::Cancelled);
                return;
            }
        };
        let _ = pending.session.take_icon_dirty();

        let pasteboard_item = NSPasteboardItem::new();
        let payload = encode_internal_drag_payload(std::process::id(), pending.id);
        pasteboard_item.setString_forType(
            &NSString::from_str(&payload),
            &NSString::from_str(INTERNAL_DRAG_PASTEBOARD_TYPE),
        );
        let dragging_item = NSDraggingItem::initWithPasteboardWriter(
            NSDraggingItem::alloc(),
            ProtocolObject::from_ref(&*pasteboard_item),
        );
        let pointer_view =
            source_view.convertPoint_fromView(pending.trigger_event.locationInWindow(), None);
        let frame = drag_frame_in_view(pointer_view, size, hotspot);
        let contents: &AnyObject = &image;
        #[allow(unsafe_code)]
        // SAFETY: `contents` is a retained `NSImage` valid for setting the dragging item image.
        unsafe {
            dragging_item.setDraggingFrame_contents(frame, Some(contents));
        }
        let items = NSArray::from_slice(&[&*dragging_item]);

        let moved_state = Rc::downgrade(state);
        let ended_state = Rc::downgrade(state);
        let ns_source = SolorDragSource::new(
            pending.id,
            Rc::new(move || {
                if let Some(state) = moved_state.upgrade() {
                    wake_tick_if_idle(&state);
                }
            }),
            Rc::new(move |id, operation, ended_by_escape| {
                if let Some(state) = ended_state.upgrade() {
                    AppState::finish_active_drag(&state, id, operation, ended_by_escape, false);
                }
            }),
            mtm,
        );
        let source_proto: &ProtocolObject<dyn NSDraggingSource> =
            ProtocolObject::from_ref(&*ns_source);
        let ns_session = source_view.beginDraggingSessionWithItems_event_source(
            &items,
            &pending.trigger_event,
            source_proto,
        );
        ns_session.setAnimatesToStartingPositionsOnCancelOrFail(false);

        let hidden_source =
            pending.options.source_window == DragSourceWindowPolicy::HideWhileNative;
        if hidden_source {
            source_record.borrow().set_hidden_for_drag(true);
        }

        state.borrow_mut().active_drag = Some(ActiveNativeDrag {
            id: pending.id,
            source_handle: pending.source,
            source_record: Rc::downgrade(&source_record),
            hidden_source,
            ns_session,
            ns_source,
            icon: pending.icon,
            scale: source_scale,
            session: pending.session,
            hovered_target: None,
            last_target_accepted: false,
            dropped_target: None,
            on_end: Some(pending.on_end),
        });
    }

    fn sync_active_drag(state: &Rc<RefCell<Self>>, waker: &Waker) -> Option<solor::Instant> {
        let cancel_id = {
            let st = state.borrow();
            let active = st.active_drag.as_ref()?;
            let source_closed = active
                .source_record
                .upgrade()
                .is_none_or(|r| !r.borrow().life.is_open());
            (active.session.cancel_requested() || source_closed).then_some(active.id)
        };
        if let Some(id) = cancel_id {
            Self::finish_active_drag(state, id, NSDragOperation::None, false, true);
            return None;
        }

        let (mut icon, scale, session, source_record) = {
            let mut st = state.borrow_mut();
            let active = st.active_drag.as_mut()?;
            if !active.session.take_icon_dirty() {
                return active.icon.as_ref().and_then(|v| v.next_redraw());
            }
            (
                active.icon.take(),
                active.scale,
                active.session.clone(),
                active.source_record.upgrade(),
            )
        };

        let mut next_redraw = None;
        let rendered = if let Some(ref mut view) = icon {
            if let Err(error) = view.poll_tasks(waker) {
                log::warn!("macOS drag icon poll_tasks failed: {error:#}");
            }
            next_redraw = view.next_redraw();
            render_drag_icon_image(
                Some(view),
                session.icon_size(),
                scale,
                session.icon_visible(),
            )
        } else {
            render_drag_icon_image(None, session.icon_size(), scale, session.icon_visible())
        };

        let ns_session = {
            let mut st = state.borrow_mut();
            if let Some(active) = st.active_drag.as_mut() {
                active.icon = icon;
                Some(active.ns_session.clone())
            } else {
                None
            }
        };

        if let (Ok(image), Some(ns_session), Some(source_rec)) =
            (rendered, ns_session, source_record)
        {
            let source_view = source_rec.borrow().ns_view();
            update_session_icon_image(
                &ns_session,
                &source_view,
                &image,
                session.icon_size(),
                session.icon_hotspot(),
            );
        }
        next_redraw
    }

    fn handle_internal_drag_motion(
        state: &Rc<RefCell<Self>>,
        id: SystemDragId,
        target: &Rc<RefCell<WindowRecord>>,
        position: Origin,
        is_enter: bool,
    ) -> bool {
        let (source_handle, prev_hovered, target_life, emit_enter) = {
            let mut st = state.borrow_mut();
            let Some(active) = st.active_drag.as_mut().filter(|d| d.id == id) else {
                return false;
            };
            let prev = active.hovered_target.as_ref().and_then(Weak::upgrade);
            let same_window = prev.as_ref().is_some_and(|p| Rc::ptr_eq(p, target));
            let leave_prev = if !same_window { prev } else { None };
            active.hovered_target = Some(Rc::downgrade(target));
            (
                active.source_handle.clone(),
                leave_prev,
                target.borrow().life.clone(),
                is_enter || !same_window,
            )
        };

        if let Some(prev) = prev_hovered {
            let prev_life = prev.borrow().life.clone();
            let _ = prev_life.dispatch_system_drag(SystemDragEvent::Leave {
                id,
                source: source_handle.clone(),
            });
        }

        let event = if emit_enter {
            SystemDragEvent::Enter {
                id,
                source: source_handle,
                position,
            }
        } else {
            SystemDragEvent::Move {
                id,
                source: source_handle,
                position,
            }
        };
        let response = target_life.dispatch_system_drag(event);
        if let Some(active) = state
            .borrow_mut()
            .active_drag
            .as_mut()
            .filter(|d| d.id == id)
        {
            active.last_target_accepted = response.accept;
        }
        response.accept
    }

    fn handle_internal_drag_leave(
        state: &Rc<RefCell<Self>>,
        id: SystemDragId,
        target: &Rc<RefCell<WindowRecord>>,
    ) {
        let (source_handle, target_life) = {
            let mut st = state.borrow_mut();
            let Some(active) = st.active_drag.as_mut().filter(|d| d.id == id) else {
                return;
            };
            let matches_hovered = active
                .hovered_target
                .as_ref()
                .and_then(Weak::upgrade)
                .is_some_and(|h| Rc::ptr_eq(&h, target));
            if !matches_hovered {
                return;
            }
            active.hovered_target = None;
            active.last_target_accepted = false;
            (active.source_handle.clone(), target.borrow().life.clone())
        };
        let _ = target_life.dispatch_system_drag(SystemDragEvent::Leave {
            id,
            source: source_handle,
        });
    }

    fn handle_internal_drag_drop(
        state: &Rc<RefCell<Self>>,
        id: SystemDragId,
        target: &Rc<RefCell<WindowRecord>>,
        position: Origin,
    ) -> bool {
        let (source_handle, target_life, target_handle) = {
            let st = state.borrow();
            let Some(active) = st.active_drag.as_ref().filter(|d| d.id == id) else {
                return false;
            };
            let life = target.borrow().life.clone();
            let handle = life.handle();
            (active.source_handle.clone(), life, handle)
        };
        let response = target_life.dispatch_system_drag(SystemDragEvent::Drop {
            id,
            source: source_handle,
            position,
        });
        if let Some(active) = state
            .borrow_mut()
            .active_drag
            .as_mut()
            .filter(|d| d.id == id)
        {
            active.hovered_target = None;
            active.last_target_accepted = response.accept;
            if response.accept {
                active.dropped_target = Some((target_handle, position));
            }
        }
        response.accept
    }

    fn finish_active_drag(
        state: &Rc<RefCell<Self>>,
        id: SystemDragId,
        operation: NSDragOperation,
        ended_by_escape: bool,
        cancelled_by_app: bool,
    ) {
        let Some(mut active) = ({
            let mut st = state.borrow_mut();
            if st.active_drag.as_ref().is_some_and(|d| d.id == id) {
                st.active_drag.take()
            } else {
                None
            }
        }) else {
            return;
        };

        active.session.deactivate();
        active.ns_source.clear_handlers();

        if active.hidden_source
            && let Some(source_rec) = active.source_record.upgrade()
        {
            source_rec.borrow().set_hidden_for_drag(false);
        }

        if active.dropped_target.is_none()
            && let Some(hovered) = active.hovered_target.take().and_then(|w| w.upgrade())
        {
            let hovered_life = hovered.borrow().life.clone();
            let _ = hovered_life.dispatch_system_drag(SystemDragEvent::Leave {
                id: active.id,
                source: active.source_handle.clone(),
            });
        }

        drop(active.icon.take());
        let outcome = resolve_drag_end(
            operation,
            active.dropped_target.take(),
            active.last_target_accepted,
            ended_by_escape,
            cancelled_by_app,
        );
        if let Some(on_end) = active.on_end.take() {
            on_end(outcome);
        }
        invoke_main_tick();
    }
}

fn wake_tick_if_idle(state: &Rc<RefCell<AppState>>) {
    let st = state.borrow();
    if !st.ticking {
        st.wake.schedule_tick();
    }
}

struct DelegateIvars {
    state: Weak<RefCell<AppState>>,
    setup: Cell<*mut ()>,
    invoke_setup: fn(*mut (), MacApplication) -> Result<()>,
    setup_error: RefCell<Option<anyhow::Error>>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = DelegateIvars]
    struct SolorAppDelegate;

    unsafe impl NSObjectProtocol for SolorAppDelegate {}

    unsafe impl NSApplicationDelegate for SolorAppDelegate {
        #[unsafe(method(applicationDidFinishLaunching:))]
        fn application_did_finish_launching(&self, _notification: &NSNotification) {
            let Some(state) = self.ivars().state.upgrade() else {
                return;
            };
            let mtm = state.borrow().mtm;
            let app = state.borrow().app.clone();
            app.activate();

            let setup_ptr = self.ivars().setup.replace(std::ptr::null_mut());
            if !setup_ptr.is_null() {
                let mac_app = MacApplication(Rc::downgrade(&state));
                if let Err(error) = (self.ivars().invoke_setup)(setup_ptr, mac_app) {
                    *self.ivars().setup_error.borrow_mut() = Some(error);
                    let mut st = state.borrow_mut();
                    st.stopping = true;
                    drop(st);
                    stop_application(&app, mtm);
                    return;
                }
            }
            AppState::tick(&state);
        }

        #[unsafe(method(applicationShouldTerminate:))]
        fn application_should_terminate(
            &self,
            _sender: &NSApplication,
        ) -> NSApplicationTerminateReply {
            let Some(state) = self.ivars().state.upgrade() else {
                return NSApplicationTerminateReply::TerminateNow;
            };
            let records = state.borrow().windows.clone();
            for rec in records {
                let life = rec.borrow().life.clone();
                if !life.request_close() && life.is_open() {
                    return NSApplicationTerminateReply::TerminateCancel;
                }
            }
            invoke_main_tick();
            NSApplicationTerminateReply::TerminateCancel
        }

        #[unsafe(method(applicationShouldTerminateAfterLastWindowClosed:))]
        fn application_should_terminate_after_last_window_closed(
            &self,
            _sender: &NSApplication,
        ) -> bool {
            false
        }

        #[unsafe(method(applicationDidBecomeActive:))]
        fn application_did_become_active(&self, _notification: &NSNotification) {
            if let Some(state) = self.ivars().state.upgrade() {
                let windows = state.borrow().windows.clone();
                for record in &windows {
                    WindowRecord::sync_pointer_lock(record);
                }
            }
        }

        #[unsafe(method(applicationDidResignActive:))]
        fn application_did_resign_active(&self, _notification: &NSNotification) {
            if let Some(state) = self.ivars().state.upgrade() {
                let windows = state.borrow().windows.clone();
                for record in &windows {
                    WindowRecord::sync_pointer_lock(record);
                }
                AppState::dismiss_grabbing_if_outside(&state, None);
            }
        }

        #[unsafe(method(application:openURLs:))]
        fn application_open_urls(&self, _application: &NSApplication, urls: &NSArray<NSURL>) {
            let count = urls.count();
            let mut incoming = Vec::with_capacity(count);
            for idx in 0..count {
                let url = urls.objectAtIndex(idx);
                if let Some(s) = url.absoluteString() {
                    incoming.push(s.to_string());
                }
            }
            crate::url_requests::deliver_open_urls(incoming);
            invoke_main_tick();
        }
    }
);

/// macOS AppKit platform host for Solor windows.
#[derive(Default)]
pub struct MacOs {
    /// Device selection and capabilities shared by GPU windows.
    #[cfg(feature = "gpu")]
    pub gpu_requirements: solor_render_gpu::GpuRequirements,
    /// Allocation preference used when the first GPU window opens.
    pub gpu_memory_policy: solor::platform::GpuMemoryPolicy,
    /// Whether to trace GPU adapter selection to stderr.
    pub trace_submissions: bool,
}

/// Cloneable UI-thread handle for opening and managing windows on a running macOS event loop.
#[derive(Clone)]
pub struct MacApplication(Weak<RefCell<AppState>>);

impl MacApplication {
    /// Sets the UI-thread callback invoked when a window fails due to a runtime error.
    pub fn on_window_error(
        &self,
        handler: impl Fn(WindowHandle, &anyhow::Error) + 'static,
    ) -> Result<()> {
        let state = self.0.upgrade().context("application has exited")?;
        state.borrow_mut().error_handler = Some(Rc::new(handler));
        Ok(())
    }

    /// Delivers background messages on the UI thread, including while no windows are open.
    /// Dropping the last sender drains queued messages and releases the channel.
    pub fn channel<T: Send + 'static>(
        &self,
        capacity: usize,
        receive: impl FnMut(&MacApplication, T) + 'static,
    ) -> Result<ApplicationSender<T>> {
        ensure!(
            capacity > 0,
            "application channel requires a positive capacity"
        );
        let state = self.0.upgrade().context("application has exited")?;
        let wake = state.borrow().wake.clone();
        let (sender, inbox) = channel::channel(capacity, wake.into(), receive);
        state.borrow_mut().inboxes.push(inbox);
        wake_tick_if_idle(&state);
        Ok(sender)
    }

    /// Lists desktop displays in virtual desktop physical pixels.
    pub fn displays(&self) -> Result<Vec<DisplayInfo>> {
        let state = self.0.upgrade().context("application has exited")?;
        let mtm = state.borrow().mtm;
        Ok(crate::placement::displays(mtm)?)
    }

    /// Observes display topology, scale, and work area changes on the UI thread.
    pub fn observe_displays(
        &self,
        listener: impl FnMut(Vec<DisplayInfo>) + 'static,
    ) -> Result<WindowSubscription> {
        let state = self.0.upgrade().context("application has exited")?;
        let existing = state.borrow().display_watcher.clone();
        let watcher = match existing {
            Some(watcher) => watcher,
            None => {
                let (mtm, wake) = {
                    let st = state.borrow();
                    (st.mtm, st.wake.clone())
                };
                let created = crate::placement::DisplayWatcher::new(mtm, wake)?;
                state.borrow_mut().display_watcher = Some(created.clone());
                created
            }
        };
        Ok(watcher.observe(Box::new(listener)))
    }

    /// Mounts a window handler and opens a window on the running `NSApplication`.
    pub fn open_window(
        &self,
        options: WindowOptions<'_>,
        view: Box<dyn WindowHandler<Rgba8>>,
    ) -> Result<WindowHandle> {
        self.build_window(options, |_| Ok(view))
    }

    /// Builds a window handler with its newly created `WindowHandle`.
    pub fn build_window(
        &self,
        options: WindowOptions<'_>,
        build: impl FnOnce(WindowHandle) -> Result<Box<dyn WindowHandler<Rgba8>>>,
    ) -> Result<WindowHandle> {
        let state = self.0.upgrade().context("application has exited")?;
        AppState::open_window_record(&state, options, build)
    }

    /// Mounts a Solor view on a Metal GPU surface for a macOS window.
    #[cfg(feature = "gpu")]
    pub fn build_gpu_window<R: solor::Render>(
        &self,
        options: WindowOptions<'_>,
        ui: solor::Ui,
        root: impl FnOnce(WindowHandle) -> R,
    ) -> Result<WindowHandle> {
        let state = self.0.upgrade().context("application has exited")?;
        AppState::open_gpu_window_record(&state, options, ui, root)
    }

    /// Mounts a handler and opens an anchored popup window on `NSApplication`.
    pub fn open_popup(
        &self,
        options: PopupOptions,
        view: Box<dyn WindowHandler<Rgba8>>,
    ) -> Result<WindowHandle> {
        self.build_popup(options, |_| Ok(view))
    }

    /// Builds an anchored popup handler with its newly created `WindowHandle`.
    pub fn build_popup(
        &self,
        options: PopupOptions,
        build: impl FnOnce(WindowHandle) -> Result<Box<dyn WindowHandler<Rgba8>>>,
    ) -> Result<WindowHandle> {
        let state = self.0.upgrade().context("application has exited")?;
        AppState::open_popup_record(&state, options, build)
    }

    /// Mounts a Solor view on a Metal GPU surface for an anchored popup window.
    #[cfg(feature = "gpu")]
    pub fn build_gpu_popup<R: solor::Render>(
        &self,
        options: PopupOptions,
        ui: solor::Ui,
        root: impl FnOnce(WindowHandle) -> R,
    ) -> Result<WindowHandle> {
        let state = self.0.upgrade().context("application has exited")?;
        AppState::open_gpu_popup_record(&state, options, ui, root)
    }

    /// Updates the logical size of an open anchored popup while preserving its anchor and constraints.
    pub fn resize_popup(&self, popup: &WindowHandle, size: solor::layout::Size) -> Result<()> {
        let state = self.0.upgrade().context("application has exited")?;
        let (record, mtm) = state.borrow().find_popup(popup)?;
        WindowRecord::resize_popup(&record, size, mtm)
    }

    /// Sets the pointer input rectangles for an open popup in surface-local logical pixels.
    /// `None` accepts the whole popup surface and an empty slice passes all pointer input through.
    pub fn set_popup_input_region(
        &self,
        popup: &WindowHandle,
        rects: Option<&[SurfaceRect]>,
    ) -> Result<()> {
        let state = self.0.upgrade().context("application has exited")?;
        let region = InputRegion::from_rects(rects)?;
        let (record, _) = state.borrow().find_popup(popup)?;
        WindowRecord::set_popup_input_region(&record, region)
    }

    /// Starts an in-process native cross-window drag session from `source` while a pointer button is pressed.
    pub fn start_system_drag(
        &self,
        source: &WindowHandle,
        options: SystemDragOptions,
        icon: Option<Box<dyn WindowHandler<Rgba8>>>,
        on_end: impl FnOnce(SystemDragEnd) + 'static,
    ) -> Result<SystemDragSession> {
        validate_drag_options(&options)?;
        let state = self.0.upgrade().context("application has exited")?;
        let mut st = state.borrow_mut();
        ensure!(
            st.pending_drag.is_none() && st.active_drag.is_none(),
            "a system drag session is already active"
        );
        let source_record = st
            .find_open_record(source)
            .context("drag source must be an open window in this application")?;
        ensure!(
            !source_record.borrow().life.blocked(),
            "drag source window is blocked by a modal dialog"
        );
        let trigger_event = st
            .app
            .currentEvent()
            .context("starting a system drag requires an active pointer event")?;
        ensure!(
            matches!(
                trigger_event.r#type(),
                NSEventType::LeftMouseDown
                    | NSEventType::LeftMouseDragged
                    | NSEventType::RightMouseDown
                    | NSEventType::RightMouseDragged
                    | NSEventType::OtherMouseDown
                    | NSEventType::OtherMouseDragged
            ),
            "starting a system drag requires a pressed pointer event"
        );

        let raw_id = st.next_drag_id;
        st.next_drag_id = raw_id.wrapping_add(1).max(1);
        let id = SystemDragId::new(raw_id);
        let wake = st.wake.clone();
        let session = MacDragSession::new(
            id,
            &options,
            st.revisit.clone(),
            Rc::new(move || wake.schedule_tick()),
        );
        let handle = session.handle();
        st.pending_drag = Some(PendingSystemDrag {
            id,
            source: source.clone(),
            options,
            trigger_event,
            icon,
            session,
            on_end: Box::new(on_end),
        });
        drop(st);
        wake_tick_if_idle(&state);
        Ok(handle)
    }
}

impl Platform for MacOs {
    type Target = Rgba8;

    fn run_window(
        &self,
        options: WindowOptions<'_>,
        handler: Box<dyn WindowHandler<Self::Target>>,
    ) -> Result<()> {
        self.run(|app| app.open_window(options, handler).map(drop))
    }
}

impl MacOs {
    /// Runs `setup` once `NSApplication` finishes launching, then dispatches events until all windows close.
    pub fn run<F>(&self, setup: F) -> Result<()>
    where
        F: FnOnce(MacApplication) -> Result<()>,
    {
        let mtm =
            MainThreadMarker::new().context("Solor macOS windows must run on the main thread")?;
        let app = NSApplication::sharedApplication(mtm);
        app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
        MenuController::install_default_menu_bar(&app, mtm);

        let wake = MacWake::new();
        let state = Rc::new(RefCell::new(AppState {
            mtm,
            app: app.clone(),
            windows: Vec::new(),
            pending: Vec::new(),
            inboxes: Vec::new(),
            #[cfg(feature = "gpu")]
            gpu: Rc::new(RefCell::new(crate::gpu::GpuContext::new(
                self.gpu_memory_policy,
                self.gpu_requirements.clone(),
                std::task::Waker::from(wake.clone()),
            ))),
            #[cfg(feature = "gpu")]
            trace_submissions: self.trace_submissions,
            error_handler: None,
            first_error: None,
            display_watcher: None,
            revisit: Rc::new(Cell::new(false)),
            wake,
            redraw_timer: RedrawTimer::default(),
            menu_controller: MenuController::new(mtm),
            host: AppHostHooks::default(),
            grabbing_root: None,
            next_drag_id: 1,
            pending_drag: None,
            active_drag: None,
            stopping: false,
            ticking: false,
        }));
        {
            let weak_state = Rc::downgrade(&state);
            let menu_weak = weak_state.clone();
            let enter_weak = weak_state.clone();
            let move_weak = weak_state.clone();
            let leave_weak = weak_state.clone();
            let drop_weak = weak_state.clone();
            state
                .borrow()
                .menu_controller
                .set_handler(Rc::new(move |tag| {
                    let Some(state) = menu_weak.upgrade() else {
                        return;
                    };
                    let resolved = state.borrow().menu_controller.resolve_action(tag);
                    if let Some((life, action_id)) = resolved {
                        life.notify_app_menu_action(action_id);
                        invoke_main_tick();
                    }
                }));
            let host = &state.borrow().host;
            *host.dismiss_grabbing_popups.borrow_mut() = Some(Rc::new(move |active_window| {
                if let Some(state) = weak_state.upgrade() {
                    AppState::dismiss_grabbing_if_outside(&state, active_window);
                }
            }));
            *host.on_internal_drag_enter.borrow_mut() = Some(Rc::new(move |id, target, pos| {
                enter_weak.upgrade().is_some_and(|state| {
                    AppState::handle_internal_drag_motion(&state, id, target, pos, true)
                })
            }));
            *host.on_internal_drag_move.borrow_mut() = Some(Rc::new(move |id, target, pos| {
                move_weak.upgrade().is_some_and(|state| {
                    AppState::handle_internal_drag_motion(&state, id, target, pos, false)
                })
            }));
            *host.on_internal_drag_leave.borrow_mut() = Some(Rc::new(move |id, target| {
                if let Some(state) = leave_weak.upgrade() {
                    AppState::handle_internal_drag_leave(&state, id, target);
                }
            }));
            *host.on_internal_drag_drop.borrow_mut() = Some(Rc::new(move |id, target, pos| {
                drop_weak.upgrade().is_some_and(|state| {
                    AppState::handle_internal_drag_drop(&state, id, target, pos)
                })
            }));
        }

        let tick_state = Rc::downgrade(&state);
        let _tick_guard = TickGuard::install(
            Box::new(move || {
                if let Some(st) = tick_state.upgrade() {
                    AppState::tick(&st);
                }
            }),
            mtm,
        );

        let mut setup_slot = Some(setup);
        fn run_setup<F: FnOnce(MacApplication) -> Result<()>>(
            ptr: *mut (),
            app: MacApplication,
        ) -> Result<()> {
            #[allow(unsafe_code)]
            // SAFETY: `ptr` points to `setup_slot: Option<F>` on `MacOs::run`'s stack while
            // `app.run()` executes, and is cleared on first invocation or before `MacOs::run` exits.
            let slot = unsafe { &mut *ptr.cast::<Option<F>>() };
            if let Some(f) = slot.take() {
                f(app)
            } else {
                Ok(())
            }
        }
        let setup_ptr = (&raw mut setup_slot).cast::<()>();

        let delegate = mtm.alloc::<SolorAppDelegate>().set_ivars(DelegateIvars {
            state: Rc::downgrade(&state),
            setup: Cell::new(setup_ptr),
            invoke_setup: run_setup::<F>,
            setup_error: RefCell::new(None),
        });
        #[allow(unsafe_code)]
        // SAFETY: `NSObject::init` initializes a freshly allocated delegate.
        let delegate: Retained<SolorAppDelegate> = unsafe { msg_send![super(delegate), init] };
        let delegate_proto: &ProtocolObject<dyn NSApplicationDelegate> =
            ProtocolObject::from_ref(&*delegate);
        app.setDelegate(Some(delegate_proto));

        app.run();

        delegate.ivars().setup.set(std::ptr::null_mut());
        app.setDelegate(None);
        crate::url_requests::close_url_requests();
        let active_drag_id = state.borrow().active_drag.as_ref().map(|d| d.id);
        if let Some(id) = active_drag_id {
            AppState::finish_active_drag(&state, id, NSDragOperation::None, false, true);
        }
        if let Some(pending) = state.borrow_mut().pending_drag.take() {
            pending.session.deactivate();
            (pending.on_end)(SystemDragEnd::Cancelled);
        }
        {
            let st = state.borrow();
            st.menu_controller.clear_handler();
            *st.host.dismiss_grabbing_popups.borrow_mut() = None;
            *st.host.on_internal_drag_enter.borrow_mut() = None;
            *st.host.on_internal_drag_move.borrow_mut() = None;
            *st.host.on_internal_drag_leave.borrow_mut() = None;
            *st.host.on_internal_drag_drop.borrow_mut() = None;
        }

        let remaining_windows = std::mem::take(&mut state.borrow_mut().windows);
        for rec in remaining_windows {
            WindowRecord::destroy(&rec);
        }
        let pending_windows = std::mem::take(&mut state.borrow_mut().pending);
        for rec in pending_windows {
            WindowRecord::destroy(&rec);
        }
        state.borrow_mut().inboxes.clear();

        let setup_error = delegate.ivars().setup_error.borrow_mut().take();
        if let Some(error) = setup_error {
            return Err(error);
        }
        let first_error = state.borrow_mut().first_error.take();
        if let Some(error) = first_error {
            return Err(error);
        }
        Ok(())
    }
}

fn active_menu_window(windows: &[Rc<RefCell<WindowRecord>>]) -> Option<Rc<WindowLife>> {
    if let Some(key_window) = windows.iter().find(|rec| {
        let rec = rec.borrow();
        !rec.is_popup() && rec.life.is_open() && rec.is_key_window()
    }) {
        return Some(key_window.borrow().life.clone());
    }
    windows.iter().find_map(|rec| {
        let rec = rec.borrow();
        (!rec.is_popup() && rec.life.is_open() && !rec.life.blocked() && rec.life.has_app_menu())
            .then(|| rec.life.clone())
    })
}

fn stop_application(app: &NSApplication, _mtm: MainThreadMarker) {
    app.stop(None);
    // `NSApplication::stop:` only takes effect after the next event is processed.
    let wake_event = NSEvent::otherEventWithType_location_modifierFlags_timestamp_windowNumber_context_subtype_data1_data2(
        NSEventType::ApplicationDefined,
        NSPoint::ZERO,
        NSEventModifierFlags::empty(),
        0.0,
        0,
        None,
        0,
        0,
        0,
    );
    if let Some(event) = wake_event {
        app.postEvent_atStart(&event, true);
    }
}
