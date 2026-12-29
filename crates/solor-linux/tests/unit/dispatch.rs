use super::*;
use crate::wayland::{Unmapped, wake::EventWake};
use std::{io::Read, os::unix::net::UnixStream, task::Wake};

#[test]
fn toplevels_send_the_application_id_with_window_overrides() -> anyhow::Result<()> {
    let mut host = fixture::Host::new()?;
    Rc::get_mut(&mut host.events.windows)
        .unwrap()
        .default_app_id = Some("dev.solor.default_id".into());
    let app = host.application();
    app.build_window(WindowOptions::new("Default"), |_| {
        Ok(Box::new(Redraw::default()))
    })?;
    app.build_window(
        WindowOptions::new("Override").app_id("dev.solor.override_id"),
        |_| Ok(Box::new(Redraw::default())),
    )?;
    host.events.connection.flush()?;
    host.peer.set_nonblocking(true)?;
    let mut wire = Vec::new();
    if let Err(error) = host.peer.read_to_end(&mut wire) {
        assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
    }
    for id in [
        b"dev.solor.default_id\0".as_slice(),
        b"dev.solor.override_id\0",
    ] {
        assert_eq!(
            wire.windows(id.len()).filter(|bytes| *bytes == id).count(),
            1
        );
    }
    Ok(())
}

#[test]
fn a_blocked_wayland_writer_services_wakes_and_resumes_on_writable() -> anyhow::Result<()> {
    for popup_only in [false, true] {
        let (socket, mut peer) = UnixStream::pair()?;
        peer.set_nonblocking(true)?;
        let connection = Connection::from_socket(socket)?;
        let mut queue = connection.new_event_queue::<Desktop>();
        let mut desktop = Desktop {
            popup_only,
            ..Default::default()
        };
        let wake = EventWake::new()?;
        let display = connection.display();
        let mut sent = 0;
        let (write_interest, pending) = loop {
            let callback = display.sync(&queue.handle(), Unmapped(display.id()));
            let interest = flush_interest(&queue)?;
            if interest.contains(PollFlags::OUT) {
                break (interest, callback.id().protocol_id());
            }
            sent += 1;
        };

        let mut dispatch = || {
            dispatch_until(
                &mut queue,
                &mut desktop,
                write_interest,
                Some(Instant::now()),
                &wake,
            )
        };
        wake.wake_by_ref();
        dispatch()?;
        assert_eq!(wake.drain().unwrap_err().kind(), io::ErrorKind::WouldBlock);

        // Leave the pending wl_display.sync request for the writable turn.
        let request_len = 12;
        io::copy(&mut (&mut peer).take(sent * request_len), &mut io::sink())?;
        dispatch()?;
        let mut request = [0; 12];
        peer.read_exact(&mut request)?;
        assert_eq!(u32::from_ne_bytes(request[8..].try_into()?), pending);
        assert!(flush_interest(&queue)?.is_empty());
    }
    Ok(())
}

use solor::{
    layout::Size,
    platform::{EventResponse, FramePacing, WindowEvent},
    px,
    raster::{Clip, Damage, RasterFrame, RasterScale},
};
use std::io::Write;

#[test]
fn a_failed_foreground_task_leaves_sibling_input_and_submission_live() -> anyhow::Result<()> {
    use std::{cell::OnceCell, time::Duration};
    use wayland_client::{WEnum, protocol::wl_seat};

    struct Probe {
        ui: solor::Ui,
        raster: Redraw,
        handle: Rc<OnceCell<WindowHandle>>,
        moved: bool,
        submitted: Rc<Cell<bool>>,
        deadline: Instant,
    }

    impl WindowHandler<Rgba8> for Probe {
        fn poll_tasks(&mut self, waker: &std::task::Waker) -> anyhow::Result<()> {
            self.ui.poll_tasks(waker)
        }
        fn event(&mut self, event: WindowEvent) -> anyhow::Result<EventResponse> {
            self.moved |= matches!(
                event,
                WindowEvent::Pointer(solor::pointer::PointerInput::Move(_))
            );
            Ok(EventResponse {
                redraw: self.moved,
                ..Default::default()
            })
        }
        fn next_redraw(&self) -> Option<Instant> {
            Some(self.deadline)
        }
        fn frame(&mut self, size: Size, scale: RasterScale) -> anyhow::Result<RasterFrame<'_>> {
            anyhow::ensure!(
                Instant::now() < self.deadline,
                "timed out waiting for pointer"
            );
            self.raster.frame(size, scale)
        }
        fn frame_submitted(&mut self) -> anyhow::Result<()> {
            if self.moved {
                self.submitted.set(true);
                self.handle.get().unwrap().close();
            }
            Ok(())
        }
    }

    let mut host = fixture::Host::new()?;
    let make = |ui, handle, submitted| Probe {
        ui,
        handle,
        submitted,
        moved: false,
        raster: Redraw::default(),
        deadline: Instant::now() + Duration::from_secs(3),
    };
    let mut ui = solor::Ui::new();
    ui.context()
        .spawn(|_| async { anyhow::bail!("settings task failed") });
    let failed = host.open(make(ui, Rc::default(), Rc::default()))?;
    let settings = host.desktop().windows[&failed].life.handle();
    let handle = Rc::new(OnceCell::new());
    let submitted = Rc::new(Cell::new(false));
    let live = host.open(make(solor::Ui::new(), handle.clone(), submitted.clone()))?;
    handle
        .set(host.desktop().windows[&live].life.handle())
        .unwrap();

    let seat = host.desktop().seats[0].seat.clone();
    host.deliver(
        &seat,
        wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(wl_seat::Capability::Pointer),
        },
    );
    let pointer = host.desktop().seats[0]
        .pointer
        .as_ref()
        .unwrap()
        .id()
        .protocol_id();
    let peer = host.peer.try_clone()?;
    let app = WaylandApplication(Rc::downgrade(&host.events.windows));
    app.on_window_error(move |window, error| {
        assert_eq!(window, settings);
        assert!(!window.is_open());
        assert_eq!(error.root_cause().to_string(), "settings task failed");
        // wl_pointer.enter on the surviving surface after the failure notification.
        let enter = [pointer, 24 << 16, 1, live.protocol_id(), 256, 256];
        for word in enter {
            (&peer).write_all(&word.to_ne_bytes()).unwrap();
        }
    })?;
    let error = host.events.dispatch().unwrap_err();
    assert_eq!(error.root_cause().to_string(), "settings task failed");
    assert!(submitted.get());
    Ok(())
}

#[derive(Default)]
struct Redraw(Vec<u8>);

impl WindowHandler<Rgba8> for Redraw {
    fn event(&mut self, _: WindowEvent) -> anyhow::Result<EventResponse> {
        Ok(Default::default())
    }
    fn next_redraw(&self) -> Option<Instant> {
        Some(Instant::now())
    }
    fn frame(&mut self, size: Size, scale: RasterScale) -> anyhow::Result<RasterFrame<'_>> {
        let size = scale.buffer_size(size)?;
        self.0
            .resize(size.width as usize * size.height as usize * 4, 255);
        Ok(RasterFrame {
            size,
            rgba: &self.0,
            damage: Damage::from_rect(Clip::canvas(size)),
            request_callback: false,
        })
    }
}

#[test]
fn redraw_requests_coalesce_and_can_continue_from_inside_a_frame() -> anyhow::Result<()> {
    struct Scene(Redraw, Rc<std::cell::OnceCell<WindowHandle>>, u32);
    impl WindowHandler<Rgba8> for Scene {
        fn event(&mut self, _: WindowEvent) -> anyhow::Result<EventResponse> {
            Ok(Default::default())
        }

        fn frame(&mut self, size: Size, scale: RasterScale) -> anyhow::Result<RasterFrame<'_>> {
            self.2 += 1;
            if self.2 == 2 {
                self.1.get().unwrap().request_redraw();
            }
            let mut frame = self.0.frame(size, scale)?;
            frame.damage = Damage::default();
            Ok(frame)
        }
    }

    let mut host = fixture::Host::new()?;
    let target = Rc::new(std::cell::OnceCell::new());
    let (id, handle) = host.open_toplevel(
        WindowOptions::new("Scene")
            .size(px(8.), px(8.))
            .frame_pacing(FramePacing::Uncapped),
        Scene(Redraw::default(), target.clone(), 0),
    )?;
    target.set(handle.clone()).unwrap();
    let events = &mut host.events;
    let window = events.desktop.windows.get_mut(&id).unwrap();
    let factory = &events.windows;
    window.set_visible(true, &events.connection, &factory.qh);
    assert!(window.mapping.configure());
    let mut draw = || window.present_if_due(&factory.compositor, &factory.qh);
    draw()?;
    handle.request_redraw();
    handle.request_redraw();
    factory.revisit.set(false);
    assert!(draw()?.is_some_and(|deadline| deadline <= Instant::now()));
    assert!(!factory.revisit.get());
    assert!(draw()?.is_none());
    assert!(draw()?.is_none());
    assert_eq!(handle.frame_stats().unwrap().rendered, 3);
    Ok(())
}

struct StillScene(Redraw, bool);

impl WindowHandler<Rgba8> for StillScene {
    fn event(&mut self, _: WindowEvent) -> anyhow::Result<EventResponse> {
        Ok(Default::default())
    }

    fn frame(&mut self, size: Size, scale: RasterScale) -> anyhow::Result<RasterFrame<'_>> {
        let mut frame = self.0.frame(size, scale)?;
        frame.request_callback = self.1;
        frame.damage = Damage::default();
        Ok(frame)
    }
}

#[test]
fn xdg_configures_commit_while_idle_and_across_a_pending_frame() -> anyhow::Result<()> {
    use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel};

    fn dispatch(host: &mut fixture::Host, words: &[u32]) -> anyhow::Result<()> {
        let bytes: Vec<_> = words.iter().flat_map(|w| w.to_ne_bytes()).collect();
        host.peer.write_all(&bytes)?;
        host.events
            .queue
            .blocking_dispatch(&mut host.events.desktop)?;
        Ok(())
    }

    for animate in [false, true] {
        let mut host = fixture::Host::new()?;
        host.peer.set_nonblocking(true)?;
        let (id, handle) = host.open_toplevel(
            WindowOptions::new("Configure").size(px(8.), px(8.)),
            StillScene(Redraw::default(), animate),
        )?;
        let events = &mut host.events;
        let window = events.desktop.windows.get_mut(&id).unwrap();
        let factory = &events.windows;
        window.set_visible(true, &events.connection, &factory.qh);
        let Role::Toplevel { top, surface, .. } = &window.role else {
            unreachable!()
        };
        let top = top.id().protocol_id();
        let xdg = surface.id().protocol_id();
        let configure = |host: &mut fixture::Host, serial, width, fullscreen: bool| {
            let mut words = vec![top, 20 << 16, width, 8, 0];
            if fullscreen {
                words[1] = 24 << 16;
                words[4] = 4;
                words.push(xdg_toplevel::State::Fullscreen as u32);
            }
            words.extend([xdg, 12 << 16, serial]);
            dispatch(host, &words)
        };
        let draw = |events: &mut EventLoop| {
            events
                .desktop
                .windows
                .get_mut(&id)
                .unwrap()
                .present_if_due(&events.windows.compositor, &events.windows.qh)
        };
        configure(&mut host, 1, 8, false)?;
        draw(&mut host.events)?;
        let callback = host.events.desktop.windows[&id].waiting.clone();
        assert_eq!(callback.is_some(), animate);
        host.events.connection.flush()?;
        host.drain_wire_packets();

        configure(&mut host, 2, 8, false)?;
        configure(&mut host, 3, 8, true)?;
        draw(&mut host.events)?;
        draw(&mut host.events)?;
        host.events.connection.flush()?;
        let requests: Vec<_> = host
            .drain_wire_packets()
            .into_iter()
            .map(|(object, opcode, _)| (object, opcode))
            .collect();
        let ack = (xdg, xdg_surface::REQ_ACK_CONFIGURE_OPCODE);
        let commit = (id.protocol_id(), wl_surface::REQ_COMMIT_OPCODE);
        assert_eq!(requests, [ack, ack, commit]);
        assert_eq!(handle.frame_stats().unwrap().rendered, 1);

        configure(&mut host, 4, 16, true)?;
        draw(&mut host.events)?;
        let window = &host.events.desktop.windows[&id];
        assert_eq!(window.size.width, px(16.));
        assert_eq!(handle.frame_stats().unwrap().submitted, 2);
        assert_eq!(window.waiting, callback);
        if let Some(callback) = callback {
            let buffer = window.slots[0].as_ref().unwrap().handle.id().protocol_id();
            dispatch(&mut host, &[buffer, 8 << 16])?;
            handle.request_redraw();
            draw(&mut host.events)?;
            assert_eq!(handle.frame_stats().unwrap().rendered, 2);
            dispatch(&mut host, &[callback.id().protocol_id(), 12 << 16, 0])?;
            draw(&mut host.events)?;
            assert_eq!(handle.frame_stats().unwrap().rendered, 3);
        }
    }
    Ok(())
}

#[test]
fn pacing_changes_release_pending_callbacks_and_deadlines() -> anyhow::Result<()> {
    let mut host = fixture::Host::new()?;
    let (id, handle) = host.open_toplevel(
        WindowOptions::new("Animation").size(px(8.), px(8.)),
        StillScene(Redraw::default(), true),
    )?;
    let events = &mut host.events;
    let window = events.desktop.windows.get_mut(&id).unwrap();
    let factory = &events.windows;
    window.set_visible(true, &events.connection, &factory.qh);
    assert!(window.mapping.configure());
    let draw = |w: &mut Window| w.present_if_due(&factory.compositor, &factory.qh);
    draw(window)?;
    let old = window.waiting.clone().unwrap();
    handle.set_frame_pacing(FramePacing::Limit(1));
    let deadline = draw(window)?.unwrap();
    assert!(deadline > Instant::now());
    assert_eq!(draw(window)?, Some(deadline));
    handle.set_frame_pacing(FramePacing::Uncapped);
    assert!(draw(window)?.is_some_and(|t| t <= Instant::now()));
    handle.set_frame_pacing(FramePacing::Vsync);
    assert!(draw(window)?.is_none());
    assert_ne!(window.waiting.as_ref().unwrap(), &old);
    assert_eq!(handle.frame_stats().unwrap().rendered, 4);
    Ok(())
}

#[test]
fn uncapped_animation_waits_for_buffers_and_stops_after_unchanged_output() -> anyhow::Result<()> {
    struct Animation {
        raster: Redraw,
        ticks: Rc<Cell<u32>>,
    }
    impl WindowHandler<Rgba8> for Animation {
        fn event(&mut self, event: WindowEvent) -> anyhow::Result<EventResponse> {
            let redraw = matches!(event, WindowEvent::FrameReady(_));
            if redraw {
                self.ticks.set(self.ticks.get() + 1);
            }
            Ok(EventResponse {
                redraw,
                ..Default::default()
            })
        }

        fn frame(&mut self, size: Size, scale: RasterScale) -> anyhow::Result<RasterFrame<'_>> {
            let mut frame = self.raster.frame(size, scale)?;
            if self.ticks.get() >= 2 {
                frame.damage = Damage::default();
            }
            frame.request_callback = self.ticks.get() < 3;
            Ok(frame)
        }
    }

    let mut host = fixture::Host::with_globals(&["wl_output"], &[("wp_presentation", 1)])?;
    let ticks = Rc::new(Cell::new(0));
    let (id, handle) = host.open_toplevel(
        WindowOptions::new("Animation")
            .size(px(8.), px(8.))
            .frame_pacing(FramePacing::Uncapped),
        Animation {
            raster: Redraw::default(),
            ticks: ticks.clone(),
        },
    )?;
    let before = handle.frame_stats().unwrap();
    let events = &mut host.events;
    let window = events.desktop.windows.get_mut(&id).unwrap();
    let factory = &events.windows;
    window.set_visible(true, &events.connection, &factory.qh);
    assert!(window.mapping.configure());
    let draw = |w: &mut Window| w.present_if_due(&factory.compositor, &factory.qh);
    for _ in 0..2 {
        assert!(draw(window)?.is_some_and(|deadline| deadline <= Instant::now()));
    }
    assert!(draw(window)?.is_none());
    assert_eq!(ticks.get(), 1);
    let buffer = window.slots[0].as_ref().unwrap().handle.id().protocol_id();
    host.peer.write_all(&buffer.to_ne_bytes())?;
    host.peer.write_all(&(8u32 << 16).to_ne_bytes())?;
    events.queue.blocking_dispatch(&mut events.desktop)?;

    let window = events.desktop.windows.get_mut(&id).unwrap();
    assert!(draw(window)?.is_some());
    assert!(draw(window)?.is_none());
    assert_eq!(ticks.get(), 3);
    let stats = handle.frame_stats().unwrap();
    assert_eq!(
        (stats.rendered, stats.submitted, stats.presented),
        (4, 2, Some(0))
    );

    let presentation = factory.presentation.as_ref().unwrap().id().protocol_id();
    events.connection.flush()?;
    host.peer.set_nonblocking(true)?;
    let feedback = host
        .drain_wire_packets()
        .into_iter()
        .filter(|(object, opcode, _)| *object == presentation && *opcode == 1)
        .map(|(_, _, payload)| u32::from_ne_bytes(payload[4..8].try_into().unwrap()))
        .collect::<Vec<_>>();
    assert_eq!(feedback.len(), 2);
    // The compositor replaces the first buffer before scanout.
    let discarded = [feedback[0], (8 << 16) | 2];
    let presented = [feedback[1], (36 << 16) | 1, 0, 1, 0, 0, 0, 1, 0];
    for word in discarded.into_iter().chain(presented) {
        host.peer.write_all(&word.to_ne_bytes())?;
    }
    host.events
        .queue
        .blocking_dispatch(&mut host.events.desktop)?;
    let after = handle.frame_stats().unwrap();
    assert_eq!(after.presented, Some(1));
    let rates = after.rates_since(before).unwrap();
    assert_eq!(rates.submitted, 2.0 * rates.presented.unwrap());
    assert_eq!(rates.rendered, 2.0 * rates.submitted);
    Ok(())
}

#[test]
fn exported_activation_belongs_to_the_input_window_and_completes_on_shutdown() -> anyhow::Result<()>
{
    let mut host = fixture::Host::new()?;
    let source = host.open(Redraw::default())?;
    let sibling = host.open(Redraw::default())?;
    let desktop = host.desktop();
    let activation = desktop.activation.as_ref().unwrap();
    let source = &desktop.windows[&source];
    let input = activation.input(&source.surface, &desktop.seats[0].seat, 42);
    let replies = Rc::new(RefCell::new(Vec::new()));
    for (name, handle) in [
        ("source", source.life.handle()),
        ("sibling", desktop.windows[&sibling].life.handle()),
    ] {
        let replies = replies.clone();
        handle.request_activation_token(move |token| replies.borrow_mut().push((name, token)));
    }
    drop(input);
    assert_eq!(*replies.borrow(), [("sibling", None)]);
    drop(host);
    assert_eq!(*replies.borrow(), [("sibling", None), ("source", None)]);
    Ok(())
}

#[test]
fn oversized_surface_waits_while_a_second_window_keeps_submitting() -> anyhow::Result<()> {
    let mut host = fixture::Host::new()?;
    let app = host.application();
    let size = Size {
        width: px(96.),
        height: px(64.),
    };
    let open = |host: &mut fixture::Host, budget| -> anyhow::Result<_> {
        let options = WindowOptions::new("Document")
            .size(size.width, size.height)
            .cpu_pixel_budget(budget);
        app.open_window(options, Box::new(Redraw::default()))?;
        Ok(host.install_pending())
    };
    let limited = open(&mut host, Some(10_000))?;
    let unlimited = open(&mut host, None)?;
    let events = &mut host.events;
    for window in events.desktop.windows.values_mut() {
        window.set_visible(true, &events.connection, &events.windows.qh);
        assert!(window.mapping.configure());
    }
    for (scale, expected_limited, expected_unlimited) in [(150u32, 1, 1), (180, 1, 2), (150, 2, 3)]
    {
        for window in events.desktop.windows.values() {
            let fractional = window.fractional.as_ref().unwrap().id().protocol_id();
            host.peer.write_all(&fractional.to_ne_bytes())?;
            host.peer.write_all(&(12u32 << 16).to_ne_bytes())?;
            host.peer.write_all(&scale.to_ne_bytes())?;
        }
        events.queue.blocking_dispatch(&mut events.desktop)?;
        for (id, window) in &mut events.desktop.windows {
            let next = window.present_if_due(&events.windows.compositor, &events.windows.qh)?;
            if id == &limited && scale == 180 {
                assert!(next.is_none());
                assert!(
                    window
                        .present_if_due(&events.windows.compositor, &events.windows.qh)?
                        .is_none()
                );
                assert!(window.full_damage);
            } else {
                assert!(next.is_some());
                let slot = window.slots[1 - window.next_slot].as_ref().unwrap();
                host.peer
                    .write_all(&slot.handle.id().protocol_id().to_ne_bytes())?;
                host.peer.write_all(&(8u32 << 16).to_ne_bytes())?;
            }
        }
        assert_eq!(events.desktop.windows[&limited].commits, expected_limited);
        assert_eq!(
            events.desktop.windows[&unlimited].commits,
            expected_unlimited
        );
    }
    Ok(())
}

#[test]
fn windowless_application_drains_messages_from_a_disconnected_worker() -> anyhow::Result<()> {
    let mut host = fixture::Host::new()?;
    let app = WaylandApplication(Rc::downgrade(&host.events.windows));
    let received = Rc::new(RefCell::new(Vec::new()));
    let ui_thread = std::thread::current().id();
    let sender = app.channel(128, {
        let received = received.clone();
        move |app, message| {
            assert_eq!(std::thread::current().id(), ui_thread);
            assert!(app.factory().is_ok());
            received.borrow_mut().push(message);
        }
    })?;
    std::thread::spawn(move || {
        for i in 0..128 {
            sender.try_send(i).unwrap();
        }
    })
    .join()
    .unwrap();
    host.events.dispatch()?;
    assert_eq!(*received.borrow(), (0..128).collect::<Vec<_>>());
    Ok(())
}

#[test]
fn lock_surfaces_follow_output_hotplug_and_fit_large_outputs() -> anyhow::Result<()> {
    let budget = 3840 * 2160;
    let wayland = Wayland {
        shell_cpu_pixel_budget: Some(budget),
        ..Default::default()
    };
    let mut host = fixture::Host::configured(&wayland, &["wl_output"], &[])?;
    let events = &mut host.events;
    let globals = events.windows.globals.as_ref().unwrap();
    let registry = globals.registry().id().protocol_id();
    fixture::advertise(
        &mut host.peer,
        registry,
        20,
        "ext_session_lock_manager_v1",
        1,
    )?;
    fixture::advertise(&mut host.peer, registry, 21, "wl_output", 3)?;
    events.queue.blocking_dispatch(&mut events.desktop)?;
    let app = WaylandApplication(Rc::downgrade(&events.windows));
    let built = Rc::new(RefCell::new(Vec::new()));
    app.lock_session(
        {
            let built = built.clone();
            move |id, _| {
                built.borrow_mut().push(id);
                Ok(Box::new(Redraw::default()))
            }
        },
        |_| {},
    )?;
    events.windows.locks.sync_outputs(globals);
    let mut first = events.windows.pending.borrow_mut().pop().unwrap();
    first.resize(Size {
        width: px(3840.),
        height: px(2160.),
    });
    assert!(first.mapping.configure());
    first.present_if_due(&events.windows.compositor, &events.windows.qh)?;
    assert_eq!(first.commits, 1);
    let size = first.buffer_size.unwrap();
    assert_eq!((size.width, size.height), (3840, 2160));

    first.resize(Size {
        width: px(7680.),
        height: px(4320.),
    });
    let Role::Lock { raster_scale, .. } = first.role else {
        unreachable!()
    };
    let buffer = first.buffer_size.unwrap();
    assert!(u64::from(buffer.width) * u64::from(buffer.height) <= budget);
    assert!(
        first
            .view
            .buffer_size(raster_scale + 1, first.size)?
            .is_none()
    );

    fixture::advertise(&mut host.peer, registry, 22, "wl_output", 3)?;
    events.queue.blocking_dispatch(&mut events.desktop)?;
    events.windows.locks.sync_outputs(globals);
    let second = events.windows.pending.borrow_mut().pop().unwrap();
    host.peer.write_all(&registry.to_ne_bytes())?;
    host.peer.write_all(&((12u32 << 16) | 1).to_ne_bytes())?;
    host.peer.write_all(&21u32.to_ne_bytes())?;
    events.queue.blocking_dispatch(&mut events.desktop)?;
    events.windows.locks.sync_outputs(globals);
    assert_eq!(*built.borrow(), [21, 22]);
    assert!(!first.life.is_open() && second.life.is_open());
    first.destroy();
    second.destroy();
    Ok(())
}

#[test]
fn toplevel_follows_integer_outputs_when_scaling_extensions_are_incomplete() -> anyhow::Result<()> {
    use wayland_client::{
        Dispatch,
        protocol::{wl_output, wl_surface},
    };
    for omitted in [
        &["wp_viewporter", "wp_fractional_scale_manager_v1"][..],
        &["wp_fractional_scale_manager_v1"],
        &["wp_viewporter"],
    ] {
        let mut host = fixture::Host::without(omitted)?;
        let logical = WindowOptions::new("Scale").size(px(80.), px(40.));
        let pixels = solor::raster::DeviceSize {
            width: 80,
            height: 40,
        };
        let output = host.desktop().outputs.as_ref().unwrap().0[&8].0.clone();
        host.deliver(&output, wl_output::Event::Scale { factor: 2 });
        for (options, logical_at_2x, device_at_2x) in [
            (logical, 80., 160),
            (logical.fixed_content_size(pixels), 40., 80),
        ] {
            host.events
                .windows
                .open(Request::Toplevel(options), None, |_| {
                    Ok(Box::new(Redraw::default()))
                })?;
            let id = host.install_pending();
            let surface = host.events.desktop.windows[&id].surface.clone();
            for (event, logical_width, device_width) in [
                (
                    wl_surface::Event::Enter {
                        output: output.clone(),
                    },
                    logical_at_2x,
                    device_at_2x,
                ),
                (
                    wl_surface::Event::Leave {
                        output: output.clone(),
                    },
                    80.,
                    80,
                ),
            ] {
                Desktop::event(
                    &mut host.events.desktop,
                    &surface,
                    event,
                    &(),
                    &host.events.connection,
                    &host.events.windows.qh,
                );
                let window = &host.events.desktop.windows[&id];
                assert_eq!(window.size.width, px(logical_width));
                assert_eq!(window.buffer_size.unwrap().width, device_width);
            }
        }
    }
    Ok(())
}

#[test]
fn window_state_is_published_once_per_confirmed_change() -> anyhow::Result<()> {
    use solor::platform::WindowState;
    use wayland_client::Dispatch;
    use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel};

    let mut host = fixture::Host::new()?;
    let events = &mut host.events;
    let factory = &events.windows;
    let handle = factory.open(Request::Toplevel(WindowOptions::new("State")), None, |_| {
        Ok(Box::new(Redraw::default()))
    })?;
    let window = factory.pending.take().pop().unwrap();
    let id = window.surface.id();
    let Role::Toplevel { top, surface, .. } = &window.role else {
        unreachable!()
    };
    let (top, xdg) = (top.clone(), surface.clone());
    events.desktop.windows.insert(id.clone(), window);
    let updates = Rc::new(RefCell::new(Vec::new()));
    let _subscription = handle.observe_state({
        let updates = updates.clone();
        let handle = handle.clone();
        move |state| {
            assert_eq!(handle.state(), Some(state));
            updates.borrow_mut().push(state);
        }
    });
    let active = xdg_toplevel::State::Activated as u32;
    let max = xdg_toplevel::State::Maximized as u32;
    let full = xdg_toplevel::State::Fullscreen as u32;
    for (serial, (request, flags, width, height)) in [
        (None, vec![active], 80, 40),
        (None, vec![active, max], 80, 40),
        (None, vec![active, max], 80, 40),
        (Some(true), vec![full], 320, 200),
        (None, vec![full], 640, 400),
        (Some(false), vec![active], 0, 60),
    ]
    .into_iter()
    .enumerate()
    {
        let old = handle.state();
        if let Some(fullscreen) = request {
            handle.set_fullscreen(fullscreen)?;
        }
        Desktop::event(
            &mut events.desktop,
            &top,
            xdg_toplevel::Event::Configure {
                width,
                height,
                states: flags.into_iter().flat_map(u32::to_ne_bytes).collect(),
            },
            &id,
            &events.connection,
            &factory.qh,
        );
        assert_eq!(handle.state(), old);
        Desktop::event(
            &mut events.desktop,
            &xdg,
            xdg_surface::Event::Configure {
                serial: serial as u32 + 1,
            },
            &id,
            &events.connection,
            &factory.qh,
        );
    }
    assert_eq!(
        &*updates.borrow(),
        &[
            WindowState {
                active: true,
                ..Default::default()
            },
            WindowState {
                active: true,
                maximized: true,
                fullscreen: false
            },
            WindowState {
                fullscreen: true,
                ..Default::default()
            },
            WindowState {
                active: true,
                ..Default::default()
            },
        ]
    );
    let size = events.desktop.windows[&id].size;
    assert_eq!((size.width, size.height), (px(80.), px(60.)));
    // The second request cancels an unconfirmed maximize, even though
    // the compositor still reports normal bounds.
    let confirmed = handle.state();
    handle.set_maximized(true)?;
    handle.set_maximized(false)?;
    handle.minimize()?;
    assert_eq!(handle.state(), confirmed);
    assert_eq!(updates.borrow().len(), 4);
    events.connection.flush()?;
    host.peer.set_nonblocking(true)?;
    use xdg_toplevel::{
        REQ_SET_FULLSCREEN_OPCODE, REQ_SET_MAXIMIZED_OPCODE, REQ_SET_MINIMIZED_OPCODE,
        REQ_UNSET_FULLSCREEN_OPCODE, REQ_UNSET_MAXIMIZED_OPCODE,
    };
    let requests: Vec<_> = host
        .drain_wire_packets()
        .into_iter()
        .filter(|(object, opcode, _)| {
            *object == top.id().protocol_id()
                && matches!(
                    *opcode,
                    REQ_SET_FULLSCREEN_OPCODE
                        | REQ_UNSET_FULLSCREEN_OPCODE
                        | REQ_SET_MAXIMIZED_OPCODE
                        | REQ_UNSET_MAXIMIZED_OPCODE
                        | REQ_SET_MINIMIZED_OPCODE
                )
        })
        .map(|(_, opcode, payload)| (opcode, payload))
        .collect();
    assert_eq!(
        requests,
        [
            (REQ_SET_FULLSCREEN_OPCODE, 0u32.to_ne_bytes().to_vec()),
            (REQ_UNSET_FULLSCREEN_OPCODE, Vec::new()),
            (REQ_SET_MAXIMIZED_OPCODE, Vec::new()),
            (REQ_UNSET_MAXIMIZED_OPCODE, Vec::new()),
            (REQ_SET_MINIMIZED_OPCODE, Vec::new()),
        ]
    );
    Ok(())
}

#[test]
fn native_and_title_bar_close_requests_share_the_modal_confirmation() -> anyhow::Result<()> {
    use solor::platform::WindowControl;
    use wayland_client::Dispatch;
    use wayland_protocols::xdg::shell::client::xdg_toplevel;

    let mut host = fixture::Host::new()?;
    let events = &mut host.events;
    let app = WaylandApplication(Rc::downgrade(&events.windows));
    let parent = app.open_window(WindowOptions::new("Workspace"), Box::new(Redraw::default()))?;
    let window = events.windows.pending.take().pop().unwrap();
    let id = window.surface.id();
    let Role::Toplevel { top, .. } = &window.role else {
        unreachable!()
    };
    let top = top.clone();
    events.desktop.windows.insert(id.clone(), window);
    let dialog = Rc::new(RefCell::new(None));
    parent.set_close_guard({
        let parent = parent.clone();
        let dialog = dialog.clone();
        move || {
            let modal = app
                .open_window(
                    WindowOptions::new("Confirm").modal_for(&parent),
                    Box::new(Redraw::default()),
                )
                .unwrap();
            assert!(dialog.replace(Some(modal)).is_none());
            false
        }
    });

    for _ in 0..2 {
        Desktop::event(
            &mut events.desktop,
            &top,
            xdg_toplevel::Event::Close,
            &id,
            &events.connection,
            &events.windows.qh,
        );
    }
    dialog.take().unwrap().close();
    assert!(parent.is_open());
    let window = events.desktop.windows.get_mut(&id).unwrap();
    window.window_control(WindowControl::Close, None);
    let confirmation = dialog.take().unwrap();
    assert!(confirmation.is_open() && parent.is_open());
    parent.close();
    assert!(!confirmation.is_open() && !parent.is_open());
    Ok(())
}

#[test]
fn surface_extension_uses_panel_content_and_dispatches_without_redraw() -> anyhow::Result<()> {
    use crate::layer_shell::{Anchor, Layer};
    use wayland_client::{Dispatch, protocol::wl_callback};

    struct Idle(Instant);
    impl WindowHandler<Rgba8> for Idle {
        fn event(&mut self, _: WindowEvent) -> anyhow::Result<EventResponse> {
            Ok(Default::default())
        }
        fn next_redraw(&self) -> Option<Instant> {
            Some(self.0)
        }
        fn frame(&mut self, _: Size, _: RasterScale) -> anyhow::Result<RasterFrame<'_>> {
            anyhow::bail!("unexpected redraw or timeout waiting for extension event")
        }
    }

    struct Probe {
        window: WindowHandle,
        callback: u32,
        received: Rc<Cell<u32>>,
    }
    impl Dispatch<wl_callback::WlCallback, ()> for Probe {
        fn event(
            state: &mut Self,
            _: &wl_callback::WlCallback,
            event: wl_callback::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            if let wl_callback::Event::Done { callback_data } = event {
                state.received.set(callback_data);
                state.window.close();
            }
        }
    }

    let mut host =
        fixture::Host::with_globals(&[], &[("zwlr_layer_shell_v1", 4), ("wl_subcompositor", 1)])?;
    let handle = host.application().build_layer_surface(
        LayerShellOptions {
            movable: true,
            anchor: Anchor::Top,
            width: Some(px(120.)),
            height: Some(px(32.)),
            ..LayerShellOptions::new("panel", Layer::Top)
        },
        |_| {
            Ok(Box::new(Idle(
                Instant::now() + std::time::Duration::from_secs(2),
            )))
        },
    )?;
    let id = host.install_pending();
    let window = host.desktop().windows.get_mut(&id).unwrap();
    window.mapping = Mapping::Mapped;
    window.full_damage = false;
    window.dirty = false;
    let content = window.floating.as_ref().unwrap().content.id();
    let received = Rc::new(Cell::new(0));
    let probe = handle.attach_wayland_extension(|wl| {
        assert_eq!(wl.surface.id(), content);
        Ok(Probe {
            window: handle.clone(),
            callback: wl.surface.frame(wl.queue, ()).id().protocol_id(),
            received: received.clone(),
        })
    })?;
    handle.request_wayland_commit();
    handle.request_wayland_commit();
    let callback = probe.update(|state| state.callback)?;
    for word in [callback, 12 << 16, 42] {
        host.peer.write_all(&word.to_ne_bytes())?;
    }
    host.events.dispatch()?;
    assert_eq!(received.get(), 42);
    assert!(probe.update(|_| ()).is_err());
    host.peer.set_nonblocking(true)?;
    let commits: Vec<_> = host
        .drain_wire_packets()
        .into_iter()
        .filter(|(sender, op, _)| {
            *op == 6 && [id.protocol_id(), content.protocol_id()].contains(sender)
        })
        .map(|(sender, _, _)| sender)
        .collect();
    assert_eq!(commits, [content.protocol_id(), id.protocol_id()]);
    Ok(())
}
