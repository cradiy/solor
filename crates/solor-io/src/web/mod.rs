//! Browser file and directory handles, selection, downloads, and bounded HTTP reads.

mod bookmark;
mod directory;
mod download;
mod edit;
#[cfg(feature = "web-fetch")]
mod fetch;
mod file;
#[cfg(feature = "web-split")]
mod pages;
mod picker;
mod resource;
mod storage;
mod writer;

pub(crate) use storage::app_storage;

pub use directory::pick_directory;
pub use download::download_file;
pub use edit::{pick_file_for_edit, pick_save_file};
#[cfg(feature = "web-fetch")]
pub use fetch::fetch_bytes;
pub use file::{file_snapshot, selected_file};
#[cfg(feature = "web-split")]
#[doc(hidden)]
pub use pages::prepare_page;
pub use picker::pick_files;
pub use resource::BrowserResource;
pub use storage::pick_directory_for_edit;
