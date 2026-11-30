//! Launches the gallery on the current system platform.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
use clap::{Arg, Command};
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
use solor::px;
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
use solor_platform::{GpuMemoryPolicy, WindowOptions, current_platform};

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
fn main() -> anyhow::Result<()> {
    let args = Command::new("solor-gallery")
        .arg(
            Arg::new("gpu-memory-policy")
                .long("gpu-memory-policy")
                .value_parser(["performance", "memory-usage"])
                .help("Set the GPU device's allocation preference"),
        )
        .get_matches();
    let mut platform = current_platform()?;
    if let Some(policy) = args.get_one::<String>("gpu-memory-policy") {
        let policy = match policy.as_str() {
            "memory-usage" => GpuMemoryPolicy::MemoryUsage,
            "performance" => GpuMemoryPolicy::Performance,
            _ => unreachable!("validated by clap"),
        };
        platform = platform.with_gpu_memory_policy(policy);
    }
    let window = WindowOptions::new("Solor Gallery")
        .without_decorations()
        .app_id("solor.gallery")
        .size(px(800.0), px(560.0));
    let (ui, gallery) = solor_gallery::Gallery::prepare(solor::Ui::new())?;
    platform.run(|app| {
        app.open_window_with(window, ui, |handle| gallery.into_root(Some(handle)))?;
        Ok(())
    })
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
fn main() -> anyhow::Result<()> {
    use solor_platform::{WindowOptions, run_window};

    let ui = solor::Ui::with_font(
        include_bytes!("../../../fixtures/fonts/NotoSansCJKsc-fixture.otf").to_vec(),
    )?;
    let (ui, root) = solor_gallery::gallery(ui)?;
    run_window(WindowOptions::new("Solor Gallery"), ui, root)
}
