//! Virtualized Signals inspector tab with write/subscriber counts and refresh-source highlighting.
use solor::{
    Context, InspectorSignalInfo, IntoElement, SharedString, Signal, Styled, component, div, px,
    style::{Cursor, Property},
    text, uniform_list,
};
use solor_widgets::TextInput;

use crate::{palette::InspectorPalette, state::InspectorController, styled_scrollbar};

const SIGNAL_ROW_HEIGHT: f32 = 24.0;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct SignalRowItem {
    info: InspectorSignalInfo,
}

/// Strips module paths from a Rust `type_name` while keeping generic brackets readable.
pub(crate) fn shorten_type_name(full: &str) -> String {
    let mut out = String::with_capacity(full.len().min(64));
    let mut token = String::new();
    let flush_token = |tok: &mut String, dst: &mut String| {
        if tok.is_empty() {
            return;
        }
        let short = tok.rsplit("::").next().unwrap_or(tok.as_str());
        dst.push_str(short);
        tok.clear();
    };
    for ch in full.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == ':' {
            token.push(ch);
        } else {
            flush_token(&mut token, &mut out);
            out.push(ch);
        }
    }
    flush_token(&mut token, &mut out);
    out
}

pub(crate) fn signals_pane(
    ctrl: InspectorController,
    palette: Signal<InspectorPalette>,
    cx: &mut Context<'_>,
) -> solor::AnyElement {
    let rows = cx
        .derived({
            let ctrl = ctrl.clone();
            move |r| {
                let Some(snap) = r.read(ctrl.snapshot)?.as_ref() else {
                    return Ok(Vec::new());
                };
                let query = r
                    .read(ctrl.signals_filter)?
                    .text()
                    .trim()
                    .to_ascii_lowercase();
                let only_changed = *r.read(ctrl.signals_only_changed)?;
                let only_derived = *r.read(ctrl.signals_only_derived)?;
                let sort_by_writes = *r.read(ctrl.signals_sort_writes)?;

                let mut items: Vec<SignalRowItem> = snap
                    .signals
                    .iter()
                    .filter(|sig| {
                        if only_changed && !sig.changed_last_frame {
                            return false;
                        }
                        if only_derived && !sig.is_derived {
                            return false;
                        }
                        if !query.is_empty() {
                            let id_str = format!("#{}", sig.display_id);
                            let short = shorten_type_name(sig.type_name).to_ascii_lowercase();
                            let full = sig.type_name.to_ascii_lowercase();
                            if !id_str.contains(&query)
                                && !short.contains(&query)
                                && !full.contains(&query)
                            {
                                return false;
                            }
                        }
                        true
                    })
                    .cloned()
                    .map(|info| SignalRowItem { info })
                    .collect();

                if sort_by_writes {
                    items.sort_by(|a, b| {
                        b.info
                            .changed_last_frame
                            .cmp(&a.info.changed_last_frame)
                            .then_with(|| b.info.write_count.cmp(&a.info.write_count))
                            .then_with(|| a.info.display_id.cmp(&b.info.display_id))
                    });
                }
                Ok(items)
            }
        })
        .expect("inspector signals rows");

    let summary = cx
        .derived({
            let ctrl = ctrl.clone();
            move |r| {
                let Some(snap) = r.read(ctrl.snapshot)?.as_ref() else {
                    return Ok(SharedString::from_static("Waiting for snapshot…"));
                };
                let total = snap.signals.len();
                let changed = snap.signals.iter().filter(|s| s.changed_last_frame).count();
                let derived = snap.signals.iter().filter(|s| s.is_derived).count();
                let anim = if snap.frame_stats.requests_animation_frame {
                    "Anim"
                } else {
                    "Idle"
                };
                Ok(SharedString::from(format!(
                    "Signals: {total} · Changed: {changed} · Derived: {derived} · Bindings: {} · {anim}",
                    snap.binding_count
                )))
            }
        })
        .expect("signals summary");

    let filter_input = TextInput::new(ctrl.signals_filter)
        .placeholder("Filter signals by type or #id…")
        .accessible_label("Filter signals")
        .style_with_cx(move |s, state, r| {
            let p = *r.read(palette)?;
            s.width = solor::percent(100.0);
            s.height = px(24.0).into();
            s.min_width = px(60.0).into();
            s.font_size = px(11.0);
            s.line_height = px(15.0);
            s.padding = solor::Edges {
                top: px(0.0),
                right: px(6.0),
                bottom: px(0.0),
                left: px(6.0),
            };
            s.bg = solor::Fill::Solid(p.surface);
            s.text_color = p.text;
            s.placeholder_color = p.muted;
            s.caret_color = p.accent;
            s.border_width = px(1.0);
            s.border_fill = solor::Fill::Solid(if state.focused { p.accent } else { p.border });
            s.radius = solor::style::Corners::all(px(4.0));
            Ok(())
        });

    let changed_sig = ctrl.signals_only_changed;
    let derived_sig = ctrl.signals_only_derived;
    let sort_sig = ctrl.signals_sort_writes;

    let filter_bar = div()
        .inspector_ignored()
        .w_full()
        .h(px(34.0))
        .flex_shrink(0.0)
        .px(px(8.0))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(5.0))
        .border_b(px(1.0))
        .bind_style(palette, false, |p, s| s.bg(p.chrome).border_color(p.border))
        .child(
            div()
                .inspector_ignored()
                .flex_1()
                .min_w(px(0.0))
                .child(filter_input),
        )
        .child(filter_chip("Changed", changed_sig, palette))
        .child(filter_chip("Derived", derived_sig, palette))
        .child(filter_chip("By Writes", sort_sig, palette));

    let summary_bar = div()
        .inspector_ignored()
        .w_full()
        .h(px(24.0))
        .flex_shrink(0.0)
        .px(px(8.0))
        .flex()
        .flex_row()
        .items_center()
        .overflow_hidden()
        .border_b(px(1.0))
        .bind_style(palette, false, |p, s| s.bg(p.chrome).border_color(p.border))
        .child(
            text(Property::from_signal(summary, Clone::clone))
                .text_size(px(10.5))
                .line_height(px(14.0))
                .whitespace_nowrap()
                .bind_style(palette, false, |p, s| s.text_color(p.muted)),
        );

    let table_header = div()
        .inspector_ignored()
        .w_full()
        .h(px(24.0))
        .flex_shrink(0.0)
        .px(px(8.0))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .border_b(px(1.0))
        .bind_style(palette, false, |p, s| {
            s.bg(p.surface_elevated).border_color(p.border)
        })
        .child(header_cell("Signal", true, px(0.0), palette))
        .child(header_cell("Kind", false, px(54.0), palette))
        .child(header_cell("Subscribers", false, px(76.0), palette))
        .child(header_cell("Writes", false, px(52.0), palette));

    let list = uniform_list(rows, px(SIGNAL_ROW_HEIGHT), move |item: SignalRowItem| {
        signal_row(item.info, palette)
    })
    .scroll_handle(&ctrl.signals_scroll)
    .flex_1()
    .min_w(px(0.0))
    .min_h(px(0.0));

    let list_row = div()
        .inspector_ignored()
        .w_full()
        .flex_1()
        .min_w(px(0.0))
        .min_h(px(0.0))
        .flex()
        .flex_row()
        .items_stretch()
        .overflow_hidden()
        .child(list)
        .child(styled_scrollbar(&ctrl.signals_scroll, palette));

    div()
        .inspector_ignored()
        .w_full()
        .flex_1()
        .min_w(px(0.0))
        .min_h(px(0.0))
        .flex()
        .flex_col()
        .items_stretch()
        .overflow_hidden()
        .child(filter_bar)
        .child(summary_bar)
        .child(table_header)
        .child(list_row)
        .into_element()
}

fn header_cell(
    label: &'static str,
    flex_grow: bool,
    width: solor::Pixels,
    palette: Signal<InspectorPalette>,
) -> impl IntoElement {
    let mut cell = div().inspector_ignored().overflow_hidden();
    if flex_grow {
        cell = cell.flex_1().min_w(px(0.0));
    } else {
        cell = cell.w(width).flex_shrink(0.0);
    }
    cell.child(
        text(label)
            .text_size(px(10.0))
            .font_weight(600)
            .line_height(px(14.0))
            .whitespace_nowrap()
            .bind_style(palette, false, |p, s| s.text_color(p.muted)),
    )
}

fn filter_chip(
    label: &'static str,
    active: Signal<bool>,
    palette: Signal<InspectorPalette>,
) -> impl IntoElement {
    component(move |cx: &mut Context<'_>| {
        let hovered = cx.signal(false);
        let bg = cx
            .derived(move |r| {
                let p = *r.read(palette)?;
                if *r.read(active)? {
                    Ok(p.accent_soft())
                } else if *r.read(hovered)? {
                    Ok(p.hovered_row)
                } else {
                    Ok(p.surface)
                }
            })
            .expect("signal chip bg");
        let border = cx
            .derived(move |r| {
                let p = *r.read(palette)?;
                Ok(if *r.read(active)? {
                    p.accent_border()
                } else {
                    p.border
                })
            })
            .expect("signal chip border");
        let fg = cx
            .derived(move |r| {
                let p = *r.read(palette)?;
                Ok(if *r.read(active)? { p.accent } else { p.muted })
            })
            .expect("signal chip fg");
        div()
            .inspector_ignored()
            .h(px(24.0))
            .px(px(8.0))
            .rounded(px(4.0))
            .border(px(1.0))
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink(0.0)
            .cursor(Cursor::Pointer)
            .bg(bg)
            .border_color(border)
            .on_hover(move |entered, cx| cx.set(hovered, entered))
            .on_pointer_down(move |ev, cx| {
                if ev.is_primary_action() {
                    let next = !*cx.read(active)?;
                    cx.set(active, next)?;
                }
                Ok(())
            })
            .child(
                text(label)
                    .text_size(px(10.5))
                    .line_height(px(14.0))
                    .whitespace_nowrap()
                    .text_color(fg),
            )
    })
}

fn signal_row(info: InspectorSignalInfo, palette: Signal<InspectorPalette>) -> impl IntoElement {
    let short_ty = shorten_type_name(info.type_name);
    let kind_label = if info.is_derived { "derived" } else { "state" };
    let subs_label = if info.derived_subscriber_count > 0 {
        format!(
            "{} bind · {} der",
            info.binding_count, info.derived_subscriber_count
        )
    } else {
        format!("{} bind", info.binding_count)
    };
    let writes_label = info.write_count.to_string();
    let changed = info.changed_last_frame;

    let mut name_group = div()
        .inspector_ignored()
        .flex_1()
        .min_w(px(0.0))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(5.0))
        .overflow_hidden();

    if changed {
        name_group = name_group.child(
            div()
                .inspector_ignored()
                .w(px(6.0))
                .h(px(6.0))
                .rounded(px(99.0))
                .flex_shrink(0.0)
                .bind_style(palette, false, |p, s| s.bg(p.accent)),
        );
    }

    name_group = name_group
        .child(
            text(format!("#{}", info.display_id))
                .text_size(px(10.5))
                .line_height(px(14.0))
                .whitespace_nowrap()
                .bind_style(palette, false, |p, s| s.text_color(p.muted)),
        )
        .child(
            text(short_ty)
                .text_size(px(11.0))
                .line_height(px(15.0))
                .whitespace_nowrap()
                .bind_style(palette, false, move |p, s| {
                    s.text_color(if changed { p.accent } else { p.tag_color })
                }),
        );

    div()
        .inspector_ignored()
        .w_full()
        .h(px(SIGNAL_ROW_HEIGHT))
        .px(px(8.0))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .overflow_hidden()
        .border_b(px(1.0))
        .bind_style(palette, false, move |p, s| {
            let s = s.border_color(p.border);
            if changed { s.bg(p.match_row) } else { s }
        })
        .child(name_group)
        .child(
            div()
                .inspector_ignored()
                .w(px(54.0))
                .flex_shrink(0.0)
                .overflow_hidden()
                .child(
                    text(kind_label)
                        .text_size(px(10.5))
                        .line_height(px(14.0))
                        .whitespace_nowrap()
                        .bind_style(palette, false, move |p, s| {
                            s.text_color(if info.is_derived {
                                p.role_color
                            } else {
                                p.muted
                            })
                        }),
                ),
        )
        .child(
            div()
                .inspector_ignored()
                .w(px(76.0))
                .flex_shrink(0.0)
                .overflow_hidden()
                .child(
                    text(subs_label)
                        .text_size(px(10.5))
                        .line_height(px(14.0))
                        .whitespace_nowrap()
                        .bind_style(palette, false, |p, s| s.text_color(p.text)),
                ),
        )
        .child(
            div()
                .inspector_ignored()
                .w(px(52.0))
                .flex_shrink(0.0)
                .overflow_hidden()
                .child(
                    text(writes_label)
                        .text_size(px(10.5))
                        .font_weight(if changed { 600 } else { 400 })
                        .line_height(px(14.0))
                        .whitespace_nowrap()
                        .bind_style(palette, false, move |p, s| {
                            s.text_color(if changed { p.accent } else { p.text })
                        }),
                ),
        )
}
