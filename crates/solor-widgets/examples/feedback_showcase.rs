//! Desktop showcase for Feedback & Status widgets (`Badge` & `Badged`) aligned with `gpui-fusion`.
//!
//! Run with:
//! `cargo run -p solor-widgets --example feedback_showcase`
use anyhow::Result;
use solor::{
    Rgba, SharedString, Signal, Styled, Ui, component, div, px,
    style::{Background, BorderStyle, Property},
    text,
};
use solor_platform::{WindowOptions, current_platform};
use solor_widgets::{
    Badge, BadgeCorner, BadgeHandle, Badged, Button, ControlSize, ResolveContext, ThemeRuntime,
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
    .expect("theme color signal")
}

fn main() -> Result<()> {
    current_platform()?.run(|app| {
        let options = WindowOptions::new("Solor Feedback & Status Showcase")
            .app_id("solor.widgets.feedback_showcase")
            .without_decorations()
            .size(px(880.0), px(560.0))
            .min_size(px(560.0), px(420.0));

        app.open_window_with(options, Ui::new(), |win_handle| {
            let handle_ui = win_handle;
            component(move |cx| {
                let store = ThemeStore::new(default_theme(), "light").expect("default theme");
                let runtime = ThemeRuntime::new(cx, store, "neutral").expect("theme runtime");

                let dark_mode = cx.signal(false);
                let unread_count = cx.signal(4u64);
                let dismissed_total = cx.signal(0u64);

                let inbox_handle = BadgeHandle::new(cx);
                let updates_handle = BadgeHandle::new(cx);
                let beta_handle = BadgeHandle::new(cx);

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
                        text("Feedback & Status Showcase")
                            .text_size(px(13.5))
                            .font_weight(600)
                            .text_color(Property::from_signal(fg_col, |&c| c)),
                    )
                    .trailing(theme_btn);

                let variant_row = div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(10.0))
                    .child(Badge::text("Default"))
                    .child(Badge::text("Success").variant("success"))
                    .child(Badge::text("Warning").variant("warning"))
                    .child(Badge::text("Error").variant("error"))
                    .child(Badge::text("Info").variant("info"))
                    .child(Badge::text("BETA").variant("accent"))
                    .child(Badge::text("Neutral").variant("neutral"))
                    .child(Badge::dot())
                    .child(Badge::dot().variant("success"))
                    .child(Badge::dot().variant("warning"))
                    .child(Badge::dot().variant("error"));

                let overlay_row = div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(16.0))
                    .child(Badged::new(
                        Button::new("Inbox").on_press(move |cx| {
                            cx.update_in_place(unread_count, |n| *n += 1)
                        }),
                        Badge::count(unread_count).variant("error"),
                    ))
                    .child(Button::new("-1").size(ControlSize::Sm).on_press(move |cx| {
                        cx.update_in_place(unread_count, |n| *n = n.saturating_sub(1))
                    }))
                    .child(
                        Button::new("Set 128")
                            .size(ControlSize::Sm)
                            .on_press(move |cx| cx.set(unread_count, 128)),
                    )
                    .child(
                        Button::new("Clear")
                            .size(ControlSize::Sm)
                            .variant("text")
                            .on_press(move |cx| cx.set(unread_count, 0)),
                    )
                    .child(
                        Badged::new(
                            Button::new("Live"),
                            Badge::dot().variant("success"),
                        )
                        .corner(BadgeCorner::BottomRight)
                        .offset(px(-2.0), px(-2.0)),
                    )
                    .child(
                        Badged::new(
                            Button::new("Preview"),
                            Badge::text("v0.1").variant("info"),
                        )
                        .corner(BadgeCorner::TopLeft)
                        .offset(px(-6.0), px(-6.0)),
                    );

                let dismissible_row = div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(18.0))
                    .child(Badged::new(
                        Button::new("Messages"),
                        Badge::count(12u64)
                            .variant("error")
                            .dismissible(true)
                            .handle(inbox_handle.clone())
                            .on_dismiss(move |cx| {
                                cx.update_in_place(dismissed_total, |n| *n += 1)
                            }),
                    ))
                    .child(Badged::new(
                        Button::new("Updates"),
                        Badge::count(128u64)
                            .dismissible(true)
                            .handle(updates_handle.clone())
                            .on_dismiss(move |cx| {
                                cx.update_in_place(dismissed_total, |n| *n += 1)
                            }),
                    ))
                    .child(Badged::new(
                        Button::new("Release"),
                        Badge::text("NEW")
                            .variant("accent")
                            .dismissible(true)
                            .handle(beta_handle.clone())
                            .on_dismiss(move |cx| {
                                cx.update_in_place(dismissed_total, |n| *n += 1)
                            }),
                    ))
                    .child(
                        Button::new("Reset Badges")
                            .size(ControlSize::Sm)
                            .on_press(move |cx| {
                                inbox_handle.reset(cx)?;
                                updates_handle.reset(cx)?;
                                beta_handle.reset(cx)
                            }),
                    );

                let content = div()
                    .flex_1()
                    .w_full()
                    .p(px(28.0))
                    .gap(px(20.0))
                    .flex()
                    .flex_col()
                    .bg(Property::from_signal(surface_bg, |&c| Background::from(c)))
                    .child(
                        text("Badge Variants & Dots")
                            .text_size(px(16.0))
                            .font_weight(600)
                            .text_color(Property::from_signal(fg_col, |&c| c)),
                    )
                    .child(variant_row)
                    .child(
                        text("Badged Corner Overlays & Reactive Counts")
                            .text_size(px(16.0))
                            .font_weight(600)
                            .text_color(Property::from_signal(fg_col, |&c| c)),
                    )
                    .child(overlay_row)
                    .child(
                        text("Drag-to-Dismiss with Elastic Tether")
                            .text_size(px(16.0))
                            .font_weight(600)
                            .text_color(Property::from_signal(fg_col, |&c| c)),
                    )
                    .child(
                        text(Property::from_signal(dismissed_total, |&count| {
                            SharedString::from(format!(
                                "Drag any badge below past 72px (or flick) to dismiss; release early to snap back. Dismissed count: {count}"
                            ))
                        }))
                        .text_size(px(13.0))
                        .text_color(Property::from_signal(muted_col, |&c| c)),
                    )
                    .child(dismissible_row);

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
