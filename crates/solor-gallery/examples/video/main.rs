//! A local video player with a seekable timeline.
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
mod borderless;
#[cfg(any(
    target_os = "linux",
    target_os = "macos",
    target_os = "ios",
    target_os = "windows",
    target_os = "android",
    all(target_arch = "wasm32", target_os = "unknown")
))]
mod player;
#[cfg(any(
    target_os = "linux",
    target_os = "macos",
    target_os = "ios",
    target_os = "windows",
    target_os = "android",
    all(target_arch = "wasm32", target_os = "unknown")
))]
mod timeline;

#[cfg(any(
    target_os = "linux",
    target_os = "macos",
    target_os = "ios",
    target_os = "windows",
    target_os = "android",
    all(target_arch = "wasm32", target_os = "unknown")
))]
#[solor_platform::main]
fn main() -> anyhow::Result<()> {
    player::run()
}

#[cfg(not(any(
    target_os = "linux",
    target_os = "macos",
    target_os = "ios",
    target_os = "windows",
    target_os = "android",
    all(target_arch = "wasm32", target_os = "unknown")
)))]
fn main() -> anyhow::Result<()> {
    anyhow::bail!(
        "local video playback requires the Android, iOS, Linux, macOS, Windows, or Web video backend"
    )
}
