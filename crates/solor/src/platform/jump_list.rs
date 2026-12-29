use std::ffi::OsString;

/// Application shortcuts shown by the desktop shell, even when no window is open.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct JumpList {
    /// Launch tasks in display order.
    pub tasks: Vec<JumpListTask>,
    /// Show the system-managed recent documents category.
    pub recent_documents: bool,
}

/// Launches the current executable with a distinct argument list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JumpListTask {
    /// Label displayed by the shell.
    pub title: String,
    /// At least one argument, excluding the executable. Pass each value unquoted.
    pub arguments: Vec<OsString>,
}

impl JumpListTask {
    /// Creates a shortcut such as `JumpListTask::new("New window", ["--new-window"])`.
    pub fn new(
        title: impl Into<String>,
        arguments: impl IntoIterator<Item = impl Into<OsString>>,
    ) -> Self {
        Self {
            title: title.into(),
            arguments: arguments.into_iter().map(Into::into).collect(),
        }
    }
}
