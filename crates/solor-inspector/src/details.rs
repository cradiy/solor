//! Right/bottom Details sidebar: **Styles** live editor, **Computed** nested 4-layer
//! Box Model diagram & grouped properties, source location, and live Frame Metrics bar.
use anyhow::Result;
use solor::{
    Context, InspectorBoxModel, InspectorNode, IntoElement, Length, Rgba, SharedString, Signal,
    Styled, component, div, px, rgb,
    style::{Cursor, Property},
    text,
};
use solor_widgets::{ScrollArea, ScrollbarMode};

use crate::{
    palette::InspectorPalette,
    state::{DetailsTab, InspectorController},
    styles_editor::{fmt_px, fmt_rgba, live_styles_editor},
};

fn fmt_edge(val: f32) -> String {
    if val.abs() < 0.05 {
        "-".to_string()
    } else {
        fmt_px(val)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct PropEntry {
    key: &'static str,
    value: SharedString,
    swatch: Option<Rgba>,
}

impl PropEntry {
    fn text(key: &'static str, value: impl Into<SharedString>) -> Self {
        Self {
            key,
            value: value.into(),
            swatch: None,
        }
    }

    fn color(key: &'static str, value: impl Into<SharedString>, swatch: Option<Rgba>) -> Self {
        Self {
            key,
            value: value.into(),
            swatch,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct DetailsModel {
    header: SharedString,
    sub_header: SharedString,
    source_location: Option<SharedString>,
    box_model: InspectorBoxModel,
    is_flex: bool,
    sections: Vec<(&'static str, Vec<PropEntry>)>,
}

fn build_details_model(node: &InspectorNode) -> DetailsModel {
    let mut header = format!("<{} #{}>", node.tag, node.display_id);
    if let Some(name) = &node.debug_name {
        header.push_str(&format!(" \"{name}\""));
    }
    let sub_header = format!(
        "{} × {}  at ({}, {})",
        fmt_px(node.bounds.width),
        fmt_px(node.bounds.height),
        fmt_px(node.bounds.x),
        fmt_px(node.bounds.y),
    );

    let st = &node.style;
    let mut layout_props = vec![
        PropEntry::text("position", st.positioning),
        PropEntry::text("box-sizing", format!("{:?}", st.box_sizing)),
        PropEntry::text(
            "bounds",
            format!(
                "{}, {}, {}×{}",
                fmt_px(node.bounds.x),
                fmt_px(node.bounds.y),
                fmt_px(node.bounds.width),
                fmt_px(node.bounds.height),
            ),
        ),
        PropEntry::text(
            "content-extent",
            format!(
                "{} × {}",
                fmt_px(st.content_extent.width.get()),
                fmt_px(st.content_extent.height.get()),
            ),
        ),
    ];
    if let Some(loc) = &node.source_location {
        layout_props.push(PropEntry::text("source", loc.clone()));
    }
    if let Some(ratio) = st.aspect_ratio {
        layout_props.push(PropEntry::text("aspect-ratio", format!("{ratio:.3}")));
    }
    if st.overflow_x_clip || st.overflow_y_clip || st.scroll_x || st.scroll_y {
        layout_props.push(PropEntry::text(
            "overflow",
            format!(
                "clip({},{}) scroll({},{})",
                if st.overflow_x_clip { "x" } else { "-" },
                if st.overflow_y_clip { "y" } else { "-" },
                if st.scroll_x { "x" } else { "-" },
                if st.scroll_y { "y" } else { "-" },
            ),
        ));
    }
    if st.scroll_offset.x.get().abs() > 0.05 || st.scroll_offset.y.get().abs() > 0.05 {
        layout_props.push(PropEntry::text(
            "scroll-offset",
            format!(
                "({}, {})",
                fmt_px(st.scroll_offset.x.get()),
                fmt_px(st.scroll_offset.y.get()),
            ),
        ));
    }

    let mut sections: Vec<(&'static str, Vec<PropEntry>)> = vec![("Layout & Box", layout_props)];

    let mut flex_props = Vec::new();
    if let Some(flex) = st.flex {
        flex_props.push(PropEntry::text(
            "direction",
            format!("{:?}", flex.direction),
        ));
        flex_props.push(PropEntry::text("wrap", format!("{:?}", flex.wrap)));
        flex_props.push(PropEntry::text(
            "justify-content",
            format!("{:?}", flex.justify_content),
        ));
        flex_props.push(PropEntry::text(
            "align-items",
            format!("{:?}", flex.align_items),
        ));
        if flex.gap.get() > 0.0 || flex.cross_gap.get() > 0.0 {
            flex_props.push(PropEntry::text(
                "gap",
                format!(
                    "{}px / {}px",
                    fmt_px(flex.gap.get()),
                    fmt_px(flex.cross_gap.get()),
                ),
            ));
        }
    }
    if st.flex_grow != 0.0 || st.flex_shrink != 0.0 {
        flex_props.push(PropEntry::text(
            "flex-item",
            format!("grow {} · shrink {}", st.flex_grow, st.flex_shrink),
        ));
    }
    flex_props.push(PropEntry::text(
        "align-self",
        format!("{:?}", st.align_self),
    ));
    if !flex_props.is_empty() {
        sections.push(("Flex", flex_props));
    }

    let mut app_props = Vec::new();
    if let Some(bg) = &st.background {
        app_props.push(PropEntry::color(
            "background",
            bg.clone(),
            st.background_color,
        ));
    }
    if let Some(bc) = st.border_color {
        app_props.push(PropEntry::color("border-color", fmt_rgba(bc), Some(bc)));
    }
    let cr = st.corner_radii;
    if cr.top_left.get() > 0.0
        || cr.top_right.get() > 0.0
        || cr.bottom_right.get() > 0.0
        || cr.bottom_left.get() > 0.0
    {
        app_props.push(PropEntry::text(
            "border-radius",
            format!(
                "{} {} {} {}",
                fmt_px(cr.top_left.get()),
                fmt_px(cr.top_right.get()),
                fmt_px(cr.bottom_right.get()),
                fmt_px(cr.bottom_left.get()),
            ),
        ));
    }
    app_props.push(PropEntry::text("opacity", format!("{:.2}", st.opacity)));
    if st.z_index != 0 {
        app_props.push(PropEntry::text("z-index", st.z_index.to_string()));
    }
    if st.shadow_count > 0 {
        app_props.push(PropEntry::text("shadows", st.shadow_count.to_string()));
    }
    if st.backdrop_blur.get() > 0.0 {
        app_props.push(PropEntry::text(
            "backdrop-blur",
            format!("{}px", fmt_px(st.backdrop_blur.get())),
        ));
    }
    if let Some(cursor) = st.cursor {
        app_props.push(PropEntry::text("cursor", format!("{cursor:?}")));
    }
    app_props.push(PropEntry::text(
        "pointer-events",
        if st.hit_testable { "auto" } else { "none" },
    ));
    if st.has_transform {
        app_props.push(PropEntry::text("transform", "active"));
    }
    sections.push(("Appearance", app_props));

    if let Some(ts) = st.text {
        let mut text_props = vec![
            PropEntry::text("font-size", format!("{}px", fmt_px(ts.font_size.get()))),
            PropEntry::text("line-height", format!("{}px", fmt_px(ts.line_height.get()))),
        ];
        if let Some(color) = ts.color {
            text_props.push(PropEntry::color("color", fmt_rgba(color), Some(color)));
        }
        text_props.push(PropEntry::text(
            "mode",
            if ts.editable {
                "editable"
            } else if ts.selectable {
                "selectable"
            } else {
                "static"
            },
        ));
        if let Some(preview) = &node.text_preview {
            text_props.push(PropEntry::text("content", format!("\"{preview}\"")));
        }
        sections.push(("Typography", text_props));
    }

    let sem = &node.semantics;
    let mut sem_props = Vec::new();
    if let Some(role) = sem.role {
        sem_props.push(PropEntry::text("role", format!("{role:?}")));
    }
    if let Some(label) = &sem.label {
        sem_props.push(PropEntry::text("label", label.clone()));
    }
    if let Some(value) = &sem.value {
        sem_props.push(PropEntry::text("value", value.clone()));
    }
    let mut flags = Vec::new();
    if !node.visible {
        flags.push("hidden");
    }
    if sem.focusable {
        flags.push("focusable");
    }
    if sem.focused {
        flags.push("focused");
    }
    if sem.disabled {
        flags.push("disabled");
    }
    if sem.inert {
        flags.push("inert");
    }
    if node.is_overlay {
        flags.push("overlay");
    }
    sem_props.push(PropEntry::text(
        "flags",
        if flags.is_empty() {
            "none".to_string()
        } else {
            flags.join(", ")
        },
    ));
    sections.push(("Semantics & State", sem_props));

    DetailsModel {
        header: SharedString::from(header),
        sub_header: SharedString::from(sub_header),
        source_location: node.source_location.clone(),
        box_model: node.box_model,
        is_flex: st.flex.is_some(),
        sections,
    }
}

pub(crate) fn details_pane(
    ctrl: InspectorController,
    palette: Signal<InspectorPalette>,
    cx: &mut Context<'_>,
) -> impl IntoElement + 'static {
    let model = cx
        .derived({
            let ctrl = ctrl.clone();
            move |r| {
                let Some(sel) = *r.read(ctrl.selected)? else {
                    return Ok(None);
                };
                let Some(snap) = r.read(ctrl.snapshot)?.as_ref() else {
                    return Ok(None);
                };
                Ok(snap.get(sel).map(build_details_model))
            }
        })
        .expect("inspector details model");

    let has_selection = cx
        .derived(move |r| Ok(r.read(model)?.is_some()))
        .expect("inspector has selection");
    let no_selection = cx
        .derived(move |r| Ok(r.read(model)?.is_none()))
        .expect("inspector no selection");

    let is_computed_tab = cx
        .derived({
            let tab = ctrl.details_tab;
            move |r| Ok(*r.read(tab)? == DetailsTab::Computed)
        })
        .expect("details computed tab");
    let is_styles_tab = cx
        .derived({
            let tab = ctrl.details_tab;
            move |r| Ok(*r.read(tab)? == DetailsTab::Styles)
        })
        .expect("details styles tab");

    let override_count = cx
        .derived({
            let ovs = ctrl.overrides;
            move |r| Ok(r.read(ovs)?.len())
        })
        .expect("override count");
    let has_any_overrides = cx
        .derived(move |r| Ok(*r.read(override_count)? > 0))
        .expect("has any overrides");
    let styles_tab_label = cx
        .derived(move |r| {
            let n = *r.read(override_count)?;
            Ok(if n > 0 {
                SharedString::from(format!("Styles ({n})"))
            } else {
                SharedString::from_static("Styles")
            })
        })
        .expect("styles tab label");

    let tab_bar = details_tab_bar(
        ctrl.clone(),
        palette,
        is_computed_tab,
        is_styles_tab,
        styles_tab_label,
        has_any_overrides,
    );

    let sel_ctrl = ctrl.clone();
    let body = ScrollArea::new(
        div()
            .inspector_ignored()
            .w_full()
            .flex()
            .flex_col()
            .items_stretch()
            .child_when(no_selection, move || {
                div()
                    .inspector_ignored()
                    .w_full()
                    .p(px(14.0))
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        text("No element selected")
                            .text_size(px(11.5))
                            .font_weight(600)
                            .line_height(px(16.0))
                            .bind_style(palette, false, |p, s| s.text_color(p.text)),
                    )
                    .child(
                        text("Click a node in the Elements tree or press Ctrl+Shift+C to pick and live-edit styles.")
                            .text_size(px(10.5))
                            .line_height(px(15.0))
                            .bind_style(palette, false, |p, s| s.text_color(p.muted)),
                    )
            })
            .child_when(has_selection, move || {
                selected_details_view(sel_ctrl.clone(), model, palette, is_computed_tab, is_styles_tab)
            }),
    )
    .mode(ScrollbarMode::Overlay)
    .style_with_cx(move |s, r| {
        let p = *r.read(palette)?;
        s.track_size = px(7.0);
        s.track_padding = px(2.0);
        s.thumb_width_rest = px(3.0);
        s.thumb_width_active = px(4.0);
        s.thumb_radius = px(99.0);
        s.thumb_bg_rest = p.scrollbar_thumb();
        s.thumb_bg_hover = p.scrollbar_thumb_hover();
        s.thumb_bg_drag = p.scrollbar_thumb_drag();
        Ok(())
    })
    .w_full()
    .flex_1()
    .min_w(px(0.0))
    .min_h(px(0.0));

    div()
        .inspector_ignored()
        .w_full()
        .h_full()
        .min_w(px(0.0))
        .min_h(px(0.0))
        .flex()
        .flex_col()
        .items_stretch()
        .overflow_hidden()
        .child(tab_bar)
        .child(body)
}

pub(crate) fn status_footer_bar(
    ctrl: InspectorController,
    palette: Signal<InspectorPalette>,
    cx: &mut Context<'_>,
) -> impl IntoElement + 'static {
    let perf_text = cx
        .derived({
            let ctrl = ctrl.clone();
            move |r| {
                let Some(snap) = r.read(ctrl.snapshot)?.as_ref() else {
                    return Ok(SharedString::from_static("Waiting for snapshot…"));
                };
                let fs = snap.frame_stats;
                Ok(SharedString::from(format!(
                    "Layout: {} ({}µs) · Paint: {} / {} draws ({}µs)",
                    fs.layout_changed_count,
                    fs.layout_duration_us,
                    fs.painted_node_count,
                    fs.draw_count,
                    fs.paint_duration_us,
                )))
            }
        })
        .expect("inspector footer perf");

    let counts_text = cx
        .derived({
            let ctrl = ctrl.clone();
            move |r| {
                let Some(snap) = r.read(ctrl.snapshot)?.as_ref() else {
                    return Ok(SharedString::from_static(""));
                };
                Ok(SharedString::from(format!(
                    "Nodes: {} · Signals: {}",
                    snap.total_node_count, snap.signal_count
                )))
            }
        })
        .expect("inspector footer counts");

    let is_anim = cx
        .derived({
            let ctrl = ctrl.clone();
            move |r| {
                Ok(r.read(ctrl.snapshot)?
                    .as_ref()
                    .is_some_and(|s| s.frame_stats.requests_animation_frame))
            }
        })
        .expect("inspector footer anim");

    let anim_label = cx
        .derived(move |r| {
            Ok(if *r.read(is_anim)? {
                SharedString::from_static("Anim")
            } else {
                SharedString::from_static("Idle")
            })
        })
        .expect("inspector footer anim label");

    let anim_dot = cx
        .derived(move |r| {
            Ok(if *r.read(is_anim)? {
                rgb(0xf59e0b)
            } else {
                rgb(0x22c55e)
            })
        })
        .expect("inspector footer anim dot");

    div()
        .inspector_ignored()
        .w_full()
        .h(px(23.0))
        .flex_shrink(0.0)
        .px(px(8.0))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .overflow_hidden()
        .border_t(px(1.0))
        .bind_style(palette, false, |p, s| s.bg(p.chrome).border_color(p.border))
        .child(
            text(Property::from_signal(perf_text, Clone::clone))
                .text_size(px(10.0))
                .line_height(px(14.0))
                .whitespace_nowrap()
                .bind_style(palette, false, |p, s| s.text_color(p.muted)),
        )
        .child(
            div()
                .inspector_ignored()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .flex_shrink(0.0)
                .child(
                    div()
                        .inspector_ignored()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(4.0))
                        .child(
                            div()
                                .inspector_ignored()
                                .w(px(6.0))
                                .h(px(6.0))
                                .rounded(px(99.0))
                                .bg(anim_dot),
                        )
                        .child(
                            text(Property::from_signal(anim_label, Clone::clone))
                                .text_size(px(10.0))
                                .line_height(px(14.0))
                                .whitespace_nowrap()
                                .bind_style(palette, false, |p, s| s.text_color(p.muted)),
                        ),
                )
                .child(
                    text(Property::from_signal(counts_text, Clone::clone))
                        .text_size(px(10.0))
                        .line_height(px(14.0))
                        .whitespace_nowrap()
                        .bind_style(palette, false, |p, s| s.text_color(p.muted)),
                ),
        )
}

type DetailsClickAction = Box<dyn Fn(&mut Context<'_>) -> Result<()>>;

fn details_tab_bar(
    ctrl: InspectorController,
    palette: Signal<InspectorPalette>,
    is_computed: Signal<bool>,
    is_styles: Signal<bool>,
    styles_label: Signal<SharedString>,
    has_any_overrides: Signal<bool>,
) -> impl IntoElement + 'static {
    let tab_btn =
        move |label: Property<SharedString>, active: Signal<bool>, on_click: DetailsClickAction| {
            component(move |cx: &mut Context<'_>| {
                let fg = cx
                    .derived(move |r| {
                        let p = *r.read(palette)?;
                        Ok(if *r.read(active)? { p.accent } else { p.muted })
                    })
                    .expect("details tab fg");
                let border_col = cx
                    .derived(move |r| {
                        let p = *r.read(palette)?;
                        Ok(if *r.read(active)? {
                            p.accent
                        } else {
                            Rgba::new(0, 0, 0, 0)
                        })
                    })
                    .expect("details tab border");
                div()
                    .inspector_ignored()
                    .h(px(26.0))
                    .px(px(10.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .border_b(px(2.0))
                    .border_color(border_col)
                    .cursor(Cursor::Pointer)
                    .on_pointer_down(move |ev, cx| {
                        if ev.is_primary_action() {
                            on_click(cx)?;
                        }
                        Ok(())
                    })
                    .child(
                        text(label)
                            .text_size(px(11.0))
                            .font_weight(600)
                            .line_height(px(14.0))
                            .whitespace_nowrap()
                            .text_color(fg),
                    )
            })
        };

    let tab_sig_a = ctrl.details_tab;
    let tab_sig_b = ctrl.details_tab;
    let reset_all_ctrl = ctrl.clone();

    div()
        .inspector_ignored()
        .w_full()
        .h(px(26.0))
        .flex_shrink(0.0)
        .px(px(4.0))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .border_b(px(1.0))
        .bind_style(palette, false, |p, s| s.bg(p.chrome).border_color(p.border))
        .child(
            div()
                .inspector_ignored()
                .flex()
                .flex_row()
                .items_center()
                .child(tab_btn(
                    Property::from_signal(styles_label, Clone::clone),
                    is_styles,
                    Box::new(move |cx| cx.set(tab_sig_b, DetailsTab::Styles)),
                ))
                .child(tab_btn(
                    SharedString::from_static("Computed").into(),
                    is_computed,
                    Box::new(move |cx| cx.set(tab_sig_a, DetailsTab::Computed)),
                )),
        )
        .child_when(has_any_overrides, move || {
            let reset_ctrl = reset_all_ctrl.clone();
            pill_btn("Reset All", palette, false, move |cx| {
                reset_ctrl.reset_all_overrides(cx)
            })
        })
}

fn selected_details_view(
    ctrl: InspectorController,
    model: Signal<Option<DetailsModel>>,
    palette: Signal<InspectorPalette>,
    is_computed_tab: Signal<bool>,
    is_styles_tab: Signal<bool>,
) -> impl IntoElement + 'static {
    component(move |cx: &mut Context<'_>| {
        let header_sig = cx
            .derived(move |r| {
                Ok(r.read(model)?
                    .as_ref()
                    .map(|m| m.header.clone())
                    .unwrap_or_default())
            })
            .expect("details header");
        let sub_sig = cx
            .derived(move |r| {
                Ok(r.read(model)?
                    .as_ref()
                    .map(|m| m.sub_header.clone())
                    .unwrap_or_default())
            })
            .expect("details subheader");
        let source_sig = cx
            .derived(move |r| {
                Ok(r.read(model)?
                    .as_ref()
                    .and_then(|m| m.source_location.clone())
                    .unwrap_or_default())
            })
            .expect("details source");
        let has_source = cx
            .derived(move |r| Ok(!r.read(source_sig)?.is_empty()))
            .expect("details has source");
        let box_sig = cx
            .derived(move |r| {
                Ok(r.read(model)?
                    .as_ref()
                    .map(|m| m.box_model)
                    .unwrap_or_default())
            })
            .expect("details box model");

        let prop_rows = cx
            .derived(move |r| {
                let mut rows: Vec<DetailsListItem> = Vec::new();
                if let Some(m) = r.read(model)?.as_ref() {
                    for (title, entries) in &m.sections {
                        rows.push(DetailsListItem::Section(title));
                        for entry in entries {
                            rows.push(DetailsListItem::Prop(entry.clone()));
                        }
                    }
                }
                Ok(rows)
            })
            .expect("details prop rows");

        let header = div()
            .inspector_ignored()
            .w_full()
            .px(px(10.0))
            .py(px(7.0))
            .flex()
            .flex_col()
            .items_stretch()
            .gap(px(2.0))
            .overflow_hidden()
            .border_b(px(1.0))
            .bind_style(palette, false, |p, s| s.border_color(p.border))
            .child(
                text(Property::from_signal(header_sig, Clone::clone))
                    .text_size(px(12.0))
                    .font_weight(600)
                    .line_height(px(16.0))
                    .bind_style(palette, false, |p, s| s.text_color(p.tag_color)),
            )
            .child(
                text(Property::from_signal(sub_sig, Clone::clone))
                    .text_size(px(10.5))
                    .line_height(px(14.0))
                    .bind_style(palette, false, |p, s| s.text_color(p.muted)),
            )
            .child_when(has_source, move || {
                text(Property::from_signal(source_sig, Clone::clone))
                    .text_size(px(10.0))
                    .line_height(px(13.0))
                    .bind_style(palette, false, |p, s| s.text_color(p.name_color))
            });

        let live_ctrl = ctrl.clone();

        div()
            .inspector_ignored()
            .w_full()
            .flex()
            .flex_col()
            .items_stretch()
            .child(header)
            .child_when(is_styles_tab, move || {
                live_styles_editor(live_ctrl.clone(), palette)
            })
            .child_when(is_computed_tab, move || {
                component(move |cx: &mut Context<'_>| {
                    let diagram = box_model_diagram(box_sig, palette, cx);
                    let props_list =
                        solor::uniform_list(prop_rows, px(21.0), move |item: DetailsListItem| {
                            details_list_row(item, palette)
                        })
                        .w_full()
                        .h(Property::from_signal(prop_rows, |rows| {
                            Length::from(px((rows.len() as f32 * 21.0).max(21.0)))
                        }));
                    div()
                        .inspector_ignored()
                        .w_full()
                        .flex()
                        .flex_col()
                        .items_stretch()
                        .child(diagram)
                        .child(props_list)
                })
            })
    })
}

fn pill_btn(
    label: &'static str,
    palette: Signal<InspectorPalette>,
    accent: bool,
    on_click: impl Fn(&mut Context<'_>) -> Result<()> + 'static,
) -> impl IntoElement + 'static {
    div()
        .inspector_ignored()
        .h(px(20.0))
        .px(px(6.0))
        .rounded(px(3.0))
        .border(px(1.0))
        .flex()
        .items_center()
        .justify_center()
        .cursor(Cursor::Pointer)
        .bind_style(palette, false, move |p, s| {
            if accent {
                s.bg(p.accent_soft()).border_color(p.accent_border())
            } else {
                s.bg(p.surface_elevated).border_color(p.border)
            }
        })
        .on_pointer_down(move |ev, cx| {
            if ev.is_primary_action() {
                on_click(cx)?;
            }
            Ok(())
        })
        .child(
            text(label)
                .text_size(px(10.0))
                .line_height(px(12.0))
                .whitespace_nowrap()
                .bind_style(palette, false, move |p, s| {
                    s.text_color(if accent { p.accent } else { p.text })
                }),
        )
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum DetailsListItem {
    Section(&'static str),
    Prop(PropEntry),
}

fn details_list_row(item: DetailsListItem, palette: Signal<InspectorPalette>) -> impl IntoElement {
    match item {
        DetailsListItem::Section(title) => div()
            .inspector_ignored()
            .w_full()
            .h(px(21.0))
            .px(px(10.0))
            .flex()
            .flex_row()
            .items_center()
            .border_t(px(1.0))
            .border_b(px(1.0))
            .bind_style(palette, false, |p, s| s.bg(p.chrome).border_color(p.border))
            .child(
                text(title)
                    .text_size(px(10.5))
                    .font_weight(600)
                    .line_height(px(14.0))
                    .bind_style(palette, false, |p, s| s.text_color(p.text)),
            ),
        DetailsListItem::Prop(entry) => {
            let mut val_row = div()
                .inspector_ignored()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(5.0))
                .overflow_hidden();
            if let Some(color) = entry.swatch {
                val_row = val_row.child(
                    div()
                        .inspector_ignored()
                        .w(px(10.0))
                        .h(px(10.0))
                        .flex_shrink(0.0)
                        .rounded(px(2.0))
                        .border(px(1.0))
                        .bg(color)
                        .bind_style(palette, false, |p, s| s.border_color(p.border)),
                );
            }
            val_row = val_row.child(
                text(entry.value)
                    .text_size(px(11.0))
                    .line_height(px(15.0))
                    .whitespace_nowrap()
                    .bind_style(palette, false, |p, s| s.text_color(p.text)),
            );

            div()
                .inspector_ignored()
                .w_full()
                .h(px(21.0))
                .px(px(10.0))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .child(
                    div()
                        .inspector_ignored()
                        .w(px(96.0))
                        .flex_shrink(0.0)
                        .child(
                            text(entry.key)
                                .text_size(px(10.5))
                                .line_height(px(15.0))
                                .whitespace_nowrap()
                                .bind_style(palette, false, |p, s| s.text_color(p.muted)),
                        ),
                )
                .child(val_row)
        }
    }
}

fn box_model_diagram(
    box_sig: Signal<InspectorBoxModel>,
    palette: Signal<InspectorPalette>,
    cx: &mut Context<'_>,
) -> impl IntoElement + 'static {
    let m_top = cx
        .derived(move |r| {
            Ok(SharedString::from(fmt_edge(
                r.read(box_sig)?.margin.top.get(),
            )))
        })
        .expect("m_top");
    let m_right = cx
        .derived(move |r| {
            Ok(SharedString::from(fmt_edge(
                r.read(box_sig)?.margin.right.get(),
            )))
        })
        .expect("m_right");
    let m_bottom = cx
        .derived(move |r| {
            Ok(SharedString::from(fmt_edge(
                r.read(box_sig)?.margin.bottom.get(),
            )))
        })
        .expect("m_bottom");
    let m_left = cx
        .derived(move |r| {
            Ok(SharedString::from(fmt_edge(
                r.read(box_sig)?.margin.left.get(),
            )))
        })
        .expect("m_left");

    let b_top = cx
        .derived(move |r| {
            Ok(SharedString::from(fmt_edge(
                r.read(box_sig)?.border.top.get(),
            )))
        })
        .expect("b_top");
    let b_right = cx
        .derived(move |r| {
            Ok(SharedString::from(fmt_edge(
                r.read(box_sig)?.border.right.get(),
            )))
        })
        .expect("b_right");
    let b_bottom = cx
        .derived(move |r| {
            Ok(SharedString::from(fmt_edge(
                r.read(box_sig)?.border.bottom.get(),
            )))
        })
        .expect("b_bottom");
    let b_left = cx
        .derived(move |r| {
            Ok(SharedString::from(fmt_edge(
                r.read(box_sig)?.border.left.get(),
            )))
        })
        .expect("b_left");

    let p_top = cx
        .derived(move |r| {
            Ok(SharedString::from(fmt_edge(
                r.read(box_sig)?.padding.top.get(),
            )))
        })
        .expect("p_top");
    let p_right = cx
        .derived(move |r| {
            Ok(SharedString::from(fmt_edge(
                r.read(box_sig)?.padding.right.get(),
            )))
        })
        .expect("p_right");
    let p_bottom = cx
        .derived(move |r| {
            Ok(SharedString::from(fmt_edge(
                r.read(box_sig)?.padding.bottom.get(),
            )))
        })
        .expect("p_bottom");
    let p_left = cx
        .derived(move |r| {
            Ok(SharedString::from(fmt_edge(
                r.read(box_sig)?.padding.left.get(),
            )))
        })
        .expect("p_left");

    let content_label = cx
        .derived(move |r| {
            let cs = r.read(box_sig)?.content_size;
            Ok(SharedString::from(format!(
                "{} × {}",
                fmt_px(cs.width.get()),
                fmt_px(cs.height.get()),
            )))
        })
        .expect("content_label");

    let edge_txt = |sig: Signal<SharedString>| {
        text(Property::from_signal(sig, Clone::clone))
            .text_size(px(9.5))
            .line_height(px(12.0))
            .whitespace_nowrap()
            .bind_style(palette, false, |p, s| s.text_color(p.text))
    };

    let content_box = div()
        .inspector_ignored()
        .min_w(px(72.0))
        .px(px(8.0))
        .py(px(5.0))
        .flex()
        .items_center()
        .justify_center()
        .border(px(1.0))
        .bind_style(palette, false, |p, s| {
            s.bg(p.box_content).border_color(p.border)
        })
        .child(
            text(Property::from_signal(content_label, Clone::clone))
                .text_size(px(10.0))
                .font_weight(600)
                .line_height(px(13.0))
                .whitespace_nowrap()
                .bind_style(palette, false, |p, s| s.text_color(p.text)),
        );

    let padding_box = nested_layer(
        "padding",
        p_top,
        p_right,
        p_bottom,
        p_left,
        palette,
        |p| p.box_padding,
        content_box,
        edge_txt,
    );
    let border_box = nested_layer(
        "border",
        b_top,
        b_right,
        b_bottom,
        b_left,
        palette,
        |p| p.box_border,
        padding_box,
        edge_txt,
    );
    let margin_box = nested_layer(
        "margin",
        m_top,
        m_right,
        m_bottom,
        m_left,
        palette,
        |p| p.box_margin,
        border_box,
        edge_txt,
    );

    div()
        .inspector_ignored()
        .w_full()
        .px(px(10.0))
        .py(px(8.0))
        .flex()
        .items_center()
        .justify_center()
        .child(margin_box)
}

#[allow(clippy::too_many_arguments)]
fn nested_layer<E: IntoElement, T: IntoElement>(
    label: &'static str,
    top: Signal<SharedString>,
    right: Signal<SharedString>,
    bottom: Signal<SharedString>,
    left: Signal<SharedString>,
    palette: Signal<InspectorPalette>,
    bg_fn: fn(&InspectorPalette) -> Rgba,
    inner: E,
    edge_txt: impl Fn(Signal<SharedString>) -> T,
) -> impl IntoElement {
    div()
        .inspector_ignored()
        .flex()
        .flex_col()
        .items_center()
        .px(px(4.0))
        .py(px(2.0))
        .border(px(1.0))
        .bind_style(palette, false, move |p, s| {
            s.bg(bg_fn(p)).border_color(p.border)
        })
        .child(
            div()
                .inspector_ignored()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(4.0))
                .child(
                    text(label)
                        .text_size(px(8.5))
                        .line_height(px(11.0))
                        .whitespace_nowrap()
                        .bind_style(palette, false, |p, s| s.text_color(p.text)),
                )
                .child(edge_txt(top))
                .child(div().inspector_ignored().w(px(24.0))),
        )
        .child(
            div()
                .inspector_ignored()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(4.0))
                .child(
                    div()
                        .inspector_ignored()
                        .min_w(px(16.0))
                        .flex()
                        .justify_center()
                        .child(edge_txt(left)),
                )
                .child(inner)
                .child(
                    div()
                        .inspector_ignored()
                        .min_w(px(16.0))
                        .flex()
                        .justify_center()
                        .child(edge_txt(right)),
                ),
        )
        .child(edge_txt(bottom))
}
