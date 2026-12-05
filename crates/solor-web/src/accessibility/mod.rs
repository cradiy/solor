#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod dom;
pub(crate) mod model;

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub(crate) use dom::{Accessibility, listen};
