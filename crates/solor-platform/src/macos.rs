use anyhow::Result;
use solor::{Render, Ui};
use solor_macos::{MacApplication, MacOs};
use solor_render_cpu::CpuWindow;

use super::{Renderer, WindowHandle, WindowOptions};

pub(super) struct Host(MacOs);

pub(super) fn select() -> Result<Host> {
    Ok(Host(MacOs {
        #[cfg(feature = "gpu")]
        gpu_requirements: Default::default(),
        gpu_memory_policy: Default::default(),
        trace_submissions: std::env::var_os("SOLOR_TRACE_SUBMISSIONS").is_some(),
    }))
}

pub(super) type Windows = MacApplication;

#[cfg(not(feature = "gpu"))]
fn gpu_unavailable<T>() -> Result<T> {
    anyhow::bail!("GPU rendering requires the solor-platform `gpu` feature")
}

pub(super) fn open_window<R: Render>(
    renderer: Renderer,
    app: &Windows,
    options: WindowOptions<'_>,
    mut ui: Ui,
    root: impl FnOnce(WindowHandle) -> R,
) -> Result<WindowHandle> {
    ui.set_system_font_provider(solor_macos::system_ui_font);
    match renderer {
        Renderer::Cpu => {
            let renderer =
                solor_render_cpu::CpuRenderer::new(options.background, options.cpu_pixel_budget);
            app.build_window(options, |handle| {
                handle.attach_text_shaper(ui.text_shaper());
                Ok(Box::new(CpuWindow::with_renderer(
                    ui,
                    root(handle),
                    renderer,
                )?))
            })
        }
        #[cfg(feature = "gpu")]
        Renderer::Gpu => app.build_gpu_window(options, ui, root),
        #[cfg(not(feature = "gpu"))]
        Renderer::Gpu => gpu_unavailable(),
    }
}

pub(super) fn open_popup<R: Render>(
    renderer: Renderer,
    app: &Windows,
    options: super::PopupOptions,
    mut ui: Ui,
    root: impl FnOnce(WindowHandle) -> R,
) -> Result<WindowHandle> {
    ui.set_system_font_provider(solor_macos::system_ui_font);
    match renderer {
        Renderer::Cpu => {
            let renderer = solor_render_cpu::CpuRenderer::new(options.background, None);
            app.build_popup(options, |handle| {
                handle.attach_text_shaper(ui.text_shaper());
                Ok(Box::new(CpuWindow::with_renderer(
                    ui,
                    root(handle),
                    renderer,
                )?))
            })
        }
        #[cfg(feature = "gpu")]
        Renderer::Gpu => app.build_gpu_popup(options, ui, root),
        #[cfg(not(feature = "gpu"))]
        Renderer::Gpu => gpu_unavailable(),
    }
}

impl Host {
    #[cfg(feature = "gpu")]
    pub(super) fn set_gpu_requirements(&mut self, requirements: super::GpuRequirements) {
        self.0.gpu_requirements = requirements;
    }

    pub(super) fn set_gpu_memory_policy(&mut self, policy: super::GpuMemoryPolicy) {
        self.0.gpu_memory_policy = policy;
    }

    pub(super) fn run(&self, setup: impl FnOnce(Windows) -> Result<()>) -> Result<()> {
        self.0.run(setup)
    }
}

pub(super) use solor_macos::{select_directories, select_files, select_save_path};

pub(super) fn start_system_drag<R: Render>(
    app: &Windows,
    source: &WindowHandle,
    options: solor::platform::SystemDragOptions,
    icon: Option<(Ui, R)>,
    on_end: impl FnOnce(solor::platform::SystemDragEnd) + 'static,
) -> Result<solor::platform::SystemDragSession> {
    let icon_handler = match icon {
        Some((mut ui, root)) => {
            ui.set_system_font_provider(solor_macos::system_ui_font);
            let renderer = solor_render_cpu::CpuRenderer::new(
                solor::platform::WindowBackground::Transparent,
                None,
            );
            Some(Box::new(CpuWindow::with_renderer(ui, root, renderer)?)
                as Box<
                    dyn solor::platform::WindowHandler<solor::raster::Rgba8>,
                >)
        }
        None => None,
    };
    app.start_system_drag(source, options, icon_handler, on_end)
}

pub(super) async fn open_url(url: &str) -> Result<()> {
    solor_macos::open_url(url)
}

pub(super) async fn reveal_path(path: &std::path::Path) -> Result<()> {
    let path = std::path::absolute(path)?;
    solor_io::run_blocking(move || solor_macos::reveal_path(&path)).await?
}
