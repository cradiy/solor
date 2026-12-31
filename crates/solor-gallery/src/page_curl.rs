//! Interactive [`PageCurlView`] book showcase with single-page and two-page spread modes,
//! translucent or solid paper back-faces, corner-grab dragging, and trackpad swipe support.
use std::time::Duration;

use anyhow::Result;
use solor::{
    Context, IntoElement, PaintContext, Rgba, SharedString, Signal, Styled, color_stop, component,
    div,
    keyboard::Key,
    layout::{Origin, Size},
    linear_gradient, px, rgb,
    style::Property,
    text,
};
use solor_widgets::{
    Button, ControlSize, PageCurlBack, PageCurlController, PageCurlLayout, PageCurlView,
    PageFlipAxis, PageFlipController, PageFlipView, Segment, Segmented,
};

struct Chapter {
    number: &'static str,
    title: &'static str,
    subtitle: &'static str,
    excerpt: &'static str,
    note: &'static str,
    paper: Rgba,
    ink: Rgba,
    muted: Rgba,
    accent: Rgba,
    art_palette: (Rgba, Rgba, Rgba, Rgba),
    art_kind: u8,
}

const CHAPTERS: [Chapter; 5] = [
    Chapter {
        number: "CHAPTER I",
        title: "Dawn Over the Ridge",
        subtitle: "Field observations from the eastern pass",
        excerpt: "Before the valley wakes, pale gold catches the upper limestone shelves. Grab any right corner and drag slowly across the page to inspect the paper curl, ridge highlight, and cast shadow.",
        note: "Try releasing halfway across to watch the page smoothly unwind back to rest.",
        paper: rgb(0xfaf6ee),
        ink: rgb(0x211e2a),
        muted: rgb(0x6c6576),
        accent: rgb(0xc46b3b),
        art_palette: (rgb(0x8bbbd0), rgb(0xf7d7a8), rgb(0x4c6876), rgb(0x273947)),
        art_kind: 0,
    },
    Chapter {
        number: "CHAPTER II",
        title: "Botanical Folio",
        subtitle: "Pressed specimens & ink studies",
        excerpt: "Fine lines on warm cotton stock respond immediately to angled lighting as the cylinder bends. In Single mode, switch between translucent bleed-through and solid matte paper backs.",
        note: "Swipe horizontally with two fingers on a trackpad to scrub smoothly between pages.",
        paper: rgb(0xf5f7f1),
        ink: rgb(0x1b2a22),
        muted: rgb(0x5b6e62),
        accent: rgb(0x2e7d57),
        art_palette: (rgb(0xdbe8d8), rgb(0x9dc2a0), rgb(0x3a7052), rgb(0x1f4530)),
        art_kind: 1,
    },
    Chapter {
        number: "CHAPTER III",
        title: "Midnight Observatory",
        subtitle: "Meridian charts & lunar phases",
        excerpt: "High-contrast nocturnal plates test edge anti-aliasing and contact shadows along the fold crease. Pull diagonally from the top-right or bottom-right corner to feel the spine binding constraint.",
        note: "Switch to Spread mode to watch the back of the right leaf land seamlessly as the next left page.",
        paper: rgb(0x181c2b),
        ink: rgb(0xf2efe9),
        muted: rgb(0xa3aac2),
        accent: rgb(0xe7b963),
        art_palette: (rgb(0x101526), rgb(0x28355c), rgb(0xf4dc9e), rgb(0x697fb2)),
        art_kind: 2,
    },
    Chapter {
        number: "CHAPTER IV",
        title: "Courtyard Geometry",
        subtitle: "Light, arches, and travertine",
        excerpt: "Architectural elevations reveal any distortion in cylindrical unrolling. Because the curl solver runs in aspect-corrected pixel space, verticals and circles stay true across every window shape.",
        note: "Flick quickly past 10% to commit, or reverse direction mid-drag to cancel.",
        paper: rgb(0xf7f2ec),
        ink: rgb(0x2a221d),
        muted: rgb(0x78685e),
        accent: rgb(0xb8523d),
        art_palette: (rgb(0xeed9c4), rgb(0xd49a74), rgb(0x8e4a38), rgb(0x3f241c)),
        art_kind: 3,
    },
    Chapter {
        number: "CHAPTER V",
        title: "Harbor Cartography",
        subtitle: "Soundings, shoals & lantern lines",
        excerpt: "Every page is cached on the GPU during the turn so interactive dragging runs in a single fragment pass without re-rasterizing either page. Drag left-to-right from the spine to return.",
        note: "End of specimen — drag from the left edge or press Prev to turn back.",
        paper: rgb(0xf2f6fa),
        ink: rgb(0x192535),
        muted: rgb(0x5b6e82),
        accent: rgb(0x24679c),
        art_palette: (rgb(0xd4e7f5), rgb(0x7db3d6), rgb(0x285c87), rgb(0x14334d)),
        art_kind: 4,
    },
];

fn paint_plate(cx: &mut PaintContext<'_>, chapter: &Chapter) -> Result<()> {
    let w = cx.size.width.get().max(1.0);
    let h = cx.size.height.get().max(1.0);
    let (c0, c1, c2, c3) = chapter.art_palette;
    let pt = |x: f32, y: f32| Origin {
        x: px(x * w),
        y: px(y * h),
    };

    cx.fill(
        cx.size,
        linear_gradient(180.0, [color_stop(c0, 0.0), color_stop(c1, 1.0)])?,
    );

    match chapter.art_kind {
        0 => {
            cx.fill_circle(pt(0.72, 0.30), px(h.min(w) * 0.16), rgb(0xfff1cc))?;
            cx.fill_polygon(
                [
                    pt(0.0, 0.72),
                    pt(0.28, 0.44),
                    pt(0.56, 0.62),
                    pt(0.84, 0.38),
                    pt(1.0, 0.56),
                    pt(1.0, 1.0),
                    pt(0.0, 1.0),
                ],
                c2,
            )?;
            cx.fill_polygon(
                [
                    pt(0.0, 0.84),
                    pt(0.36, 0.62),
                    pt(0.70, 0.78),
                    pt(1.0, 0.68),
                    pt(1.0, 1.0),
                    pt(0.0, 1.0),
                ],
                c3,
            )?;
        }
        1 => {
            cx.fill_circle(pt(0.50, 0.46), px(h.min(w) * 0.30), c1)?;
            cx.fill_polygon(
                [
                    pt(0.50, 0.16),
                    pt(0.68, 0.44),
                    pt(0.50, 0.76),
                    pt(0.32, 0.44),
                ],
                c2,
            )?;
            cx.fill_polygon(
                [
                    pt(0.22, 0.56),
                    pt(0.49, 0.54),
                    pt(0.49, 0.78),
                    pt(0.28, 0.74),
                ],
                c3,
            )?;
            cx.fill_polygon(
                [
                    pt(0.78, 0.56),
                    pt(0.51, 0.54),
                    pt(0.51, 0.78),
                    pt(0.72, 0.74),
                ],
                c3,
            )?;
        }
        2 => {
            cx.fill_circle(pt(0.52, 0.36), px(h.min(w) * 0.21), c2)?;
            cx.fill_circle(pt(0.59, 0.32), px(h.min(w) * 0.17), c0)?;
            for (sx, sy, sr) in [
                (0.18, 0.20, 3.0),
                (0.28, 0.44, 2.2),
                (0.80, 0.24, 2.8),
                (0.84, 0.52, 2.0),
                (0.35, 0.16, 2.0),
                (0.70, 0.62, 2.4),
            ] {
                cx.fill_circle(pt(sx, sy), px(sr), c2)?;
            }
            cx.fill_polygon(
                [
                    pt(0.0, 0.80),
                    pt(0.30, 0.74),
                    pt(0.50, 0.62),
                    pt(0.70, 0.74),
                    pt(1.0, 0.80),
                    pt(1.0, 1.0),
                    pt(0.0, 1.0),
                ],
                c3,
            )?;
        }
        3 => {
            cx.fill_rect(
                pt(0.14, 0.22),
                Size {
                    width: px(w * 0.72),
                    height: px(h * 0.66),
                },
                c2,
            )?;
            cx.fill_circle(pt(0.50, 0.48), px(w.min(h) * 0.22), c0)?;
            cx.fill_rect(
                pt(0.32, 0.48),
                Size {
                    width: px(w * 0.36),
                    height: px(h * 0.40),
                },
                c0,
            )?;
            cx.fill_rect(
                pt(0.0, 0.86),
                Size {
                    width: px(w),
                    height: px(h * 0.14),
                },
                c3,
            )?;
        }
        _ => {
            cx.fill_circle(pt(0.32, 0.48), px(w.min(h) * 0.26), c1)?;
            cx.fill_circle(pt(0.32, 0.48), px(w.min(h) * 0.16), c2)?;
            cx.fill_circle(pt(0.32, 0.48), px(w.min(h) * 0.06), rgb(0xfff4d6))?;
            cx.fill_polygon(
                [
                    pt(0.0, 0.74),
                    pt(0.42, 0.68),
                    pt(0.68, 0.76),
                    pt(1.0, 0.64),
                    pt(1.0, 1.0),
                    pt(0.0, 1.0),
                ],
                c3,
            )?;
        }
    }
    Ok(())
}

fn render_editorial_column(
    chapter: &'static Chapter,
    folio: String,
    compact: bool,
) -> impl IntoElement {
    let pad = if compact { 20.0 } else { 32.0 };
    div()
        .flex()
        .flex_col()
        .items_stretch()
        .flex_1()
        .min_w(px(0.0))
        .min_h(px(0.0))
        .justify_between()
        .p(px(pad))
        .bg(chapter.paper)
        .text_color(chapter.ink)
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    text(chapter.number)
                        .text_size(px(11.0))
                        .font_weight(700)
                        .text_color(chapter.accent),
                )
                .child(
                    text(chapter.title)
                        .text_size(px(if compact { 22.0 } else { 28.0 }))
                        .line_height(px(if compact { 28.0 } else { 34.0 }))
                        .font_weight(700),
                )
                .child(
                    text(chapter.subtitle)
                        .text_size(px(13.0))
                        .text_color(chapter.muted),
                )
                .child(div().h(px(1.0)).w(px(48.0)).bg(chapter.accent))
                .child(
                    text(chapter.excerpt)
                        .text_size(px(if compact { 13.5 } else { 15.0 }))
                        .line_height(px(if compact { 21.0 } else { 24.0 })),
                ),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .pt(px(12.0))
                .child(
                    text(chapter.note)
                        .text_size(px(12.0))
                        .line_height(px(18.0))
                        .text_color(chapter.muted),
                )
                .child(
                    text(folio)
                        .text_size(px(12.0))
                        .font_weight(600)
                        .text_color(chapter.muted)
                        .whitespace_nowrap(),
                ),
        )
}

fn render_book_page(index: usize, layout: PageCurlLayout, compact: bool) -> impl IntoElement {
    let chapter = &CHAPTERS[index.min(CHAPTERS.len() - 1)];
    let plate = div()
        .w_full()
        .flex_1()
        .min_w(px(0.0))
        .min_h(px(140.0))
        .rounded(px(10.0))
        .overflow_hidden()
        .paint(move |cx| paint_plate(cx, chapter));

    match layout {
        PageCurlLayout::Single => {
            let folio = format!("{} / {}", index + 1, CHAPTERS.len());
            div()
                .w_full()
                .h_full()
                .flex()
                .flex_col()
                .items_stretch()
                .bg(chapter.paper)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_stretch()
                        .flex_1()
                        .min_h(px(0.0))
                        .p(px(if compact { 16.0 } else { 24.0 }))
                        .pb(px(0.0))
                        .child(plate),
                )
                .child(render_editorial_column(chapter, folio, compact))
        }
        PageCurlLayout::Spread => {
            let left_folio = format!("{}", index * 2 + 1);
            let right_folio = format!("{}", index * 2 + 2);
            div()
                .w_full()
                .h_full()
                .flex()
                .flex_row()
                .items_stretch()
                .bg(chapter.paper)
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .h_full()
                        .flex()
                        .flex_col()
                        .items_stretch()
                        .child(render_editorial_column(chapter, left_folio, compact)),
                )
                .child(div().w(px(1.0)).h_full().bg(chapter.muted).opacity(0.18))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .h_full()
                        .flex()
                        .flex_col()
                        .items_stretch()
                        .justify_between()
                        .p(px(if compact { 18.0 } else { 28.0 }))
                        .gap(px(12.0))
                        .child(plate)
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .child(
                                    text(chapter.title)
                                        .text_size(px(12.0))
                                        .text_color(chapter.muted),
                                )
                                .child(
                                    text(right_folio)
                                        .text_size(px(12.0))
                                        .font_weight(600)
                                        .text_color(chapter.muted),
                                ),
                        ),
                )
        }
    }
}

/// Interactive page-curl and 3D page-flip showcase mounted in `solor-gallery` and the standalone
/// `page_curl` example.
pub fn page(compact: bool) -> impl IntoElement {
    component(move |cx: &mut Context<'_>| {
        let page_sig: Signal<usize> = cx.signal(0);
        let mode_id: Signal<SharedString> = cx.signal(SharedString::from_static(if compact {
            "curl_single"
        } else {
            "curl_spread"
        }));
        let back_id: Signal<SharedString> = cx.signal(SharedString::from_static("translucent"));

        let is_flip = cx
            .derived(move |r| Ok(r.read(mode_id)?.starts_with("flip_")))
            .expect("page turn is flip");
        let curl_layout_sig = cx
            .derived(move |r| {
                Ok(if r.read(mode_id)?.as_ref() == "curl_spread" {
                    PageCurlLayout::Spread
                } else {
                    PageCurlLayout::Single
                })
            })
            .expect("page curl layout");
        let flip_axis_sig = cx
            .derived(move |r| {
                Ok(if r.read(mode_id)?.as_ref() == "flip_v" {
                    PageFlipAxis::Vertical
                } else {
                    PageFlipAxis::Horizontal
                })
            })
            .expect("page flip axis");
        let content_layout_sig = cx
            .derived(move |r| {
                Ok(match r.read(mode_id)?.as_ref() {
                    "curl_spread" | "flip_h" => PageCurlLayout::Spread,
                    _ => PageCurlLayout::Single,
                })
            })
            .expect("page content layout");
        let back_sig = cx
            .derived(move |r| {
                Ok(if r.read(back_id)?.as_ref() == "solid" {
                    PageCurlBack::Solid(rgb(0xf2ede2))
                } else {
                    PageCurlBack::default()
                })
            })
            .expect("page curl back");
        let page_label = cx
            .derived(move |r| {
                let p = *r.read(page_sig)?;
                Ok(SharedString::from(format!(
                    "{} / {}",
                    p + 1,
                    CHAPTERS.len()
                )))
            })
            .expect("page turn counter");

        let curl_ctrl = PageCurlController::new(cx);
        let flip_ctrl = PageFlipController::new(cx);

        let turn_next = {
            let curl_ctrl = curl_ctrl.clone();
            let flip_ctrl = flip_ctrl.clone();
            move |cx: &mut Context<'_>| -> Result<()> {
                if *cx.read(is_flip)? {
                    let _ = flip_ctrl.turn_next(cx)?;
                } else {
                    let _ = curl_ctrl.turn_next(cx)?;
                }
                Ok(())
            }
        };
        let turn_prev = {
            let curl_ctrl = curl_ctrl.clone();
            let flip_ctrl = flip_ctrl.clone();
            move |cx: &mut Context<'_>| -> Result<()> {
                if *cx.read(is_flip)? {
                    let _ = flip_ctrl.turn_previous(cx)?;
                } else {
                    let _ = curl_ctrl.turn_previous(cx)?;
                }
                Ok(())
            }
        };

        let toolbar = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        Segmented::new(
                            [
                                Segment::new("curl_single", "Curl"),
                                Segment::new("curl_spread", "Spread"),
                                Segment::new("flip_h", "Flip H"),
                                Segment::new("flip_v", "Flip V"),
                            ],
                            mode_id,
                        )
                        .size(ControlSize::Sm),
                    )
                    .child(
                        Segmented::new(
                            [
                                Segment::new("translucent", "Translucent back"),
                                Segment::new("solid", "Solid paper"),
                            ],
                            back_id,
                        )
                        .size(ControlSize::Sm),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        Button::new("Prev")
                            .variant("secondary")
                            .size(ControlSize::Sm)
                            .on_press(turn_prev.clone()),
                    )
                    .child(
                        text(Property::from_signal(page_label, SharedString::clone))
                            .text_size(px(13.0))
                            .font_weight(600)
                            .whitespace_nowrap(),
                    )
                    .child(
                        Button::new("Next")
                            .variant("primary")
                            .size(ControlSize::Sm)
                            .on_press(turn_next.clone()),
                    ),
            );

        let book_view = div().w_full().h_full().child_match(is_flip, {
            let curl_ctrl = curl_ctrl.clone();
            let flip_ctrl = flip_ctrl.clone();
            move |&use_flip| {
                if use_flip {
                    Some(
                        PageFlipView::new(page_sig, CHAPTERS.len(), move |idx, _| {
                            div().w_full().h_full().child_match(
                                content_layout_sig,
                                move |&active_layout| {
                                    Some(render_book_page(idx, active_layout, compact))
                                },
                            )
                        })
                        .controller(flip_ctrl.clone())
                        .axis(flip_axis_sig)
                        .duration(Duration::from_millis(500))
                        .into_element(),
                    )
                } else {
                    Some(
                        PageCurlView::new(page_sig, CHAPTERS.len(), move |idx, _| {
                            div().w_full().h_full().child_match(
                                content_layout_sig,
                                move |&active_layout| {
                                    Some(render_book_page(idx, active_layout, compact))
                                },
                            )
                        })
                        .controller(curl_ctrl.clone())
                        .layout(curl_layout_sig)
                        .back(back_sig)
                        .duration(Duration::from_millis(540))
                        .tap_edges_to_turn(false)
                        .into_element(),
                    )
                }
            }
        });

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .items_stretch()
            .p(px(if compact { 12.0 } else { 22.0 }))
            .gap(px(14.0))
            .focusable()
            .on_key_down(move |event, cx| {
                match event.key {
                    Key::ArrowRight | Key::ArrowDown => turn_next(cx)?,
                    Key::ArrowLeft | Key::ArrowUp => turn_prev(cx)?,
                    _ => {}
                }
                Ok(())
            })
            .child(toolbar)
            .child(
                div()
                    .flex_1()
                    .min_h(px(320.0))
                    .w_full()
                    .max_w(px(960.0))
                    .rounded(px(14.0))
                    .overflow_hidden()
                    .border(px(1.0))
                    .border_color(rgb(0xd4d0c8))
                    .child(book_view),
            )
    })
}
