mod afar;
mod mask;

use super::{Desktop, Mapping, Window};
use crate::surface_control::BackdropRequest;
use solor::{layout::Size, platform::BackdropFallback};
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle, WEnum, delegate_noop,
    protocol::{wl_compositor::WlCompositor, wl_registry::WlRegistry, wl_surface::WlSurface},
};
use wayland_protocols::ext::background_effect::v1::client::{
    ext_background_effect_manager_v1::{Capability, Event, ExtBackgroundEffectManagerV1},
    ext_background_effect_surface_v1::ExtBackgroundEffectSurfaceV1,
};

#[derive(Default)]
pub(super) struct Managers {
    standard: Option<(u32, ExtBackgroundEffectManagerV1)>,
    standard_blur: bool,
    optical: Option<(u32, afar::Manager)>,
    flags: afar::Capability,
}

impl Managers {
    pub(super) fn remove(&mut self, name: u32) {
        if let Some((_, manager)) = self.standard.take_if(|(id, _)| *id == name) {
            manager.destroy();
            self.standard_blur = false;
        }
        if let Some((_, manager)) = self.optical.take_if(|(id, _)| *id == name) {
            manager.destroy();
            self.flags = afar::Capability::empty();
        }
    }
}

impl Drop for Managers {
    fn drop(&mut self) {
        if let Some((_, manager)) = self.standard.take() {
            manager.destroy();
        }
        if let Some((_, manager)) = self.optical.take() {
            manager.destroy();
        }
    }
}

impl Desktop {
    pub(super) fn bind_background_effects(
        &mut self,
        registry: &WlRegistry,
        name: u32,
        interface: &str,
        qh: &QueueHandle<Self>,
    ) {
        if self.effects.standard.is_none()
            && interface == ExtBackgroundEffectManagerV1::interface().name
        {
            self.effects.standard = Some((name, registry.bind(name, 1, qh, ())));
        } else if self.effects.optical.is_none() && interface == afar::Manager::interface().name {
            self.effects.optical = Some((name, registry.bind(name, 1, qh, ())));
        }
    }
}

impl Dispatch<ExtBackgroundEffectManagerV1, ()> for Desktop {
    fn event(
        state: &mut Self,
        proxy: &ExtBackgroundEffectManagerV1,
        event: Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let Event::Capabilities { flags } = event
            && let Some((_, manager)) = &state.effects.standard
            && manager == proxy
        {
            let bits = match flags {
                WEnum::Value(flags) => flags.bits(),
                WEnum::Unknown(bits) => bits,
            };
            state.effects.standard_blur = bits & Capability::Blur.bits() != 0;
        }
    }
}

delegate_noop!(Desktop: ignore ExtBackgroundEffectSurfaceV1);

enum Controller {
    Optical(u32, afar::Surface, afar::Capability),
    Blur(u32, ExtBackgroundEffectSurfaceV1, Option<Size>),
}

impl Drop for Controller {
    fn drop(&mut self) {
        match self {
            Self::Optical(_, proxy, _) => proxy.destroy(),
            Self::Blur(_, proxy, _) => proxy.destroy(),
        }
    }
}

pub(super) struct SurfaceBackdrop {
    request: BackdropRequest,
    controller: Option<Controller>,
    dirty: bool,
}

impl SurfaceBackdrop {
    fn apply(
        &mut self,
        managers: &Managers,
        compositor: &WlCompositor,
        content: &WlSurface,
        size: Size,
        qh: &QueueHandle<Desktop>,
    ) -> bool {
        let dirty = std::mem::take(&mut self.dirty);
        if self.request.is_empty() {
            return self.controller.take().is_some();
        }
        if let BackdropRequest::Optical(regions) = &self.request
            && let Some((name, manager)) = &managers.optical
            && !(managers.flags - afar::Capability::PerCornerRadius).is_empty()
        {
            let flags = managers.flags;
            if let Some(Controller::Optical(id, surface, current)) = &mut self.controller
                && id == name
            {
                if !dirty && *current == flags {
                    return false;
                }
                afar::replace(manager, surface, regions, flags, qh);
                *current = flags;
            } else {
                self.controller = None;
                let surface = manager.get_backdrop(content, qh, ());
                afar::replace(manager, &surface, regions, flags, qh);
                self.controller = Some(Controller::Optical(*name, surface, flags));
            }
            return true;
        }
        let Some((name, manager)) = managers
            .standard
            .as_ref()
            .filter(|_| managers.standard_blur)
        else {
            return self.controller.take().is_some();
        };
        let clip = match &self.request {
            BackdropRequest::Blur(_) => None,
            BackdropRequest::Optical(regions) => {
                if !regions.iter().any(|r| r.fallback == BackdropFallback::Blur) {
                    return self.controller.take().is_some();
                }
                Some(size)
            }
        };
        if let Some(Controller::Blur(id, _, previous)) = &mut self.controller
            && id == name
        {
            if !dirty && *previous == clip {
                return false;
            }
            *previous = clip;
        } else {
            self.controller = None;
            self.controller = Some(Controller::Blur(
                *name,
                manager.get_background_effect(content, qh, ()),
                clip,
            ));
        }
        let region = compositor.create_region(qh, ());
        match &self.request {
            BackdropRequest::Blur(rects) => {
                for &[x, y, w, h] in rects {
                    region.add(x, y, w, h);
                }
            }
            BackdropRequest::Optical(regions) => {
                for r in regions
                    .iter()
                    .filter(|r| r.fallback == BackdropFallback::Blur)
                {
                    mask::rounded(r, size, |[x, y, w, h]| region.add(x, y, w, h));
                }
            }
        }
        if let Some(Controller::Blur(_, effect, _)) = &self.controller {
            effect.set_blur_region(Some(&region));
        }
        region.destroy();
        true
    }
}

impl Window {
    pub(super) fn set_backdrop(&mut self, request: BackdropRequest) {
        if let Some(backdrop) = &mut self.backdrop {
            if backdrop.request != request {
                backdrop.request = request;
                backdrop.dirty = true;
            }
        } else if !request.is_empty() {
            self.backdrop = Some(Box::new(SurfaceBackdrop {
                request,
                controller: None,
                dirty: true,
            }));
        }
    }

    pub(super) fn apply_backdrop(
        &mut self,
        managers: &Managers,
        compositor: &WlCompositor,
        qh: &QueueHandle<Desktop>,
    ) -> bool {
        let Some(backdrop) = &mut self.backdrop else {
            return false;
        };
        if !matches!(self.mapping, Mapping::Mapped | Mapping::Ready) {
            return false;
        }
        let content = self.floating.as_ref().map_or(&self.surface, |p| &p.content);
        let changed = backdrop.apply(managers, compositor, content, self.size, qh);
        if backdrop.request.is_empty() {
            self.backdrop = None;
        }
        if changed && self.floating.is_some() && self.mapping == Mapping::Mapped {
            content.commit();
        }
        changed
    }
}

#[cfg(test)]
#[path = "../../tests/unit/backdrop.rs"]
mod tests;
