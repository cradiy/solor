use super::*;
use solor::platform::SystemDragResponse;
use std::rc::Rc;

#[test]
fn internal_drag_mime_round_trips_and_rejects_foreign_offers() {
    let id = SystemDragId::new(42);
    let mime = internal_drag_mime(9182, id);
    assert_eq!(parse_internal_drag_mime(&mime), Some((9182, id)));

    assert_eq!(parse_internal_drag_mime("text/uri-list"), None);
    assert_eq!(
        parse_internal_drag_mime("application/x-solor-drag;pid=abc;id=1"),
        None
    );
    assert_eq!(
        parse_internal_drag_mime("application/x-solor-drag;pid=12"),
        None
    );
}

#[test]
fn hotspot_attach_delta_computes_initial_and_incremental_offsets() {
    assert_eq!(hotspot_attach_delta(None, (24, 12)), (-24, -12));
    assert_eq!(hotspot_attach_delta(Some((24, 12)), (24, 12)), (0, 0));
    assert_eq!(hotspot_attach_delta(Some((24, 12)), (40, 20)), (-16, -8));
    assert_eq!(hotspot_attach_delta(Some((40, 20)), (10, 5)), (30, 15));
}

#[test]
fn resolve_drag_end_distinguishes_dropped_unaccepted_and_cancelled() {
    let target = WindowHandle::new(std::rc::Weak::<WindowLife>::new());
    let pos = Origin {
        x: px(120.0),
        y: px(24.0),
    };

    assert_eq!(
        resolve_drag_end(
            SourceEndEvent::DndFinished,
            Some((target.clone(), pos)),
            true,
            false,
            true,
            false
        ),
        SystemDragEnd::Dropped {
            target: target.clone(),
            position: pos,
        }
    );

    assert_eq!(
        resolve_drag_end(SourceEndEvent::Cancelled, None, false, false, false, false),
        SystemDragEnd::Unaccepted
    );

    assert_eq!(
        resolve_drag_end(SourceEndEvent::Cancelled, None, false, false, true, false),
        SystemDragEnd::Cancelled
    );

    assert_eq!(
        resolve_drag_end(SourceEndEvent::Cancelled, None, true, true, false, false),
        SystemDragEnd::Unaccepted
    );

    assert_eq!(
        resolve_drag_end(
            SourceEndEvent::DndFinished,
            Some((target, pos)),
            true,
            false,
            true,
            true
        ),
        SystemDragEnd::Cancelled
    );
}

#[test]
fn system_drag_session_validates_inputs_and_clears_after_completion() {
    let revisit = Rc::new(Cell::new(false));
    let id = SystemDragId::new(7);
    let session = WaylandDragSession::new(id, SystemDragOptions::default(), revisit.clone());
    let handle = session.handle();

    assert!(handle.is_active());
    assert_eq!(handle.id(), id);

    // Non-positive or non-finite inputs fail with InvalidInput without marking revisit.
    assert!(
        handle
            .update_icon(
                Size {
                    width: px(0.0),
                    height: px(40.0),
                },
                Origin::default()
            )
            .is_err()
    );
    assert!(
        handle
            .update_icon(
                Size {
                    width: px(100.0),
                    height: px(40.0),
                },
                Origin {
                    x: px(f32::NAN),
                    y: px(0.0),
                }
            )
            .is_err()
    );

    // Valid update and visibility toggle set revisit and dirty flags.
    handle
        .update_icon(
            Size {
                width: px(220.0),
                height: px(44.0),
            },
            Origin {
                x: px(16.0),
                y: px(12.0),
            },
        )
        .unwrap();
    assert!(revisit.replace(false));

    handle.set_icon_visible(false).unwrap();
    assert!(revisit.replace(false));

    handle.cancel();
    assert!(revisit.replace(false));

    session.deactivate();
    assert!(!handle.is_active());
    assert!(handle.set_icon_visible(true).is_err());
    assert!(
        handle
            .update_icon(
                Size {
                    width: px(100.0),
                    height: px(40.0),
                },
                Origin::default()
            )
            .is_err()
    );
}

#[test]
fn oversized_icon_resumes_at_its_new_hotspot() -> Result<()> {
    use crate::wayland::application::fixture;
    use solor::platform::{EventResponse, WindowEvent};

    struct Icon;
    impl WindowHandler<Rgba8> for Icon {
        fn event(&mut self, _: WindowEvent) -> Result<EventResponse> {
            Ok(EventResponse::default())
        }

        fn frame(&mut self, logical: Size, scale: RasterScale) -> Result<RasterFrame<'_>> {
            let size = scale.buffer_size(logical)?;
            Ok(RasterFrame {
                size,
                rgba: &[255; 64],
                damage: Damage::from_rect(Clip::canvas(size)),
                request_callback: false,
            })
        }
    }

    let host = fixture::Host::configured(
        &crate::Wayland {
            shell_cpu_pixel_budget: Some(16),
            ..Default::default()
        },
        &[],
        &[],
    )?;
    let factory = host.application().factory()?;
    let mut icon = DragIconSurface::new(&factory, PixelOrder::Bgr, 240, Box::new(Icon));
    let session = WaylandDragSession::new(
        SystemDragId::new(3),
        SystemDragOptions::default().icon_size(Size {
            width: px(3.),
            height: px(3.),
        }),
        factory.revisit.clone(),
    );
    let qh = host.queue_handle();
    assert_eq!(icon.present(&session, &qh)?, None);
    assert_eq!(icon.committed_visible, Some(false));
    assert_eq!(
        icon.slots[0].as_ref().unwrap().size,
        DeviceSize {
            width: 1,
            height: 1
        }
    );
    session.request_icon_redraw();
    assert_eq!(icon.present(&session, &qh)?, None);
    assert!(icon.slots[1].is_none());

    session.update_icon(
        Size {
            width: px(2.),
            height: px(2.),
        },
        Origin {
            x: px(1.),
            y: px(1.),
        },
    )?;
    icon.present(&session, &qh)?;
    assert_eq!(icon.committed_visible, Some(true));
    assert_eq!(icon.committed_hotspot, Some((1, 1)));
    assert_eq!(
        icon.slots[1].as_ref().unwrap().size,
        DeviceSize {
            width: 4,
            height: 4
        }
    );
    Ok(())
}

#[test]
fn window_drag_handler_subscription_clears_matching_token_only() {
    let revisit = Rc::new(Cell::new(false));
    let life = WindowLife::new(None, None, revisit, Weak::new(), None);
    let sub1 = life.set_system_drag_handler(Box::new(|_| SystemDragResponse::accept()));
    let _sub2 = life.set_system_drag_handler(Box::new(|_| SystemDragResponse::reject()));

    // Dropping the superseded subscription must NOT unregister the newer handler (`sub2`).
    drop(sub1);

    let source = life.handle();
    let res = life.dispatch_system_drag(SystemDragEvent::Enter {
        id: SystemDragId::new(1),
        source: source.clone(),
        position: Origin::default(),
    });
    assert!(!res.accept);

    // Replacing again with accept and dropping the active subscription resets to reject.
    let sub3 = life.set_system_drag_handler(Box::new(|_| SystemDragResponse::accept()));
    assert!(
        life.dispatch_system_drag(SystemDragEvent::Enter {
            id: SystemDragId::new(2),
            source: source.clone(),
            position: Origin::default(),
        })
        .accept
    );
    drop(sub3);
    assert!(
        !life
            .dispatch_system_drag(SystemDragEvent::Enter {
                id: SystemDragId::new(3),
                source,
                position: Origin::default(),
            })
            .accept
    );
}

#[test]
fn hide_source_window_for_drag_unmaps_without_set_minimized_and_remaps_cleanly() -> Result<()> {
    use crate::wayland::{Role, application::fixture};
    use solor::platform::{EventResponse, WindowEvent, WindowOptions};
    use wayland_client::protocol::wl_surface;
    use wayland_protocols::xdg::shell::client::xdg_toplevel;

    struct Dummy;
    impl WindowHandler<Rgba8> for Dummy {
        fn event(&mut self, _: WindowEvent) -> Result<EventResponse> {
            Ok(EventResponse::default())
        }

        fn frame(&mut self, _: Size, _: RasterScale) -> Result<RasterFrame<'_>> {
            unreachable!("no frame needed for unmap wire test")
        }
    }

    let mut host = fixture::Host::with_globals(&["wl_output"], &[])?;
    host.peer.set_nonblocking(true)?;
    let (surface_id, handle) = host.open_toplevel(
        WindowOptions::new("Solo Tab")
            .app_id("dev.solor.test")
            .min_size(px(300.0), px(200.0))
            .max_size(px(800.0), px(600.0)),
        Dummy,
    )?;
    handle.set_title("Renamed Solo Tab")?;
    let toplevel_id = {
        let window = host.desktop().windows.get_mut(&surface_id).unwrap();
        window.mapping = Mapping::Mapped;
        let Role::Toplevel { top, .. } = &window.role else {
            panic!("expected toplevel role");
        };
        top.id().protocol_id()
    };
    let surface_proto_id = surface_id.protocol_id();
    let _ = host.connection().flush();
    let _ = host.drain_wire_packets();

    let connection = host.connection().clone();
    let qh = host.queue_handle();
    {
        let desktop = host.desktop();
        let window = desktop.windows.get_mut(&surface_id).unwrap();
        hide_source_window_for_drag(window, &mut desktop.seats, &surface_id, &connection, &qh);
        assert_eq!(window.mapping, Mapping::Unmapping);
        assert!(!target_window_available(window));
    }

    connection.flush()?;
    let packets = host.drain_wire_packets();
    // Must attach a null buffer (object id 0) and commit on wl_surface to unmap.
    let sent_null_attach = packets.iter().any(|(obj, op, payload)| {
        *obj == surface_proto_id
            && *op == wl_surface::REQ_ATTACH_OPCODE
            && payload.len() >= 4
            && u32::from_ne_bytes(payload[0..4].try_into().unwrap()) == 0
    });
    assert!(
        sent_null_attach,
        "expected wl_surface.attach(None, 0, 0) to unmap source window"
    );
    assert!(
        packets
            .iter()
            .any(|(obj, op, _)| *obj == surface_proto_id && *op == wl_surface::REQ_COMMIT_OPCODE),
        "expected wl_surface.commit after null attach"
    );
    // Must NOT call xdg_toplevel.set_minimized.
    assert!(
        !packets.iter().any(
            |(obj, op, _)| *obj == toplevel_id && *op == xdg_toplevel::REQ_SET_MINIMIZED_OPCODE
        ),
        "HideWhileNative must unmap the window instead of calling xdg_toplevel.set_minimized"
    );

    // Once the Unmapped sync completes (Hidden), restoring visibility requests a fresh configure.
    {
        let window = host.desktop().windows.get_mut(&surface_id).unwrap();
        window.mapping = Mapping::Hidden;
        window.set_visible(true, &connection, &qh);
        assert_eq!(window.mapping, Mapping::AwaitingConfigure);
    }
    connection.flush()?;
    let remap_packets = host.drain_wire_packets();
    let decode_wl_string = |payload: &[u8]| -> Option<String> {
        let len = u32::from_ne_bytes(payload.get(0..4)?.try_into().ok()?) as usize;
        let bytes = payload.get(4..4 + len)?;
        let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
        std::str::from_utf8(&bytes[..end]).ok().map(str::to_owned)
    };
    let title_pos = remap_packets.iter().position(|(obj, op, payload)| {
        *obj == toplevel_id
            && *op == xdg_toplevel::REQ_SET_TITLE_OPCODE
            && decode_wl_string(payload).as_deref() == Some("Renamed Solo Tab")
    });
    let app_id_pos = remap_packets.iter().position(|(obj, op, payload)| {
        *obj == toplevel_id
            && *op == xdg_toplevel::REQ_SET_APP_ID_OPCODE
            && decode_wl_string(payload).as_deref() == Some("dev.solor.test")
    });
    let min_pos = remap_packets.iter().position(|(obj, op, payload)| {
        *obj == toplevel_id
            && *op == xdg_toplevel::REQ_SET_MIN_SIZE_OPCODE
            && payload.len() >= 8
            && i32::from_ne_bytes(payload[0..4].try_into().unwrap()) == 300
            && i32::from_ne_bytes(payload[4..8].try_into().unwrap()) == 200
    });
    let max_pos = remap_packets.iter().position(|(obj, op, payload)| {
        *obj == toplevel_id
            && *op == xdg_toplevel::REQ_SET_MAX_SIZE_OPCODE
            && payload.len() >= 8
            && i32::from_ne_bytes(payload[0..4].try_into().unwrap()) == 800
            && i32::from_ne_bytes(payload[4..8].try_into().unwrap()) == 600
    });
    let commit_pos = remap_packets
        .iter()
        .position(|(obj, op, _)| *obj == surface_proto_id && *op == wl_surface::REQ_COMMIT_OPCODE);
    assert!(
        commit_pos.is_some(),
        "expected empty commit to remap unmapped source window"
    );
    let commit_pos = commit_pos.unwrap();
    assert!(
        title_pos.is_some_and(|p| p < commit_pos),
        "expected xdg_toplevel.set_title before remap commit"
    );
    assert!(
        app_id_pos.is_some_and(|p| p < commit_pos),
        "expected xdg_toplevel.set_app_id before remap commit"
    );
    assert!(
        min_pos.is_some_and(|p| p < commit_pos),
        "expected xdg_toplevel.set_min_size before remap commit"
    );
    assert!(
        max_pos.is_some_and(|p| p < commit_pos),
        "expected xdg_toplevel.set_max_size before remap commit"
    );
    Ok(())
}

#[test]
fn escape_key_during_unaccepted_drag_resolves_as_cancelled() -> Result<()> {
    use crate::wayland::application::fixture;
    use solor::platform::{EventResponse, WindowEvent, WindowOptions};
    use std::cell::RefCell;
    use wayland_client::{
        WEnum,
        protocol::{wl_keyboard, wl_seat},
    };

    struct Dummy;
    impl WindowHandler<Rgba8> for Dummy {
        fn event(&mut self, _: WindowEvent) -> Result<EventResponse> {
            Ok(EventResponse::default())
        }

        fn frame(&mut self, _: Size, _: RasterScale) -> Result<RasterFrame<'_>> {
            unreachable!("no frame needed for escape cancel test")
        }
    }

    let mut host = fixture::Host::with_globals(&["wl_output"], &[("wl_data_device_manager", 3)])?;
    let (_src_id, src_handle) = host.open_toplevel(WindowOptions::new("Source"), Dummy)?;

    // Advertise keyboard capability on the seat so wl_keyboard is bound.
    let seat_proxy = host.desktop().seats[0].seat.clone();
    host.deliver(
        &seat_proxy,
        wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(wl_seat::Capability::Keyboard),
        },
    );
    let keyboard_proxy = host.desktop().seats[0]
        .keyboard
        .as_ref()
        .expect("bound keyboard")
        .device
        .clone();

    let drag_id = SystemDragId::new(23);
    let end_outcome: Rc<RefCell<Option<SystemDragEnd>>> = Rc::new(RefCell::new(None));
    let end_cb = Rc::clone(&end_outcome);
    let data_source = host
        .desktop()
        .clipboard
        .as_ref()
        .expect("bound clipboard")
        .create_drag_source(DragSourceData { id: drag_id });
    let session = WaylandDragSession::new(
        drag_id,
        SystemDragOptions::default(),
        Rc::new(Cell::new(false)),
    );
    host.desktop().native_drag = Some(ActiveNativeDrag {
        id: drag_id,
        mime: internal_drag_mime(std::process::id(), drag_id),
        source_handle: src_handle,
        hidden_source: None,
        data_source,
        icon: None,
        session,
        last_target_accepted: false,
        left_accepted_in_dispatch: false,
        drop_performed: false,
        drop_rejected: false,
        dropped_target: None,
        on_end: Some(Box::new(move |end| {
            *end_cb.borrow_mut() = Some(end);
        })),
    });

    // Press evdev KEY_ESC (1) with no accepting target and no keyboard focus.
    host.deliver(
        &keyboard_proxy,
        wl_keyboard::Event::Key {
            serial: 9,
            time: 10,
            key: 1,
            state: WEnum::Value(wl_keyboard::KeyState::Pressed),
        },
    );

    assert_eq!(
        *end_outcome.borrow(),
        Some(SystemDragEnd::Cancelled),
        "Escape during drag must resolve as Cancelled even when no target is accepting"
    );
    assert!(host.desktop().native_drag.is_none());
    Ok(())
}

#[test]
fn canvas_drop_keeps_wire_offer_accepted_and_resolves_unaccepted() -> Result<()> {
    use crate::wayland::application::fixture;
    use solor::platform::{EventResponse, WindowEvent, WindowOptions};
    use std::{cell::RefCell, io::Write};
    use wayland_client::protocol::{wl_data_device, wl_data_offer};

    struct Dummy;
    impl WindowHandler<Rgba8> for Dummy {
        fn event(&mut self, _: WindowEvent) -> Result<EventResponse> {
            Ok(EventResponse::default())
        }

        fn frame(&mut self, _: Size, _: RasterScale) -> Result<RasterFrame<'_>> {
            unreachable!("no frame needed for drag offer wire test")
        }
    }

    fn write_event(peer: &mut impl Write, object_id: u32, opcode: u16, payload: &[u8]) {
        let size = (8 + payload.len()) as u32;
        peer.write_all(&object_id.to_ne_bytes()).unwrap();
        peer.write_all(&((size << 16) | u32::from(opcode)).to_ne_bytes())
            .unwrap();
        peer.write_all(payload).unwrap();
    }

    fn wl_string(text: &str) -> Vec<u8> {
        let bytes = text.as_bytes();
        let len = (bytes.len() + 1) as u32;
        let padded = (len as usize).next_multiple_of(4);
        let mut out = Vec::with_capacity(4 + padded);
        out.extend_from_slice(&len.to_ne_bytes());
        out.extend_from_slice(bytes);
        out.resize(4 + padded, 0);
        out
    }

    let mut host = fixture::Host::with_globals(&["wl_output"], &[("wl_data_device_manager", 3)])?;
    host.peer.set_nonblocking(true)?;
    let (src_surface_id, src_handle) = host.open_toplevel(WindowOptions::new("Source"), Dummy)?;
    let (dst_surface_id, dst_handle) = host.open_toplevel(WindowOptions::new("Target"), Dummy)?;
    for sid in [&src_surface_id, &dst_surface_id] {
        host.desktop().windows.get_mut(sid).unwrap().mapping = Mapping::Mapped;
    }

    // Target accepts only the top strip (y <= 48.0) and rejects the canvas below it.
    let seen_events: Rc<RefCell<Vec<&'static str>>> = Rc::new(RefCell::new(Vec::new()));
    let seen_cb = Rc::clone(&seen_events);
    let _sub = dst_handle.set_system_drag_handler(move |event| match event {
        SystemDragEvent::Enter { position, .. } => {
            seen_cb.borrow_mut().push("enter");
            SystemDragResponse {
                accept: position.y <= px(48.0),
            }
        }
        SystemDragEvent::Move { position, .. } => {
            seen_cb.borrow_mut().push("move");
            SystemDragResponse {
                accept: position.y <= px(48.0),
            }
        }
        SystemDragEvent::Leave { .. } => {
            seen_cb.borrow_mut().push("leave");
            SystemDragResponse::reject()
        }
        SystemDragEvent::Drop { position, .. } => {
            seen_cb.borrow_mut().push("drop");
            SystemDragResponse {
                accept: position.y <= px(48.0),
            }
        }
    });

    // Install an active native drag owned by this process.
    let drag_id = SystemDragId::new(19);
    let mime = internal_drag_mime(std::process::id(), drag_id);
    let end_outcome: Rc<RefCell<Option<SystemDragEnd>>> = Rc::new(RefCell::new(None));
    let end_cb = Rc::clone(&end_outcome);
    let (device_proto_id, data_source) = {
        let desktop = host.desktop();
        let seat_name = desktop.seats[0].name();
        let clipboard = desktop.clipboard.as_ref().expect("bound clipboard");
        let device = clipboard.seat_device(seat_name).expect("seat data device");
        let source = clipboard.create_drag_source(DragSourceData { id: drag_id });
        (device.id().protocol_id(), source)
    };
    let session = WaylandDragSession::new(
        drag_id,
        SystemDragOptions::default(),
        Rc::new(Cell::new(false)),
    );
    host.desktop().native_drag = Some(ActiveNativeDrag {
        id: drag_id,
        mime: mime.clone(),
        source_handle: src_handle,
        hidden_source: None,
        data_source,
        icon: None,
        session,
        last_target_accepted: false,
        left_accepted_in_dispatch: false,
        drop_performed: false,
        drop_rejected: false,
        dropped_target: None,
        on_end: Some(Box::new(move |end| {
            *end_cb.borrow_mut() = Some(end);
        })),
    });

    host.connection().flush()?;
    let _ = host.drain_wire_packets();

    // Server creates a wl_data_offer (0xff000000), offers our internal MIME, and enters the tab strip.
    let offer_id = 0xff00_0000u32;
    let serial = 77u32;
    write_event(
        &mut host.peer,
        device_proto_id,
        wl_data_device::EVT_DATA_OFFER_OPCODE,
        &offer_id.to_ne_bytes(),
    );
    write_event(
        &mut host.peer,
        offer_id,
        wl_data_offer::EVT_OFFER_OPCODE,
        &wl_string(&mime),
    );
    let mut enter_payload = Vec::new();
    enter_payload.extend_from_slice(&serial.to_ne_bytes());
    enter_payload.extend_from_slice(&dst_surface_id.protocol_id().to_ne_bytes());
    enter_payload.extend_from_slice(&(120i32 << 8).to_ne_bytes());
    enter_payload.extend_from_slice(&(20i32 << 8).to_ne_bytes());
    enter_payload.extend_from_slice(&offer_id.to_ne_bytes());
    write_event(
        &mut host.peer,
        device_proto_id,
        wl_data_device::EVT_ENTER_OPCODE,
        &enter_payload,
    );
    host.blocking_dispatch()?;
    host.connection().flush()?;
    let enter_packets = host.drain_wire_packets();

    let move_bits: u32 = DndAction::Move.into();
    assert!(
        enter_packets.iter().any(|(obj, op, payload)| {
            *obj == offer_id
                && *op == wl_data_offer::REQ_SET_ACTIONS_OPCODE
                && payload.len() >= 8
                && u32::from_ne_bytes(payload[0..4].try_into().unwrap()) == move_bits
                && u32::from_ne_bytes(payload[4..8].try_into().unwrap()) == move_bits
        }),
        "expected set_actions(Move, Move) while hovering in-process window"
    );
    assert!(
        enter_packets.iter().any(|(obj, op, payload)| {
            *obj == offer_id
                && *op == wl_data_offer::REQ_ACCEPT_OPCODE
                && payload.len() >= 8
                && u32::from_ne_bytes(payload[4..8].try_into().unwrap()) > 0
        }),
        "expected accept(serial, Some(mime)) while hovering in-process window"
    );

    // Move onto the canvas (y = 220.0 > 48.0): app rejects the zone, while wire offer stays
    // accepted so Escape vs pointer release remain distinguishable inside the app window.
    let mut motion_payload = Vec::new();
    motion_payload.extend_from_slice(&100u32.to_ne_bytes());
    motion_payload.extend_from_slice(&(120i32 << 8).to_ne_bytes());
    motion_payload.extend_from_slice(&(220i32 << 8).to_ne_bytes());
    write_event(
        &mut host.peer,
        device_proto_id,
        wl_data_device::EVT_MOTION_OPCODE,
        &motion_payload,
    );
    host.blocking_dispatch()?;
    host.connection().flush()?;
    let motion_packets = host.drain_wire_packets();

    assert!(
        !motion_packets.iter().any(|(obj, op, _)| {
            *obj == offer_id
                && (*op == wl_data_offer::REQ_SET_ACTIONS_OPCODE
                    || *op == wl_data_offer::REQ_ACCEPT_OPCODE)
        }),
        "wire offer must stay accepted while moving inside an available in-process window"
    );

    // User releases pointer over the canvas: compositor delivers Drop because wire offer stayed
    // accepted. App must receive Leave (not Drop), finish the wire offer, and resolve Unaccepted.
    write_event(
        &mut host.peer,
        device_proto_id,
        wl_data_device::EVT_DROP_OPCODE,
        &[],
    );
    host.blocking_dispatch()?;
    host.connection().flush()?;
    let drop_packets = host.drain_wire_packets();

    assert_eq!(
        seen_events.borrow().as_slice(),
        &["enter", "move", "leave"],
        "rejected canvas target must receive Leave instead of Drop"
    );
    assert!(
        drop_packets
            .iter()
            .any(|(obj, op, _)| *obj == offer_id && *op == wl_data_offer::REQ_FINISH_OPCODE),
        "wire-accepted canvas drop must call wl_data_offer.finish for clean completion"
    );

    host.desktop()
        .finish_native_drag(drag_id, SourceEndEvent::DndFinished, false);
    assert_eq!(
        *end_outcome.borrow(),
        Some(SystemDragEnd::Unaccepted),
        "drop over rejected canvas area must resolve as Unaccepted, not Cancelled or Dropped"
    );
    Ok(())
}

#[test]
fn escape_over_canvas_resolves_cancelled_while_desktop_drop_resolves_unaccepted() -> Result<()> {
    use crate::wayland::application::fixture;
    use solor::platform::{EventResponse, WindowEvent, WindowOptions};
    use std::{cell::RefCell, io::Write};
    use wayland_client::protocol::{wl_data_device, wl_data_offer, wl_data_source};

    struct Dummy;
    impl WindowHandler<Rgba8> for Dummy {
        fn event(&mut self, _: WindowEvent) -> Result<EventResponse> {
            Ok(EventResponse::default())
        }

        fn frame(&mut self, _: Size, _: RasterScale) -> Result<RasterFrame<'_>> {
            unreachable!("no frame needed for canvas Escape wire test")
        }
    }

    fn write_event(peer: &mut impl Write, object_id: u32, opcode: u16, payload: &[u8]) {
        let size = (8 + payload.len()) as u32;
        peer.write_all(&object_id.to_ne_bytes()).unwrap();
        peer.write_all(&((size << 16) | u32::from(opcode)).to_ne_bytes())
            .unwrap();
        peer.write_all(payload).unwrap();
    }

    fn wl_string(text: &str) -> Vec<u8> {
        let bytes = text.as_bytes();
        let len = (bytes.len() + 1) as u32;
        let padded = (len as usize).next_multiple_of(4);
        let mut out = Vec::with_capacity(4 + padded);
        out.extend_from_slice(&len.to_ne_bytes());
        out.extend_from_slice(bytes);
        out.resize(4 + padded, 0);
        out
    }

    // Subcase 1: Hover over canvas (app rejects, wire accepts), compositor cancels via Escape
    // by sending Leave + Target(None) + Cancelled in the same dispatch burst -> Cancelled.
    // Subcase 2: Leave onto empty desktop, advance one sync_native_drag tick, then release -> Unaccepted.
    for (same_burst_cancel, expected) in [
        (true, SystemDragEnd::Cancelled),
        (false, SystemDragEnd::Unaccepted),
    ] {
        let mut host =
            fixture::Host::with_globals(&["wl_output"], &[("wl_data_device_manager", 3)])?;
        host.peer.set_nonblocking(true)?;
        let (surface_id, handle) = host.open_toplevel(WindowOptions::new("Canvas"), Dummy)?;
        host.desktop().windows.get_mut(&surface_id).unwrap().mapping = Mapping::Mapped;
        let _sub = handle.set_system_drag_handler(|_| SystemDragResponse::reject());

        let drag_id = SystemDragId::new(31);
        let mime = internal_drag_mime(std::process::id(), drag_id);
        let end_outcome: Rc<RefCell<Option<SystemDragEnd>>> = Rc::new(RefCell::new(None));
        let end_cb = Rc::clone(&end_outcome);
        let (device_proto_id, source_proto_id, data_source) = {
            let desktop = host.desktop();
            let seat_name = desktop.seats[0].name();
            let clipboard = desktop.clipboard.as_ref().expect("bound clipboard");
            let device = clipboard.seat_device(seat_name).expect("seat data device");
            let source = clipboard.create_drag_source(DragSourceData { id: drag_id });
            (device.id().protocol_id(), source.id().protocol_id(), source)
        };
        let session = WaylandDragSession::new(
            drag_id,
            SystemDragOptions::default(),
            Rc::new(Cell::new(false)),
        );
        host.desktop().native_drag = Some(ActiveNativeDrag {
            id: drag_id,
            mime: mime.clone(),
            source_handle: handle,
            hidden_source: None,
            data_source,
            icon: None,
            session,
            last_target_accepted: false,
            left_accepted_in_dispatch: false,
            drop_performed: false,
            drop_rejected: false,
            dropped_target: None,
            on_end: Some(Box::new(move |end| {
                *end_cb.borrow_mut() = Some(end);
            })),
        });
        host.connection().flush()?;
        let _ = host.drain_wire_packets();

        let offer_id = 0xff00_0000u32;
        write_event(
            &mut host.peer,
            device_proto_id,
            wl_data_device::EVT_DATA_OFFER_OPCODE,
            &offer_id.to_ne_bytes(),
        );
        write_event(
            &mut host.peer,
            offer_id,
            wl_data_offer::EVT_OFFER_OPCODE,
            &wl_string(&mime),
        );
        let mut enter_payload = Vec::new();
        enter_payload.extend_from_slice(&5u32.to_ne_bytes());
        enter_payload.extend_from_slice(&surface_id.protocol_id().to_ne_bytes());
        enter_payload.extend_from_slice(&(100i32 << 8).to_ne_bytes());
        enter_payload.extend_from_slice(&(200i32 << 8).to_ne_bytes());
        enter_payload.extend_from_slice(&offer_id.to_ne_bytes());
        write_event(
            &mut host.peer,
            device_proto_id,
            wl_data_device::EVT_ENTER_OPCODE,
            &enter_payload,
        );
        host.blocking_dispatch()?;

        write_event(
            &mut host.peer,
            device_proto_id,
            wl_data_device::EVT_LEAVE_OPCODE,
            &[],
        );
        write_event(
            &mut host.peer,
            source_proto_id,
            wl_data_source::EVT_TARGET_OPCODE,
            &0u32.to_ne_bytes(),
        );
        if same_burst_cancel {
            write_event(
                &mut host.peer,
                source_proto_id,
                wl_data_source::EVT_CANCELLED_OPCODE,
                &[],
            );
            host.blocking_dispatch()?;
        } else {
            host.blocking_dispatch()?;
            let qh = host.queue_handle();
            let waker = std::task::Waker::noop();
            host.desktop().sync_native_drag(waker, &qh)?;
            write_event(
                &mut host.peer,
                source_proto_id,
                wl_data_source::EVT_CANCELLED_OPCODE,
                &[],
            );
            host.blocking_dispatch()?;
        }

        assert_eq!(
            *end_outcome.borrow(),
            Some(expected),
            "same_burst_cancel={same_burst_cancel}"
        );
    }
    Ok(())
}
