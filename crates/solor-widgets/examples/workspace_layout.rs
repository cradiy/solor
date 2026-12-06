//! Nested desktop workspace layout built with `TitleBar` and `SplitPane`.
//!
//! Run with:
//! `cargo run -p solor-widgets --example workspace_layout`
use anyhow::Result;
use solor::{
    Rgba, SharedString, Signal, Styled, Ui, component, div, px,
    style::{Background, BorderStyle, Property},
    text,
};
use solor_platform::{WindowOptions, current_platform};
use solor_widgets::{
    Button, ControlSize, ResolveContext, SplitAxis, SplitPane, SplitSizing, ThemeRuntime,
    ThemeStore, TitleBar, Token, WidgetStyled, default_theme, provide_theme,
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
    .expect("derived token color")
}

fn main() -> Result<()> {
    current_platform()?.run(|app| {
        let options = WindowOptions::new("Solor Workspace")
            .app_id("solor.widgets.workspace_layout")
            .without_decorations()
            .size(px(1120.0), px(720.0))
            .min_size(px(640.0), px(420.0));

        app.open_window_with(options, Ui::new(), |win_handle| {
            let handle_ui = win_handle;
            component(move |cx| {
                let store = ThemeStore::new(default_theme(), "light").expect("default theme");
                let runtime = ThemeRuntime::new(cx, store, "neutral").expect("theme runtime");
                let dark_mode = cx.signal(false);

                let sidebar_px = cx.signal(px(230.0));
                let sidebar_collapsed = cx.signal(false);
                let terminal_px = cx.signal(px(180.0));
                let inspector_ratio = cx.signal(0.72_f32);

                let canvas_bg = token_color(runtime, "canvas", cx);
                let surface_bg = token_color(runtime, "surface", cx);
                let raised_bg = token_color(runtime, "surface_raised", cx);
                let fg_col = token_color(runtime, "foreground", cx);
                let muted_col = token_color(runtime, "foreground_muted", cx);
                let border_col = token_color(runtime, "edge_subtle", cx);

                let toggle_sidebar_btn =
                    Button::new(Property::from_signal(sidebar_collapsed, |&collapsed| {
                        SharedString::from(if collapsed {
                            "Show Sidebar"
                        } else {
                            "Hide Sidebar"
                        })
                    }))
                    .size(ControlSize::Sm)
                    .on_press(move |cx| cx.update_in_place(sidebar_collapsed, |c| !*c).map(|_| ()));

                let reset_btn =
                    Button::new("Reset Splits")
                        .size(ControlSize::Sm)
                        .on_press(move |cx| {
                            cx.set(sidebar_collapsed, false)?;
                            cx.set(sidebar_px, px(230.0))?;
                            cx.set(terminal_px, px(180.0))?;
                            cx.set(inspector_ratio, 0.72)
                        });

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
                        text("Solor Workspace")
                            .text_size(px(13.5))
                            .font_weight(600)
                            .text_color(Property::from_signal(fg_col, |&c| c)),
                    )
                    .trailing(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(toggle_sidebar_btn)
                            .child(reset_btn)
                            .child(theme_btn),
                    );

                let sidebar = div()
                    .w_full()
                    .h_full()
                    .p(px(14.0))
                    .gap(px(8.0))
                    .flex()
                    .flex_col()
                    .bg(Property::from_signal(canvas_bg, |&c| Background::from(c)))
                    .child(
                        text("EXPLORER")
                            .text_size(px(11.5))
                            .font_weight(600)
                            .text_color(Property::from_signal(muted_col, |&c| c)),
                    )
                    .child(
                        text("src/components/split_pane.rs")
                            .text_size(px(13.0))
                            .text_color(Property::from_signal(fg_col, |&c| c)),
                    )
                    .child(
                        text(Property::from_signal(sidebar_px, |&w| {
                            SharedString::from(format!(
                                "Width: {:.0}px (drag <70px collapses)",
                                w.get()
                            ))
                        }))
                        .text_size(px(12.0))
                        .text_color(Property::from_signal(muted_col, |&c| c)),
                    );

                let editor = div()
                    .w_full()
                    .h_full()
                    .p(px(20.0))
                    .gap(px(10.0))
                    .flex()
                    .flex_col()
                    .bg(Property::from_signal(surface_bg, |&c| Background::from(c)))
                    .child(
                        text("Main Editor")
                            .text_size(px(18.0))
                            .font_weight(600)
                            .text_color(Property::from_signal(fg_col, |&c| c)),
                    )
                    .child(
                        text(
                            "Drag any divider handle to resize, double-click to reset, \
                             or focus a handle and use Arrow / Shift+Arrow / Home / End keys.",
                        )
                        .text_size(px(13.0))
                        .text_color(Property::from_signal(muted_col, |&c| c)),
                    );

                let terminal = div()
                    .w_full()
                    .h_full()
                    .p(px(14.0))
                    .gap(px(6.0))
                    .flex()
                    .flex_col()
                    .bg(Property::from_signal(raised_bg, |&c| Background::from(c)))
                    .child(
                        text("TERMINAL (Fixed Second)")
                            .text_size(px(11.5))
                            .font_weight(600)
                            .text_color(Property::from_signal(fg_col, |&c| c)),
                    )
                    .child(
                        text(Property::from_signal(terminal_px, |&h| {
                            SharedString::from(format!("Pinned height: {:.0}px", h.get()))
                        }))
                        .text_size(px(12.5))
                        .text_color(Property::from_signal(muted_col, |&c| c)),
                    );

                let center_and_terminal = SplitPane::new(SplitAxis::Vertical, editor, terminal)
                    .sizing(SplitSizing::FixedSecond)
                    .variant("grip")
                    .initial_size(px(180.0))
                    .size_px(terminal_px)
                    .min_first(px(120.0))
                    .min_second(px(90.0))
                    .max_second(px(360.0));

                let inspector = div()
                    .w_full()
                    .h_full()
                    .p(px(16.0))
                    .gap(px(8.0))
                    .flex()
                    .flex_col()
                    .bg(Property::from_signal(canvas_bg, |&c| Background::from(c)))
                    .child(
                        text("INSPECTOR (Ratio)")
                            .text_size(px(11.5))
                            .font_weight(600)
                            .text_color(Property::from_signal(muted_col, |&c| c)),
                    )
                    .child(
                        text(Property::from_signal(inspector_ratio, |&r| {
                            SharedString::from(format!("Center share: {:.1}%", r * 100.0))
                        }))
                        .text_size(px(13.0))
                        .text_color(Property::from_signal(fg_col, |&c| c)),
                    );

                let center_and_inspector = SplitPane::horizontal(center_and_terminal, inspector)
                    .sizing(SplitSizing::Ratio)
                    .initial_ratio(0.72)
                    .ratio(inspector_ratio)
                    .min_first(px(280.0))
                    .min_second(px(180.0));

                let workspace = SplitPane::horizontal(sidebar, center_and_inspector)
                    .sizing(SplitSizing::FixedFirst)
                    .initial_size(px(230.0))
                    .size_px(sidebar_px)
                    .collapsible_first(true)
                    .collapsed_first(sidebar_collapsed)
                    .min_first(px(140.0))
                    .max_first(px(420.0))
                    .min_second(px(320.0));

                provide_theme(
                    runtime,
                    div()
                        .w_full()
                        .h_full()
                        .flex()
                        .flex_col()
                        .items_stretch()
                        .bg(Property::from_signal(surface_bg, |&c| Background::from(c)))
                        .child(title_bar)
                        .child(
                            div()
                                .flex_1()
                                .w_full()
                                .min_h(px(0.0))
                                .border_t(px(1.0))
                                .border_top_style(BorderStyle::Solid)
                                .border_top_color(Property::from_signal(border_col, |&c| c))
                                .child(workspace),
                        ),
                )
            })
        })?;
        Ok(())
    })
}
