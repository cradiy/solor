//! Read-only browser file handles and file selection.

mod file;
mod picker;
mod resource;

pub use file::selected_file;
pub use picker::pick_files;
