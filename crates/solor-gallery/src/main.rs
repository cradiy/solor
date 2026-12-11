//! Launches the gallery on the current system platform.
#[cfg(any(target_os = "linux", target_os = "macos"))]
use clap::{Arg, Command};
use solor::px;
#[cfg(any(target_os = "linux", target_os = "macos"))]
use solor_platform::{GpuMemoryPolicy, current_platform};
use solor_platform::{WindowOptions, run_window_with};

#[solor_platform::main]
fn main() -> anyhow::Result<()> {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    let memory_policy = gpu_memory_policy();
    let window = WindowOptions::new("Solor Gallery")
        .without_decorations()
        .app_id("solor.gallery")
        .size(px(800.0), px(560.0));
    #[cfg(target_os = "android")]
    let window = window.inset_handling(solor::platform::InsetHandling::Application);
    let (ui, gallery) = solor_gallery::Gallery::prepare(solor::Ui::new())?;
    let root = |handle| gallery.into_root(Some(handle));
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    if let Some(policy) = memory_policy {
        return current_platform()?
            .with_gpu_memory_policy(policy)
            .run_window_with(window, ui, root);
    }
    run_window_with(window, ui, root)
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
