//! Interactive DataTable Studio showcasing virtualized 250-row rendering, sortable &
//! drag-resizable columns, custom status Tag cells, tri-state bulk selection, density
//! variants, zebra striping, search filtering, and light/dark mode switching.
use std::collections::BTreeSet;

use anyhow::Result;
use solor::{
    IntoElement, Rgba, SharedString, Styled, component, div, px,
    style::{Background, Property},
    text,
    text::TextInputState,
};
use solor_neutral::NeutralTheme;
use solor_platform::{WindowOptions, run_window};
use solor_widgets::{
    BuiltinIcon, Button, ScrollArea, Table, TableAlign, TableColumn, TableRow, TableSelectionMode,
    TableSort, Tag, TextInput, ThemePalette, WidgetThemeRuntime, provide_widget_theme,
};

#[derive(Clone, Copy, PartialEq, Eq)]
struct StudioState {
    dark: bool,
    striped: bool,
    column_borders: bool,
    checkable: bool,
    disabled: bool,
    density: usize,
}

impl Default for StudioState {
    fn default() -> Self {
        Self {
            dark: false,
            striped: true,
            column_borders: true,
            checkable: true,
            disabled: false,
            density: 1,
        }
    }
}

fn palette_color(
    runtime: WidgetThemeRuntime,
    pick: fn(&ThemePalette) -> Rgba,
    cx: &mut solor::Context<'_>,
) -> solor::Signal<Rgba> {
    cx.derived(move |r| Ok(pick(&r.read(runtime.state_signal())?.theme.palette())))
        .expect("palette color signal")
}

fn build_services_dataset() -> Vec<TableRow> {
    let regions = ["us-west-2", "us-east-1", "eu-central-1", "ap-northeast-1"];
    let statuses = ["Healthy", "Degraded", "Healthy", "Offline", "Healthy"];
    let tiers = ["Edge", "Core", "Compute", "Storage", "Ingress"];

    (1..=250)
        .map(|i| {
            let id = format!("svc-{i:03}");
            let name = format!("{} Cluster #{i:03}", tiers[i % tiers.len()]);
            let region = regions[i % regions.len()];
            let status = statuses[i % statuses.len()];
            let latency = format!("{}ms", 8 + ((i * 17) % 180));
            let cpu = format!("{}%", 12 + ((i * 23) % 85));
            let pods = format!("{}", 2 + (i % 24));
            TableRow::new(id, [name, region.into(), status.into(), latency, cpu, pods])
                .disabled(i % 25 == 0)
        })
        .collect()
}

fn service_columns() -> Vec<TableColumn> {
    vec![
        TableColumn::new("name", "Service")
            .width(px(210.0))
            .min_width(px(130.0))
            .max_width(px(360.0))
            .flex(1.0)
            .sortable(true),
        TableColumn::new("region", "Region")
            .width(px(155.0))
            .min_width(px(105.0))
            .sortable(true),
        TableColumn::new("status", "Status")
            .width(px(115.0))
            .min_width(px(90.0))
            .sortable(true),
        TableColumn::new("latency", "P95 Latency")
            .width(px(110.0))
            .min_width(px(80.0))
            .align(TableAlign::Right)
            .sortable(true),
        TableColumn::new("cpu", "CPU")
            .width(px(90.0))
            .min_width(px(70.0))
            .align(TableAlign::Right)
            .sortable(true),
        TableColumn::new("pods", "Pods")
            .width(px(85.0))
            .min_width(px(64.0))
            .align(TableAlign::Right)
            .sortable(true),
    ]
}

fn main() -> Result<()> {
    let ui = solor::Ui::new();
    run_window(
        WindowOptions::new("Solor DataTable Studio").size(px(980.0), px(700.0)),
        ui,
        component(|cx| {
            let runtime = WidgetThemeRuntime::new(cx, NeutralTheme::light());
            let studio = cx.signal(StudioState::default());

            let canvas_bg = palette_color(runtime, |p| p.canvas, cx);
            let surface_bg = palette_color(runtime, |p| p.surface, cx);
            let border_col = palette_color(runtime, |p| p.border, cx);
            let fg_col = palette_color(runtime, |p| p.foreground, cx);
            let muted_col = palette_color(runtime, |p| p.foreground_muted, cx);

            let all_rows = build_services_dataset();
            let search_state = cx.signal(TextInputState::new(""));
            let filtered_rows = cx
                .derived(move |r| {
                    let q = r.read(search_state)?.text().trim().to_ascii_lowercase();
                    if q.is_empty() {
                        return Ok(all_rows.clone());
                    }
                    Ok(all_rows
                        .iter()
                        .filter(|row| {
                            row.cells
                                .iter()
                                .any(|cell| cell.to_ascii_lowercase().contains(&q))
                        })
                        .cloned()
                        .collect())
                })
                .expect("filtered rows");

            let selected_ids = cx.signal(vec![SharedString::from("svc-001")]);
            let checked_ids = cx.signal(BTreeSet::from([
                SharedString::from("svc-001"),
                SharedString::from("svc-003"),
            ]));
            let sort_sig = cx.signal(Some(TableSort::asc("name")));
            let status_msg = cx.signal(SharedString::from(
                "Click headers to sort, drag column edges to resize, Space/Enter/Shift+Click to select.",
            ));

            let is_disabled = Property::from_signal(studio, |s| s.disabled);
            let is_striped = Property::from_signal(studio, |s| s.striped);
            let density_key = cx
                .derived(move |r| Ok(vec![r.read(studio)?.density]))
                .expect("density key");

            let status_summary = cx
                .derived(move |r| {
                    let sel = r.read(selected_ids)?;
                    let chk = r.read(checked_ids)?;
                    let msg = r.read(status_msg)?;
                    Ok(SharedString::from(format!(
                        "Selected: {}  |  Checked: {}  |  {}",
                        sel.len(),
                        chk.len(),
                        msg
                    )))
                })
                .expect("table summary");

            let density_label = cx
                .derived(move |r| {
                    Ok(SharedString::from(match r.read(studio)?.density {
                        0 => "Density: Compact",
                        2 => "Density: Comfortable",
                        _ => "Density: Default",
                    }))
                })
                .expect("density label");

            let body = div()
                .flex()
                .flex_col()
                .items_stretch()
                .p(px(24.0))
                .gap(px(16.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(12.0))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    text("DataTable Studio")
                                        .text_size(px(22.0))
                                        .font_weight(600),
                                )
                                .child(
                                    text("250 virtualized rows, sticky sortable & drag-resizable columns, tri-state checking, and custom Tag cells.")
                                        .text_size(px(13.0))
                                        .text_color(Property::from_signal(muted_col, |&c| c)),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .gap(px(8.0))
                                .child(Button::new("Density").on_press(move |cx| {
                                    cx.update_in_place(studio, |s| s.density = (s.density + 1) % 3)
                                }))
                                .child(Button::new("Toggle Stripes").on_press(move |cx| {
                                    cx.update_in_place(studio, |s| s.striped = !s.striped)
                                }))
                                .child(Button::new("Toggle Disable").on_press(move |cx| {
                                    cx.update_in_place(studio, |s| s.disabled = !s.disabled)
                                }))
                                .child(Button::new("Theme").on_press(move |cx| {
                                    let dark = !cx.read(studio)?.dark;
                                    cx.update_in_place(studio, |s| s.dark = dark)?;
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
                        .flex()
                        .flex_col()
                        .items_stretch()
                        .p(px(16.0))
                        .gap(px(12.0))
                        .rounded(px(12.0))
                        .border(px(1.0))
                        .border_color(Property::from_signal(border_col, |&c| c))
                        .bg(Property::from_signal(surface_bg, |&c| Background::from(c)))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap(px(12.0))
                                .child(
                                    TextInput::new(search_state)
                                        .placeholder("Filter services, regions, or status...")
                                        .search_icon()
                                        .clearable(true),
                                )
                                .child(
                                    text(Property::from_signal(density_label, Clone::clone))
                                        .text_size(px(12.5))
                                        .text_color(Property::from_signal(muted_col, |&c| c)),
                                ),
                        )
                        .child(
                            div().keyed_children(density_key, {
                                let all_cols = service_columns();
                                move |density| {
                                    let variant = match density {
                                        0 => "compact",
                                        2 => "comfortable",
                                        _ => "default",
                                    };
                                    Table::new(all_cols.clone(), filtered_rows)
                                        .accessible_label("Service fleet")
                                        .variant(variant)
                                        .w(px(900.0))
                                        .h(px(400.0))
                                        .striped(is_striped.clone())
                                        .column_borders(true)
                                        .resizable_columns(true)
                                        .selection_mode(TableSelectionMode::Multiple)
                                        .selected_ids(selected_ids)
                                        .checked_ids(checked_ids)
                                        .sort(sort_sig)
                                        .disabled(is_disabled.clone())
                                        .render_cell(|cell, _| {
                                            if cell.column_id == "status" {
                                                let (variant, icon) = match cell.text.as_str() {
                                                    "Healthy" => {
                                                        ("success", BuiltinIcon::CircleCheck)
                                                    }
                                                    "Degraded" => {
                                                        ("warning", BuiltinIcon::CircleAlert)
                                                    }
                                                    _ => ("error", BuiltinIcon::CircleX),
                                                };
                                                Tag::new(cell.text.clone())
                                                    .variant(variant)
                                                    .icon(icon)
                                                    .pill(true)
                                                    .into_element()
                                            } else {
                                                text(cell.text.clone()).truncate().into_element()
                                            }
                                        })
                                        .on_sort_change(move |next, cx| cx.set(sort_sig, next))
                                        .on_selection_change(move |ids, cx| {
                                            cx.set(selected_ids, ids)
                                        })
                                        .on_check_change(move |ids, cx| cx.set(checked_ids, ids))
                                        .on_activate(move |id, cx| {
                                            cx.set(
                                                status_msg,
                                                SharedString::from(format!("Activated: {id}")),
                                            )
                                        })
                                        .on_context_menu(move |ev, cx| {
                                            cx.set(
                                                status_msg,
                                                SharedString::from(format!(
                                                    "Context menu on {} (row {})",
                                                    ev.row_id, ev.row_index
                                                )),
                                            )
                                        })
                                }
                            }),
                        )
                        .child(
                            text(Property::from_signal(status_summary, Clone::clone))
                                .text_size(px(12.5))
                                .text_color(Property::from_signal(muted_col, |&c| c)),
                        ),
                );

            provide_widget_theme(
                runtime,
                div()
                    .w_full()
                    .h_full()
                    .bg(Property::from_signal(canvas_bg, |&c| Background::from(c)))
                    .text_color(Property::from_signal(fg_col, |&c| c))
                    .child(ScrollArea::new(body).w_full().h_full()),
            )
        }),
    )
}
