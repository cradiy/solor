//! Console panel with level filtering, search, bounded log stream, and quick debug actions.
use solor::{
    Context, IntoElement, Rgba, Signal, Styled, component, div, px, rgb, style::Cursor, text,
    uniform_list,
};
use solor_widgets::TextInput;

use crate::{
    console::{InspectorLogEntry, InspectorLogLevel, QuickAction},
    palette::InspectorPalette,
    signals_panel::shorten_type_name,
    state::InspectorController,
    styled_scrollbar,
};

const LOG_ROW_HEIGHT: f32 = 24.0;

pub(crate) fn console_pane(
    ctrl: InspectorController,
    palette: Signal<InspectorPalette>,
    actions: Vec<QuickAction>,
    cx: &mut Context<'_>,
) -> solor::AnyElement {
    let filtered_entries = cx
        .derived({
            let ctrl = ctrl.clone();
            move |r| {
                // Re-evaluate whenever either `console_rev` or the live snapshot updates.
                let _rev = *r.read(ctrl.console_rev)?;
                let _snap = r.read(ctrl.snapshot)?;
                let show_err = *r.read(ctrl.console_show_error)?;
                let show_warn = *r.read(ctrl.console_show_warn)?;
                let show_info = *r.read(ctrl.console_show_info)?;
                let show_debug = *r.read(ctrl.console_show_debug)?;
                let query = r
                    .read(ctrl.console_filter)?
                    .text()
                    .trim()
                    .to_ascii_lowercase();

                let entries = ctrl.log_buffer.entries();
                let out: Vec<InspectorLogEntry> = entries
                    .into_iter()
                    .filter(|entry| {
                        let level_ok = match entry.level {
                            InspectorLogLevel::Error => show_err,
                            InspectorLogLevel::Warn => show_warn,
                            InspectorLogLevel::Info => show_info,
                            InspectorLogLevel::Debug => show_debug,
                        };
                        if !level_ok {
                            return false;
                        }
                        if !query.is_empty() {
                            return entry.target.to_ascii_lowercase().contains(&query)
                                || entry.message.to_ascii_lowercase().contains(&query);
                        }
                        true
                    })
                    .collect();
                Ok(out)
            }
        })
        .expect("console filtered entries");

    let filter_input = TextInput::new(ctrl.console_filter)
        .placeholder("Filter console logs…")
        .accessible_label("Filter console logs")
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

    let clear_ctrl = ctrl.clone();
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
        .child(level_toggle(
            "Error",
            rgb(0xef4444),
            ctrl.console_show_error,
            palette,
        ))
        .child(level_toggle(
            "Warn",
            rgb(0xf59e0b),
            ctrl.console_show_warn,
            palette,
        ))
        .child(level_toggle(
            "Info",
            rgb(0x3b82f6),
            ctrl.console_show_info,
            palette,
        ))
        .child(level_toggle(
            "Debug",
            rgb(0x94a3b8),
            ctrl.console_show_debug,
            palette,
        ))
        .child(
            div()
                .inspector_ignored()
                .flex_1()
                .min_w(px(0.0))
                .child(filter_input),
        )
        .child(action_chip("Clear", palette, move |cx| {
            clear_ctrl.clear_logs(cx)
        }));

    let dump_tree_ctrl = ctrl.clone();
    let dump_sig_ctrl = ctrl.clone();
    let clear_ov_ctrl = ctrl.clone();

    let mut actions_bar = div()
        .inspector_ignored()
        .w_full()
        .flex_shrink(0.0)
        .px(px(8.0))
        .py(px(6.0))
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(6.0))
        .border_b(px(1.0))
        .bind_style(palette, false, |p, s| {
            s.bg(p.surface_elevated).border_color(p.border)
        })
        .child(action_chip("Dump Tree", palette, move |cx| {
            let snap = cx.read(dump_tree_ctrl.snapshot)?.clone();
            match snap.as_deref() {
                Some(s) => {
                    dump_tree_ctrl.log(
                        cx,
                        InspectorLogLevel::Info,
                        "inspector::tree",
                        format!(
                            "Tree snapshot ({} nodes, {} roots):",
                            s.total_node_count,
                            s.roots.len()
                        ),
                    )?;
                    for line in s.format_tree_text().lines().take(60) {
                        dump_tree_ctrl.log(cx, InspectorLogLevel::Debug, "tree", line)?;
                    }
                    if s.total_node_count > 60 {
                        dump_tree_ctrl.log(
                            cx,
                            InspectorLogLevel::Info,
                            "inspector::tree",
                            format!("… ({} additional nodes omitted)", s.total_node_count - 60),
                        )?;
                    }
                }
                None => {
                    dump_tree_ctrl.log(
                        cx,
                        InspectorLogLevel::Warn,
                        "inspector::tree",
                        "No snapshot available yet",
                    )?;
                }
            }
            Ok(())
        }))
        .child(action_chip("Dump Signals", palette, move |cx| {
            let snap = cx.read(dump_sig_ctrl.snapshot)?.clone();
            match snap.as_deref() {
                Some(s) => {
                    let mut top = s.signals.clone();
                    top.sort_by_key(|a| std::cmp::Reverse(a.write_count));
                    dump_sig_ctrl.log(
                        cx,
                        InspectorLogLevel::Info,
                        "inspector::signals",
                        format!(
                            "{} signals ({} changed last frame, {} bindings)",
                            s.signals.len(),
                            s.signals.iter().filter(|x| x.changed_last_frame).count(),
                            s.binding_count
                        ),
                    )?;
                    for sig in top.iter().take(12) {
                        dump_sig_ctrl.log(
                            cx,
                            InspectorLogLevel::Debug,
                            "signal",
                            format!(
                                "#{} {} [{} writes, {}b/{}d{}]",
                                sig.display_id,
                                shorten_type_name(sig.type_name),
                                sig.write_count,
                                sig.binding_count,
                                sig.derived_subscriber_count,
                                if sig.changed_last_frame {
                                    ", changed"
                                } else {
                                    ""
                                }
                            ),
                        )?;
                    }
                }
                None => {
                    dump_sig_ctrl.log(
                        cx,
                        InspectorLogLevel::Warn,
                        "inspector::signals",
                        "No snapshot available yet",
                    )?;
                }
            }
            Ok(())
        }))
        .child(action_chip("Clear Overrides", palette, move |cx| {
            clear_ov_ctrl.reset_all_overrides(cx)?;
            clear_ov_ctrl.log(
                cx,
                InspectorLogLevel::Info,
                "inspector::styles",
                "Cleared all live style overrides",
            )
        }));

    for act in actions {
        let cb = act.callback.clone();
        let label = act.label.clone();
        let act_ctrl = ctrl.clone();
        actions_bar = actions_bar.child(action_chip_owned(label.clone(), palette, move |cx| {
            cb(cx)?;
            act_ctrl.log(
                cx,
                InspectorLogLevel::Info,
                "inspector::action",
                format!("Ran quick action: {label}"),
            )
        }));
    }

    let is_empty = cx
        .derived(move |r| Ok(r.read(filtered_entries)?.is_empty()))
        .expect("console empty");
    let has_entries = cx
        .derived(move |r| Ok(!r.read(filtered_entries)?.is_empty()))
        .expect("console has entries");

    let list_scroll = ctrl.console_scroll.clone();
    let body = div()
        .inspector_ignored()
        .w_full()
        .flex_1()
        .min_w(px(0.0))
        .min_h(px(0.0))
        .flex()
        .flex_col()
        .items_stretch()
        .overflow_hidden()
        .child_when(is_empty, move || {
            div()
                .inspector_ignored()
                .w_full()
                .flex_1()
                .p(px(20.0))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(4.0))
                .child(
                    text("No console logs")
                        .text_size(px(11.5))
                        .font_weight(600)
                        .line_height(px(16.0))
                        .bind_style(palette, false, |p, s| s.text_color(p.text)),
                )
                .child(
                    text("Click Dump Tree / Dump Signals above or attach InspectorLogSink to stream logs.")
                        .text_size(px(10.5))
                        .line_height(px(15.0))
                        .bind_style(palette, false, |p, s| s.text_color(p.muted)),
                )
        })
        .child_when(has_entries, move || {
            let list = uniform_list(
                filtered_entries,
                px(LOG_ROW_HEIGHT),
                move |entry: InspectorLogEntry| console_row(entry, palette),
            )
            .scroll_handle(&list_scroll)
            .flex_1()
            .min_w(px(0.0))
            .min_h(px(0.0));
            div()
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
                .child(styled_scrollbar(&list_scroll, palette))
        });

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
        .child(actions_bar)
        .child(body)
        .into_element()
}

fn level_toggle(
    label: &'static str,
    dot_color: Rgba,
    active: Signal<bool>,
    palette: Signal<InspectorPalette>,
) -> impl IntoElement {
    component(move |cx: &mut Context<'_>| {
        let hovered = cx.signal(false);
        let bg = cx
            .derived(move |r| {
                let p = *r.read(palette)?;
                if *r.read(active)? {
                    Ok(p.surface_elevated)
                } else if *r.read(hovered)? {
                    Ok(p.hovered_row)
                } else {
                    Ok(Rgba::new(0, 0, 0, 0))
                }
            })
            .expect("console level bg");
        let border = cx
            .derived(move |r| {
                let p = *r.read(palette)?;
                Ok(if *r.read(active)? {
                    p.border
                } else {
                    p.border_subtle()
                })
            })
            .expect("console level border");
        let fg = cx
            .derived(move |r| {
                let p = *r.read(palette)?;
                Ok(if *r.read(active)? { p.text } else { p.muted })
            })
            .expect("console level fg");
        let dot = cx
            .derived(move |r| {
                Ok(if *r.read(active)? {
                    dot_color
                } else {
                    Rgba::new(dot_color.red, dot_color.green, dot_color.blue, 70)
                })
            })
            .expect("console level dot");
        div()
            .inspector_ignored()
            .h(px(24.0))
            .px(px(8.0))
            .rounded(px(4.0))
            .border(px(1.0))
            .flex()
            .flex_row()
            .items_center()
            .justify_center()
            .gap(px(5.0))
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
                div()
                    .inspector_ignored()
                    .w(px(6.0))
                    .h(px(6.0))
                    .rounded(px(99.0))
                    .bg(dot),
            )
            .child(
                text(label)
                    .text_size(px(10.5))
                    .line_height(px(14.0))
                    .whitespace_nowrap()
                    .text_color(fg),
            )
    })
}

fn action_chip(
    label: &'static str,
    palette: Signal<InspectorPalette>,
    on_click: impl Fn(&mut Context<'_>) -> anyhow::Result<()> + 'static,
) -> impl IntoElement {
    action_chip_owned(solor::SharedString::from_static(label), palette, on_click)
}

fn action_chip_owned(
    label: solor::SharedString,
    palette: Signal<InspectorPalette>,
    on_click: impl Fn(&mut Context<'_>) -> anyhow::Result<()> + 'static,
) -> impl IntoElement {
    div()
        .inspector_ignored()
        .h(px(24.0))
        .px(px(9.0))
        .rounded(px(4.0))
        .border(px(1.0))
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink(0.0)
        .cursor(Cursor::Pointer)
        .bind_style(palette, false, |p, s| {
            s.bg(p.surface).border_color(p.border)
        })
        .on_pointer_down(move |ev, cx| {
            if ev.is_primary_action() {
                on_click(cx)?;
            }
            Ok(())
        })
        .child(
            text(label)
                .text_size(px(10.5))
                .line_height(px(14.0))
                .whitespace_nowrap()
                .bind_style(palette, false, |p, s| s.text_color(p.text)),
        )
}

fn console_row(entry: InspectorLogEntry, palette: Signal<InspectorPalette>) -> impl IntoElement {
    let badge = entry.level.badge();
    let badge_color = match entry.level {
        InspectorLogLevel::Error => rgb(0xef4444),
        InspectorLogLevel::Warn => rgb(0xf59e0b),
        InspectorLogLevel::Info => rgb(0x3b82f6),
        InspectorLogLevel::Debug => rgb(0x64748b),
    };

    div()
        .inspector_ignored()
        .w_full()
        .h(px(LOG_ROW_HEIGHT))
        .px(px(8.0))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .overflow_hidden()
        .border_b(px(1.0))
        .bind_style(palette, false, |p, s| s.border_color(p.border))
        .child(
            div()
                .inspector_ignored()
                .w(px(42.0))
                .h(px(16.0))
                .rounded(px(3.0))
                .flex()
                .items_center()
                .justify_center()
                .flex_shrink(0.0)
                .bg(badge_color)
                .child(
                    text(badge)
                        .text_size(px(8.5))
                        .font_weight(700)
                        .line_height(px(11.0))
                        .whitespace_nowrap()
                        .text_color(rgb(0xffffff)),
                ),
        )
        .child(
            text(entry.target)
                .text_size(px(10.0))
                .line_height(px(14.0))
                .whitespace_nowrap()
                .bind_style(palette, false, |p, s| s.text_color(p.muted)),
        )
        .child(
            div()
                .inspector_ignored()
                .flex_1()
                .min_w(px(0.0))
                .overflow_hidden()
                .child(
                    text(entry.message)
                        .text_size(px(11.0))
                        .line_height(px(15.0))
                        .whitespace_nowrap()
                        .bind_style(palette, false, |p, s| s.text_color(p.text)),
                ),
        )
}
