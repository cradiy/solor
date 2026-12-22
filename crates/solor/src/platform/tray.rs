//! Application-owned status items that can outlive every window.
use super::AppMenu;
use crate::{ImageAsset, ScrollAxis};

/// Icon, hover text and native menu published as one snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrayOptions {
    icons: Vec<ImageAsset>,
    /// Text shown when hovering over the item.
    pub tooltip: String,
    /// Menu actions use the same identifiers as window application menus.
    pub menu: AppMenu,
}

impl TrayOptions {
    /// Creates a tray item with one image in device pixels.
    pub fn new(icon: ImageAsset) -> Self {
        Self {
            icons: vec![icon],
            tooltip: String::new(),
            menu: AppMenu::default(),
        }
    }

    /// Adds another pixel size of the same artwork for high-density displays.
    pub fn icon_variant(mut self, icon: ImageAsset) -> Self {
        self.icons.push(icon);
        self
    }

    /// All supplied representations, including the original image.
    pub fn icons(&self) -> &[ImageAsset] {
        &self.icons
    }

    /// Sets the hover text.
    pub fn tooltip(mut self, text: impl Into<String>) -> Self {
        self.tooltip = text.into();
        self
    }

    /// Sets the native context menu.
    pub fn menu(mut self, menu: impl Into<AppMenu>) -> Self {
        self.menu = menu.into();
        self
    }
}

/// A desktop interaction with one tray item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrayEvent {
    /// The host's primary activation gesture.
    Activate,
    /// The host's secondary activation gesture.
    SecondaryActivate,
    /// Scroll input over the icon in host-provided units.
    Scroll {
        /// Direction of travel.
        axis: ScrollAxis,
        /// Signed distance reported by the host.
        delta: i32,
    },
    /// The stable action ID from the item's menu.
    MenuAction(String),
}
