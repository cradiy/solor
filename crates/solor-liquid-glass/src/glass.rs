use solor::{Pixels, Rgba, px, rgba};
use solor_effects::{GlassLight, LiquidGlass};
use solor_widgets::SurfaceBackdrop;

use crate::{LiquidGlassTheme, palette::pill_surface_tint};

impl LiquidGlassTheme {
    pub(crate) fn regular_glass(&self, radius: Pixels) -> LiquidGlass {
        let is_dark = self.mode.is_dark();
        let mut glass = LiquidGlass::regular().radius(radius).dark(is_dark);
        if is_dark {
            glass = glass.tint(Rgba::new(58, 66, 82, 138));
        }
        glass
    }

    pub(crate) fn pill_surface_glass(&self) -> LiquidGlass {
        self.regular_glass(px(999.0))
            .tint(pill_surface_tint(self.mode.is_dark()))
    }

    pub(crate) fn card_glass(&self, radius: Pixels) -> LiquidGlass {
        let is_dark = self.mode.is_dark();
        let tint = if is_dark {
            Rgba::new(30, 38, 54, 74)
        } else {
            Rgba::new(255, 255, 255, 86)
        };
        LiquidGlass::regular()
            .radius(radius)
            .bevel(px(22.0))
            .refraction(px(8.5))
            .frost(0.56)
            .dispersion(0.24)
            .magnification(0.0)
            .saturation(1.40)
            .rim_light(1.35)
            .dark(is_dark)
            .tint(tint)
    }

    pub(crate) fn surface_glass(&self, radius: Pixels) -> LiquidGlass {
        let is_dark = self.mode.is_dark();
        let tint = if is_dark {
            Rgba::new(28, 34, 46, 128)
        } else {
            Rgba::new(255, 255, 255, 132)
        };
        LiquidGlass::regular()
            .radius(radius)
            .bevel(px(20.0))
            .refraction(px(7.5))
            .frost(0.74)
            .magnification(0.0)
            .dispersion(0.20)
            .saturation(1.35)
            .rim_light(1.20)
            .dark(is_dark)
            .tint(tint)
    }

    pub(crate) fn lens_glass(&self, bevel: Pixels, refraction: Pixels) -> LiquidGlass {
        let is_dark = self.mode.is_dark();
        let tint = rgba(if is_dark { 0xffffff1c } else { 0xffffff28 });
        LiquidGlass::clear()
            .pill()
            .frost(0.0)
            .bevel(bevel)
            .refraction(refraction)
            .dispersion(0.28)
            .rim_light(1.25)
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
        let track_tint = rgba(if is_dark { 0xffffff1c } else { 0xffffff48 });
        let track_glass = LiquidGlass::regular()
            .pill()
            .frost(frost)
            .bevel(bevel)
            .refraction(refraction)
            .dispersion(dispersion)
            .rim_light(if is_dark { 0.78 } else { 0.96 })
            .saturation(1.25)
            .dark(is_dark)
            .tint(track_tint);
        self.interactive_backdrop(track_glass, GlassLight::studio(), 1.0)
    }

    pub(crate) fn pill_lens_backdrop(
        &self,
        bevel: Pixels,
        refraction: Pixels,
        dispersion: f32,
        magnification: f32,
        rim_light: f32,
    ) -> SurfaceBackdrop {
        let is_dark = self.mode.is_dark();
        let lens_tint = rgba(if is_dark { 0xffffff0a } else { 0xffffff0e });
        let lens_glass = LiquidGlass::clear()
            .lens()
            .frost(0.0)
            .bevel(bevel)
            .refraction(refraction)
            .dispersion(dispersion)
            .magnification(magnification)
            .rim_light(rim_light)
            .saturation(1.15)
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

    pub(crate) fn interactive_backdrop(
        &self,
        glass: LiquidGlass,
        light: GlassLight,
        scale: f32,
    ) -> SurfaceBackdrop {
        self.backdrop(glass, light, scale)
            .with_cursor_light_params(LiquidGlass::with_cursor_light_params)
    }

    pub(crate) fn tile_glass(&self, radius: Pixels) -> LiquidGlass {
        let is_dark = self.mode.is_dark();
        let tint = if is_dark {
            Rgba::new(14, 18, 26, 178)
        } else {
            Rgba::new(255, 255, 255, 168)
        };
        LiquidGlass::regular()
            .radius(radius)
            .frost(0.92)
            .bevel(px(14.0))
            .refraction(px(5.0))
            .dispersion(0.06)
            .magnification(0.0)
            .saturation(1.45)
            .rim_light(if is_dark { 0.42 } else { 0.65 })
            .dark(is_dark)
            .tint(tint)
    }

    pub(crate) fn field_glass(&self, radius: Pixels) -> LiquidGlass {
        let is_dark = self.mode.is_dark();
        let tint = if is_dark {
            Rgba::new(30, 38, 54, 176)
        } else {
            Rgba::new(255, 255, 255, 184)
        };
        LiquidGlass::regular()
            .radius(radius)
            .frost(0.42)
            .bevel(px(14.0))
            .refraction(px(6.5))
            .dispersion(0.18)
            .magnification(0.0)
            .saturation(1.45)
            .rim_light(0.85)
            .dark(is_dark)
            .tint(tint)
    }

    pub(crate) fn glass_cap_backdrop(&self, radius: Pixels) -> SurfaceBackdrop {
        let is_dark = self.mode.is_dark();
        let cap_glass = LiquidGlass::clear()
            .radius(radius)
            .frost(0.0)
            .bevel(px(7.0))
            .refraction(px(4.5))
            .dispersion(0.28)
            .magnification(0.04)
            .rim_light(if is_dark { 0.90 } else { 1.05 })
            .saturation(1.20)
            .dark(is_dark)
            .tint(rgba(if is_dark { 0xffffff14 } else { 0xffffff1c }));
        self.interactive_backdrop(cap_glass, GlassLight::studio(), 1.20)
    }
}
