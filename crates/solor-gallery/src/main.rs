//! Launches the gallery on the current system platform.
#[cfg(any(target_os = "linux", target_os = "macos"))]
use clap::{Arg, Command};
use solor::px;
use solor_platform::WindowOptions;
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
use solor_platform::run_window_with;
#[cfg(any(target_os = "linux", target_os = "macos"))]
use solor_platform::{GpuMemoryPolicy, current_platform};

#[solor_platform::main]
fn main() -> anyhow::Result<()> {
    let window = WindowOptions::new("Solor Gallery")
        .without_decorations()
        .app_id("solor.gallery")
        .size(px(800.0), px(560.0));
    #[cfg(target_os = "android")]
    let window = window.inset_handling(solor::platform::InsetHandling::Application);
    let (ui, gallery) = solor_gallery::Gallery::prepare(solor::Ui::new())?;

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        let mut platform = current_platform()?;
        if let Some(policy) = gpu_memory_policy() {
            platform = platform.with_gpu_memory_policy(policy);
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

    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    run_window_with(window, ui, |handle| gallery.into_root(Some(handle)))
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn gpu_memory_policy() -> Option<GpuMemoryPolicy> {
    let args = Command::new("solor-gallery")
        .arg(
            Arg::new("gpu-memory-policy")
                .long("gpu-memory-policy")
                .value_parser(["performance", "memory-usage"])
                .help("Set the GPU device's allocation preference"),
        )
        .get_matches();
    args.get_one::<String>("gpu-memory-policy")
        .map(|policy| match policy.as_str() {
            "memory-usage" => GpuMemoryPolicy::MemoryUsage,
            "performance" => GpuMemoryPolicy::Performance,
            _ => unreachable!("validated by clap"),
        })
}
