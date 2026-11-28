//! System media playback backends.
#[cfg(all(feature = "audio", not(target_family = "wasm")))]
mod audio;
#[cfg(all(feature = "audio", not(target_family = "wasm")))]
pub use audio::SystemAudioBackend;

#[cfg(all(feature = "network", not(target_family = "wasm")))]
pub mod network;
