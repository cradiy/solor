use super::{WindowLife, application::WindowFactory};
use anyhow::{Context, Result, ensure};
use solor::platform::WindowHandle;
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
    task::{Context as TaskContext, Poll, Waker},
};
use wayland_client::{
    Connection, EventQueue, Proxy, QueueHandle, globals::GlobalList,
    protocol::wl_surface::WlSurface,
};

/// Borrowed Wayland resources for attaching an application protocol to a window.
/// Solor owns the surface role, buffers, commits and socket reads. Bind only
/// additional protocol objects, using the supplied queue for their events.
/// Do not create a second instance of a single-owner protocol already used by Solor.
///
/// For example, a game can set a compositor content hint with the `client` and
/// `staging` features of `wayland-protocols`:
///
/// ```no_run
/// use solor::platform::WindowHandle;
/// use solor_linux::{WaylandExtension, WaylandWindowExt};
/// use wayland_client::delegate_noop;
/// use wayland_protocols::wp::content_type::v1::client::{
///     wp_content_type_manager_v1::WpContentTypeManagerV1,
///     wp_content_type_v1::{Type, WpContentTypeV1},
/// };
///
/// struct Hint(WpContentTypeV1);
/// delegate_noop!(Hint: ignore WpContentTypeManagerV1);
/// delegate_noop!(Hint: ignore WpContentTypeV1);
/// impl Drop for Hint {
///     fn drop(&mut self) {
///         self.0.destroy();
///     }
/// }
///
/// fn game_hint(window: &WindowHandle) -> anyhow::Result<WaylandExtension<Hint>> {
///     let hint = window.attach_wayland_extension(|wl| {
///         let manager: WpContentTypeManagerV1 = wl.globals.bind(wl.queue, 1..=1, ())?;
///         let object = manager.get_surface_content_type(wl.surface, wl.queue, ());
///         manager.destroy();
///         Ok(Hint(object))
///     })?;
///     hint.update(|hint| hint.0.set_content_type(Type::Game))?;
///     window.request_wayland_commit();
///     Ok(hint)
/// }
/// ```
pub struct WaylandSurface<'a, S> {
    /// The window's existing connection.
    pub connection: &'a Connection,
    /// Globals tracked by the application event loop.
    pub globals: &'a GlobalList,
    /// Surface carrying the pixels, including the child of a movable layer.
    pub surface: &'a WlSurface,
    /// Routes protocol events to the returned state on the UI thread.
    pub queue: &'a QueueHandle<S>,
}

/// A protocol state attached until this handle is dropped or the window closes.
/// Implement `Drop` on the state to send the extension objects' destructor requests.
#[must_use = "keep the extension while its protocol objects are in use"]
pub struct WaylandExtension<S: 'static> {
    window: WindowHandle,
    driver: Weak<RefCell<Driver<S>>>,
}

impl<S: 'static> WaylandExtension<S> {
    /// Borrows application state between dispatches. Returns an error if closed or
    /// called from inside the same protocol's event handler.
    pub fn update<R>(&self, update: impl FnOnce(&mut S) -> R) -> Result<R> {
        ensure!(self.window.is_open(), "Wayland window closed");
        let driver = self
            .driver
            .upgrade()
            .context("Wayland extension detached")?;
        let mut driver = driver
            .try_borrow_mut()
            .context("Wayland extension is busy")?;
        Ok(update(&mut driver.state))
    }
}

impl<S: 'static> Drop for WaylandExtension<S> {
    fn drop(&mut self) {
        let Some(driver) = self.driver.upgrade() else {
            return;
        };
        let source: Rc<dyn Source> = driver;
        self.window.with_platform_window(|life: &WindowLife| {
            if let Some(host) = life.extensions.get() {
                host.sources
                    .borrow_mut()
                    .retain(|entry| !Rc::ptr_eq(entry, &source));
            }
        });
    }
}

struct Driver<S> {
    state: S,
    queue: EventQueue<S>,
}

trait Source {
    fn dispatch(&self, waker: &Waker) -> Result<()>;
}

impl<S: 'static> Source for RefCell<Driver<S>> {
    fn dispatch(&self, waker: &Waker) -> Result<()> {
        let mut driver = self.borrow_mut();
        let Driver { state, queue } = &mut *driver;
        if let Poll::Ready(result) =
            queue.poll_dispatch_pending(&mut TaskContext::from_waker(waker), state)
        {
            match result? {}
        }
        Ok(())
    }
}

pub(super) struct Extensions {
    factory: Weak<WindowFactory>,
    surface: wayland_client::Weak<WlSurface>,
    sources: RefCell<Vec<Rc<dyn Source>>>,
    pub(super) commit: Cell<bool>,
}

impl Extensions {
    pub(super) fn new(factory: &Rc<WindowFactory>, surface: &WlSurface) -> Self {
        Self {
            factory: Rc::downgrade(factory),
            surface: surface.downgrade(),
            sources: RefCell::default(),
            commit: Cell::default(),
        }
    }

    pub(super) fn attach<S: 'static>(
        &self,
        window: WindowHandle,
        init: impl FnOnce(WaylandSurface<'_, S>) -> Result<S>,
    ) -> Result<WaylandExtension<S>> {
        let factory = self
            .factory
            .upgrade()
            .context("Wayland application closed")?;
        let surface = self.surface.upgrade()?;
        let connection = Connection::from_backend(
            surface
                .backend()
                .upgrade()
                .context("Wayland connection closed")?,
        );
        let queue = connection.new_event_queue();
        let state = init(WaylandSurface {
            connection: &connection,
            globals: factory
                .globals
                .as_ref()
                .context("Wayland globals unavailable")?,
            surface: &surface,
            queue: &queue.handle(),
        })?;
        ensure!(window.is_open(), "Wayland window closed during attachment");
        let driver = Rc::new(RefCell::new(Driver { state, queue }));
        let extension = WaylandExtension {
            window,
            driver: Rc::downgrade(&driver),
        };
        self.sources.borrow_mut().push(driver);
        factory.revisit.set(true);
        Ok(extension)
    }

    pub(super) fn dispatch(&self, waker: &Waker) -> Result<()> {
        if self.sources.borrow().is_empty() {
            return Ok(());
        }
        // A callback can close the window, detach another source or attach a new one.
        let pending: smallvec::SmallVec<[_; 2]> =
            self.sources.borrow().iter().map(Rc::downgrade).collect();
        for source in pending {
            if let Some(source) = source.upgrade() {
                source.dispatch(waker)?;
            }
        }
        Ok(())
    }

    pub(super) fn clear(&self) {
        drop(self.sources.take());
    }
}
