//! File handles, asynchronous read and write sessions, and storage locations.

mod blocking;
mod executor;
mod file;
mod location;
mod native;
mod native_trash;
mod session;
mod transfer;

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub mod web;

pub use blocking::run_blocking;
#[cfg(feature = "wait-for-capacity")]
pub use blocking::run_blocking_when_ready;
pub use executor::IoExecutor;
pub use file::*;
pub use location::*;
pub use session::*;
pub use transfer::*;

pub(crate) fn unsupported(message: &str) -> anyhow::Error {
    std::io::Error::new(std::io::ErrorKind::Unsupported, message).into()
}
