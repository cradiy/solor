//! Browser file handles, file selection, downloads, and bounded HTTP reads.

mod download;
#[cfg(feature = "web-fetch")]
mod fetch;
mod file;
mod picker;
mod resource;

pub use download::download_file;
#[cfg(feature = "web-fetch")]
pub use fetch::fetch_bytes;
pub use file::selected_file;
pub use picker::pick_files;
pub use resource::BrowserResource;
