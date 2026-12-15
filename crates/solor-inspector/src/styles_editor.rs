//! Rich DevTools Live Styles editor with grouped collapsible sections, inline CSS-like
//! numeric/length/edge/hex-color inputs, active segmented toggles, and per-property resets.
use std::rc::Rc;

use anyhow::Result;
use solor::{
    AnyElement, Context, Edges, InspectorNode, InspectorStyleOverride, IntoElement, Length, Pixels,
    Rgba, SharedString, Signal, Styled, component, div,
    layout::FlexDirection,
    percent, px, rgb,
    style::{Align, Corners, Cursor, Distribution, FlexWrap, Property},
    text,
    text::TextInputState,
};
use solor_widgets::TextInput;

use crate::{palette::InspectorPalette, state::InspectorController};

// ============================================================================
// CSS-style value parsers & formatters
// ============================================================================

pub(crate) fn fmt_px(val: f32) -> String {
    if (val - val.round()).abs() < 0.05 {
        format!("{:.0}", val.round())
    } else {
        format!("{val:.1}")
    }
}

pub(crate) fn fmt_rgba(color: Rgba) -> String {
    if color.alpha == 255 {
        format!("#{:02x}{:02x}{:02x}", color.red, color.green, color.blue)
    } else {
        format!(
            "#{:02x}{:02x}{:02x}{:02x}",
            color.red, color.green, color.blue, color.alpha
        )
    }
}

fn fmt_edges_short(e: Edges) -> String {
    let (t, r, b, l) = (e.top.get(), e.right.get(), e.bottom.get(), e.left.get());
    if (t - r).abs() < 0.05 && (r - b).abs() < 0.05 && (b - l).abs() < 0.05 {
        fmt_px(t)
    } else if (t - b).abs() < 0.05 && (r - l).abs() < 0.05 {
        format!("{} {}", fmt_px(t), fmt_px(r))
    } else {
        format!("{} {} {} {}", fmt_px(t), fmt_px(r), fmt_px(b), fmt_px(l))
    }
}

fn fmt_corners_short(c: Corners<Pixels>) -> String {
    let (tl, tr, br, bl) = (
        c.top_left.get(),
        c.top_right.get(),
        c.bottom_right.get(),
        c.bottom_left.get(),
    );
    if (tl - tr).abs() < 0.05 && (tr - br).abs() < 0.05 && (br - bl).abs() < 0.05 {
        fmt_px(tl)
    } else {
        format!(
            "{} {} {} {}",
            fmt_px(tl),
            fmt_px(tr),
            fmt_px(br),
            fmt_px(bl)
        )
    }
}

/// Parses a length token (`"auto"`, `"50%"`, `"240"`, or `"240px"`).
pub(crate) fn parse_length(raw: &str) -> Option<Length> {
    let s = raw.trim().to_ascii_lowercase();
    if s.is_empty() {
        return None;
    }
    if s == "auto" || s == "none" {
        return Some(Length::Auto);
    }
    if let Some(pct) = s.strip_suffix('%') {
        let v: f32 = pct.trim().parse().ok()?;
        return v.is_finite().then(|| percent(v.max(0.0)));
    }
    let num = s.strip_suffix("px").unwrap_or(&s).trim();
    let v: f32 = num.parse().ok()?;
    v.is_finite().then(|| px(v.max(0.0)).into())
}

/// Parses 1, 2, or 4 CSS edge values (`"12"`, `"8 16"`, `"4 8 12 16"`).
pub(crate) fn parse_edges(raw: &str) -> Option<Edges> {
    let parts: Vec<f32> = raw
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|t| !t.is_empty())
        .map(|t| t.trim_end_matches("px").parse::<f32>())
        .collect::<std::result::Result<Vec<_>, _>>()
        .ok()?;
    if parts.iter().any(|v| !v.is_finite()) {
        return None;
    }
    match parts.as_slice() {
        [a] => Some(Edges::all(px(a.max(0.0)))),
        [v, h] => Some(Edges {
            top: px(v.max(0.0)),
            right: px(h.max(0.0)),
            bottom: px(v.max(0.0)),
            left: px(h.max(0.0)),
        }),
        [t, r, b, l] => Some(Edges {
            top: px(t.max(0.0)),
            right: px(r.max(0.0)),
            bottom: px(b.max(0.0)),
            left: px(l.max(0.0)),
        }),
        _ => None,
    }
}

/// Parses 1 or 4 corner radius values (`"8"`, `"999"`, or `"8 8 0 0"`).
pub(crate) fn parse_corners(raw: &str) -> Option<Corners<Pixels>> {
    let parts: Vec<f32> = raw
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|t| !t.is_empty())
        .map(|t| t.trim_end_matches("px").parse::<f32>())
        .collect::<std::result::Result<Vec<_>, _>>()
        .ok()?;
    if parts.iter().any(|v| !v.is_finite()) {
        return None;
    }
    match parts.as_slice() {
        [a] => Some(Corners::all(px(a.max(0.0)))),
        [tl, tr, br, bl] => Some(Corners {
            top_left: px(tl.max(0.0)),
            top_right: px(tr.max(0.0)),
            bottom_right: px(br.max(0.0)),
            bottom_left: px(bl.max(0.0)),
        }),
        _ => None,
    }
}

/// Parses `"none"` / `"clear"` (`Some(None)`) or hex `#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`.
pub(crate) fn parse_color_input(raw: &str) -> Option<Option<Rgba>> {
    let s = raw.trim().to_ascii_lowercase();
    if s.is_empty() {
        return None;
    }
    if s == "none" || s == "clear" || s == "transparent" {
        return Some(None);
    }
    let hex = s.strip_prefix('#').unwrap_or(&s);
    match hex.len() {
        3 => {
            let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
            let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
            let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
            Some(Some(Rgba::new(r, g, b, 255)))
        }
        4 => {
            let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
            let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
            let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
            let a = u8::from_str_radix(&hex[3..4], 16).ok()? * 17;
            Some(Some(Rgba::new(r, g, b, a)))
        }
        6 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            Some(Some(Rgba::new(r, g, b, 255)))
        }
        8 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            let a = u8::from_str_radix(&hex[6..8], 16).ok()?;
            Some(Some(Rgba::new(r, g, b, a)))
        }
        _ => None,
    }
}

// ============================================================================
// Live snapshot projection for Styles panel
// ============================================================================

#[derive(Clone, Debug, PartialEq)]
struct SelectedStyleState {
    visible: bool,
    width: f32,
    height: f32,
    overflow_x: bool,
    overflow_y: bool,
    padding: Edges,
    margin: Edges,
    border: Edges,
    border_color: Option<Rgba>,
    background_color: Option<Rgba>,
    corner_radii: Corners<Pixels>,
    opacity: f32,
    z_index: i32,
    is_flex: bool,
    flex_direction: FlexDirection,
    flex_wrap: FlexWrap,
    gap: f32,
    cross_gap: f32,
    align_items: Align,
    justify_content: Distribution,
    flex_grow: f32,
    flex_shrink: f32,
    align_self: Align,
    ov: InspectorStyleOverride,
}

impl Default for SelectedStyleState {
    fn default() -> Self {
        Self {
            visible: true,
            width: 0.0,
            height: 0.0,
            overflow_x: false,
            overflow_y: false,
            padding: Edges::default(),
            margin: Edges::default(),
            border: Edges::default(),
            border_color: None,
            background_color: None,
            corner_radii: Corners::default(),
            opacity: 1.0,
            z_index: 0,
            is_flex: false,
            flex_direction: FlexDirection::Column,
            flex_wrap: FlexWrap::NoWrap,
            gap: 0.0,
            cross_gap: 0.0,
            align_items: Align::Start,
            justify_content: Distribution::Start,
            flex_grow: 0.0,
            flex_shrink: 0.0,
            align_self: Align::Auto,
            ov: InspectorStyleOverride::default(),
        }
    }
}

fn edit_selected(
    ctrl: &InspectorController,
    cx: &mut Context<'_>,
    f: impl FnOnce(&InspectorNode, &mut InspectorStyleOverride),
) -> Result<()> {
    let Some(sel) = *cx.read(ctrl.selected)? else {
        return Ok(());
    };
    let snap = cx.read(ctrl.snapshot)?.clone();
    let Some(node) = snap.as_deref().and_then(|s| s.get(sel)) else {
        return Ok(());
    };
    ctrl.edit_override(cx, sel, |ov| f(node, ov))
}

fn clear_field(
    ctrl: &InspectorController,
    cx: &mut Context<'_>,
    f: impl FnOnce(&mut InspectorStyleOverride),
) -> Result<()> {
    let Some(sel) = *cx.read(ctrl.selected)? else {
        return Ok(());
    };
    ctrl.edit_override(cx, sel, f)
}

// ============================================================================
// Main Styles editor panel
// ============================================================================

pub(crate) fn live_styles_editor(
    ctrl: InspectorController,
    palette: Signal<InspectorPalette>,
) -> AnyElement {
    component(move |cx: &mut Context<'_>| {
        let state = cx
            .derived({
                let ctrl = ctrl.clone();
                move |r| {
                    let Some(sel) = *r.read(ctrl.selected)? else {
                        return Ok(SelectedStyleState::default());
                    };
                    let ov = r
                        .read(ctrl.overrides)?
                        .iter()
                        .find(|(id, _)| *id == sel)
                        .map(|(_, o)| o.clone())
                        .unwrap_or_default();
                    let Some(snap) = r.read(ctrl.snapshot)?.as_ref() else {
                        return Ok(SelectedStyleState {
                            ov,
                            ..Default::default()
                        });
                    };
                    let Some(node) = snap.get(sel) else {
                        return Ok(SelectedStyleState {
                            ov,
                            ..Default::default()
                        });
                    };
                    let st = &node.style;
                    let flex = st.flex;
                    Ok(SelectedStyleState {
                        visible: node.visible,
                        width: node.bounds.width,
                        height: node.bounds.height,
                        overflow_x: st.overflow_x_clip,
                        overflow_y: st.overflow_y_clip,
                        padding: node.box_model.padding,
                        margin: node.box_model.margin,
                        border: node.box_model.border,
                        border_color: st.border_color,
                        background_color: st.background_color,
                        corner_radii: st.corner_radii,
                        opacity: st.opacity,
                        z_index: st.z_index,
                        is_flex: flex.is_some(),
                        flex_direction: flex.map_or(FlexDirection::Column, |f| f.direction),
                        flex_wrap: flex.map_or(FlexWrap::NoWrap, |f| f.wrap),
                        gap: flex.map_or(0.0, |f| f.gap.get()),
                        cross_gap: flex.map_or(0.0, |f| f.cross_gap.get()),
                        align_items: flex.map_or(Align::Start, |f| f.align_items),
                        justify_content: flex.map_or(Distribution::Start, |f| f.justify_content),
                        flex_grow: st.flex_grow,
                        flex_shrink: st.flex_shrink,
                        align_self: st.align_self,
                        ov,
                    })
                }
            })
            .expect("live styles selected state");

        let sec_box = cx.signal(true);
        let sec_spacing = cx.signal(true);
        let sec_appearance = cx.signal(true);
        let sec_flex = cx.signal(true);
        let sec_flex_item = cx.signal(false);

        let is_flex = cx
            .derived(move |r| Ok(r.read(state)?.is_flex))
            .expect("is flex");
        let has_node_override = cx
            .derived(move |r| Ok(!r.read(state)?.ov.is_empty()))
            .expect("has node override");
        let has_box_ov = cx
            .derived(move |r| {
                let o = &r.read(state)?.ov;
                Ok(o.visible.is_some()
                    || o.width.is_some()
                    || o.height.is_some()
                    || o.min_width.is_some()
                    || o.max_width.is_some()
                    || o.min_height.is_some()
                    || o.max_height.is_some()
                    || o.overflow_clip.is_some())
            })
            .expect("has box ov");
        let has_spacing_ov = cx
            .derived(move |r| {
                let o = &r.read(state)?.ov;
                Ok(o.padding.is_some() || o.margin.is_some())
            })
            .expect("has spacing ov");
        let has_app_ov = cx
            .derived(move |r| {
                let o = &r.read(state)?.ov;
                Ok(o.background.is_some()
                    || o.border_width.is_some()
                    || o.border_color.is_some()
                    || o.border_radius.is_some()
                    || o.opacity.is_some()
                    || o.z_index.is_some())
            })
            .expect("has app ov");
        let has_flex_ov = cx
            .derived(move |r| {
                let o = &r.read(state)?.ov;
                Ok(o.flex_direction.is_some()
                    || o.flex_wrap.is_some()
                    || o.gap.is_some()
                    || o.cross_gap.is_some()
                    || o.align_items.is_some()
                    || o.justify_content.is_some())
            })
            .expect("has flex ov");
        let has_item_ov = cx
            .derived(move |r| {
                let o = &r.read(state)?.ov;
                Ok(o.flex_grow.is_some() || o.flex_shrink.is_some() || o.align_self.is_some())
            })
            .expect("has item ov");

        let reset_ctrl = ctrl.clone();
        let box_ctrl = ctrl.clone();
        let spacing_ctrl = ctrl.clone();
        let app_ctrl = ctrl.clone();
        let flex_ctrl = ctrl.clone();
        let item_ctrl = ctrl.clone();

        div()
            .inspector_ignored()
            .w_full()
            .flex()
            .flex_col()
            .items_stretch()
            .pb(px(12.0))
            .child_when(has_node_override, move || {
                let rc = reset_ctrl.clone();
                div()
                    .inspector_ignored()
                    .w_full()
                    .px(px(10.0))
                    .py(px(5.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .border_b(px(1.0))
                    .bind_style(palette, false, |p, s| {
                        s.bg(p.accent_soft()).border_color(p.border_subtle())
                    })
                    .child(
                        text("Live overrides active on this node")
                            .text_size(px(10.0))
                            .font_weight(600)
                            .line_height(px(14.0))
                            .bind_style(palette, false, |p, s| s.text_color(p.accent)),
                    )
                    .child(mini_btn("Reset Node", false, palette, move |cx| {
                        if let Some(sel) = *cx.read(rc.selected)? {
                            rc.reset_node_override(cx, sel)?;
                        }
                        Ok(())
                    }))
            })
            .child(section_header("Box & Size", sec_box, has_box_ov, palette))
            .child_when(sec_box, move || {
                box_size_section(box_ctrl.clone(), state, palette)
            })
            .child(section_header(
                "Spacing",
                sec_spacing,
                has_spacing_ov,
                palette,
            ))
            .child_when(sec_spacing, move || {
                spacing_section(spacing_ctrl.clone(), state, palette)
            })
            .child(section_header(
                "Appearance",
                sec_appearance,
                has_app_ov,
                palette,
            ))
            .child_when(sec_appearance, move || {
                appearance_section(app_ctrl.clone(), state, palette)
            })
            .child_when(is_flex, move || {
                let fc = flex_ctrl.clone();
                div()
                    .inspector_ignored()
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_stretch()
                    .child(section_header(
                        "Flex Container",
                        sec_flex,
                        has_flex_ov,
                        palette,
                    ))
                    .child_when(sec_flex, move || {
                        flex_container_section(fc.clone(), state, palette)
                    })
            })
            .child(section_header(
                "Flex Item",
                sec_flex_item,
                has_item_ov,
                palette,
            ))
            .child_when(sec_flex_item, move || {
                flex_item_section(item_ctrl.clone(), state, palette)
            })
    })
    .into_element()
}

// ============================================================================
// Section 1: Box & Size
// ============================================================================

fn box_size_section(
    ctrl: InspectorController,
    state: Signal<SelectedStyleState>,
    palette: Signal<InspectorPalette>,
) -> AnyElement {
    component(move |cx: &mut Context<'_>| {
        let ov_vis = cx
            .derived(move |r| Ok(r.read(state)?.ov.visible.is_some()))
            .expect("ov_vis");
        let ov_w = cx
            .derived(move |r| Ok(r.read(state)?.ov.width.is_some()))
            .expect("ov_w");
        let ov_h = cx
            .derived(move |r| Ok(r.read(state)?.ov.height.is_some()))
            .expect("ov_h");
        let ov_wlim = cx
            .derived(move |r| {
                let o = &r.read(state)?.ov;
                Ok(o.min_width.is_some() || o.max_width.is_some())
            })
            .expect("ov_wlim");
        let ov_hlim = cx
            .derived(move |r| {
                let o = &r.read(state)?.ov;
                Ok(o.min_height.is_some() || o.max_height.is_some())
            })
            .expect("ov_hlim");
        let ov_clip = cx
            .derived(move |r| Ok(r.read(state)?.ov.overflow_clip.is_some()))
            .expect("ov_clip");

        let is_vis = cx
            .derived(move |r| Ok(r.read(state)?.visible))
            .expect("is_vis");
        let is_hid = cx
            .derived(move |r| Ok(!r.read(state)?.visible))
            .expect("is_hid");

        let w_ph = cx
            .derived(move |r| {
                Ok(SharedString::from(format!(
                    "{}px",
                    fmt_px(r.read(state)?.width)
                )))
            })
            .expect("w_ph");
        let h_ph = cx
            .derived(move |r| {
                Ok(SharedString::from(format!(
                    "{}px",
                    fmt_px(r.read(state)?.height)
                )))
            })
            .expect("h_ph");

        let ov_auto_clip = cx
            .derived(move |r| {
                let s = r.read(state)?;
                Ok(!s.overflow_x && !s.overflow_y)
            })
            .expect("clip auto");
        let ov_xy_clip = cx
            .derived(move |r| {
                let s = r.read(state)?;
                Ok(s.overflow_x && s.overflow_y)
            })
            .expect("clip xy");
        let ov_x_clip = cx
            .derived(move |r| {
                let s = r.read(state)?;
                Ok(s.overflow_x && !s.overflow_y)
            })
            .expect("clip x");
        let ov_y_clip = cx
            .derived(move |r| {
                let s = r.read(state)?;
                Ok(!s.overflow_x && s.overflow_y)
            })
            .expect("clip y");

        let c = ctrl.clone();
        let vis_row = prop_row(
            "visibility",
            ov_vis,
            palette,
            {
                let c = c.clone();
                move |cx| clear_field(&c, cx, |o| o.visible = None)
            },
            segmented_group(
                palette,
                vec![
                    seg_item("Visible", is_vis, palette, {
                        let c = c.clone();
                        move |cx| edit_selected(&c, cx, |_, o| o.visible = Some(true))
                    }),
                    seg_item("Hidden", is_hid, palette, {
                        let c = c.clone();
                        move |cx| edit_selected(&c, cx, |_, o| o.visible = Some(false))
                    }),
                ],
            ),
        );

        let width_row = prop_row(
            "width",
            ov_w,
            palette,
            {
                let c = c.clone();
                move |cx| clear_field(&c, cx, |o| o.width = None)
            },
            div()
                .inspector_ignored()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(4.0))
                .child(inline_input(
                    px(68.0),
                    Property::from_signal(w_ph, Clone::clone),
                    palette,
                    {
                        let c = c.clone();
                        move |raw, cx| {
                            if let Some(len) = parse_length(raw) {
                                edit_selected(&c, cx, |_, o| o.width = Some(len))?;
                            }
                            Ok(())
                        }
                    },
                ))
                .child(mini_btn("−8", false, palette, {
                    let c = c.clone();
                    move |cx| {
                        edit_selected(&c, cx, |n, o| {
                            o.width = Some(px((n.bounds.width - 8.0).max(0.0)).into())
                        })
                    }
                }))
                .child(mini_btn("+8", false, palette, {
                    let c = c.clone();
                    move |cx| {
                        edit_selected(&c, cx, |n, o| {
                            o.width = Some(px(n.bounds.width + 8.0).into())
                        })
                    }
                }))
                .child(mini_btn("Auto", false, palette, {
                    let c = c.clone();
                    move |cx| edit_selected(&c, cx, |_, o| o.width = Some(Length::Auto))
                })),
        );

        let height_row = prop_row(
            "height",
            ov_h,
            palette,
            {
                let c = c.clone();
                move |cx| clear_field(&c, cx, |o| o.height = None)
            },
            div()
                .inspector_ignored()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(4.0))
                .child(inline_input(
                    px(68.0),
                    Property::from_signal(h_ph, Clone::clone),
                    palette,
                    {
                        let c = c.clone();
                        move |raw, cx| {
                            if let Some(len) = parse_length(raw) {
                                edit_selected(&c, cx, |_, o| o.height = Some(len))?;
                            }
                            Ok(())
                        }
                    },
                ))
                .child(mini_btn("−8", false, palette, {
                    let c = c.clone();
                    move |cx| {
                        edit_selected(&c, cx, |n, o| {
                            o.height = Some(px((n.bounds.height - 8.0).max(0.0)).into())
                        })
                    }
                }))
                .child(mini_btn("+8", false, palette, {
                    let c = c.clone();
                    move |cx| {
                        edit_selected(&c, cx, |n, o| {
                            o.height = Some(px(n.bounds.height + 8.0).into())
                        })
                    }
                }))
                .child(mini_btn("Auto", false, palette, {
                    let c = c.clone();
                    move |cx| edit_selected(&c, cx, |_, o| o.height = Some(Length::Auto))
                })),
        );

        let w_limits_row = prop_row(
            "width bounds",
            ov_wlim,
            palette,
            {
                let c = c.clone();
                move |cx| {
                    clear_field(&c, cx, |o| {
                        o.min_width = None;
                        o.max_width = None;
                    })
                }
            },
            div()
                .inspector_ignored()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(4.0))
                .child(inline_input(
                    px(68.0),
                    SharedString::from_static("min").into(),
                    palette,
                    {
                        let c = c.clone();
                        move |raw, cx| {
                            if let Some(len) = parse_length(raw) {
                                edit_selected(&c, cx, |_, o| o.min_width = Some(len))?;
                            }
                            Ok(())
                        }
                    },
                ))
                .child(
                    text("/")
                        .text_size(px(10.0))
                        .bind_style(palette, false, |p, s| s.text_color(p.muted)),
                )
                .child(inline_input(
                    px(68.0),
                    SharedString::from_static("max").into(),
                    palette,
                    {
                        let c = c.clone();
                        move |raw, cx| {
                            if let Some(len) = parse_length(raw) {
                                edit_selected(&c, cx, |_, o| o.max_width = Some(len))?;
                            }
                            Ok(())
                        }
                    },
                )),
        );

        let h_limits_row = prop_row(
            "height bounds",
            ov_hlim,
            palette,
            {
                let c = c.clone();
                move |cx| {
                    clear_field(&c, cx, |o| {
                        o.min_height = None;
                        o.max_height = None;
                    })
                }
            },
            div()
                .inspector_ignored()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(4.0))
                .child(inline_input(
                    px(68.0),
                    SharedString::from_static("min").into(),
                    palette,
                    {
                        let c = c.clone();
                        move |raw, cx| {
                            if let Some(len) = parse_length(raw) {
                                edit_selected(&c, cx, |_, o| o.min_height = Some(len))?;
                            }
                            Ok(())
                        }
                    },
                ))
                .child(
                    text("/")
                        .text_size(px(10.0))
                        .bind_style(palette, false, |p, s| s.text_color(p.muted)),
                )
                .child(inline_input(
                    px(68.0),
                    SharedString::from_static("max").into(),
                    palette,
                    {
                        let c = c.clone();
                        move |raw, cx| {
                            if let Some(len) = parse_length(raw) {
                                edit_selected(&c, cx, |_, o| o.max_height = Some(len))?;
                            }
                            Ok(())
                        }
                    },
                )),
        );

        let clip_row = prop_row(
            "overflow",
            ov_clip,
            palette,
            {
                let c = c.clone();
                move |cx| clear_field(&c, cx, |o| o.overflow_clip = None)
            },
            segmented_group(
                palette,
                vec![
                    seg_item("Auto", ov_auto_clip, palette, {
                        let c = c.clone();
                        move |cx| {
                            edit_selected(&c, cx, |_, o| o.overflow_clip = Some((false, false)))
                        }
                    }),
                    seg_item("Clip", ov_xy_clip, palette, {
                        let c = c.clone();
                        move |cx| edit_selected(&c, cx, |_, o| o.overflow_clip = Some((true, true)))
                    }),
                    seg_item("X", ov_x_clip, palette, {
                        let c = c.clone();
                        move |cx| {
                            edit_selected(&c, cx, |_, o| o.overflow_clip = Some((true, false)))
                        }
                    }),
                    seg_item("Y", ov_y_clip, palette, {
                        let c = c.clone();
                        move |cx| {
                            edit_selected(&c, cx, |_, o| o.overflow_clip = Some((false, true)))
                        }
                    }),
                ],
            ),
        );

        section_body()
            .child(vis_row)
            .child(width_row)
            .child(height_row)
            .child(w_limits_row)
            .child(h_limits_row)
            .child(clip_row)
    })
    .into_element()
}

// ============================================================================
// Section 2: Spacing (Padding & Margin shorthand + quick steppers)
// ============================================================================

fn spacing_section(
    ctrl: InspectorController,
    state: Signal<SelectedStyleState>,
    palette: Signal<InspectorPalette>,
) -> AnyElement {
    component(move |cx: &mut Context<'_>| {
        let ov_pad = cx
            .derived(move |r| Ok(r.read(state)?.ov.padding.is_some()))
            .expect("ov_pad");
        let ov_mar = cx
            .derived(move |r| Ok(r.read(state)?.ov.margin.is_some()))
            .expect("ov_mar");
        let pad_ph = cx
            .derived(move |r| Ok(SharedString::from(fmt_edges_short(r.read(state)?.padding))))
            .expect("pad_ph");
        let mar_ph = cx
            .derived(move |r| Ok(SharedString::from(fmt_edges_short(r.read(state)?.margin))))
            .expect("mar_ph");

        let c = ctrl.clone();
        let pad_row = prop_row(
            "padding",
            ov_pad,
            palette,
            {
                let c = c.clone();
                move |cx| clear_field(&c, cx, |o| o.padding = None)
            },
            div()
                .inspector_ignored()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(4.0))
                .child(inline_input(
                    px(88.0),
                    Property::from_signal(pad_ph, Clone::clone),
                    palette,
                    {
                        let c = c.clone();
                        move |raw, cx| {
                            if let Some(edges) = parse_edges(raw) {
                                edit_selected(&c, cx, |_, o| o.padding = Some(edges))?;
                            }
                            Ok(())
                        }
                    },
                ))
                .child(mini_btn("−4", false, palette, {
                    let c = c.clone();
                    move |cx| {
                        edit_selected(&c, cx, |n, o| {
                            let cur = o.padding.unwrap_or(n.box_model.padding);
                            o.padding = Some(Edges {
                                top: px((cur.top.get() - 4.0).max(0.0)),
                                right: px((cur.right.get() - 4.0).max(0.0)),
                                bottom: px((cur.bottom.get() - 4.0).max(0.0)),
                                left: px((cur.left.get() - 4.0).max(0.0)),
                            });
                        })
                    }
                }))
                .child(mini_btn("+4", false, palette, {
                    let c = c.clone();
                    move |cx| {
                        edit_selected(&c, cx, |n, o| {
                            let cur = o.padding.unwrap_or(n.box_model.padding);
                            o.padding = Some(Edges {
                                top: px(cur.top.get() + 4.0),
                                right: px(cur.right.get() + 4.0),
                                bottom: px(cur.bottom.get() + 4.0),
                                left: px(cur.left.get() + 4.0),
                            });
                        })
                    }
                }))
                .child(mini_btn("0", false, palette, {
                    let c = c.clone();
                    move |cx| edit_selected(&c, cx, |_, o| o.padding = Some(Edges::all(px(0.0))))
                })),
        );

        let mar_row = prop_row(
            "margin",
            ov_mar,
            palette,
            {
                let c = c.clone();
                move |cx| clear_field(&c, cx, |o| o.margin = None)
            },
            div()
                .inspector_ignored()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(4.0))
                .child(inline_input(
                    px(88.0),
                    Property::from_signal(mar_ph, Clone::clone),
                    palette,
                    {
                        let c = c.clone();
                        move |raw, cx| {
                            if let Some(edges) = parse_edges(raw) {
                                edit_selected(&c, cx, |_, o| o.margin = Some(edges))?;
                            }
                            Ok(())
                        }
                    },
                ))
                .child(mini_btn("−4", false, palette, {
                    let c = c.clone();
                    move |cx| {
                        edit_selected(&c, cx, |n, o| {
                            let cur = o.margin.unwrap_or(n.box_model.margin);
                            o.margin = Some(Edges {
                                top: px((cur.top.get() - 4.0).max(0.0)),
                                right: px((cur.right.get() - 4.0).max(0.0)),
                                bottom: px((cur.bottom.get() - 4.0).max(0.0)),
                                left: px((cur.left.get() - 4.0).max(0.0)),
                            });
                        })
                    }
                }))
                .child(mini_btn("+4", false, palette, {
                    let c = c.clone();
                    move |cx| {
                        edit_selected(&c, cx, |n, o| {
                            let cur = o.margin.unwrap_or(n.box_model.margin);
                            o.margin = Some(Edges {
                                top: px(cur.top.get() + 4.0),
                                right: px(cur.right.get() + 4.0),
                                bottom: px(cur.bottom.get() + 4.0),
                                left: px(cur.left.get() + 4.0),
                            });
                        })
                    }
                }))
                .child(mini_btn("0", false, palette, {
                    let c = c.clone();
                    move |cx| edit_selected(&c, cx, |_, o| o.margin = Some(Edges::all(px(0.0))))
                })),
        );

        let hint = div().inspector_ignored().w_full().px(px(10.0)).child(
            text("Tip: type 1, 2 (V H), or 4 (T R B L) values and press Enter")
                .text_size(px(9.5))
                .line_height(px(12.0))
                .bind_style(palette, false, |p, s| s.text_color(p.muted)),
        );

        section_body().child(pad_row).child(mar_row).child(hint)
    })
    .into_element()
}

// ============================================================================
// Section 3: Appearance (Background, Border, Radius, Opacity, Z-Index)
// ============================================================================

const BG_SWATCHES: [Rgba; 8] = [
    rgb(0x1e293b),
    rgb(0x334155),
    rgb(0xef4444),
    rgb(0xf97316),
    rgb(0xf59e0b),
    rgb(0x22c55e),
    rgb(0x3b82f6),
    rgb(0x8b5cf6),
];

const BORDER_SWATCHES: [Rgba; 6] = [
    rgb(0x64748b),
    rgb(0xe2e8f0),
    rgb(0x3b82f6),
    rgb(0x22c55e),
    rgb(0xf59e0b),
    rgb(0xef4444),
];

fn appearance_section(
    ctrl: InspectorController,
    state: Signal<SelectedStyleState>,
    palette: Signal<InspectorPalette>,
) -> AnyElement {
    component(move |cx: &mut Context<'_>| {
        let ov_bg = cx
            .derived(move |r| Ok(r.read(state)?.ov.background.is_some()))
            .expect("ov_bg");
        let ov_bw = cx
            .derived(move |r| Ok(r.read(state)?.ov.border_width.is_some()))
            .expect("ov_bw");
        let ov_bc = cx
            .derived(move |r| Ok(r.read(state)?.ov.border_color.is_some()))
            .expect("ov_bc");
        let ov_rad = cx
            .derived(move |r| Ok(r.read(state)?.ov.border_radius.is_some()))
            .expect("ov_rad");
        let ov_op = cx
            .derived(move |r| Ok(r.read(state)?.ov.opacity.is_some()))
            .expect("ov_op");
        let ov_z = cx
            .derived(move |r| Ok(r.read(state)?.ov.z_index.is_some()))
            .expect("ov_z");

        let bg_color = cx
            .derived(move |r| Ok(r.read(state)?.background_color))
            .expect("bg_color");
        let bg_ph = cx
            .derived(move |r| {
                Ok(r.read(state)?
                    .background_color
                    .map(|c| SharedString::from(fmt_rgba(c)))
                    .unwrap_or_else(|| SharedString::from_static("none")))
            })
            .expect("bg_ph");

        let bw_ph = cx
            .derived(move |r| Ok(SharedString::from(fmt_edges_short(r.read(state)?.border))))
            .expect("bw_ph");
        let bc_color = cx
            .derived(move |r| Ok(r.read(state)?.border_color))
            .expect("bc_color");
        let bc_ph = cx
            .derived(move |r| {
                Ok(r.read(state)?
                    .border_color
                    .map(|c| SharedString::from(fmt_rgba(c)))
                    .unwrap_or_else(|| SharedString::from_static("none")))
            })
            .expect("bc_ph");

        let rad_ph = cx
            .derived(move |r| {
                Ok(SharedString::from(fmt_corners_short(
                    r.read(state)?.corner_radii,
                )))
            })
            .expect("rad_ph");
        let op_ph = cx
            .derived(move |r| Ok(SharedString::from(format!("{:.2}", r.read(state)?.opacity))))
            .expect("op_ph");
        let z_ph = cx
            .derived(move |r| Ok(SharedString::from(r.read(state)?.z_index.to_string())))
            .expect("z_ph");

        let c = ctrl.clone();

        let bg_row = prop_row(
            "background",
            ov_bg,
            palette,
            {
                let c = c.clone();
                move |cx| clear_field(&c, cx, |o| o.background = None)
            },
            color_editor_body(bg_color, bg_ph, &BG_SWATCHES, palette, {
                let c = c.clone();
                move |col, cx| edit_selected(&c, cx, |_, o| o.background = Some(col))
            }),
        );

        let bw_row = prop_row(
            "border-width",
            ov_bw,
            palette,
            {
                let c = c.clone();
                move |cx| clear_field(&c, cx, |o| o.border_width = None)
            },
            div()
                .inspector_ignored()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(4.0))
                .child(inline_input(
                    px(72.0),
                    Property::from_signal(bw_ph, Clone::clone),
                    palette,
                    {
                        let c = c.clone();
                        move |raw, cx| {
                            if let Some(edges) = parse_edges(raw) {
                                edit_selected(&c, cx, |_, o| o.border_width = Some(edges))?;
                            }
                            Ok(())
                        }
                    },
                ))
                .child(mini_btn("−1", false, palette, {
                    let c = c.clone();
                    move |cx| {
                        edit_selected(&c, cx, |n, o| {
                            let cur = o.border_width.unwrap_or(n.box_model.border);
                            o.border_width = Some(Edges::all(px((cur.top.get() - 1.0).max(0.0))));
                        })
                    }
                }))
                .child(mini_btn("+1", false, palette, {
                    let c = c.clone();
                    move |cx| {
                        edit_selected(&c, cx, |n, o| {
                            let cur = o.border_width.unwrap_or(n.box_model.border);
                            o.border_width = Some(Edges::all(px(cur.top.get() + 1.0)));
                        })
                    }
                }))
                .child(mini_btn("0", false, palette, {
                    let c = c.clone();
                    move |cx| {
                        edit_selected(&c, cx, |_, o| o.border_width = Some(Edges::all(px(0.0))))
                    }
                })),
        );

        let bc_row = prop_row(
            "border-color",
            ov_bc,
            palette,
            {
                let c = c.clone();
                move |cx| clear_field(&c, cx, |o| o.border_color = None)
            },
            color_editor_body(bc_color, bc_ph, &BORDER_SWATCHES, palette, {
                let c = c.clone();
                move |col, cx| edit_selected(&c, cx, |_, o| o.border_color = Some(col))
            }),
        );

        let r0 = cx
            .derived(move |r| Ok(r.read(state)?.corner_radii.top_left.get().abs() < 0.1))
            .expect("r0");
        let r4 = cx
            .derived(move |r| Ok((r.read(state)?.corner_radii.top_left.get() - 4.0).abs() < 0.2))
            .expect("r4");
        let r8 = cx
            .derived(move |r| Ok((r.read(state)?.corner_radii.top_left.get() - 8.0).abs() < 0.2))
            .expect("r8");
        let r16 = cx
            .derived(move |r| Ok((r.read(state)?.corner_radii.top_left.get() - 16.0).abs() < 0.2))
            .expect("r16");
        let rpill = cx
            .derived(move |r| Ok(r.read(state)?.corner_radii.top_left.get() >= 90.0))
            .expect("rpill");

        let radius_row = prop_row(
            "border-radius",
            ov_rad,
            palette,
            {
                let c = c.clone();
                move |cx| clear_field(&c, cx, |o| o.border_radius = None)
            },
            div()
                .inspector_ignored()
                .flex()
                .flex_col()
                .items_start()
                .gap(px(4.0))
                .child(inline_input(
                    px(88.0),
                    Property::from_signal(rad_ph, Clone::clone),
                    palette,
                    {
                        let c = c.clone();
                        move |raw, cx| {
                            if let Some(corners) = parse_corners(raw) {
                                edit_selected(&c, cx, |_, o| o.border_radius = Some(corners))?;
                            }
                            Ok(())
                        }
                    },
                ))
                .child(segmented_group(
                    palette,
                    vec![
                        seg_item("0", r0, palette, {
                            let c = c.clone();
                            move |cx| {
                                edit_selected(&c, cx, |_, o| {
                                    o.border_radius = Some(Corners::all(px(0.0)))
                                })
                            }
                        }),
                        seg_item("4", r4, palette, {
                            let c = c.clone();
                            move |cx| {
                                edit_selected(&c, cx, |_, o| {
                                    o.border_radius = Some(Corners::all(px(4.0)))
                                })
                            }
                        }),
                        seg_item("8", r8, palette, {
                            let c = c.clone();
                            move |cx| {
                                edit_selected(&c, cx, |_, o| {
                                    o.border_radius = Some(Corners::all(px(8.0)))
                                })
                            }
                        }),
                        seg_item("16", r16, palette, {
                            let c = c.clone();
                            move |cx| {
                                edit_selected(&c, cx, |_, o| {
                                    o.border_radius = Some(Corners::all(px(16.0)))
                                })
                            }
                        }),
                        seg_item("Full", rpill, palette, {
                            let c = c.clone();
                            move |cx| {
                                edit_selected(&c, cx, |_, o| {
                                    o.border_radius = Some(Corners::all(px(999.0)))
                                })
                            }
                        }),
                    ],
                )),
        );

        let op25 = cx
            .derived(move |r| Ok((r.read(state)?.opacity - 0.25).abs() < 0.03))
            .expect("op25");
        let op50 = cx
            .derived(move |r| Ok((r.read(state)?.opacity - 0.5).abs() < 0.03))
            .expect("op50");
        let op75 = cx
            .derived(move |r| Ok((r.read(state)?.opacity - 0.75).abs() < 0.03))
            .expect("op75");
        let op100 = cx
            .derived(move |r| Ok((r.read(state)?.opacity - 1.0).abs() < 0.03))
            .expect("op100");

        let opacity_row = prop_row(
            "opacity",
            ov_op,
            palette,
            {
                let c = c.clone();
                move |cx| clear_field(&c, cx, |o| o.opacity = None)
            },
            div()
                .inspector_ignored()
                .flex()
                .flex_col()
                .items_start()
                .gap(px(4.0))
                .child(
                    div()
                        .inspector_ignored()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(4.0))
                        .child(inline_input(
                            px(56.0),
                            Property::from_signal(op_ph, Clone::clone),
                            palette,
                            {
                                let c = c.clone();
                                move |raw, cx| {
                                    if let Ok(v) = raw.trim().parse::<f32>()
                                        && v.is_finite()
                                    {
                                        edit_selected(&c, cx, |_, o| {
                                            o.opacity = Some(v.clamp(0.0, 1.0))
                                        })?;
                                    }
                                    Ok(())
                                }
                            },
                        ))
                        .child(mini_btn("−0.1", false, palette, {
                            let c = c.clone();
                            move |cx| {
                                edit_selected(&c, cx, |n, o| {
                                    let cur = o.opacity.unwrap_or(n.style.opacity);
                                    o.opacity = Some((cur - 0.1).clamp(0.0, 1.0));
                                })
                            }
                        }))
                        .child(mini_btn("+0.1", false, palette, {
                            let c = c.clone();
                            move |cx| {
                                edit_selected(&c, cx, |n, o| {
                                    let cur = o.opacity.unwrap_or(n.style.opacity);
                                    o.opacity = Some((cur + 0.1).clamp(0.0, 1.0));
                                })
                            }
                        })),
                )
                .child(segmented_group(
                    palette,
                    vec![
                        seg_item("25%", op25, palette, {
                            let c = c.clone();
                            move |cx| edit_selected(&c, cx, |_, o| o.opacity = Some(0.25))
                        }),
                        seg_item("50%", op50, palette, {
                            let c = c.clone();
                            move |cx| edit_selected(&c, cx, |_, o| o.opacity = Some(0.5))
                        }),
                        seg_item("75%", op75, palette, {
                            let c = c.clone();
                            move |cx| edit_selected(&c, cx, |_, o| o.opacity = Some(0.75))
                        }),
                        seg_item("100%", op100, palette, {
                            let c = c.clone();
                            move |cx| edit_selected(&c, cx, |_, o| o.opacity = Some(1.0))
                        }),
                    ],
                )),
        );

        let z_row = prop_row(
            "z-index",
            ov_z,
            palette,
            {
                let c = c.clone();
                move |cx| clear_field(&c, cx, |o| o.z_index = None)
            },
            div()
                .inspector_ignored()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(4.0))
                .child(inline_input(
                    px(56.0),
                    Property::from_signal(z_ph, Clone::clone),
                    palette,
                    {
                        let c = c.clone();
                        move |raw, cx| {
                            if let Ok(v) = raw.trim().parse::<i32>() {
                                edit_selected(&c, cx, |_, o| o.z_index = Some(v))?;
                            }
                            Ok(())
                        }
                    },
                ))
                .child(mini_btn("−1", false, palette, {
                    let c = c.clone();
                    move |cx| {
                        edit_selected(&c, cx, |n, o| {
                            o.z_index = Some(o.z_index.unwrap_or(n.style.z_index) - 1)
                        })
                    }
                }))
                .child(mini_btn("+1", false, palette, {
                    let c = c.clone();
                    move |cx| {
                        edit_selected(&c, cx, |n, o| {
                            o.z_index = Some(o.z_index.unwrap_or(n.style.z_index) + 1)
                        })
                    }
                }))
                .child(mini_btn("0", false, palette, {
                    let c = c.clone();
                    move |cx| edit_selected(&c, cx, |_, o| o.z_index = Some(0))
                })),
        );

        section_body()
            .child(bg_row)
            .child(bw_row)
            .child(bc_row)
            .child(radius_row)
            .child(opacity_row)
            .child(z_row)
    })
    .into_element()
}

// ============================================================================
// Section 4: Flex Container
// ============================================================================

fn flex_container_section(
    ctrl: InspectorController,
    state: Signal<SelectedStyleState>,
    palette: Signal<InspectorPalette>,
) -> AnyElement {
    component(move |cx: &mut Context<'_>| {
        let ov_dir = cx
            .derived(move |r| Ok(r.read(state)?.ov.flex_direction.is_some()))
            .expect("ov_dir");
        let ov_wrap = cx
            .derived(move |r| Ok(r.read(state)?.ov.flex_wrap.is_some()))
            .expect("ov_wrap");
        let ov_gap = cx
            .derived(move |r| {
                let o = &r.read(state)?.ov;
                Ok(o.gap.is_some() || o.cross_gap.is_some())
            })
            .expect("ov_gap");
        let ov_align = cx
            .derived(move |r| Ok(r.read(state)?.ov.align_items.is_some()))
            .expect("ov_align");
        let ov_just = cx
            .derived(move |r| Ok(r.read(state)?.ov.justify_content.is_some()))
            .expect("ov_just");

        let is_row = cx
            .derived(move |r| Ok(r.read(state)?.flex_direction == FlexDirection::Row))
            .expect("is_row");
        let is_col = cx
            .derived(move |r| Ok(r.read(state)?.flex_direction == FlexDirection::Column))
            .expect("is_col");
        let is_rrev = cx
            .derived(move |r| Ok(r.read(state)?.flex_direction == FlexDirection::RowReverse))
            .expect("is_rrev");
        let is_crev = cx
            .derived(move |r| Ok(r.read(state)?.flex_direction == FlexDirection::ColumnReverse))
            .expect("is_crev");

        let is_nowrap = cx
            .derived(move |r| Ok(r.read(state)?.flex_wrap == FlexWrap::NoWrap))
            .expect("is_nowrap");
        let is_wrap = cx
            .derived(move |r| Ok(r.read(state)?.flex_wrap == FlexWrap::Wrap))
            .expect("is_wrap");
        let is_wrev = cx
            .derived(move |r| Ok(r.read(state)?.flex_wrap == FlexWrap::WrapReverse))
            .expect("is_wrev");

        let gap_ph = cx
            .derived(move |r| Ok(SharedString::from(fmt_px(r.read(state)?.gap))))
            .expect("gap_ph");
        let cgap_ph = cx
            .derived(move |r| Ok(SharedString::from(fmt_px(r.read(state)?.cross_gap))))
            .expect("cgap_ph");

        let a_start = cx
            .derived(move |r| Ok(r.read(state)?.align_items == Align::Start))
            .expect("a_start");
        let a_center = cx
            .derived(move |r| Ok(r.read(state)?.align_items == Align::Center))
            .expect("a_center");
        let a_end = cx
            .derived(move |r| Ok(r.read(state)?.align_items == Align::End))
            .expect("a_end");
        let a_stretch = cx
            .derived(move |r| Ok(r.read(state)?.align_items == Align::Stretch))
            .expect("a_stretch");

        let j_start = cx
            .derived(move |r| Ok(r.read(state)?.justify_content == Distribution::Start))
            .expect("j_start");
        let j_center = cx
            .derived(move |r| Ok(r.read(state)?.justify_content == Distribution::Center))
            .expect("j_center");
        let j_end = cx
            .derived(move |r| Ok(r.read(state)?.justify_content == Distribution::End))
            .expect("j_end");
        let j_between = cx
            .derived(move |r| Ok(r.read(state)?.justify_content == Distribution::SpaceBetween))
            .expect("j_between");
        let j_around = cx
            .derived(move |r| Ok(r.read(state)?.justify_content == Distribution::SpaceAround))
            .expect("j_around");
        let j_evenly = cx
            .derived(move |r| Ok(r.read(state)?.justify_content == Distribution::SpaceEvenly))
            .expect("j_evenly");

        let c = ctrl.clone();

        let dir_row = prop_row(
            "direction",
            ov_dir,
            palette,
            {
                let c = c.clone();
                move |cx| clear_field(&c, cx, |o| o.flex_direction = None)
            },
            segmented_group(
                palette,
                vec![
                    seg_item("Row", is_row, palette, {
                        let c = c.clone();
                        move |cx| {
                            edit_selected(&c, cx, |_, o| {
                                o.flex_direction = Some(FlexDirection::Row)
                            })
                        }
                    }),
                    seg_item("Column", is_col, palette, {
                        let c = c.clone();
                        move |cx| {
                            edit_selected(&c, cx, |_, o| {
                                o.flex_direction = Some(FlexDirection::Column)
                            })
                        }
                    }),
                    seg_item("Row Rev", is_rrev, palette, {
                        let c = c.clone();
                        move |cx| {
                            edit_selected(&c, cx, |_, o| {
                                o.flex_direction = Some(FlexDirection::RowReverse)
                            })
                        }
                    }),
                    seg_item("Col Rev", is_crev, palette, {
                        let c = c.clone();
                        move |cx| {
                            edit_selected(&c, cx, |_, o| {
                                o.flex_direction = Some(FlexDirection::ColumnReverse)
                            })
                        }
                    }),
                ],
            ),
        );

        let wrap_row = prop_row(
            "wrap",
            ov_wrap,
            palette,
            {
                let c = c.clone();
                move |cx| clear_field(&c, cx, |o| o.flex_wrap = None)
            },
            segmented_group(
                palette,
                vec![
                    seg_item("No Wrap", is_nowrap, palette, {
                        let c = c.clone();
                        move |cx| edit_selected(&c, cx, |_, o| o.flex_wrap = Some(FlexWrap::NoWrap))
                    }),
                    seg_item("Wrap", is_wrap, palette, {
                        let c = c.clone();
                        move |cx| edit_selected(&c, cx, |_, o| o.flex_wrap = Some(FlexWrap::Wrap))
                    }),
                    seg_item("Wrap Reverse", is_wrev, palette, {
                        let c = c.clone();
                        move |cx| {
                            edit_selected(&c, cx, |_, o| o.flex_wrap = Some(FlexWrap::WrapReverse))
                        }
                    }),
                ],
            ),
        );

        let gap_row = prop_row(
            "gap / cross",
            ov_gap,
            palette,
            {
                let c = c.clone();
                move |cx| {
                    clear_field(&c, cx, |o| {
                        o.gap = None;
                        o.cross_gap = None;
                    })
                }
            },
            div()
                .inspector_ignored()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(4.0))
                .child(inline_input(
                    px(50.0),
                    Property::from_signal(gap_ph, Clone::clone),
                    palette,
                    {
                        let c = c.clone();
                        move |raw, cx| {
                            if let Ok(v) = raw.trim().trim_end_matches("px").parse::<f32>()
                                && v.is_finite()
                            {
                                edit_selected(&c, cx, |_, o| o.gap = Some(px(v.max(0.0))))?;
                            }
                            Ok(())
                        }
                    },
                ))
                .child(
                    text("/")
                        .text_size(px(10.0))
                        .bind_style(palette, false, |p, s| s.text_color(p.muted)),
                )
                .child(inline_input(
                    px(50.0),
                    Property::from_signal(cgap_ph, Clone::clone),
                    palette,
                    {
                        let c = c.clone();
                        move |raw, cx| {
                            if let Ok(v) = raw.trim().trim_end_matches("px").parse::<f32>()
                                && v.is_finite()
                            {
                                edit_selected(&c, cx, |_, o| o.cross_gap = Some(px(v.max(0.0))))?;
                            }
                            Ok(())
                        }
                    },
                ))
                .child(mini_btn("−4", false, palette, {
                    let c = c.clone();
                    move |cx| {
                        edit_selected(&c, cx, |n, o| {
                            let cur = o
                                .gap
                                .map(|g| g.get())
                                .unwrap_or_else(|| n.style.flex.map_or(0.0, |f| f.gap.get()));
                            o.gap = Some(px((cur - 4.0).max(0.0)));
                        })
                    }
                }))
                .child(mini_btn("+4", false, palette, {
                    let c = c.clone();
                    move |cx| {
                        edit_selected(&c, cx, |n, o| {
                            let cur = o
                                .gap
                                .map(|g| g.get())
                                .unwrap_or_else(|| n.style.flex.map_or(0.0, |f| f.gap.get()));
                            o.gap = Some(px(cur + 4.0));
                        })
                    }
                })),
        );

        let align_row = prop_row(
            "align-items",
            ov_align,
            palette,
            {
                let c = c.clone();
                move |cx| clear_field(&c, cx, |o| o.align_items = None)
            },
            segmented_group(
                palette,
                vec![
                    seg_item("Start", a_start, palette, {
                        let c = c.clone();
                        move |cx| edit_selected(&c, cx, |_, o| o.align_items = Some(Align::Start))
                    }),
                    seg_item("Center", a_center, palette, {
                        let c = c.clone();
                        move |cx| edit_selected(&c, cx, |_, o| o.align_items = Some(Align::Center))
                    }),
                    seg_item("End", a_end, palette, {
                        let c = c.clone();
                        move |cx| edit_selected(&c, cx, |_, o| o.align_items = Some(Align::End))
                    }),
                    seg_item("Stretch", a_stretch, palette, {
                        let c = c.clone();
                        move |cx| edit_selected(&c, cx, |_, o| o.align_items = Some(Align::Stretch))
                    }),
                ],
            ),
        );

        let just_row = prop_row(
            "justify",
            ov_just,
            palette,
            {
                let c = c.clone();
                move |cx| clear_field(&c, cx, |o| o.justify_content = None)
            },
            div()
                .inspector_ignored()
                .flex()
                .flex_col()
                .items_start()
                .gap(px(3.0))
                .child(segmented_group(
                    palette,
                    vec![
                        seg_item("Start", j_start, palette, {
                            let c = c.clone();
                            move |cx| {
                                edit_selected(&c, cx, |_, o| {
                                    o.justify_content = Some(Distribution::Start)
                                })
                            }
                        }),
                        seg_item("Center", j_center, palette, {
                            let c = c.clone();
                            move |cx| {
                                edit_selected(&c, cx, |_, o| {
                                    o.justify_content = Some(Distribution::Center)
                                })
                            }
                        }),
                        seg_item("End", j_end, palette, {
                            let c = c.clone();
                            move |cx| {
                                edit_selected(&c, cx, |_, o| {
                                    o.justify_content = Some(Distribution::End)
                                })
                            }
                        }),
                    ],
                ))
                .child(segmented_group(
                    palette,
                    vec![
                        seg_item("Between", j_between, palette, {
                            let c = c.clone();
                            move |cx| {
                                edit_selected(&c, cx, |_, o| {
                                    o.justify_content = Some(Distribution::SpaceBetween)
                                })
                            }
                        }),
                        seg_item("Around", j_around, palette, {
                            let c = c.clone();
                            move |cx| {
                                edit_selected(&c, cx, |_, o| {
                                    o.justify_content = Some(Distribution::SpaceAround)
                                })
                            }
                        }),
                        seg_item("Evenly", j_evenly, palette, {
                            let c = c.clone();
                            move |cx| {
                                edit_selected(&c, cx, |_, o| {
                                    o.justify_content = Some(Distribution::SpaceEvenly)
                                })
                            }
                        }),
                    ],
                )),
        );

        section_body()
            .child(dir_row)
            .child(wrap_row)
            .child(gap_row)
            .child(align_row)
            .child(just_row)
    })
    .into_element()
}

// ============================================================================
// Section 5: Flex Item
// ============================================================================

fn flex_item_section(
    ctrl: InspectorController,
    state: Signal<SelectedStyleState>,
    palette: Signal<InspectorPalette>,
) -> AnyElement {
    component(move |cx: &mut Context<'_>| {
        let ov_grow = cx
            .derived(move |r| Ok(r.read(state)?.ov.flex_grow.is_some()))
            .expect("ov_grow");
        let ov_shrink = cx
            .derived(move |r| Ok(r.read(state)?.ov.flex_shrink.is_some()))
            .expect("ov_shrink");
        let ov_aself = cx
            .derived(move |r| Ok(r.read(state)?.ov.align_self.is_some()))
            .expect("ov_aself");

        let grow_ph = cx
            .derived(move |r| Ok(SharedString::from(fmt_px(r.read(state)?.flex_grow))))
            .expect("grow_ph");
        let shrink_ph = cx
            .derived(move |r| Ok(SharedString::from(fmt_px(r.read(state)?.flex_shrink))))
            .expect("shrink_ph");

        let g0 = cx
            .derived(move |r| Ok(r.read(state)?.flex_grow.abs() < 0.05))
            .expect("g0");
        let g1 = cx
            .derived(move |r| Ok((r.read(state)?.flex_grow - 1.0).abs() < 0.05))
            .expect("g1");
        let g2 = cx
            .derived(move |r| Ok((r.read(state)?.flex_grow - 2.0).abs() < 0.05))
            .expect("g2");

        let s0 = cx
            .derived(move |r| Ok(r.read(state)?.flex_shrink.abs() < 0.05))
            .expect("s0");
        let s1 = cx
            .derived(move |r| Ok((r.read(state)?.flex_shrink - 1.0).abs() < 0.05))
            .expect("s1");

        let as_auto = cx
            .derived(move |r| Ok(r.read(state)?.align_self == Align::Auto))
            .expect("as_auto");
        let as_start = cx
            .derived(move |r| Ok(r.read(state)?.align_self == Align::Start))
            .expect("as_start");
        let as_center = cx
            .derived(move |r| Ok(r.read(state)?.align_self == Align::Center))
            .expect("as_center");
        let as_end = cx
            .derived(move |r| Ok(r.read(state)?.align_self == Align::End))
            .expect("as_end");
        let as_stretch = cx
            .derived(move |r| Ok(r.read(state)?.align_self == Align::Stretch))
            .expect("as_stretch");

        let c = ctrl.clone();

        let grow_row = prop_row(
            "flex-grow",
            ov_grow,
            palette,
            {
                let c = c.clone();
                move |cx| clear_field(&c, cx, |o| o.flex_grow = None)
            },
            div()
                .inspector_ignored()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(4.0))
                .child(inline_input(
                    px(48.0),
                    Property::from_signal(grow_ph, Clone::clone),
                    palette,
                    {
                        let c = c.clone();
                        move |raw, cx| {
                            if let Ok(v) = raw.trim().parse::<f32>()
                                && v.is_finite()
                            {
                                edit_selected(&c, cx, |_, o| o.flex_grow = Some(v.max(0.0)))?;
                            }
                            Ok(())
                        }
                    },
                ))
                .child(segmented_group(
                    palette,
                    vec![
                        seg_item("0", g0, palette, {
                            let c = c.clone();
                            move |cx| edit_selected(&c, cx, |_, o| o.flex_grow = Some(0.0))
                        }),
                        seg_item("1", g1, palette, {
                            let c = c.clone();
                            move |cx| edit_selected(&c, cx, |_, o| o.flex_grow = Some(1.0))
                        }),
                        seg_item("2", g2, palette, {
                            let c = c.clone();
                            move |cx| edit_selected(&c, cx, |_, o| o.flex_grow = Some(2.0))
                        }),
                    ],
                )),
        );

        let shrink_row = prop_row(
            "flex-shrink",
            ov_shrink,
            palette,
            {
                let c = c.clone();
                move |cx| clear_field(&c, cx, |o| o.flex_shrink = None)
            },
            div()
                .inspector_ignored()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(4.0))
                .child(inline_input(
                    px(48.0),
                    Property::from_signal(shrink_ph, Clone::clone),
                    palette,
                    {
                        let c = c.clone();
                        move |raw, cx| {
                            if let Ok(v) = raw.trim().parse::<f32>()
                                && v.is_finite()
                            {
                                edit_selected(&c, cx, |_, o| o.flex_shrink = Some(v.max(0.0)))?;
                            }
                            Ok(())
                        }
                    },
                ))
                .child(segmented_group(
                    palette,
                    vec![
                        seg_item("0", s0, palette, {
                            let c = c.clone();
                            move |cx| edit_selected(&c, cx, |_, o| o.flex_shrink = Some(0.0))
                        }),
                        seg_item("1", s1, palette, {
                            let c = c.clone();
                            move |cx| edit_selected(&c, cx, |_, o| o.flex_shrink = Some(1.0))
                        }),
                    ],
                )),
        );

        let aself_row = prop_row(
            "align-self",
            ov_aself,
            palette,
            {
                let c = c.clone();
                move |cx| clear_field(&c, cx, |o| o.align_self = None)
            },
            segmented_group(
                palette,
                vec![
                    seg_item("Auto", as_auto, palette, {
                        let c = c.clone();
                        move |cx| edit_selected(&c, cx, |_, o| o.align_self = Some(Align::Auto))
                    }),
                    seg_item("Start", as_start, palette, {
                        let c = c.clone();
                        move |cx| edit_selected(&c, cx, |_, o| o.align_self = Some(Align::Start))
                    }),
                    seg_item("Center", as_center, palette, {
                        let c = c.clone();
                        move |cx| edit_selected(&c, cx, |_, o| o.align_self = Some(Align::Center))
                    }),
                    seg_item("End", as_end, palette, {
                        let c = c.clone();
                        move |cx| edit_selected(&c, cx, |_, o| o.align_self = Some(Align::End))
                    }),
                    seg_item("Stretch", as_stretch, palette, {
                        let c = c.clone();
                        move |cx| edit_selected(&c, cx, |_, o| o.align_self = Some(Align::Stretch))
                    }),
                ],
            ),
        );

        section_body()
            .child(grow_row)
            .child(shrink_row)
            .child(aself_row)
    })
    .into_element()
}

// ============================================================================
// Reusable DevTools UI controls
// ============================================================================

fn section_body() -> solor::Div {
    div()
        .inspector_ignored()
        .w_full()
        .py(px(8.0))
        .flex()
        .flex_col()
        .items_stretch()
        .gap(px(6.0))
}

fn section_header(
    title: &'static str,
    open: Signal<bool>,
    has_override: Signal<bool>,
    palette: Signal<InspectorPalette>,
) -> AnyElement {
    component(move |cx: &mut Context<'_>| {
        let hovered = cx.signal(false);
        let arrow = cx
            .derived(move |r| {
                Ok(if *r.read(open)? {
                    SharedString::from_static("▾")
                } else {
                    SharedString::from_static("▸")
                })
            })
            .expect("section arrow");
        let bg = cx
            .derived(move |r| {
                let p = *r.read(palette)?;
                Ok(if *r.read(hovered)? {
                    p.surface_elevated
                } else {
                    p.chrome
                })
            })
            .expect("section header bg");

        div()
            .inspector_ignored()
            .w_full()
            .h(px(26.0))
            .px(px(10.0))
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .border_t(px(1.0))
            .border_b(px(1.0))
            .cursor(Cursor::Pointer)
            .bg(bg)
            .bind_style(palette, false, |p, s| s.border_color(p.border_subtle()))
            .on_hover(move |entered, cx| cx.set(hovered, entered))
            .on_pointer_down(move |ev, cx| {
                if ev.is_primary_action() {
                    let next = !*cx.read(open)?;
                    cx.set(open, next)?;
                }
                Ok(())
            })
            .child(
                div()
                    .inspector_ignored()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(5.0))
                    .child(
                        text(Property::from_signal(arrow, Clone::clone))
                            .text_size(px(10.0))
                            .line_height(px(12.0))
                            .bind_style(palette, false, |p, s| s.text_color(p.muted)),
                    )
                    .child(
                        text(title)
                            .text_size(px(10.5))
                            .font_weight(600)
                            .line_height(px(14.0))
                            .bind_style(palette, false, |p, s| s.text_color(p.text)),
                    ),
            )
            .child_when(has_override, move || {
                div()
                    .inspector_ignored()
                    .w(px(6.0))
                    .h(px(6.0))
                    .rounded(px(99.0))
                    .bind_style(palette, false, |p, s| s.bg(p.accent))
            })
    })
    .into_element()
}

type ResetCb = Rc<dyn Fn(&mut Context<'_>) -> Result<()>>;
type CommitStrCb = Rc<dyn Fn(&str, &mut Context<'_>) -> Result<()>>;
type ApplyColorCb = Rc<dyn Fn(Option<Rgba>, &mut Context<'_>) -> Result<()>>;

fn prop_row(
    label: &'static str,
    overridden: Signal<bool>,
    palette: Signal<InspectorPalette>,
    on_reset: impl Fn(&mut Context<'_>) -> Result<()> + 'static,
    controls: impl IntoElement + 'static,
) -> AnyElement {
    let reset_cb: ResetCb = Rc::new(on_reset);
    let mut controls_slot = Some(controls);
    component(move |cx: &mut Context<'_>| {
        let bar_color = cx
            .derived(move |r| {
                let p = *r.read(palette)?;
                Ok(if *r.read(overridden)? {
                    p.accent
                } else {
                    Rgba::new(0, 0, 0, 0)
                })
            })
            .expect("prop row bar");
        let label_color = cx
            .derived(move |r| {
                let p = *r.read(palette)?;
                Ok(if *r.read(overridden)? {
                    p.accent
                } else {
                    p.muted
                })
            })
            .expect("prop row label color");
        let reset = Rc::clone(&reset_cb);
        let body = controls_slot.take().expect("prop_row controls");

        div()
            .inspector_ignored()
            .w_full()
            .pl(px(10.0))
            .pr(px(10.0))
            .py(px(2.5))
            .border_l(px(2.0))
            .border_color(bar_color)
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .inspector_ignored()
                    .w(px(90.0))
                    .flex_shrink(0.0)
                    .overflow_hidden()
                    .child(
                        text(label)
                            .text_size(px(11.0))
                            .line_height(px(15.0))
                            .whitespace_nowrap()
                            .text_color(label_color),
                    ),
            )
            .child(
                div()
                    .inspector_ignored()
                    .flex_1()
                    .min_w(px(0.0))
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(4.0))
                    .child(body),
            )
            .child_when(overridden, move || {
                let r = Rc::clone(&reset);
                mini_btn("↺", false, palette, move |cx| r(cx))
            })
    })
    .into_element()
}

fn inline_input(
    width: Pixels,
    placeholder: Property<SharedString>,
    palette: Signal<InspectorPalette>,
    on_commit: impl Fn(&str, &mut Context<'_>) -> Result<()> + 'static,
) -> AnyElement {
    let commit: CommitStrCb = Rc::new(on_commit);
    component(move |cx: &mut Context<'_>| {
        let input_sig = cx.signal(TextInputState::new(""));
        let submit_cb = Rc::clone(&commit);
        let blur_cb = Rc::clone(&commit);

        TextInput::new(input_sig)
            .placeholder(placeholder.clone())
            .on_submit(move |val, cx| {
                if !val.trim().is_empty() {
                    submit_cb(val, cx)?;
                    cx.update_in_place(input_sig, |st| *st = TextInputState::new(""))?;
                }
                Ok(())
            })
            .on_blur(move |cx| {
                let val = cx.read(input_sig)?.text().to_string();
                if !val.trim().is_empty() {
                    blur_cb(&val, cx)?;
                    cx.update_in_place(input_sig, |st| *st = TextInputState::new(""))?;
                }
                Ok(())
            })
            .style_with_cx(move |s, state, r| {
                let p = *r.read(palette)?;
                s.width = width.into();
                s.min_width = width.into();
                s.height = px(23.0).into();
                s.font_size = px(11.0);
                s.line_height = px(15.0);
                s.padding = Edges {
                    top: px(0.0),
                    right: px(6.0),
                    bottom: px(0.0),
                    left: px(6.0),
                };
                s.bg = solor::Fill::Solid(p.chrome);
                s.text_color = p.text;
                s.placeholder_color = p.text;
                s.caret_color = p.accent;
                s.border_width = px(1.0);
                s.border_fill = solor::Fill::Solid(if state.focused { p.accent } else { p.border });
                s.radius = Corners::all(px(3.0));
                Ok(())
            })
    })
    .into_element()
}

fn color_editor_body(
    current: Signal<Option<Rgba>>,
    placeholder: Signal<SharedString>,
    swatches: &'static [Rgba],
    palette: Signal<InspectorPalette>,
    on_set: impl Fn(Option<Rgba>, &mut Context<'_>) -> Result<()> + 'static,
) -> AnyElement {
    let apply: ApplyColorCb = Rc::new(on_set);
    component(move |cx: &mut Context<'_>| {
        let preview_bg = cx
            .derived(move |r| Ok(r.read(current)?.unwrap_or_else(|| Rgba::new(0, 0, 0, 0))))
            .expect("color preview bg");

        let mut swatch_row = div()
            .inspector_ignored()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(4.0));
        for &swatch in swatches {
            let cb = Rc::clone(&apply);
            let is_cur = cx
                .derived(move |r| Ok(*r.read(current)? == Some(swatch)))
                .expect("swatch active");
            let bcol = cx
                .derived(move |r| {
                    let p = *r.read(palette)?;
                    Ok(if *r.read(is_cur)? { p.text } else { p.border })
                })
                .expect("swatch border");
            swatch_row = swatch_row.child(
                div()
                    .inspector_ignored()
                    .w(px(15.0))
                    .h(px(15.0))
                    .rounded(px(3.0))
                    .border(px(1.5))
                    .border_color(bcol)
                    .bg(swatch)
                    .cursor(Cursor::Pointer)
                    .on_pointer_down(move |ev, cx| {
                        if ev.is_primary_action() {
                            cb(Some(swatch), cx)?;
                        }
                        Ok(())
                    }),
            );
        }

        let input_cb = Rc::clone(&apply);
        let clear_cb = Rc::clone(&apply);

        div()
            .inspector_ignored()
            .flex()
            .flex_col()
            .items_start()
            .gap(px(4.0))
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
                            .w(px(17.0))
                            .h(px(17.0))
                            .rounded(px(3.0))
                            .border(px(1.0))
                            .bg(preview_bg)
                            .bind_style(palette, false, |p, s| s.border_color(p.border)),
                    )
                    .child(inline_input(
                        px(76.0),
                        Property::from_signal(placeholder, Clone::clone),
                        palette,
                        move |raw, cx| {
                            if let Some(col) = parse_color_input(raw) {
                                input_cb(col, cx)?;
                            }
                            Ok(())
                        },
                    ))
                    .child(mini_btn("None", false, palette, move |cx| {
                        clear_cb(None, cx)
                    })),
            )
            .child(swatch_row)
    })
    .into_element()
}

fn segmented_group(palette: Signal<InspectorPalette>, items: Vec<AnyElement>) -> AnyElement {
    let mut row = div()
        .inspector_ignored()
        .flex()
        .flex_row()
        .items_center()
        .rounded(px(4.0))
        .border(px(1.0))
        .overflow_hidden()
        .bind_style(palette, false, |p, s| s.bg(p.chrome).border_color(p.border));
    for item in items {
        row = row.child(item);
    }
    row.into_element()
}

fn seg_item(
    label: &'static str,
    active: Signal<bool>,
    palette: Signal<InspectorPalette>,
    on_click: impl Fn(&mut Context<'_>) -> Result<()> + 'static,
) -> AnyElement {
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
                    Ok(Rgba::new(0, 0, 0, 0))
                }
            })
            .expect("seg bg");
        let fg = cx
            .derived(move |r| {
                let p = *r.read(palette)?;
                Ok(if *r.read(active)? { p.accent } else { p.muted })
            })
            .expect("seg fg");

        div()
            .inspector_ignored()
            .h(px(23.0))
            .px(px(8.0))
            .flex()
            .items_center()
            .justify_center()
            .cursor(Cursor::Pointer)
            .bg(bg)
            .on_hover(move |entered, cx| cx.set(hovered, entered))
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
                    .text_color(fg),
            )
    })
    .into_element()
}

fn mini_btn(
    label: &'static str,
    accent: bool,
    palette: Signal<InspectorPalette>,
    on_click: impl Fn(&mut Context<'_>) -> Result<()> + 'static,
) -> AnyElement {
    component(move |cx: &mut Context<'_>| {
        let hovered = cx.signal(false);
        let bg = cx
            .derived(move |r| {
                let p = *r.read(palette)?;
                if accent {
                    Ok(p.accent_soft())
                } else if *r.read(hovered)? {
                    Ok(p.surface_elevated)
                } else {
                    Ok(p.chrome)
                }
            })
            .expect("mini btn bg");
        let border = cx
            .derived(move |r| {
                let p = *r.read(palette)?;
                Ok(if accent { p.accent_border() } else { p.border })
            })
            .expect("mini btn border");
        let fg = cx
            .derived(move |r| {
                let p = *r.read(palette)?;
                Ok(if accent { p.accent } else { p.text })
            })
            .expect("mini btn fg");

        div()
            .inspector_ignored()
            .h(px(23.0))
            .px(px(7.0))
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
                    on_click(cx)?;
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
    .into_element()
}
