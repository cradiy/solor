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
            true,
            false
        ),
        SystemDragEnd::Dropped {
            target: target.clone(),
            position: pos,
        }
    );

    assert_eq!(
        resolve_drag_end(SourceEndEvent::Cancelled, None, false, false, false),
        SystemDragEnd::Unaccepted
    );

    assert_eq!(
        resolve_drag_end(SourceEndEvent::Cancelled, None, false, true, false),
        SystemDragEnd::Cancelled
    );

    assert_eq!(
        resolve_drag_end(
            SourceEndEvent::DndFinished,
            Some((target, pos)),
            true,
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
    let (surface_id, _handle) = host.open_toplevel(WindowOptions::new("Solo Tab"), Dummy)?;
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
    assert!(
        remap_packets
            .iter()
            .any(|(obj, op, _)| *obj == surface_proto_id && *op == wl_surface::REQ_COMMIT_OPCODE),
        "expected empty commit to remap unmapped source window"
    );
    Ok(())
}
