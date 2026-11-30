//! Browser file handles, file selection, and bounded HTTP reads.

#[cfg(feature = "web-fetch")]
mod fetch;
mod file;
mod picker;
mod resource;

#[cfg(feature = "web-fetch")]
pub use fetch::fetch_bytes;
pub use file::selected_file;
pub use picker::pick_files;
