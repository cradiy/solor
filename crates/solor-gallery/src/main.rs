//! Launches the gallery on the current system platform.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
use clap::{Arg, Command};
use solor::px;
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
use solor_platform::GpuMemoryPolicy;
use solor_platform::{WindowOptions, current_platform};

fn main() -> anyhow::Result<()> {
    let platform = current_platform()?;
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    let platform = match gpu_memory_policy() {
        Some(policy) => platform.with_gpu_memory_policy(policy),
        None => platform,
    };
    let window = WindowOptions::new("Solor Gallery")
        .without_decorations()
        .app_id("solor.gallery")
        .size(px(800.0), px(560.0));
    let (ui, gallery) = solor_gallery::Gallery::prepare(solor::Ui::new())?;
    platform.run_window_with(window, ui, |handle| gallery.into_root(Some(handle)))
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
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
