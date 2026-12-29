use super::*;
use solor::{
    keyboard::{Key, KeyState},
    layout::{Origin, Size},
    platform::{
        DragSourceWindowPolicy, PlatformDragSession, SystemDragEnd, SystemDragEvent, SystemDragId,
        SystemDragOptions, SystemDragResponse, SystemDragSession,
    },
    pointer::{PointerButton, PointerId, PointerInput},
    px,
};
use std::io;
use windows_sys::Win32::Foundation::POINT;

type Handler = dyn FnMut(SystemDragEvent) -> SystemDragResponse;
type Completion = Box<dyn FnOnce(SystemDragEnd)>;

#[derive(Default)]
pub(super) struct TargetHandler(RefCell<Weak<RefCell<Box<Handler>>>>);

impl TargetHandler {
    pub fn set(&self, handler: Box<Handler>) -> WindowSubscription {
        let callback = Rc::new(RefCell::new(handler));
        self.0.replace(Rc::downgrade(&callback));
        WindowSubscription::new(move || drop(callback))
    }

    fn send(&self, event: SystemDragEvent) -> bool {
        let listener = self.0.borrow().upgrade();
        listener.is_some_and(|f| f.borrow_mut()(event).accept)
    }
}

#[derive(Default)]
pub(super) struct Drags {
    next: Cell<u64>,
    current: RefCell<Option<Rc<Session>>>,
}

struct Session {
    id: SystemDragId,
    source: WindowHandle,
    pointer: PointerId,
    point: Cell<POINT>,
    hidden: bool,
    icon: Option<WindowHandle>,
    size: Cell<Size>,
    hotspot: Cell<Origin>,
    target: RefCell<Option<WindowHandle>>,
    finish: RefCell<Option<Completion>>,
    pending: Cell<bool>,
    released: Cell<bool>,
    cancelled: Cell<bool>,
    waker: Waker,
}

impl PlatformDragSession for Session {
    fn id(&self) -> SystemDragId {
        self.id
    }
    fn is_active(&self) -> bool {
        self.finish.borrow().is_some()
    }
    fn update_icon(&self, size: Size, hotspot: Origin) -> io::Result<()> {
        self.size.set(size);
        self.hotspot.set(hotspot);
        self.pending.set(true);
        self.waker.wake_by_ref();
        Ok(())
    }
    fn set_icon_visible(&self, visible: bool) -> io::Result<()> {
        if let Some(icon) = &self.icon {
            icon.set_visible(visible)?;
        }
        Ok(())
    }
    fn request_icon_redraw(&self) {
        if let Some(icon) = &self.icon {
            icon.request_redraw();
        }
    }
    fn cancel(&self) {
        self.cancelled.set(true);
        self.waker.wake_by_ref();
    }
}

impl WindowsApplication {
    /// Starts an application-local drag from a primary mouse, touch or pen press.
    pub fn start_system_drag(
        &self,
        source: &WindowHandle,
        options: SystemDragOptions,
        icon: Option<Box<dyn WindowHandler<Rgba8>>>,
        on_end: impl FnOnce(SystemDragEnd) + 'static,
    ) -> Result<SystemDragSession> {
        let runtime = self.0.upgrade().context("application has exited")?;
        let drags = &runtime.drags;
        ensure!(drags.current.borrow().is_none(), "a drag is already active");
        let (pointer, point) = source
            .with_platform_window::<Window, _>(|w| {
                if !w.belongs_to(self)
                    || !w.is_open()
                    || w.blocked()
                    || w.native.pointer_locked()
                    || w.file_drag.borrow().is_some()
                {
                    return None;
                }
                let (id, point) = w.native.drag_start(w.drag_pointer.get())?;
                (id != input::MOUSE || file_drag::can_drag(w)).then_some((id, point))
            })
            .flatten()
            .context("drag requires a captured primary pointer press")?;
        let size = options.icon_size.unwrap_or(Size {
            width: px(160.),
            height: px(48.),
        });
        let hotspot = options.icon_hotspot;
        let hidden = options.source_window == DragSourceWindowPolicy::HideWhileNative;
        let icon = if let Some(handler) = icon {
            let options = WindowOptions::new("")
                .size(size.width, size.height)
                .transparent()
                .without_decorations()
                .always_on_top()
                .skip_taskbar(true)
                .resizable(false);
            Some(self.open::<Rgba8>(options, Role::DragIcon, |w, _| {
                w.native.move_icon(size, hotspot, point)?;
                Ok(handler)
            })?)
        } else {
            None
        };
        if hidden
            && let Err(error) = source
                .with_platform_window::<Window, _>(|w| w.native.cloak(true))
                .context("source closed")
                .and_then(|r| r)
        {
            if let Some(icon) = icon {
                icon.close();
            }
            return Err(error);
        }
        let id = SystemDragId::new(drags.next.get().wrapping_add(1));
        drags.next.set(id.as_u64());
        let drag = Rc::new(Session {
            id,
            source: source.clone(),
            pointer,
            point: Cell::new(point),
            hidden,
            icon,
            size: Cell::new(size),
            hotspot: Cell::new(hotspot),
            target: RefCell::default(),
            finish: RefCell::new(Some(Box::new(on_end))),
            pending: Cell::new(true),
            released: Cell::default(),
            cancelled: Cell::default(),
            waker: runtime.waker.clone(),
        });
        let handle =
            SystemDragSession::new(id, Rc::downgrade(&drag) as Weak<dyn PlatformDragSession>);
        drags.current.replace(Some(drag));
        source.with_platform_window::<Window, _>(|w| w.native.enqueue(Event::BeginDrag(pointer)));
        runtime.waker.wake_by_ref();
        Ok(handle)
    }
}

impl Drags {
    pub fn active(&self) -> bool {
        self.current.borrow().is_some()
    }

    pub fn consume(&self, source: &Rc<Window>, event: &WindowEvent) -> bool {
        let current = self.current.borrow();
        let Some(drag) = current.as_ref() else {
            return false;
        };
        if source.handle() != drag.source {
            return false;
        }
        match event {
            WindowEvent::Pointer(
                PointerInput::Move(s) | PointerInput::Up(s, PointerButton::Primary),
            ) if s.id == drag.pointer => {
                if let Some(point) = source.native.screen_point(s.position) {
                    drag.point.set(point);
                    drag.pending.set(true);
                    if matches!(event, WindowEvent::Pointer(PointerInput::Up(..))) {
                        drag.released.set(true);
                    }
                } else {
                    drag.cancel();
                }
            }
            WindowEvent::Key(key) if key.key == Key::Escape && key.state == KeyState::Down => {
                drag.cancel()
            }
            WindowEvent::Pointer(PointerInput::Cancel(id)) if *id == drag.pointer => drag.cancel(),
            WindowEvent::KeyboardFocus(false) => {
                drag.cancel();
                return false;
            }
            _ => return false,
        }
        true
    }

    pub fn update(&self, windows: &[file_drop::RegisteredWindow]) {
        let Some(drag) = self.current.borrow().clone() else {
            return;
        };
        let end = if drag.cancelled.get() || !drag.source.is_open() {
            SystemDragEnd::Cancelled
        } else if drag.pending.take() || drag.released.get() {
            let point = drag.point.get();
            let hit = NativeWindow::drag_target(windows, point);
            if let Some(icon) = &drag.icon {
                icon.with_platform_window::<Window, _>(|w| {
                    if let Err(e) = w
                        .native
                        .move_icon(drag.size.get(), drag.hotspot.get(), point)
                    {
                        log::warn!("Unable to position drag icon: {e}");
                    }
                });
            }
            let result = drag.route(hit);
            match result {
                Some(end @ SystemDragEnd::Dropped { .. }) => end,
                _ if drag.cancelled.get() || !drag.source.is_open() => SystemDragEnd::Cancelled,
                Some(end) => end,
                None => return,
            }
        } else {
            return;
        };
        self.current.take();
        let callback = drag.finish.take();
        if !matches!(end, SystemDragEnd::Dropped { .. }) {
            drag.leave();
        }
        if let Some(icon) = &drag.icon {
            icon.close();
        }
        drag.source.with_platform_window::<Window, _>(|w| {
            if drag.hidden
                && let Err(e) = w.native.cloak(false)
            {
                log::error!("Failed to restore drag source: {e}");
            }
            if drag.pointer == input::MOUSE && !drag.released.get() {
                w.native.release_mouse();
            }
        });
        if let Some(f) = callback {
            f(end);
        }
    }
}

impl Session {
    fn leave(&self) {
        if let Some(old) = self.target.take() {
            old.with_platform_window::<Window, _>(|w| {
                w.drag_target.send(SystemDragEvent::Leave {
                    id: self.id,
                    source: self.source.clone(),
                })
            });
        }
    }

    fn route(&self, hit: Option<(Rc<Window>, Origin)>) -> Option<SystemDragEnd> {
        let id = self.id;
        let target = hit.as_ref().map(|(w, _)| w.handle());
        let changed = *self.target.borrow() != target;
        if changed {
            self.leave();
            self.target.replace(target);
        }
        let released = self.released.get();
        if let Some((w, position)) = hit.filter(|(w, _)| w.is_open()) {
            let source = self.source.clone();
            let accepted = w.drag_target.send(if changed {
                SystemDragEvent::Enter {
                    id,
                    source,
                    position,
                }
            } else {
                SystemDragEvent::Move {
                    id,
                    source,
                    position,
                }
            });
            if released
                && accepted
                && !self.cancelled.get()
                && w.is_open()
                && self.source.is_open()
                && w.drag_target.send(SystemDragEvent::Drop {
                    id,
                    source: self.source.clone(),
                    position,
                })
            {
                return Some(SystemDragEnd::Dropped {
                    target: w.handle(),
                    position,
                });
            }
        }
        released.then_some(SystemDragEnd::Unaccepted)
    }
}
