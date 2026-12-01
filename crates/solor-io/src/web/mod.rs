//! Browser file handles, file selection, downloads, and bounded HTTP reads.

mod download;
#[cfg(feature = "web-fetch")]
mod fetch;
mod file;
#[cfg(feature = "web-split")]
mod pages;
mod picker;
mod resource;

pub use download::download_file;
#[cfg(feature = "web-fetch")]
pub use fetch::fetch_bytes;
pub use file::selected_file;
#[cfg(feature = "web-split")]
#[doc(hidden)]
pub use pages::prepare_page;
pub use picker::pick_files;
pub use resource::BrowserResource;
