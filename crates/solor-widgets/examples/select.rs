//! Interactive Select Dropdown Studio showcasing variants, sizes, icons, and scrolling lists.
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
    BuiltinIcon, Button, ControlSize, ScrollArea, Select, SelectAction, SelectOption, ThemePalette,
    WidgetThemeRuntime, provide_widget_theme,
};

fn with_ctrl_jk_nav(select: Select) -> Select {
    select
        .key_binding(Key::J.with(Modifier::Ctrl), SelectAction::Next)
        .key_binding(Key::K.with(Modifier::Ctrl), SelectAction::Previous)
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct StudioState {
    dark: bool,
    disabled: bool,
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
    run_window(
        WindowOptions::new("Solor Select Studio").size(px(900.0), px(720.0)),
        ui,
        component(|cx| {
            let runtime = WidgetThemeRuntime::new(cx, NeutralTheme::light());

            let studio = cx.signal(StudioState::default());
            let disabled_prop = Property::from_signal(studio, |s| s.disabled);

            let region = cx.signal(Some(SharedString::from("us-west")));
            let density = cx.signal(Some(SharedString::from("md")));
            let format = cx.signal(None::<SharedString>);
            let timezone = cx.signal(Some(SharedString::from("tz-8")));
            let controlled_open = cx.signal(false);

            let canvas_bg = palette_color(runtime, |p| p.canvas, cx);
            let surface_bg = palette_color(runtime, |p| p.surface, cx);
            let border_col = palette_color(runtime, |p| p.divider, cx);
            let fg_col = palette_color(runtime, |p| p.foreground, cx);
            let muted_col = palette_color(runtime, |p| p.foreground_muted, cx);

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
                SelectOption::new("us-west", "US West (Oregon)")
                    .description("Low latency for Pacific traffic")
                    .icon(BuiltinIcon::Search),
                SelectOption::new("us-east", "US East (Virginia)")
                    .description("Primary North America hub")
                    .icon(BuiltinIcon::Check),
                SelectOption::new("eu-central", "EU Central (Frankfurt)")
                    .description("GDPR compliant European cluster"),
                SelectOption::new("ap-south", "AP South (Singapore)")
                    .description("Maintenance window in progress")
                    .disabled(true),
            ];

            let size_options = vec![
                SelectOption::new("sm", "Small"),
                SelectOption::new("md", "Medium"),
                SelectOption::new("lg", "Large"),
            ];

            let long_options: Vec<SelectOption> = (1..=18)
                .map(|i| {
                    SelectOption::new(format!("tz-{i}"), format!("UTC{:+03}:00 Zone {i}", i - 10))
                })
                .collect();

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
                                    text("Select Dropdown Studio")
                                        .text_size(px(22.0))
                                        .font_weight(600),
                                )
                                .child(
                                    text("Anchored ListBox overlay with icons, descriptions, keyboard navigation (Arrow keys or Ctrl+J / Ctrl+K), and scrollable lists")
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
                        "Variants & Sizes",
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
                                with_ctrl_jk_nav(
                                    Select::new(density, size_options.clone())
                                        .size(ControlSize::Sm)
                                        .disabled(disabled_prop.clone())
                                        .on_change(move |val, cx| cx.set(density, Some(val))),
                                ),
                            )
                            .child(
                                with_ctrl_jk_nav(
                                    Select::new(density, size_options.clone())
                                        .variant("filled")
                                        .disabled(disabled_prop.clone())
                                        .on_change(move |val, cx| cx.set(density, Some(val))),
                                ),
                            )
                            .child(
                                with_ctrl_jk_nav(
                                    Select::new(format, vec![
                                        SelectOption::new("json", "JSON"),
                                        SelectOption::new("yaml", "YAML"),
                                        SelectOption::new("toml", "TOML"),
                                    ])
                                    .size(ControlSize::Lg)
                                    .variant("subtle")
                                    .placeholder("Choose format...")
                                    .disabled(disabled_prop.clone())
                                    .on_change(move |val, cx| cx.set(format, Some(val))),
                                ),
                            )
                            .child(
                                with_ctrl_jk_nav(
                                    Select::new(format, size_options)
                                        .invalid(true)
                                        .placeholder("Required field")
                                        .disabled(disabled_prop.clone())
                                        .on_change(move |val, cx| cx.set(format, Some(val))),
                                ),
                            ),
                    ),
                )
                .child(
                    card(
                        "Rich Options & Controlled Scrollable List",
                        "Option descriptions, icons, disabled entries, and 18-item scrollable popup",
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
                                with_ctrl_jk_nav(
                                    Select::new(region, region_options)
                                        .w(px(280.0))
                                        .disabled(disabled_prop.clone())
                                        .on_change(move |val, cx| cx.set(region, Some(val))),
                                ),
                            )
                            .child(
                                with_ctrl_jk_nav(
                                    Select::new(timezone, long_options)
                                        .open(controlled_open)
                                        .max_popup_height(px(220.0))
                                        .disabled(disabled_prop)
                                        .on_change(move |val, cx| cx.set(timezone, Some(val))),
                                ),
                            )
                            .child(
                                Button::new("Toggle Timezone Menu")
                                    .size(ControlSize::Sm)
                                    .on_press(move |cx| {
                                        let next = !*cx.read(controlled_open)?;
                                        cx.set(controlled_open, next)
                                    }),
                            ),
                    ),
                );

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
