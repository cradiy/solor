//! Viewport highlight overlay (4-color box model + floating dimension badge)
//! and interactive Pick Element pointer capture layer.
use solor::{
    Context, Div, Fill, InspectorNode, InspectorRect, Overlay, OverlayPosition, SharedString,
    Styled, component, div,
    layout::{Origin, Size},
    px,
    style::{Cursor, PointerEvents, Property, Visibility},
    text,
};

use crate::state::InspectorController;

/// Paints four non-overlapping rectangular strips forming the frame `outer \ inner`
/// so translucent box-model colors do not double-blend over interior layers.
fn paint_frame_strips(
    paint_cx: &mut solor::PaintContext<'_>,
    outer: InspectorRect,
    inner: InspectorRect,
    color: solor::Rgba,
) -> anyhow::Result<()> {
    if color.alpha == 0 || outer.width <= 0.0 || outer.height <= 0.0 {
        return Ok(());
    }
    let fill = Fill::Solid(color);
    let top_h = (inner.y - outer.y).max(0.0);
    if top_h > 0.0 {
        paint_cx.fill_rect(
            Origin {
                x: px(outer.x),
                y: px(outer.y),
            },
            Size {
                width: px(outer.width),
                height: px(top_h),
            },
            fill.clone(),
        )?;
    }
    let bottom_y = inner.bottom().max(outer.y);
    let bottom_h = (outer.bottom() - bottom_y).max(0.0);
    if bottom_h > 0.0 {
        paint_cx.fill_rect(
            Origin {
                x: px(outer.x),
                y: px(bottom_y),
            },
            Size {
                width: px(outer.width),
                height: px(bottom_h),
            },
            fill.clone(),
        )?;
    }
    let mid_y = outer.y + top_h;
    let mid_h = (bottom_y - mid_y).max(0.0);
    if mid_h > 0.0 {
        let left_w = (inner.x - outer.x).max(0.0);
        if left_w > 0.0 {
            paint_cx.fill_rect(
                Origin {
                    x: px(outer.x),
                    y: px(mid_y),
                },
                Size {
                    width: px(left_w),
                    height: px(mid_h),
                },
                fill.clone(),
            )?;
        }
        let right_x = inner.right().max(outer.x);
        let right_w = (outer.right() - right_x).max(0.0);
        if right_w > 0.0 {
            paint_cx.fill_rect(
                Origin {
                    x: px(right_x),
                    y: px(mid_y),
                },
                Size {
                    width: px(right_w),
                    height: px(mid_h),
                },
                fill,
            )?;
        }
    }
    Ok(())
}

fn format_badge_label(node: &InspectorNode) -> SharedString {
    let mut parts = format!("{}#{}", node.tag, node.display_id);
    if let Some(name) = &node.debug_name {
        parts.push_str(&format!(" \"{name}\""));
    } else if let Some(role) = node.semantics.role {
        parts.push_str(&format!(" [{role:?}]"));
    }
    parts.push_str(&format!(
        "  {:.0} × {:.0}",
        node.bounds.width.round(),
        node.bounds.height.round()
    ));
    SharedString::from(parts)
}

#[derive(Clone, Debug, PartialEq)]
struct BadgeState {
    visible: bool,
    x: f32,
    y: f32,
    label: SharedString,
}

/// Non-interactive viewport overlay that paints the 4-color box model and floating size badge
/// for the currently hovered (or picked) node above both app content and app overlays.
pub(crate) fn highlight_overlay(ctrl: InspectorController) -> Overlay {
    let open = ctrl.open;
    Overlay::new(open, move || {
        let ctrl = ctrl.clone();
        component(move |cx: &mut Context<'_>| {
            let palette_sig = cx
                .derived({
                    let ctrl = ctrl.clone();
                    move |r| ctrl.palette_in(r)
                })
                .expect("inspector highlight palette");

            let badge_sig = cx
                .derived({
                    let ctrl = ctrl.clone();
                    move |r| {
                        let Some(target) = *r.read(ctrl.hovered)? else {
                            return Ok(BadgeState {
                                visible: false,
                                x: 0.0,
                                y: 0.0,
                                label: SharedString::from_static(""),
                            });
                        };
                        let Some(snap) = r.read(ctrl.snapshot)?.as_ref() else {
                            return Ok(BadgeState {
                                visible: false,
                                x: 0.0,
                                y: 0.0,
                                label: SharedString::from_static(""),
                            });
                        };
                        let Some(node) = snap.get(target) else {
                            return Ok(BadgeState {
                                visible: false,
                                x: 0.0,
                                y: 0.0,
                                label: SharedString::from_static(""),
                            });
                        };
                        let mbox = node.box_model.margin_box();
                        let vp_w = snap.viewport.width.get();
                        let vp_h = snap.viewport.height.get();
                        let bx = mbox.x.clamp(4.0, (vp_w - 200.0).max(4.0));
                        let by = if mbox.y >= 28.0 {
                            mbox.y - 26.0
                        } else if mbox.bottom() + 28.0 <= vp_h {
                            mbox.bottom() + 4.0
                        } else {
                            (mbox.y + 4.0).clamp(4.0, (vp_h - 26.0).max(4.0))
                        };
                        Ok(BadgeState {
                            visible: true,
                            x: bx,
                            y: by,
                            label: format_badge_label(node),
                        })
                    }
                })
                .expect("inspector highlight badge");

            let badge_visible = cx
                .derived(move |r| Ok(r.read(badge_sig)?.visible))
                .expect("badge visible");

            let badge = div()
                .inspector_ignored()
                .pointer_events(PointerEvents::None)
                .absolute()
                .px(px(7.0))
                .py(px(3.0))
                .rounded(px(4.0))
                .visibility(Property::from_signal(badge_visible, |v| {
                    if *v {
                        Visibility::Visible
                    } else {
                        Visibility::Hidden
                    }
                }))
                .bind_style(badge_sig, true, |b, s| s.left(px(b.x)).top(px(b.y)))
                .bind_style(palette_sig, false, |p, s| s.bg(p.badge_bg))
                .child(
                    text(Property::from_signal(badge_sig, |b| b.label.clone()))
                        .text_size(px(11.0))
                        .line_height(px(14.0))
                        .whitespace_nowrap()
                        .bind_style(palette_sig, false, |p, s| s.text_color(p.badge_fg)),
                );

            let paint_ctrl = ctrl.clone();
            div()
                .inspector_ignored()
                .pointer_events(PointerEvents::None)
                .w_full()
                .h_full()
                .paint(move |paint_cx| {
                    let Some(snap) = paint_cx.read(paint_ctrl.snapshot)?.as_ref() else {
                        return Ok(());
                    };
                    let pal = *paint_cx.read(palette_sig)?;

                    // Layout Flash overlay (cyan 2px border on nodes that reflowed).
                    if *paint_cx.read(paint_ctrl.flash_layout)? {
                        for &rect in &snap.flashed_layout {
                            let inner = InspectorRect::new(
                                rect.x + 2.0,
                                rect.y + 2.0,
                                (rect.width - 4.0).max(0.0),
                                (rect.height - 4.0).max(0.0),
                            );
                            paint_frame_strips(paint_cx, rect, inner, pal.flash_layout)?;
                        }
                    }

                    // Paint Flash overlay (Chrome-style green tint + 2px border on repainted nodes).
                    if *paint_cx.read(paint_ctrl.flash_paint)? {
                        for &rect in &snap.flashed_paint {
                            paint_cx.fill_rect(
                                Origin {
                                    x: px(rect.x),
                                    y: px(rect.y),
                                },
                                Size {
                                    width: px(rect.width),
                                    height: px(rect.height),
                                },
                                Fill::Solid(pal.flash_paint_fill),
                            )?;
                            let inner = InspectorRect::new(
                                rect.x + 2.0,
                                rect.y + 2.0,
                                (rect.width - 4.0).max(0.0),
                                (rect.height - 4.0).max(0.0),
                            );
                            paint_frame_strips(paint_cx, rect, inner, pal.flash_paint)?;
                        }
                    }

                    let Some(target) = *paint_cx.read(paint_ctrl.hovered)? else {
                        return Ok(());
                    };
                    let Some(node) = snap.get(target) else {
                        return Ok(());
                    };
                    let bm = node.box_model;
                    let mbox = bm.margin_box();
                    let bbox = bm.border_box;
                    let pbox = bm.padding_box();
                    let cbox = bm.content_box();

                    paint_frame_strips(paint_cx, mbox, bbox, pal.box_margin)?;
                    paint_frame_strips(paint_cx, bbox, pbox, pal.box_border)?;
                    paint_frame_strips(paint_cx, pbox, cbox, pal.box_padding)?;
                    if cbox.width > 0.0 && cbox.height > 0.0 {
                        paint_cx.fill_rect(
                            Origin {
                                x: px(cbox.x),
                                y: px(cbox.y),
                            },
                            Size {
                                width: px(cbox.width),
                                height: px(cbox.height),
                            },
                            Fill::Solid(pal.box_content),
                        )?;
                    }
                    // Crisp 1px border-box outline.
                    let inner_outline = InspectorRect::new(
                        bbox.x + 1.0,
                        bbox.y + 1.0,
                        (bbox.width - 2.0).max(0.0),
                        (bbox.height - 2.0).max(0.0),
                    );
                    paint_frame_strips(paint_cx, bbox, inner_outline, pal.box_outline)?;
                    Ok(())
                })
                .child(badge)
        })
    })
    .position(OverlayPosition::Viewport)
    .modal(false)
    .dismiss_on_escape(false)
    .dismiss_on_outside_pointer(false)
}

/// Interactive viewport overlay active only during Pick Element (`Ctrl+Shift+C`) mode.
/// Captures pointer move/down above app overlays and resolves hits via [`solor::InspectorSnapshot::pick`].
pub(crate) fn pick_capture_overlay(ctrl: InspectorController) -> Overlay {
    let picking = ctrl.picking;
    Overlay::new(picking, move || -> Div {
        let move_ctrl = ctrl.clone();
        let down_ctrl = ctrl.clone();
        let leave_ctrl = ctrl.clone();
        div()
            .inspector_ignored()
            .w_full()
            .h_full()
            .cursor(Cursor::Crosshair)
            .on_pointer_move(move |event, cx| {
                let hit = cx
                    .read(move_ctrl.snapshot)?
                    .as_ref()
                    .and_then(|snap| snap.pick(event.sample.position));
                cx.set(move_ctrl.hovered, hit)
            })
            .on_hover(move |entered, cx| {
                if !entered {
                    cx.set(leave_ctrl.hovered, None)?;
                }
                Ok(())
            })
            .on_pointer_down(move |event, cx| {
                if !event.is_primary_action() {
                    return Ok(());
                }
                let hit = cx
                    .read(down_ctrl.snapshot)?
                    .as_ref()
                    .and_then(|snap| snap.pick(event.sample.position));
                down_ctrl.set_picking(cx, false)?;
                if let Some(target) = hit {
                    down_ctrl.select(cx, Some(target))?;
                }
                Ok(())
            })
    })
    .position(OverlayPosition::Viewport)
    .modal(false)
    .dismiss_on_escape(false)
    .dismiss_on_outside_pointer(false)
}
