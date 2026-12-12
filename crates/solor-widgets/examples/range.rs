//! Interactive Range & Progress Studio showcasing Slider and Progress (Bar & Ring).
use anyhow::Result;
use solor::{
    Rgba, SharedString, Styled, component, div, px, rgb,
    style::{Background, Property},
    text,
};
use solor_neutral::NeutralTheme;
use solor_platform::{WindowOptions, run_window};
use solor_widgets::{
    Button, ControlSize, Progress, ProgressShape, Slider, SliderRange, ThemePalette,
    WidgetThemeRuntime, provide_widget_theme,
};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct StudioState {
    dark: bool,
    disabled: bool,
}

fn palette_color(
    runtime: WidgetThemeRuntime,
    pick: fn(&ThemePalette) -> Rgba,
    cx: &mut solor::Context<'_>,
) -> solor::Signal<Rgba> {
    cx.derived(move |r| Ok(pick(&r.read(runtime.state_signal())?.theme.palette())))
        .expect("palette color signal")
}

fn card(
    title: &'static str,
    subtitle: &'static str,
    surface_bg: solor::Signal<Rgba>,
    border_col: solor::Signal<Rgba>,
    muted_col: solor::Signal<Rgba>,
) -> solor::Div {
    div()
        .flex()
        .flex_col()
        .items_stretch()
        .p(px(18.0))
        .gap(px(14.0))
        .rounded(px(12.0))
        .border(px(1.0))
        .border_color(Property::from_signal(border_col, |&c| c))
        .bg(Property::from_signal(surface_bg, |&c| Background::from(c)))
        .child(
            div()
                .flex()
                .flex_col()
                .items_stretch()
                .gap(px(2.0))
                .child(text(title).text_size(px(15.0)).font_weight(600))
                .child(
                    text(subtitle)
                        .text_size(px(12.5))
                        .text_color(Property::from_signal(muted_col, |&c| c)),
                ),
        )
}

fn main() -> Result<()> {
    let root = component(|cx| {
        let runtime = WidgetThemeRuntime::new(cx, NeutralTheme::light());
        let studio = cx.signal(StudioState::default());

        let canvas_bg = palette_color(runtime, |p| p.canvas, cx);
        let surface_bg = palette_color(runtime, |p| p.surface, cx);
        let border_col = palette_color(runtime, |p| p.border, cx);
        let fg_col = palette_color(runtime, |p| p.foreground, cx);
        let muted_col = palette_color(runtime, |p| p.foreground_muted, cx);

        let volume = cx.signal(42.0_f64);
        let ratio = cx.signal(0.6_f64);
        let smooth = cx.signal(28.0_f64);
        let is_disabled = Property::from_signal(studio, |s| s.disabled);

        let progress_fraction = cx
            .derived(move |r| Ok(*r.read(volume)? / 100.0))
            .expect("progress fraction");
        let volume_readout = cx
            .derived(move |r| {
                let v = *r.read(volume)?;
                Ok(SharedString::from(format!("Volume: {v:.0}%")))
            })
            .expect("volume readout");
        let ratio_readout = cx
            .derived(move |r| {
                let v = *r.read(ratio)?;
                Ok(SharedString::from(format!("Opacity (step 0.1): {v:.1}")))
            })
            .expect("ratio readout");

        let ratio_range = SliderRange::new(0.0, 1.0, Some(0.1)).expect("ratio range");
        let continuous_range = SliderRange::new(0.0, 100.0, None).expect("continuous range");

        let header = div()
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(16.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(px(3.0))
                    .child(
                        text("Solor Widgets · Slider & Progress Studio")
                            .text_size(px(22.0))
                            .font_weight(700),
                    )
                    .child(
                        text("Numeric Slider scrubbing/keyboard steps and determinate/indeterminate Progress indicators.")
                            .text_size(px(13.0))
                            .text_color(Property::from_signal(muted_col, |&c| c)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_shrink(0.0)
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        Button::new("Dark Mode")
                            .size(ControlSize::Sm)
                            .selected(Property::from_signal(studio, |s| s.dark))
                            .on_press(move |cx| {
                                let next = !cx.read(studio)?.dark;
                                cx.update_in_place(studio, |s| s.dark = next)?;
                                runtime.set(
                                    cx,
                                    if next {
                                        NeutralTheme::dark()
                                    } else {
                                        NeutralTheme::light()
                                    },
                                )
                            }),
                    )
                    .child(
                        Button::new("Disabled")
                            .size(ControlSize::Sm)
                            .selected(Property::from_signal(studio, |s| s.disabled))
                            .on_press(move |cx| {
                                cx.update_in_place(studio, |s| s.disabled = !s.disabled)
                            }),
                    ),
            );

        let slider_card = card(
            "Slider",
            "Track click jump, thumb drag, arrow / PageUp / PageDown / Home / End navigation.",
            surface_bg,
            border_col,
            muted_col,
        )
        .flex_1()
        .min_w(px(0.0))
        .child(text(volume_readout).text_size(px(12.5)))
        .child(
            Slider::new(volume)
                .accessible_label("Master volume")
                .disabled(is_disabled.clone())
                .on_change(move |next, cx| cx.set(volume, next)),
        )
        .child(text(ratio_readout).text_size(px(12.5)))
        .child(
            Slider::new(ratio)
                .range(ratio_range)
                .size(ControlSize::Sm)
                .accessible_label("Layer opacity")
                .disabled(is_disabled.clone())
                .on_change(move |next, cx| cx.set(ratio, next)),
        )
        .child(
            Slider::new(smooth)
                .range(continuous_range)
                .size(ControlSize::Lg)
                .style_with(|s, _| {
                    let teal = rgb(0x0f766e);
                    s.fill_bg = solor::Fill::Solid(teal);
                    s.thumb_border_color = teal;
                })
                .accessible_label("Continuous smooth slider")
                .disabled(is_disabled.clone())
                .on_change(move |next, cx| cx.set(smooth, next)),
        )
        .child(
            Slider::new(85.0)
                .variant("invalid")
                .accessible_label("Threshold exceeded")
                .disabled(is_disabled),
        );

        let progress_card = card(
            "Progress (Bar & Ring)",
            "Synced live with Master Volume slider, semantic variants, and indeterminate sweep.",
            surface_bg,
            border_col,
            muted_col,
        )
        .flex_1()
        .min_w(px(0.0))
        .child(
            Progress::new(progress_fraction)
                .show_value(true)
                .accessible_label("Synced download progress"),
        )
        .child(
            Progress::new(0.75)
                .variant("success")
                .show_value(true)
                .size(ControlSize::Lg)
                .accessible_label("Build succeeded"),
        )
        .child(
            Progress::new(0.52)
                .variant("warning")
                .show_value(true)
                .size(ControlSize::Sm)
                .accessible_label("Disk capacity warning"),
        )
        .child(Progress::new(None::<f32>).accessible_label("Syncing workspace"))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(18.0))
                .child(
                    Progress::new(progress_fraction)
                        .shape(ProgressShape::Ring)
                        .show_value(true)
                        .accessible_label("Ring volume progress"),
                )
                .child(
                    Progress::new(0.88)
                        .shape(ProgressShape::Ring)
                        .variant("error")
                        .show_value(true)
                        .size(ControlSize::Lg)
                        .accessible_label("High load ring"),
                )
                .child(
                    Progress::new(None::<f32>)
                        .shape(ProgressShape::Ring)
                        .size(ControlSize::Sm)
                        .accessible_label("Indeterminate spinner ring"),
                ),
        );

        let page = div()
            .w_full()
            .h_full()
            .flex()
            .flex_col()
            .items_stretch()
            .overflow_y_scroll()
            .bg(Property::from_signal(canvas_bg, |&c| Background::from(c)))
            .text_color(Property::from_signal(fg_col, |&c| c))
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_stretch()
                    .p(px(24.0))
                    .gap(px(16.0))
                    .child(header)
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_row()
                            .items_stretch()
                            .gap(px(16.0))
                            .child(slider_card)
                            .child(progress_card),
                    ),
            );

        provide_widget_theme(runtime, page)
    });

    run_window(
        WindowOptions::new("Solor Widgets · Slider & Progress Studio")
            .app_id("dev.solor.widgets.range")
            .size(px(1080.0), px(580.0)),
        solor::Ui::new(),
        root,
    )
}
