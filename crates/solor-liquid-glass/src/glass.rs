use solor::{Pixels, Rgba, px, rgba};
use solor_effects::{GlassLight, LiquidGlass};
use solor_widgets::SurfaceBackdrop;

use crate::{LiquidGlassTheme, palette::pill_surface_tint};

impl LiquidGlassTheme {
    pub(crate) fn regular_glass(&self, radius: Pixels) -> LiquidGlass {
        let is_dark = self.mode.is_dark();
        let tint = if is_dark {
            Rgba::new(32, 40, 54, 204)
        } else {
            Rgba::new(255, 255, 255, 166)
        };
        LiquidGlass::regular()
            .radius(radius)
            .refraction(px(8.0))
            .dispersion(0.28)
            .rim_light(0.0)
            .dark(is_dark)
            .tint(tint)
    }

    pub(crate) fn pill_surface_glass(&self) -> LiquidGlass {
        self.regular_glass(px(999.0))
            .tint(pill_surface_tint(self.mode.is_dark()))
    }

    pub(crate) fn card_glass(&self, radius: Pixels) -> LiquidGlass {
        let is_dark = self.mode.is_dark();
        let tint = if is_dark {
            Rgba::new(26, 33, 46, 186)
        } else {
            Rgba::new(255, 255, 255, 158)
        };
        LiquidGlass::regular()
            .radius(radius)
            .bevel(px(22.0))
            .refraction(px(9.0))
            .frost(0.56)
            .dispersion(0.30)
            .magnification(0.0)
            .saturation(1.40)
            .rim_light(0.0)
            .dark(is_dark)
            .tint(tint)
    }

    pub(crate) fn surface_glass(&self, radius: Pixels) -> LiquidGlass {
        let is_dark = self.mode.is_dark();
        let tint = if is_dark {
            Rgba::new(28, 35, 48, 210)
        } else {
            Rgba::new(255, 255, 255, 184)
        };
        LiquidGlass::regular()
            .radius(radius)
            .bevel(px(20.0))
            .refraction(px(8.0))
            .frost(0.74)
            .magnification(0.0)
            .dispersion(0.25)
            .saturation(1.35)
            .rim_light(0.0)
            .dark(is_dark)
            .tint(tint)
    }

    pub(crate) fn lens_glass(&self, bevel: Pixels, refraction: Pixels) -> LiquidGlass {
        let is_dark = self.mode.is_dark();
        let tint = rgba(if is_dark { 0xffffff30 } else { 0xffffff42 });
        LiquidGlass::clear()
            .pill()
            .frost(0.0)
            .bevel(bevel)
            .refraction(refraction)
            .dispersion(0.50)
            .magnification(0.05)
            .rim_light(0.0)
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
            Rgba::new(32, 40, 54, 198)
        } else {
            Rgba::new(255, 255, 255, 104)
        };
        let track_glass = LiquidGlass::regular()
            .pill()
            .frost(frost)
            .bevel(bevel)
            .refraction(refraction)
            .dispersion(dispersion)
            .rim_light(0.0)
            .saturation(1.25)
            .dark(is_dark)
            .tint(track_tint);
        self.backdrop(track_glass, GlassLight::studio(), 1.0)
    }

    pub(crate) fn pill_lens_backdrop(
        &self,
        bevel: Pixels,
        refraction: Pixels,
        dispersion: f32,
        magnification: f32,
    ) -> SurfaceBackdrop {
        let is_dark = self.mode.is_dark();
        let lens_tint = rgba(if is_dark { 0xffffff24 } else { 0xffffff2c });
        let lens_glass = LiquidGlass::clear()
            .lens()
            .frost(0.0)
            .bevel(bevel)
            .refraction(refraction)
            .dispersion(dispersion)
            .magnification(magnification)
            .rim_light(0.0)
            .saturation(1.15)
            .dark(is_dark)
            .tint(lens_tint);
        self.backdrop(lens_glass, GlassLight::studio(), 1.0)
    }

    pub(crate) fn thumb_lens_backdrop(
        &self,
        bevel: Pixels,
        refraction: Pixels,
        dispersion: f32,
        magnification: f32,
    ) -> SurfaceBackdrop {
        let is_dark = self.mode.is_dark();
        let lens_tint = rgba(if is_dark { 0xffffff22 } else { 0xffffff2e });
        let lens_glass = LiquidGlass::clear()
            .pill()
            .frost(0.0)
            .bevel(bevel)
            .refraction(refraction)
            .dispersion(dispersion)
            .magnification(magnification)
            .rim_light(0.0)
            .saturation(1.15)
            .dark(is_dark)
            .tint(lens_tint);
        self.backdrop(lens_glass, GlassLight::studio(), 1.0)
    }

    pub(crate) fn backdrop(
        &self,
        glass: LiquidGlass,
        light: GlassLight,
        scale: f32,
    ) -> SurfaceBackdrop {
        let shader = if glass.frost > 0.005 {
            self.frosted_shader.clone()
        } else {
            self.clear_shader.clone()
        };
        SurfaceBackdrop::new(shader, glass.params(light))
            .with_cpu(self.cpu_filter.clone())
            .with_light_params(LiquidGlass::with_light_params)
            .with_fade_params(LiquidGlass::with_fade_params)
            .with_radius_params(LiquidGlass::with_radius_params)
            .with_scale(scale)
    }

    pub(crate) fn tile_glass(&self, radius: Pixels) -> LiquidGlass {
        let is_dark = self.mode.is_dark();
        let tint = if is_dark {
            Rgba::new(24, 31, 44, 214)
        } else {
            Rgba::new(255, 255, 255, 198)
        };
        LiquidGlass::regular()
            .radius(radius)
            .frost(0.92)
            .bevel(px(14.0))
            .refraction(px(5.0))
            .dispersion(0.06)
            .magnification(0.0)
            .saturation(1.45)
            .rim_light(0.0)
            .dark(is_dark)
            .tint(tint)
    }

    pub(crate) fn field_glass(&self, radius: Pixels) -> LiquidGlass {
        let is_dark = self.mode.is_dark();
        let tint = if is_dark {
            Rgba::new(28, 36, 50, 214)
        } else {
            Rgba::new(255, 255, 255, 208)
        };
        LiquidGlass::regular()
            .radius(radius)
            .frost(0.42)
            .bevel(px(14.0))
            .refraction(px(7.0))
            .dispersion(0.22)
            .magnification(0.0)
            .saturation(1.45)
            .rim_light(0.0)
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
            .dispersion(0.50)
            .magnification(0.05)
            .rim_light(0.0)
            .saturation(1.20)
            .dark(is_dark)
            .tint(rgba(if is_dark { 0xffffff28 } else { 0xffffff32 }));
        self.backdrop(cap_glass, GlassLight::studio(), 1.20)
    }
}
