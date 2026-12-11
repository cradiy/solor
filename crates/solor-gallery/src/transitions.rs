use std::time::Duration;

use crate::{MUTED, Selection, control, label, mode_color, theme_color};
use solor::{
    Context, Div, Length, Render, Styled, Transition,
    TransitionProperty::{
        BorderRadius, BorderWidth, Gap, Height, Margin, MaxHeight, MaxWidth, MinHeight, MinWidth,
        Padding, Width,
    },
    component, div, percent, px, rgb,
};

pub(super) fn specimens(compact: bool) -> impl Render {
    component(move |cx| {
        let timing = Transition::new(Duration::from_millis(750)).ease_out();
        div()
            .items_stretch()
            .gap(px(12.))
            .child(shape(cx, timing, compact))
            .child(spacing(cx, timing, compact))
            .child(limits(cx, timing, compact))
    })
}

fn specimen(title: &'static str, controls: Div, preview: Div, compact: bool) -> Div {
    let preview = preview.h(px(116.)).rounded(px(14.)).overflow_hidden();
    if compact {
        div()
            .items_stretch()
            .gap(px(10.))
            .child(
                div()
                    .items_stretch()
                    .gap(px(8.))
                    .child(label(title, 17., 22.))
                    .child(controls),
            )
            .child(preview)
    } else {
        div()
            .flex_row()
            .items_center()
            .gap(px(16.))
            .child(
                div()
                    .w(px(172.))
                    .gap(px(10.))
                    .child(label(title, 18., 24.))
                    .child(controls),
            )
            .child(preview.flex_1().min_w(px(0.)))
    }
}

fn shape(cx: &mut Context<'_>, timing: Transition, compact: bool) -> Div {
    let width = cx.signal(px(84.));
    let height = cx.signal(px(40.));
    let radius = cx.signal(px(6.));
    let border = cx.signal(px(1.));
    let stage_bg = mode_color(cx, rgb(0xe9e5f2), "surface");
    let controls =
        Selection::new(cx, 0, false).buttons_with(["Compact", "Expanded"], move |i, cx| {
            let (w, h, r, b) = [(84., 40., 6., 1.), (176., 72., 36., 8.)][i];
            cx.set(width, px(w))?;
            cx.set(height, px(h))?;
            cx.set(radius, px(r))?;
            cx.set(border, px(b))
        });
    specimen(
        "Size & radius",
        controls,
        div().items_center().justify_center().bg(stage_bg).child(
            div()
                .w(width)
                .h(height)
                .rounded(radius)
                .bg(rgb(0x66548e))
                .border(border)
                .border_fill(rgb(0xaa96c8))
                .transition([Width, Height, BorderRadius, BorderWidth], timing),
        ),
        compact,
    )
}

fn spacing(cx: &mut Context<'_>, timing: Transition, compact: bool) -> Div {
    let gap = cx.signal(px(4.));
    let controls = Selection::new(cx, 0, false).buttons_with(["4 px", "24 px"], move |i, cx| {
        cx.set(gap, px([4., 24.][i]))
    });
    let padding = cx.signal(px(2.));
    let insets = Selection::new(cx, 0, false).buttons_with(["2 px", "14 px"], move |i, cx| {
        cx.set(padding, px([2., 14.][i]))
    });
    let margin = cx.signal(Length::from(px(0.)));
    let margins = Selection::new(cx, 0, false).buttons_with(["0 px", "20%"], move |i, cx| {
        cx.set(margin, [px(0.).into(), percent(20.)][i])
    });
    let stage_bg = mode_color(cx, rgb(0xe4ede7), "surface");
    let bars_bg = mode_color(cx, rgb(0xc7dbd0), "muted_surface");
    let bars = div()
        .flex_row()
        .items_center()
        .gap(gap)
        .p(padding)
        .ml(margin)
        .bg(bars_bg)
        .rounded(px(10.))
        .transition([Gap, Padding, Margin], timing)
        .children(
            [
                (32., 0x679c90),
                (50., 0x448277),
                (68., 0x285f57),
                (50., 0x448277),
                (32., 0x679c90),
            ]
            .map(|(height, tint)| div().w(px(18.)).h(px(height)).rounded(px(9.)).bg(rgb(tint))),
        );
    specimen(
        "Spacing",
        div()
            .gap(px(6.))
            .child(control("Gap", controls))
            .child(control("Padding", insets))
            .child(control("Left margin", margins)),
        div()
            .items_center()
            .justify_center()
            .bg(stage_bg)
            .child(bars),
        compact,
    )
}

fn limits(cx: &mut Context<'_>, timing: Transition, compact: bool) -> Div {
    let limit = cx.signal(Length::from(px(24.)));
    let controls = Selection::new(cx, 0, false).buttons_with(["24 px", "80%"], move |i, cx| {
        cx.set(limit, [px(24.).into(), percent(80.)][i])
    });
    let stage_bg = mode_color(cx, rgb(0xf1ebdf), "surface");
    let track_bg = mode_color(cx, rgb(0xe3dac9), "muted_surface");
    let muted = theme_color(cx, "foreground_secondary", MUTED);
    let box_at_half = || div().size(percent(50.)).rounded(px(4.));
    let sample = |title, item: Div| {
        div()
            .flex_1()
            .min_w(px(0.))
            .items_stretch()
            .gap(px(6.))
            .child(label(title, 12., 18.).text_color(muted))
            .child(
                div()
                    .h(px(58.))
                    .bg(track_bg)
                    .rounded(px(5.))
                    .items_start()
                    .justify_center()
                    .child(item),
            )
    };
    specimen(
        "Size limits",
        controls,
        div()
            .flex_row()
            .items_center()
            .px(px(14.))
            .gap(px(14.))
            .bg(stage_bg)
            .child(sample(
                "Minimum (50% base)",
                box_at_half()
                    .min_w(limit)
                    .min_h(limit)
                    .bg(rgb(0x9d643e))
                    .transition([MinWidth, MinHeight], timing),
            ))
            .child(sample(
                "Maximum (50% base)",
                box_at_half()
                    .max_w(limit)
                    .max_h(limit)
                    .bg(rgb(0x67513e))
                    .transition([MaxWidth, MaxHeight], timing),
            )),
        compact,
    )
}
