use std::{
    cell::Cell,
    rc::{Rc, Weak},
};

use anyhow::Result;
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle,
    backend::ObjectId,
    protocol::{
        wl_data_device_manager::DndAction,
        wl_data_source::{self, WlDataSource},
        wl_shm::WlShm,
        wl_surface::WlSurface,
    },
};
use wayland_protocols::wp::viewporter::client::wp_viewport::WpViewport;

use super::{
    Desktop, Mapping, Window, WindowLife,
    application::WindowFactory,
    buffer::{Buffer, PixelOrder},
    clipboard::Offer,
    set_surface_size,
};
use solor::{
    Instant,
    layout::{Origin, Size},
    platform::{
        DragSourceWindowPolicy, PlatformDragSession, PlatformWindow, SystemDragEnd,
        SystemDragEvent, SystemDragId, SystemDragOptions, WindowBackground, WindowHandle,
        WindowHandler,
    },
    px,
    raster::{Clip, Damage, DeviceSize, RasterFrame, RasterScale, Rgba8},
};

pub(super) const INTERNAL_DRAG_MIME_PREFIX: &str = "application/x-solor-drag;";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct DragSourceData {
    pub(super) id: SystemDragId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SourceEndEvent {
    DndFinished,
    Cancelled,
}

pub(super) fn internal_drag_mime(pid: u32, id: SystemDragId) -> String {
    format!("{INTERNAL_DRAG_MIME_PREFIX}pid={pid};id={}", id.as_u64())
}

pub(super) fn parse_internal_drag_mime(mime: &str) -> Option<(u32, SystemDragId)> {
    let rest = mime.strip_prefix(INTERNAL_DRAG_MIME_PREFIX)?;
    let (pid_part, id_part) = rest.split_once(';')?;
    let pid = pid_part.strip_prefix("pid=")?.parse::<u32>().ok()?;
    let raw_id = id_part.strip_prefix("id=")?.parse::<u64>().ok()?;
    Some((pid, SystemDragId::new(raw_id)))
}

pub(super) fn hotspot_attach_delta(
    committed: Option<(i32, i32)>,
    desired: (i32, i32),
) -> (i32, i32) {
    match committed {
        None => (-desired.0, -desired.1),
        Some((old_x, old_y)) => (old_x - desired.0, old_y - desired.1),
    }
}

pub(super) fn resolve_drag_end(
    outcome: SourceEndEvent,
    dropped_target: Option<(WindowHandle, Origin)>,
    drop_performed: bool,
    drop_rejected: bool,
    last_target_accepted: bool,
    cancelled_by_app: bool,
) -> SystemDragEnd {
    if cancelled_by_app {
        return SystemDragEnd::Cancelled;
    }
    if let Some((target, position)) = dropped_target {
        return SystemDragEnd::Dropped { target, position };
    }
    if drop_rejected {
        return SystemDragEnd::Unaccepted;
    }
    match outcome {
        SourceEndEvent::DndFinished => SystemDragEnd::Unaccepted,
        SourceEndEvent::Cancelled => {
            if drop_performed || last_target_accepted {
                SystemDragEnd::Cancelled
            } else {
                SystemDragEnd::Unaccepted
            }
        }
    }
}

pub(super) struct WaylandDragSession {
    id: SystemDragId,
    active: Cell<bool>,
    icon_size: Cell<Size>,
    icon_hotspot: Cell<Origin>,
    icon_visible: Cell<bool>,
    icon_dirty: Cell<bool>,
    cancel_requested: Cell<bool>,
    revisit: Rc<Cell<bool>>,
}

impl WaylandDragSession {
    pub(super) fn new(
        id: SystemDragId,
        options: SystemDragOptions,
        revisit: Rc<Cell<bool>>,
    ) -> Rc<Self> {
        let icon_size = options.icon_size.unwrap_or(Size {
            width: px(160.0),
            height: px(48.0),
        });
        Rc::new(Self {
            id,
            active: Cell::new(true),
            icon_size: Cell::new(icon_size),
            icon_hotspot: Cell::new(options.icon_hotspot),
            icon_visible: Cell::new(true),
            icon_dirty: Cell::new(true),
            cancel_requested: Cell::new(false),
            revisit,
        })
    }

    pub(super) fn deactivate(&self) {
        self.active.set(false);
    }

    pub(super) fn handle(self: &Rc<Self>) -> solor::platform::SystemDragSession {
        let weak: Weak<dyn PlatformDragSession> =
            Rc::downgrade(self) as Weak<dyn PlatformDragSession>;
        solor::platform::SystemDragSession::new(self.id, weak)
    }
}

impl PlatformDragSession for WaylandDragSession {
    fn id(&self) -> SystemDragId {
        self.id
    }

    fn is_active(&self) -> bool {
        self.active.get()
    }

    fn update_icon(&self, size: Size, hotspot: Origin) -> std::io::Result<()> {
        if !self.active.get() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "drag session ended",
            ));
        }
        if self.icon_size.get() != size || self.icon_hotspot.get() != hotspot {
            self.icon_size.set(size);
            self.icon_hotspot.set(hotspot);
            self.icon_dirty.set(true);
            self.revisit.set(true);
        }
        Ok(())
    }

    fn set_icon_visible(&self, visible: bool) -> std::io::Result<()> {
        if !self.active.get() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "drag session ended",
            ));
        }
        if self.icon_visible.replace(visible) != visible {
            self.icon_dirty.set(true);
            self.revisit.set(true);
        }
        Ok(())
    }

    fn request_icon_redraw(&self) {
        if self.active.get() {
            self.icon_dirty.set(true);
            self.revisit.set(true);
        }
    }

    fn cancel(&self) {
        if self.active.get() && !self.cancel_requested.replace(true) {
            self.revisit.set(true);
        }
    }
}

pub(super) struct DragIconSurface {
    pub(super) surface: WlSurface,
    viewport: Option<WpViewport>,
    pub(super) slots: [Option<Buffer>; 2],
    next_slot: usize,
    pixel_order: PixelOrder,
    shm: WlShm,
    view: Box<dyn WindowHandler<Rgba8>>,
    scale_120: u32,
    pixel_budget: Option<u64>,
    committed_size: Option<Size>,
    committed_visible: Option<bool>,
    committed_hotspot: Option<(i32, i32)>,
    full_damage: bool,
}

impl DragIconSurface {
    fn new(
        factory: &WindowFactory,
        pixel_order: PixelOrder,
        scale_120: u32,
        view: Box<dyn WindowHandler<Rgba8>>,
    ) -> Self {
        let qh = &factory.qh;
        let surface = factory.compositor.create_surface(qh, ());
        let empty = factory.compositor.create_region(qh, ());
        surface.set_input_region(Some(&empty));
        empty.destroy();
        let viewport = factory
            .viewporter
            .as_ref()
            .map(|vp| vp.get_viewport(&surface, qh, ()));
        Self {
            surface,
            viewport,
            slots: [None, None],
            next_slot: 0,
            pixel_order,
            shm: factory.shm.clone(),
            pixel_budget: factory.shell_cpu_pixel_budget,
            view,
            scale_120,
            committed_size: None,
            committed_visible: None,
            committed_hotspot: None,
            full_damage: true,
        }
    }

    fn present(
        &mut self,
        session: &WaylandDragSession,
        qh: &QueueHandle<Desktop>,
    ) -> Result<Option<Instant>> {
        let target = if session.icon_visible.get() {
            super::budgeted_buffer_size(self.scale_120, session.icon_size.get(), self.pixel_budget)
                .ok()
                .flatten()
        } else {
            None
        };
        let visible = target.is_some();
        if !visible && self.committed_visible == Some(false) {
            session.icon_dirty.set(false);
            return Ok(None);
        }
        let logical_size = if visible {
            session.icon_size.get()
        } else {
            Size {
                width: px(1.0),
                height: px(1.0),
            }
        };
        let desired_hotspot = if visible {
            let hotspot = session.icon_hotspot.get();
            (
                hotspot.x.get().round() as i32,
                hotspot.y.get().round() as i32,
            )
        } else {
            (0, 0)
        };

        let now = Instant::now();
        let due = visible
            && self
                .view
                .next_redraw()
                .is_some_and(|deadline| deadline <= now);
        if !session.icon_dirty.get()
            && !due
            && self.committed_size == Some(logical_size)
            && self.committed_visible == Some(visible)
            && self.committed_hotspot == Some(desired_hotspot)
        {
            return Ok(visible.then(|| self.view.next_redraw()).flatten());
        }

        let Some(index) = [self.next_slot, 1 - self.next_slot]
            .into_iter()
            .find(|&i| self.slots[i].as_ref().is_none_or(|slot| !slot.busy))
        else {
            return Ok(None);
        };

        let scale = RasterScale(f64::from(self.scale_120) / 120.0);
        let hotspot_changed = self.committed_hotspot != Some(desired_hotspot);
        let size_changed = self.committed_size != Some(logical_size);
        let visible_changed = self.committed_visible != Some(visible);

        if let Some(target_size) = target {
            let mut frame = self.view.frame(logical_size, scale)?;
            frame.validate(target_size)?;
            if self.full_damage || size_changed || visible_changed {
                frame.damage = Damage::from_rect(Clip::canvas(target_size));
            }
            if frame.damage.is_empty() && !hotspot_changed {
                session.icon_dirty.set(false);
                self.view.frame_submitted()?;
                return Ok(self.view.next_redraw());
            }
            upload_drag_icon_frame(
                &self.surface,
                self.viewport.as_ref(),
                &mut self.slots,
                &mut self.next_slot,
                self.pixel_order,
                &self.shm,
                self.scale_120,
                self.committed_hotspot,
                index,
                target_size,
                logical_size,
                desired_hotspot,
                &frame,
                qh,
            )?;
            self.view.frame_submitted()?;
        } else {
            let blank = [0u8; 4];
            let target_size = DeviceSize {
                width: 1,
                height: 1,
            };
            let frame = RasterFrame {
                size: target_size,
                rgba: &blank,
                damage: Damage::from_rect(Clip::canvas(target_size)),
                request_callback: false,
            };
            upload_drag_icon_frame(
                &self.surface,
                self.viewport.as_ref(),
                &mut self.slots,
                &mut self.next_slot,
                self.pixel_order,
                &self.shm,
                120,
                self.committed_hotspot,
                index,
                target_size,
                logical_size,
                desired_hotspot,
                &frame,
                qh,
            )?;
        }

        self.committed_size = Some(logical_size);
        self.committed_visible = Some(visible);
        self.committed_hotspot = Some(desired_hotspot);
        self.full_damage = false;
        session.icon_dirty.set(false);
        Ok(visible.then(|| self.view.next_redraw()).flatten())
    }
}

#[allow(clippy::too_many_arguments)]
fn upload_drag_icon_frame(
    surface: &WlSurface,
    viewport: Option<&WpViewport>,
    slots: &mut [Option<Buffer>; 2],
    next_slot: &mut usize,
    pixel_order: PixelOrder,
    shm: &WlShm,
    scale_120: u32,
    committed_hotspot: Option<(i32, i32)>,
    index: usize,
    device_size: DeviceSize,
    logical_size: Size,
    desired_hotspot: (i32, i32),
    frame: &RasterFrame<'_>,
    qh: &QueueHandle<Desktop>,
) -> Result<()> {
    for entry in slots.iter_mut() {
        let Some(slot) = entry else { continue };
        if slot.size == device_size {
            for &area in frame.damage.rects() {
                slot.invalidate(area);
            }
        } else if !slot.busy {
            *entry = None;
        }
    }
    let reuse = slots[index]
        .as_ref()
        .is_some_and(|slot| slot.size == device_size);
    if !reuse {
        slots[index] = Some(Buffer::new(
            device_size,
            (surface.id(), index),
            pixel_order,
            WindowBackground::Transparent,
            shm,
            qh,
        )?);
    }
    let slot = slots[index]
        .as_mut()
        .expect("initialized drag icon shm slot");
    slot.upload(frame)?;
    set_surface_size(viewport, surface, logical_size, scale_120);
    let (dx, dy) = hotspot_attach_delta(committed_hotspot, desired_hotspot);
    if surface.version() >= 5 {
        surface.attach(Some(&slot.handle), 0, 0);
        if dx != 0 || dy != 0 {
            surface.offset(dx, dy);
        }
    } else {
        surface.attach(Some(&slot.handle), dx, dy);
    }
    for &area in frame.damage.rects() {
        surface.damage_buffer(
            area.left as i32,
            area.top as i32,
            (area.right - area.left) as i32,
            (area.bottom - area.top) as i32,
        );
    }
    surface.commit();
    slot.busy = true;
    *next_slot = 1 - index;
    Ok(())
}

impl Drop for DragIconSurface {
    fn drop(&mut self) {
        if let Some(viewport) = self.viewport.take() {
            viewport.destroy();
        }
        self.slots = [None, None];
        self.surface.destroy();
    }
}

pub(super) struct PendingSystemDrag {
    pub(super) id: SystemDragId,
    pub(super) source: WindowHandle,
    pub(super) options: SystemDragOptions,
    pub(super) icon: Option<Box<dyn WindowHandler<Rgba8>>>,
    pub(super) session: Rc<WaylandDragSession>,
    pub(super) on_end: Box<dyn FnOnce(SystemDragEnd)>,
}

pub(super) struct ActiveNativeDrag {
    pub(super) id: SystemDragId,
    pub(super) mime: String,
    pub(super) source_handle: WindowHandle,
    pub(super) hidden_source: Option<ObjectId>,
    data_source: WlDataSource,
    pub(super) icon: Option<DragIconSurface>,
    pub(super) session: Rc<WaylandDragSession>,
    pub(super) last_target_accepted: bool,
    pub(super) left_accepted_in_dispatch: bool,
    pub(super) drop_performed: bool,
    pub(super) drop_rejected: bool,
    pub(super) dropped_target: Option<(WindowHandle, Origin)>,
    on_end: Option<Box<dyn FnOnce(SystemDragEnd)>>,
}

impl Drop for ActiveNativeDrag {
    fn drop(&mut self) {
        self.data_source.destroy();
        self.icon.take();
    }
}

pub(super) struct NativeDragEnter {
    pub(super) seat: u32,
    pub(super) offer: Offer,
    pub(super) serial: u32,
    pub(super) surface: ObjectId,
    pub(super) x: f64,
    pub(super) y: f64,
    pub(super) mime: String,
    pub(super) drag_id: SystemDragId,
}

pub(super) struct IncomingNativeDrag {
    pub(super) drag_id: SystemDragId,
    pub(super) mime: String,
    pub(super) offer: Offer,
    pub(super) serial: u32,
    pub(super) surface: ObjectId,
    pub(super) position: Origin,
    /// Application-level acceptance reported by `set_system_drag_handler`.
    pub(super) accepted: bool,
    /// Wayland wire-level acceptance sent on `wl_data_offer`. Kept active across all
    /// available in-process windows so compositors distinguish pointer release (`Drop`)
    /// from `Escape` cancellation (`Cancelled` without `Drop`), matching Chromium Ozone/Wayland.
    pub(super) wire_accepted: bool,
}

impl Desktop {
    pub(super) fn begin_native_drag(
        &mut self,
        pending: PendingSystemDrag,
        factory: &WindowFactory,
        connection: &Connection,
        qh: &QueueHandle<Desktop>,
    ) {
        if self.native_drag.is_some() {
            pending.session.deactivate();
            (pending.on_end)(SystemDragEnd::Cancelled);
            return;
        }
        let Some(clipboard) = &self.clipboard else {
            pending.session.deactivate();
            (pending.on_end)(SystemDragEnd::Cancelled);
            return;
        };
        let Some((source_surface_id, source_scale, source_pixel_order)) = self
            .windows
            .iter()
            .find(|(_, w)| w.life.handle() == pending.source && w.life.is_open())
            .map(|(id, w)| (id.clone(), w.scale_120, w.pixel_order))
        else {
            pending.session.deactivate();
            (pending.on_end)(SystemDragEnd::Cancelled);
            return;
        };

        let Some((seat_name, serial)) = self
            .seats
            .iter()
            .find(|s| s.has_focus(&source_surface_id))
            .and_then(|s| Some((s.name(), s.primary_press_serial()?)))
        else {
            pending.session.deactivate();
            (pending.on_end)(SystemDragEnd::Cancelled);
            return;
        };

        let Some(device) = clipboard.seat_device(seat_name) else {
            pending.session.deactivate();
            (pending.on_end)(SystemDragEnd::Cancelled);
            return;
        };

        let pid = std::process::id();
        let mime = internal_drag_mime(pid, pending.id);
        let data_source = clipboard.create_drag_source(DragSourceData { id: pending.id });
        data_source.offer(mime.clone());
        if data_source.version() >= 3 {
            data_source.set_actions(DndAction::Move);
        }

        let mut icon = pending
            .icon
            .map(|view| DragIconSurface::new(factory, source_pixel_order, source_scale, view));
        if let Some(icon_surface) = icon.as_mut()
            && let Err(error) = icon_surface.present(&pending.session, qh)
        {
            log::warn!("initial drag icon frame failed: {error:#}");
            data_source.destroy();
            drop(icon);
            pending.session.deactivate();
            (pending.on_end)(SystemDragEnd::Cancelled);
            return;
        }

        let source_window = self
            .windows
            .get_mut(&source_surface_id)
            .expect("verified open source window");
        device.start_drag(
            Some(&data_source),
            &source_window.surface,
            icon.as_ref().map(|i| &i.surface),
            serial,
        );

        let hidden_source =
            if pending.options.source_window == DragSourceWindowPolicy::HideWhileNative {
                hide_source_window_for_drag(
                    source_window,
                    &mut self.seats,
                    &source_surface_id,
                    connection,
                    qh,
                );
                Some(source_surface_id)
            } else {
                None
            };

        self.native_drag = Some(ActiveNativeDrag {
            id: pending.id,
            mime,
            source_handle: pending.source,
            hidden_source,
            data_source,
            icon,
            session: pending.session,
            last_target_accepted: false,
            left_accepted_in_dispatch: false,
            drop_performed: false,
            drop_rejected: false,
            dropped_target: None,
            on_end: Some(pending.on_end),
        });
    }

    pub(super) fn sync_native_drag(
        &mut self,
        waker: &std::task::Waker,
        qh: &QueueHandle<Desktop>,
    ) -> Result<Option<Instant>> {
        if let Some(active) = &mut self.native_drag {
            active.left_accepted_in_dispatch = false;
        }
        if self
            .native_drag
            .as_ref()
            .is_some_and(|drag| drag.session.cancel_requested.get())
            && let Some(active) = &self.native_drag
        {
            let id = active.id;
            self.finish_native_drag(id, SourceEndEvent::Cancelled, true);
            return Ok(None);
        }

        let Some(active) = &mut self.native_drag else {
            return Ok(None);
        };
        let Some(icon) = &mut active.icon else {
            return Ok(None);
        };
        if let Err(error) = icon.view.poll_tasks(waker) {
            log::warn!("drag icon poll_tasks failed: {error:#}");
        }
        match icon.present(&active.session, qh) {
            Ok(deadline) => Ok(deadline),
            Err(error) => {
                log::warn!("drag icon present failed: {error:#}");
                Ok(None)
            }
        }
    }

    pub(super) fn matches_active_native_drag(&self, mime: Option<&str>) -> Option<SystemDragId> {
        let mime = mime?;
        let active = self.native_drag.as_ref()?;
        let (pid, id) = parse_internal_drag_mime(mime)?;
        (pid == std::process::id() && id == active.id).then_some(id)
    }

    pub(super) fn handle_native_drag_enter(&mut self, enter: NativeDragEnter) {
        let NativeDragEnter {
            seat,
            offer,
            serial,
            surface,
            x,
            y,
            mime,
            drag_id,
        } = enter;
        self.handle_native_drag_leave(seat);
        let position = Origin {
            x: px(x as f32),
            y: px(y as f32),
        };
        let source = self.native_drag.as_ref().map_or_else(
            || WindowHandle::new(std::rc::Weak::<WindowLife>::new()),
            |d| d.source_handle.clone(),
        );
        let available_window = self
            .windows
            .get(&surface)
            .filter(|w| target_window_available(w));
        let wire_accepted = available_window.is_some();
        let accepted = available_window.is_some_and(|w| {
            w.life
                .dispatch_system_drag(SystemDragEvent::Enter {
                    id: drag_id,
                    source,
                    position,
                })
                .accept
        });
        apply_offer_acceptance(&offer, serial, &mime, wire_accepted);
        if let Some(active) = &mut self.native_drag
            && active.id == drag_id
        {
            active.last_target_accepted = wire_accepted;
            active.left_accepted_in_dispatch = false;
        }
        self.incoming_native_drag.insert(
            seat,
            IncomingNativeDrag {
                drag_id,
                mime,
                offer,
                serial,
                surface,
                position,
                accepted,
                wire_accepted,
            },
        );
    }

    pub(super) fn handle_native_drag_motion(&mut self, seat: u32, x: f64, y: f64) {
        let Some(mut incoming) = self.incoming_native_drag.remove(&seat) else {
            return;
        };
        incoming.position = Origin {
            x: px(x as f32),
            y: px(y as f32),
        };
        let source = self.native_drag.as_ref().map_or_else(
            || WindowHandle::new(std::rc::Weak::<WindowLife>::new()),
            |d| d.source_handle.clone(),
        );
        let available_window = self
            .windows
            .get(&incoming.surface)
            .filter(|w| target_window_available(w));
        let wire_accepted = available_window.is_some();
        let accepted = available_window.is_some_and(|w| {
            w.life
                .dispatch_system_drag(SystemDragEvent::Move {
                    id: incoming.drag_id,
                    source,
                    position: incoming.position,
                })
                .accept
        });
        incoming.accepted = accepted;
        if wire_accepted != incoming.wire_accepted {
            apply_offer_acceptance(
                &incoming.offer,
                incoming.serial,
                &incoming.mime,
                wire_accepted,
            );
            incoming.wire_accepted = wire_accepted;
        }
        if let Some(active) = &mut self.native_drag
            && active.id == incoming.drag_id
        {
            active.last_target_accepted = wire_accepted;
            if wire_accepted {
                active.left_accepted_in_dispatch = false;
            }
        }
        self.incoming_native_drag.insert(seat, incoming);
    }

    pub(super) fn handle_native_drag_leave(&mut self, seat: u32) {
        let Some(incoming) = self.incoming_native_drag.remove(&seat) else {
            return;
        };
        if let Some(active) = &mut self.native_drag
            && active.id == incoming.drag_id
        {
            if incoming.wire_accepted || active.last_target_accepted {
                active.left_accepted_in_dispatch = true;
            }
            active.last_target_accepted = false;
        }
        let source = self.native_drag.as_ref().map_or_else(
            || WindowHandle::new(std::rc::Weak::<WindowLife>::new()),
            |d| d.source_handle.clone(),
        );
        if let Some(window) = self
            .windows
            .get(&incoming.surface)
            .filter(|w| target_window_available(w))
        {
            let _ = window.life.dispatch_system_drag(SystemDragEvent::Leave {
                id: incoming.drag_id,
                source,
            });
        }
    }

    pub(super) fn handle_native_drag_drop(&mut self, seat: u32) {
        let Some(incoming) = self.incoming_native_drag.remove(&seat) else {
            return;
        };
        let Some(source) = self.native_drag.as_ref().map(|d| d.source_handle.clone()) else {
            return;
        };
        let target_info = self
            .windows
            .get(&incoming.surface)
            .filter(|w| target_window_available(w))
            .map(|w| w.life.clone());

        if !incoming.accepted {
            if let Some(life) = target_info {
                let _ = life.dispatch_system_drag(SystemDragEvent::Leave {
                    id: incoming.drag_id,
                    source,
                });
            }
            if let Some(active) = &mut self.native_drag
                && active.id == incoming.drag_id
            {
                active.drop_rejected = true;
                active.last_target_accepted = false;
                active.left_accepted_in_dispatch = false;
            }
            if incoming.wire_accepted && incoming.offer.0.version() >= 3 {
                incoming.offer.0.finish();
            }
            return;
        }

        let handled = target_info.as_ref().is_some_and(|life| {
            life.dispatch_system_drag(SystemDragEvent::Drop {
                id: incoming.drag_id,
                source,
                position: incoming.position,
            })
            .accept
        });

        if handled && let Some(life) = target_info {
            if let Some(active) = &mut self.native_drag
                && active.id == incoming.drag_id
            {
                active.drop_performed = true;
                active.dropped_target = Some((life.handle(), incoming.position));
            }
            if incoming.wire_accepted && incoming.offer.0.version() >= 3 {
                incoming.offer.0.finish();
            }
        } else {
            if let Some(active) = &mut self.native_drag
                && active.id == incoming.drag_id
            {
                active.drop_rejected = true;
                active.last_target_accepted = false;
                active.left_accepted_in_dispatch = false;
            }
            if incoming.wire_accepted && incoming.offer.0.version() >= 3 {
                incoming.offer.0.finish();
            }
        }
    }

    pub(super) fn finish_native_drag(
        &mut self,
        id: SystemDragId,
        outcome: SourceEndEvent,
        cancelled_by_app: bool,
    ) {
        let Some(mut active) = self.native_drag.take() else {
            return;
        };
        if active.id != id {
            self.native_drag = Some(active);
            return;
        }

        // Flush Leave on any target still holding an un-dropped incoming offer for this drag.
        let active_seats: Vec<u32> = self
            .incoming_native_drag
            .iter()
            .filter_map(|(&seat, inc)| (inc.drag_id == id).then_some(seat))
            .collect();
        for seat in active_seats {
            if let Some(inc) = self.incoming_native_drag.remove(&seat)
                && let Some(window) = self
                    .windows
                    .get(&inc.surface)
                    .filter(|w| target_window_available(w))
            {
                let _ = window.life.dispatch_system_drag(SystemDragEvent::Leave {
                    id,
                    source: active.source_handle.clone(),
                });
            }
        }

        active.session.deactivate();
        active.session.revisit.set(true);
        let _ = active.hidden_source.take();

        let end = resolve_drag_end(
            outcome,
            active.dropped_target.take(),
            active.drop_performed,
            active.drop_rejected,
            active.last_target_accepted || active.left_accepted_in_dispatch,
            cancelled_by_app,
        );
        let on_end = active.on_end.take();
        drop(active);

        if let Some(cb) = on_end {
            cb(end);
        }
    }

    pub(super) fn cleanup_incoming_drag_for_seat(&mut self, seat: u32) {
        self.handle_native_drag_leave(seat);
    }

    pub(super) fn cleanup_incoming_drag_for_window(&mut self, surface: &ObjectId) {
        self.incoming_native_drag
            .retain(|_, inc| &inc.surface != surface);
    }
}

fn apply_offer_acceptance(offer: &Offer, serial: u32, mime: &str, accepted: bool) {
    if offer.0.version() >= 3 {
        let action = if accepted {
            DndAction::Move
        } else {
            DndAction::empty()
        };
        offer.0.set_actions(action, action);
    }
    offer.0.accept(serial, accepted.then(|| mime.to_owned()));
}

fn target_window_available(window: &Window) -> bool {
    window.failure.is_none()
        && window.life.is_open()
        && !window.life.blocked()
        && window.mapping == Mapping::Mapped
}

fn hide_source_window_for_drag(
    window: &mut Window,
    seats: &mut [super::pointer::Seat],
    surface_id: &ObjectId,
    connection: &Connection,
    qh: &QueueHandle<Desktop>,
) {
    if window.mapping == Mapping::Mapped
        && let Some(parent) = &window.popup_parent
    {
        parent.unmap();
    }
    window.set_visible(false, connection, qh);
    super::pointer::cancel_focus(seats, surface_id, window);
}

impl Dispatch<WlDataSource, DragSourceData> for Desktop {
    fn event(
        state: &mut Self,
        _source: &WlDataSource,
        event: wl_data_source::Event,
        data: &DragSourceData,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_source::Event::Target { mime_type } => {
                if let Some(active) = &mut state.native_drag
                    && active.id == data.id
                {
                    let accepted = mime_type.as_deref() == Some(active.mime.as_str());
                    if !accepted && active.last_target_accepted {
                        active.left_accepted_in_dispatch = true;
                    }
                    active.last_target_accepted = accepted;
                }
            }
            wl_data_source::Event::DndDropPerformed => {
                if let Some(active) = &mut state.native_drag
                    && active.id == data.id
                {
                    active.drop_performed = true;
                }
            }
            wl_data_source::Event::DndFinished => {
                state.finish_native_drag(data.id, SourceEndEvent::DndFinished, false);
            }
            wl_data_source::Event::Cancelled => {
                state.finish_native_drag(data.id, SourceEndEvent::Cancelled, false);
            }
            wl_data_source::Event::Send { fd, .. } => {
                drop(fd);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/drag.rs"]
mod tests;
