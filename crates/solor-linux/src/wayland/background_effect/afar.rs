use super::{Desktop, Managers};
use solor::platform::{BackdropCapabilities, BackdropRegion, BevelProfile};
use wayland_client::{Connection, Dispatch, QueueHandle, WEnum, delegate_noop};

#[allow(dead_code, missing_docs, unused_imports, clippy::all)]
mod protocol {
    use wayland_client;
    use wayland_client::backend as wayland_backend;
    use wayland_client::protocol::*;

    pub mod __interfaces {
        use wayland_client::backend as wayland_backend;
        use wayland_client::protocol::__interfaces::*;
        wayland_scanner::generate_interfaces!("protocols/afar-backdrop-v1.xml");
    }
    use self::__interfaces::*;
    wayland_scanner::generate_client_code!("protocols/afar-backdrop-v1.xml");
}

use protocol::{
    afar_backdrop_manager_v1::Event,
    afar_backdrop_region_v1::{AfarBackdropRegionV1, BevelProfile as Profile},
};
pub(super) use protocol::{
    afar_backdrop_manager_v1::{AfarBackdropManagerV1 as Manager, Capability},
    afar_backdrop_surface_v1::AfarBackdropSurfaceV1 as Surface,
};

impl Default for Capability {
    fn default() -> Self {
        Self::empty()
    }
}

impl Dispatch<Manager, ()> for Desktop {
    fn event(
        state: &mut Self,
        proxy: &Manager,
        event: Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let Event::Capabilities { flags } = event
            && let Some((_, manager)) = &state.effects.optical
            && manager == proxy
        {
            state.effects.flags = match flags {
                WEnum::Value(flags) => flags,
                WEnum::Unknown(bits) => Capability::from_bits_truncate(bits),
            };
        }
    }
}

delegate_noop!(Desktop: ignore Surface);
delegate_noop!(Desktop: ignore AfarBackdropRegionV1);

impl Managers {
    pub(in crate::wayland) fn capabilities(&self) -> BackdropCapabilities {
        let flags = self.flags;
        BackdropCapabilities {
            standard_blur: self.standard_blur,
            blur: flags.contains(Capability::Blur),
            refraction: flags.contains(Capability::Refraction),
            dispersion: flags.contains(Capability::Dispersion),
            color_adjust: flags.contains(Capability::ColorAdjust),
            specular: flags.contains(Capability::Specular),
            per_corner_radius: flags.contains(Capability::PerCornerRadius),
            noise: flags.contains(Capability::Noise),
            max_regions: self
                .optical
                .as_ref()
                .map(|_| crate::surface_control::MAX_REGIONS),
        }
    }
}

pub(super) fn replace(
    manager: &Manager,
    surface: &Surface,
    regions: &[BackdropRegion],
    flags: Capability,
    qh: &QueueHandle<Desktop>,
) {
    surface.clear();
    // add_region snapshots the descriptor, including any values set for the previous region.
    let descriptor = manager.create_region(qh, ());
    let mut previous = BackdropRegion::new(regions[0].bounds, Default::default());
    for region in regions {
        let rect = region.bounds;
        descriptor.set_rect(
            rect.origin.x.into(),
            rect.origin.y.into(),
            rect.size.width.into(),
            rect.size.height.into(),
        );
        if flags.contains(Capability::PerCornerRadius) {
            if region.radii != previous.radii {
                let r = region.radii.map(f64::from);
                descriptor.set_corner_radius(
                    r.top_left,
                    r.top_right,
                    r.bottom_right,
                    r.bottom_left,
                );
            }
            if region.corner_exponent != previous.corner_exponent {
                descriptor.set_corner_exponent(region.corner_exponent.into());
            }
        }
        let m = region.material;
        let p = previous.material;
        if flags.contains(Capability::Blur)
            && (m.blur_radius, m.frost, m.edge_frost) != (p.blur_radius, p.frost, p.edge_frost)
        {
            descriptor.set_blur(m.blur_radius.into(), m.frost.into(), m.edge_frost.into());
        }
        if flags.contains(Capability::Refraction)
            && (m.bevel_width, m.refraction, m.bevel_profile, m.bevel_power)
                != (p.bevel_width, p.refraction, p.bevel_profile, p.bevel_power)
        {
            let profile = match m.bevel_profile {
                BevelProfile::Smooth => Profile::Smooth,
                BevelProfile::Spherical => Profile::Spherical,
                BevelProfile::Dome => Profile::Dome,
            };
            descriptor.set_refraction(
                m.bevel_width.into(),
                m.refraction.into(),
                profile,
                m.bevel_power.into(),
            );
        }
        if flags.contains(Capability::Dispersion) && m.dispersion != p.dispersion {
            descriptor.set_dispersion(m.dispersion.into());
        }
        if flags.contains(Capability::ColorAdjust) {
            if (m.saturation, m.brightness, m.contrast) != (p.saturation, p.brightness, p.contrast)
            {
                descriptor.set_color_adjust(
                    m.saturation.into(),
                    m.brightness.into(),
                    m.contrast.into(),
                );
            }
            if m.tint != p.tint {
                let channel = |value| f64::from(value) / 255.0;
                descriptor.set_tint(
                    channel(m.tint.red),
                    channel(m.tint.green),
                    channel(m.tint.blue),
                    channel(m.tint.alpha),
                );
            }
        }
        if flags.contains(Capability::Specular)
            && (m.sheen, m.caustic, m.rim_width, m.light_angle)
                != (p.sheen, p.caustic, p.rim_width, p.light_angle)
        {
            descriptor.set_specular(
                m.sheen.into(),
                m.caustic.into(),
                m.rim_width.into(),
                m.light_angle.into(),
            );
        }
        if flags.contains(Capability::Noise) && m.noise != p.noise {
            descriptor.set_noise(m.noise.into());
        }
        surface.add_region(&descriptor);
        previous = *region;
    }
    descriptor.destroy();
}
