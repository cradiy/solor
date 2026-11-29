//! Window activation through xdg-activation-v1.
use std::{cell::RefCell, rc::Rc};

use solor::platform::PlatformWindow;

use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle,
    backend::ObjectId,
    delegate_noop,
    globals::GlobalList,
    protocol::{wl_seat::WlSeat, wl_surface::WlSurface},
};
use wayland_protocols::xdg::activation::v1::client::{
    xdg_activation_token_v1::{self, XdgActivationTokenV1},
    xdg_activation_v1::XdgActivationV1,
};

use super::{Desktop, Mapping};

/// Wayland activation token exchange for desktop launchers and notification services.
pub trait WaylandWindowExt {
    /// Requests a token from the user input currently being dispatched to this window.
    /// The UI-thread callback receives `None` when no token is available.
    fn request_activation_token(&self, reply: impl FnOnce(Option<String>) + 'static);

    /// Submits a received token for this toplevel or its active modal dialog once mapped.
    /// The compositor decides whether to grant focus.
    fn activate_with_token(&self, token: String);
}

const MAX_EXPORTED_TOKENS: usize = 16;

struct ExportedToken {
    request: XdgActivationTokenV1,
    reply: Box<dyn FnOnce(Option<String>)>,
}

pub(super) struct Activation {
    manager: XdgActivationV1,
    queue: QueueHandle<Desktop>,
    input: RefCell<Option<Input>>,
    pending: RefCell<Option<(ObjectId, Token)>>,
    exported: RefCell<Vec<ExportedToken>>,
}

impl Drop for Activation {
    fn drop(&mut self) {
        for token in self.exported.get_mut().drain(..) {
            token.request.destroy();
            (token.reply)(None);
        }
        self.manager.destroy();
    }
}

struct Input {
    surface: WlSurface,
    seat: WlSeat,
    serial: u32,
}

enum Token {
    Requested(XdgActivationTokenV1),
    Granted(String),
}

impl Drop for Token {
    fn drop(&mut self) {
        if let Self::Requested(token) = self {
            token.destroy();
        }
    }
}

impl Activation {
    pub(super) fn bind(globals: &GlobalList, queue: &QueueHandle<Desktop>) -> Option<Rc<Self>> {
        Some(Rc::new(Self {
            manager: globals.bind(queue, 1..=1, ()).ok()?,
            queue: queue.clone(),
            input: RefCell::default(),
            pending: RefCell::default(),
            exported: RefCell::default(),
        }))
    }

    pub(super) fn input(&self, surface: &WlSurface, seat: &WlSeat, serial: u32) -> impl Drop + '_ {
        struct Scope<'a>(&'a Activation);
        impl Drop for Scope<'_> {
            fn drop(&mut self) {
                self.0.input.take();
            }
        }
        self.input.replace(Some(Input {
            surface: surface.clone(),
            seat: seat.clone(),
            serial,
        }));
        Scope(self)
    }

    fn request(&self, id: &ObjectId, app_id: Option<&str>) {
        let token = self.manager.get_activation_token(&self.queue, ());
        if let Some(input) = self.input.borrow().as_ref() {
            token.set_surface(&input.surface);
            token.set_serial(input.serial, &input.seat);
        }
        if let Some(app_id) = app_id {
            token.set_app_id(app_id.to_owned());
        }
        token.commit();
        self.pending
            .replace(Some((id.clone(), Token::Requested(token))));
    }

    pub(super) fn request_token(&self, source: &ObjectId, reply: Box<dyn FnOnce(Option<String>)>) {
        let request = self
            .input
            .borrow()
            .as_ref()
            .filter(|input| {
                input.surface.id() == *source && self.exported.borrow().len() < MAX_EXPORTED_TOKENS
            })
            .map(|input| {
                let request = self.manager.get_activation_token(&self.queue, ());
                request.set_surface(&input.surface);
                request.set_serial(input.serial, &input.seat);
                request.commit();
                request
            });
        match request {
            Some(request) => self
                .exported
                .borrow_mut()
                .push(ExportedToken { request, reply }),
            None => reply(None),
        }
    }

    // The token and the target's first buffer commit can arrive in either order.
    pub(super) fn apply(&self, desktop: &Desktop) {
        let mut pending = self.pending.borrow_mut();
        if let Some((id, Token::Granted(token))) = pending.as_mut()
            && let Some(window) = desktop.windows.get(id)
            && window.mapping == Mapping::Mapped
            && window.life.is_open()
        {
            self.manager
                .activate(std::mem::take(token), &window.surface);
            pending.take();
        }
    }
}

pub(super) struct ActivationTarget {
    pub(super) activation: Rc<Activation>,
    pub(super) id: ObjectId,
    pub(super) app_id: Option<String>,
}

impl ActivationTarget {
    pub(super) fn request(&self) {
        self.activation.request(&self.id, self.app_id.as_deref());
    }

    pub(super) fn grant(&self, token: String) {
        self.activation
            .pending
            .replace(Some((self.id.clone(), Token::Granted(token))));
    }

    /// Keep the originating input serial and token if the target becomes blocked.
    pub(super) fn redirect_pending(&self, target: &Self) {
        if let Some((id, _)) = self.activation.pending.borrow_mut().as_mut()
            && *id == self.id
        {
            *id = target.id.clone();
        }
    }

    pub(super) fn cancel(&self) {
        let mut pending = self.activation.pending.borrow_mut();
        if pending.as_ref().is_some_and(|(id, _)| *id == self.id) {
            pending.take();
        }
    }
}

delegate_noop!(Desktop: ignore XdgActivationV1);

impl Dispatch<XdgActivationTokenV1, ()> for Desktop {
    fn event(
        desktop: &mut Self,
        proxy: &XdgActivationTokenV1,
        event: xdg_activation_token_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let (Some(activation), xdg_activation_token_v1::Event::Done { token }) =
            (&desktop.activation, event)
        else {
            return;
        };
        let exported = {
            let mut exported = activation.exported.borrow_mut();
            exported
                .iter()
                .position(|entry| entry.request == *proxy)
                .map(|index| exported.swap_remove(index))
        };
        if let Some(ExportedToken { request, reply }) = exported {
            request.destroy();
            reply((!token.is_empty()).then_some(token));
            return;
        }
        let mut pending = activation.pending.borrow_mut();
        let Some((_, state)) = pending.as_mut() else {
            return;
        };
        if !matches!(state, Token::Requested(current) if current == proxy) {
            return;
        }
        *state = Token::Granted(token);
    }
}
