//! Interactive Combobox Studio showcasing searchable strict selection, grouped options,
//! virtualized scrollable lists, custom free-text mode, and Ctrl+J/K/Space key bindings.
use anyhow::Result;
use solor::{
    Rgba, SharedString, Styled, component, div,
    keyboard::{Key, Modifier},
    px,
    style::{Background, Property},
    text,
};
use solor_platform::{WindowOptions, run_window};
use solor_widgets::{
    BuiltinIcon, Button, Combobox, ComboboxAction, ComboboxOption, ControlSize, ResolveContext,
    ScrollArea, ThemeRuntime, ThemeStore, Token, default_theme, provide_theme,
};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct StudioState {
    dark: bool,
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

fn with_ctrl_jk_open(combo: Combobox) -> Combobox {
    combo
        .key_binding(Key::Space.with(Modifier::Ctrl), ComboboxAction::Open)
        .key_binding(Key::J.with(Modifier::Ctrl), ComboboxAction::Next)
        .key_binding(Key::K.with(Modifier::Ctrl), ComboboxAction::Previous)
}

fn main() -> Result<()> {
    let ui = solor::Ui::new();
    run_window(
        WindowOptions::new("Solor Combobox Studio").size(px(940.0), px(740.0)),
        ui,
        component(|cx| {
            let store = ThemeStore::new(default_theme(), "light").expect("default theme");
            let runtime = ThemeRuntime::new(cx, store, "neutral").expect("theme runtime");

            let studio = cx.signal(StudioState::default());
            let disabled_prop = Property::from_signal(studio, |s| s.disabled);

            let region = cx.signal(Some(SharedString::from("us-west")));
            let format = cx.signal(None::<SharedString>);
            let timezone = cx.signal(Some(SharedString::from("tz-8")));
            let branch = cx.signal(Some(SharedString::from("main")));
            let last_event =
                cx.signal(SharedString::from("Type, press Ctrl+J/K, or click chevron"));

            let canvas_bg = token_color(runtime, "canvas", cx);
            let surface_bg = token_color(runtime, "surface", cx);
            let border_col = token_color(runtime, "edge_subtle", cx);
            let fg_col = token_color(runtime, "foreground", cx);
            let muted_col = token_color(runtime, "foreground_muted", cx);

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
                runtime.set_mode(cx, if dark { "dark" } else { "light" })?;
                Ok(())
            });

            let disable_btn = Button::new(Property::from_signal(studio, |s| {
                if s.disabled {
                    SharedString::from("Enable Controls")
                } else {
                    SharedString::from("Disable Controls")
                }
            }))
            .size(ControlSize::Sm)
            .on_press(move |cx| cx.update_in_place(studio, |s| s.disabled = !s.disabled));

            let region_options = vec![
                ComboboxOption::new("us-west", "US West (Oregon)")
                    .description("Low latency for Pacific traffic")
                    .keywords("america pacific oregon")
                    .group("Americas")
                    .icon(BuiltinIcon::Search),
                ComboboxOption::new("us-east", "US East (Virginia)")
                    .description("Primary North America hub")
                    .keywords("america atlantic virginia")
                    .group("Americas")
                    .icon(BuiltinIcon::Check),
                ComboboxOption::new("eu-central", "EU Central (Frankfurt)")
                    .description("GDPR compliant European cluster")
                    .keywords("europe germany frankfurt")
                    .group("Europe"),
                ComboboxOption::new("ap-south", "AP South (Singapore)")
                    .description("Maintenance window in progress")
                    .group("Asia Pacific")
                    .disabled(true),
            ];

            let format_options = vec![
                ComboboxOption::new("json", "JSON").keywords("javascript object"),
                ComboboxOption::new("yaml", "YAML").keywords("config indents"),
                ComboboxOption::new("toml", "TOML").keywords("cargo rust"),
                ComboboxOption::new("ron", "RON").keywords("rusty object notation"),
            ];

            let long_options: Vec<ComboboxOption> = (1..=20)
                .map(|i| {
                    ComboboxOption::new(format!("tz-{i}"), format!("UTC{:+03}:00 Zone {i}", i - 10))
                        .keywords("utc timezone")
                })
                .collect();

            let branch_options = vec![
                ComboboxOption::new("main", "main").group("Protected"),
                ComboboxOption::new("release/2.0", "release/2.0").group("Protected"),
                ComboboxOption::new("feat/command-palette", "feat/command-palette")
                    .group("Feature Branches"),
                ComboboxOption::new("feat/combobox", "feat/combobox").group("Feature Branches"),
            ];

            let page = div()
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
                                .child(
                                    text("Combobox Studio")
                                        .text_size(px(22.0))
                                        .font_weight(600),
                                )
                                .child(
                                    text("Searchable Combobox with virtualized popup, grouping, custom values, and Ctrl+J/K / Ctrl+Space shortcuts")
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
                                .child(theme_btn)
                                .child(disable_btn),
                        ),
                )
                .child(
                    card(
                        "Variants, Sizes & Clearable Search",
                        "Outline, filled, subtle, and invalid triggers across Sm / Md / Lg",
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
                                with_ctrl_jk_open(
                                    Combobox::new(format, format_options.clone())
                                        .size(ControlSize::Sm)
                                        .clearable(true)
                                        .placeholder("Search format (Sm)...")
                                        .disabled(disabled_prop.clone())
                                        .on_change(move |val, cx| {
                                            cx.set(format, Some(val.clone()))?;
                                            cx.set(
                                                last_event,
                                                SharedString::from(format!("Selected format: {val}")),
                                            )
                                        })
                                        .on_clear(move |cx| {
                                            cx.set(format, None)?;
                                            cx.set(
                                                last_event,
                                                SharedString::from("Cleared format selection"),
                                            )
                                        }),
                                ),
                            )
                            .child(
                                with_ctrl_jk_open(
                                    Combobox::new(format, format_options.clone())
                                        .variant("filled")
                                        .placeholder("Filled variant...")
                                        .disabled(disabled_prop.clone())
                                        .on_change(move |val, cx| cx.set(format, Some(val))),
                                ),
                            )
                            .child(
                                with_ctrl_jk_open(
                                    Combobox::new(format, format_options.clone())
                                        .size(ControlSize::Lg)
                                        .variant("subtle")
                                        .placeholder("Subtle variant (Lg)...")
                                        .disabled(disabled_prop.clone())
                                        .on_change(move |val, cx| cx.set(format, Some(val))),
                                ),
                            )
                            .child(
                                with_ctrl_jk_open(
                                    Combobox::new(format, format_options)
                                        .invalid(true)
                                        .placeholder("Required format...")
                                        .disabled(disabled_prop.clone())
                                        .on_change(move |val, cx| cx.set(format, Some(val))),
                                ),
                            ),
                    ),
                )
                .child(
                    card(
                        "Grouped Options, Virtualized Scroll & Custom Free-Text Mode",
                        "Strict grouped selection, 20-item scrollable popup, and custom tag/branch entry",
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
                            .gap(px(16.0))
                            .child(
                                with_ctrl_jk_open(
                                    Combobox::new(region, region_options)
                                        .placeholder("Search regions...")
                                        .disabled(disabled_prop.clone())
                                        .on_change(move |val, cx| {
                                            cx.set(region, Some(val.clone()))?;
                                            cx.set(
                                                last_event,
                                                SharedString::from(format!("Region: {val}")),
                                            )
                                        }),
                                ),
                            )
                            .child(
                                with_ctrl_jk_open(
                                    Combobox::new(timezone, long_options)
                                        .max_popup_height(px(220.0))
                                        .placeholder("Search timezones...")
                                        .disabled(disabled_prop.clone())
                                        .on_change(move |val, cx| {
                                            cx.set(timezone, Some(val.clone()))?;
                                            cx.set(
                                                last_event,
                                                SharedString::from(format!("Timezone: {val}")),
                                            )
                                        }),
                                ),
                            )
                            .child(
                                with_ctrl_jk_open(
                                    Combobox::new(branch, branch_options)
                                        .allow_custom_value(true)
                                        .clearable(true)
                                        .placeholder("Pick or type new branch...")
                                        .disabled(disabled_prop)
                                        .on_change(move |val, cx| {
                                            cx.set(branch, Some(val.clone()))?;
                                            cx.set(
                                                last_event,
                                                SharedString::from(format!("Branch: {val}")),
                                            )
                                        }),
                                ),
                            ),
                    )
                    .child(
                        text(Property::from_signal(last_event, |s| s.clone()))
                            .text_size(px(13.0))
                            .text_color(Property::from_signal(muted_col, |&c| c)),
                    ),
                );

            provide_theme(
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
