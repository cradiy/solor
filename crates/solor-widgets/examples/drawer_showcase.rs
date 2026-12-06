//! Desktop showcase for [`Drawer`] across all four sides, floating/compact variants,
//! modal/non-modal overlays, edge resize dragging, and Light/Dark themes.
//!
//! Run with:
//! `cargo run -p solor-widgets --example drawer_showcase`
use anyhow::Result;
use solor::{
    Rgba, SharedString, Signal, Styled, Ui, component, div, px,
    style::{Background, BorderStyle, Property},
    text,
    text::TextInputState,
};
use solor_platform::{WindowOptions, current_platform};
use solor_widgets::{
    Button, ControlSize, Drawer, DrawerSide, ResolveContext, TextInput, ThemeRuntime, ThemeStore,
    TitleBar, Token, WidgetStyled, default_theme, provide_theme,
};

fn token_color(
    runtime: ThemeRuntime,
    token: &'static str,
    cx: &mut solor::Context<'_>,
) -> Signal<Rgba> {
    let val = Token::<Rgba>::new(token).into();
    cx.derived(move |r| {
        let state = r.read(runtime.state_signal())?;
        let ctx = ResolveContext::new(state.store.theme(), state.store.mode(), &state.style_set)?;
        Ok(ctx.resolve(&val)?)
    })
    .expect("theme color signal")
}

fn main() -> Result<()> {
    current_platform()?.run(|app| {
        let options = WindowOptions::new("Solor Drawer & Sheet")
            .app_id("solor.widgets.drawer_showcase")
            .without_decorations()
            .size(px(960.0), px(640.0))
            .min_size(px(560.0), px(420.0));

        app.open_window_with(options, Ui::new(), |win_handle| {
            let handle_ui = win_handle;
            component(move |cx| {
                let store = ThemeStore::new(default_theme(), "light").expect("default theme");
                let runtime = ThemeRuntime::new(cx, store, "neutral").expect("theme runtime");

                let dark_mode = cx.signal(false);
                let right_open = cx.signal(false);
                let left_open = cx.signal(false);
                let bottom_open = cx.signal(false);
                let non_modal_open = cx.signal(false);

                let right_extent = cx.signal(px(380.0));
                let inspector_name = cx.signal(TextInputState::new("Workspace Inspector"));
                let background_clicks = cx.signal(0usize);
                let status = cx.signal(SharedString::from("Open any drawer or sheet below"));

                let canvas_bg = token_color(runtime, "canvas", cx);
                let surface_bg = token_color(runtime, "surface", cx);
                let border_col = token_color(runtime, "edge", cx);
                let fg_col = token_color(runtime, "foreground", cx);
                let muted_col = token_color(runtime, "foreground_muted", cx);

                let theme_btn = Button::new(Property::from_signal(dark_mode, |&is_dark| {
                    SharedString::from(if is_dark { "Light Theme" } else { "Dark Theme" })
                }))
                .size(ControlSize::Sm)
                .on_press(move |cx| {
                    let next = cx.update_in_place(dark_mode, |d| {
                        *d = !*d;
                        *d
                    })?;
                    runtime.set_mode(cx, if next { "dark" } else { "light" })?;
                    Ok(())
                });

                let title_bar = TitleBar::new()
                    .window(handle_ui)
                    .top_resize_edge(true)
                    .h(px(42.0))
                    .leading(
                        text("Drawer & Sheet Showcase")
                            .text_size(px(13.5))
                            .font_weight(600)
                            .text_color(Property::from_signal(fg_col, |&c| c)),
                    )
                    .trailing(theme_btn);

                let right_drawer = Drawer::new(right_open)
                    .side(DrawerSide::Right)
                    .extent_signal(right_extent)
                    .resizable(true)
                    .min_extent(px(280.0))
                    .max_extent(px(560.0))
                    .title("Edit Layer")
                    .description("Drag the left edge to resize; press Enter to apply changes.")
                    .body(move || {
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(10.0))
                            .child(text("Layer Title").text_size(px(13.0)).font_weight(500))
                            .child(
                                TextInput::new(inspector_name)
                                    .full_width(true)
                                    .auto_focus(true),
                            )
                            .child(
                                text(Property::from_signal(right_extent, |&w| {
                                    SharedString::from(format!("Current width: {:.0}px", w.get()))
                                }))
                                .text_size(px(12.5))
                                .text_color(Property::from_signal(muted_col, |&c| c)),
                            )
                    })
                    .footer(move || {
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(Button::new("Cancel").on_press(move |cx| {
                                cx.set(right_open, false)?;
                                cx.set(status, SharedString::from("Cancelled layer edit"))
                            }))
                            .child(Button::new("Apply").variant("primary").on_press(move |cx| {
                                let name = cx.read(inspector_name)?.text().to_owned();
                                cx.set(right_open, false)?;
                                cx.set(status, SharedString::from(format!("Applied: {name}")))
                            }))
                    });

                let left_drawer = Drawer::new(left_open)
                    .side(DrawerSide::Left)
                    .variant("compact")
                    .title("Navigation")
                    .description("Compact left sidebar drawer")
                    .body(move || {
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .child(Button::new("Overview").variant("text"))
                            .child(Button::new("Tokens & Recipes").variant("text"))
                            .child(Button::new("Components").variant("text"))
                    });

                let bottom_sheet = Drawer::new(bottom_open)
                    .side(DrawerSide::Bottom)
                    .variant("floating")
                    .extent(px(260.0))
                    .title("Floating Bottom Sheet")
                    .description("Rounded floating sheet inset 12px from the viewport edges.")
                    .body(move || {
                        text("Supports Light/Dark theme reactivity, Escape dismissal, and backdrop clicks.")
                            .text_size(px(13.0))
                    })
                    .footer(move || {
                        Button::new("Done")
                            .variant("primary")
                            .on_press(move |cx| cx.set(bottom_open, false))
                    });

                let pinned_sheet = Drawer::new(non_modal_open)
                    .side(DrawerSide::Right)
                    .extent(px(320.0))
                    .modal(false)
                    .close_on_backdrop(false)
                    .title("Pinned Non-Modal Sheet")
                    .description("You can still interact with buttons behind this sheet.")
                    .body(move || {
                        text(Property::from_signal(background_clicks, |&n| {
                            SharedString::from(format!("Background clicks while open: {n}"))
                        }))
                        .text_size(px(13.0))
                    });

                let content = div()
                    .flex_1()
                    .w_full()
                    .p(px(28.0))
                    .gap(px(16.0))
                    .flex()
                    .flex_col()
                    .bg(Property::from_signal(surface_bg, |&c| Background::from(c)))
                    .child(
                        text("Edge-Docked Drawers & Sheets")
                            .text_size(px(18.0))
                            .font_weight(600)
                            .text_color(Property::from_signal(fg_col, |&c| c)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .gap(px(10.0))
                            .child(
                                Button::new("Right Resizable Drawer")
                                    .variant("primary")
                                    .on_press(move |cx| cx.set(right_open, true)),
                            )
                            .child(
                                Button::new("Left Compact Drawer")
                                    .on_press(move |cx| cx.set(left_open, true)),
                            )
                            .child(
                                Button::new("Floating Bottom Sheet")
                                    .on_press(move |cx| cx.set(bottom_open, true)),
                            )
                            .child(
                                Button::new("Toggle Pinned Non-Modal Sheet").on_press(move |cx| {
                                    cx.update_in_place(non_modal_open, |o| *o = !*o).map(|_| ())
                                }),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(12.0))
                            .child(
                                Button::new("Test Background Click").on_press(move |cx| {
                                    cx.update_in_place(background_clicks, |n| *n += 1)?;
                                    let count = *cx.read(background_clicks)?;
                                    cx.set(
                                        status,
                                        SharedString::from(format!("Background button clicked ({count})")),
                                    )
                                }),
                            )
                            .child(
                                text(Property::from_signal(status, Clone::clone))
                                    .text_size(px(13.0))
                                    .text_color(Property::from_signal(muted_col, |&c| c)),
                            ),
                    )
                    .child(right_drawer)
                    .child(left_drawer)
                    .child(bottom_sheet)
                    .child(pinned_sheet);

                provide_theme(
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
                        .child(content),
                )
            })
        })?;
        Ok(())
    })
}
