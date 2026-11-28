//! A local video player with a seekable timeline.
#[cfg(target_os = "linux")]
mod borderless;
#[cfg(target_os = "linux")]
mod player;
#[cfg(target_os = "linux")]
mod timeline;

#[cfg(target_os = "linux")]
fn main() -> anyhow::Result<()> {
    player::run()
}

#[cfg(not(target_os = "linux"))]
fn main() -> anyhow::Result<()> {
    anyhow::bail!("local video playback requires the Linux video backend")
}
