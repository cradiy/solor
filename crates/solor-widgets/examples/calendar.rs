//! Studio showcase for [`Calendar`] and [`DatePicker`] across Single/Range modes,
//! sub-view drill-down, day annotations, date bounds, popover triggers, and dark mode.
use anyhow::Result;
use solor::{
    Rgba, SharedString, Styled, Ui, component, div, px, rgb,
    style::{Background, BorderStyle, Property},
    text,
};
use solor_neutral::NeutralTheme;
use solor_platform::{WindowOptions, run_window};
use solor_widgets::{
    Calendar, CalendarDate, CalendarDayLabel, CalendarSelection, CalendarSelectionMode,
    CalendarState, ControlSize, DatePicker, Segment, Segmented, Switch, ThemePalette, Weekday,
    WidgetThemeRuntime, YearMonth, provide_widget_theme,
};

fn palette_color(
    runtime: WidgetThemeRuntime,
    pick: fn(&ThemePalette) -> Rgba,
    cx: &mut solor::Context<'_>,
) -> solor::Signal<Rgba> {
    cx.derived(move |r| Ok(pick(&r.read(runtime.state_signal())?.theme.palette())))
        .expect("palette color signal")
}

fn format_selection(sel: CalendarSelection) -> SharedString {
    match sel {
        CalendarSelection::None => SharedString::from("None"),
        CalendarSelection::Single(d) => SharedString::from(format!("Single: {}", d.format_iso())),
        CalendarSelection::Range { start, end: None } => {
            SharedString::from(format!("Range start: {} (pick end)", start.format_iso()))
        }
        CalendarSelection::Range {
            start,
            end: Some(end),
        } => {
            let ordered = solor_widgets::DateRange::ordered(start, end);
            SharedString::from(format!(
                "Range: {} -> {}",
                ordered.start.format_iso(),
                ordered.end.format_iso()
            ))
        }
    }
}

fn main() -> Result<()> {
    let options =
        WindowOptions::new("Solor Calendar & DatePicker Studio").size(px(1020.0), px(790.0));
    let today = CalendarDate::from_ymd(2026, 6, 15).expect("valid demo date");

    run_window(
        options,
        Ui::new(),
        component(move |cx| {
            let runtime = WidgetThemeRuntime::new(cx, NeutralTheme::light());
            let dark_mode = cx.signal(false);

            let inline_mode = cx.signal(CalendarSelectionMode::Single);
            let inline_mode_key = cx
                .derived(move |r| {
                    Ok(SharedString::from(match *r.read(inline_mode)? {
                        CalendarSelectionMode::Single => "single",
                        CalendarSelectionMode::Range => "range",
                    }))
                })
                .expect("inline mode key");

            let inline_state = CalendarState::for_date(cx, today);
            inline_state
                .set_selection(cx, CalendarSelection::Single(today))
                .expect("seed inline selection");

            let single_picker_state = CalendarState::new(cx, YearMonth::from_date(today));
            let range_picker_state = CalendarState::new(cx, YearMonth::from_date(today));
            range_picker_state
                .set_selection(
                    cx,
                    CalendarSelection::Range {
                        start: CalendarDate::from_ymd(2026, 6, 10).unwrap(),
                        end: Some(CalendarDate::from_ymd(2026, 6, 18).unwrap()),
                    },
                )
                .expect("seed range picker selection");
            let subtle_picker_state = CalendarState::new(cx, YearMonth::from_date(today));
            let disabled_picker_state = CalendarState::new(cx, YearMonth::from_date(today));

            let inline_readout = {
                let sig = inline_state.selection_signal();
                cx.derived(move |r| Ok(format_selection(*r.read(sig)?)))
                    .expect("inline readout")
            };
            let single_readout = {
                let sig = single_picker_state.selection_signal();
                cx.derived(move |r| Ok(format_selection(*r.read(sig)?)))
                    .expect("single readout")
            };
            let range_readout = {
                let sig = range_picker_state.selection_signal();
                cx.derived(move |r| Ok(format_selection(*r.read(sig)?)))
                    .expect("range readout")
            };

            let root_bg = palette_color(runtime, |p| p.surface_sunken, cx);
            let card_bg = palette_color(runtime, |p| p.surface, cx);
            let well_bg = palette_color(runtime, |p| p.surface_raised, cx);
            let heading_fg = palette_color(runtime, |p| p.foreground, cx);
            let muted_fg = palette_color(runtime, |p| p.foreground_secondary, cx);
            let border_col = palette_color(runtime, |p| p.border, cx);

            let annotations = |d: CalendarDate| -> Option<CalendarDayLabel> {
                if d.day() == 1 || d.day() == 15 {
                    Some(CalendarDayLabel::new("Holiday").color(rgb(0xdc2626)))
                } else if matches!(d.weekday(), Weekday::Sat | Weekday::Sun) {
                    Some(CalendarDayLabel::new("Off"))
                } else {
                    None
                }
            };

            let inline_card = div()
                .flex_1()
                .min_w(px(360.0))
                .p(px(20.0))
                .rounded(px(12.0))
                .border(px(1.0))
                .border_style(BorderStyle::Solid)
                .border_color(Property::from_signal(border_col, |&c| c))
                .bg(Property::from_signal(card_bg, |&c| Background::from(c)))
                .flex()
                .flex_col()
                .gap(px(14.0))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.0))
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    text("Inline Calendar")
                                        .text_size(px(16.0))
                                        .font_weight(600)
                                        .text_color(Property::from_signal(heading_fg, |&c| c)),
                                )
                                .child(
                                    text("Month/year drill-down, range preview & day labels.")
                                        .text_size(px(12.0))
                                        .text_color(Property::from_signal(muted_fg, |&c| c)),
                                ),
                        )
                        .child(
                            div().flex_shrink(0.0).child(
                                Segmented::new(
                                    [
                                        Segment::new("single", "Single"),
                                        Segment::new("range", "Range"),
                                    ],
                                    inline_mode_key,
                                )
                                .size(ControlSize::Sm)
                                .on_change({
                                    let inline_state = inline_state.clone();
                                    move |key, cx| {
                                        let next = if key.as_str() == "range" {
                                            CalendarSelectionMode::Range
                                        } else {
                                            CalendarSelectionMode::Single
                                        };
                                        cx.set(inline_mode, next)?;
                                        inline_state.clear(cx)
                                    }
                                }),
                            ),
                        ),
                )
                .child(
                    div().w_full().flex().justify_center().child(
                        Calendar::new(inline_state.clone())
                            .selection_mode(inline_mode)
                            .today(today)
                            .day_label(annotations)
                            .show_today_button(true)
                            .show_clear_button(true),
                    ),
                )
                .child(
                    div()
                        .w_full()
                        .px(px(12.0))
                        .py(px(8.0))
                        .rounded(px(8.0))
                        .border(px(1.0))
                        .border_style(BorderStyle::Solid)
                        .border_color(Property::from_signal(border_col, |&c| c))
                        .bg(Property::from_signal(well_bg, |&c| Background::from(c)))
                        .child(
                            text(inline_readout)
                                .text_size(px(12.5))
                                .text_color(Property::from_signal(heading_fg, |&c| c)),
                        ),
                );

            let picker_card = div()
                .flex_1()
                .min_w(px(360.0))
                .p(px(20.0))
                .rounded(px(12.0))
                .border(px(1.0))
                .border_style(BorderStyle::Solid)
                .border_color(Property::from_signal(border_col, |&c| c))
                .bg(Property::from_signal(card_bg, |&c| Background::from(c)))
                .flex()
                .flex_col()
                .gap(px(16.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            text("Popover DatePicker")
                                .text_size(px(16.0))
                                .font_weight(600)
                                .text_color(Property::from_signal(heading_fg, |&c| c)),
                        )
                        .child(
                            text("Bounded single picker, pre-filled range picker, subtle variant, and disabled control.")
                                .text_size(px(12.0))
                                .text_color(Property::from_signal(muted_fg, |&c| c)),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(
                            text("Single Date (2026-06-05 .. 2026-06-25, clearable)")
                                .text_size(px(12.5))
                                .font_weight(500)
                                .text_color(Property::from_signal(heading_fg, |&c| c)),
                        )
                        .child(
                            DatePicker::new(single_picker_state.clone())
                                .today(today)
                                .min_date(CalendarDate::from_ymd(2026, 6, 5).unwrap())
                                .max_date(CalendarDate::from_ymd(2026, 6, 25).unwrap())
                                .placeholder("Pick a June 2026 date")
                                .clearable(true)
                                .close_on_select(true)
                                .show_today_button(true)
                                .show_clear_button(true),
                        )
                        .child(
                            text(single_readout)
                                .text_size(px(12.0))
                                .text_color(Property::from_signal(muted_fg, |&c| c)),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(
                            text("Range Picker (Outlined, day annotations)")
                                .text_size(px(12.5))
                                .font_weight(500)
                                .text_color(Property::from_signal(heading_fg, |&c| c)),
                        )
                        .child(
                            DatePicker::new(range_picker_state.clone())
                                .selection_mode(CalendarSelectionMode::Range)
                                .variant("outlined")
                                .today(today)
                                .day_label(annotations)
                                .placeholder("Select check-in and check-out")
                                .clearable(true)
                                .close_on_select(true)
                                .show_today_button(true)
                                .show_clear_button(true),
                        )
                        .child(
                            text(range_readout)
                                .text_size(px(12.0))
                                .text_color(Property::from_signal(muted_fg, |&c| c)),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(
                            text("Subtle Variant (Small)")
                                .text_size(px(12.5))
                                .font_weight(500)
                                .text_color(Property::from_signal(heading_fg, |&c| c)),
                        )
                        .child(
                            DatePicker::new(subtle_picker_state.clone())
                                .variant("subtle")
                                .size(ControlSize::Sm)
                                .today(today)
                                .placeholder("Compact subtle date picker")
                                .clearable(true),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(
                            text("Disabled State")
                                .text_size(px(12.5))
                                .font_weight(500)
                                .text_color(Property::from_signal(heading_fg, |&c| c)),
                        )
                        .child(
                            DatePicker::new(disabled_picker_state.clone())
                                .placeholder("Unavailable schedule")
                                .disabled(true),
                        ),
                );

            let body = div()
                .w_full()
                .h_full()
                .flex()
                .flex_col()
                .gap(px(18.0))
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
                                    text("Calendar & DatePicker")
                                        .text_size(px(22.0))
                                        .font_weight(700)
                                        .text_color(Property::from_signal(heading_fg, |&c| c)),
                                )
                                .child(
                                    text("Zero-dependency Gregorian calendar grid, Months/Years drill-down, range preview, and popover pickers.")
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
                        .flex_1()
                        .flex()
                        .flex_row()
                        .items_start()
                        .gap(px(18.0))
                        .child(inline_card)
                        .child(picker_card),
                );

            provide_widget_theme(runtime, body)
        }),
    )
}
