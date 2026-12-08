use super::Desktop;
use anyhow::{Context as _, Result};
use solor::clipboard::{
    ClipboardRead, ClipboardText, ClipboardWrite, PlatformClipboard, STYLED_TEXT_MIME,
    StyledClipboardRead,
};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    os::fd::AsFd,
    rc::{Rc, Weak},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle,
    backend::ObjectId,
    delegate_noop, event_created_child,
    globals::GlobalList,
    protocol::{
        wl_data_device::{self, WlDataDevice},
        wl_data_device_manager::WlDataDeviceManager,
        wl_data_offer::{self, WlDataOffer},
        wl_data_source::{self, WlDataSource},
        wl_seat::WlSeat,
    },
};

mod file_drop;
pub(super) use file_drop::{Drag, PendingDrop};
mod transfers;
use transfers::Transfers;

const MIME: [&str; 3] = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain"];

#[derive(Default)]
struct OfferFormats {
    text: Mutex<Option<(usize, String)>>,
    styled: AtomicBool,
    files: AtomicBool,
    copy: AtomicBool,
    internal_drag: Mutex<Option<String>>,
}

impl OfferFormats {
    fn offer(&self, mime: String) {
        if mime.starts_with(super::drag::INTERNAL_DRAG_MIME_PREFIX) {
            *self.internal_drag.lock().expect("clipboard offer lock") = Some(mime);
            return;
        }
        if mime == STYLED_TEXT_MIME {
            self.styled.store(true, Ordering::Relaxed);
            return;
        }
        if mime == file_drop::MIME {
            self.files.store(true, Ordering::Relaxed);
            return;
        }
        let rank = if let Some((base, params)) = mime.split_once(';') {
            let Some((key, value)) = params.split_once('=') else {
                return;
            };
            if !base.trim().eq_ignore_ascii_case("text/plain")
                || !key.trim().eq_ignore_ascii_case("charset")
                || !value.trim().trim_matches('"').eq_ignore_ascii_case("utf-8")
            {
                return;
            }
            0
        } else if mime == "UTF8_STRING" {
            1
        } else if mime.eq_ignore_ascii_case("text/plain") {
            2
        } else {
            return;
        };
        let mut best = self.text.lock().expect("clipboard offer lock");
        if best.as_ref().is_none_or(|(prior, _)| rank < *prior) {
            *best = Some((rank, mime));
        }
    }
}

struct Seat {
    device: WlDataDevice,
    selection: Option<Offer>,
    source: RefCell<Option<Source>>,
    focus: Option<(ObjectId, Rc<()>)>,
    serial: Option<u32>,
}

impl Drop for Seat {
    fn drop(&mut self) {
        if self.device.version() >= 2 {
            self.device.release();
        }
    }
}

struct Source(WlDataSource);

impl Drop for Source {
    fn drop(&mut self) {
        self.0.destroy();
    }
}

pub(super) struct Offer(pub(super) WlDataOffer);
impl Drop for Offer {
    fn drop(&mut self) {
        self.0.destroy();
    }
}

pub(super) struct Clipboard {
    manager: WlDataDeviceManager,
    queue: QueueHandle<Desktop>,
    seats: RefCell<HashMap<u32, Seat>>,
    active: Cell<Option<u32>>,
    pub(super) transfers: RefCell<Transfers>,
}

impl Clipboard {
    pub(super) fn bind(globals: &GlobalList, queue: &QueueHandle<Desktop>) -> Option<Rc<Self>> {
        Some(Rc::new(Self {
            manager: globals.bind(queue, 1..=3, ()).ok()?,
            queue: queue.clone(),
            seats: RefCell::default(),
            active: Default::default(),
            transfers: RefCell::default(),
        }))
    }
    pub(super) fn add_seat(&self, name: u32, seat: &WlSeat) {
        let device = self.manager.get_data_device(seat, &self.queue, name);
        self.seats.borrow_mut().insert(
            name,
            Seat {
                device,
                selection: None,
                source: RefCell::default(),
                focus: None,
                serial: None,
            },
        );
    }
    pub(super) fn remove_seat(&self, name: u32) {
        self.seats.borrow_mut().remove(&name);
    }
    pub(super) fn focus(&self, name: u32, surface: Option<ObjectId>) {
        if let Some(seat) = self.seats.borrow_mut().get_mut(&name) {
            seat.focus = surface.map(|id| (id, Rc::new(())));
            seat.serial = None;
            if seat.focus.is_some() {
                self.active.set(Some(name));
            } else {
                seat.selection = None;
            }
        }
    }
    pub(super) fn input(&self, name: u32, surface: &ObjectId, serial: u32) {
        if let Some(seat) = self.seats.borrow_mut().get_mut(&name)
            && seat.focus.as_ref().is_some_and(|(id, _)| id == surface)
        {
            self.active.set(Some(name));
            seat.serial = Some(serial);
        }
    }
    pub(super) fn window(self: &Rc<Self>, id: ObjectId) -> Rc<dyn PlatformClipboard> {
        Rc::new(WindowClipboard(Rc::downgrade(self), id))
    }
    pub(super) fn seat_device(&self, name: u32) -> Option<WlDataDevice> {
        self.seats
            .borrow()
            .get(&name)
            .map(|seat| seat.device.clone())
    }
    pub(super) fn create_drag_source(&self, data: super::drag::DragSourceData) -> WlDataSource {
        self.manager.create_data_source(&self.queue, data)
    }
}

struct WindowClipboard(Weak<Clipboard>, ObjectId);
impl WindowClipboard {
    fn with_seat<T>(&self, f: impl FnOnce(&Clipboard, &Seat) -> Result<T>) -> Result<T> {
        let hub = self.0.upgrade().context("clipboard closed")?;
        let seats = hub.seats.borrow();
        let focused = |s: &&Seat| s.focus.as_ref().is_some_and(|(id, _)| id == &self.1);
        let seat = hub
            .active
            .get()
            .and_then(|name| seats.get(&name))
            .filter(focused)
            .or_else(|| seats.values().find(focused))
            .context("clipboard requires keyboard focus")?;
        f(&hub, seat)
    }
}

struct SelectionData {
    plain: Arc<str>,
    styled: Option<Arc<str>>,
}

impl WindowClipboard {
    fn offer(&self, data: SelectionData) -> Result<()> {
        self.with_seat(|hub, seat| {
            let serial = seat
                .serial
                .context("clipboard write requires an input serial")?;
            let styled = data.styled.is_some();
            let source = hub.manager.create_data_source(&hub.queue, data);
            if styled {
                source.offer(STYLED_TEXT_MIME.to_owned());
            }
            for mime in MIME {
                source.offer(mime.to_owned());
            }
            seat.device.set_selection(Some(&source), serial);
            seat.source.replace(Some(Source(source)));
            Ok(())
        })
    }
    fn receive(
        &self,
        prefer_styled: bool,
        max_bytes: Option<usize>,
    ) -> Result<(bool, ClipboardRead)> {
        self.with_seat(|hub, seat| -> Result<(bool, ClipboardRead)> {
            let Some((offer, mime)) = seat.selection.as_ref().and_then(|offer| {
                let formats = offer.0.data::<OfferFormats>()?;
                if prefer_styled && formats.styled.load(Ordering::Relaxed) {
                    return Some((&offer.0, STYLED_TEXT_MIME.to_owned()));
                }
                let format = formats.text.lock().expect("clipboard offer lock");
                Some((&offer.0, format.as_ref()?.1.clone()))
            }) else {
                return Ok((false, Box::pin(async { Ok(None) })));
            };
            let focus = Rc::downgrade(&seat.focus.as_ref().unwrap().1);
            let (write, result) = hub
                .transfers
                .borrow_mut()
                .read(Some(focus.clone()), max_bytes)?;
            let styled = mime == STYLED_TEXT_MIME;
            offer.receive(mime, write.as_fd());
            Ok((
                styled,
                Box::pin(async move {
                    let text = result.await;
                    if focus.strong_count() == 0 {
                        return Ok(None);
                    }
                    Ok(Some(text.context("clipboard transfer cancelled")??))
                }),
            ))
        })
    }
}

impl PlatformClipboard for WindowClipboard {
    fn write_text(&self, text: String) -> Result<()> {
        self.offer(SelectionData {
            plain: text.into(),
            styled: None,
        })
    }
    fn write_styled(
        &self,
        text: solor::text::StyledText,
        limit: Option<usize>,
    ) -> Result<ClipboardWrite> {
        let styled = text.encode_clipboard()?;
        anyhow::ensure!(
            limit.is_none_or(|n| styled.len() <= n),
            "styled clipboard offer exceeds the byte limit"
        );
        self.offer(SelectionData {
            plain: text.text().into(),
            styled: Some(styled.into()),
        })?;
        Ok(Box::pin(std::future::ready(Ok(()))))
    }
    fn read_text(&self, max_bytes: Option<usize>) -> Result<ClipboardRead> {
        Ok(self.receive(false, max_bytes)?.1)
    }
    fn read_styled(&self, limit: Option<usize>) -> Result<StyledClipboardRead> {
        let (styled, read) = self.receive(true, limit)?;
        Ok(Box::pin(async move {
            read.await?
                .map(|s| {
                    if styled {
                        solor::text::StyledText::decode_clipboard(&s).map(ClipboardText::Styled)
                    } else {
                        Ok(ClipboardText::Plain(s))
                    }
                })
                .transpose()
        }))
    }
}

delegate_noop!(Desktop: ignore WlDataDeviceManager);
impl Dispatch<WlDataOffer, OfferFormats> for Desktop {
    fn event(
        _: &mut Self,
        _: &WlDataOffer,
        event: wl_data_offer::Event,
        formats: &OfferFormats,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_offer::Event::Offer { mime_type } => formats.offer(mime_type),
            wl_data_offer::Event::Action { dnd_action } => formats.copy.store(
                dnd_action == wayland_client::WEnum::Value(file_drop::COPY),
                Ordering::Relaxed,
            ),
            _ => {}
        }
    }
}
impl Dispatch<WlDataDevice, u32> for Desktop {
    fn event(
        state: &mut Self,
        _: &WlDataDevice,
        event: wl_data_device::Event,
        name: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(hub) = state.clipboard.clone() else {
            return;
        };
        match event {
            wl_data_device::Event::Selection { id } => {
                let offer = id.map(Offer);
                if let Some(s) = hub.seats.borrow_mut().get_mut(name) {
                    s.selection = offer;
                }
            }
            wl_data_device::Event::Enter {
                serial,
                surface,
                x,
                y,
                id,
            } => {
                let offer = id.map(Offer);
                state.file_drags.remove(name);
                state.handle_native_drag_leave(*name);
                if hub.seats.borrow().contains_key(name)
                    && let Some(offer) = offer
                {
                    let internal_mime = offer.0.data::<OfferFormats>().and_then(|formats| {
                        formats
                            .internal_drag
                            .lock()
                            .expect("clipboard offer lock")
                            .clone()
                    });
                    if let Some(drag_id) =
                        state.matches_active_native_drag(internal_mime.as_deref())
                        && let Some(mime) = internal_mime
                    {
                        state.handle_native_drag_enter(super::drag::NativeDragEnter {
                            seat: *name,
                            offer,
                            serial,
                            surface: surface.id(),
                            x,
                            y,
                            mime,
                            drag_id,
                        });
                        return;
                    }
                    let surface = surface.id();
                    let window = state.windows.get(&surface);
                    if let Some(drag) = Drag::enter(offer, serial, surface, x, y, window) {
                        state.file_drags.insert(*name, drag);
                    }
                }
            }
            wl_data_device::Event::Motion { x, y, .. } => {
                if state.incoming_native_drag.contains_key(name) {
                    state.handle_native_drag_motion(*name, x, y);
                } else if let Some(drag) = state.file_drags.get_mut(name) {
                    drag.motion(x, y, state.windows.get(&drag.surface));
                }
            }
            wl_data_device::Event::Leave => {
                state.handle_native_drag_leave(*name);
                state.file_drags.remove(name);
            }
            wl_data_device::Event::Drop => {
                if state.incoming_native_drag.contains_key(name) {
                    state.handle_native_drag_drop(*name);
                } else if let Some(drag) = state.file_drags.remove(name) {
                    let window = state.windows.get(&drag.surface);
                    match drag.receive(window, &hub) {
                        Ok(Some(pending)) => state.file_drops.push(pending),
                        Ok(None) => {}
                        Err(error) => log::warn!("file drop transfer failed: {error}"),
                    }
                }
            }
            _ => {}
        }
    }
    event_created_child!(Desktop, WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, OfferFormats::default())
    ]);
}
impl Dispatch<WlDataSource, SelectionData> for Desktop {
    fn event(
        state: &mut Self,
        source: &WlDataSource,
        event: wl_data_source::Event,
        data: &SelectionData,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_source::Event::Send { mime_type, fd } => {
                let text = if MIME.contains(&mime_type.as_str()) {
                    Some(&data.plain)
                } else if mime_type == STYLED_TEXT_MIME {
                    data.styled.as_ref()
                } else {
                    None
                };
                if let Some(text) = text
                    && let Some(hub) = &state.clipboard
                    && let Err(e) = hub.transfers.borrow_mut().write(fd, text.clone())
                {
                    log::warn!("clipboard transfer failed: {e}");
                }
            }
            wl_data_source::Event::Cancelled => {
                if let Some(hub) = &state.clipboard {
                    for seat in hub.seats.borrow().values() {
                        if seat
                            .source
                            .borrow()
                            .as_ref()
                            .is_some_and(|owned| &owned.0 == source)
                        {
                            seat.source.take();
                            break;
                        }
                    }
                }
            }
            _ => {}
        }
    }
}
