use anyhow::Result;
use solor::{Render, Ui};
use solor_render_cpu::{CpuRenderer, CpuWindow};

use super::{Renderer, WindowHandle, WindowOptions};

#[derive(Default)]
pub(super) struct Host {
    #[cfg(feature = "gpu")]
    requirements: super::GpuRequirements,
    policy: super::GpuMemoryPolicy,
}
pub(super) type Windows = solor_windows::WindowsApplication;

pub(super) fn select() -> Result<Host> {
    Ok(Host::default())
}

pub(super) fn open_window<R: Render>(
    renderer: Renderer,
    app: &Windows,
    options: WindowOptions<'_>,
    mut ui: Ui,
    root: impl FnOnce(WindowHandle) -> R,
) -> Result<WindowHandle> {
    match renderer {
        Renderer::Cpu => {
            ui.set_system_font_provider(solor_windows::system_ui_font);
            let renderer = CpuRenderer::new(options.background, options.cpu_pixel_budget);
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
        Renderer::Gpu => anyhow::bail!("GPU rendering requires the solor-platform `gpu` feature"),
    }
}

impl Host {
    #[cfg(feature = "gpu")]
    pub(super) fn set_gpu_requirements(&mut self, requirements: super::GpuRequirements) {
        self.requirements = requirements;
    }

    pub(super) fn set_gpu_memory_policy(&mut self, policy: super::GpuMemoryPolicy) {
        self.policy = policy;
    }

    pub(super) fn run(&self, setup: impl FnOnce(Windows) -> Result<()>) -> Result<()> {
        #[cfg(feature = "gpu")]
        return Windows::run_with_gpu(self.policy, self.requirements.clone(), setup);
        #[cfg(not(feature = "gpu"))]
        Windows::run(setup)
    }
}

pub(super) use solor_windows::{
    open_url, reveal_path, select_directories, select_files, select_save_path,
};
