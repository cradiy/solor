//! Desktop showcase for [`Disclosure`] and [`Accordion`] widgets across variants and themes.
//!
//! Run with:
//! `cargo run -p solor-widgets --example accordion_showcase`
use anyhow::Result;
use solor::{
    Rgba, SharedString, Signal, Styled, Ui, component, div, px,
    style::{Background, BorderStyle, Property},
    text,
    text::TextInputState,
};
use solor_neutral::NeutralTheme;
use solor_platform::{WindowOptions, current_platform};
use solor_widgets::{
    Accordion, AccordionItem, AccordionMode, BuiltinIcon, Button, ChevronPlacement, ControlSize,
    Disclosure, ScrollArea, TextInput, ThemePalette, TitleBar, WidgetThemeRuntime,
    provide_widget_theme,
};

fn palette_color(
    runtime: WidgetThemeRuntime,
    pick: fn(&ThemePalette) -> Rgba,
    cx: &mut solor::Context<'_>,
) -> Signal<Rgba> {
    cx.derived(move |r| Ok(pick(&r.read(runtime.state_signal())?.theme.palette())))
        .expect("theme color signal")
}

fn header_badge(
    label: &'static str,
    bg_sig: Signal<Rgba>,
    fg_sig: Signal<Rgba>,
) -> impl solor::IntoElement {
    div()
        .px(px(8.0))
        .py(px(2.0))
        .rounded(px(999.0))
        .bg(Property::from_signal(bg_sig, |&c| Background::from(c)))
        .child(
            text(label)
                .text_size(px(11.5))
                .font_weight(500)
                .text_color(Property::from_signal(fg_sig, |&c| c)),
        )
}

fn main() -> Result<()> {
    current_platform()?.run(|app| {
        let options = WindowOptions::new("Solor Disclosure & Accordion")
            .app_id("solor.widgets.accordion_showcase")
            .without_decorations()
            .size(px(820.0), px(700.0))
            .min_size(px(540.0), px(460.0));

        app.open_window_with(options, Ui::new(), |win_handle| {
            let handle_ui = win_handle;
            component(move |cx| {
                let runtime = WidgetThemeRuntime::new(cx, NeutralTheme::light());

                let dark_mode = cx.signal(false);
                let disclosure_open = cx.signal(true);
                let multi_expanded = cx.signal(vec![SharedString::from("appearance")]);
                let workspace_name = cx.signal(TextInputState::new("solor-workspace"));

                let canvas_bg = palette_color(runtime, |p| p.canvas, cx);
                let surface_bg = palette_color(runtime, |p| p.surface, cx);
                let subtle_bg = palette_color(runtime, |p| p.surface_sunken, cx);
                let border_col = palette_color(runtime, |p| p.border, cx);
                let fg_col = palette_color(runtime, |p| p.foreground, cx);
                let muted_col = palette_color(runtime, |p| p.foreground_muted, cx);

        let theme_btn = Button::new(Property::from_signal(dark_mode, |&is_dark| {
            SharedString::from(if is_dark { "Light Theme" } else { "Dark Theme" })
        }))
        .size(ControlSize::Sm)
        .on_press(move |cx| {
            let next = cx.update_in_place(dark_mode, |d| {
                *d = !*d;
                *d
            })?;
            runtime.set(
                cx,
                if next {
                    NeutralTheme::dark()
                } else {
                    NeutralTheme::light()
                },
            )
        });

        let title_bar = TitleBar::new()
            .window(handle_ui)
            .top_resize_edge(true)
            .h(px(42.0))
            .leading(
                text("Disclosure & Accordion Showcase")
                    .text_size(px(13.5))
                    .font_weight(600)
                    .text_color(Property::from_signal(fg_col, |&c| c)),
            )
            .trailing(theme_btn);

        let body = div()
            .w_full()
            .p(px(24.0))
            .gap(px(20.0))
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(
                        text("Standalone Disclosure")
                            .text_size(px(15.0))
                            .font_weight(600)
                            .text_color(Property::from_signal(fg_col, |&c| c)),
                    )
                    .child(
                        Disclosure::new(
                            "Build & Compiler Diagnostics (Default, Leading Chevron)",
                            div().flex().flex_col().gap(px(6.0)).child(
                                text("Independent disclosure keeps its content mounted and rotates its chevron 90° when open.")
                                    .text_size(px(13.0))
                                    .text_color(Property::from_signal(muted_col, |&c| c)),
                            ),
                        )
                        .open(disclosure_open)
                        .icon(BuiltinIcon::Search)
                        .extra(header_badge("Ready", subtle_bg, fg_col)),
                    )
                    .child(
                        Disclosure::new(
                            "Ghost Disclosure (Trailing Chevron)",
                            text("Minimal borderless disclosure suitable for inspector subsections.")
                                .text_size(px(13.0))
                                .text_color(Property::from_signal(muted_col, |&c| c)),
                        )
                        .variant("ghost")
                        .size(ControlSize::Sm)
                        .chevron_placement(ChevronPlacement::Trailing),
                    )
                    .child(
                        Disclosure::new(
                            "Elevated Card Disclosure",
                            text("Raised card variant for highlighted warnings or configuration tips.")
                                .text_size(px(13.0))
                                .text_color(Property::from_signal(muted_col, |&c| c)),
                        )
                        .variant("card"),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(
                        text("Single Non-Collapsible Accordion (Card Variant)")
                            .text_size(px(15.0))
                            .font_weight(600)
                            .text_color(Property::from_signal(fg_col, |&c| c)),
                    )
                    .child(
                        Accordion::new([
                            AccordionItem::new(
                                "overview",
                                "Project Overview",
                                text("Always keeps at least one section expanded when collapsible(false) is active."),
                            )
                            .subtitle("Core architecture summary"),
                            AccordionItem::new(
                                "tokens",
                                "Theme Tokens",
                                text("Adapts surfaces, dividers, chevrons, and focus rings automatically across Light and Dark modes."),
                            )
                            .subtitle("Reactive color & spacing tokens"),
                        ])
                        .variant("card")
                        .mode(AccordionMode::Single)
                        .collapsible(false),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                text("Multiple Accordion (Bordered Variant + Retained State)")
                                    .text_size(px(15.0))
                                    .font_weight(600)
                                    .text_color(Property::from_signal(fg_col, |&c| c)),
                            )
                            .child(
                                text(Property::from_signal(multi_expanded, |vals| {
                                    let joined = if vals.is_empty() {
                                        "none".to_string()
                                    } else {
                                        vals.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ")
                                    };
                                    SharedString::from(format!("Open: {joined}"))
                                }))
                                .text_size(px(12.5))
                                .text_color(Property::from_signal(muted_col, |&c| c)),
                            ),
                    )
                    .child(
                        Accordion::new([
                            AccordionItem::new(
                                "appearance",
                                "Workspace Identity",
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(8.0))
                                    .child(
                                        text("Edits stay preserved when you collapse and re-expand this panel:")
                                            .text_size(px(12.5))
                                            .text_color(Property::from_signal(muted_col, |&c| c)),
                                    )
                                    .child(
                                        TextInput::new(workspace_name)
                                            .accessible_label("Workspace name"),
                                    ),
                            )
                            .icon(BuiltinIcon::Check)
                            .extra(header_badge("Stateful", subtle_bg, fg_col)),
                            AccordionItem::new(
                                "locked",
                                "Enterprise Policy (Disabled)",
                                text("This section is managed externally."),
                            )
                            .disabled(true),
                            AccordionItem::new(
                                "shortcuts",
                                "Keyboard Navigation",
                                text("Use ArrowUp / ArrowDown / Home / End to move focus and Enter / Space to toggle."),
                            ),
                        ])
                        .variant("bordered")
                        .mode(AccordionMode::Multiple)
                        .expanded_values(multi_expanded),
                    ),
            );

                provide_widget_theme(
                    runtime,
                    div()
                        .w_full()
                        .h_full()
                        .flex()
                        .flex_col()
                        .rounded(px(10.0))
                        .overflow_hidden()
                        .border(px(1.0))
                        .border_style(BorderStyle::Solid)
                        .border_color(Property::from_signal(border_col, |&c| c))
                        .bg(Property::from_signal(canvas_bg, |&c| Background::from(c)))
                        .child(title_bar)
                        .child(
                            div()
                                .flex_1()
                                .min_h(px(0.0))
                                .bg(Property::from_signal(surface_bg, |&c| Background::from(c)))
                                .child(ScrollArea::new(body).vertical()),
                        ),
                )
            })
        })?;
        Ok(())
    })
}
