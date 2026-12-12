//! Interactive NumberInput Studio showcasing Inspector scrubbing, wrap rotation,
//! currency precision, split/stacked steppers, sizes, and validation.
use anyhow::Result;
use solor::{
    Rgba, SharedString, Styled, component, div, px,
    style::{Background, Property},
    text,
};
use solor_neutral::NeutralTheme;
use solor_platform::{WindowOptions, run_window};
use solor_widgets::{
    Button, ControlSize, Divider, NumberInput, NumberStepperStyle, ScrollArea, ThemePalette,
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
    let ui = solor::Ui::new();
    run_window(
        WindowOptions::new("Solor NumberInput Studio").size(px(880.0), px(620.0)),
        ui,
        component(|cx| {
            let runtime = WidgetThemeRuntime::new(cx, NeutralTheme::light());
            let studio = cx.signal(StudioState::default());

            let canvas_bg = palette_color(runtime, |p| p.canvas, cx);
            let surface_bg = palette_color(runtime, |p| p.surface, cx);
            let border_col = palette_color(runtime, |p| p.border, cx);
            let fg_col = palette_color(runtime, |p| p.foreground, cx);
            let muted_col = palette_color(runtime, |p| p.foreground_muted, cx);

            let pos_x = cx.signal(120.0_f64);
            let pos_y = cx.signal(64.0_f64);
            let width_val = cx.signal(320.0_f64);
            let height_val = cx.signal(180.0_f64);
            let rotation = cx.signal(45.0_f64);
            let opacity = cx.signal(85.0_f64);
            let price = cx.signal(19.95_f64);
            let is_disabled = Property::from_signal(studio, |s| s.disabled);

            let summary = cx
            .derived(move |r| {
                Ok(SharedString::from(format!(
                    "X: {:.0}px  Y: {:.0}px  W: {:.0}px  H: {:.0}px  Rot: {:.0}°  Opacity: {:.0}%  Price: ${:.2}",
                    *r.read(pos_x)?,
                    *r.read(pos_y)?,
                    *r.read(width_val)?,
                    *r.read(height_val)?,
                    *r.read(rotation)?,
                    *r.read(opacity)?,
                    *r.read(price)?,
                )))
            })
            .expect("summary");

            let body = div()
            .flex()
            .flex_col()
            .items_stretch()
            .p(px(24.0))
            .gap(px(18.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(text("NumberInput Studio").text_size(px(22.0)).font_weight(600))
                            .child(
                                text("Drag prefix labels horizontally to scrub, use ArrowUp/Down or Shift+Arrow, or type directly.")
                                    .text_size(px(13.0))
                                    .text_color(Property::from_signal(muted_col, |&c| c)),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(px(8.0))
                            .child(Button::new("Reset").on_press(move |cx| {
                                cx.set(pos_x, 120.0)?;
                                cx.set(pos_y, 64.0)?;
                                cx.set(width_val, 320.0)?;
                                cx.set(height_val, 180.0)?;
                                cx.set(rotation, 45.0)?;
                                cx.set(opacity, 85.0)?;
                                cx.set(price, 19.95)
                            }))
                            .child(Button::new("Toggle Disable").on_press(move |cx| {
                                cx.update_in_place(studio, |s| s.disabled = !s.disabled)
                            }))
                            .child(Button::new("Theme").on_press(move |cx| {
                                let dark = {
                                    let cur = *cx.read(studio)?;
                                    !cur.dark
                                };
                                cx.update_in_place(studio, |s| s.dark = dark)?;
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
                card(
                    "Inspector Transform Panel",
                    "Scrub X/Y/W/H prefixes horizontally (hold Shift for 10x step, Alt for fine step). Rotation wraps 0..360.",
                    surface_bg,
                    border_col,
                    muted_col,
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap(px(10.0))
                        .child(
                            NumberInput::new()
                                .value(pos_x)
                                .prefix("X")
                                .suffix("px")
                                .step(1.0)
                                .large_step(10.0)
                                .disabled(is_disabled.clone())
                                .on_change(move |v, cx| cx.set(pos_x, v)),
                        )
                        .child(
                            NumberInput::new()
                                .value(pos_y)
                                .prefix("Y")
                                .suffix("px")
                                .step(1.0)
                                .large_step(10.0)
                                .disabled(is_disabled.clone())
                                .on_change(move |v, cx| cx.set(pos_y, v)),
                        )
                        .child(
                            NumberInput::new()
                                .value(width_val)
                                .prefix("W")
                                .suffix("px")
                                .range(16.0, 1920.0)
                                .step(1.0)
                                .disabled(is_disabled.clone())
                                .on_change(move |v, cx| cx.set(width_val, v)),
                        )
                        .child(
                            NumberInput::new()
                                .value(height_val)
                                .prefix("H")
                                .suffix("px")
                                .range(16.0, 1080.0)
                                .step(1.0)
                                .disabled(is_disabled.clone())
                                .on_change(move |v, cx| cx.set(height_val, v)),
                        )
                        .child(
                            NumberInput::new()
                                .value(rotation)
                                .prefix("R")
                                .suffix("°")
                                .range(0.0, 360.0)
                                .step(5.0)
                                .large_step(45.0)
                                .wrap(true)
                                .wheel(true)
                                .disabled(is_disabled.clone())
                                .on_change(move |v, cx| cx.set(rotation, v)),
                        )
                        .child(
                            NumberInput::new()
                                .value(opacity)
                                .prefix("α")
                                .suffix("%")
                                .range(0.0, 100.0)
                                .step(5.0)
                                .disabled(is_disabled.clone())
                                .on_change(move |v, cx| cx.set(opacity, v)),
                        ),
                )
                .child(Divider::horizontal().variant("subtle"))
                .child(
                    text(Property::from_signal(summary, Clone::clone))
                        .text_size(px(12.5))
                        .text_color(Property::from_signal(muted_col, |&c| c)),
                ),
            )
            .child(
                card(
                    "Steppers, Variants & Sizes",
                    "Split currency precision, filled/invalid states, hidden steppers, and Sm / Md / Lg heights.",
                    surface_bg,
                    border_col,
                    muted_col,
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(12.0))
                        .child(
                            NumberInput::new()
                                .value(price)
                                .prefix("$")
                                .precision(2)
                                .step(0.25)
                                .min(0.0)
                                .stepper(NumberStepperStyle::Split)
                                .disabled(is_disabled.clone())
                                .on_change(move |v, cx| cx.set(price, v)),
                        )
                        .child(
                            NumberInput::new()
                                .default_value(42.0)
                                .variant("filled")
                                .suffix("ms")
                                .disabled(is_disabled.clone()),
                        )
                        .child(
                            NumberInput::new()
                                .default_value(-5.0)
                                .invalid(true)
                                .suffix("qty")
                                .disabled(is_disabled.clone()),
                        )
                        .child(
                            NumberInput::new()
                                .default_value(100.0)
                                .stepper(NumberStepperStyle::Hidden)
                                .prefix("Hz")
                                .disabled(is_disabled.clone()),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(12.0))
                        .child(
                            NumberInput::new()
                                .default_value(12.0)
                                .size(ControlSize::Sm)
                                .suffix("px")
                                .disabled(is_disabled.clone()),
                        )
                        .child(
                            NumberInput::new()
                                .default_value(14.0)
                                .size(ControlSize::Md)
                                .suffix("px")
                                .disabled(is_disabled.clone()),
                        )
                        .child(
                            NumberInput::new()
                                .default_value(16.0)
                                .size(ControlSize::Lg)
                                .suffix("px")
                                .disabled(is_disabled),
                        ),
                ),
            );

            provide_widget_theme(
                runtime,
                div()
                    .w_full()
                    .h_full()
                    .bg(Property::from_signal(canvas_bg, |&c| Background::from(c)))
                    .text_color(Property::from_signal(fg_col, |&c| c))
                    .child(ScrollArea::new(body).w_full().h_full()),
            )
        }),
    )
}
