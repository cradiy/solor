mod dbusmenu;
#[cfg(feature = "tray")]
pub(super) use dbusmenu::shortcut_to_dbusmenu;
mod protocols;

use self::dbusmenu::{DbusMenuService, MenuStore};
use self::protocols::{
    afar_appmenu::{
        afar_appmenu_manager_v1::AfarAppmenuManagerV1,
        afar_appmenu_v1::{self, AfarAppmenuV1, Mode},
    },
    kde_appmenu::{
        org_kde_kwin_appmenu::OrgKdeKwinAppmenu,
        org_kde_kwin_appmenu_manager::OrgKdeKwinAppmenuManager,
    },
};
use super::{Desktop, Role, Window, wake::EventWake};
use solor::platform::{AppMenu, AppMenuPresentation};
use std::sync::{Arc, Mutex, Weak};
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle, WEnum, backend::ObjectId, delegate_noop,
    protocol::wl_registry::WlRegistry,
};

struct AfarManager {
    name: u32,
    proxy: AfarAppmenuManagerV1,
}

impl Drop for AfarManager {
    fn drop(&mut self) {
        self.proxy.destroy();
    }
}

struct KdeManager {
    name: u32,
    proxy: OrgKdeKwinAppmenuManager,
}

impl Drop for KdeManager {
    fn drop(&mut self) {
        if self.proxy.version() >= 2 {
            self.proxy.release();
        }
    }
}

#[derive(Default)]
pub(super) struct Managers {
    afar: Option<AfarManager>,
    kde: Option<KdeManager>,
    service: Option<DbusMenuService>,
    service_failed: bool,
    next_window_key: u64,
    globals_dirty: bool,
    #[cfg(test)]
    test_bus_name: Option<String>,
    #[cfg(test)]
    test_store: Option<Arc<Mutex<MenuStore>>>,
}

impl Managers {
    pub(super) fn allocate_window_key(&mut self) -> u64 {
        self.next_window_key = self.next_window_key.wrapping_add(1).max(1);
        self.next_window_key
    }

    pub(super) fn has_protocol(&self) -> bool {
        self.afar.is_some() || self.kde.is_some()
    }

    pub(super) fn take_globals_dirty(&mut self) -> bool {
        std::mem::take(&mut self.globals_dirty)
    }

    pub(super) fn take_registrar_changed(&self) -> Option<bool> {
        #[cfg(test)]
        if let Some(store) = &self.test_store {
            return store
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take_registrar_changed();
        }
        self.service.as_ref().and_then(|service| {
            service
                .store()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take_registrar_changed()
        })
    }

    pub(super) fn take_actions(&self) -> Vec<(u64, String)> {
        #[cfg(test)]
        if let Some(store) = &self.test_store {
            return store
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take_actions();
        }
        self.service
            .as_ref()
            .map(|service| {
                service
                    .store()
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .take_actions()
            })
            .unwrap_or_default()
    }

    fn registrar_active(&self) -> bool {
        #[cfg(test)]
        if let Some(store) = &self.test_store {
            return store
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .registrar_active();
        }
        self.service.as_ref().is_some_and(|service| {
            service
                .store()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .registrar_active()
        })
    }

    fn export(
        &mut self,
        ui_wake: &Arc<EventWake>,
        window_key: u64,
        object_path: &str,
        menu: &AppMenu,
    ) -> Option<String> {
        #[cfg(test)]
        if let (Some(bus_name), Some(store)) = (&self.test_bus_name, &self.test_store) {
            store
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .upsert(window_key, object_path, menu);
            return Some(bus_name.clone());
        }
        if self.service.is_none() {
            if self.service_failed {
                return None;
            }
            match DbusMenuService::start(ui_wake.clone()) {
                Ok(service) => self.service = Some(service),
                Err(error) => {
                    self.service_failed = true;
                    log::warn!("start session D-Bus app menu service: {error:#}");
                    return None;
                }
            }
        }
        let service = self.service.as_ref()?;
        service
            .store()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .upsert(window_key, object_path, menu);
        service.notify_layouts();
        Some(service.bus_name().to_owned())
    }

    fn unpublish(&self, object_path: &str) {
        if let Some(store) = self.store() {
            store
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(object_path);
        }
    }

    fn store(&self) -> Option<&Arc<Mutex<MenuStore>>> {
        #[cfg(test)]
        if let Some(store) = &self.test_store {
            return Some(store);
        }
        self.service.as_ref().map(DbusMenuService::store)
    }
}

impl Desktop {
    pub(super) fn bind_app_menu(
        &mut self,
        registry: &WlRegistry,
        name: u32,
        interface: &str,
        version: u32,
        qh: &QueueHandle<Self>,
    ) {
        if self.popup_only {
            return;
        }
        if self.app_menus.afar.is_none() && interface == AfarAppmenuManagerV1::interface().name {
            self.app_menus.afar = Some(AfarManager {
                name,
                proxy: registry.bind(name, version.min(1), qh, ()),
            });
            self.app_menus.globals_dirty = true;
        } else if self.app_menus.kde.is_none()
            && interface == OrgKdeKwinAppmenuManager::interface().name
        {
            self.app_menus.kde = Some(KdeManager {
                name,
                proxy: registry.bind(name, version.min(2), qh, ()),
            });
            self.app_menus.globals_dirty = true;
        }
    }

    pub(super) fn remove_app_menu_global(&mut self, name: u32) {
        if self.app_menus.afar.as_ref().is_some_and(|m| m.name == name) {
            self.app_menus.afar = None;
            self.app_menus.globals_dirty = true;
        }
        if self.app_menus.kde.as_ref().is_some_and(|m| m.name == name) {
            self.app_menus.kde = None;
            self.app_menus.globals_dirty = true;
        }
    }
}

delegate_noop!(Desktop: ignore AfarAppmenuManagerV1);
delegate_noop!(Desktop: ignore OrgKdeKwinAppmenuManager);
delegate_noop!(Desktop: ignore OrgKdeKwinAppmenu);

impl Dispatch<AfarAppmenuV1, ObjectId> for Desktop {
    fn event(
        state: &mut Self,
        proxy: &AfarAppmenuV1,
        event: afar_appmenu_v1::Event,
        surface_id: &ObjectId,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let afar_appmenu_v1::Event::Presentation { serial, mode } = event;
        let Some(window) = state.windows.get_mut(surface_id) else {
            return;
        };
        let Some(app_menu) = &window.app_menu else {
            return;
        };
        if let Some(PublishedBackend::Afar {
            proxy: active_proxy,
            active_serial,
            published,
            ..
        }) = &app_menu.backend
            && *active_proxy == *proxy
            && *active_serial == Some(serial)
        {
            let presentation = match mode {
                WEnum::Value(Mode::Global) if *published => AppMenuPresentation::Global,
                _ => AppMenuPresentation::Local,
            };
            window.life.set_app_menu_presentation(presentation);
        }
    }
}

enum PublishedBackend {
    Afar {
        proxy: AfarAppmenuV1,
        next_serial: u32,
        active_serial: Option<u32>,
        published: bool,
    },
    Kde {
        proxy: OrgKdeKwinAppmenu,
        published: bool,
    },
}

impl PublishedBackend {
    fn retire(self) {
        match self {
            Self::Afar { proxy, .. } => proxy.destroy(),
            Self::Kde { proxy, .. } => proxy.release(),
        }
    }
}

pub(super) struct WindowAppMenu {
    key: u64,
    object_path: String,
    desired: Option<AppMenu>,
    backend: Option<PublishedBackend>,
    store: Option<Weak<Mutex<MenuStore>>>,
}

impl WindowAppMenu {
    pub(super) fn new(key: u64) -> Self {
        Self {
            key,
            object_path: format!("/org/solor/Menu/{key}"),
            desired: None,
            backend: None,
            store: None,
        }
    }

    pub(super) fn key(&self) -> u64 {
        self.key
    }
}

impl Drop for WindowAppMenu {
    fn drop(&mut self) {
        if let Some(store) = self.store.as_ref().and_then(Weak::upgrade) {
            store
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&self.object_path);
        }
        if let Some(backend) = self.backend.take() {
            backend.retire();
        }
    }
}

impl Window {
    pub(super) fn sync_app_menu(
        &mut self,
        managers: &mut Managers,
        ui_wake: &Arc<EventWake>,
        pending_menu: Option<Option<AppMenu>>,
        qh: &QueueHandle<Desktop>,
    ) {
        let Role::Toplevel { top, .. } = &self.role else {
            return;
        };
        if let Some(menu) = pending_menu {
            let slot = self
                .app_menu
                .get_or_insert_with(|| WindowAppMenu::new(managers.allocate_window_key()));
            slot.desired = menu;
        }
        let Some(slot) = &mut self.app_menu else {
            return;
        };

        if !managers.has_protocol() {
            managers.unpublish(&slot.object_path);
            if let Some(backend) = slot.backend.take() {
                backend.retire();
            }
            self.life
                .set_app_menu_presentation(AppMenuPresentation::Local);
            return;
        }

        if managers.afar.is_some() {
            if matches!(slot.backend, Some(PublishedBackend::Kde { .. }))
                && let Some(old) = slot.backend.take()
            {
                old.retire();
                self.life
                    .set_app_menu_presentation(AppMenuPresentation::Local);
            }
            let Some(menu) = slot.desired.as_ref() else {
                managers.unpublish(&slot.object_path);
                if let Some(PublishedBackend::Afar {
                    proxy,
                    next_serial,
                    active_serial,
                    published,
                }) = &mut slot.backend
                    && *published
                {
                    let serial = *next_serial;
                    *next_serial = next_serial.wrapping_add(1).max(1);
                    *active_serial = Some(serial);
                    *published = false;
                    proxy.clear(serial);
                }
                self.life
                    .set_app_menu_presentation(AppMenuPresentation::Local);
                return;
            };

            let Some(bus_name) = managers.export(ui_wake, slot.key, &slot.object_path, menu) else {
                return;
            };
            slot.store = managers.store().map(Arc::downgrade);
            let afar = managers.afar.as_ref().expect("checked above");
            let backend = slot.backend.get_or_insert_with(|| PublishedBackend::Afar {
                proxy: afar.proxy.get_menu(top, qh, self.surface.id()),
                next_serial: 1,
                active_serial: None,
                published: false,
            });
            if let PublishedBackend::Afar {
                proxy,
                next_serial,
                active_serial,
                published,
            } = backend
                && !*published
            {
                let serial = *next_serial;
                *next_serial = next_serial.wrapping_add(1).max(1);
                *active_serial = Some(serial);
                *published = true;
                self.life
                    .set_app_menu_presentation(AppMenuPresentation::Local);
                proxy.set_address(serial, bus_name, slot.object_path.clone());
            }
            return;
        }

        if managers.kde.is_some() {
            if matches!(slot.backend, Some(PublishedBackend::Afar { .. }))
                && let Some(old) = slot.backend.take()
            {
                old.retire();
                self.life
                    .set_app_menu_presentation(AppMenuPresentation::Local);
            }
            let Some(menu) = slot.desired.as_ref() else {
                managers.unpublish(&slot.object_path);
                if let Some(backend) = slot.backend.take() {
                    backend.retire();
                }
                self.life
                    .set_app_menu_presentation(AppMenuPresentation::Local);
                return;
            };
            let Some(bus_name) = managers.export(ui_wake, slot.key, &slot.object_path, menu) else {
                return;
            };
            slot.store = managers.store().map(Arc::downgrade);
            let kde = managers.kde.as_ref().expect("checked above");
            let backend = slot.backend.get_or_insert_with(|| PublishedBackend::Kde {
                proxy: kde.proxy.create(&self.surface, qh, ()),
                published: false,
            });
            if let PublishedBackend::Kde { proxy, published } = backend
                && !*published
            {
                *published = true;
                proxy.set_address(bus_name, slot.object_path.clone());
            }
            let presentation = if managers.registrar_active() {
                AppMenuPresentation::Global
            } else {
                AppMenuPresentation::Local
            };
            self.life.set_app_menu_presentation(presentation);
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/app_menu.rs"]
mod tests;
