//! Verifies platform-independent AppMenu models, validation, and WindowHandle APIs.

use solor::{
    keyboard::{Key, Modifier, NamedKey, Shortcut},
    platform::{
        AppMenu, AppMenuAction, AppMenuItem, AppMenuPresentation, AppMenuSubmenu, AppMenuToggle,
        PlatformWindow, WindowHandle, WindowListeners, WindowSubscription,
    },
};
use std::{
    cell::{Cell, RefCell},
    io::{self, ErrorKind},
    rc::Rc,
};

#[derive(Default)]
struct FallbackWindow {
    open: Cell<bool>,
}

impl PlatformWindow for FallbackWindow {
    fn is_open(&self) -> bool {
        self.open.get()
    }

    fn set_close_guard(&self, _handler: Rc<dyn Fn() -> bool>) {}

    fn close(&self) {
        self.open.set(false);
    }
}

struct MockMenuWindow {
    open: Cell<bool>,
    menu: RefCell<Option<AppMenu>>,
    presentation: Cell<AppMenuPresentation>,
    presentation_listeners: WindowListeners<AppMenuPresentation>,
    action_listeners: WindowListeners<String>,
}

impl MockMenuWindow {
    fn opened() -> (Rc<Self>, WindowHandle) {
        let window = Rc::new(Self {
            open: Cell::new(true),
            menu: RefCell::new(None),
            presentation: Cell::new(AppMenuPresentation::Local),
            presentation_listeners: WindowListeners::default(),
            action_listeners: WindowListeners::default(),
        });
        let weak = Rc::downgrade(&window);
        (window, WindowHandle::new(weak))
    }

    fn set_presentation(&self, mode: AppMenuPresentation) {
        self.presentation.set(mode);
        self.presentation_listeners.notify(mode);
    }

    fn trigger(&self, id: &str) {
        self.action_listeners.notify(id.to_owned());
    }
}

impl PlatformWindow for MockMenuWindow {
    fn is_open(&self) -> bool {
        self.open.get()
    }

    fn set_app_menu(&self, menu: Option<AppMenu>) -> io::Result<()> {
        *self.menu.borrow_mut() = menu;
        Ok(())
    }

    fn app_menu_presentation(&self) -> AppMenuPresentation {
        self.presentation.get()
    }

    fn observe_app_menu_presentation(
        &self,
        listener: Box<dyn FnMut(AppMenuPresentation)>,
    ) -> WindowSubscription {
        self.presentation_listeners.observe(listener)
    }

    fn observe_app_menu_actions(&self, listener: Box<dyn FnMut(String)>) -> WindowSubscription {
        self.action_listeners.observe(listener)
    }

    fn set_close_guard(&self, _handler: Rc<dyn Fn() -> bool>) {}

    fn close(&self) {
        self.open.set(false);
        self.presentation_listeners.clear();
        self.action_listeners.clear();
    }
}

#[test]
fn app_menu_builder_and_validation_enforce_invariants() {
    let menu = AppMenu::default().item(AppMenuItem::Submenu(
        AppMenuSubmenu::new(
            "_File",
            vec![
                AppMenuItem::Action(
                    AppMenuAction::new("file.new", "_New")
                        .shortcut(Shortcut::from(Key::Character('n')).with(Modifier::Secondary))
                        .icon_name("document-new"),
                ),
                AppMenuItem::Action(AppMenuAction::new("view.wrap", "_Wrap").checkbox(true)),
                AppMenuItem::Action(
                    AppMenuAction::new("view.mode", "_Compact")
                        .radio(false)
                        .enabled(false)
                        .visible(true),
                ),
                AppMenuItem::separator(),
                AppMenuItem::action("app.quit", "_Quit"),
            ],
        )
        .id("menu.file"),
    ));
    assert!(!menu.is_empty());
    assert!(menu.validate().is_ok());

    let empty_id = AppMenu::new(vec![AppMenuItem::action("", "Broken")]);
    assert_eq!(
        empty_id.validate().unwrap_err().kind(),
        ErrorKind::InvalidInput
    );

    let nul_action_id = AppMenu::new(vec![AppMenuItem::action("a\0b", "Broken")]);
    assert_eq!(
        nul_action_id.validate().unwrap_err().kind(),
        ErrorKind::InvalidInput
    );

    let nul_label = AppMenu::new(vec![AppMenuItem::action("ok", "Bad\0Label")]);
    assert_eq!(
        nul_label.validate().unwrap_err().kind(),
        ErrorKind::InvalidInput
    );

    let nul_icon = AppMenu::new(vec![AppMenuItem::Action(
        AppMenuAction::new("ok", "Icon").icon_name("bad\0icon"),
    )]);
    assert_eq!(
        nul_icon.validate().unwrap_err().kind(),
        ErrorKind::InvalidInput
    );

    let nul_submenu = AppMenu::new(vec![AppMenuItem::Submenu(
        AppMenuSubmenu::new("Good", vec![]).id("sub\0id"),
    )]);
    assert_eq!(
        nul_submenu.validate().unwrap_err().kind(),
        ErrorKind::InvalidInput
    );

    if let AppMenuItem::Submenu(sub) = &menu.items[0]
        && let AppMenuItem::Action(wrap) = &sub.items[1]
    {
        assert_eq!(wrap.toggle, Some(AppMenuToggle::Checkbox(true)));
    } else {
        panic!("expected submenu checkbox item");
    }

    let app_menu = AppMenu::new(vec![
        AppMenuItem::application_submenu(
            "Vitra",
            vec![AppMenuItem::action("app.about", "About Vitra")],
        ),
        AppMenuItem::application_submenu("", vec![AppMenuItem::action("app.quit", "Quit")]),
    ]);
    assert!(app_menu.validate().is_ok());
    if let AppMenuItem::Submenu(sub) = &app_menu.items[0] {
        assert_eq!(sub.role, Some(solor::platform::AppMenuRole::Application));
        assert_eq!(sub.label, "Vitra");
    } else {
        panic!("expected application submenu");
    }
    if let AppMenuItem::Submenu(sub) = &app_menu.items[1] {
        assert_eq!(sub.role, Some(solor::platform::AppMenuRole::Application));
        assert_eq!(sub.label, "");
    } else {
        panic!("expected empty-label application submenu");
    }
    let _enter = Shortcut::from(Key::Named(NamedKey::Enter)).with(Modifier::Ctrl);
}

#[test]
fn window_handle_app_menu_defaults_observations_and_closed_errors() -> io::Result<()> {
    let fallback: Rc<dyn PlatformWindow> = Rc::new(FallbackWindow {
        open: Cell::new(true),
    });
    let fallback_handle = WindowHandle::new(Rc::downgrade(&fallback));
    assert_eq!(
        fallback_handle.app_menu_presentation(),
        AppMenuPresentation::Local
    );
    fallback_handle.set_app_menu(Some(AppMenu::new(vec![AppMenuItem::action("a", "A")])))?;
    let _sub = fallback_handle.observe_app_menu_presentation(|_| {});
    let _act = fallback_handle.observe_app_menu_actions(|_| {});

    let (mock, handle) = MockMenuWindow::opened();
    let invalid = AppMenu::new(vec![AppMenuItem::action("", "Empty")]);
    assert_eq!(
        handle.set_app_menu(Some(invalid)).unwrap_err().kind(),
        ErrorKind::InvalidInput
    );
    assert!(mock.menu.borrow().is_none());

    let presentations = Rc::new(RefCell::new(Vec::new()));
    let presentations_ref = presentations.clone();
    let pres_sub = handle.observe_app_menu_presentation(move |mode| {
        presentations_ref.borrow_mut().push(mode);
    });
    let actions = Rc::new(RefCell::new(Vec::new()));
    let actions_ref = actions.clone();
    let act_sub = handle.observe_app_menu_actions(move |id| {
        actions_ref.borrow_mut().push(id);
    });

    let menu = AppMenu::new(vec![AppMenuItem::submenu(
        "_File",
        vec![AppMenuItem::action("file.open", "_Open")],
    )]);
    handle.set_app_menu(Some(menu.clone()))?;
    assert_eq!(mock.menu.borrow().as_ref(), Some(&menu));

    mock.set_presentation(AppMenuPresentation::Global);
    assert_eq!(handle.app_menu_presentation(), AppMenuPresentation::Global);
    mock.trigger("file.open");
    assert_eq!(
        presentations.borrow().as_slice(),
        &[AppMenuPresentation::Global]
    );
    assert_eq!(actions.borrow().as_slice(), &["file.open"]);

    drop(pres_sub);
    drop(act_sub);
    mock.set_presentation(AppMenuPresentation::Local);
    mock.trigger("file.open");
    assert_eq!(presentations.borrow().len(), 1);
    assert_eq!(actions.borrow().len(), 1);

    handle.close();
    assert_eq!(handle.app_menu_presentation(), AppMenuPresentation::Local);
    assert_eq!(
        handle.set_app_menu(None).unwrap_err().kind(),
        ErrorKind::BrokenPipe
    );
    Ok(())
}
