//! Interactive ReorderableList Studio showcasing playlist queue reordering, variable row
//! heights, drag handles, handle-only / disabled toggles, and dark mode support.
use std::collections::HashMap;

use anyhow::Result;
use solor::{
    Rgba, SharedString, Styled, Ui, component, div, px, rgb,
    style::{Background, Property},
    text,
};
use solor_neutral::NeutralTheme;
use solor_platform::{WindowOptions, run_window};
use solor_widgets::{
    ReorderEvent, ReorderState, ReorderableList, Switch, ThemePalette, WidgetThemeRuntime,
    apply_reorder, provide_widget_theme,
};

#[derive(Clone, Copy)]
struct TrackMeta {
    number_accent: u32,
    title: &'static str,
    artist: &'static str,
    duration: &'static str,
    subtitle: Option<&'static str>,
}

fn palette_color(
    runtime: WidgetThemeRuntime,
    pick: fn(&ThemePalette) -> Rgba,
    cx: &mut solor::Context<'_>,
) -> solor::Signal<Rgba> {
    cx.derived(move |r| Ok(pick(&r.read(runtime.state_signal())?.theme.palette())))
        .expect("palette color signal")
}

fn main() -> Result<()> {
    let options = WindowOptions::new("Solor ReorderableList Studio").size(px(760.0), px(780.0));

    let tracks = [
        ("t0", 0x526d91, "Soft focus", "North Coast", "3:42", None),
        ("t1", 0x528078, "Morning tide", "Low Season", "4:15", None),
        (
            "t2",
            0xa47867,
            "A little further",
            "Paper Planes",
            "6:18",
            Some("Extended studio session (variable row height)"),
        ),
        ("t3", 0x526d91, "Blue hour", "Slow Company", "3:58", None),
        ("t4", 0x528078, "Open windows", "Daylight", "4:04", None),
        ("t5", 0xa47867, "In between", "The Quiet Room", "3:29", None),
        ("t6", 0x526d91, "Stay awhile", "North Coast", "4:46", None),
        ("t7", 0x528078, "Homeward", "Paper Planes", "3:51", None),
        ("t8", 0xa47867, "Golden", "Low Season", "4:12", None),
        ("t9", 0x526d91, "After the rain", "Daylight", "5:03", None),
    ];

    let catalog: HashMap<SharedString, TrackMeta> = tracks
        .iter()
        .map(|&(id, accent, title, artist, dur, sub)| {
            (
                SharedString::from(id),
                TrackMeta {
                    number_accent: accent,
                    title,
                    artist,
                    duration: dur,
                    subtitle: sub,
                },
            )
        })
        .collect();
    let initial_ids: Vec<SharedString> = tracks
        .iter()
        .map(|&(id, ..)| SharedString::from(id))
        .collect();

    run_window(
        options,
        Ui::new(),
        component(move |cx| {
            let runtime = WidgetThemeRuntime::new(cx, NeutralTheme::light());
            let dark_mode = cx.signal(false);
            let enabled = cx.signal(true);
            let handle_only = cx.signal(false);
            let order_state = ReorderState::new(cx);
            let item_ids = cx.signal(initial_ids.clone());
            let status = cx.signal(SharedString::from(
                "Drag a row or grip handle, or focus a row and press Alt+Up / Alt+Down.",
            ));

            let root_bg = palette_color(runtime, |p| p.surface_sunken, cx);
            let card_bg = palette_color(runtime, |p| p.surface, cx);
            let heading_fg = palette_color(runtime, |p| p.foreground, cx);
            let muted_fg = palette_color(runtime, |p| p.foreground_secondary, cx);
            let border_col = palette_color(runtime, |p| p.border, cx);

            let catalog_for_reorder = catalog.clone();
            let catalog_for_rows = catalog.clone();

            let dragged_sig = order_state.dragged_item_signal();
            let dragged_label = cx
                .derived(move |r| {
                    Ok(match r.read(dragged_sig)? {
                        Some(id) => SharedString::from(format!("Dragging: {id}")),
                        None => SharedString::from("Idle"),
                    })
                })
                .expect("drag status");

            let body = div()
                .w_full()
                .h_full()
                .flex()
                .flex_col()
                .gap(px(14.0))
                .p(px(24.0))
                .bg(Property::from_signal(root_bg, |&c| Background::from(c)))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(4.0))
                                .child(
                                    text("ReorderableList")
                                        .text_size(px(22.0))
                                        .font_weight(700)
                                        .text_color(Property::from_signal(heading_fg, |&c| c)),
                                )
                                .child(
                                    text(Property::from_signal(status, Clone::clone))
                                        .text_size(px(13.0))
                                        .text_color(Property::from_signal(muted_fg, |&c| c)),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    text("Dark mode")
                                        .text_size(px(13.0))
                                        .text_color(Property::from_signal(muted_fg, |&c| c)),
                                )
                                .child(Switch::new(dark_mode).on_change(move |dark, cx| {
                                    cx.set(dark_mode, dark)?;
                                    runtime.set(
                                        cx,
                                        if dark {
                                            NeutralTheme::dark()
                                        } else {
                                            NeutralTheme::light()
                                        },
                                    )
                                })),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(px(12.0))
                        .px(px(14.0))
                        .py(px(10.0))
                        .rounded(px(10.0))
                        .border(px(1.0))
                        .border_color(Property::from_signal(border_col, |&c| c))
                        .bg(Property::from_signal(card_bg, |&c| Background::from(c)))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(16.0))
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(8.0))
                                        .child(
                                            text("Reorder enabled").text_size(px(12.5)).text_color(
                                                Property::from_signal(heading_fg, |&c| c),
                                            ),
                                        )
                                        .child(
                                            Switch::new(enabled)
                                                .on_change(move |v, cx| cx.set(enabled, v)),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(8.0))
                                        .child(
                                            text("Handle only").text_size(px(12.5)).text_color(
                                                Property::from_signal(heading_fg, |&c| c),
                                            ),
                                        )
                                        .child(
                                            Switch::new(handle_only)
                                                .on_change(move |v, cx| cx.set(handle_only, v)),
                                        ),
                                ),
                        )
                        .child(
                            text(Property::from_signal(dragged_label, Clone::clone))
                                .text_size(px(12.5))
                                .font_weight(500)
                                .text_color(Property::from_signal(muted_fg, |&c| c)),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .min_h(px(0.0))
                        .w_full()
                        .rounded(px(12.0))
                        .border(px(1.0))
                        .border_color(Property::from_signal(border_col, |&c| c))
                        .bg(Property::from_signal(card_bg, |&c| Background::from(c)))
                        .p(px(8.0))
                        .child(
                            ReorderableList::new(order_state, item_ids, move |id, row_ctx| {
                                let meta = &catalog_for_rows[id];
                                let idx_sig = row_ctx.index_signal();
                                let row_h = if meta.subtitle.is_some() { 90.0 } else { 72.0 };
                                let mut info = div()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .flex()
                                    .flex_col()
                                    .gap(px(3.0))
                                    .child(
                                        text(meta.title)
                                            .text_size(px(14.0))
                                            .font_weight(600)
                                            .text_color(Property::from_signal(heading_fg, |&c| c)),
                                    )
                                    .child(
                                        text(meta.artist)
                                            .text_size(px(12.5))
                                            .text_color(Property::from_signal(muted_fg, |&c| c)),
                                    );
                                if let Some(sub) = meta.subtitle {
                                    info = info.child(
                                        text(sub)
                                            .text_size(px(11.5))
                                            .text_color(Property::from_signal(muted_fg, |&c| c)),
                                    );
                                }

                                div()
                                    .w_full()
                                    .h(px(row_h))
                                    .px(px(14.0))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(12.0))
                                    .child(
                                        div()
                                            .w(px(40.0))
                                            .h(px(40.0))
                                            .flex_shrink(0.0)
                                            .rounded(px(8.0))
                                            .bg(Background::from(rgb(meta.number_accent)))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .child(
                                                text(Property::from_signal(idx_sig, |&i| {
                                                    SharedString::from(format!("{:02}", i + 1))
                                                }))
                                                .text_size(px(13.0))
                                                .font_weight(600)
                                                .text_color(rgb(0xffffff)),
                                            ),
                                    )
                                    .child(info)
                                    .child(
                                        text(meta.duration)
                                            .text_size(px(12.5))
                                            .text_color(Property::from_signal(muted_fg, |&c| c)),
                                    )
                                    .child(
                                        row_ctx
                                            .default_handle()
                                            .accessible_label(format!("Reorder {}", meta.title)),
                                    )
                            })
                            .enabled(enabled)
                            .handle_only(handle_only)
                            .on_reorder(
                                move |ev: ReorderEvent, cx| {
                                    let title = catalog_for_reorder[&ev.id].title;
                                    cx.update_in_place(item_ids, |list| {
                                        apply_reorder(list, ev.from, ev.to);
                                    })?;
                                    cx.set(
                                        status,
                                        SharedString::from(format!(
                                            "Moved \"{title}\" from position {} to {}",
                                            ev.from + 1,
                                            ev.to + 1
                                        )),
                                    )
                                },
                            ),
                        ),
                );

            provide_widget_theme(runtime, body)
        }),
    )
}
