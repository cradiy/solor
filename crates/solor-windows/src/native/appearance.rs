use solor::{
    Rgba,
    platform::{ColorScheme, WindowBackground},
};
use windows::{
    UI::ViewManagement::{UIColorType, UISettings},
    Win32::System::WinRT::RoActivateInstance,
    core::{Interface, RuntimeName},
};
use windows_sys::Win32::Graphics::Dwm::{
    DWMSBT_AUTO, DWMSBT_MAINWINDOW, DWMSBT_NONE, DWMSBT_TABBEDWINDOW, DWMSBT_TRANSIENTWINDOW,
    DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_DEFAULT, DWMWCP_DONOTROUND, DWMWCP_ROUND, DwmSetWindowAttribute,
};

use super::NativeWindow;
use crate::WindowsBackdrop;

#[derive(Clone, Copy, Default)]
pub(crate) struct Appearance {
    pub(crate) scheme: Option<ColorScheme>,
    pub(crate) accent: Option<Rgba>,
    pub(crate) reduced_motion: bool,
}

impl NativeWindow {
    pub(crate) fn set_system_backdrop(&self, backdrop: WindowsBackdrop) -> anyhow::Result<()> {
        let kind = match backdrop {
            WindowsBackdrop::Auto => DWMSBT_AUTO,
            WindowsBackdrop::None => DWMSBT_NONE,
            WindowsBackdrop::Mica => DWMSBT_MAINWINDOW,
            WindowsBackdrop::MicaAlt => DWMSBT_TABBEDWINDOW,
            WindowsBackdrop::Acrylic => DWMSBT_TRANSIENTWINDOW,
        };
        // SAFETY: DWM reads one DWM_SYSTEMBACKDROP_TYPE from this stack frame.
        let result = unsafe {
            DwmSetWindowAttribute(
                self.hwnd,
                DWMWA_SYSTEMBACKDROP_TYPE as u32,
                (&raw const kind).cast(),
                size_of_val(&kind) as u32,
            )
        };
        windows_core::HRESULT(result).ok()?;
        Ok(())
    }

    pub(super) fn sync_corners(&self) {
        let preference = if self.fullscreen() {
            DWMWCP_DONOTROUND
        } else if !self.client_decorations() {
            DWMWCP_DEFAULT
        } else if self.background == WindowBackground::Transparent {
            // The application supplies the silhouette through its alpha channel.
            DWMWCP_DONOTROUND
        } else {
            DWMWCP_ROUND
        };
        // SAFETY: DWM copies one DWM_WINDOW_CORNER_PREFERENCE for this live HWND.
        // Windows versions before 11 can ignore the hint.
        unsafe {
            DwmSetWindowAttribute(
                self.hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE as u32,
                (&raw const preference).cast(),
                size_of_val(&preference) as u32,
            );
        }
    }

    pub(crate) fn refresh_appearance(&self) -> Option<Appearance> {
        if !self.messages.appearance_dirty.replace(false) {
            return None;
        }
        // SAFETY: The UI thread owns an initialized apartment. Activate within
        // its lifetime so a later event loop cannot reuse a stale factory.
        let settings = unsafe { RoActivateInstance(&UISettings::NAME.into()) }
            .ok()?
            .cast::<UISettings>()
            .ok()?;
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
