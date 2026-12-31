use std::io::{Error, ErrorKind};

use anyhow::Result;
use solor::{Render, Ui};

use super::{WindowHandle, WindowOptions};

#[derive(Default)]
pub(super) struct Host {
    #[cfg(feature = "gpu")]
    pub(super) gpu_requirements: Option<super::GpuRequirements>,
}

pub(super) async fn reveal_path(_: &std::path::Path) -> Result<()> {
    Err(Error::from(ErrorKind::Unsupported).into())
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub(super) async fn open_url(url: &str) -> Result<()> {
    solor_web::open_url(url)
}

#[cfg(target_os = "android")]
pub(super) async fn open_url(url: &str) -> Result<()> {
    solor_android::open_url(url)
}

#[cfg(target_os = "ios")]
pub(super) async fn open_url(url: &str) -> Result<()> {
    solor_ios::open_url(url)
}

#[cfg(not(any(
    target_os = "android",
    target_os = "ios",
    all(target_arch = "wasm32", target_os = "unknown")
)))]
pub(super) async fn open_url(_: &str) -> Result<()> {
    Err(Error::new(
        ErrorKind::Unsupported,
        "opening URLs is unavailable on this target",
    )
    .into())
}

#[cfg(any(
    target_os = "android",
    target_os = "ios",
    all(target_arch = "wasm32", target_os = "unknown")
))]
pub(super) fn select() -> Result<Host> {
    Ok(Host::default())
}

#[cfg(not(any(
    target_os = "android",
    target_os = "ios",
    all(target_arch = "wasm32", target_os = "unknown")
)))]
pub(super) fn select() -> Result<Host> {
    Err(Error::new(
        ErrorKind::Unsupported,
        format!(
            "no Solor window implementation for {}",
            std::env::consts::OS
        ),
    )
    .into())
}

#[derive(Clone)]
pub(super) enum Windows {}

pub(super) fn open_window<R: Render>(
    _: super::Renderer,
    app: &Windows,
    _: WindowOptions<'_>,
    _: Ui,
    _: impl FnOnce(WindowHandle) -> R,
) -> Result<WindowHandle> {
    match *app {}
}

impl Windows {
    pub(super) fn on_window_error(
        &self,
        _: impl Fn(WindowHandle, &anyhow::Error) + 'static,
    ) -> Result<()> {
        match *self {}
    }
}

impl Host {
    #[cfg(feature = "gpu")]
    pub(super) fn set_gpu_requirements(&mut self, requirements: super::GpuRequirements) {
        self.gpu_requirements = Some(requirements);
    }

    pub(super) fn set_gpu_memory_policy(&mut self, _: super::GpuMemoryPolicy) {}

    pub(super) fn run(&self, _: impl FnOnce(Windows) -> Result<()>) -> Result<()> {
        Err(Error::new(
            ErrorKind::Unsupported,
            "the application event loop is available on desktop; use run_window on Android, iOS and Web",
        )
        .into())
    }
}

#[cfg(not(any(
    target_os = "android",
    target_os = "ios",
    all(target_arch = "wasm32", target_os = "unknown")
)))]
pub(super) async fn select_files(
    _: super::FilePickerOptions,
    _: bool,
) -> Result<Vec<std::path::PathBuf>> {
    anyhow::bail!(
        "system file selection is unavailable on {}",
        std::env::consts::OS
    )
}
