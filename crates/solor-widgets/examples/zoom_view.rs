//! Interactive ZoomView Studio showcasing fit-first aspect preservation, pointer-anchored
//! wheel zooming, double-click zoom toggle, clamped panning, SVG artwork presets, and dark mode.
use anyhow::Result;
use solor::{
    Rgba, SharedString, Styled, SvgAsset, Ui, component, div,
    layout::Size,
    px,
    style::{Background, Property},
    svg, text,
};
use solor_neutral::NeutralTheme;
use solor_platform::{WindowOptions, run_window};
use solor_widgets::{
    Button, Segment, Segmented, Switch, ThemePalette, WidgetThemeRuntime, ZoomState, ZoomView,
    provide_widget_theme,
};

const LANDSCAPE_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="1200" height="800" viewBox="0 0 1200 800">
<defs>
  <linearGradient id="sky" x2="0" y2="1"><stop stop-color="#c5e1e8"/><stop offset="1" stop-color="#f7edda"/></linearGradient>
  <linearGradient id="water" x2="0" y2="1"><stop stop-color="#7ca9b4"/><stop offset="1" stop-color="#253e56"/></linearGradient>
</defs>
<rect width="1200" height="800" fill="url(#sky)"/>
<circle cx="885" cy="200" r="72" fill="#fff4cb"/>
<path d="M0 450L175 210 310 360 520 120 740 400 950 270 1200 430V800H0Z" fill="#729095"/>
<path d="M310 360L520 120 590 215 547 194 517 223 490 202 438 270Z" fill="#e7efdf"/>
<path d="M0 510L160 400 320 480 575 300 800 455 1025 365 1200 480V800H0Z" fill="#456973"/>
<path d="M0 510Q300 475 600 510T1200 500V800H0Z" fill="url(#water)"/>
<g stroke="#cae1d4" fill="none" opacity=".38">
  <path d="M60 560H380M620 552H970M410 594H810M100 650H500M670 690H1110M210 743H800" stroke-width="2"/>
  <path d="M440 525H690M810 625H1090M60 702H265M800 765H1140"/>
</g>
<path d="M0 800V625L110 572 210 690 360 735 450 800Z" fill="#203e48"/>
<path d="M1200 800V605L1100 650 1030 722 860 800Z" fill="#203e48"/>
<g fill="#162e39">
  <path d="M65 620L98 420 132 620ZM150 672L183 492 216 672ZM1070 728L1105 490 1140 728ZM1135 687L1160 520 1185 687Z"/>
</g>
<g fill="#ffffff" opacity=".85">
  <circle cx="570" cy="633" r="4"/>
  <circle cx="590" cy="633" r="4"/>
  <circle cx="610" cy="633" r="4"/>
</g>
</svg>"##;

fn palette_color(
    runtime: WidgetThemeRuntime,
    pick: fn(&ThemePalette) -> Rgba,
    cx: &mut solor::Context<'_>,
) -> solor::Signal<Rgba> {
    cx.derived(move |r| Ok(pick(&r.read(runtime.state_signal())?.theme.palette())))
        .expect("palette color signal")
}

fn main() -> Result<()> {
    let options = WindowOptions::new("Solor ZoomView Studio").size(px(960.0), px(780.0));

    let morning = SvgAsset::from_bytes(LANDSCAPE_SVG.as_bytes())?;
    let evening_svg = LANDSCAPE_SVG
        .replace("#c5e1e8", "#dbb6ab")
        .replace("#f7edda", "#fbe1bd")
        .replace("#729095", "#a0858b")
        .replace("#456973", "#70576e")
        .replace("#7ca9b4", "#b88b8c")
        .replace("#253e56", "#52394f");
    let evening = SvgAsset::from_bytes(evening_svg.as_bytes())?;

    run_window(
        options,
        Ui::new(),
        component(move |cx| {
            let runtime = WidgetThemeRuntime::new(cx, NeutralTheme::light());
            let dark_mode = cx.signal(false);
            let scene_key = cx.signal(SharedString::from("morning"));
            let wheel_zoom = cx.signal(true);

            let zoom_state = ZoomState::new(
                cx,
                Size {
                    width: px(1200.0),
                    height: px(800.0),
                },
            )
            .expect("zoom state");

            let morning_asset = morning.clone();
            let evening_asset = evening.clone();
            let active_svg = cx
                .derived(move |r| {
                    Ok(if r.read(scene_key)?.as_str() == "morning" {
                        morning_asset.clone()
                    } else {
                        evening_asset.clone()
                    })
                })
                .expect("active svg");

            let snap_sig = zoom_state.state_signal();
            let zoom_readout = cx
                .derived(move |r| {
                    let s = *r.read(snap_sig)?;
                    Ok(SharedString::from(format!(
                        "{:.0}% · ({:.0}, {:.0})",
                        s.zoom * 100.0,
                        s.offset.x.get(),
                        s.offset.y.get()
                    )))
                })
                .expect("zoom readout");

            let root_bg = palette_color(runtime, |p| p.surface_sunken, cx);
            let card_bg = palette_color(runtime, |p| p.surface, cx);
            let heading_fg = palette_color(runtime, |p| p.foreground, cx);
            let muted_fg = palette_color(runtime, |p| p.foreground_secondary, cx);
            let border_col = palette_color(runtime, |p| p.border, cx);

            let body = div()
                .w_full()
                .h_full()
                .flex()
                .flex_col()
                .gap(px(14.0))
                .p(px(24.0))
                .bg(Property::from_signal(root_bg, |&c| Background::from(c)))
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
                                    text("ZoomView")
                                        .text_size(px(22.0))
                                        .font_weight(700)
                                        .text_color(Property::from_signal(heading_fg, |&c| c)),
                                )
                                .child(
                                    text("Scroll wheel to zoom around cursor, double-click to toggle 2.5x, drag to pan when zoomed.")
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
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(px(12.0))
                        .child(
                            Segmented::new(
                                [
                                    Segment::new("morning", "Morning light"),
                                    Segment::new("evening", "Quiet evening"),
                                ],
                                scene_key,
                            )
                            .on_change(move |value, cx| cx.set(scene_key, value)),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    text("Wheel zoom")
                                        .text_size(px(12.5))
                                        .text_color(Property::from_signal(heading_fg, |&c| c)),
                                )
                                .child(Switch::new(wheel_zoom).on_change(move |v, cx| {
                                    cx.set(wheel_zoom, v)
                                })),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .min_h(px(0.0))
                        .w_full()
                        .child(
                            ZoomView::new(
                                zoom_state.clone(),
                                svg(active_svg).preserve_colors().w_full().h_full(),
                            )
                            .wheel_zoom(wheel_zoom)
                            .accessible_label("Landscape preview"),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .px(px(14.0))
                        .py(px(10.0))
                        .rounded(px(10.0))
                        .border(px(1.0))
                        .border_color(Property::from_signal(border_col, |&c| c))
                        .bg(Property::from_signal(card_bg, |&c| Background::from(c)))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    Button::new("−")
                                        .accessible_label("Zoom out")
                                        .on_press({
                                            let zoom_state = zoom_state.clone();
                                            move |cx| {
                                                let next = zoom_state.zoom(cx)? / 1.5;
                                                let _ = zoom_state.zoom_to(cx, next)?;
                                                Ok(())
                                            }
                                        }),
                                )
                                .child(
                                    Button::new("+")
                                        .accessible_label("Zoom in")
                                        .on_press({
                                            let zoom_state = zoom_state.clone();
                                            move |cx| {
                                                let next = zoom_state.zoom(cx)? * 1.5;
                                                let _ = zoom_state.zoom_to(cx, next)?;
                                                Ok(())
                                            }
                                        }),
                                )
                                .child(
                                    Button::new("Fit")
                                        .accessible_label("Reset zoom to fit")
                                        .on_press(move |cx| {
                                            let _ = zoom_state.reset(cx)?;
                                            Ok(())
                                        }),
                                ),
                        )
                        .child(
                            text(Property::from_signal(zoom_readout, Clone::clone))
                                .text_size(px(13.0))
                                .font_weight(600)
                                .text_color(Property::from_signal(heading_fg, |&c| c)),
                        ),
                );

            provide_widget_theme(runtime, body)
        }),
    )
}
