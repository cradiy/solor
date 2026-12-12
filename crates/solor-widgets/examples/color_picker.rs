//! Interactive ColorPicker Studio showcasing [`ColorPicker`], [`AlphaSlider`],
//! [`ColorPickerTrigger`], palette swatches, Hex input sync, and live color readouts.
use anyhow::Result;
use solor::{
    Checkerboard, Context, Fill, IntoElement, OverlayAlignment, OverlayPlacement, Rgba,
    SharedString, Signal, Styled, Ui, checkerboard, component, div, px, rgb,
    style::{Background, BorderStyle, Property},
    text,
    text::{CaretMove, TextInputState},
};
use solor_neutral::NeutralTheme;
use solor_platform::{WindowOptions, run_window};
use solor_widgets::{
    AlphaSlider, ColorPicker, ColorPickerEvent, ColorPickerState, ColorPickerTrigger, ControlSize,
    Popover, ScrollArea, ScrollAreaAxis, Switch, TextInput, ThemePalette, WidgetThemeRuntime,
    format_hex_color, format_hsl_color, format_hsv_color, format_rgb_color, parse_hex_color,
    provide_widget_theme,
};

const PRESET_PALETTE: [u32; 24] = [
    0xf44336, 0xe91e63, 0x9c27b0, 0x673ab7, 0x3f51b5, 0x2196f3, 0x03a9f4, 0x00bcd4, 0x009688,
    0x4caf50, 0x8bc34a, 0xcddb39, 0xffeb3b, 0xffc107, 0xff9800, 0xff5722, 0x795548, 0x9e9e9e,
    0x607d8b, 0x111827, 0x374151, 0x6b7280, 0xd1d5db, 0xffffff,
];

fn palette_color(
    runtime: WidgetThemeRuntime,
    pick: fn(&ThemePalette) -> Rgba,
    cx: &mut solor::Context<'_>,
) -> solor::Signal<Rgba> {
    cx.derived(move |r| Ok(pick(&r.read(runtime.state_signal())?.theme.palette())))
        .expect("palette color signal")
}

fn studio_card(
    title: &'static str,
    runtime: WidgetThemeRuntime,
    content: impl solor::IntoElement + 'static,
) -> impl solor::IntoElement {
    component(move |cx| {
        let card_bg = palette_color(runtime, |p| p.surface, cx);
        let card_border = palette_color(runtime, |p| p.border, cx);
        let title_fg = palette_color(runtime, |p| p.foreground, cx);

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(14.0))
            .p(px(18.0))
            .rounded(px(12.0))
            .border(px(1.0))
            .border_color(Property::from_signal(card_border, |&c| c))
            .bg(Property::from_signal(card_bg, |&c| Background::from(c)))
            .child(
                text(title)
                    .text_size(px(14.0))
                    .font_weight(600)
                    .text_color(Property::from_signal(title_fg, |&c| c)),
            )
            .child(content)
    })
}

fn readout_chip(
    label: &'static str,
    value: solor::Signal<SharedString>,
    runtime: WidgetThemeRuntime,
) -> impl solor::IntoElement {
    component(move |cx| {
        let box_bg = palette_color(runtime, |p| p.surface_sunken, cx);
        let border_col = palette_color(runtime, |p| p.divider, cx);
        let label_fg = palette_color(runtime, |p| p.foreground_secondary, cx);
        let value_fg = palette_color(runtime, |p| p.foreground, cx);

        div()
            .flex_1()
            .min_w(px(140.0))
            .flex()
            .flex_col()
            .gap(px(2.0))
            .px(px(10.0))
            .py(px(7.0))
            .rounded(px(8.0))
            .border(px(1.0))
            .border_color(Property::from_signal(border_col, |&c| c))
            .bg(Property::from_signal(box_bg, |&c| Background::from(c)))
            .child(
                text(label)
                    .text_size(px(11.0))
                    .font_weight(600)
                    .text_color(Property::from_signal(label_fg, |&c| c)),
            )
            .child(
                text(Property::from_signal(value, Clone::clone))
                    .text_size(px(12.5))
                    .text_color(Property::from_signal(value_fg, |&c| c)),
            )
    })
}

fn set_input_text(cx: &mut Context<'_>, state: Signal<TextInputState>, text: &str) -> Result<()> {
    if cx.read(state)?.text() == text {
        return Ok(());
    }
    cx.update_in_place(state, |s| {
        s.select_all();
        s.commit(text);
        s.move_caret(CaretMove::End);
    })
}

fn format_event_label(ev: ColorPickerEvent) -> SharedString {
    match ev {
        ColorPickerEvent::Preview(c) => {
            SharedString::from(format!("Preview {}", format_hex_color(c)))
        }
        ColorPickerEvent::Commit(c) => {
            SharedString::from(format!("Commit {}", format_hex_color(c)))
        }
    }
}

fn main() -> Result<()> {
    let options = WindowOptions::new("Solor ColorPicker Studio").size(px(1060.0), px(920.0));

    run_window(
        options,
        Ui::new(),
        component(|cx| {
            let runtime = WidgetThemeRuntime::new(cx, NeutralTheme::light());
            let dark_mode = cx.signal(false);

            let initial_primary = Rgba::new(0x3b, 0x82, 0xf6, 0xeb);
            let primary_state = ColorPickerState::new(cx, initial_primary);
            let popover_state = ColorPickerState::new(cx, rgb(0x10b981));
            let hex_input = cx.signal(TextInputState::new(
                format_hex_color(initial_primary).as_str(),
            ));
            let last_event = cx.signal(SharedString::from("Commit #3B82F6EB"));

            let root_bg = palette_color(runtime, |p| p.surface_sunken, cx);
            let sub_bg = palette_color(runtime, |p| p.surface_raised, cx);
            let heading_fg = palette_color(runtime, |p| p.foreground, cx);
            let muted_fg = palette_color(runtime, |p| p.foreground_secondary, cx);
            let border_col = palette_color(runtime, |p| p.border, cx);
            let checker_col = palette_color(runtime, |p| p.divider, cx);

            let hsva_sig = primary_state.hsva_signal();
            let rgba_sig = cx
                .derived(move |r| Ok(r.read(hsva_sig)?.to_rgba()))
                .expect("primary rgba");
            let hex_sig = cx
                .derived(move |r| Ok(format_hex_color(*r.read(rgba_sig)?)))
                .expect("hex readout");
            let rgb_sig = cx
                .derived(move |r| Ok(format_rgb_color(*r.read(rgba_sig)?)))
                .expect("rgb readout");
            let hsv_sig = cx
                .derived(move |r| Ok(format_hsv_color(*r.read(hsva_sig)?)))
                .expect("hsv readout");
            let hsl_sig = cx
                .derived(move |r| Ok(format_hsl_color(*r.read(hsva_sig)?)))
                .expect("hsl readout");

            let popover_rgba = cx
                .derived({
                    let s = popover_state.hsva_signal();
                    move |r| Ok(r.read(s)?.to_rgba())
                })
                .expect("popover rgba");
            let popover_hex = cx
                .derived(move |r| Ok(format_hex_color(*r.read(popover_rgba)?)))
                .expect("popover hex");

            let sync_picker_event = move |ev: ColorPickerEvent, cx: &mut Context<'_>| {
                cx.set(last_event, format_event_label(ev))?;
                let c = match ev {
                    ColorPickerEvent::Preview(c) | ColorPickerEvent::Commit(c) => c,
                };
                set_input_text(cx, hex_input, format_hex_color(c).as_str())
            };

            let swatch_rows = PRESET_PALETTE.chunks(12).map(move |chunk| {
                let row_items = chunk.iter().copied().map(move |hex| {
                    let c = rgb(hex);
                    let label = format_hex_color(c);
                    div()
                        .w(px(26.0))
                        .h(px(26.0))
                        .rounded(px(6.0))
                        .border(px(1.0))
                        .border_style(BorderStyle::Solid)
                        .border_color(Property::from_signal(border_col, |&col| col))
                        .bg(Background::from(c))
                        .cursor_pointer()
                        .on_pointer_down(move |event, cx| {
                            if !event.is_primary_action() {
                                return Ok(());
                            }
                            primary_state.set_value(cx, c)?;
                            set_input_text(cx, hex_input, label.as_str())?;
                            cx.set(last_event, SharedString::from(format!("Commit {label}")))
                        })
                        .into_element()
                });
                div()
                    .flex()
                    .flex_row()
                    .gap(px(8.0))
                    .children(row_items)
                    .into_element()
            });

            let body = div()
                .w_full()
                .flex()
                .flex_col()
                .items_stretch()
                .gap(px(16.0))
                .p(px(24.0))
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
                                    text("ColorPicker")
                                        .text_size(px(22.0))
                                        .font_weight(700)
                                        .text_color(Property::from_signal(heading_fg, |&c| c)),
                                )
                                .child(
                                    text("2D HSVA canvas, rainbow hue rail, checkerboard alpha slider, Hex input, and popover triggers.")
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
                .child(studio_card(
                    "Interactive Picker, Standalone AlphaSlider & Preset Palette",
                    runtime,
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .items_start()
                        .gap(px(24.0))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(12.0))
                                .child(
                                    ColorPicker::new(primary_state)
                                        .show_alpha(false)
                                        .on_event(sync_picker_event),
                                )
                                .child(
                                    div()
                                        .w(px(296.0))
                                        .flex()
                                        .flex_col()
                                        .gap(px(6.0))
                                        .child(
                                            text("Standalone AlphaSlider")
                                                .text_size(px(12.0))
                                                .font_weight(500)
                                                .text_color(Property::from_signal(muted_fg, |&c| c)),
                                        )
                                        .child(
                                            AlphaSlider::new(primary_state)
                                                .on_event(sync_picker_event),
                                        ),
                                )
                                .child(
                                    div()
                                        .self_start()
                                        .px(px(10.0))
                                        .py(px(6.0))
                                        .rounded(px(6.0))
                                        .border(px(1.0))
                                        .border_color(Property::from_signal(border_col, |&c| c))
                                        .bg(Property::from_signal(sub_bg, |&c| {
                                            Background::from(c)
                                        }))
                                        .child(
                                            text(Property::from_signal(last_event, Clone::clone))
                                                .whitespace_nowrap()
                                                .text_size(px(12.0))
                                                .text_color(Property::from_signal(
                                                    heading_fg,
                                                    |&c| c,
                                                )),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(300.0))
                                .flex()
                                .flex_col()
                                .gap(px(14.0))
                                .child(
                                    div()
                                        .w_full()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(14.0))
                                        .child(
                                            div()
                                                .w(px(64.0))
                                                .h(px(64.0))
                                                .rounded(px(10.0))
                                                .border(px(1.0))
                                                .border_style(BorderStyle::Solid)
                                                .border_color(Property::from_signal(
                                                    border_col,
                                                    |&c| c,
                                                ))
                                                .overflow_hidden()
                                                .bg(Property::from_signal(checker_col, |&c| {
                                                    let checker: Checkerboard = checkerboard(c, px(6.0))
                                                        .unwrap_or_else(|_| {
                                                            checkerboard(rgb(0x9ca3af), px(6.0))
                                                                .expect("checker")
                                                        });
                                                    Background::Fixed(Fill::from(checker))
                                                }))
                                                .child(div().w_full().h_full().bg(
                                                    Property::from_signal(rgba_sig, |&c| {
                                                        Background::from(c)
                                                    }),
                                                )),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .flex()
                                                .flex_col()
                                                .gap(px(6.0))
                                                .child(
                                                    text("Hex Color (#RRGGBB or #RRGGBBAA)")
                                                        .text_size(px(12.0))
                                                        .font_weight(500)
                                                        .text_color(Property::from_signal(
                                                            muted_fg,
                                                            |&c| c,
                                                        )),
                                                )
                                                .child(
                                                    TextInput::new(hex_input)
                                                        .full_width(true)
                                                        .placeholder("#3B82F6")
                                                        .on_change(move |val, cx| {
                                                            let cur = primary_state.value(cx)?;
                                                            if let Some(parsed) =
                                                                parse_hex_color(val, cur.alpha)
                                                                && parsed != cur
                                                            {
                                                                primary_state.set_value(cx, parsed)?;
                                                                cx.set(
                                                                    last_event,
                                                                    SharedString::from(format!(
                                                                        "Preview {}",
                                                                        format_hex_color(parsed)
                                                                    )),
                                                                )?;
                                                            }
                                                            Ok(())
                                                        })
                                                        .on_submit(move |val, cx| {
                                                            let cur = primary_state.value(cx)?;
                                                            if let Some(parsed) =
                                                                parse_hex_color(val, cur.alpha)
                                                            {
                                                                primary_state.set_value(cx, parsed)?;
                                                                let norm = format_hex_color(parsed);
                                                                set_input_text(
                                                                    cx,
                                                                    hex_input,
                                                                    norm.as_str(),
                                                                )?;
                                                                cx.set(
                                                                    last_event,
                                                                    SharedString::from(format!(
                                                                        "Commit {norm}"
                                                                    )),
                                                                )?;
                                                            }
                                                            Ok(())
                                                        }),
                                                ),
                                        ),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .flex()
                                        .flex_row()
                                        .flex_wrap()
                                        .items_stretch()
                                        .gap(px(8.0))
                                        .child(readout_chip("HEX", hex_sig, runtime))
                                        .child(readout_chip("RGB", rgb_sig, runtime))
                                        .child(readout_chip("HSV", hsv_sig, runtime))
                                        .child(readout_chip("HSL", hsl_sig, runtime)),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .min_w(px(0.0))
                                        .flex()
                                        .flex_col()
                                        .gap(px(8.0))
                                        .child(
                                            text("Preset Swatches")
                                                .text_size(px(12.0))
                                                .font_weight(500)
                                                .text_color(Property::from_signal(muted_fg, |&c| c)),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .gap(px(8.0))
                                                .children(swatch_rows),
                                        ),
                                ),
                        ),
                ))
                .child(studio_card(
                    "Horizontal Hue Variant & Popover Swatch Triggers (Sm / Md / Lg / Disabled)",
                    runtime,
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_start()
                        .gap(px(28.0))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(8.0))
                                .child(
                                    text("Compact Horizontal Hue + Alpha (Sm)")
                                        .text_size(px(12.0))
                                        .font_weight(500)
                                        .text_color(Property::from_signal(muted_fg, |&c| c)),
                                )
                                .child(
                                    ColorPicker::new(popover_state)
                                        .size(ControlSize::Sm)
                                        .horizontal_hue(true)
                                        .show_alpha(true),
                                ),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(300.0))
                                .flex()
                                .flex_col()
                                .gap(px(12.0))
                                .child(
                                    text("Click a Trigger to Pick Color in Popover")
                                        .text_size(px(12.0))
                                        .font_weight(500)
                                        .text_color(Property::from_signal(muted_fg, |&c| c)),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .flex_wrap()
                                        .items_center()
                                        .gap(px(12.0))
                                        .child(
                                            Popover::custom(
                                                move |trigger| {
                                                    ColorPickerTrigger::from_state(popover_state)
                                                        .size(ControlSize::Md)
                                                        .show_value(true)
                                                        .accessible_label("Accent Color Popover")
                                                        .active(Property::from_signal(
                                                            trigger.open(),
                                                            |&v| v,
                                                        ))
                                                        .on_press(move |cx| trigger.toggle(cx))
                                                },
                                                move |_| {
                                                    div()
                                                        .flex()
                                                        .flex_col()
                                                        .gap(px(10.0))
                                                        .child(ColorPicker::new(popover_state))
                                                        .child(
                                                            div()
                                                                .w_full()
                                                                .flex()
                                                                .flex_row()
                                                                .items_center()
                                                                .justify_between()
                                                                .gap(px(8.0))
                                                                .child(
                                                                    text("Current Hex")
                                                                        .text_size(px(12.0))
                                                                        .text_color(
                                                                            Property::from_signal(
                                                                                muted_fg,
                                                                                |&c| c,
                                                                            ),
                                                                        ),
                                                                )
                                                                .child(
                                                                    text(Property::from_signal(
                                                                        popover_hex,
                                                                        Clone::clone,
                                                                    ))
                                                                    .text_size(px(12.5))
                                                                    .font_weight(600)
                                                                    .text_color(
                                                                        Property::from_signal(
                                                                            heading_fg,
                                                                            |&c| c,
                                                                        ),
                                                                    ),
                                                                ),
                                                        )
                                                },
                                            )
                                            .placement(OverlayPlacement::Above)
                                            .alignment(OverlayAlignment::Start),
                                        )
                                        .child(
                                            ColorPickerTrigger::from_state(popover_state)
                                                .size(ControlSize::Sm)
                                                .show_value(false),
                                        )
                                        .child(
                                            ColorPickerTrigger::from_state(popover_state)
                                                .size(ControlSize::Lg)
                                                .show_value(true),
                                        )
                                        .child(
                                            ColorPickerTrigger::from_state(popover_state)
                                                .variant("plain")
                                                .show_value(true),
                                        )
                                        .child(
                                            ColorPickerTrigger::from_state(popover_state)
                                                .show_value(true)
                                                .disabled(true),
                                        ),
                                ),
                        ),
                ));

            provide_widget_theme(
                runtime,
                div()
                    .w_full()
                    .h_full()
                    .bg(Property::from_signal(root_bg, |&c| Background::from(c)))
                    .child(
                        ScrollArea::new(body)
                            .axis(ScrollAreaAxis::Vertical)
                            .w_full()
                            .h_full(),
                    ),
            )
        }),
    )
}
