use solor::{Pixels, Rgba, px, rgba};
use solor_effects::{GlassLight, LiquidGlass};
use solor_widgets::{DropletOverlay, SurfaceBackdrop};

use crate::{LiquidGlassTheme, palette::pill_surface_tint};

impl LiquidGlassTheme {
    pub(crate) fn regular_glass(&self, radius: Pixels) -> LiquidGlass {
        let is_dark = self.mode.is_dark();
        let tint = if is_dark {
            Rgba::new(26, 30, 38, 88)
        } else {
            Rgba::new(255, 255, 255, 142)
        };
        LiquidGlass::regular()
            .radius(radius)
            .frost(0.90)
            .bevel(px(12.0))
            .refraction(px(5.0))
            .dispersion(0.10)
            .saturation(if is_dark { 1.42 } else { 1.34 })
            .rim_light(if is_dark { 0.46 } else { 0.52 })
            .dark(is_dark)
            .tint(tint)
    }

    pub(crate) fn pill_surface_glass(&self) -> LiquidGlass {
        let is_dark = self.mode.is_dark();
        self.regular_glass(px(999.0))
            .frost(0.56)
            .bevel(px(14.0))
            .refraction(px(9.0))
            .dispersion(0.20)
            .saturation(if is_dark { 1.28 } else { 1.24 })
            .rim_light(if is_dark { 0.56 } else { 0.50 })
            .tint(pill_surface_tint(is_dark))
    }

    pub(crate) fn card_glass(&self, radius: Pixels) -> LiquidGlass {
        let is_dark = self.mode.is_dark();
        let tint = if is_dark {
            Rgba::new(24, 28, 36, 86)
        } else {
            Rgba::new(255, 255, 255, 146)
        };
        LiquidGlass::regular()
            .radius(radius)
            .bevel(px(11.0))
            .refraction(px(4.5))
            .frost(0.92)
            .dispersion(0.08)
            .magnification(0.0)
            .saturation(if is_dark { 1.44 } else { 1.38 })
            .rim_light(if is_dark { 0.44 } else { 0.50 })
            .dark(is_dark)
            .tint(tint)
    }

    pub(crate) fn surface_glass(&self, radius: Pixels) -> LiquidGlass {
        let is_dark = self.mode.is_dark();
        let tint = if is_dark {
            Rgba::new(26, 30, 38, 96)
        } else {
            Rgba::new(252, 253, 255, 156)
        };
        LiquidGlass::regular()
            .radius(radius)
            .bevel(px(11.0))
            .refraction(px(4.5))
            .frost(0.92)
            .magnification(0.0)
            .dispersion(0.08)
            .saturation(if is_dark { 1.42 } else { 1.36 })
            .rim_light(if is_dark { 0.44 } else { 0.50 })
            .dark(is_dark)
            .tint(tint)
    }

    pub(crate) fn lens_glass(&self, bevel: Pixels, refraction: Pixels) -> LiquidGlass {
        let is_dark = self.mode.is_dark();
        let tint = rgba(if is_dark { 0xffffff08 } else { 0xffffff0c });
        LiquidGlass::clear()
            .pill()
            .frost(0.0)
            .bevel(bevel)
            .refraction(refraction)
            .dispersion(0.28)
            .magnification(0.06)
            .rim_light(if is_dark { 0.54 } else { 0.40 })
            .saturation(1.20)
            .dark(is_dark)
            .tint(tint)
    }

    pub(crate) fn pill_track_backdrop(
        &self,
        frost: f32,
        bevel: Pixels,
        refraction: Pixels,
        dispersion: f32,
    ) -> SurfaceBackdrop {
        let is_dark = self.mode.is_dark();
        let track_tint = if is_dark {
            Rgba::new(196, 202, 214, 28)
        } else {
            Rgba::new(255, 255, 255, 40)
        };
        let track_glass = LiquidGlass::regular()
            .pill()
            .frost(frost)
            .bevel(bevel)
            .refraction(refraction)
            .dispersion(dispersion)
            .rim_light(if is_dark { 0.62 } else { 0.24 })
            .saturation(if is_dark { 1.10 } else { 1.14 })
            .dark(is_dark)
            .tint(track_tint);
        self.backdrop(track_glass, GlassLight::studio(), 1.0)
    }

    pub(crate) fn segmented_well_backdrop(&self) -> SurfaceBackdrop {
        let is_dark = self.mode.is_dark();
        let well_tint = if is_dark {
            Rgba::new(255, 255, 255, 24)
        } else {
            Rgba::new(18, 22, 32, 22)
        };
        let well_glass = LiquidGlass::regular()
            .pill()
            .frost(0.28)
            .bevel(px(6.0))
            .refraction(px(0.5))
            .dispersion(0.0)
            .rim_light(0.05)
            .saturation(1.10)
            .dark(is_dark)
            .tint(well_tint);
        self.backdrop(well_glass, GlassLight::studio(), 1.0)
    }

    pub(crate) fn segmented_lens_backdrop(&self) -> SurfaceBackdrop {
        let is_dark = self.mode.is_dark();
        let lens_tint = rgba(if is_dark { 0xffffff05 } else { 0xffffff06 });
        let lens_glass = LiquidGlass::clear()
            .lens()
            .frost(0.06)
            .bevel(px(10.0))
            .refraction(px(2.8))
            .dispersion(0.28)
            .magnification(0.02)
            .rim_light(if is_dark { 0.52 } else { 0.38 })
            .saturation(1.16)
            .dark(is_dark)
            .tint(lens_tint);
        self.interactive_backdrop(lens_glass, GlassLight::studio(), 1.0)
            .with_droplet_overlay(DropletOverlay {
                exterior_cutout_shader: LiquidGlass::droplet_cutout_shader(),
                exterior_cutout_cpu: LiquidGlass::apply_droplet_cutout_cpu,
                interior_lens_shader: LiquidGlass::droplet_content_shader(),
                interior_lens_cpu: LiquidGlass::apply_droplet_content_cpu,
                content_bevel: 7.5,
                content_refraction: 5.2,
                content_dispersion: if is_dark { -1.8 } else { 1.8 },
            })
    }

    pub(crate) fn pill_lens_backdrop(
        &self,
        bevel: Pixels,
        refraction: Pixels,
        dispersion: f32,
        magnification: f32,
    ) -> SurfaceBackdrop {
        let is_dark = self.mode.is_dark();
        let lens_tint = rgba(if is_dark { 0xffffff06 } else { 0xffffff08 });
        let lens_glass = LiquidGlass::clear()
            .lens()
            .frost(0.18)
            .bevel(bevel)
            .refraction(refraction)
            .dispersion(dispersion)
            .magnification(magnification)
            .rim_light(if is_dark { 0.56 } else { 0.40 })
            .saturation(1.18)
            .dark(is_dark)
            .tint(lens_tint);
        self.interactive_backdrop(lens_glass, GlassLight::studio(), 1.0)
            .with_droplet_overlay(DropletOverlay {
                exterior_cutout_shader: LiquidGlass::droplet_cutout_shader(),
                exterior_cutout_cpu: LiquidGlass::apply_droplet_cutout_cpu,
                interior_lens_shader: LiquidGlass::droplet_content_shader(),
                interior_lens_cpu: LiquidGlass::apply_droplet_content_cpu,
                content_bevel: 13.5,
                content_refraction: 8.6,
                content_dispersion: if is_dark { -3.4 } else { 3.4 },
            })
    }

    pub(crate) fn thumb_lens_backdrop(
        &self,
        bevel: Pixels,
        refraction: Pixels,
        dispersion: f32,
        magnification: f32,
    ) -> SurfaceBackdrop {
        let is_dark = self.mode.is_dark();
        let lens_tint = rgba(if is_dark { 0xffffff0c } else { 0xffffff12 });
        let lens_glass = LiquidGlass::clear()
            .pill()
            .frost(0.0)
            .bevel(bevel)
            .refraction(refraction)
            .dispersion(dispersion)
            .magnification(magnification)
            .rim_light(if is_dark { 0.88 } else { 0.96 })
            .saturation(1.20)
            .dark(is_dark)
            .tint(lens_tint);
        self.interactive_backdrop(lens_glass, GlassLight::studio(), 1.0)
    }

    pub(crate) fn backdrop(
        &self,
        glass: LiquidGlass,
        light: GlassLight,
        scale: f32,
    ) -> SurfaceBackdrop {
        let shader = if glass.frost > 0.62 {
            self.frosted_shader.clone()
        } else if glass.frost > 0.30 {
            self.medium_frost_shader.clone()
        } else if glass.frost > 0.005 {
            self.soft_clear_shader.clone()
        } else {
            self.clear_shader.clone()
        };
        SurfaceBackdrop::new(shader, glass.params(light))
            .with_cpu(self.cpu_filter.clone())
            .with_light_params(LiquidGlass::with_light_params)
            .with_fade_params(LiquidGlass::with_fade_params)
            .with_radius_params(LiquidGlass::with_radius_params)
            .with_stretch_params(LiquidGlass::with_stretch_params)
            .with_scale(scale)
    }

    pub(crate) fn interactive_backdrop(
        &self,
        glass: LiquidGlass,
        light: GlassLight,
        scale: f32,
    ) -> SurfaceBackdrop {
        let bd = self.backdrop(glass, light, scale);
        if glass.rim_light > 0.005 {
            bd.with_cursor_light_params(LiquidGlass::with_cursor_light_params)
        } else {
            bd
        }
    }

    pub(crate) fn tile_glass(&self, radius: Pixels) -> LiquidGlass {
        let is_dark = self.mode.is_dark();
        let tint = if is_dark {
            Rgba::new(30, 32, 38, 152)
        } else {
            Rgba::new(255, 255, 255, 156)
        };
        LiquidGlass::regular()
            .radius(radius)
            .frost(0.88)
            .bevel(px(14.0))
            .refraction(px(5.0))
            .dispersion(0.08)
            .magnification(0.0)
            .saturation(1.36)
            .rim_light(if is_dark { 0.56 } else { 0.64 })
            .dark(is_dark)
            .tint(tint)
    }

    pub(crate) fn field_glass(&self, radius: Pixels, focused: bool) -> LiquidGlass {
        let is_dark = self.mode.is_dark();
        let tint = if is_dark {
            Rgba::new(30, 34, 42, if focused { 126 } else { 78 })
        } else {
            Rgba::new(255, 255, 255, if focused { 156 } else { 116 })
        };
        let rim = if focused {
            if is_dark { 0.72 } else { 0.80 }
        } else {
            0.0
        };
        LiquidGlass::regular()
            .radius(radius)
            .frost(0.76)
            .bevel(px(11.0))
            .refraction(px(4.5))
            .dispersion(0.10)
            .magnification(0.0)
            .saturation(1.32)
            .rim_light(rim)
            .dark(is_dark)
            .tint(tint)
    }

    pub(crate) fn glass_cap_backdrop(&self, radius: Pixels) -> SurfaceBackdrop {
        let is_dark = self.mode.is_dark();
        let cap_glass = LiquidGlass::clear()
            .radius(radius)
            .frost(0.0)
            .bevel(px(8.0))
            .refraction(px(5.5))
            .dispersion(0.46)
            .magnification(0.05)
            .rim_light(if is_dark { 0.78 } else { 0.88 })
            .saturation(1.20)
            .dark(is_dark)
            .tint(rgba(if is_dark { 0xffffff20 } else { 0xffffff28 }));
        self.interactive_backdrop(cap_glass, GlassLight::studio(), 1.20)
    }
}
