use anyhow::{Result, ensure};
use solor::{Render, Ui};
use solor_render_cpu::{CpuRenderer, CpuWindow};

use super::{Renderer, WindowHandle, WindowOptions};

pub(super) struct Host;
pub(super) type Windows = solor_windows::WindowsApplication;

pub(super) fn select() -> Result<Host> {
    Ok(Host)
}

pub(super) fn open_window<R: Render>(
    renderer: Renderer,
    app: &Windows,
    options: WindowOptions<'_>,
    ui: Ui,
    root: impl FnOnce(WindowHandle) -> R,
) -> Result<WindowHandle> {
    ensure!(
        renderer == Renderer::Cpu,
        "Windows requires the CPU renderer"
    );
    let renderer = CpuRenderer::new(options.background, options.cpu_pixel_budget);
    app.build_window(options, |handle| {
        Ok(Box::new(CpuWindow::with_renderer(
            ui,
            root(handle),
            renderer,
        )?))
    })
}

impl Host {
    #[cfg(feature = "gpu")]
    pub(super) fn set_gpu_requirements(&mut self, _: super::GpuRequirements) {}

    pub(super) fn set_gpu_memory_policy(&mut self, _: super::GpuMemoryPolicy) {}

    pub(super) fn run(&self, setup: impl FnOnce(Windows) -> Result<()>) -> Result<()> {
        Windows::run(setup)
    }
}

pub(super) async fn select_files(
    _: super::FilePickerOptions,
    _: bool,
) -> Result<Vec<std::path::PathBuf>> {
    Err(std::io::Error::from(std::io::ErrorKind::Unsupported).into())
}

pub(super) async fn open_url(_: &str) -> Result<()> {
    Err(std::io::Error::from(std::io::ErrorKind::Unsupported).into())
}
