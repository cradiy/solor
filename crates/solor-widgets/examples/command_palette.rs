//! Interactive CommandPalette studio showcasing modal Ctrl/Cmd+K invocation,
//! inline command filtering, custom Ctrl+J/K navigation, and live theme toggling.
use anyhow::Result;
use solor::{
    Rgba, SharedString, Styled, component, div,
    keyboard::{Key, Modifier},
    px,
    style::{Background, Property},
    text,
};
use solor_neutral::NeutralTheme;
use solor_platform::{WindowOptions, run_window};
use solor_widgets::{
    BuiltinIcon, Button, CommandItem, CommandPalette, CommandPaletteAction, ControlSize,
    ScrollArea, ThemePalette, WidgetThemeRuntime, provide_widget_theme,
};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct StudioState {
    dark: bool,
    loading: bool,
}

fn palette_color(
    runtime: WidgetThemeRuntime,
    pick: fn(&ThemePalette) -> Rgba,
    cx: &mut solor::Context<'_>,
) -> solor::Signal<Rgba> {
    cx.derived(move |r| Ok(pick(&r.read(runtime.state_signal())?.theme.palette())))
        .expect("palette color signal")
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

fn sample_commands() -> Vec<CommandItem> {
    vec![
        CommandItem::new("quick-open", "Go to File...")
            .description("Open any file in the active workspace")
            .keywords("find search file jump")
            .group("Navigation")
            .icon(BuiltinIcon::Search)
            .shortcut(Key::P.with(Modifier::Secondary)),
        CommandItem::new("go-symbol", "Go to Symbol in Workspace...")
            .description("Jump directly to a struct, enum, or function")
            .keywords("symbol type function rust")
            .group("Navigation")
            .shortcut(Key::T.with(Modifier::Secondary)),
        CommandItem::new("toggle-theme", "Theme: Toggle Light / Dark Mode")
            .description("Switch between the neutral light and dark themes")
            .keywords("color mode appearance dark light")
            .group("Appearance")
            .icon(BuiltinIcon::Eye)
            .shortcut(Key::D.with(Modifier::Secondary)),
        CommandItem::new("format-doc", "Format Document")
            .description("Run rustfmt on the current editor buffer")
            .keywords("fmt style lint prettier")
            .group("Editor")
            .icon(BuiltinIcon::Check)
            .shortcut(Key::L.with(Modifier::Secondary)),
        CommandItem::new("toggle-loading", "Simulate Async Command Fetch")
            .description("Toggle the palette loading state briefly")
            .keywords("spinner async network")
            .group("Workspace")
            .icon(BuiltinIcon::Loader),
        CommandItem::new("run-checks", "Workspace: Run Clippy & Tests")
            .description("Validate formatting, lints, and integration suites")
            .keywords("cargo test check ci")
            .group("Workspace"),
        CommandItem::new("cloud-sync", "Cloud Sync (Maintenance)")
            .description("Temporarily unavailable while offline")
            .keywords("sync backup")
            .group("Workspace")
            .disabled(true),
    ]
}

fn with_ctrl_jk(palette: CommandPalette) -> CommandPalette {
    palette
        .key_binding(Key::J.with(Modifier::Ctrl), CommandPaletteAction::Next)
        .key_binding(Key::K.with(Modifier::Ctrl), CommandPaletteAction::Previous)
}

fn main() -> Result<()> {
    let ui = solor::Ui::new();
    run_window(
        WindowOptions::new("Solor CommandPalette Studio").size(px(920.0), px(760.0)),
        ui,
        component(|cx| {
            let runtime = WidgetThemeRuntime::new(cx, NeutralTheme::light());

            let studio = cx.signal(StudioState::default());
            let palette_open = cx.signal(false);
            let last_action =
                cx.signal(SharedString::from("None yet — press Ctrl+K or click Open"));
            let last_query = cx.signal(SharedString::from(""));

            let canvas_bg = palette_color(runtime, |p| p.canvas, cx);
            let surface_bg = palette_color(runtime, |p| p.surface, cx);
            let border_col = palette_color(runtime, |p| p.divider, cx);
            let fg_col = palette_color(runtime, |p| p.foreground, cx);
            let muted_col = palette_color(runtime, |p| p.foreground_muted, cx);

            let loading_prop = Property::from_signal(studio, |s| s.loading);

            let handle_invoke =
                move |item: CommandItem, cx: &mut solor::Context<'_>| -> Result<()> {
                    if item.id.as_str() == "toggle-theme" {
                        let dark = cx.update_in_place(studio, |s| {
                            s.dark = !s.dark;
                            s.dark
                        })?;
                        runtime.set(
                            cx,
                            if dark {
                                NeutralTheme::dark()
                            } else {
                                NeutralTheme::light()
                            },
                        )?;
                    } else if item.id.as_str() == "toggle-loading" {
                        cx.update_in_place(studio, |s| s.loading = !s.loading)?;
                    }
                    let label = item.label.read_in(cx)?;
                    cx.set(
                        last_action,
                        SharedString::from(format!("{label} ({})", item.id)),
                    )
                };

            let status_text = cx
                .derived(move |r| {
                    let action = r.read(last_action)?;
                    let query = r.read(last_query)?;
                    if query.is_empty() {
                        Ok(SharedString::from(format!("Last invoked: {action}")))
                    } else {
                        Ok(SharedString::from(format!(
                            "Last invoked: {action}  |  Query: \"{query}\""
                        )))
                    }
                })
                .expect("status text signal");

            let theme_btn = Button::new(Property::from_signal(studio, |s| {
                if s.dark {
                    SharedString::from("Light Mode")
                } else {
                    SharedString::from("Dark Mode")
                }
            }))
            .size(ControlSize::Sm)
            .on_press(move |cx| {
                let dark = cx.update_in_place(studio, |s| {
                    s.dark = !s.dark;
                    s.dark
                })?;
                runtime.set(
                    cx,
                    if dark {
                        NeutralTheme::dark()
                    } else {
                        NeutralTheme::light()
                    },
                )
            });

            let loading_btn = Button::new(Property::from_signal(studio, |s| {
                if s.loading {
                    SharedString::from("Stop Loading")
                } else {
                    SharedString::from("Toggle Loading")
                }
            }))
            .size(ControlSize::Sm)
            .on_press(move |cx| cx.update_in_place(studio, |s| s.loading = !s.loading));

            let open_btn = Button::new("Open Command Palette (Ctrl/Cmd+K)")
                .variant("primary")
                .size(ControlSize::Sm)
                .on_press(move |cx| cx.set(palette_open, true));

            let modal_palette = with_ctrl_jk(
                CommandPalette::new(palette_open, sample_commands())
                    .loading(loading_prop.clone())
                    .on_invoke(handle_invoke)
                    .on_query_change(move |q, cx| cx.set(last_query, q)),
            );

            let inline_palette = with_ctrl_jk(
                CommandPalette::inline(sample_commands())
                    .variant("compact")
                    .max_list_height(px(260.0))
                    .loading(loading_prop)
                    .on_invoke(handle_invoke)
                    .on_query_change(move |q, cx| cx.set(last_query, q)),
            );

            let page = div()
                .p(px(28.0))
                .gap(px(20.0))
                .flex()
                .flex_col()
                .items_stretch()
                .focusable()
                .auto_focus()
                .on_shortcut(Key::K.with(Modifier::Secondary), move |cx| {
                    let is_open = *cx.read(palette_open)?;
                    cx.set(palette_open, !is_open)
                })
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
                                .child(
                                    text("CommandPalette Studio")
                                        .text_size(px(22.0))
                                        .font_weight(600),
                                )
                                .child(
                                    text("Modal launcher (Ctrl/Cmd+K) & inline palette with multi-word ranking and Ctrl+J/K navigation")
                                        .text_size(px(13.0))
                                        .text_color(Property::from_signal(muted_col, |&c| c)),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(open_btn)
                                .child(loading_btn)
                                .child(theme_btn),
                        ),
                )
                .child(
                    card(
                        "Live Activity",
                        "Invoked commands and search queries update reactively below",
                        surface_bg,
                        border_col,
                        muted_col,
                    )
                    .child(
                        text(Property::from_signal(status_text, |s| s.clone())).text_size(px(13.5)),
                    ),
                )
                .child(
                    card(
                        "Inline Compact Palette",
                        "Embedded command launcher supporting Arrow keys, Ctrl+J / Ctrl+K, and mouse activation",
                        surface_bg,
                        border_col,
                        muted_col,
                    )
                    .child(div().flex().flex_row().justify_center().child(inline_palette)),
                )
                .child(modal_palette);

            provide_widget_theme(
                runtime,
                ScrollArea::new(page)
                    .w_full()
                    .h_full()
                    .container_style(move |s| {
                        s.bg(Property::from_signal(canvas_bg, |&c| Background::from(c)))
                    }),
            )
        }),
    )
}
