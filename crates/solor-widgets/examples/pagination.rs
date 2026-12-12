//! Interactive `Pagination` studio paired with a paginated `Table`.
use anyhow::Result;
use solor::{
    Rgba, SharedString, Styled, Ui, component, div, px,
    style::{Background, Property},
    text,
};
use solor_neutral::NeutralTheme;
use solor_platform::{WindowOptions, run_window};
use solor_widgets::{
    Button, ControlSize, Pagination, ScrollArea, ScrollAreaAxis, Switch, Table, TableAlign,
    TableColumn, TableRow, ThemePalette, WidgetThemeRuntime, provide_widget_theme,
};

fn palette_color(
    runtime: WidgetThemeRuntime,
    pick: fn(&ThemePalette) -> Rgba,
    cx: &mut solor::Context<'_>,
) -> solor::Signal<Rgba> {
    cx.derived(move |r| Ok(pick(&r.read(runtime.state_signal())?.theme.palette())))
        .expect("palette color signal")
}

fn build_dataset(count: usize) -> Vec<TableRow> {
    let services = [
        "edge-gateway",
        "billing-ledger",
        "session-cache",
        "search-indexer",
        "media-transcoder",
        "notify-dispatcher",
        "analytics-ingest",
    ];
    let regions = ["us-east-1", "eu-central-1", "ap-northeast-1", "us-west-2"];
    let statuses = ["Healthy", "Degraded", "Healthy", "Draining", "Healthy"];

    (0..count)
        .map(|i| {
            let service = format!("{}-{:03}", services[i % services.len()], i + 1);
            let region = regions[(i * 3) % regions.len()];
            let latency = format!("{} ms", 14 + (i * 17) % 140);
            let status = statuses[(i + i / 5) % statuses.len()];
            TableRow::new(
                format!("row-{i}"),
                [service, region.into(), latency, status.into()],
            )
        })
        .collect()
}

fn studio_card(
    title: &'static str,
    runtime: WidgetThemeRuntime,
    content: impl solor::IntoElement + 'static,
) -> impl solor::IntoElement {
    component(move |cx| {
        let card_bg = palette_color(runtime, |p| p.surface, cx);
        let card_border = palette_color(runtime, |p| p.border, cx);
        let title_fg = palette_color(runtime, |p| p.foreground, cx);

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .p(px(16.0))
            .rounded(px(10.0))
            .border(px(1.0))
            .border_color(Property::from_signal(card_border, |&c| c))
            .bg(Property::from_signal(card_bg, |&c| Background::from(c)))
            .child(
                text(title)
                    .text_size(px(14.0))
                    .font_weight(600)
                    .text_color(Property::from_signal(title_fg, |&c| c)),
            )
            .child(content)
    })
}

fn main() -> Result<()> {
    let options = WindowOptions::new("Solor Pagination Studio").size(px(1020.0), px(780.0));

    run_window(
        options,
        Ui::new(),
        component(|cx| {
            let runtime = WidgetThemeRuntime::new(cx, NeutralTheme::light());
            let dark_mode = cx.signal(false);

            let dataset = build_dataset(248);
            let total_items = dataset.len();
            let current_page = cx.signal(1usize);
            let page_size = cx.signal(5usize);
            let variant_page = cx.signal(4usize);
            let simple_page = cx.signal(2usize);
            let single_page_hidden = cx.signal(true);
            let small_item_count = cx
                .derived(move |r| {
                    if *r.read(single_page_hidden)? {
                        Ok(6usize)
                    } else {
                        Ok(24usize)
                    }
                })
                .expect("small item count");

            let visible_rows = cx
                .derived(move |r| {
                    let size = (*r.read(page_size)?).max(1);
                    let total_pages = total_items.div_ceil(size).max(1);
                    let page = (*r.read(current_page)?).clamp(1, total_pages);
                    let start = (page - 1) * size;
                    let end = (start + size).min(total_items);
                    Ok(dataset[start..end].to_vec())
                })
                .expect("paginated rows");

            let columns = vec![
                TableColumn::new("service", "Service")
                    .width(px(240.0))
                    .min_width(px(160.0))
                    .flex(1.0),
                TableColumn::new("region", "Region").width(px(170.0)),
                TableColumn::new("latency", "P95 Latency")
                    .width(px(130.0))
                    .align(TableAlign::Right),
                TableColumn::new("status", "Status").width(px(130.0)),
            ];

            let root_bg = palette_color(runtime, |p| p.surface_sunken, cx);
            let heading_fg = palette_color(runtime, |p| p.foreground, cx);
            let muted_fg = palette_color(runtime, |p| p.foreground_secondary, cx);

            let body = div()
                .w_full()
                .flex()
                .flex_col()
                .items_stretch()
                .gap(px(16.0))
                .p(px(24.0))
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
                                    text("Pagination")
                                        .text_size(px(22.0))
                                        .font_weight(700)
                                        .text_color(Property::from_signal(heading_fg, |&c| c)),
                                )
                                .child(
                                    text("Windowed page bar, ellipsis jumps, page-size selector, quick jumper, and live table integration.")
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
                .child(studio_card(
                    "Paginated Table (248 Services)",
                    runtime,
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(12.0))
                        .child(
                            Table::new(columns, visible_rows)
                                .striped(true)
                                .w(px(936.0))
                                .h(px(210.0)),
                        )
                        .child(
                            Pagination::from_items(total_items)
                                .page(current_page)
                                .page_size(page_size)
                                .page_size_options([5, 10, 20, 50])
                                .show_edges(true)
                                .show_total(true)
                                .show_quick_jumper(true),
                        ),
                ))
                .child(studio_card(
                    "Variants (default, outlined, ghost, pill)",
                    runtime,
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(12.0))
                        .child(
                            Pagination::new(24)
                                .page(variant_page)
                                .variant("default")
                                .show_edges(true),
                        )
                        .child(
                            Pagination::new(24)
                                .page(variant_page)
                                .variant("outlined")
                                .show_edges(true),
                        )
                        .child(
                            Pagination::new(24)
                                .page(variant_page)
                                .variant("ghost"),
                        )
                        .child(
                            Pagination::new(24)
                                .page(variant_page)
                                .variant("pill"),
                        ),
                ))
                .child(studio_card(
                    "Sizes & Modes (Sm, Md, Lg, Simple, Hide On Single Page)",
                    runtime,
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(12.0))
                        .child(
                            Pagination::new(16)
                                .default_page(5)
                                .size(ControlSize::Sm)
                                .variant("outlined"),
                        )
                        .child(
                            Pagination::new(16)
                                .default_page(5)
                                .size(ControlSize::Md)
                                .variant("outlined"),
                        )
                        .child(
                            Pagination::new(16)
                                .default_page(5)
                                .size(ControlSize::Lg)
                                .variant("outlined"),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(24.0))
                                .child(Pagination::new(12).page(simple_page).simple(true))
                                .child(Pagination::new(6).default_page(2).disabled(true)),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(12.0))
                                .child(
                                    Button::new(Property::from_signal(
                                        single_page_hidden,
                                        |&single| {
                                            SharedString::from(if single {
                                                "Expand to 24 items"
                                            } else {
                                                "Shrink to 6 items"
                                            })
                                        },
                                    ))
                                    .on_press(move |cx| {
                                        cx.update_in_place(single_page_hidden, |v| *v = !*v)
                                    }),
                                )
                                .child(
                                    Pagination::from_items(Property::from_signal(
                                        small_item_count,
                                        |&n| n,
                                    ))
                                    .default_page_size(10)
                                    .hide_on_single_page(true)
                                    .show_total(true),
                                ),
                        ),
                ));

            provide_widget_theme(
                runtime,
                div()
                    .w_full()
                    .h_full()
                    .bg(Property::from_signal(root_bg, |&c| Background::from(c)))
                    .child(
                        ScrollArea::new(body)
                            .axis(ScrollAreaAxis::Vertical)
                            .w_full()
                            .h_full(),
                    ),
            )
        }),
    )
}
