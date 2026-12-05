use std::path::PathBuf;

use anyhow::{Result, ensure};

/// A named group of filename extensions in a file picker.
#[derive(Clone, Debug)]
pub struct FileFilter {
    /// Label shown on systems with a filter menu.
    pub name: String,
    /// Literal extensions without a leading dot, such as `png` and `jpg`.
    pub extensions: Vec<String>,
}

/// Presentation options for a system file or directory dialog.
/// The desktop pickers apply these. Android and the browser supply their own
/// labels and starting location.
#[derive(Clone, Debug, Default)]
pub struct PickerOptions {
    /// Optional dialog title.
    pub title: Option<String>,
    /// Optional label for the confirmation button.
    pub accept_label: Option<String>,
    /// Suggested starting directory.
    pub initial_directory: Option<PathBuf>,
}

impl PickerOptions {
    /// Sets the dialog title.
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Sets the confirmation button label.
    pub fn accept_label(mut self, label: impl Into<String>) -> Self {
        self.accept_label = Some(label.into());
        self
    }

    /// Suggests the directory shown when the picker opens.
    pub fn initial_directory(mut self, directory: impl Into<PathBuf>) -> Self {
        self.initial_directory = Some(directory.into());
        self
    }

    /// Checks that the dialog labels and initial directory are valid.
    pub fn validate(&self) -> Result<()> {
        for label in self.title.iter().chain(&self.accept_label) {
            ensure!(!label.contains('\0'), "picker labels cannot contain NUL");
        }
        if let Some(dir) = &self.initial_directory {
            ensure!(
                !dir.as_os_str().is_empty() && !dir.as_os_str().as_encoded_bytes().contains(&0),
                "invalid picker directory"
            );
        }
        Ok(())
    }
}

/// Options for opening existing files. The default accepts all file types.
#[derive(Clone, Debug, Default)]
pub struct FilePickerOptions {
    /// Presentation options for the file dialog.
    pub dialog: PickerOptions,
    /// Named extension filters. Hosts may combine the groups.
    pub filters: Vec<FileFilter>,
}

impl FilePickerOptions {
    /// Sets the dialog title.
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.dialog = self.dialog.title(title);
        self
    }

    /// Sets the confirmation button label.
    pub fn accept_label(mut self, label: impl Into<String>) -> Self {
        self.dialog = self.dialog.accept_label(label);
        self
    }

    /// Suggests the directory shown when the picker opens.
    pub fn initial_directory(mut self, directory: impl Into<PathBuf>) -> Self {
        self.dialog = self.dialog.initial_directory(directory);
        self
    }

    /// Adds a named group of file extensions, for example `.filter("Images", ["png", "jpg"])`.
    pub fn filter(
        mut self,
        name: impl Into<String>,
        extensions: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        self.filters.push(FileFilter {
            name: name.into(),
            extensions: extensions.into_iter().map(Into::into).collect(),
        });
        self
    }

    /// Checks that the options can be represented by a native chooser.
    pub fn validate(&self) -> Result<()> {
        self.dialog.validate()?;
        for filter in &self.filters {
            ensure!(
                !filter.name.is_empty() && !filter.name.contains('\0'),
                "invalid file filter name"
            );
            ensure!(
                !filter.extensions.is_empty(),
                "file filter requires at least one extension"
            );
            for ext in &filter.extensions {
                ensure!(
                    !ext.is_empty()
                        && ext
                            .chars()
                            .all(|c| c.is_alphanumeric() || matches!(c, '+' | '-' | '_')),
                    "invalid filename extension {ext:?}"
                );
            }
        }
        Ok(())
    }
}
