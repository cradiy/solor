//! Interactive Dialog, AlertDialog, and Popover showcase studio.
use anyhow::Result;
use solor::{
    OverlayAlignment, OverlayPlacement, Rgba, SharedString, Styled, component, div, px,
    style::{Background, Property},
    text,
    text::TextInputState,
};
use solor_platform::{WindowOptions, run_window};
use solor_widgets::{
    AlertDialog, BuiltinIcon, Button, Checkbox, ControlSize, Dialog, Popover, ResolveContext,
    ScrollArea, TextInput, ThemeRuntime, ThemeStore, Token, default_theme, provide_theme,
};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct StudioState {
    dark: bool,
    filter_drafts: bool,
    filter_shared: bool,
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

        let studio = cx.signal(StudioState {
            dark: false,
            filter_drafts: true,
            filter_shared: false,
        });
        let edit_open = cx.signal(false);
        let wide_open = cx.signal(false);
        let delete_open = cx.signal(false);
        let project_name = cx.signal(TextInputState::new("Solor Desktop"));
        let status = cx.signal(SharedString::from("Idle"));

        let canvas_bg = token_color(runtime, "canvas", cx);
        let surface_bg = token_color(runtime, "surface", cx);
        let fg_col = token_color(runtime, "foreground", cx);
        let muted_col = token_color(runtime, "foreground_muted", cx);
        let border_col = token_color(runtime, "edge_subtle", cx);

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

        let status_line = cx
            .derived(move |r| {
                let st = r.read(status)?;
                let s = *r.read(studio)?;
                Ok(SharedString::from(format!(
                    "Status: {st}  |  Filters: drafts={}, shared={}",
                    s.filter_drafts, s.filter_shared
                )))
            })
            .expect("status readout");

        let dialogs_card = card(
            "Modal Dialogs & AlertDialogs",
            "Backdrop scrim, focus trapping, scrollable body, safe destructive defaults, and focus restoration.",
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
                    Button::new("Edit Project Settings")
                        .variant("primary")
                        .on_press(move |cx| cx.set(edit_open, true)),
                )
                .child(
                    Button::new("Open Wide License Dialog")
                        .on_press(move |cx| cx.set(wide_open, true)),
                )
                .child(
                    Button::new("Delete Workspace")
                        .variant("destructive")
                        .on_press(move |cx| cx.set(delete_open, true)),
                ),
        )
        .child(
            text(Property::from_signal(status_line, Clone::clone))
                .text_size(px(12.5))
                .text_color(Property::from_signal(muted_col, |&c| c)),
        );

        let popovers_card = card(
            "Anchored Popovers",
            "Non-modal floating panels anchored cleanly with auto-flip, custom triggers, and Escape/outside dismissal.",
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
                    Popover::new("Filter Items", move |trigger| {
                        let drafts_prop = Property::from_signal(studio, |s| s.filter_drafts);
                        let shared_prop = Property::from_signal(studio, |s| s.filter_shared);
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(10.0))
                            .child(
                                Checkbox::new(drafts_prop)
                                    .label("Include drafts")
                                    .on_change(move |v, cx| {
                                        cx.update_in_place(studio, |s| s.filter_drafts = v)
                                    }),
                            )
                            .child(
                                Checkbox::new(shared_prop)
                                    .label("Shared only")
                                    .on_change(move |v, cx| {
                                        cx.update_in_place(studio, |s| s.filter_shared = v)
                                    }),
                            )
                            .child(
                                div().flex().justify_end().child(
                                    Button::new("Done")
                                        .variant("primary")
                                        .size(ControlSize::Sm)
                                        .on_press(move |cx| trigger.close(cx)),
                                ),
                            )
                    })
                    .trigger_icon(BuiltinIcon::Search)
                    .title("Filter Results")
                    .description("Adjust active list visibility filters.")
                    .show_close_button(true),
                )
                .child(
                    Popover::custom(
                        move |trigger| {
                            Button::new("Compact Info")
                                .variant("text")
                                .selected(Property::from_signal(trigger.open(), |&v| v))
                                .on_press(move |cx| trigger.toggle(cx))
                        },
                        move |_| {
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(6.0))
                                .child(text("Viewport-aware placement").font_weight(600))
                                .child(
                                    text("Automatically flips edge and stays inside viewport bounds.")
                                        .text_size(px(12.5)),
                                )
                        },
                    )
                    .variant("compact")
                    .placement(OverlayPlacement::Right)
                    .alignment(OverlayAlignment::Center),
                ),
        );

        let edit_dialog = Dialog::new(edit_open)
            .title("Project Settings")
            .description("Update metadata for this workspace before publishing.")
            .body(move || {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(text("Project Name").text_size(px(13.0)).font_weight(500))
                    .child(
                        TextInput::new(project_name)
                            .full_width(true)
                            .auto_focus(true),
                    )
            })
            .footer(move || {
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(Button::new("Cancel").on_press(move |cx| {
                        cx.set(edit_open, false)?;
                        cx.set(status, SharedString::from("Cancelled edit"))
                    }))
                    .child(
                        Button::new("Save Changes")
                            .variant("primary")
                            .on_press(move |cx| {
                                cx.set(edit_open, false)?;
                                cx.set(status, SharedString::from("Saved project settings"))
                            }),
                    )
            });

        let wide_dialog = Dialog::new(wide_open)
            .variant("wide")
            .max_height(px(340.0))
            .title("Scrollable Terms & Details")
            .description("Demonstrates constrained max_height with scrollable body and fixed footer.")
            .body(move || {
                let mut rows = div().flex().flex_col().gap(px(8.0));
                for idx in 1..=14 {
                    rows = rows.child(
                        text(format!("Clause {idx}: Modal focus trap isolates Tab navigation inside the dialog while background interactions remain blocked."))
                            .text_size(px(13.0)),
                    );
                }
                rows
            })
            .footer(move || {
                Button::new("Close").variant("primary").on_press(move |cx| cx.set(wide_open, false))
            });

        let alert_dialog = AlertDialog::new(delete_open, "Delete Workspace?")
            .description(
                "This permanently removes all staged workspace settings and cannot be undone.",
            )
            .confirm_label("Delete")
            .cancel_label("Keep Workspace")
            .destructive(true)
            .on_confirm(move |cx| cx.set(status, SharedString::from("Workspace deleted")))
            .on_cancel(move |cx| cx.set(status, SharedString::from("Deletion cancelled")));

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
                                        text("Dialog & Popover Studio")
                                            .text_size(px(22.0))
                                            .font_weight(600),
                                    )
                                    .child(
                                        text(
                                            "Modal Dialog, AlertDialog, and anchored Popover controls.",
                                        )
                                        .text_size(px(13.5))
                                        .text_color(Property::from_signal(muted_col, |&c| c)),
                                    ),
                            )
                            .child(theme_btn),
                    )
                    .child(dialogs_card)
                    .child(popovers_card)
                    .child(edit_dialog)
                    .child(wide_dialog)
                    .child(alert_dialog),
            )
            .w_full()
            .h_full()
            .container_style(move |s| s.bg(Property::from_signal(canvas_bg, |&c| Background::from(c)))),
        )
    });

    run_window(
        WindowOptions::new("Solor Dialog & Popover Studio").size(px(900.0), px(720.0)),
        ui,
        root,
    )
}
