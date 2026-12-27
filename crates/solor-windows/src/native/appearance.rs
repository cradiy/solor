use solor::{Rgba, platform::ColorScheme};
use windows::UI::ViewManagement::{UIColorType, UISettings};
use windows_sys::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};

use super::NativeWindow;

#[derive(Clone, Copy, Default)]
pub(crate) struct Appearance {
    pub(crate) scheme: Option<ColorScheme>,
    pub(crate) accent: Option<Rgba>,
    pub(crate) reduced_motion: bool,
}

impl NativeWindow {
    pub(crate) fn refresh_appearance(&self) -> Option<Appearance> {
        if !self.messages.appearance_dirty.replace(false) {
            return None;
        }
        let settings = UISettings::new().ok()?;
        let scheme = settings
            .GetColorValue(UIColorType::Foreground)
            .ok()
            .map(|c| {
                // Windows reports light foreground text for a dark application background.
                if 5 * u16::from(c.G) + 2 * u16::from(c.R) + u16::from(c.B) > 8 * 128 {
                    ColorScheme::Dark
                } else {
                    ColorScheme::Light
                }
            });
        let accent = settings
            .GetColorValue(UIColorType::Accent)
            .ok()
            .map(|c| Rgba::new(c.R, c.G, c.B, c.A));
        let reduced_motion = matches!(settings.AnimationsEnabled(), Ok(false));
        let old = self.appearance.replace(Appearance {
            scheme,
            accent,
            reduced_motion,
        });
        if scheme != old.scheme {
            let dark = i32::from(scheme == Some(ColorScheme::Dark));
            // SAFETY: DWM reads a Win32 BOOL synchronously for this live UI-thread window.
            let result = unsafe {
                DwmSetWindowAttribute(
                    self.hwnd,
                    DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
                    (&raw const dark).cast(),
                    size_of::<i32>() as u32,
                )
            };
            if result < 0 {
                log::debug!("Windows title bar appearance unavailable ({result:#x})");
            }
        }
        Some(old)
    }
}
