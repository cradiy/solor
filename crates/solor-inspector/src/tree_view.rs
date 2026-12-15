//! Virtualized Elements tree panel and ancestor breadcrumb bar.
use solor::{
    Context, IntoElement, SharedString, Signal, Styled, component, div, px,
    style::{Cursor, Property},
    text, uniform_list,
};

use crate::{
    palette::InspectorPalette,
    state::{InspectorController, VisibleTreeRow, build_visible_rows},
    styled_scrollbar,
};

const ROW_HEIGHT: f32 = 22.0;

pub(crate) fn elements_pane(
    ctrl: InspectorController,
    palette: Signal<InspectorPalette>,
    cx: &mut Context<'_>,
) -> impl IntoElement + 'static {
    let visible_rows = cx
        .derived({
            let ctrl = ctrl.clone();
            move |r| {
                let Some(snap) = r.read(ctrl.snapshot)?.as_ref() else {
                    return Ok(Vec::new());
                };
                let expanded = r.read(ctrl.expanded)?;
                let init = *r.read(ctrl.initialized_expansion)?;
                let query = r.read(ctrl.search_input)?.text();
                Ok(build_visible_rows(snap, expanded, init, query))
            }
        })
        .expect("inspector visible tree rows");

    let list_ctrl = ctrl.clone();
    let list = uniform_list(visible_rows, px(ROW_HEIGHT), move |row: VisibleTreeRow| {
        tree_row(row, list_ctrl.clone(), palette)
    })
    .scroll_handle(&ctrl.tree_scroll)
    .flex_1()
    .min_w(px(0.0))
    .min_h(px(0.0));

    let vbar = styled_scrollbar(&ctrl.tree_scroll, palette);

    let leave_ctrl = ctrl.clone();
    let tree_container = div()
        .inspector_ignored()
        .w_full()
        .flex_1()
        .min_w(px(0.0))
        .min_h(px(0.0))
        .flex()
        .flex_row()
        .items_stretch()
        .overflow_hidden()
        .on_hover(move |entered, cx| {
            if !entered && !*cx.read(leave_ctrl.picking)? {
                cx.set(leave_ctrl.hovered, None)?;
            }
            Ok(())
        })
        .child(list)
        .child(vbar);

    let breadcrumb = breadcrumb_bar(ctrl, palette, cx);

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
        .child(tree_container)
        .child(breadcrumb)
}

fn tree_row(
    row: VisibleTreeRow,
    ctrl: InspectorController,
    palette: Signal<InspectorPalette>,
) -> impl IntoElement {
    component(move |cx: &mut Context<'_>| {
        let node_id = row.node_id;
        let is_selected = cx
            .derived({
                let sel = ctrl.selected;
                move |r| Ok(*r.read(sel)? == Some(node_id))
            })
            .expect("tree row selected");
        let is_hovered = cx
            .derived({
                let hov = ctrl.hovered;
                move |r| Ok(*r.read(hov)? == Some(node_id))
            })
            .expect("tree row hovered");
        let has_override = cx
            .derived({
                let ovs = ctrl.overrides;
                move |r| Ok(r.read(ovs)?.iter().any(|(id, _)| *id == node_id))
            })
            .expect("tree row override");

        let row_bg = cx
            .derived(move |r| {
                let p = *r.read(palette)?;
                if *r.read(is_selected)? {
                    Ok(p.selected_row)
                } else if *r.read(is_hovered)? {
                    Ok(p.hovered_row)
                } else if row.is_match {
                    Ok(p.match_row)
                } else {
                    Ok(solor::Rgba::new(0, 0, 0, 0))
                }
            })
            .expect("tree row bg");

        let snapshot = cx.read(ctrl.snapshot).ok().and_then(|s| s.clone());
        let node_info = snapshot
            .as_deref()
            .and_then(|snap| snap.nodes.get(row.node_idx))
            .filter(|n| n.id == node_id)
            .or_else(|| snapshot.as_deref().and_then(|snap| snap.get(node_id)));

        let (tag, display_id, debug_name, role_text, text_preview, dims, is_overlay, visible) =
            match node_info {
                Some(n) => (
                    n.tag,
                    n.display_id,
                    n.debug_name.clone(),
                    n.semantics.role.map(|r| format!("[{r:?}]")),
                    n.text_preview.clone(),
                    format!(
                        "{:.0}×{:.0}",
                        n.bounds.width.round(),
                        n.bounds.height.round()
                    ),
                    n.is_overlay,
                    n.visible,
                ),
                None => ("node", 0, None, None, None, String::new(), false, true),
            };

        let indent = (row.depth as f32 * 14.0).min(240.0);
        let arrow_label = if !row.has_children {
            " "
        } else if row.expanded {
            "▾"
        } else {
            "▸"
        };

        let toggle_ctrl = ctrl.clone();
        let arrow = div()
            .inspector_ignored()
            .w(px(16.0))
            .h(px(ROW_HEIGHT))
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink(0.0)
            .cursor(if row.has_children {
                Cursor::Pointer
            } else {
                Cursor::Default
            })
            .on_pointer_down(move |event, cx| {
                if row.has_children && event.is_primary_action() {
                    toggle_ctrl.toggle_expanded(cx, node_id)?;
                }
                Ok(())
            })
            .child(
                text(arrow_label)
                    .text_size(px(11.5))
                    .line_height(px(14.0))
                    .bind_style(palette, false, |p, s| s.text_color(p.muted)),
            );

        let mut content = div()
            .inspector_ignored()
            .flex_1()
            .min_w(px(0.0))
            .h(px(ROW_HEIGHT))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(0.0))
            .overflow_hidden()
            .child(
                text(format!("<{tag}"))
                    .text_size(px(11.5))
                    .line_height(px(16.0))
                    .whitespace_nowrap()
                    .bind_style(palette, false, |p, s| s.text_color(p.tag_color)),
            )
            .child(
                text(format!("#{display_id}"))
                    .text_size(px(10.5))
                    .line_height(px(16.0))
                    .whitespace_nowrap()
                    .bind_style(palette, false, |p, s| s.text_color(p.muted)),
            );

        if is_overlay {
            content = content.child(
                div()
                    .inspector_ignored()
                    .ml(px(5.0))
                    .px(px(4.0))
                    .rounded(px(3.0))
                    .bind_style(palette, false, |p, s| s.bg(p.surface_elevated))
                    .child(
                        text("overlay")
                            .text_size(px(9.5))
                            .line_height(px(13.0))
                            .whitespace_nowrap()
                            .bind_style(palette, false, |p, s| s.text_color(p.name_color)),
                    ),
            );
        }

        if let Some(name) = debug_name {
            content = content.child(
                text(format!(" \"{name}\""))
                    .text_size(px(11.0))
                    .line_height(px(16.0))
                    .whitespace_nowrap()
                    .bind_style(palette, false, |p, s| s.text_color(p.name_color)),
            );
        }

        if let Some(role) = role_text {
            content = content.child(
                text(format!(" {role}"))
                    .text_size(px(10.5))
                    .line_height(px(16.0))
                    .whitespace_nowrap()
                    .bind_style(palette, false, |p, s| s.text_color(p.role_color)),
            );
        }

        if let Some(preview) = text_preview {
            content = content.child(
                text(format!(" \"{preview}\""))
                    .text_size(px(11.0))
                    .line_height(px(16.0))
                    .whitespace_nowrap()
                    .bind_style(palette, false, |p, s| s.text_color(p.string_color)),
            );
        }

        content = content.child(
            text(">")
                .text_size(px(11.5))
                .line_height(px(16.0))
                .whitespace_nowrap()
                .bind_style(palette, false, |p, s| s.text_color(p.tag_color)),
        );

        let select_ctrl = ctrl.clone();
        let hover_ctrl = ctrl.clone();
        div()
            .inspector_ignored()
            .w_full()
            .h(px(ROW_HEIGHT))
            .pl(px(4.0 + indent))
            .pr(px(8.0))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(2.0))
            .overflow_hidden()
            .opacity(if visible { 1.0 } else { 0.45 })
            .cursor(Cursor::Pointer)
            .bg(row_bg)
            .on_hover(move |entered, cx| {
                if !*cx.read(hover_ctrl.picking)? {
                    if entered {
                        cx.set(hover_ctrl.hovered, Some(node_id))?;
                    } else if *cx.read(hover_ctrl.hovered)? == Some(node_id) {
                        cx.set(hover_ctrl.hovered, None)?;
                    }
                }
                Ok(())
            })
            .on_pointer_down(move |event, cx| {
                if event.is_primary_action() {
                    cx.set(select_ctrl.selected, Some(node_id))?;
                }
                Ok(())
            })
            .child(arrow)
            .child(content)
            .child_when(has_override, move || {
                div()
                    .inspector_ignored()
                    .w(px(6.0))
                    .h(px(6.0))
                    .rounded(px(99.0))
                    .flex_shrink(0.0)
                    .bind_style(palette, false, |p, s| s.bg(p.name_color))
            })
            .child(
                text(dims)
                    .text_size(px(10.5))
                    .line_height(px(14.0))
                    .whitespace_nowrap()
                    .bind_style(palette, false, |p, s| s.text_color(p.muted)),
            )
    })
}

fn breadcrumb_bar(
    ctrl: InspectorController,
    palette: Signal<InspectorPalette>,
    cx: &mut Context<'_>,
) -> impl IntoElement + 'static {
    let crumb_text = cx
        .derived({
            let ctrl = ctrl.clone();
            move |r| {
                let Some(sel) = *r.read(ctrl.selected)? else {
                    return Ok(SharedString::from_static(
                        "Click a node or press Ctrl+Shift+C to pick",
                    ));
                };
                let Some(snap) = r.read(ctrl.snapshot)?.as_ref() else {
                    return Ok(SharedString::from_static(""));
                };
                let chain = snap.ancestors(sel);
                if chain.is_empty() {
                    return Ok(SharedString::from_static("Selected node unmounted"));
                }
                let start = chain.len().saturating_sub(5);
                let mut out = String::new();
                if start > 0 {
                    out.push_str("… › ");
                }
                for (i, id) in chain[start..].iter().enumerate() {
                    if i > 0 {
                        out.push_str(" › ");
                    }
                    if let Some(node) = snap.get(*id) {
                        out.push_str(node.tag);
                        out.push('#');
                        out.push_str(&node.display_id.to_string());
                        if let Some(role) = node.semantics.role {
                            out.push_str(&format!("[{role:?}]"));
                        }
                    }
                }
                Ok(SharedString::from(out))
            }
        })
        .expect("inspector breadcrumb text");

    div()
        .inspector_ignored()
        .w_full()
        .h(px(24.0))
        .flex_shrink(0.0)
        .px(px(8.0))
        .flex()
        .flex_row()
        .items_center()
        .overflow_hidden()
        .border_t(px(1.0))
        .bind_style(palette, false, |p, s| s.bg(p.chrome).border_color(p.border))
        .child(
            text(Property::from_signal(crumb_text, Clone::clone))
                .text_size(px(10.5))
                .line_height(px(14.0))
                .whitespace_nowrap()
                .bind_style(palette, false, |p, s| s.text_color(p.muted)),
        )
}
