//! Interactive ScrollArea & ThemedScrollbar Studio.
use anyhow::Result;
use solor::{
    Edges, ListScrollHandle, Rgba, ScrollHandle, SharedString, Styled, component, div, px,
    style::{Background, BorderStyle, Property},
    text, uniform_list,
};
use solor_platform::{WindowOptions, run_window};
use solor_widgets::{
    Button, ControlSize, ResolveContext, ScrollArea, ScrollbarMode, ScrollbarVisibility,
    ThemeRuntime, ThemeStore, ThemedScrollbar, Token, default_theme, provide_theme,
};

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
    .expect("derived token color")
}

fn card(
    title: &'static str,
    subtitle: &'static str,
    surface_bg: solor::Signal<Rgba>,
    border_col: solor::Signal<Rgba>,
    muted_col: solor::Signal<Rgba>,
) -> solor::Div {
    div()
        .p(px(20.0))
        .gap(px(14.0))
        .rounded(px(12.0))
        .border(px(1.0))
        .border_solid()
        .border_color(Property::from_signal(border_col, |&c| c))
        .bg(Property::from_signal(surface_bg, |&c| Background::from(c)))
        .flex()
        .flex_col()
        .items_stretch()
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(text(title).text_size(px(16.0)).font_weight(600))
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
        let dark = cx.signal(false);

        let canvas_bg = token_color(runtime, "canvas", cx);
        let surface_bg = token_color(runtime, "surface", cx);
        let subtle_bg = token_color(runtime, "surface_raised", cx);
        let fg_col = token_color(runtime, "foreground", cx);
        let muted_col = token_color(runtime, "foreground_muted", cx);
        let border_col = token_color(runtime, "edge_subtle", cx);

        let theme_btn = Button::new(Property::from_signal(dark, |&is_dark| {
            SharedString::from(if is_dark { "Light Theme" } else { "Dark Theme" })
        }))
        .size(ControlSize::Sm)
        .on_press(move |cx| {
            let next = cx.update_in_place(dark, |d| {
                *d = !*d;
                *d
            })?;
            runtime.set_mode(cx, if next { "dark" } else { "light" })?;
            Ok(())
        });

        let v_handle = ScrollHandle::new();
        let v_top = v_handle.clone();
        let v_mid = v_handle.clone();
        let v_bot = v_handle.clone();

        let overlay_card = card(
            "1. Vertical ScrollArea (Overlay) & ScrollHandle",
            "Programmatic scrolling and drag/wheel sync with overlay scrollbar.",
            surface_bg,
            border_col,
            muted_col,
        )
        .child(
            div()
                .flex()
                .flex_row()
                .gap(px(8.0))
                .child(
                    Button::new("Top")
                        .size(ControlSize::Sm)
                        .on_press(move |_| v_top.scroll_to_percent(0.0)),
                )
                .child(
                    Button::new("50%")
                        .size(ControlSize::Sm)
                        .on_press(move |_| v_mid.scroll_to_percent(50.0)),
                )
                .child(
                    Button::new("Bottom")
                        .size(ControlSize::Sm)
                        .on_press(move |_| v_bot.scroll_to_percent(100.0)),
                ),
        )
        .child({
            let mut list = div().flex().flex_col().gap(px(6.0));
            for idx in 1..=24 {
                list = list.child(
                    div()
                        .px(px(12.0))
                        .py(px(8.0))
                        .rounded(px(6.0))
                        .bg(Property::from_signal(subtle_bg, |&c| Background::from(c)))
                        .child(text(format!(
                            "Overlay item #{idx}: scrolls smoothly without stealing layout width."
                        ))),
                );
            }
            ScrollArea::new(list)
                .scroll_handle(&v_handle)
                .h(px(180.0))
                .border(px(1.0))
                .border_style(BorderStyle::Solid)
                .border_color(Property::from_signal(border_col, |&c| c))
                .rounded(px(8.0))
                .style_with(|s| s.viewport_padding = Edges::all(px(10.0)))
        });

        let compare_card = card(
            "2. Hover Auto-Hide vs Classic Gutter Mode",
            "Left: Hover visibility reveals on pointer enter. Right: Gutter reserves permanent rail.",
            surface_bg,
            border_col,
            muted_col,
        )
        .child(
            div()
                .flex()
                .flex_row()
                .gap(px(16.0))
                .child({
                    let mut rows = div().flex().flex_col().gap(px(6.0));
                    for idx in 1..=16 {
                        rows = rows.child(text(format!("Hover reveal row #{idx}")));
                    }
                    ScrollArea::new(rows)
                        .visibility(ScrollbarVisibility::Hover)
                        .flex_1()
                        .h(px(150.0))
                        .border(px(1.0))
                        .border_style(BorderStyle::Solid)
                        .border_color(Property::from_signal(border_col, |&c| c))
                        .rounded(px(8.0))
                        .style_with(|s| s.viewport_padding = Edges::all(px(10.0)))
                })
                .child({
                    let mut rows = div().flex().flex_col().gap(px(6.0));
                    for idx in 1..=16 {
                        rows = rows.child(text(format!("Classic gutter row #{idx}")));
                    }
                    ScrollArea::new(rows)
                        .mode(ScrollbarMode::Gutter)
                        .variant("classic")
                        .flex_1()
                        .h(px(150.0))
                        .border(px(1.0))
                        .border_style(BorderStyle::Solid)
                        .border_color(Property::from_signal(border_col, |&c| c))
                        .rounded(px(8.0))
                        .style_with(|s| s.viewport_padding = Edges::all(px(10.0)))
                }),
        );

        let two_d_card = card(
            "3. Two-Dimensional ScrollArea (Both Axes)",
            "Wide and tall table canvas with independent vertical & horizontal overlay bars.",
            surface_bg,
            border_col,
            muted_col,
        )
        .child({
            let mut grid = div().flex().flex_col().gap(px(6.0)).min_w(px(1100.0));
            for r in 1..=18 {
                let mut row = div().flex().flex_row().gap(px(10.0));
                for c in 1..=8 {
                    row = row.child(
                        div()
                            .w(px(125.0))
                            .px(px(10.0))
                            .py(px(6.0))
                            .rounded(px(6.0))
                            .bg(Property::from_signal(subtle_bg, |&col| {
                                Background::from(col)
                            }))
                            .flex_shrink(0.0)
                            .child(text(format!("Cell ({r}, {c})")).text_size(px(12.5))),
                    );
                }
                grid = grid.child(row);
            }
            ScrollArea::new(grid)
                .both()
                .h(px(180.0))
                .border(px(1.0))
                .border_style(BorderStyle::Solid)
                .border_color(Property::from_signal(border_col, |&c| c))
                .rounded(px(8.0))
                .style_with(|s| s.viewport_padding = Edges::all(px(10.0)))
        });

        let list_handle = ListScrollHandle::new();
        let virtual_card = card(
            "4. Virtual List + ThemedScrollbar::for_list (1,000 items)",
            "Pairs uniform_list with a themed overlay scrollbar bound to ListScrollHandle.",
            surface_bg,
            border_col,
            muted_col,
        )
        .child(
            div()
                .relative()
                .h(px(170.0))
                .rounded(px(8.0))
                .border(px(1.0))
                .border_solid()
                .border_color(Property::from_signal(border_col, |&c| c))
                .flex()
                .flex_col()
                .items_stretch()
                .child(
                    uniform_list(1000usize, px(28.0), move |idx| {
                        div()
                            .h(px(28.0))
                            .px(px(12.0))
                            .flex()
                            .items_center()
                            .child(text(format!("Virtual item #{idx}")).text_size(px(13.0)))
                    })
                    .scroll_handle(&list_handle)
                    .flex_1()
                    .min_h(px(0.0)),
                )
                .child(
                    ThemedScrollbar::for_list(&list_handle)
                        .variant("thin")
                        .overlay_vertical(px(4.0), px(4.0), px(2.0)),
                ),
        );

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
                                    .child(
                                        text("ScrollArea & Scrollbar Studio")
                                            .text_size(px(22.0))
                                            .font_weight(600),
                                    )
                                    .child(
                                        text("Overlay, Hover-reveal, Gutter, 2D, and Virtual List scrollbars.")
                                            .text_size(px(13.5))
                                            .text_color(Property::from_signal(muted_col, |&c| c)),
                                    ),
                            )
                            .child(theme_btn),
                    )
                    .child(overlay_card)
                    .child(compare_card)
                    .child(two_d_card)
                    .child(virtual_card),
            )
            .w_full()
            .h_full()
            .container_style(move |s| s.bg(Property::from_signal(canvas_bg, |&c| Background::from(c)))),
        )
    });

    run_window(
        WindowOptions::new("Solor ScrollArea Studio").size(px(900.0), px(720.0)),
        ui,
        root,
    )
}
