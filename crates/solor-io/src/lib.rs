//! Asynchronous file access, blocking work, and timers.

mod blocking;
mod executor;
mod file;
mod location;
mod native;
mod native_trash;
mod session;
#[cfg_attr(
    all(target_arch = "wasm32", target_os = "unknown"),
    path = "web/timer.rs"
)]
mod timer;
mod transfer;

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub mod web;

pub use blocking::run_blocking;
#[cfg(feature = "wait-for-capacity")]
pub use blocking::run_blocking_when_ready;
pub use executor::IoExecutor;
pub use file::*;
pub use location::*;
#[doc(hidden)]
pub use native::open_regular_file;
pub use session::*;
pub use transfer::*;

/// Waits for a monotonic duration measured from the future's first poll.
/// Native timers share a thread independent of UI and blocking workers. In a
/// browser, poll on the window's thread. The browser may throttle pending timers.
/// Dropping the future cancels a pending timer. A wake already dispatched can
/// race with cancellation. Returns an error if a timer cannot be scheduled.
pub async fn sleep(duration: std::time::Duration) -> std::io::Result<()> {
    timer::sleep(duration).await
}

pub(crate) fn unsupported(message: &str) -> anyhow::Error {
    std::io::Error::new(std::io::ErrorKind::Unsupported, message).into()
}
