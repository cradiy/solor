use super::Desktop;
use crate::wayland::{Window, WindowLife};
use std::rc::{Rc, Weak};
use wayland_client::{
    Connection, Dispatch, QueueHandle, delegate_noop, globals::GlobalList,
    protocol::wl_pointer::WlPointer,
};
use wayland_protocols::wp::{
    pointer_constraints::zv1::client::{
        zwp_locked_pointer_v1::{self, ZwpLockedPointerV1},
        zwp_pointer_constraints_v1::{Lifetime, ZwpPointerConstraintsV1},
    },
    relative_pointer::zv1::client::{
        zwp_relative_pointer_manager_v1::ZwpRelativePointerManagerV1,
        zwp_relative_pointer_v1::{self, ZwpRelativePointerV1},
    },
};

delegate_noop!(Desktop: ignore ZwpPointerConstraintsV1);
delegate_noop!(Desktop: ignore ZwpRelativePointerManagerV1);

pub(in crate::wayland) struct PointerLocks {
    constraints: ZwpPointerConstraintsV1,
    relative: ZwpRelativePointerManagerV1,
}

impl PointerLocks {
    pub(in crate::wayland) fn bind(
        globals: &GlobalList,
        qh: &QueueHandle<Desktop>,
    ) -> Option<Self> {
        let constraints: ZwpPointerConstraintsV1 = globals.bind(qh, 1..=1, ()).ok()?;
        let Ok(relative) = globals.bind(qh, 1..=1, ()) else {
            constraints.destroy();
            return None;
        };
        Some(Self {
            constraints,
            relative,
        })
    }

    pub(super) fn lock(
        &self,
        window: &Window,
        pointer: &WlPointer,
        qh: &QueueHandle<Desktop>,
    ) -> PointerLock {
        PointerLock {
            constraint: self.constraints.lock_pointer(
                &window.surface,
                pointer,
                None,
                Lifetime::Persistent,
                qh,
                (),
            ),
            relative: self.relative.get_relative_pointer(pointer, qh, ()),
            window: Rc::downgrade(&window.life),
            active: false,
        }
    }
}

impl Drop for PointerLocks {
    fn drop(&mut self) {
        self.constraints.destroy();
        self.relative.destroy();
    }
}

pub(super) struct PointerLock {
    constraint: ZwpLockedPointerV1,
    relative: ZwpRelativePointerV1,
    window: Weak<WindowLife>,
    pub(super) active: bool,
}

impl PointerLock {
    fn set_active(&mut self, active: bool) {
        if self.active != active {
            self.active = active;
            if let Some(window) = self.window.upgrade() {
                window.pointer_lock_changed(active);
            }
        }
    }
}

impl Drop for PointerLock {
    fn drop(&mut self) {
        self.constraint.destroy();
        self.set_active(false);
        self.relative.destroy();
    }
}

impl Dispatch<ZwpLockedPointerV1, ()> for Desktop {
    fn event(
        state: &mut Self,
        proxy: &ZwpLockedPointerV1,
        event: zwp_locked_pointer_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let Some(lock) = state
            .seats
            .iter_mut()
            .filter_map(|seat| seat.lock.as_mut())
            .find(|lock| &lock.constraint == proxy)
        {
            lock.set_active(matches!(event, zwp_locked_pointer_v1::Event::Locked));
        }
    }
}

impl Dispatch<ZwpRelativePointerV1, ()> for Desktop {
    fn event(
        state: &mut Self,
        proxy: &ZwpRelativePointerV1,
        event: zwp_relative_pointer_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let zwp_relative_pointer_v1::Event::RelativeMotion {
            dx_unaccel,
            dy_unaccel,
            ..
        } = event
        else {
            return;
        };
        if let Some(seat) = state.seats.iter().find(|seat| {
            seat.lock
                .as_ref()
                .is_some_and(|lock| lock.active && &lock.relative == proxy)
        }) && let Some(window) = seat.focus.as_ref().and_then(|id| state.windows.get(id))
            && window.mapping == crate::wayland::Mapping::Mapped
            && window.life.wants_pointer_lock()
        {
            window.life.relative_motion.notify([dx_unaccel, dy_unaccel]);
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/pointer_lock.rs"]
mod tests;
