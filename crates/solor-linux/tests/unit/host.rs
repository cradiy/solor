//! Socket-backed windows using the production registry, protocols and window factory.
use super::*;
use crate::wayland::wake::EventWake;
use std::{
    io::{Read, Write},
    os::unix::net::UnixStream,
    sync::Arc,
};
use wayland_client::Dispatch;

pub(in crate::wayland) struct Host {
    pub(super) events: EventLoop,
    pub(in crate::wayland) peer: UnixStream,
}

impl Host {
    pub(in crate::wayland) fn new() -> anyhow::Result<Self> {
        Self::without(&["wl_output"])
    }

    pub(super) fn without(omitted: &'static [&'static str]) -> anyhow::Result<Self> {
        Self::with_globals(omitted, &[])
    }

    pub(in crate::wayland) fn with_globals(
        omitted: &'static [&'static str],
        extra: &[(&str, u32)],
    ) -> anyhow::Result<Self> {
        Self::configured(&Wayland::default(), omitted, extra)
    }

    pub(in crate::wayland) fn configured(
        wayland: &Wayland,
        omitted: &'static [&'static str],
        extra: &[(&str, u32)],
    ) -> anyhow::Result<Self> {
        let (socket, mut peer) = UnixStream::pair()?;
        let extra: Vec<(String, u32)> = extra
            .iter()
            .map(|(iface, version)| ((*iface).to_owned(), *version))
            .collect();
        let registry = std::thread::spawn(move || -> io::Result<_> {
            // Answer wl_display.get_registry and the initial wl_display.sync.
            let mut requests = [0; 24];
            peer.read_exact(&mut requests)?;
            let registry_id = &requests[8..12];
            let mut next_name = 1u32;
            for (interface, version) in [
                ("wl_compositor", 4u32),
                ("wl_shm", 1),
                ("wp_viewporter", 1),
                ("wp_fractional_scale_manager_v1", 1),
                ("zwp_text_input_manager_v3", 1),
                ("wl_seat", 5),
                ("xdg_wm_base", 1),
                ("wl_output", 3),
                ("xdg_activation_v1", 1),
            ] {
                if omitted.contains(&interface) {
                    next_name += 1;
                    continue;
                }
                advertise(
                    &mut peer,
                    u32::from_ne_bytes(registry_id.try_into().unwrap()),
                    next_name,
                    interface,
                    version,
                )?;
                next_name += 1;
            }
            for (interface, version) in extra {
                advertise(
                    &mut peer,
                    u32::from_ne_bytes(registry_id.try_into().unwrap()),
                    next_name,
                    &interface,
                    version,
                )?;
                next_name += 1;
            }
            peer.write_all(&requests[20..24])?;
            peer.write_all(&(12u32 << 16).to_ne_bytes())?;
            peer.write_all(&0u32.to_ne_bytes())?;
            Ok(peer)
        });
        let mut events = EventLoop::new(wayland, Connection::from_socket(socket)?, false)?;
        Rc::get_mut(&mut events.windows)
            .expect("unique host factory")
            .connect_accessibility = false;
        Ok(Self {
            events,
            peer: registry.join().unwrap()?,
        })
    }

    pub(in crate::wayland) fn drain_wire_packets(&mut self) -> Vec<(u32, u16, Vec<u8>)> {
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            match self.peer.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => buf.extend_from_slice(&chunk[..n]),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) => panic!("read peer wire packets: {e}"),
            }
        }
        let mut packets = Vec::new();
        let mut pos = 0;
        while pos + 8 <= buf.len() {
            let object_id = u32::from_ne_bytes(buf[pos..pos + 4].try_into().unwrap());
            let word = u32::from_ne_bytes(buf[pos + 4..pos + 8].try_into().unwrap());
            let size = (word >> 16) as usize;
            let opcode = (word & 0xffff) as u16;
            assert!(size >= 8 && pos + size <= buf.len());
            packets.push((object_id, opcode, buf[pos + 8..pos + size].to_vec()));
            pos += size;
        }
        assert_eq!(pos, buf.len());
        packets
    }

    pub(in crate::wayland) fn open_toplevel(
        &mut self,
        options: WindowOptions<'_>,
        view: impl WindowHandler<Rgba8> + 'static,
    ) -> anyhow::Result<(ObjectId, WindowHandle)> {
        let handle = self.application().open_window(options, Box::new(view))?;
        Ok((self.install_pending(), handle))
    }

    pub(in crate::wayland) fn sync_app_menus(&mut self) -> anyhow::Result<()> {
        let registrar_changed = self.events.desktop.app_menus.take_registrar_changed();
        let globals_dirty = self.events.desktop.app_menus.take_globals_dirty();
        for (window_key, action_id) in self.events.desktop.app_menus.take_actions() {
            if let Some(window) = self.events.desktop.windows.values().find(|window| {
                window
                    .app_menu
                    .as_ref()
                    .is_some_and(|menu| menu.key() == window_key)
            }) && window.life.is_open()
                && !window.life.blocked()
            {
                window.life.notify_app_menu_action(action_id);
            }
        }
        let qh = self.events.queue.handle();
        let wake = &self.events.windows.wake;
        for window in self.events.desktop.windows.values_mut() {
            if window.life.is_open() {
                let pending = window.life.take_app_menu_update();
                if pending.is_some() || registrar_changed.is_some() || globals_dirty {
                    window.sync_app_menu(&mut self.events.desktop.app_menus, wake, pending, &qh);
                }
            }
        }
        self.events.connection.flush()?;
        Ok(())
    }

    pub(in crate::wayland) fn queue_handle(&self) -> QueueHandle<Desktop> {
        self.events.queue.handle()
    }

    pub(in crate::wayland) fn connection(&self) -> &Connection {
        &self.events.connection
    }

    pub(in crate::wayland) fn wake(&self) -> &Arc<EventWake> {
        &self.events.windows.wake
    }

    pub(in crate::wayland) fn open(
        &mut self,
        view: impl WindowHandler<Rgba8> + 'static,
    ) -> anyhow::Result<ObjectId> {
        let factory = &self.events.windows;
        factory.open(Request::Popup(Box::new(|_| Ok(Box::new(())))), None, |_| {
            Ok(Box::new(view))
        })?;
        Ok(self.install_pending())
    }

    pub(in crate::wayland) fn application(&self) -> WaylandApplication {
        WaylandApplication(Rc::downgrade(&self.events.windows))
    }

    pub(in crate::wayland) fn install_pending(&mut self) -> ObjectId {
        let pending = self.events.windows.pending.take();
        let id = pending.last().unwrap().surface.id();
        for window in pending {
            self.events
                .desktop
                .windows
                .insert(window.surface.id(), window);
        }
        id
    }

    pub(in crate::wayland) fn desktop(&mut self) -> &mut Desktop {
        &mut self.events.desktop
    }

    pub(in crate::wayland) fn blocking_dispatch(&mut self) -> anyhow::Result<usize> {
        Ok(self
            .events
            .queue
            .blocking_dispatch(&mut self.events.desktop)?)
    }
    pub(in crate::wayland) fn deliver<P: Proxy>(&mut self, proxy: &P, event: P::Event)
    where
        Desktop: Dispatch<P, u32>,
    {
        Desktop::event(
            &mut self.events.desktop,
            proxy,
            event,
            proxy.data::<u32>().unwrap(),
            &self.events.connection,
            &self.events.windows.qh,
        );
    }
}

pub(super) fn advertise(
    peer: &mut UnixStream,
    registry_id: u32,
    name: u32,
    interface: &str,
    version: u32,
) -> io::Result<()> {
    let len = interface.len() + 1;
    let padded = len.next_multiple_of(4);
    let mut event = Vec::from(registry_id.to_ne_bytes());
    event.extend_from_slice(&(((20 + padded) as u32) << 16).to_ne_bytes());
    event.extend_from_slice(&name.to_ne_bytes());
    event.extend_from_slice(&(len as u32).to_ne_bytes());
    event.extend_from_slice(interface.as_bytes());
    event.resize(16 + padded, 0);
    event.extend_from_slice(&version.to_ne_bytes());
    peer.write_all(&event)
}
