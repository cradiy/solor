use super::dbusmenu::{
    AFAR_ROLE_PROPERTY, DBUSMENU_INTERFACE, MenuStore, handle_message, shortcut_to_dbusmenu,
};
use super::protocols::afar_appmenu::afar_appmenu_v1::{self, AfarAppmenuV1, Mode};
use super::*;
use crate::wayland::application::fixture::Host;
use dbus::{
    Message,
    arg::{PropMap, RefArg, Variant, prop_cast},
};
use solor::{
    keyboard::{Key, Modifier, NamedKey, Shortcut},
    platform::{
        AppMenu, AppMenuAction, AppMenuItem, AppMenuPresentation, AppMenuSubmenu, EventResponse,
        WindowEvent, WindowHandler, WindowOptions,
    },
    raster::{RasterFrame, RasterScale, Rgba8},
};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex},
    time::Duration,
};
use wayland_client::Dispatch;

struct DummyView;

impl WindowHandler<Rgba8> for DummyView {
    fn event(&mut self, _: WindowEvent) -> anyhow::Result<EventResponse> {
        Ok(EventResponse::default())
    }

    fn frame(&mut self, _: solor::layout::Size, _: RasterScale) -> anyhow::Result<RasterFrame<'_>> {
        unreachable!("no rendering in headless app_menu protocol test")
    }
}

struct WireHost {
    host: Host,
}

impl WireHost {
    fn with_globals(advertised: &[(&str, u32)]) -> anyhow::Result<Self> {
        let mut host = Host::with_globals(&["wl_output"], advertised)?;
        host.peer.set_nonblocking(true)?;
        let store = Arc::new(Mutex::new(MenuStore::default()));
        host.desktop().app_menus.test_bus_name = Some(":1.99".to_owned());
        host.desktop().app_menus.test_store = Some(store);
        Ok(Self { host })
    }

    fn open_toplevel(&mut self) -> anyhow::Result<(ObjectId, solor::platform::WindowHandle)> {
        self.host
            .open_toplevel(WindowOptions::new("AppMenu Test"), DummyView)
    }

    fn pump_app_menu(&mut self) -> anyhow::Result<()> {
        self.host.sync_app_menus()
    }

    fn drain_wire_packets(&mut self) -> Vec<(u32, u16, Vec<u8>)> {
        self.host.drain_wire_packets()
    }

    fn deliver_afar_presentation(&mut self, surface_id: &ObjectId, serial: u32, mode: Mode) {
        let proxy = {
            let window = self.host.desktop().windows.get(surface_id).unwrap();
            let slot = window.app_menu.as_ref().unwrap();
            let Some(PublishedBackend::Afar { proxy, .. }) = &slot.backend else {
                panic!("expected Afar app_menu backend");
            };
            proxy.clone()
        };
        let qh = self.host.queue_handle();
        let conn = self.host.connection().clone();
        <Desktop as Dispatch<AfarAppmenuV1, ObjectId>>::event(
            self.host.desktop(),
            &proxy,
            afar_appmenu_v1::Event::Presentation {
                serial,
                mode: wayland_client::WEnum::Value(mode),
            },
            surface_id,
            &conn,
            &qh,
        );
    }

    fn store(&mut self) -> &Arc<Mutex<MenuStore>> {
        self.host.desktop().app_menus.test_store.as_ref().unwrap()
    }
}

fn wire_strings(payload: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut pos = 0;
    while pos + 4 <= payload.len() {
        let len = u32::from_ne_bytes(payload[pos..pos + 4].try_into().unwrap()) as usize;
        if len > 0
            && pos + 4 + len <= payload.len()
            && payload[pos + 4 + len - 1] == 0
            && payload[pos + 4..pos + 4 + len - 1]
                .iter()
                .all(|b| *b >= 0x20 && *b < 0x7f)
        {
            out.push(String::from_utf8(payload[pos + 4..pos + 4 + len - 1].to_vec()).unwrap());
            pos += 4 + len.next_multiple_of(4);
        } else {
            pos += 4;
        }
    }
    out
}

fn sample_menu(checked: bool, quit_enabled: bool) -> AppMenu {
    AppMenu::new(vec![AppMenuItem::Submenu(
        AppMenuSubmenu::new(
            "_File",
            vec![
                AppMenuItem::Action(
                    AppMenuAction::new("file.new", "_New")
                        .shortcut(Shortcut::from(Key::Character('n')).with(Modifier::Ctrl))
                        .icon_name("document-new"),
                ),
                AppMenuItem::Action(AppMenuAction::new("file.auto", "_Auto").checkbox(checked)),
                AppMenuItem::separator(),
                AppMenuItem::Action(
                    AppMenuAction::new("app.quit", "_Quit")
                        .enabled(quit_enabled)
                        .shortcut(Shortcut::from(Key::Named(NamedKey::Escape))),
                ),
            ],
        )
        .id("menu.file"),
    )])
}

fn call_msg(path: &str, iface: &str, member: &str) -> Message {
    let mut msg = Message::new_method_call(":1.99", path, iface, member).unwrap();
    msg.set_serial(1);
    msg
}

#[test]
fn dbusmenu_layout_properties_shortcuts_and_events_roundtrip() -> anyhow::Result<()> {
    let wake = EventWake::new()?;
    let store = Mutex::new(MenuStore::default());
    let path = "/org/solor/Menu/1";
    store
        .lock()
        .unwrap()
        .upsert(7, path, &sample_menu(false, true));

    let shortcut = shortcut_to_dbusmenu(
        &Shortcut::from(Key::Character('s'))
            .with(Modifier::Ctrl)
            .with(Modifier::Shift),
    );
    assert_eq!(shortcut, vec![vec!["Control", "Shift", "s"]]);
    assert_eq!(
        shortcut_to_dbusmenu(&Shortcut::from(Key::Named(NamedKey::PageDown))),
        vec![vec!["Page_Down"]]
    );

    // Introspect & Properties
    let introspect = handle_message(
        &store,
        &wake,
        &call_msg(path, "org.freedesktop.DBus.Introspectable", "Introspect"),
    )
    .unwrap();
    let xml = introspect.read1::<&str>()?;
    assert!(xml.contains("com.canonical.dbusmenu"));

    let ver_reply = handle_message(
        &store,
        &wake,
        &call_msg(path, "org.freedesktop.DBus.Properties", "Get")
            .append2(DBUSMENU_INTERFACE, "Version"),
    )
    .unwrap();
    assert_eq!(ver_reply.read1::<Variant<u32>>()?.0, 3);

    // GetLayout full depth
    let layout_reply = handle_message(
        &store,
        &wake,
        &call_msg(path, DBUSMENU_INTERFACE, "GetLayout").append3(0i32, -1i32, Vec::<String>::new()),
    )
    .unwrap();
    let mut iter = layout_reply.iter_init();
    let rev: u32 = iter.read()?;
    assert_eq!(rev, 1);

    // GetGroupProperties (empty ids = all nodes)
    let group_reply = handle_message(
        &store,
        &wake,
        &call_msg(path, DBUSMENU_INTERFACE, "GetGroupProperties").append2(
            Vec::<i32>::new(),
            vec!["label".to_owned(), "toggle-state".to_owned()],
        ),
    )
    .unwrap();
    let group: Vec<(i32, PropMap)> = group_reply.read1()?;
    assert_eq!(group.len(), 6);
    let new_id = group
        .iter()
        .find(|(_, props)| prop_cast::<String>(props, "label").map(String::as_str) == Some("_New"))
        .map(|(id, _)| *id)
        .unwrap();
    let auto_id = group
        .iter()
        .find(|(_, props)| prop_cast::<String>(props, "label").map(String::as_str) == Some("_Auto"))
        .map(|(id, _)| *id)
        .unwrap();
    let quit_id = group
        .iter()
        .find(|(_, props)| prop_cast::<String>(props, "label").map(String::as_str) == Some("_Quit"))
        .map(|(id, _)| *id)
        .unwrap();

    assert_eq!(
        prop_cast::<i32>(
            &group.iter().find(|(id, _)| *id == auto_id).unwrap().1,
            "toggle-state"
        ),
        Some(&0)
    );

    // GetProperty
    let prop_reply = handle_message(
        &store,
        &wake,
        &call_msg(path, DBUSMENU_INTERFACE, "GetProperty").append2(new_id, "icon-name"),
    )
    .unwrap();
    assert_eq!(prop_reply.read1::<Variant<String>>()?.0, "document-new");

    // Update preserves action IDs and increments revision
    store
        .lock()
        .unwrap()
        .upsert(7, path, &sample_menu(true, false));
    assert_eq!(store.lock().unwrap().tree(path).unwrap().revision(), 2);
    let group_after = handle_message(
        &store,
        &wake,
        &call_msg(path, DBUSMENU_INTERFACE, "GetGroupProperties")
            .append2(vec![new_id, auto_id], Vec::<String>::new()),
    )
    .unwrap()
    .read1::<Vec<(i32, PropMap)>>()?;
    assert_eq!(group_after.len(), 2);
    assert_eq!(
        prop_cast::<i32>(&group_after[1].1, "toggle-state"),
        Some(&1)
    );

    // Event & EventGroup: enabled fires & wakes UI, disabled is ignored, unknown id reported
    let empty = Variant(Box::new(0i32) as Box<dyn RefArg>);
    let event_reply = handle_message(
        &store,
        &wake,
        &call_msg(path, DBUSMENU_INTERFACE, "Event")
            .append3(new_id, "clicked", empty)
            .append1(100u32),
    )
    .unwrap();
    assert_eq!(event_reply.msg_type(), dbus::MessageType::MethodReturn);
    assert!(wake.drain().is_ok());

    let group_event_reply = handle_message(
        &store,
        &wake,
        &call_msg(path, DBUSMENU_INTERFACE, "EventGroup").append1(vec![
            (
                quit_id,
                "clicked".to_owned(),
                Variant(Box::new(0i32) as Box<dyn RefArg>),
                1u32,
            ),
            (
                9999i32,
                "clicked".to_owned(),
                Variant(Box::new(0i32) as Box<dyn RefArg>),
                2u32,
            ),
        ]),
    )
    .unwrap();
    assert_eq!(group_event_reply.read1::<Vec<i32>>()?, vec![9999]);

    let actions = store.lock().unwrap().take_actions();
    assert_eq!(actions, vec![(7, "file.new".to_owned())]);

    // AboutToShow & AboutToShowGroup
    let about = handle_message(
        &store,
        &wake,
        &call_msg(path, DBUSMENU_INTERFACE, "AboutToShow").append1(0i32),
    )
    .unwrap();
    assert!(!about.read1::<bool>()?);
    let (updates, missing): (Vec<i32>, Vec<i32>) = handle_message(
        &store,
        &wake,
        &call_msg(path, DBUSMENU_INTERFACE, "AboutToShowGroup").append1(vec![0i32, 7777i32]),
    )
    .unwrap()
    .read2()?;
    assert!(updates.is_empty());
    assert_eq!(missing, vec![7777]);
    Ok(())
}

#[test]
fn afar_appmenu_protocol_handles_presentation_serials_updates_and_clear() -> anyhow::Result<()> {
    let mut host = WireHost::with_globals(&[
        ("afar_appmenu_manager_v1", 1),
        ("org_kde_kwin_appmenu_manager", 2),
    ])?;
    let (surface_id, handle) = host.open_toplevel()?;
    let _ = host.drain_wire_packets();

    let presentations = Rc::new(RefCell::new(Vec::new()));
    let pres_ref = presentations.clone();
    let _pres_sub = handle.observe_app_menu_presentation(move |mode| {
        pres_ref.borrow_mut().push(mode);
    });
    let actions = Rc::new(RefCell::new(Vec::new()));
    let act_ref = actions.clone();
    let _act_sub = handle.observe_app_menu_actions(move |id| {
        act_ref.borrow_mut().push(id);
    });

    handle.set_app_menu(Some(sample_menu(false, true)))?;
    host.pump_app_menu()?;
    let packets = host.drain_wire_packets();
    // Preferred Afar protocol: get_menu (opcode 0 on manager) + set_address (opcode 0 on afar_appmenu_v1)
    assert!(
        packets
            .iter()
            .any(|(_, _, payload)| wire_strings(payload).contains(&":1.99".to_owned()))
    );
    let path = "/org/solor/Menu/1";
    assert!(host.store().lock().unwrap().tree(path).is_some());

    host.deliver_afar_presentation(&surface_id, 1, Mode::Local);
    host.deliver_afar_presentation(&surface_id, 1, Mode::Global);
    assert_eq!(handle.app_menu_presentation(), AppMenuPresentation::Global);
    assert_eq!(
        presentations.borrow().as_slice(),
        &[AppMenuPresentation::Global]
    );

    // Updating menu contents updates dbusmenu tree without re-calling set_address, preserving Global.
    handle.set_app_menu(Some(sample_menu(true, true)))?;
    host.pump_app_menu()?;
    assert!(host.drain_wire_packets().is_empty());
    assert_eq!(
        host.store().lock().unwrap().tree(path).unwrap().revision(),
        2
    );
    assert_eq!(handle.app_menu_presentation(), AppMenuPresentation::Global);

    // Deliver action through dbusmenu and pump to WindowHandle observer.
    let new_id = {
        let msg = call_msg(path, DBUSMENU_INTERFACE, "GetGroupProperties")
            .append2(Vec::<i32>::new(), vec!["label".to_owned()]);
        let wake = host.host.wake().clone();
        let reply = handle_message(host.store(), &wake, &msg).unwrap();
        let props: Vec<(i32, PropMap)> = reply.read1()?;
        props
            .into_iter()
            .find(|(_, p)| prop_cast::<String>(p, "label").map(String::as_str) == Some("_New"))
            .unwrap()
            .0
    };
    let click = call_msg(path, DBUSMENU_INTERFACE, "Event")
        .append3(
            new_id,
            "clicked",
            Variant(Box::new(0i32) as Box<dyn RefArg>),
        )
        .append1(0u32);
    let wake = host.host.wake().clone();
    handle_message(host.store(), &wake, &click).unwrap();
    host.pump_app_menu()?;
    assert_eq!(actions.borrow().as_slice(), &["file.new"]);

    // Clear withdraws menu and advances serial; stale Global event on serial 1 must be ignored.
    handle.set_app_menu(None)?;
    host.pump_app_menu()?;
    let clear_packets = host.drain_wire_packets();
    assert!(clear_packets.iter().any(|(_, opcode, _)| *opcode == 1));
    assert_eq!(handle.app_menu_presentation(), AppMenuPresentation::Local);
    host.deliver_afar_presentation(&surface_id, 1, Mode::Global);
    assert_eq!(handle.app_menu_presentation(), AppMenuPresentation::Local);

    // Re-publish uses serial 3 and transitions back to Global cleanly.
    handle.set_app_menu(Some(sample_menu(false, true)))?;
    host.pump_app_menu()?;
    let republish_packets = host.drain_wire_packets();
    assert!(
        republish_packets
            .iter()
            .any(|(_, _, payload)| wire_strings(payload).contains(&":1.99".to_owned()))
    );
    host.deliver_afar_presentation(&surface_id, 3, Mode::Global);
    assert_eq!(handle.app_menu_presentation(), AppMenuPresentation::Global);

    // Global removal retires Afar backend and reverts presentation to Local.
    let afar_name = host.host.desktop().app_menus.afar.as_ref().unwrap().name;
    host.host.desktop().remove_app_menu_global(afar_name);
    host.pump_app_menu()?;
    assert_eq!(handle.app_menu_presentation(), AppMenuPresentation::Local);
    Ok(())
}

#[test]
fn kde_appmenu_fallback_tracks_registrar_and_omitted_globals_stay_local() -> anyhow::Result<()> {
    let mut host = WireHost::with_globals(&[("org_kde_kwin_appmenu_manager", 2)])?;
    let (_, handle) = host.open_toplevel()?;
    let _ = host.drain_wire_packets();

    handle.set_app_menu(Some(sample_menu(false, true)))?;
    host.pump_app_menu()?;
    let packets = host.drain_wire_packets();
    assert!(
        packets
            .iter()
            .any(|(_, _, payload)| wire_strings(payload).contains(&":1.99".to_owned()))
    );
    assert_eq!(handle.app_menu_presentation(), AppMenuPresentation::Local);

    // Registrar appears on D-Bus -> KDE presentation becomes Global.
    host.store().lock().unwrap().set_registrar_active(true);
    host.pump_app_menu()?;
    assert_eq!(handle.app_menu_presentation(), AppMenuPresentation::Global);

    // Registrar disappears -> back to Local.
    host.store().lock().unwrap().set_registrar_active(false);
    host.pump_app_menu()?;
    assert_eq!(handle.app_menu_presentation(), AppMenuPresentation::Local);

    // Clear releases KDE menu object.
    handle.set_app_menu(None)?;
    host.pump_app_menu()?;
    assert!(!host.drain_wire_packets().is_empty());

    // Host without any appmenu global keeps Local without error.
    let mut bare = WireHost::with_globals(&[])?;
    let (_, bare_handle) = bare.open_toplevel()?;
    bare_handle.set_app_menu(Some(sample_menu(false, true)))?;
    bare.pump_app_menu()?;
    assert_eq!(
        bare_handle.app_menu_presentation(),
        AppMenuPresentation::Local
    );
    let _ = Duration::ZERO;
    Ok(())
}

#[test]
fn dbusmenu_exports_x_afar_role_application_only_for_top_level_application_submenus()
-> anyhow::Result<()> {
    let wake = EventWake::new()?;
    let store = Mutex::new(MenuStore::default());
    let path = "/org/solor/Menu/1";

    let menu = AppMenu::new(vec![
        AppMenuItem::application_submenu(
            "Vitra",
            vec![
                AppMenuItem::action("app.about", "About Vitra"),
                AppMenuItem::action("app.settings", "Settings"),
                AppMenuItem::separator(),
                AppMenuItem::action("app.quit", "Quit"),
            ],
        ),
        AppMenuItem::application_submenu("", vec![AppMenuItem::action("app.fallback", "About")]),
        AppMenuItem::submenu(
            "_File",
            vec![AppMenuItem::application_submenu(
                "Nested",
                vec![AppMenuItem::action("nested.item", "Nested Item")],
            )],
        ),
    ]);
    store.lock().unwrap().upsert(1, path, &menu);

    let group_reply = handle_message(
        &store,
        &wake,
        &call_msg(path, DBUSMENU_INTERFACE, "GetGroupProperties").append2(
            Vec::<i32>::new(),
            vec![
                "label".to_owned(),
                "children-display".to_owned(),
                AFAR_ROLE_PROPERTY.to_owned(),
            ],
        ),
    )
    .unwrap();
    let entries: Vec<(i32, PropMap)> = group_reply.read1()?;

    let find_by_label = |label: &str| {
        entries
            .iter()
            .find(|(_, props)| {
                prop_cast::<String>(props, "label").map(String::as_str) == Some(label)
            })
            .expect("expected submenu entry")
    };

    // Named top-level application submenu exports x-afar-role = "application" + children-display = "submenu".
    let (vitra_id, vitra_props) = find_by_label("Vitra");
    assert_eq!(
        prop_cast::<String>(vitra_props, AFAR_ROLE_PROPERTY).map(String::as_str),
        Some("application")
    );
    assert_eq!(
        prop_cast::<String>(vitra_props, "children-display").map(String::as_str),
        Some("submenu")
    );

    // GetProperty also returns x-afar-role directly.
    let prop_reply = handle_message(
        &store,
        &wake,
        &call_msg(path, DBUSMENU_INTERFACE, "GetProperty").append2(*vitra_id, AFAR_ROLE_PROPERTY),
    )
    .unwrap();
    assert_eq!(prop_reply.read1::<Variant<String>>()?.0, "application");

    // Empty-label top-level application submenu exports x-afar-role = "application" and empty label (for shell fallback).
    let (_, fallback_props) = find_by_label("");
    assert_eq!(
        prop_cast::<String>(fallback_props, AFAR_ROLE_PROPERTY).map(String::as_str),
        Some("application")
    );
    assert_eq!(
        prop_cast::<String>(fallback_props, "children-display").map(String::as_str),
        Some("submenu")
    );

    // Regular top-level submenu omits x-afar-role.
    let (_, file_props) = find_by_label("_File");
    assert!(prop_cast::<String>(file_props, AFAR_ROLE_PROPERTY).is_none());

    // Nested submenu with Application role does not export x-afar-role (only root 0's direct children).
    let (_, nested_props) = find_by_label("Nested");
    assert!(prop_cast::<String>(nested_props, AFAR_ROLE_PROPERTY).is_none());
    Ok(())
}
