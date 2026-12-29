//! Application menu descriptions and host presentation mode.
use crate::keyboard::Shortcut;
use std::io::{Error, ErrorKind, Result};

/// Where the window's application menu is currently presented.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AppMenuPresentation {
    /// The application presents its own menu locally.
    #[default]
    Local,
    /// The host presents a native menu bar inside this window's frame.
    Window,
    /// The compositor or desktop shell presents the exported menu globally.
    Global,
}

/// Toggle state for a checkable or radio [`AppMenuAction`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppMenuToggle {
    /// A checkmark toggle item.
    Checkbox(bool),
    /// A mutually exclusive radio item.
    Radio(bool),
}

/// Semantic role for a top-level [`AppMenuSubmenu`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppMenuRole {
    /// Primary application menu (such as About, Settings, and Quit).
    ///
    /// On Linux Wayland (Afar/Molon), exported on direct children of root node `0`
    /// as `x-afar-role = "application"` so the shell binds it to the bold application title.
    /// On macOS, populates the native application menu at the start of the menu bar.
    Application,
}

/// An actionable item inside an [`AppMenu`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppMenuAction {
    /// Stable application-defined identifier delivered when the item is activated.
    pub id: String,
    /// Display label, optionally containing `_` before a mnemonic character.
    pub label: String,
    /// Whether the user can trigger the action.
    pub enabled: bool,
    /// Whether the item should be shown.
    pub visible: bool,
    /// Optional keyboard shortcut hint shown next to the label.
    pub shortcut: Option<Shortcut>,
    /// Optional checkbox or radio state.
    pub toggle: Option<AppMenuToggle>,
    /// Optional freedesktop icon name hint.
    pub icon_name: Option<String>,
}

impl AppMenuAction {
    /// Creates an enabled, visible action item with no shortcut, toggle state, or icon.
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            enabled: true,
            visible: true,
            shortcut: None,
            toggle: None,
            icon_name: None,
        }
    }

    /// Sets whether the action can be triggered.
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Sets whether the action is visible.
    pub fn visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }

    /// Attaches a keyboard shortcut display hint.
    pub fn shortcut(mut self, shortcut: Shortcut) -> Self {
        self.shortcut = Some(shortcut);
        self
    }

    /// Marks the action as a checkbox item with its current state.
    pub fn checkbox(mut self, checked: bool) -> Self {
        self.toggle = Some(AppMenuToggle::Checkbox(checked));
        self
    }

    /// Marks the action as a radio item with its current state.
    pub fn radio(mut self, selected: bool) -> Self {
        self.toggle = Some(AppMenuToggle::Radio(selected));
        self
    }

    /// Sets a named icon hint.
    pub fn icon_name(mut self, icon_name: impl Into<String>) -> Self {
        self.icon_name = Some(icon_name.into());
        self
    }

    fn validate(&self) -> Result<()> {
        if self.id.is_empty() {
            return Err(Error::new(
                ErrorKind::InvalidInput,
                "app menu action id cannot be empty",
            ));
        }
        check_no_nul("app menu action id", &self.id)?;
        check_no_nul("app menu action label", &self.label)?;
        if let Some(icon) = &self.icon_name {
            check_no_nul("app menu icon name", icon)?;
        }
        Ok(())
    }
}

/// A submenu or top-level menu-bar branch inside an [`AppMenu`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppMenuSubmenu {
    /// Optional application-defined identifier used to preserve structure across updates.
    pub id: Option<String>,
    /// Display label, optionally containing `_` before a mnemonic character.
    pub label: String,
    /// Whether the submenu can be opened.
    pub enabled: bool,
    /// Whether the submenu is visible.
    pub visible: bool,
    /// Optional freedesktop icon name hint.
    pub icon_name: Option<String>,
    /// Optional semantic role for a top-level submenu.
    pub role: Option<AppMenuRole>,
    /// Ordered entries inside this submenu.
    pub items: Vec<AppMenuItem>,
}

impl AppMenuSubmenu {
    /// Creates an enabled, visible submenu with the given label and items.
    pub fn new(label: impl Into<String>, items: Vec<AppMenuItem>) -> Self {
        Self {
            id: None,
            label: label.into(),
            enabled: true,
            visible: true,
            icon_name: None,
            role: None,
            items,
        }
    }

    /// Creates an enabled, visible application menu submenu (`AppMenuRole::Application`).
    ///
    /// Pass the application's display name as `label`, or an empty string to let shells
    /// such as Molon fall back to the `.desktop` / window application name.
    pub fn application(label: impl Into<String>, items: Vec<AppMenuItem>) -> Self {
        Self::new(label, items).role(AppMenuRole::Application)
    }

    /// Assigns an optional identifier for this submenu.
    pub fn id(mut self, id: impl Into<String>) -> Self {
        self.id = Some(id.into());
        self
    }

    /// Assigns a semantic role for this top-level submenu.
    pub fn role(mut self, role: AppMenuRole) -> Self {
        self.role = Some(role);
        self
    }

    /// Sets whether the submenu is enabled.
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Sets whether the submenu is visible.
    pub fn visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }

    /// Sets a named icon hint.
    pub fn icon_name(mut self, icon_name: impl Into<String>) -> Self {
        self.icon_name = Some(icon_name.into());
        self
    }

    /// Appends one child item to the submenu.
    pub fn item(mut self, item: AppMenuItem) -> Self {
        self.items.push(item);
        self
    }

    fn validate(&self) -> Result<()> {
        if let Some(id) = &self.id {
            check_no_nul("app menu submenu id", id)?;
        }
        check_no_nul("app menu submenu label", &self.label)?;
        if let Some(icon) = &self.icon_name {
            check_no_nul("app menu icon name", icon)?;
        }
        for item in &self.items {
            item.validate()?;
        }
        Ok(())
    }
}

/// One entry in an [`AppMenu`] or [`AppMenuSubmenu`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AppMenuItem {
    /// A clickable item.
    Action(AppMenuAction),
    /// A nested submenu.
    Submenu(AppMenuSubmenu),
    /// A visual separator line.
    Separator,
}

impl AppMenuItem {
    /// Creates an enabled, visible action item.
    pub fn action(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self::Action(AppMenuAction::new(id, label))
    }

    /// Creates an enabled, visible submenu item.
    pub fn submenu(label: impl Into<String>, items: Vec<AppMenuItem>) -> Self {
        Self::Submenu(AppMenuSubmenu::new(label, items))
    }

    /// Creates an enabled, visible application menu submenu item (`AppMenuRole::Application`).
    pub fn application_submenu(label: impl Into<String>, items: Vec<AppMenuItem>) -> Self {
        Self::Submenu(AppMenuSubmenu::application(label, items))
    }

    /// Creates a separator entry.
    pub fn separator() -> Self {
        Self::Separator
    }

    fn validate(&self) -> Result<()> {
        match self {
            Self::Action(action) => action.validate(),
            Self::Submenu(submenu) => submenu.validate(),
            Self::Separator => Ok(()),
        }
    }
}

/// Top-level application menu structure exported for a window.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AppMenu {
    /// Ordered top-level menu entries, typically [`AppMenuItem::Submenu`] items.
    pub items: Vec<AppMenuItem>,
}

impl<const N: usize> From<[AppMenuItem; N]> for AppMenu {
    fn from(items: [AppMenuItem; N]) -> Self {
        Self::new(items.into())
    }
}

impl AppMenu {
    /// Creates a menu containing the given top-level entries.
    pub fn new(items: Vec<AppMenuItem>) -> Self {
        Self { items }
    }

    /// Appends one top-level entry.
    pub fn item(mut self, item: AppMenuItem) -> Self {
        self.items.push(item);
        self
    }

    /// Returns true when the menu has no top-level entries.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Validates that action identifiers are non-empty and strings contain no NUL bytes.
    pub fn validate(&self) -> Result<()> {
        for item in &self.items {
            item.validate()?;
        }
        Ok(())
    }
}

fn check_no_nul(field: &str, value: &str) -> Result<()> {
    if value.contains('\0') {
        return Err(Error::new(
            ErrorKind::InvalidInput,
            format!("{field} contains a null byte"),
        ));
    }
    Ok(())
}
