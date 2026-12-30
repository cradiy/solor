use super::*;
use solor::{
    keyboard::{Key, Modifier, NamedKey, Shortcut, with_command_modifier},
    platform::{AppMenu, AppMenuAction, AppMenuItem, AppMenuSubmenu},
};

#[test]
fn strip_mnemonic_removes_markers_and_unescapes_double_underscores() {
    assert_eq!(strip_mnemonic("_File"), "File");
    assert_eq!(strip_mnemonic("Save _As..."), "Save As...");
    assert_eq!(strip_mnemonic("A__B"), "A_B");
    assert_eq!(strip_mnemonic("__Start"), "_Start");
    assert_eq!(strip_mnemonic("Plain"), "Plain");
    assert_eq!(strip_mnemonic("Trailing_"), "Trailing_");
}

#[test]
fn shortcut_to_key_equivalent_maps_modifiers_and_keys() {
    with_command_modifier(true, || {
        let eq = shortcut_to_key_equivalent(
            &Shortcut::from(Key::Character('n')).with(Modifier::Secondary),
        )
        .unwrap();
        assert_eq!(eq.key, "n");
        assert_eq!(eq.modifiers, NSEventModifierFlags::Command);

        let shifted = shortcut_to_key_equivalent(
            &Shortcut::from(Key::Character('S'))
                .with(Modifier::Secondary)
                .with(Modifier::Shift)
                .with(Modifier::Alt)
                .with(Modifier::Ctrl),
        )
        .unwrap();
        assert_eq!(shifted.key, "s");
        assert_eq!(
            shifted.modifiers,
            NSEventModifierFlags::Command
                | NSEventModifierFlags::Shift
                | NSEventModifierFlags::Option
                | NSEventModifierFlags::Control
        );
    });

    assert_eq!(
        shortcut_to_key_equivalent(&Shortcut::from(Key::Named(NamedKey::Enter)))
            .unwrap()
            .key,
        "\r"
    );
    assert_eq!(
        shortcut_to_key_equivalent(&Shortcut::from(Key::Named(NamedKey::Backspace)))
            .unwrap()
            .key,
        "\u{0008}"
    );
    assert_eq!(
        shortcut_to_key_equivalent(&Shortcut::from(Key::Named(NamedKey::Delete)))
            .unwrap()
            .key,
        "\u{F728}"
    );
    assert_eq!(
        shortcut_to_key_equivalent(&Shortcut::from(Key::Named(NamedKey::Escape)))
            .unwrap()
            .key,
        "\u{001B}"
    );
    assert_eq!(
        shortcut_to_key_equivalent(&Shortcut::from(Key::Named(NamedKey::Tab)))
            .unwrap()
            .key,
        "\t"
    );
    assert_eq!(
        shortcut_to_key_equivalent(&Shortcut::from(Key::Named(NamedKey::ArrowUp)))
            .unwrap()
            .key,
        "\u{F700}"
    );
    assert_eq!(
        shortcut_to_key_equivalent(&Shortcut::from(Key::Named(NamedKey::F1)))
            .unwrap()
            .key,
        "\u{F704}"
    );
    assert_eq!(
        shortcut_to_key_equivalent(&Shortcut::from(Key::Named(NamedKey::F12)))
            .unwrap()
            .key,
        "\u{F70F}"
    );
    assert_eq!(
        shortcut_to_key_equivalent(&Shortcut::from(Key::Named(NamedKey::F24)))
            .unwrap()
            .key,
        "\u{F71B}"
    );
    assert_eq!(
        shortcut_to_key_equivalent(&Shortcut::from(Key::Text("abc".into()))),
        None
    );
}

#[test]
fn plan_app_menu_filters_visibility_collapses_separators_and_tags_actions() {
    let menu = AppMenu::new(vec![
        AppMenuItem::separator(),
        AppMenuItem::action("loose.one", "_Quick"),
        AppMenuItem::Submenu(AppMenuSubmenu::new(
            "_File",
            vec![
                AppMenuItem::separator(),
                AppMenuItem::Action(
                    AppMenuAction::new("file.new", "_New")
                        .icon_name("document-new")
                        .shortcut(Shortcut::from(Key::Character('n')).with(Modifier::Meta)),
                ),
                AppMenuItem::Action(AppMenuAction::new("file.hidden", "Hidden").visible(false)),
                AppMenuItem::separator(),
                AppMenuItem::separator(),
                AppMenuItem::Action(AppMenuAction::new("file.wrap", "_Wrap").checkbox(true)),
                AppMenuItem::Action(
                    AppMenuAction::new("file.mode", "_Compact")
                        .radio(false)
                        .enabled(false),
                ),
                AppMenuItem::Submenu(AppMenuSubmenu::new(
                    "_Export",
                    vec![AppMenuItem::Action(
                        AppMenuAction::new("file.export_pdf", "_PDF").radio(true),
                    )],
                )),
                AppMenuItem::separator(),
            ],
        )),
        AppMenuItem::Submenu(
            AppMenuSubmenu::new("_Debug", vec![AppMenuItem::action("dbg.run", "Run")])
                .visible(false),
        ),
    ]);

    let plan = plan_app_menu(&menu);
    assert!(plan.application.is_none());
    assert_eq!(
        plan.actions,
        vec![
            "loose.one",
            "file.new",
            "file.wrap",
            "file.mode",
            "file.export_pdf",
        ]
    );
    assert_eq!(plan.top_level.len(), 2);
    assert_eq!(plan.top_level[0].title, "Menu");
    assert_eq!(
        plan.top_level[0].items,
        vec![PlannedItem::Action {
            tag: 0,
            title: "Quick".to_owned(),
            enabled: true,
            checked: false,
            shortcut: None,
            icon_name: None,
        }]
    );

    let file = &plan.top_level[1];
    assert_eq!(file.title, "File");
    assert!(file.enabled);
    assert_eq!(
        file.items,
        vec![
            PlannedItem::Action {
                tag: 1,
                title: "New".to_owned(),
                enabled: true,
                checked: false,
                shortcut: Some(KeyEquivalent {
                    key: "n".to_owned(),
                    modifiers: NSEventModifierFlags::Command,
                }),
                icon_name: Some("document-new".to_owned()),
            },
            PlannedItem::Separator,
            PlannedItem::Action {
                tag: 2,
                title: "Wrap".to_owned(),
                enabled: true,
                checked: true,
                shortcut: None,
                icon_name: None,
            },
            PlannedItem::Action {
                tag: 3,
                title: "Compact".to_owned(),
                enabled: false,
                checked: false,
                shortcut: None,
                icon_name: None,
            },
            PlannedItem::Submenu(PlannedSubmenu {
                title: "Export".to_owned(),
                enabled: true,
                icon_name: None,
                items: vec![PlannedItem::Action {
                    tag: 4,
                    title: "PDF".to_owned(),
                    enabled: true,
                    checked: true,
                    shortcut: None,
                    icon_name: None,
                }],
            }),
        ]
    );
}

#[test]
fn plan_app_menu_extracts_first_visible_application_submenu() {
    let menu = AppMenu::new(vec![
        AppMenuItem::application_submenu(
            "Vitra",
            vec![
                AppMenuItem::action("app.about", "About Vitra"),
                AppMenuItem::action("app.quit", "Quit"),
            ],
        ),
        AppMenuItem::submenu("_File", vec![AppMenuItem::action("file.new", "_New")]),
    ]);

    let plan = plan_app_menu(&menu);
    let application = plan.application.expect("application submenu");
    assert_eq!(application.title, "Vitra");
    assert_eq!(application.items.len(), 2);
    assert_eq!(plan.top_level.len(), 1);
    assert_eq!(plan.top_level[0].title, "File");
    assert_eq!(plan.actions, vec!["app.about", "app.quit", "file.new"]);
}

#[test]
fn resolve_macos_menu_symbol_maps_common_and_passes_sf_symbols() {
    assert_eq!(resolve_macos_menu_symbol("preferences-system"), "gearshape");
    assert_eq!(resolve_macos_menu_symbol("document-new"), "doc.badge.plus");
    assert_eq!(resolve_macos_menu_symbol("gearshape.2"), "gearshape.2");
}

#[test]
fn default_app_menu_label_formats_nonempty_and_blank_app_names() {
    assert_eq!(default_app_menu_label("About", "Solor"), "About Solor");
    assert_eq!(default_app_menu_label("Hide", "  Solor "), "Hide Solor");
    assert_eq!(default_app_menu_label("Quit", ""), "Quit");
    assert_eq!(default_app_menu_label("Quit", "   "), "Quit");
}
