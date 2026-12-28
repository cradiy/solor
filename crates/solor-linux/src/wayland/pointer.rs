mod lock;
pub(super) use lock::PointerLocks;
mod touch;
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle, WEnum,
    backend::ObjectId,
    delegate_noop,
    globals::GlobalListContents,
    protocol::{wl_pointer, wl_registry, wl_seat},
};

use wayland_protocols::wp::{
    cursor_shape::v1::client::{
        wp_cursor_shape_device_v1::{Shape, WpCursorShapeDeviceV1},
        wp_cursor_shape_manager_v1::WpCursorShapeManagerV1,
    },
    pointer_gestures::zv1::client::{
        zwp_pointer_gesture_pinch_v1::{self, ZwpPointerGesturePinchV1},
        zwp_pointer_gestures_v1::ZwpPointerGesturesV1,
    },
};

use super::{Desktop, Window, keyboard::Keyboard};
use solor::{
    ResizeEdge,
    layout::Origin,
    platform::WindowEvent,
    pointer::{
        Modifiers, PinchPhase, PointerButton, PointerId, PointerInput, PointerKind, PointerSample,
        ScrollDelta,
    },
    px,
    style::Cursor,
};
fn sample(id: u32, x: f64, y: f64, modifiers: Modifiers) -> PointerSample {
    PointerSample {
        id: PointerId(id.into()),
        kind: PointerKind::Mouse,
        position: Origin {
            x: px(x as f32),
            y: px(y as f32),
        },
        modifiers,
    }
}

delegate_noop!(Desktop: ignore WpCursorShapeDeviceV1);
delegate_noop!(Desktop: ignore WpCursorShapeManagerV1);
delegate_noop!(Desktop: ignore ZwpPointerGesturesV1);

fn cursor_shapes(cursor: Cursor) -> Option<(Shape, cursor_icon::CursorIcon)> {
    macro_rules! shape {
        ($variant:ident) => {
            (Shape::$variant, cursor_icon::CursorIcon::$variant)
        };
    }
    Some(match cursor {
        Cursor::Auto | Cursor::Default => shape!(Default),
        Cursor::Pointer => shape!(Pointer),
        Cursor::ContextMenu => shape!(ContextMenu),
        Cursor::Help => shape!(Help),
        Cursor::Cell => shape!(Cell),
        Cursor::Text => shape!(Text),
        Cursor::VerticalText => shape!(VerticalText),
        Cursor::Crosshair => shape!(Crosshair),
        Cursor::Move => shape!(Move),
        Cursor::Grab => shape!(Grab),
        Cursor::Grabbing => shape!(Grabbing),
        Cursor::Alias => shape!(Alias),
        Cursor::Copy => shape!(Copy),
        Cursor::NoDrop => shape!(NoDrop),
        Cursor::NotAllowed => shape!(NotAllowed),
        Cursor::Wait => shape!(Wait),
        Cursor::Progress => shape!(Progress),
        Cursor::ColResize => shape!(ColResize),
        Cursor::RowResize => shape!(RowResize),
        Cursor::EwResize => shape!(EwResize),
        Cursor::NsResize => shape!(NsResize),
        Cursor::NeswResize => shape!(NeswResize),
        Cursor::NwseResize => shape!(NwseResize),
        Cursor::AllScroll => shape!(AllScroll),
        Cursor::ZoomIn => shape!(ZoomIn),
        Cursor::ZoomOut => shape!(ZoomOut),
        Cursor::Resize(edge) => match edge {
            ResizeEdge::Top => shape!(NResize),
            ResizeEdge::TopRight => shape!(NeResize),
            ResizeEdge::Right => shape!(EResize),
            ResizeEdge::BottomRight => shape!(SeResize),
            ResizeEdge::Bottom => shape!(SResize),
            ResizeEdge::BottomLeft => shape!(SwResize),
            ResizeEdge::Left => shape!(WResize),
            ResizeEdge::TopLeft => shape!(NwResize),
        },
        Cursor::None => return None,
    })
}

pub(super) struct Seat {
    pub(super) text_input: Option<super::text_input::SeatInput>,
    pub(super) keyboard: Option<Keyboard>,
    name: u32,
    touch: Option<touch::Touch>,
    pub(super) seat: wl_seat::WlSeat,
    pub(super) pointer: Option<wl_pointer::WlPointer>,
    pinch_gesture: Option<ZwpPointerGesturePinchV1>,
    pinch_scale: Option<f64>,
    position: Option<PointerSample>,
    focus: Option<ObjectId>,
    shape_device: Option<WpCursorShapeDeviceV1>,
    enter_serial: Option<u32>,
    button_presses: smallvec::SmallVec<[(PointerButton, u32); 2]>,
    lock: Option<lock::PointerLock>,
    applied_cursor: Option<(Cursor, u32)>,
    themed_cursor: Option<super::cursor::ThemedCursor>,
    scroll: Option<(PointerSample, ScrollDelta)>,
}

impl Drop for Seat {
    fn drop(&mut self) {
        self.release_pointer();
        self.touch.take();
        self.keyboard.take();
        self.text_input.take();
        if self.seat.version() >= 5 {
            self.seat.release();
        }
    }
}

impl Seat {
    pub(super) fn name(&self) -> u32 {
        self.name
    }

    pub(super) fn has_focus(&self, surface: &ObjectId) -> bool {
        self.focus.as_ref() == Some(surface)
    }

    pub(super) fn primary_press_serial(&self) -> Option<u32> {
        self.button_presses
            .iter()
            .rev()
            .find_map(|&(button, serial)| (button == PointerButton::Primary).then_some(serial))
    }

    fn modifiers(&self) -> Modifiers {
        self.keyboard
            .as_ref()
            .map_or(Modifiers::default(), |keyboard| keyboard.modifiers)
    }

    fn pointer_sample(&self) -> Option<PointerSample> {
        Some(PointerSample {
            modifiers: self.modifiers(),
            ..self.position?
        })
    }

    fn clear_focus(&mut self) {
        self.lock = None;
        self.focus = None;
        self.button_presses.clear();
        self.enter_serial = None;
        self.applied_cursor = None;
        self.position = None;
        self.scroll = None;
        self.pinch_scale = None;
    }

    fn release_pointer(&mut self) {
        if let Some(pinch) = self.pinch_gesture.take() {
            pinch.destroy();
        }
        if let Some(device) = self.shape_device.take() {
            device.destroy();
        }
        self.clear_focus();
        self.themed_cursor.take();
        if let Some(pointer) = self.pointer.take()
            && pointer.version() >= 3
        {
            pointer.release();
        }
    }
}

pub(super) fn cancel_focus(seats: &mut [Seat], id: &ObjectId, window: &mut Window) {
    let mut lost_keyboard = false;
    for seat in seats {
        if let Some(touch) = &mut seat.touch {
            touch.cancel_window(id, window);
        }
        if seat.focus.as_ref() == Some(id) {
            seat.clear_focus();
            window.event(WindowEvent::Pointer(PointerInput::Cancel(PointerId(
                seat.name.into(),
            ))));
        }
        if let Some(keyboard) = &mut seat.keyboard
            && keyboard.focus.as_ref() == Some(id)
        {
            lost_keyboard = true;
            keyboard.leave(id);
        }
    }
    if lost_keyboard {
        window.event(WindowEvent::KeyboardFocus(false));
    }
}

/// Clear UI captures and partial axis frames while retaining the seat's native focus.
pub(super) fn cancel_modal_gestures(seats: &mut [Seat], id: &ObjectId, window: &mut Window) {
    if window.life.take_pointer_cancel() {
        for seat in seats {
            if let Some(touch) = &mut seat.touch {
                touch.cancel_window(id, window);
            }
            if seat.focus.as_ref() != Some(id) {
                continue;
            }
            seat.scroll = None;
            seat.pinch_scale = None;
            window.event(WindowEvent::Pointer(PointerInput::Cancel(PointerId(
                seat.name.into(),
            ))));
        }
    }
}

impl Desktop {
    pub(super) fn sync_cursors(
        &mut self,
        compositor: &wayland_client::protocol::wl_compositor::WlCompositor,
        qh: &QueueHandle<Self>,
    ) {
        for seat in &mut self.seats {
            let (Some(pointer), Some(serial)) = (&seat.pointer, seat.enter_serial) else {
                continue;
            };
            let Some(window) = seat.focus.as_ref().and_then(|id| self.windows.get(id)) else {
                continue;
            };
            if window.life.wants_pointer_lock() && window.mapping == super::Mapping::Mapped {
                if let Some(manager) = &self.pointer_locks {
                    seat.lock
                        .get_or_insert_with(|| manager.lock(window, pointer, qh));
                }
            } else {
                seat.lock = None;
            }
            let cursor = if seat.lock.as_ref().is_some_and(|lock| lock.active) {
                Cursor::None
            } else if window.life.blocked() {
                Cursor::Default
            } else {
                window.view.pointer_cursor(PointerId(seat.name.into()))
            };
            let scale = if seat.shape_device.is_some() {
                1
            } else {
                window.scale_120.div_ceil(120)
            };
            if seat.applied_cursor == Some((cursor, scale)) {
                continue;
            }
            match (cursor_shapes(cursor), &seat.shape_device) {
                (None, _) => pointer.set_cursor(serial, None, 0, 0),
                (Some((shape, _)), Some(device)) => device.set_shape(serial, shape),
                (Some((_, icon)), None) => {
                    let theme = seat
                        .themed_cursor
                        .get_or_insert_with(|| super::cursor::ThemedCursor::new(compositor, qh));
                    if let Err(error) = theme.apply(icon, scale, pointer, serial, &window.shm, qh) {
                        log::warn!("setting cursor {icon}: {error}");
                    }
                }
            }
            seat.applied_cursor = Some((cursor, scale));
        }
    }

    pub(super) fn add_seat(
        &mut self,
        registry: &wl_registry::WlRegistry,
        name: u32,
        version: u32,
        qh: &QueueHandle<Self>,
    ) {
        if !self.seats.iter().any(|s| s.name == name) {
            let seat = registry.bind(name, version.min(5), qh, name);
            if let Some(c) = &self.clipboard {
                c.add_seat(name, &seat);
            }
            self.seats.push(Seat {
                name,
                text_input: self.text_inputs.as_ref().map(|manager| {
                    super::text_input::SeatInput::new(manager.get_text_input(&seat, qh, name), name)
                }),
                seat,
                pointer: None,
                pinch_gesture: None,
                pinch_scale: None,
                touch: None,
                keyboard: None,
                position: None,
                focus: None,
                shape_device: None,
                enter_serial: None,
                button_presses: Default::default(),
                lock: None,
                applied_cursor: None,
                themed_cursor: None,
                scroll: None,
            });
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Desktop {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        match event {
            wl_registry::Event::Global {
                name,
                interface,
                version,
            } if interface == "wl_seat" => state.add_seat(registry, name, version, qh),
            wl_registry::Event::Global {
                name,
                interface,
                version,
            } => {
                if interface == "wl_output" {
                    state.locks.outputs_dirty.set(true);
                    if let Some(outputs) = &mut state.outputs {
                        outputs.bind(registry, name, version, qh);
                    }
                }
                state.bind_background_effects(registry, name, &interface, qh);
                state.bind_app_menu(registry, name, &interface, version, qh);
            }
            wl_registry::Event::GlobalRemove { name } => {
                state.locks.remove_global(name);
                if let Some(outputs) = &mut state.outputs {
                    outputs.remove(name, state.windows.values_mut());
                }
                state.effects.remove(name);
                state.remove_app_menu_global(name);
                if let Some(index) = state.seats.iter().position(|s| s.name == name) {
                    let mut seat = state.seats.swap_remove(index);
                    if let Some(id) = seat.keyboard.as_ref().and_then(|k| k.focus.as_ref()) {
                        state.keyboard_focus_changed(id, false);
                    }
                    if let Some(touch) = &mut seat.touch {
                        touch.cancel_all(state.windows.values_mut());
                    }
                    state.file_drags.remove(&name);
                    state.cleanup_incoming_drag_for_seat(name);
                    if let Some(c) = &state.clipboard {
                        c.remove_seat(name);
                    }
                    if let Some(input) = &seat.text_input {
                        input.cancel(&mut state.windows);
                    }
                    if let Some(window) =
                        seat.focus.as_ref().and_then(|id| state.windows.get_mut(id))
                    {
                        window.event(WindowEvent::Pointer(PointerInput::Cancel(PointerId(
                            name.into(),
                        ))));
                    }
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_seat::WlSeat, u32> for Desktop {
    fn event(
        state: &mut Self,
        seat: &wl_seat::WlSeat,
        event: wl_seat::Event,
        name: &u32,
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        let Some(input) = state.seats.iter_mut().find(|s| &s.seat == seat) else {
            return;
        };
        if let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(caps),
        } = event
        {
            let mut lost_focus = None;
            if !state.popup_only && caps.contains(wl_seat::Capability::Keyboard) {
                input
                    .keyboard
                    .get_or_insert_with(|| Keyboard::new(seat.get_keyboard(qh, *name)));
            } else {
                if let Some(c) = &state.clipboard {
                    c.focus(*name, None);
                }
                lost_focus = input.keyboard.take().and_then(|mut k| k.focus.take());
            }
            if caps.contains(wl_seat::Capability::Touch) {
                input
                    .touch
                    .get_or_insert_with(|| touch::Touch::new(seat.get_touch(qh, *name)));
            } else if let Some(mut touch) = input.touch.take() {
                touch.cancel_all(state.windows.values_mut());
            }
            if caps.contains(wl_seat::Capability::Pointer) {
                if input.pointer.is_none() {
                    let pointer = seat.get_pointer(qh, *name);
                    input.shape_device = state
                        .cursor_shapes
                        .as_ref()
                        .map(|m| m.get_pointer(&pointer, qh, ()));
                    input.pinch_gesture = state
                        .pointer_gestures
                        .as_ref()
                        .map(|g| g.get_pinch_gesture(&pointer, qh, *name));
                    input.pointer = Some(pointer);
                }
            } else {
                if let Some(window) = input
                    .focus
                    .as_ref()
                    .and_then(|id| state.windows.get_mut(id))
                {
                    window.event(WindowEvent::Pointer(PointerInput::Cancel(PointerId(
                        (*name).into(),
                    ))));
                }
                input.release_pointer();
            }
            if let Some(id) = lost_focus {
                state.keyboard_focus_changed(&id, false);
            }
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, u32> for Desktop {
    fn event(
        state: &mut Self,
        pointer: &wl_pointer::WlPointer,
        event: wl_pointer::Event,
        name: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(index) = state
            .seats
            .iter()
            .position(|s| s.pointer.as_ref() == Some(pointer))
        else {
            return;
        };
        let target = match &event {
            wl_pointer::Event::Enter { surface, .. } => surface.id(),
            _ => match &state.seats[index].focus {
                Some(id) => id.clone(),
                None => return,
            },
        };
        let Some(window) = state.windows.get_mut(&target) else {
            return;
        };
        cancel_modal_gestures(&mut state.seats, &target, window);
        let seat = &mut state.seats[index];
        let blocked = window.life.blocked();
        let mut input = None;
        let mut grab_serial = None;
        let mut press = None;
        let event = match event {
            wl_pointer::Event::Enter {
                serial,
                surface_x,
                surface_y,
                ..
            } if window.mapping.accepts_pointer_focus() => {
                if !seat.has_focus(&target) {
                    seat.lock = None;
                    seat.focus = Some(target);
                }
                let p = sample(*name, surface_x, surface_y, seat.modifiers());
                seat.enter_serial = Some(serial);
                seat.applied_cursor = None;
                seat.position = Some(p);
                PointerInput::Move(p)
            }
            wl_pointer::Event::Leave { surface, .. } if surface.id() == target => {
                seat.clear_focus();
                PointerInput::Cancel(PointerId((*name).into()))
            }
            wl_pointer::Event::Motion {
                surface_x,
                surface_y,
                ..
            } if seat.position.is_some() => {
                let p = sample(*name, surface_x, surface_y, seat.modifiers());
                seat.position = Some(p);
                PointerInput::Move(p)
            }
            wl_pointer::Event::Axis {
                axis: WEnum::Value(axis),
                value,
                ..
            } if !blocked => {
                let Some(p) = seat.pointer_sample() else {
                    return;
                };
                let (sample, delta) = seat.scroll.get_or_insert((p, ScrollDelta::default()));
                match axis {
                    wl_pointer::Axis::HorizontalScroll => delta.x += px(value as f32),
                    wl_pointer::Axis::VerticalScroll => delta.y += px(value as f32),
                    _ => return,
                }
                if pointer.version() >= 5 {
                    return;
                }
                let event = PointerInput::Scroll(*sample, *delta);
                seat.scroll = None;
                event
            }
            wl_pointer::Event::Frame => {
                let Some((p, delta)) = seat.scroll.take() else {
                    return;
                };
                PointerInput::Scroll(p, delta)
            }
            // Linux evdev BTN_LEFT. Wayland surface coordinates are already logical.
            wl_pointer::Event::Button {
                serial,
                button,
                state: WEnum::Value(button_state),
                ..
            } if !blocked => {
                let Some(p) = seat.pointer_sample() else {
                    return;
                };
                let button = match button {
                    0x110 => PointerButton::Primary,
                    0x111 => PointerButton::Secondary,
                    0x112 => PointerButton::Middle,
                    other => match u16::try_from(other) {
                        Ok(code) => PointerButton::Other(code),
                        Err(_) => return,
                    },
                };
                if let Some(c) = &state.clipboard {
                    c.input(*name, &target, serial);
                }
                input = state
                    .activation
                    .as_ref()
                    .map(|activation| activation.input(&window.surface, &seat.seat, serial));
                match button_state {
                    wl_pointer::ButtonState::Pressed => {
                        if window.life.wants_pointer_lock()
                            && seat.lock.as_ref().is_some_and(|lock| !lock.active)
                        {
                            seat.lock = None;
                        }
                        seat.button_presses.push((button, serial));
                        grab_serial = Some(serial);
                        if button == PointerButton::Primary {
                            press = Some((seat.seat.clone(), serial));
                        }
                        PointerInput::Down(p, button)
                    }
                    wl_pointer::ButtonState::Released => {
                        if let Some(index) = seat
                            .button_presses
                            .iter()
                            .position(|(pressed, _)| *pressed == button)
                        {
                            let (_, press_serial) = seat.button_presses.swap_remove(index);
                            grab_serial = Some(press_serial);
                        }
                        PointerInput::Up(p, button)
                    }
                    _ => return,
                }
            }
            _ => return,
        };
        if !blocked {
            let _menu_input =
                grab_serial.map(|serial| state.menus.input(window, &seat.seat, serial));
            window.dispatch(WindowEvent::Pointer(event), press);
        }
        drop(input);
    }
}

impl Dispatch<ZwpPointerGesturePinchV1, u32> for Desktop {
    fn event(
        state: &mut Self,
        gesture: &ZwpPointerGesturePinchV1,
        event: zwp_pointer_gesture_pinch_v1::Event,
        _name: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(index) = state
            .seats
            .iter()
            .position(|s| s.pinch_gesture.as_ref() == Some(gesture))
        else {
            return;
        };
        let target = match &event {
            zwp_pointer_gesture_pinch_v1::Event::Begin { surface, .. } => surface.id(),
            _ => match &state.seats[index].focus {
                Some(id) => id.clone(),
                None => {
                    state.seats[index].pinch_scale = None;
                    return;
                }
            },
        };
        let Some(window) = state.windows.get_mut(&target) else {
            state.seats[index].pinch_scale = None;
            return;
        };
        cancel_modal_gestures(&mut state.seats, &target, window);
        let seat = &mut state.seats[index];
        if window.life.blocked() {
            seat.pinch_scale = None;
            return;
        }
        let Some(sample) = seat.pointer_sample() else {
            seat.pinch_scale = None;
            return;
        };
        let pinch = match event {
            zwp_pointer_gesture_pinch_v1::Event::Begin { .. } => {
                seat.pinch_scale = Some(1.0);
                PointerInput::Pinch {
                    sample,
                    scale: 1.0,
                    phase: PinchPhase::Start,
                }
            }
            zwp_pointer_gesture_pinch_v1::Event::Update { scale, .. } => {
                if !scale.is_finite() || scale <= 0.0 {
                    return;
                }
                let previous = seat.pinch_scale.unwrap_or(1.0);
                seat.pinch_scale = Some(scale);
                let relative = (scale / previous) as f32;
                if !relative.is_finite() || relative <= 0.0 {
                    return;
                }
                PointerInput::Pinch {
                    sample,
                    scale: relative,
                    phase: PinchPhase::Update,
                }
            }
            zwp_pointer_gesture_pinch_v1::Event::End { cancelled, .. } => {
                seat.pinch_scale = None;
                PointerInput::Pinch {
                    sample,
                    scale: 1.0,
                    phase: if cancelled != 0 {
                        PinchPhase::Cancel
                    } else {
                        PinchPhase::End
                    },
                }
            }
            _ => return,
        };
        window.dispatch(WindowEvent::Pointer(pinch), None);
    }
}
