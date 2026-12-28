use crate::wayland::wake::EventWake;
use anyhow::{Context as _, Result};
use dbus::{
    Message, Signature,
    arg::{Append, Arg, ArgType, IterAppend, PropMap, RefArg, Variant},
    blocking::Connection,
    channel::{BusType, Channel},
    message::MatchRule,
};
use rustix::{
    event::{PollFd, PollFlags, poll},
    io::retry_on_intr,
};
use solor::{
    keyboard::{Key, NamedKey, Shortcut},
    platform::{AppMenu, AppMenuItem, AppMenuRole, AppMenuToggle},
};
use std::{
    collections::{HashMap, HashSet},
    ffi::CStr,
    os::fd::BorrowedFd,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    task::Wake,
    thread::{self, JoinHandle},
    time::Duration,
};

pub(super) const DBUSMENU_INTERFACE: &str = "com.canonical.dbusmenu";
pub(super) const AFAR_ROLE_PROPERTY: &str = "x-afar-role";
const PROPERTIES_INTERFACE: &str = "org.freedesktop.DBus.Properties";
const INTROSPECT_INTERFACE: &str = "org.freedesktop.DBus.Introspectable";
const DBUS_SERVICE: &str = "org.freedesktop.DBus";
const DBUS_PATH: &str = "/org/freedesktop/DBus";
const KDE_REGISTRAR_SERVICE: &str = "com.canonical.AppMenu.Registrar";

const INTROSPECT_XML: &str = r#"<!DOCTYPE node PUBLIC "-//freedesktop//DTD D-BUS Object Introspection 1.0//EN"
"http://www.freedesktop.org/standards/dbus/1.0/introspect.dtd">
<node>
  <interface name="org.freedesktop.DBus.Introspectable">
    <method name="Introspect">
      <arg name="xml" type="s" direction="out"/>
    </method>
  </interface>
  <interface name="org.freedesktop.DBus.Properties">
    <method name="Get">
      <arg name="interface" type="s" direction="in"/>
      <arg name="property" type="s" direction="in"/>
      <arg name="value" type="v" direction="out"/>
    </method>
    <method name="GetAll">
      <arg name="interface" type="s" direction="in"/>
      <arg name="properties" type="a{sv}" direction="out"/>
    </method>
  </interface>
  <interface name="com.canonical.dbusmenu">
    <property name="Version" type="u" access="read"/>
    <property name="TextDirection" type="s" access="read"/>
    <property name="Status" type="s" access="read"/>
    <property name="IconThemePath" type="as" access="read"/>
    <method name="GetLayout">
      <arg name="parentId" type="i" direction="in"/>
      <arg name="recursionDepth" type="i" direction="in"/>
      <arg name="propertyNames" type="as" direction="in"/>
      <arg name="revision" type="u" direction="out"/>
      <arg name="layout" type="(ia{sv}av)" direction="out"/>
    </method>
    <method name="GetGroupProperties">
      <arg name="ids" type="ai" direction="in"/>
      <arg name="propertyNames" type="as" direction="in"/>
      <arg name="properties" type="a(ia{sv})" direction="out"/>
    </method>
    <method name="GetProperty">
      <arg name="id" type="i" direction="in"/>
      <arg name="name" type="s" direction="in"/>
      <arg name="value" type="v" direction="out"/>
    </method>
    <method name="Event">
      <arg name="id" type="i" direction="in"/>
      <arg name="eventId" type="s" direction="in"/>
      <arg name="data" type="v" direction="in"/>
      <arg name="timestamp" type="u" direction="in"/>
    </method>
    <method name="EventGroup">
      <arg name="events" type="a(isvu)" direction="in"/>
      <arg name="idErrors" type="ai" direction="out"/>
    </method>
    <method name="AboutToShow">
      <arg name="id" type="i" direction="in"/>
      <arg name="needUpdate" type="b" direction="out"/>
    </method>
    <method name="AboutToShowGroup">
      <arg name="ids" type="ai" direction="in"/>
      <arg name="updatesNeeded" type="ai" direction="out"/>
      <arg name="idErrors" type="ai" direction="out"/>
    </method>
    <signal name="LayoutUpdated">
      <arg name="revision" type="u"/>
      <arg name="parent" type="i"/>
    </signal>
  </interface>
</node>"#;

#[derive(Clone)]
enum NodeKind {
    Root,
    Action { id: String },
    Submenu,
    Separator,
}

#[derive(Clone)]
struct MenuNode {
    id: i32,
    kind: NodeKind,
    label: Option<String>,
    enabled: bool,
    visible: bool,
    shortcut: Option<Vec<Vec<String>>>,
    toggle: Option<AppMenuToggle>,
    icon_name: Option<String>,
    role: Option<&'static str>,
    children_display: Option<&'static str>,
    children: Vec<i32>,
}

impl MenuNode {
    fn properties(&self, filter: &[String]) -> PropMap {
        let mut map = PropMap::new();
        let wanted = |name: &str| filter.is_empty() || filter.iter().any(|item| item == name);
        match self.kind {
            NodeKind::Root => {
                if wanted("children-display")
                    && let Some(display) = self.children_display
                {
                    insert_prop(&mut map, "children-display", display.to_owned());
                }
                if wanted(AFAR_ROLE_PROPERTY)
                    && let Some(role) = self.role
                {
                    insert_prop(&mut map, AFAR_ROLE_PROPERTY, role.to_owned());
                }
            }
            NodeKind::Separator => {
                if wanted("type") {
                    insert_prop(&mut map, "type", "separator".to_owned());
                }
                if wanted("visible") {
                    insert_prop(&mut map, "visible", self.visible);
                }
            }
            NodeKind::Action { .. } | NodeKind::Submenu => {
                if wanted("type") {
                    insert_prop(&mut map, "type", "standard".to_owned());
                }
                if wanted("label")
                    && let Some(label) = &self.label
                {
                    insert_prop(&mut map, "label", label.clone());
                }
                if wanted("enabled") {
                    insert_prop(&mut map, "enabled", self.enabled);
                }
                if wanted("visible") {
                    insert_prop(&mut map, "visible", self.visible);
                }
                if wanted("icon-name")
                    && let Some(icon) = &self.icon_name
                {
                    insert_prop(&mut map, "icon-name", icon.clone());
                }
                if wanted("shortcut")
                    && let Some(shortcut) = &self.shortcut
                {
                    insert_prop(&mut map, "shortcut", shortcut.clone());
                }
                if let Some(toggle) = self.toggle {
                    let (toggle_type, checked) = match toggle {
                        AppMenuToggle::Checkbox(checked) => ("checkmark", checked),
                        AppMenuToggle::Radio(checked) => ("radio", checked),
                    };
                    if wanted("toggle-type") {
                        insert_prop(&mut map, "toggle-type", toggle_type.to_owned());
                    }
                    if wanted("toggle-state") {
                        insert_prop(&mut map, "toggle-state", i32::from(checked));
                    }
                }
                if wanted("children-display")
                    && let Some(display) = self.children_display
                {
                    insert_prop(&mut map, "children-display", display.to_owned());
                }
                if wanted(AFAR_ROLE_PROPERTY)
                    && let Some(role) = self.role
                {
                    insert_prop(&mut map, AFAR_ROLE_PROPERTY, role.to_owned());
                }
            }
        }
        map
    }
}

fn insert_prop<T: RefArg + 'static>(map: &mut PropMap, key: &str, value: T) {
    map.insert(key.to_owned(), Variant(Box::new(value)));
}

pub(super) struct MenuTree {
    revision: u32,
    next_id: i32,
    action_ids: HashMap<String, i32>,
    nodes: HashMap<i32, MenuNode>,
    order: Vec<i32>,
}

impl MenuTree {
    pub(super) fn from_menu(menu: &AppMenu) -> Self {
        let mut tree = Self {
            revision: 0,
            next_id: 1,
            action_ids: HashMap::new(),
            nodes: HashMap::new(),
            order: Vec::new(),
        };
        tree.rebuild(menu);
        tree
    }

    pub(super) fn update(&mut self, menu: &AppMenu) -> u32 {
        self.rebuild(menu);
        self.revision
    }

    #[cfg(test)]
    pub(super) fn revision(&self) -> u32 {
        self.revision
    }

    fn rebuild(&mut self, menu: &AppMenu) {
        self.revision = self.revision.saturating_add(1).max(1);
        let old_actions = std::mem::take(&mut self.action_ids);
        self.nodes.clear();
        self.order.clear();

        let mut used = HashSet::new();
        used.insert(0);
        self.nodes.insert(
            0,
            MenuNode {
                id: 0,
                kind: NodeKind::Root,
                label: None,
                enabled: true,
                visible: true,
                shortcut: None,
                toggle: None,
                icon_name: None,
                role: None,
                children_display: Some("submenu"),
                children: Vec::new(),
            },
        );
        self.order.push(0);

        let children = self.build_items(&menu.items, true, &old_actions, &mut used);
        self.nodes.get_mut(&0).expect("root node").children = children;
    }

    fn allocate_id(&mut self, preferred: Option<i32>, used: &mut HashSet<i32>) -> i32 {
        if let Some(id) = preferred
            && id > 0
            && used.insert(id)
        {
            return id;
        }
        loop {
            let candidate = self.next_id;
            self.next_id = if self.next_id == i32::MAX {
                1
            } else {
                self.next_id + 1
            };
            if used.insert(candidate) {
                return candidate;
            }
        }
    }

    fn build_items(
        &mut self,
        items: &[AppMenuItem],
        is_top_level: bool,
        old_actions: &HashMap<String, i32>,
        used: &mut HashSet<i32>,
    ) -> Vec<i32> {
        let mut ids = Vec::with_capacity(items.len());
        for item in items {
            match item {
                AppMenuItem::Action(action) => {
                    let preferred = old_actions
                        .get(&action.id)
                        .copied()
                        .filter(|_| !self.action_ids.contains_key(&action.id));
                    let id = self.allocate_id(preferred, used);
                    self.action_ids.entry(action.id.clone()).or_insert(id);
                    self.nodes.insert(
                        id,
                        MenuNode {
                            id,
                            kind: NodeKind::Action {
                                id: action.id.clone(),
                            },
                            label: Some(action.label.clone()),
                            enabled: action.enabled,
                            visible: action.visible,
                            shortcut: action.shortcut.as_ref().map(shortcut_to_dbusmenu),
                            toggle: action.toggle,
                            icon_name: action.icon_name.clone(),
                            role: None,
                            children_display: None,
                            children: Vec::new(),
                        },
                    );
                    self.order.push(id);
                    ids.push(id);
                }
                AppMenuItem::Submenu(submenu) => {
                    let id = self.allocate_id(None, used);
                    self.order.push(id);
                    let children = self.build_items(&submenu.items, false, old_actions, used);
                    let role = if is_top_level {
                        submenu.role.map(|role| match role {
                            AppMenuRole::Application => "application",
                        })
                    } else {
                        None
                    };
                    self.nodes.insert(
                        id,
                        MenuNode {
                            id,
                            kind: NodeKind::Submenu,
                            label: Some(submenu.label.clone()),
                            enabled: submenu.enabled,
                            visible: submenu.visible,
                            shortcut: None,
                            toggle: None,
                            icon_name: submenu.icon_name.clone(),
                            role,
                            children_display: Some("submenu"),
                            children,
                        },
                    );
                    ids.push(id);
                }
                AppMenuItem::Separator => {
                    let id = self.allocate_id(None, used);
                    self.nodes.insert(
                        id,
                        MenuNode {
                            id,
                            kind: NodeKind::Separator,
                            label: None,
                            enabled: true,
                            visible: true,
                            shortcut: None,
                            toggle: None,
                            icon_name: None,
                            role: None,
                            children_display: None,
                            children: Vec::new(),
                        },
                    );
                    self.order.push(id);
                    ids.push(id);
                }
            }
        }
        ids
    }

    fn layout(
        &self,
        parent_id: i32,
        recursion_depth: i32,
        props: &[String],
    ) -> Option<(u32, DbusLayoutNode)> {
        self.build_layout_node(parent_id, recursion_depth, props)
            .map(|node| (self.revision, node))
    }

    fn build_layout_node(&self, id: i32, depth: i32, props: &[String]) -> Option<DbusLayoutNode> {
        let node = self.nodes.get(&id)?;
        let children = if depth == 0 {
            Vec::new()
        } else {
            let next_depth = if depth < 0 { -1 } else { depth - 1 };
            node.children
                .iter()
                .filter_map(|child| self.build_layout_node(*child, next_depth, props))
                .collect()
        };
        Some(DbusLayoutNode {
            id: node.id,
            properties: node.properties(props),
            children,
        })
    }

    fn group_properties(&self, ids: &[i32], props: &[String]) -> Vec<(i32, PropMap)> {
        if ids.is_empty() {
            return self
                .order
                .iter()
                .filter_map(|id| self.nodes.get(id).map(|n| (*id, n.properties(props))))
                .collect();
        }
        ids.iter()
            .filter_map(|id| self.nodes.get(id).map(|n| (*id, n.properties(props))))
            .collect()
    }

    fn property(&self, id: i32, name: &str) -> Option<Variant<Box<dyn RefArg>>> {
        let node = self.nodes.get(&id)?;
        let mut props = node.properties(&[name.to_owned()]);
        props.remove(name)
    }

    fn trigger_event(&self, id: i32, event_id: &str) -> Result<Option<String>, ()> {
        let Some(node) = self.nodes.get(&id) else {
            return Err(());
        };
        if event_id != "clicked" {
            return Ok(None);
        }
        let NodeKind::Action { id: action_id } = &node.kind else {
            return Ok(None);
        };
        Ok(node.enabled.then(|| action_id.clone()))
    }
}

pub(super) struct DbusLayoutNode {
    pub(super) id: i32,
    pub(super) properties: PropMap,
    pub(super) children: Vec<DbusLayoutNode>,
}

impl Arg for DbusLayoutNode {
    const ARG_TYPE: ArgType = ArgType::Struct;

    fn signature() -> Signature<'static> {
        Signature::from("(ia{sv}av)")
    }
}

impl Append for DbusLayoutNode {
    fn append_by_ref(&self, iter: &mut IterAppend<'_>) {
        iter.append_struct(|s| {
            s.append(self.id);
            s.append(&self.properties);
            s.append_array(&Signature::from("v"), |arr| {
                let child_sig = DbusLayoutNode::signature();
                for child in &self.children {
                    arr.append_variant(&child_sig, |v| child.append_by_ref(v));
                }
            });
        });
    }
}

pub(crate) fn shortcut_to_dbusmenu(shortcut: &Shortcut) -> Vec<Vec<String>> {
    let mut seq = Vec::new();
    let modifiers = shortcut.resolved_modifiers();
    if modifiers.control {
        seq.push("Control".to_owned());
    }
    if modifiers.alt {
        seq.push("Alt".to_owned());
    }
    if modifiers.shift {
        seq.push("Shift".to_owned());
    }
    if modifiers.meta {
        seq.push("Super".to_owned());
    }
    let key = match shortcut.key() {
        Key::Named(named) => match named {
            NamedKey::Enter => "Return".to_owned(),
            NamedKey::Backspace => "BackSpace".to_owned(),
            NamedKey::Delete => "Delete".to_owned(),
            NamedKey::Tab => "Tab".to_owned(),
            NamedKey::Escape => "Escape".to_owned(),
            NamedKey::ArrowLeft => "Left".to_owned(),
            NamedKey::ArrowRight => "Right".to_owned(),
            NamedKey::ArrowUp => "Up".to_owned(),
            NamedKey::ArrowDown => "Down".to_owned(),
            NamedKey::Home => "Home".to_owned(),
            NamedKey::End => "End".to_owned(),
            NamedKey::PageUp => "Page_Up".to_owned(),
            NamedKey::PageDown => "Page_Down".to_owned(),
            NamedKey::F1 => "F1".to_owned(),
            NamedKey::F2 => "F2".to_owned(),
            NamedKey::F3 => "F3".to_owned(),
            NamedKey::F4 => "F4".to_owned(),
            NamedKey::F5 => "F5".to_owned(),
            NamedKey::F6 => "F6".to_owned(),
            NamedKey::F7 => "F7".to_owned(),
            NamedKey::F8 => "F8".to_owned(),
            NamedKey::F9 => "F9".to_owned(),
            NamedKey::F10 => "F10".to_owned(),
            NamedKey::F11 => "F11".to_owned(),
            NamedKey::F12 => "F12".to_owned(),
            other => format!("{other:?}"),
        },
        Key::Character(' ') => "space".to_owned(),
        Key::Character(ch) => ch.to_string(),
        Key::Text(text) => text.to_string(),
    };
    seq.push(key);
    vec![seq]
}

struct ExportedMenu {
    window_key: u64,
    tree: MenuTree,
}

#[derive(Default)]
pub(super) struct MenuStore {
    menus: HashMap<String, ExportedMenu>,
    pending_actions: Vec<(u64, String)>,
    pending_layouts: Vec<(String, u32)>,
    registrar_active: bool,
    registrar_dirty: bool,
}

impl MenuStore {
    pub(super) fn upsert(&mut self, window_key: u64, object_path: &str, menu: &AppMenu) {
        if let Some(exported) = self.menus.get_mut(object_path) {
            exported.window_key = window_key;
            let revision = exported.tree.update(menu);
            self.pending_layouts
                .push((object_path.to_owned(), revision));
        } else {
            self.menus.insert(
                object_path.to_owned(),
                ExportedMenu {
                    window_key,
                    tree: MenuTree::from_menu(menu),
                },
            );
        }
    }

    pub(super) fn remove(&mut self, object_path: &str) {
        self.menus.remove(object_path);
        self.pending_layouts.retain(|(path, _)| path != object_path);
    }

    pub(super) fn take_actions(&mut self) -> Vec<(u64, String)> {
        std::mem::take(&mut self.pending_actions)
    }

    pub(super) fn take_registrar_changed(&mut self) -> Option<bool> {
        self.registrar_dirty.then(|| {
            self.registrar_dirty = false;
            self.registrar_active
        })
    }

    pub(super) fn registrar_active(&self) -> bool {
        self.registrar_active
    }

    pub(super) fn set_registrar_active(&mut self, active: bool) -> bool {
        if self.registrar_active != active {
            self.registrar_active = active;
            self.registrar_dirty = true;
            true
        } else {
            false
        }
    }

    #[cfg(test)]
    pub(super) fn tree(&self, object_path: &str) -> Option<&MenuTree> {
        self.menus.get(object_path).map(|m| &m.tree)
    }
}

pub(super) fn handle_message(
    store: &Mutex<MenuStore>,
    ui_wake: &Arc<EventWake>,
    msg: &Message,
) -> Option<Message> {
    if msg.msg_type() != dbus::MessageType::MethodCall {
        return None;
    }
    let path = msg.path()?;
    let iface = msg.interface()?;
    let member = msg.member()?;
    let path_str: &str = &path;
    let iface_str: &str = &iface;
    let member_str: &str = &member;

    match (iface_str, member_str) {
        (INTROSPECT_INTERFACE, "Introspect") => {
            let exists = store
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .menus
                .contains_key(path_str);
            if exists {
                Some(Message::method_return(msg).append1(INTROSPECT_XML))
            } else {
                Some(error_reply(
                    msg,
                    "org.freedesktop.DBus.Error.UnknownObject",
                    c"unknown dbusmenu object",
                ))
            }
        }
        (PROPERTIES_INTERFACE, "Get") => {
            let Ok((req_iface, prop)) = msg.read2::<&str, &str>() else {
                return Some(error_reply(
                    msg,
                    "org.freedesktop.DBus.Error.InvalidArgs",
                    c"expected interface and property name",
                ));
            };
            if req_iface != DBUSMENU_INTERFACE {
                return Some(error_reply(
                    msg,
                    "org.freedesktop.DBus.Error.UnknownInterface",
                    c"unknown interface",
                ));
            }
            let exists = store
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .menus
                .contains_key(path_str);
            if !exists {
                return Some(error_reply(
                    msg,
                    "org.freedesktop.DBus.Error.UnknownObject",
                    c"unknown dbusmenu object",
                ));
            }
            match dbusmenu_property(prop) {
                Some(value) => Some(Message::method_return(msg).append1(value)),
                None => Some(error_reply(
                    msg,
                    "org.freedesktop.DBus.Error.UnknownProperty",
                    c"unknown dbusmenu property",
                )),
            }
        }
        (PROPERTIES_INTERFACE, "GetAll") => {
            let Ok(req_iface) = msg.read1::<&str>() else {
                return Some(error_reply(
                    msg,
                    "org.freedesktop.DBus.Error.InvalidArgs",
                    c"expected interface name",
                ));
            };
            if req_iface != DBUSMENU_INTERFACE && !req_iface.is_empty() {
                return Some(error_reply(
                    msg,
                    "org.freedesktop.DBus.Error.UnknownInterface",
                    c"unknown interface",
                ));
            }
            let exists = store
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .menus
                .contains_key(path_str);
            if !exists {
                return Some(error_reply(
                    msg,
                    "org.freedesktop.DBus.Error.UnknownObject",
                    c"unknown dbusmenu object",
                ));
            }
            Some(Message::method_return(msg).append1(dbusmenu_all_properties()))
        }
        (DBUSMENU_INTERFACE, "GetLayout") => {
            let Ok((parent_id, depth, prop_names)) = msg.read3::<i32, i32, Vec<String>>() else {
                return Some(error_reply(
                    msg,
                    "org.freedesktop.DBus.Error.InvalidArgs",
                    c"invalid GetLayout arguments",
                ));
            };
            let guard = store.lock().unwrap_or_else(|e| e.into_inner());
            let Some(exported) = guard.menus.get(path_str) else {
                return Some(error_reply(
                    msg,
                    "org.freedesktop.DBus.Error.UnknownObject",
                    c"unknown dbusmenu object",
                ));
            };
            let Some((revision, layout)) = exported.tree.layout(parent_id, depth, &prop_names)
            else {
                return Some(error_reply(
                    msg,
                    "org.freedesktop.DBus.Error.InvalidArgs",
                    c"unknown menu parent id",
                ));
            };
            Some(Message::method_return(msg).append2(revision, layout))
        }
        (DBUSMENU_INTERFACE, "GetGroupProperties") => {
            let Ok((ids, prop_names)) = msg.read2::<Vec<i32>, Vec<String>>() else {
                return Some(error_reply(
                    msg,
                    "org.freedesktop.DBus.Error.InvalidArgs",
                    c"invalid GetGroupProperties arguments",
                ));
            };
            let guard = store.lock().unwrap_or_else(|e| e.into_inner());
            let Some(exported) = guard.menus.get(path_str) else {
                return Some(error_reply(
                    msg,
                    "org.freedesktop.DBus.Error.UnknownObject",
                    c"unknown dbusmenu object",
                ));
            };
            let props = exported.tree.group_properties(&ids, &prop_names);
            Some(Message::method_return(msg).append1(props))
        }
        (DBUSMENU_INTERFACE, "GetProperty") => {
            let Ok((id, prop_name)) = msg.read2::<i32, &str>() else {
                return Some(error_reply(
                    msg,
                    "org.freedesktop.DBus.Error.InvalidArgs",
                    c"invalid GetProperty arguments",
                ));
            };
            let guard = store.lock().unwrap_or_else(|e| e.into_inner());
            let Some(exported) = guard.menus.get(path_str) else {
                return Some(error_reply(
                    msg,
                    "org.freedesktop.DBus.Error.UnknownObject",
                    c"unknown dbusmenu object",
                ));
            };
            match exported.tree.property(id, prop_name) {
                Some(value) => Some(Message::method_return(msg).append1(value)),
                None => Some(error_reply(
                    msg,
                    "org.freedesktop.DBus.Error.InvalidArgs",
                    c"unknown menu item or property",
                )),
            }
        }
        (DBUSMENU_INTERFACE, "Event") => {
            let Ok((id, event_id, _data, _timestamp)) =
                msg.read4::<i32, String, Variant<Box<dyn RefArg>>, u32>()
            else {
                return Some(error_reply(
                    msg,
                    "org.freedesktop.DBus.Error.InvalidArgs",
                    c"invalid Event arguments",
                ));
            };
            let mut wake_ui = false;
            {
                let mut guard = store.lock().unwrap_or_else(|e| e.into_inner());
                let Some(exported) = guard.menus.get(path_str) else {
                    return Some(error_reply(
                        msg,
                        "org.freedesktop.DBus.Error.UnknownObject",
                        c"unknown dbusmenu object",
                    ));
                };
                let window_key = exported.window_key;
                if let Ok(Some(action_id)) = exported.tree.trigger_event(id, &event_id) {
                    guard.pending_actions.push((window_key, action_id));
                    wake_ui = true;
                }
            }
            if wake_ui {
                ui_wake.wake_by_ref();
            }
            Some(Message::method_return(msg))
        }
        (DBUSMENU_INTERFACE, "EventGroup") => {
            let Ok(events) = msg.read1::<Vec<(i32, String, Variant<Box<dyn RefArg>>, u32)>>()
            else {
                return Some(error_reply(
                    msg,
                    "org.freedesktop.DBus.Error.InvalidArgs",
                    c"invalid EventGroup arguments",
                ));
            };
            let mut id_errors = Vec::new();
            let mut wake_ui = false;
            {
                let mut guard = store.lock().unwrap_or_else(|e| e.into_inner());
                let Some(exported) = guard.menus.get(path_str) else {
                    return Some(error_reply(
                        msg,
                        "org.freedesktop.DBus.Error.UnknownObject",
                        c"unknown dbusmenu object",
                    ));
                };
                let window_key = exported.window_key;
                let mut fired = Vec::new();
                for (id, event_id, _data, _timestamp) in events {
                    match exported.tree.trigger_event(id, &event_id) {
                        Ok(Some(action_id)) => fired.push((window_key, action_id)),
                        Ok(None) => {}
                        Err(()) => id_errors.push(id),
                    }
                }
                if !fired.is_empty() {
                    guard.pending_actions.extend(fired);
                    wake_ui = true;
                }
            }
            if wake_ui {
                ui_wake.wake_by_ref();
            }
            Some(Message::method_return(msg).append1(id_errors))
        }
        (DBUSMENU_INTERFACE, "AboutToShow") => {
            let Ok(_id) = msg.read1::<i32>() else {
                return Some(error_reply(
                    msg,
                    "org.freedesktop.DBus.Error.InvalidArgs",
                    c"invalid AboutToShow arguments",
                ));
            };
            let exists = store
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .menus
                .contains_key(path_str);
            if !exists {
                return Some(error_reply(
                    msg,
                    "org.freedesktop.DBus.Error.UnknownObject",
                    c"unknown dbusmenu object",
                ));
            }
            Some(Message::method_return(msg).append1(false))
        }
        (DBUSMENU_INTERFACE, "AboutToShowGroup") => {
            let Ok(ids) = msg.read1::<Vec<i32>>() else {
                return Some(error_reply(
                    msg,
                    "org.freedesktop.DBus.Error.InvalidArgs",
                    c"invalid AboutToShowGroup arguments",
                ));
            };
            let guard = store.lock().unwrap_or_else(|e| e.into_inner());
            let Some(exported) = guard.menus.get(path_str) else {
                return Some(error_reply(
                    msg,
                    "org.freedesktop.DBus.Error.UnknownObject",
                    c"unknown dbusmenu object",
                ));
            };
            let id_errors: Vec<i32> = ids
                .into_iter()
                .filter(|id| !exported.tree.nodes.contains_key(id))
                .collect();
            let updates_needed: Vec<i32> = Vec::new();
            Some(Message::method_return(msg).append2(updates_needed, id_errors))
        }
        _ => None,
    }
}

fn dbusmenu_property(name: &str) -> Option<Variant<Box<dyn RefArg>>> {
    match name {
        "Version" => Some(Variant(Box::new(3u32))),
        "TextDirection" => Some(Variant(Box::new("ltr".to_owned()))),
        "Status" => Some(Variant(Box::new("normal".to_owned()))),
        "IconThemePath" => Some(Variant(Box::new(Vec::<String>::new()))),
        _ => None,
    }
}

fn dbusmenu_all_properties() -> PropMap {
    let mut map = PropMap::new();
    insert_prop(&mut map, "Version", 3u32);
    insert_prop(&mut map, "TextDirection", "ltr".to_owned());
    insert_prop(&mut map, "Status", "normal".to_owned());
    insert_prop(&mut map, "IconThemePath", Vec::<String>::new());
    map
}

fn error_reply(msg: &Message, name: &str, text: &CStr) -> Message {
    Message::error(msg, &name.into(), text)
}

pub(super) struct DbusMenuService {
    bus_name: String,
    store: Arc<Mutex<MenuStore>>,
    notify: Arc<EventWake>,
    shutdown: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl DbusMenuService {
    pub(super) fn start(ui_wake: Arc<EventWake>) -> Result<Self> {
        let store = Arc::new(Mutex::new(MenuStore::default()));
        let notify = EventWake::new()?;
        let shutdown = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::sync_channel(1);
        let worker_store = store.clone();
        let worker_notify = notify.clone();
        let worker_shutdown = shutdown.clone();
        let worker = thread::Builder::new()
            .name("solor-app-menu".into())
            .spawn(move || {
                run_worker(tx, worker_store, worker_notify, ui_wake, worker_shutdown);
            })?;
        let bus_name = rx
            .recv()
            .context("app menu D-Bus worker exited before registering")??;
        Ok(Self {
            bus_name,
            store,
            notify,
            shutdown,
            worker: Some(worker),
        })
    }

    pub(super) fn bus_name(&self) -> &str {
        &self.bus_name
    }

    pub(super) fn store(&self) -> &Arc<Mutex<MenuStore>> {
        &self.store
    }

    pub(super) fn notify_layouts(&self) {
        self.notify.wake_by_ref();
    }
}

impl Drop for DbusMenuService {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Release);
        self.notify.wake_by_ref();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn run_worker(
    startup: mpsc::SyncSender<Result<String>>,
    store: Arc<Mutex<MenuStore>>,
    notify: Arc<EventWake>,
    ui_wake: Arc<EventWake>,
    shutdown: Arc<AtomicBool>,
) {
    let mut channel = match Channel::get_private(BusType::Session) {
        Ok(channel) => channel,
        Err(error) => {
            let _ = startup.send(Err(anyhow::Error::msg(error)));
            return;
        }
    };
    channel.set_watch_enabled(true);
    let Some(unique_name) = channel.unique_name().map(str::to_owned) else {
        let _ = startup.send(Err(anyhow::anyhow!("D-Bus session lacks unique name")));
        return;
    };
    let connection = Connection::from(channel);
    let owner_rule = MatchRule::new_signal(DBUS_SERVICE, "NameOwnerChanged")
        .with_sender(DBUS_SERVICE)
        .with_path(DBUS_PATH);
    let rule_with_arg = format!("{},arg0='{KDE_REGISTRAR_SERVICE}'", owner_rule.match_str());
    if let Err(error) = connection.add_match_no_cb(&rule_with_arg) {
        log::debug!("watch AppMenu registrar ownership: {error:#}");
    }
    let proxy = connection.with_proxy(DBUS_SERVICE, DBUS_PATH, Duration::from_secs(2));
    if let Ok((has_owner,)) = proxy.method_call::<(bool,), _, _, _>(
        DBUS_SERVICE,
        "NameHasOwner",
        (KDE_REGISTRAR_SERVICE,),
    ) {
        let mut guard = store.lock().unwrap_or_else(|e| e.into_inner());
        if guard.set_registrar_active(has_owner) {
            ui_wake.wake_by_ref();
        }
    }
    let _ = startup.send(Ok(unique_name));

    let channel = connection.channel();
    while !shutdown.load(Ordering::Acquire) {
        while let Some(msg) = channel.pop_message() {
            if owner_rule.matches(&msg)
                && let Ok((KDE_REGISTRAR_SERVICE, _old, new_owner)) =
                    msg.read3::<&str, &str, &str>()
            {
                let mut guard = store.lock().unwrap_or_else(|e| e.into_inner());
                if guard.set_registrar_active(!new_owner.is_empty()) {
                    ui_wake.wake_by_ref();
                }
                continue;
            }
            if let Some(reply) = handle_message(&store, &ui_wake, &msg) {
                let _ = channel.send(reply);
            }
        }
        let layouts = {
            let mut guard = store.lock().unwrap_or_else(|e| e.into_inner());
            std::mem::take(&mut guard.pending_layouts)
        };
        for (path, revision) in layouts {
            if let Ok(signal) = Message::new_signal(&path, DBUSMENU_INTERFACE, "LayoutUpdated") {
                let _ = channel.send(signal.append2(revision, 0i32));
            }
        }
        channel.flush();
        if !channel.is_connected() || shutdown.load(Ordering::Acquire) {
            break;
        }
        let watch = channel.watch();
        let mut interest = PollFlags::empty();
        interest.set(PollFlags::IN, watch.read);
        interest.set(PollFlags::OUT, watch.write);
        #[allow(unsafe_code)]
        // SAFETY: The connected channel owns this socket and is only used on
        // this thread. The temporary poll borrows it before libdbus runs again.
        let events = unsafe {
            let fd = BorrowedFd::borrow_raw(watch.fd);
            let mut events = [
                PollFd::new(&notify.0, PollFlags::IN),
                PollFd::new(&fd, interest),
            ];
            match retry_on_intr(|| poll(&mut events, None)) {
                Ok(_) => events[0].revents(),
                Err(_) => break,
            }
        };
        if !events.is_empty() {
            let _ = notify.drain();
            if shutdown.load(Ordering::Acquire) {
                break;
            }
        }
        if channel.read_write(Some(Duration::ZERO)).is_err() {
            break;
        }
    }
}
