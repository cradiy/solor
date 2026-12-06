//! Interactive Menu Studio showcasing [`DropdownMenu`] and [`ContextMenu`].
use anyhow::Result;
use solor::{
    Rgba, SharedString, Styled, component, div, px,
    style::{Background, Property},
    text,
};
use solor_platform::{WindowOptions, run_window};
use solor_widgets::{
    BuiltinIcon, Button, ContextMenu, ControlSize, DropdownMenu, MenuItem, ResolveContext,
    ScrollArea, ThemeRuntime, ThemeStore, Token, default_theme, provide_theme,
};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct StudioState {
    dark: bool,
    compact: bool,
    disabled: bool,
}

fn token_color(
    runtime: ThemeRuntime,
    token: &'static str,
    cx: &mut solor::Context<'_>,
) -> solor::Signal<Rgba> {
    let val = Token::<Rgba>::new(token).into();
    cx.derived(move |r| {
        let state = r.read(runtime.state_signal())?;
        let ctx = ResolveContext::new(state.store.theme(), state.store.mode(), &state.style_set)?;
        Ok(ctx.resolve(&val)?)
    })
    .expect("token color signal")
}

fn card(
    title: &'static str,
    subtitle: &'static str,
    surface_bg: solor::Signal<Rgba>,
    border_col: solor::Signal<Rgba>,
    muted_col: solor::Signal<Rgba>,
) -> solor::Div {
    div()
        .flex()
        .flex_col()
        .items_stretch()
        .p(px(18.0))
        .gap(px(14.0))
        .rounded(px(12.0))
        .border(px(1.0))
        .border_solid()
        .border_color(Property::from_signal(border_col, |&c| c))
        .bg(Property::from_signal(surface_bg, |&c| Background::from(c)))
        .child(
            div()
                .flex()
                .flex_col()
                .items_stretch()
                .gap(px(2.0))
                .child(text(title).text_size(px(15.0)).font_weight(600))
                .child(
                    text(subtitle)
                        .text_size(px(12.5))
                        .text_color(Property::from_signal(muted_col, |&c| c)),
                ),
        )
}

fn main() -> Result<()> {
    let ui = solor::Ui::new();
    let root = component(|cx| {
        let store = ThemeStore::new(default_theme(), "light").expect("default theme");
        let runtime = ThemeRuntime::new(cx, store, "neutral").expect("theme runtime");

        let studio = cx.signal(StudioState::default());
        let last_action = cx.signal(SharedString::from("None"));
        let show_grid = cx.signal(true);
        let snap_guides = cx.signal(false);
        let sort_order = cx.signal("name");
        let selected_file = SharedString::from("architecture-notes.md");

        let is_disabled = Property::from_signal(studio, |s| s.disabled);
        let show_grid_prop = Property::from_signal(show_grid, |&v| v);
        let snap_guides_prop = Property::from_signal(snap_guides, |&v| v);
        let sort_name_prop = Property::from_signal(sort_order, |&v| v == "name");
        let sort_date_prop = Property::from_signal(sort_order, |&v| v == "date");

        let canvas_bg = token_color(runtime, "canvas", cx);
        let surface_bg = token_color(runtime, "surface", cx);
        let surface_alt = token_color(runtime, "muted_surface", cx);
        let fg_col = token_color(runtime, "foreground", cx);
        let muted_col = token_color(runtime, "foreground_muted", cx);
        let border_col = token_color(runtime, "edge_subtle", cx);

        let document_items = vec![
            MenuItem::section("Document"),
            MenuItem::action("Rename File", move |cx| {
                cx.set(last_action, SharedString::from("Rename File"))
            })
            .icon(BuiltinIcon::Search)
            .shortcut("F2"),
            MenuItem::action("Duplicate", move |cx| {
                cx.set(last_action, SharedString::from("Duplicate"))
            })
            .shortcut("Ctrl+D"),
            MenuItem::action("Locked History (Disabled)", |_| Ok(())).disabled(true),
            MenuItem::separator(),
            MenuItem::section("View Options"),
            MenuItem::checkbox("Show Grid Overlay", show_grid_prop, move |next, cx| {
                cx.set(show_grid, next)?;
                cx.set(
                    last_action,
                    SharedString::from(format!("Show Grid -> {next}")),
                )
            })
            .keep_open(true),
            MenuItem::checkbox("Snap to Guides", snap_guides_prop, move |next, cx| {
                cx.set(snap_guides, next)?;
                cx.set(
                    last_action,
                    SharedString::from(format!("Snap to Guides -> {next}")),
                )
            })
            .keep_open(true),
            MenuItem::separator(),
            MenuItem::section("Sort Order"),
            MenuItem::radio("By Name", sort_name_prop, move |cx| {
                cx.set(sort_order, "name")?;
                cx.set(last_action, SharedString::from("Sort -> Name"))
            }),
            MenuItem::radio("By Modified Date", sort_date_prop, move |cx| {
                cx.set(sort_order, "date")?;
                cx.set(last_action, SharedString::from("Sort -> Date"))
            }),
            MenuItem::separator(),
            MenuItem::submenu(
                "Export As",
                vec![
                    MenuItem::action("PNG Image", move |cx| {
                        cx.set(last_action, SharedString::from("Export -> PNG"))
                    })
                    .shortcut("Ctrl+Shift+P"),
                    MenuItem::action("SVG Vector", move |cx| {
                        cx.set(last_action, SharedString::from("Export -> SVG"))
                    }),
                    MenuItem::action("PDF Document", move |cx| {
                        cx.set(last_action, SharedString::from("Export -> PDF"))
                    }),
                ],
            ),
            MenuItem::separator(),
            MenuItem::action("Delete Document", move |cx| {
                cx.set(last_action, SharedString::from("Delete Document"))
            })
            .destructive(true)
            .shortcut("Del"),
        ];

        let status_label = cx
            .derived(move |r| {
                let act = r.read(last_action)?;
                let grid = *r.read(show_grid)?;
                let snap = *r.read(snap_guides)?;
                let sort = *r.read(sort_order)?;
                let density = if r.read(studio)?.compact {
                    "compact"
                } else {
                    "default"
                };
                Ok(SharedString::from(format!(
                    "Last Action: {act}  |  Grid: {grid}  |  Snap: {snap}  |  Sort: {sort}  |  Density: {density}"
                )))
            })
            .expect("status label");

        let theme_btn = Button::new(Property::from_signal(studio, |s| {
            SharedString::from(if s.dark { "Light Theme" } else { "Dark Theme" })
        }))
        .size(ControlSize::Sm)
        .on_press(move |cx| {
            let next_dark = cx.update_in_place(studio, |s| {
                s.dark = !s.dark;
                s.dark
            })?;
            runtime.set_mode(cx, if next_dark { "dark" } else { "light" })?;
            Ok(())
        });

        let compact_btn = Button::new(Property::from_signal(studio, |s| {
            SharedString::from(if s.compact {
                "Default Density"
            } else {
                "Compact Density"
            })
        }))
        .size(ControlSize::Sm)
        .on_press(move |cx| cx.update_in_place(studio, |s| s.compact = !s.compact));

        let disable_btn = Button::new(Property::from_signal(studio, |s| {
            SharedString::from(if s.disabled {
                "Enable Menus"
            } else {
                "Disable Menus"
            })
        }))
        .size(ControlSize::Sm)
        .on_press(move |cx| cx.update_in_place(studio, |s| s.disabled = !s.disabled));

        let dropdown_card = card(
            "Dropdown Menus",
            "Default button trigger, primary & subtle custom triggers, submenus, checkboxes, and radios.",
            surface_bg,
            border_col,
            muted_col,
        )
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(12.0))
                .child(
                    DropdownMenu::new("Edit Actions", document_items.clone())
                        .disabled(is_disabled.clone()),
                )
                .child(
                    DropdownMenu::new("Compact Sm", document_items.clone())
                        .size(ControlSize::Sm)
                        .variant("compact")
                        .trigger_variant("primary")
                        .disabled(is_disabled.clone()),
                )
                .child(
                    DropdownMenu::custom(document_items.clone(), move |trigger| {
                        Button::new("More Options")
                            .variant("text")
                            .icon(BuiltinIcon::Search)
                            .selected(Property::from_signal(trigger.open(), |&v| v))
                            .on_press(move |cx| trigger.toggle(cx))
                    })
                    .disabled(is_disabled.clone()),
                ),
        )
        .child(
            text(Property::from_signal(status_label, Clone::clone))
                .text_size(px(12.5))
                .text_color(Property::from_signal(muted_col, |&c| c)),
        );

        let file_card = ContextMenu::new(
            div()
                .w(px(260.0))
                .p(px(14.0))
                .rounded(px(10.0))
                .border(px(1.0))
                .border_solid()
                .border_color(Property::from_signal(border_col, |&c| c))
                .bg(Property::from_signal(surface_bg, |&c| Background::from(c)))
                .flex()
                .flex_col()
                .gap(px(4.0))
                .cursor_pointer()
                .on_click(move |cx| cx.set(last_action, SharedString::from("Selected File Card")))
                .child(text(selected_file).font_weight(600).text_size(px(14.0)))
                .child(
                    text("Left-click selects card; right-click opens nested item menu.")
                        .text_size(px(12.0))
                        .text_color(Property::from_signal(muted_col, |&c| c)),
                ),
            vec![
                MenuItem::section("File Item"),
                MenuItem::action("Open File", move |cx| {
                    cx.set(last_action, SharedString::from("Item -> Open File"))
                })
                .shortcut("Enter"),
                MenuItem::action("Copy Path", move |cx| {
                    cx.set(last_action, SharedString::from("Item -> Copy Path"))
                })
                .shortcut("Ctrl+Shift+C"),
                MenuItem::separator(),
                MenuItem::action("Move to Trash", move |cx| {
                    cx.set(last_action, SharedString::from("Item -> Move to Trash"))
                })
                .destructive(true)
                .shortcut("Del"),
            ],
        )
        .disabled(is_disabled.clone());

        let context_surface = ContextMenu::new(
            div()
                .min_h(px(200.0))
                .p(px(24.0))
                .rounded(px(10.0))
                .border(px(1.0))
                .border_dashed()
                .border_color(Property::from_signal(border_col, |&c| c))
                .bg(Property::from_signal(surface_alt, |&c| Background::from(c)))
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(
                    text("Right-click anywhere in this workspace area for canvas actions, or right-click the file card below.")
                        .text_size(px(13.0))
                        .text_color(Property::from_signal(muted_col, |&c| c)),
                )
                .child(file_card),
            document_items,
        )
        .disabled(is_disabled);

        let context_card = card(
            "Context Menus",
            "Point-anchored secondary-click menus with nested surface overrides and viewport clamping.",
            surface_bg,
            border_col,
            muted_col,
        )
        .child(context_surface);

        provide_theme(
            runtime,
            ScrollArea::new(
                div()
                    .p(px(28.0))
                    .gap(px(20.0))
                    .flex()
                    .flex_col()
                    .items_stretch()
                    .text_color(Property::from_signal(fg_col, |&c| c))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(px(16.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.0))
                                    .child(text("Menu Studio").text_size(px(22.0)).font_weight(600))
                                    .child(
                                        text("DropdownMenu, ContextMenu, submenus, check/radio items, and keyboard navigation.")
                                            .text_size(px(13.5))
                                            .text_color(Property::from_signal(muted_col, |&c| c)),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(theme_btn)
                                    .child(compact_btn)
                                    .child(disable_btn),
                            ),
                    )
                    .child(dropdown_card)
                    .child(context_card),
            )
            .w_full()
            .h_full()
            .container_style(move |s| s.bg(Property::from_signal(canvas_bg, |&c| Background::from(c)))),
        )
    });

    run_window(
        WindowOptions::new("Solor Menu Studio").size(px(900.0), px(720.0)),
        ui,
        root,
    )
}
