//! Native macOS global menu bar (`NSMenu`) builder and action routing.
use crate::life::WindowLife;
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained, sel,
};
use objc2_app_kit::{
    NSApplication, NSControlStateValueOff, NSControlStateValueOn, NSEventModifierFlags, NSImage,
    NSMenu, NSMenuItem,
};
use objc2_foundation::{
    NSObject, NSObjectProtocol, NSOperatingSystemVersion, NSProcessInfo, NSString,
};
use solor::{
    keyboard::{Key, NamedKey, Shortcut},
    platform::{AppMenu, AppMenuItem, AppMenuRole, AppMenuSubmenu, AppMenuToggle, PlatformWindow},
};
use std::{
    cell::RefCell,
    rc::{Rc, Weak},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct KeyEquivalent {
    pub(crate) key: String,
    pub(crate) modifiers: NSEventModifierFlags,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PlannedMenu {
    pub(crate) application: Option<PlannedSubmenu>,
    pub(crate) top_level: Vec<PlannedSubmenu>,
    pub(crate) actions: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PlannedSubmenu {
    pub(crate) title: String,
    pub(crate) enabled: bool,
    pub(crate) icon_name: Option<String>,
    pub(crate) items: Vec<PlannedItem>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PlannedItem {
    Action {
        tag: isize,
        title: String,
        enabled: bool,
        checked: bool,
        shortcut: Option<KeyEquivalent>,
        icon_name: Option<String>,
    },
    Submenu(PlannedSubmenu),
    Separator,
}

pub(crate) struct PreparedMainMenu {
    pub(crate) menu_bar: Retained<NSMenu>,
    pub(crate) window_menu: Retained<NSMenu>,
    pub(crate) services_menu: Option<Retained<NSMenu>>,
}

/// Strips freedesktop/GTK `_` mnemonic markers while unescaping `__` to a literal `_`.
pub(crate) fn strip_mnemonic(label: &str) -> String {
    let mut out = String::with_capacity(label.len());
    let mut chars = label.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '_' {
            if let Some(next) = chars.next() {
                out.push(next);
            } else {
                out.push('_');
            }
        } else {
            out.push(ch);
        }
    }
    out
}

pub(crate) fn shortcut_to_key_equivalent(shortcut: &Shortcut) -> Option<KeyEquivalent> {
    let key = match shortcut.key() {
        Key::Character(ch) => ch.to_lowercase().to_string(),
        Key::Named(named) => named_key_equivalent(*named)?.to_owned(),
        Key::Text(_) => return None,
    };
    let resolved = shortcut.resolved_modifiers();
    let mut modifiers = NSEventModifierFlags::empty();
    if resolved.meta {
        modifiers |= NSEventModifierFlags::Command;
    }
    if resolved.shift {
        modifiers |= NSEventModifierFlags::Shift;
    }
    if resolved.alt {
        modifiers |= NSEventModifierFlags::Option;
    }
    if resolved.control {
        modifiers |= NSEventModifierFlags::Control;
    }
    Some(KeyEquivalent { key, modifiers })
}

fn named_key_equivalent(key: NamedKey) -> Option<&'static str> {
    match key {
        NamedKey::Enter => Some("\r"),
        NamedKey::Tab => Some("\t"),
        NamedKey::Escape => Some("\u{001B}"),
        NamedKey::Backspace => Some("\u{0008}"),
        NamedKey::Delete => Some("\u{F728}"),
        NamedKey::ArrowUp => Some("\u{F700}"),
        NamedKey::ArrowDown => Some("\u{F701}"),
        NamedKey::ArrowLeft => Some("\u{F702}"),
        NamedKey::ArrowRight => Some("\u{F703}"),
        NamedKey::Home => Some("\u{F729}"),
        NamedKey::End => Some("\u{F72B}"),
        NamedKey::PageUp => Some("\u{F72C}"),
        NamedKey::PageDown => Some("\u{F72D}"),
        NamedKey::F1 => Some("\u{F704}"),
        NamedKey::F2 => Some("\u{F705}"),
        NamedKey::F3 => Some("\u{F706}"),
        NamedKey::F4 => Some("\u{F707}"),
        NamedKey::F5 => Some("\u{F708}"),
        NamedKey::F6 => Some("\u{F709}"),
        NamedKey::F7 => Some("\u{F70A}"),
        NamedKey::F8 => Some("\u{F70B}"),
        NamedKey::F9 => Some("\u{F70C}"),
        NamedKey::F10 => Some("\u{F70D}"),
        NamedKey::F11 => Some("\u{F70E}"),
        NamedKey::F12 => Some("\u{F70F}"),
        NamedKey::F13 => Some("\u{F710}"),
        NamedKey::F14 => Some("\u{F711}"),
        NamedKey::F15 => Some("\u{F712}"),
        NamedKey::F16 => Some("\u{F713}"),
        NamedKey::F17 => Some("\u{F714}"),
        NamedKey::F18 => Some("\u{F715}"),
        NamedKey::F19 => Some("\u{F716}"),
        NamedKey::F20 => Some("\u{F717}"),
        NamedKey::F21 => Some("\u{F718}"),
        NamedKey::F22 => Some("\u{F719}"),
        NamedKey::F23 => Some("\u{F71A}"),
        NamedKey::F24 => Some("\u{F71B}"),
        _ => None,
    }
}

pub(crate) fn plan_app_menu(menu: &AppMenu) -> PlannedMenu {
    let mut actions = Vec::new();
    let mut application = None;
    let mut top_level = Vec::new();
    let mut loose_top_items = Vec::new();

    for item in &menu.items {
        match item {
            AppMenuItem::Submenu(sub) if sub.visible => {
                let planned = plan_submenu(sub, &mut actions);
                if application.is_none() && sub.role == Some(AppMenuRole::Application) {
                    application = Some(planned);
                } else {
                    top_level.push(planned);
                }
            }
            AppMenuItem::Submenu(_) | AppMenuItem::Separator => {}
            AppMenuItem::Action(action) if action.visible => {
                loose_top_items.push(plan_action(action, &mut actions));
            }
            AppMenuItem::Action(_) => {}
        }
    }

    if !loose_top_items.is_empty() {
        top_level.insert(
            0,
            PlannedSubmenu {
                title: "Menu".to_owned(),
                enabled: true,
                icon_name: None,
                items: loose_top_items,
            },
        );
    }

    PlannedMenu {
        application,
        top_level,
        actions,
    }
}

fn plan_submenu(submenu: &AppMenuSubmenu, actions: &mut Vec<String>) -> PlannedSubmenu {
    let mut items = Vec::with_capacity(submenu.items.len());
    let mut pending_separator = false;

    for item in &submenu.items {
        match item {
            AppMenuItem::Action(action) if action.visible => {
                if pending_separator && !items.is_empty() {
                    items.push(PlannedItem::Separator);
                }
                pending_separator = false;
                items.push(plan_action(action, actions));
            }
            AppMenuItem::Submenu(child) if child.visible => {
                if pending_separator && !items.is_empty() {
                    items.push(PlannedItem::Separator);
                }
                pending_separator = false;
                items.push(PlannedItem::Submenu(plan_submenu(child, actions)));
            }
            AppMenuItem::Separator => {
                if !items.is_empty() {
                    pending_separator = true;
                }
            }
            AppMenuItem::Action(_) | AppMenuItem::Submenu(_) => {}
        }
    }

    PlannedSubmenu {
        title: strip_mnemonic(&submenu.label),
        enabled: submenu.enabled,
        icon_name: submenu.icon_name.clone(),
        items,
    }
}

fn plan_action(action: &solor::platform::AppMenuAction, actions: &mut Vec<String>) -> PlannedItem {
    let tag = actions.len() as isize;
    actions.push(action.id.clone());
    let checked = matches!(
        action.toggle,
        Some(AppMenuToggle::Checkbox(true) | AppMenuToggle::Radio(true))
    );
    PlannedItem::Action {
        tag,
        title: strip_mnemonic(&action.label),
        enabled: action.enabled,
        checked,
        shortcut: action
            .shortcut
            .as_ref()
            .and_then(shortcut_to_key_equivalent),
        icon_name: action.icon_name.clone(),
    }
}

type MenuActionCallback = Rc<dyn Fn(isize)>;

pub(crate) struct TargetIvars {
    on_action: RefCell<Option<MenuActionCallback>>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = TargetIvars]
    pub(crate) struct SolorMenuTarget;

    unsafe impl NSObjectProtocol for SolorMenuTarget {}

    impl SolorMenuTarget {
        #[unsafe(method(solorMenuAction:))]
        fn solor_menu_action(&self, sender: Option<&NSMenuItem>) {
            let Some(item) = sender else {
                return;
            };
            let tag = item.tag();
            let handler = self.ivars().on_action.borrow().clone();
            if let Some(handler) = handler {
                handler(tag);
            }
        }
    }
);

impl SolorMenuTarget {
    pub(crate) fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let allocated = mtm.alloc::<Self>().set_ivars(TargetIvars {
            on_action: RefCell::new(None),
        });
        #[allow(unsafe_code)]
        // SAFETY: `NSObject::init` initializes a freshly allocated `SolorMenuTarget`.
        unsafe {
            msg_send![super(allocated), init]
        }
    }

    pub(crate) fn set_handler(&self, handler: Rc<dyn Fn(isize)>) {
        *self.ivars().on_action.borrow_mut() = Some(handler);
    }

    pub(crate) fn clear_handler(&self) {
        *self.ivars().on_action.borrow_mut() = None;
    }
}

#[cfg(feature = "tray")]
pub(crate) fn build_popup_menu(
    menu: &AppMenu,
    target: &SolorMenuTarget,
    mtm: MainThreadMarker,
) -> (Retained<NSMenu>, Vec<String>) {
    let mut actions = Vec::new();
    let ns_menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(""));
    ns_menu.setAutoenablesItems(false);
    let mut pending_separator = false;

    for item in &menu.items {
        match item {
            AppMenuItem::Action(action) if action.visible => {
                if pending_separator && ns_menu.numberOfItems() > 0 {
                    ns_menu.addItem(&NSMenuItem::separatorItem(mtm));
                }
                pending_separator = false;
                let planned = plan_action(action, &mut actions);
                add_planned_item(&ns_menu, &planned, target, mtm);
            }
            AppMenuItem::Submenu(sub) if sub.visible => {
                if pending_separator && ns_menu.numberOfItems() > 0 {
                    ns_menu.addItem(&NSMenuItem::separatorItem(mtm));
                }
                pending_separator = false;
                let planned = plan_submenu(sub, &mut actions);
                let (sub_item, _) = build_submenu_item(&planned, target, mtm);
                ns_menu.addItem(&sub_item);
            }
            AppMenuItem::Separator => {
                if ns_menu.numberOfItems() > 0 {
                    pending_separator = true;
                }
            }
            AppMenuItem::Action(_) | AppMenuItem::Submenu(_) => {}
        }
    }

    (ns_menu, actions)
}

pub(crate) struct MenuController {
    target: Retained<SolorMenuTarget>,
    active_owner: Option<(Weak<WindowLife>, usize, u64)>,
    actions: Vec<String>,
}

impl MenuController {
    pub(crate) fn new(mtm: MainThreadMarker) -> Self {
        Self {
            target: SolorMenuTarget::new(mtm),
            active_owner: None,
            actions: Vec::new(),
        }
    }

    pub(crate) fn set_handler(&self, handler: Rc<dyn Fn(isize)>) {
        self.target.set_handler(handler);
    }

    pub(crate) fn clear_handler(&self) {
        self.target.clear_handler();
    }

    pub(crate) fn resolve_action(&self, tag: isize) -> Option<(Rc<WindowLife>, String)> {
        let index = usize::try_from(tag).ok()?;
        let action_id = self.actions.get(index)?.clone();
        let life = self.active_owner.as_ref()?.0.upgrade()?;
        Some((life, action_id))
    }

    /// Computes a new AppKit menu bar if the effective menu owner or revision changed.
    pub(crate) fn prepare_sync(
        &mut self,
        candidate: Option<&Rc<WindowLife>>,
        mtm: MainThreadMarker,
    ) -> Option<PreparedMainMenu> {
        let next_owner = candidate.and_then(|life| {
            if life.is_open() && !life.blocked() && life.has_app_menu() {
                Some((
                    Rc::downgrade(life),
                    Rc::as_ptr(life) as usize,
                    life.app_menu_generation(),
                ))
            } else {
                None
            }
        });

        let unchanged = match (&self.active_owner, &next_owner) {
            (None, None) => true,
            (Some((_, prev_ptr, prev_gen)), Some((_, next_ptr, next_gen))) => {
                prev_ptr == next_ptr && prev_gen == next_gen
            }
            _ => false,
        };
        if unchanged {
            return None;
        }

        self.active_owner = next_owner;
        if let Some(life) = candidate
            && self.active_owner.is_some()
            && let Some(menu) = life.app_menu()
        {
            let plan = plan_app_menu(&menu);
            self.actions = plan.actions;
            return Some(build_app_menu_bar(
                plan.application.as_ref(),
                &plan.top_level,
                &self.target,
                mtm,
            ));
        }

        self.actions.clear();
        Some(build_default_menu_bar(mtm))
    }

    pub(crate) fn install_default_menu_bar(app: &NSApplication, mtm: MainThreadMarker) {
        if app.mainMenu().is_some() {
            return;
        }
        let prepared = build_default_menu_bar(mtm);
        install_prepared_menu_bar(app, prepared);
    }
}

pub(crate) fn install_prepared_menu_bar(app: &NSApplication, prepared: PreparedMainMenu) {
    app.setServicesMenu(prepared.services_menu.as_deref());
    app.setWindowsMenu(Some(&prepared.window_menu));
    app.setMainMenu(Some(&prepared.menu_bar));
}

fn build_app_menu_bar(
    application: Option<&PlannedSubmenu>,
    top_level: &[PlannedSubmenu],
    target: &SolorMenuTarget,
    mtm: MainThreadMarker,
) -> PreparedMainMenu {
    let menu_bar = NSMenu::new(mtm);
    let services_menu = if let Some(app_submenu) = application {
        let (app_item, _) = build_submenu_item(app_submenu, target, mtm);
        menu_bar.addItem(&app_item);
        None
    } else {
        let (app_item, services) = build_application_menu_item(mtm);
        menu_bar.addItem(&app_item);
        Some(services)
    };

    let mut custom_window_menu = None;
    for branch in top_level {
        let (branch_item, submenu) = build_submenu_item(branch, target, mtm);
        if custom_window_menu.is_none() && branch.title.eq_ignore_ascii_case("Window") {
            custom_window_menu = Some(submenu);
        }
        menu_bar.addItem(&branch_item);
    }

    let window_menu = if let Some(existing) = custom_window_menu {
        existing
    } else {
        let (window_item, window_menu) = build_standard_window_menu(mtm);
        menu_bar.addItem(&window_item);
        window_menu
    };

    PreparedMainMenu {
        menu_bar,
        window_menu,
        services_menu,
    }
}

fn build_default_menu_bar(mtm: MainThreadMarker) -> PreparedMainMenu {
    let menu_bar = NSMenu::new(mtm);
    let (app_item, services_menu) = build_application_menu_item(mtm);
    menu_bar.addItem(&app_item);
    let (window_item, window_menu) = build_standard_window_menu(mtm);
    menu_bar.addItem(&window_item);
    PreparedMainMenu {
        menu_bar,
        window_menu,
        services_menu: Some(services_menu),
    }
}

fn default_app_menu_label(prefix: &str, app_name: &str) -> String {
    let trimmed = app_name.trim();
    if trimmed.is_empty() {
        prefix.to_owned()
    } else {
        format!("{prefix} {trimmed}")
    }
}

fn build_application_menu_item(mtm: MainThreadMarker) -> (Retained<NSMenuItem>, Retained<NSMenu>) {
    let app_name = NSProcessInfo::processInfo().processName().to_string();
    let app_menu_item = NSMenuItem::new(mtm);
    let app_menu = NSMenu::new(mtm);
    let services_menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str("Services"));

    #[allow(unsafe_code)]
    // SAFETY: Standard AppKit `NSApplication` action selectors for the application menu.
    unsafe {
        let about_item = NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &NSString::from_str(&default_app_menu_label("About", &app_name)),
            Some(sel!(orderFrontStandardAboutPanel:)),
            &NSString::from_str(""),
        );
        app_menu.addItem(&about_item);
        app_menu.addItem(&NSMenuItem::separatorItem(mtm));

        let services_item = NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &NSString::from_str("Services"),
            None,
            &NSString::from_str(""),
        );
        services_item.setSubmenu(Some(&services_menu));
        app_menu.addItem(&services_item);
        app_menu.addItem(&NSMenuItem::separatorItem(mtm));

        let hide_item = NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &NSString::from_str(&default_app_menu_label("Hide", &app_name)),
            Some(sel!(hide:)),
            &NSString::from_str("h"),
        );
        app_menu.addItem(&hide_item);

        let hide_others_item = NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &NSString::from_str("Hide Others"),
            Some(sel!(hideOtherApplications:)),
            &NSString::from_str("h"),
        );
        hide_others_item.setKeyEquivalentModifierMask(
            NSEventModifierFlags::Command | NSEventModifierFlags::Option,
        );
        app_menu.addItem(&hide_others_item);

        let show_all_item = NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &NSString::from_str("Show All"),
            Some(sel!(unhideAllApplications:)),
            &NSString::from_str(""),
        );
        app_menu.addItem(&show_all_item);
        app_menu.addItem(&NSMenuItem::separatorItem(mtm));

        let quit_item = NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &NSString::from_str(&default_app_menu_label("Quit", &app_name)),
            Some(sel!(terminate:)),
            &NSString::from_str("q"),
        );
        app_menu.addItem(&quit_item);
    }

    app_menu_item.setSubmenu(Some(&app_menu));
    (app_menu_item, services_menu)
}

fn build_standard_window_menu(mtm: MainThreadMarker) -> (Retained<NSMenuItem>, Retained<NSMenu>) {
    let window_menu_item = NSMenuItem::new(mtm);
    let window_menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str("Window"));
    #[allow(unsafe_code)]
    // SAFETY: Standard AppKit `NSWindow` action selectors (`performClose:`, `performMiniaturize:`, `performZoom:`).
    unsafe {
        let close_item = NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &NSString::from_str("Close Window"),
            Some(sel!(performClose:)),
            &NSString::from_str("w"),
        );
        window_menu.addItem(&close_item);

        let minimize_item = NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &NSString::from_str("Minimize"),
            Some(sel!(performMiniaturize:)),
            &NSString::from_str("m"),
        );
        window_menu.addItem(&minimize_item);

        let zoom_item = NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &NSString::from_str("Zoom"),
            Some(sel!(performZoom:)),
            &NSString::from_str(""),
        );
        window_menu.addItem(&zoom_item);
    }
    window_menu_item.setSubmenu(Some(&window_menu));
    (window_menu_item, window_menu)
}

pub(crate) fn resolve_macos_menu_symbol(icon_name: &str) -> &str {
    match icon_name {
        "preferences-system" | "preferences-other" | "settings" | "configure" => "gearshape",
        "document-new" => "doc.badge.plus",
        "document-open" => "folder",
        "document-save" | "document-save-as" => "square.and.arrow.down",
        "document-print" => "printer",
        "edit-copy" => "doc.on.doc",
        "edit-cut" => "scissors",
        "edit-paste" => "clipboard",
        "edit-undo" => "arrow.uturn.backward",
        "edit-redo" => "arrow.uturn.forward",
        "edit-find" => "magnifyingglass",
        "edit-delete" => "trash",
        "application-exit" | "window-close" => "xmark.circle",
        "help-about" => "info.circle",
        "help-contents" => "questionmark.circle",
        "view-refresh" => "arrow.clockwise",
        "zoom-in" => "plus.magnifyingglass",
        "zoom-out" => "minus.magnifyingglass",
        "list-add" => "plus",
        "list-remove" => "minus",
        _ => icon_name,
    }
}

fn menu_item_symbol_image(icon_name: Option<&str>) -> Option<Retained<NSImage>> {
    let raw = icon_name?.trim();
    if raw.is_empty() {
        return None;
    }
    let has_sf_symbols =
        NSProcessInfo::processInfo().isOperatingSystemAtLeastVersion(NSOperatingSystemVersion {
            majorVersion: 11,
            minorVersion: 0,
            patchVersion: 0,
        });
    if !has_sf_symbols {
        return None;
    }
    let symbol = resolve_macos_menu_symbol(raw);
    NSImage::imageWithSystemSymbolName_accessibilityDescription(&NSString::from_str(symbol), None)
}

fn build_submenu_item(
    planned: &PlannedSubmenu,
    target: &SolorMenuTarget,
    mtm: MainThreadMarker,
) -> (Retained<NSMenuItem>, Retained<NSMenu>) {
    let title = NSString::from_str(&planned.title);
    let submenu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &title);
    submenu.setAutoenablesItems(false);

    for item in &planned.items {
        add_planned_item(&submenu, item, target, mtm);
    }

    #[allow(unsafe_code)]
    // SAFETY: Submenu parent items pass `None` action and empty key equivalent per AppKit convention.
    let item = unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &title,
            None,
            &NSString::from_str(""),
        )
    };
    item.setEnabled(planned.enabled);
    if let Some(image) = menu_item_symbol_image(planned.icon_name.as_deref()) {
        item.setImage(Some(&image));
    }
    item.setSubmenu(Some(&submenu));
    (item, submenu)
}

fn add_planned_item(
    menu: &NSMenu,
    item: &PlannedItem,
    target: &SolorMenuTarget,
    mtm: MainThreadMarker,
) {
    match item {
        PlannedItem::Action {
            tag,
            title,
            enabled,
            checked,
            shortcut,
            icon_name,
        } => {
            let key_eq = shortcut
                .as_ref()
                .map_or_else(|| NSString::from_str(""), |eq| NSString::from_str(&eq.key));
            #[allow(unsafe_code)]
            // SAFETY: `solorMenuAction:` matches `SolorMenuTarget::solor_menu_action` taking `Option<&NSMenuItem>`.
            let menu_item = unsafe {
                NSMenuItem::initWithTitle_action_keyEquivalent(
                    NSMenuItem::alloc(mtm),
                    &NSString::from_str(title),
                    Some(sel!(solorMenuAction:)),
                    &key_eq,
                )
            };
            #[allow(unsafe_code)]
            // SAFETY: `target` is a live main-thread `SolorMenuTarget`.
            unsafe {
                menu_item.setTarget(Some(target));
            }
            menu_item.setTag(*tag);
            menu_item.setEnabled(*enabled);
            let state = if *checked {
                NSControlStateValueOn
            } else {
                NSControlStateValueOff
            };
            menu_item.setState(state);
            if let Some(eq) = shortcut {
                menu_item.setKeyEquivalentModifierMask(eq.modifiers);
            }
            if let Some(image) = menu_item_symbol_image(icon_name.as_deref()) {
                menu_item.setImage(Some(&image));
            }
            menu.addItem(&menu_item);
        }
        PlannedItem::Submenu(child) => {
            let (child_item, _) = build_submenu_item(child, target, mtm);
            menu.addItem(&child_item);
        }
        PlannedItem::Separator => {
            menu.addItem(&NSMenuItem::separatorItem(mtm));
        }
    }
}

#[cfg(test)]
#[path = "../tests/unit/menu.rs"]
mod tests;
