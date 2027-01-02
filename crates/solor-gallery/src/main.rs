//! Launches the gallery on the current system platform.
use solor::px;
use solor_platform::WindowOptions;
#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
use solor_platform::run_window_with;
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
use solor_platform::{GpuMemoryPolicy, current_platform};

#[solor_platform::main]
fn main() -> anyhow::Result<()> {
    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
    let options = Options::parse();
    let window = WindowOptions::new("Solor Gallery")
        .without_decorations()
        .app_id("solor.gallery")
        .size(px(800.0), px(560.0));
    #[cfg(target_os = "android")]
    let window = window.inset_handling(solor::platform::InsetHandling::Application);
    let (ui, gallery) = solor_gallery::Gallery::prepare(solor::Ui::new())?;

    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
    {
        let mut platform = current_platform()?;
        if let Some(policy) = options.gpu_memory_policy {
            platform = platform.with_gpu_memory_policy(match policy {
                MemoryPolicy::MemoryUsage => GpuMemoryPolicy::MemoryUsage,
                MemoryPolicy::Performance => GpuMemoryPolicy::Performance,
            });
        }
        platform.run(move |app| {
            let popout_app = app.clone();
            app.open_window_with(window, ui, move |handle| {
                gallery
                    .into_root(Some(handle))
                    .on_detach(move |session, _| {
                        let inspector_window = WindowOptions::new("Solor Inspector")
                            .app_id("solor.gallery.inspector")
                            .size(px(560.0), px(740.0));
                        popout_app.open_window_with(
                            inspector_window,
                            solor::Ui::new(),
                            move |win| session.into_view().with_window(win),
                        )?;
                        Ok(())
                    })
            })
            .map(drop)
        })
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    run_window_with(window, ui, |handle| gallery.into_root(Some(handle)))
}

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
#[derive(usage_rs::Cli)]
#[usage(
    bin = "solor-gallery",
    unknown_flags = "error",
    args_override_self = false
)]
struct Options {
    /// Set the GPU device's allocation preference.
    #[usage(long, value_enum)]
    gpu_memory_policy: Option<MemoryPolicy>,
}

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
#[derive(usage_rs::ValueEnum)]
enum MemoryPolicy {
    MemoryUsage,
    Performance,
}
