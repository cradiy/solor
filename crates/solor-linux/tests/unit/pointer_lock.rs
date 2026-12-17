use super::*;
use crate::wayland::{Mapping, WaylandWindowExt, application::fixture::Host};
use solor::{
    layout::Size,
    platform::{EventResponse, WindowEvent, WindowHandler},
    raster::{RasterFrame, RasterScale, Rgba8},
};
use std::{cell::RefCell, rc::Rc};
use wayland_client::{
    WEnum,
    protocol::{wl_pointer, wl_seat},
};

struct View;
impl WindowHandler<Rgba8> for View {
    fn event(&mut self, _: WindowEvent) -> anyhow::Result<EventResponse> {
        Ok(Default::default())
    }
    fn frame(&mut self, _: Size, _: RasterScale) -> anyhow::Result<RasterFrame<'_>> {
        unreachable!()
    }
}

#[test]
fn relative_motion_follows_the_compositor_lock_and_pointer_focus() -> anyhow::Result<()> {
    let mut host = Host::with_globals(
        &[],
        &[
            ("zwp_pointer_constraints_v1", 1),
            ("zwp_relative_pointer_manager_v1", 1),
        ],
    )?;
    let id = host.open(View)?;
    let window = host.desktop().windows.get_mut(&id).unwrap();
    window.mapping = Mapping::Ready;
    let surface = window.surface.clone();
    let handle = window.life.handle();
    let deltas = Rc::new(RefCell::new(Vec::new()));
    let recorded = deltas.clone();
    let _subscription = handle.observe_relative_pointer(move |d| recorded.borrow_mut().push(d));
    let changes = Rc::new(RefCell::new(Vec::new()));
    let states = changes.clone();
    let _locks = handle.observe_pointer_lock(move |active| states.borrow_mut().push(active));
    handle.set_pointer_lock(true)?;
    assert!(!handle.is_pointer_locked());
    let seat = host.desktop().seats[0].seat.clone();
    host.deliver(
        &seat,
        wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(wl_seat::Capability::Pointer),
        },
    );
    let pointer = host.desktop().seats[0].pointer.clone().unwrap();
    host.deliver(
        &pointer,
        wl_pointer::Event::Enter {
            serial: 1,
            surface: surface.clone(),
            surface_x: 5.,
            surface_y: 8.,
        },
    );
    let qh = host.queue_handle();
    let connection = host.connection().clone();
    let compositor = host.desktop().compositor_handle.clone().unwrap();
    host.desktop().windows.get_mut(&id).unwrap().mark_mapped();
    host.desktop().sync_cursors(&compositor, &qh);
    let lock = host.desktop().seats[0].lock.as_ref().unwrap();
    let constraint = lock.constraint.clone();
    let relative = lock.relative.clone();
    let motion = |host: &mut Host, proxy: &ZwpRelativePointerV1| {
        Desktop::event(
            host.desktop(),
            proxy,
            zwp_relative_pointer_v1::Event::RelativeMotion {
                utime_hi: 0,
                utime_lo: 1,
                dx: 10.,
                dy: 12.,
                dx_unaccel: 2.5,
                dy_unaccel: -0.25,
            },
            &(),
            &connection,
            &qh,
        )
    };
    let status = |host: &mut Host, event| {
        Desktop::event(host.desktop(), &constraint, event, &(), &connection, &qh)
    };
    motion(&mut host, &relative);
    status(&mut host, zwp_locked_pointer_v1::Event::Locked);
    host.deliver(
        &pointer,
        wl_pointer::Event::Enter {
            serial: 2,
            surface: surface.clone(),
            surface_x: 12.,
            surface_y: 9.,
        },
    );
    host.desktop().sync_cursors(&compositor, &qh);
    assert!(handle.is_pointer_locked());
    let seat = &host.desktop().seats[0];
    assert_eq!(seat.enter_serial, Some(2));
    assert_eq!(seat.position.unwrap().position.x.get(), 12.);
    assert_eq!(&*changes.borrow(), &[true]);
    motion(&mut host, &relative);
    status(&mut host, zwp_locked_pointer_v1::Event::Unlocked);
    assert!(!handle.is_pointer_locked());
    motion(&mut host, &relative);
    let click = |host: &mut Host| {
        host.deliver(
            &pointer,
            wl_pointer::Event::Button {
                serial: 3,
                time: 1,
                button: 0x110,
                state: WEnum::Value(wl_pointer::ButtonState::Pressed),
            },
        );
        host.desktop().sync_cursors(&compositor, &qh);
    };
    click(&mut host);
    let retry = host.desktop().seats[0]
        .lock
        .as_ref()
        .unwrap()
        .constraint
        .clone();
    assert_ne!(constraint, retry);
    status(&mut host, zwp_locked_pointer_v1::Event::Locked);
    assert!(!handle.is_pointer_locked());
    Desktop::event(
        host.desktop(),
        &retry,
        zwp_locked_pointer_v1::Event::Locked,
        &(),
        &connection,
        &qh,
    );
    click(&mut host);
    assert!(handle.is_pointer_locked());
    let current = host.desktop().seats[0]
        .lock
        .as_ref()
        .unwrap()
        .relative
        .clone();
    motion(&mut host, &current);
    handle.set_pointer_lock(false)?;
    motion(&mut host, &current);
    handle.set_pointer_lock(true)?;
    host.deliver(&pointer, wl_pointer::Event::Leave { serial: 4, surface });
    motion(&mut host, &current);
    assert!(!handle.is_pointer_locked());
    assert_eq!(&*changes.borrow(), &[true, false, true, false]);
    assert_eq!(&*deltas.borrow(), &[[2.5, -0.25]; 2]);
    Ok(())
}
