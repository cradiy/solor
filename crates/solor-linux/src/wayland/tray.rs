//! StatusNotifierItem and DBusMenu publication on the session bus.
use super::app_menu::shortcut_to_dbusmenu;
use anyhow::{Context as _, Result, ensure};
use ksni::{blocking::TrayMethods, menu};
use solor::{
    ImageAsset, ScrollAxis,
    platform::{AppMenu, AppMenuItem, AppMenuToggle, ApplicationSender, TrayEvent, TrayOptions},
};
use std::sync::atomic::{AtomicU64, Ordering};

/// A published item. Dropping it requests removal from the session bus.
pub struct StatusNotifier(ksni::blocking::Handle<Item>);

impl StatusNotifier {
    /// Publishes the item even if the desktop watcher starts later.
    pub fn new(options: TrayOptions, events: ApplicationSender<TrayEvent>) -> Result<Self> {
        static NEXT_ID: AtomicU64 = AtomicU64::new(1);
        let name = std::env::current_exe()
            .ok()
            .and_then(|path| Some(path.file_stem()?.to_str()?.to_owned()))
            .unwrap_or_else(|| "solor".into());
        let item = Item {
            id: format!("{name}-{}", NEXT_ID.fetch_add(1, Ordering::Relaxed)),
            content: Content::new(options)?,
            events: Some(events),
        };
        let sandboxed =
            std::path::Path::new("/.flatpak-info").exists() || std::env::var_os("SNAP").is_some();
        let handle = item
            .assume_sni_available(true)
            .disable_dbus_name(sandboxed)
            .spawn()
            .context("publish system tray item")?;
        Ok(Self(handle))
    }

    /// Replaces the snapshot without changing the registered item or its event channel.
    pub fn update(&self, options: TrayOptions) -> Result<()> {
        let content = Content::new(options)?;
        self.0
            .update(move |item| item.content = content)
            .context("tray service has stopped")
    }
}

impl Drop for StatusNotifier {
    fn drop(&mut self) {
        // Finish dispatching the click that requested removal before closing the bus.
        self.0.update(|item| item.events.take());
        self.0.shutdown();
    }
}

struct Content {
    tooltip: String,
    icons: Vec<ksni::Icon>,
    menu: AppMenu,
}

impl Content {
    fn new(options: TrayOptions) -> Result<Self> {
        options.menu.validate()?;
        ensure!(
            !options.tooltip.contains('\0'),
            "tray tooltip contains a null byte"
        );
        let icons = options.icons().iter().map(pixmap).collect::<Result<_>>()?;
        Ok(Self {
            tooltip: options.tooltip,
            icons,
            menu: options.menu,
        })
    }
}

fn pixmap(image: &ImageAsset) -> Result<ksni::Icon> {
    let size = image.dimensions();
    let width = i32::try_from(size.width)?;
    let height = i32::try_from(size.height)?;
    // Solor stores premultiplied RGBA. The host expects straight ARGB in wire order.
    let mut data = Vec::with_capacity(image.pixels().len() * 4);
    for &[r, g, b, a] in image.pixels() {
        let straight = |c: u8| match a {
            0 | 255 => c,
            _ => ((u16::from(c) * 255 + u16::from(a) / 2) / u16::from(a)) as u8,
        };
        data.extend_from_slice(&[a, straight(r), straight(g), straight(b)]);
    }
    Ok(ksni::Icon {
        width,
        height,
        data,
    })
}

struct Item {
    id: String,
    content: Content,
    events: Option<ApplicationSender<TrayEvent>>,
}

impl Item {
    fn send(&self, event: TrayEvent) {
        if let Some(events) = &self.events
            && let Err(std::sync::mpsc::TrySendError::Full(_)) = events.try_send(event)
        {
            log::warn!("tray event queue full for {}", self.id);
        }
    }
}

impl ksni::Tray for Item {
    fn id(&self) -> String {
        self.id.clone()
    }

    fn title(&self) -> String {
        if self.content.tooltip.is_empty() {
            self.id()
        } else {
            self.content.tooltip.clone()
        }
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        self.content.icons.clone()
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip {
            title: self.content.tooltip.clone(),
            ..Default::default()
        }
    }

    fn activate(&mut self, _: i32, _: i32) {
        self.send(TrayEvent::Activate);
    }

    fn secondary_activate(&mut self, _: i32, _: i32) {
        self.send(TrayEvent::SecondaryActivate);
    }

    fn scroll(&mut self, delta: i32, orientation: ksni::Orientation) {
        let axis = match orientation {
            ksni::Orientation::Horizontal => ScrollAxis::Horizontal,
            ksni::Orientation::Vertical => ScrollAxis::Vertical,
        };
        self.send(TrayEvent::Scroll { axis, delta });
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        menu_items(&self.content.menu.items, true)
    }
}

fn menu_items(items: &[AppMenuItem], parent_enabled: bool) -> Vec<ksni::MenuItem<Item>> {
    items
        .iter()
        .map(|item| match item {
            AppMenuItem::Separator => ksni::MenuItem::Separator,
            AppMenuItem::Submenu(branch) => menu::SubMenu {
                label: branch.label.clone(),
                enabled: branch.enabled,
                visible: branch.visible,
                icon_name: branch.icon_name.clone().unwrap_or_default(),
                submenu: menu_items(
                    &branch.items,
                    parent_enabled && branch.enabled && branch.visible,
                ),
                ..Default::default()
            }
            .into(),
            AppMenuItem::Action(action) => {
                let label = action.label.clone();
                let enabled = action.enabled;
                let visible = action.visible;
                let icon_name = action.icon_name.clone().unwrap_or_default();
                let shortcut = action
                    .shortcut
                    .as_ref()
                    .map(shortcut_to_dbusmenu)
                    .unwrap_or_default();
                let id = action.id.clone();
                let activate = move |item: &mut Item| {
                    if parent_enabled && enabled && visible {
                        item.send(TrayEvent::MenuAction(id.clone()));
                    }
                };
                match action.toggle {
                    None => menu::StandardItem {
                        label,
                        enabled,
                        visible,
                        icon_name,
                        shortcut,
                        activate: Box::new(activate),
                        ..Default::default()
                    }
                    .into(),
                    Some(AppMenuToggle::Checkbox(checked)) => menu::CheckmarkItem {
                        label,
                        enabled,
                        visible,
                        icon_name,
                        shortcut,
                        checked,
                        activate: Box::new(activate),
                        ..Default::default()
                    }
                    .into(),
                    Some(AppMenuToggle::Radio(selected)) => menu::RadioGroup {
                        selected: usize::from(!selected),
                        options: vec![menu::RadioItem {
                            label,
                            enabled,
                            visible,
                            icon_name,
                            shortcut,
                            ..Default::default()
                        }],
                        select: Box::new(move |item, _| activate(item)),
                    }
                    .into(),
                }
            }
        })
        .collect()
}

#[cfg(test)]
#[path = "../../tests/unit/tray.rs"]
mod tests;
