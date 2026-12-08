//! Interactive 12-month [`YearCalendar`] Studio showcasing 3-column / 4-column
//! full-year grids, cross-month range selection with hover preview, event dots, and dark mode.
use anyhow::Result;
use solor::{
    IntoElement, ListItems, Rgba, SharedString, Styled, Ui, component, div, px, rgb,
    style::{Background, BorderStyle, Property},
    text,
};
use solor_platform::{WindowOptions, run_window};
use solor_widgets::{
    CalendarDate, CalendarSelection, CalendarSelectionMode, CalendarState, ControlSize, DateRange,
    ResolveContext, ScrollArea, ScrollAreaAxis, ScrollbarVisibility, Segment, Segmented, Switch,
    ThemeRuntime, ThemeStore, Token, YearCalendar, YearMonth, default_theme, provide_theme,
};

fn token_color(
    runtime: ThemeRuntime,
    token: &'static str,
    cx: &mut solor::Context<'_>,
) -> solor::Signal<Rgba> {
    let val = Token::<Rgba>::new(token).into();
    cx.derived(move |r| {
        let state = r.read(runtime.state_signal())?;
        let ctx = ResolveContext::new(state.store.theme(), state.store.mode(), &state.style_set)?;
        Ok(ctx.resolve(&val)?)
    })
    .expect("token color signal")
}

fn format_selection(sel: CalendarSelection) -> SharedString {
    match sel {
        CalendarSelection::None => SharedString::from("Selection: None"),
        CalendarSelection::Single(d) => SharedString::from(format!("Single: {}", d.format_iso())),
        CalendarSelection::Range { start, end: None } => SharedString::from(format!(
            "Range start: {} (hover & click end)",
            start.format_iso()
        )),
        CalendarSelection::Range {
            start,
            end: Some(end),
        } => {
            let ordered = DateRange::ordered(start, end);
            SharedString::from(format!(
                "Range: {} -> {} ({} days)",
                ordered.start.format_iso(),
                ordered.end.format_iso(),
                ordered.end.days_since_epoch() - ordered.start.days_since_epoch() + 1
            ))
        }
    }
}

fn sample_dot(date: CalendarDate) -> Option<Rgba> {
    match (date.month(), date.day()) {
        (_, 15) => Some(rgb(0x2563eb)),
        (1 | 4 | 7 | 10, 5 | 22) => Some(rgb(0x16a34a)),
        (2 | 5 | 8 | 11, 8 | 19) => Some(rgb(0xd97706)),
        (3 | 6 | 9 | 12, 10..=12) => Some(rgb(0xdc2626)),
        _ => None,
    }
}

fn main() -> Result<()> {
    let options = WindowOptions::new("Solor YearCalendar Studio").size(px(1240.0), px(860.0));
    let today = CalendarDate::from_ymd(2026, 6, 15).expect("valid reference date");

    run_window(
        options,
        Ui::new(),
        component(move |cx| {
            let store = ThemeStore::new(default_theme(), "light").expect("theme");
            let runtime = ThemeRuntime::new(cx, store, "neutral").expect("runtime");
            let dark_mode = cx.signal(false);
            let cols_key = cx.signal(SharedString::from("3"));
            let mode_sig = cx.signal(CalendarSelectionMode::Range);
            let mode_key = cx
                .derived(move |r| {
                    Ok(SharedString::from(match *r.read(mode_sig)? {
                        CalendarSelectionMode::Single => "single",
                        CalendarSelectionMode::Range => "range",
                    }))
                })
                .expect("year mode key");

            let state = CalendarState::for_date(cx, today);
            state
                .set_selection(
                    cx,
                    CalendarSelection::Range {
                        start: CalendarDate::from_ymd(2026, 3, 18).unwrap(),
                        end: Some(CalendarDate::from_ymd(2026, 4, 4).unwrap()),
                    },
                )
                .expect("seed range");

            let clicked_month = cx.signal(None::<YearMonth>);
            let readout_text = {
                let sel_sig = state.selection_signal();
                cx.derived(move |r| {
                    let sel_str = format_selection(*r.read(sel_sig)?);
                    if let Some(ym) = *r.read(clicked_month)? {
                        Ok(SharedString::from(format!(
                            "{sel_str}   ·   Last clicked month: {:04}-{:02}",
                            ym.year, ym.month
                        )))
                    } else {
                        Ok(sel_str)
                    }
                })
                .expect("year readout")
            };

            let cols_items = cx
                .derived(move |r| Ok(vec![r.read(cols_key)?.clone()]))
                .expect("cols key list");

            let root_bg = token_color(runtime, "muted_surface", cx);
            let card_bg = token_color(runtime, "surface", cx);
            let heading_fg = token_color(runtime, "foreground", cx);
            let muted_fg = token_color(runtime, "foreground_secondary", cx);
            let border_col = token_color(runtime, "edge", cx);

            let calendar_host = div().w_full().flex_1().min_h(px(0.0)).keyed_children(
                ListItems::from(cols_items),
                {
                    let state = state.clone();
                    move |k: SharedString| {
                        let cols = if k.as_str() == "4" { 4 } else { 3 };
                        let cal = YearCalendar::new(state.clone())
                            .columns(cols)
                            .selection_mode(mode_sig)
                            .today(today)
                            .day_dot(sample_dot)
                            .on_month_click(move |ym, cx| cx.set(clicked_month, Some(ym)));
                        ScrollArea::new(cal)
                            .axis(ScrollAreaAxis::Vertical)
                            .visibility(ScrollbarVisibility::Always)
                            .w_full()
                            .h_full()
                            .into_element()
                    }
                },
            );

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
                        .gap(px(16.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.0))
                                .flex()
                                .flex_col()
                                .gap(px(4.0))
                                .child(
                                    text("YearCalendar (12-Month Grid)")
                                        .text_size(px(22.0))
                                        .font_weight(700)
                                        .text_color(Property::from_signal(heading_fg, |&c| c)),
                                )
                                .child(
                                    text("504 reactive day cells with summary event dots, cross-month range preview, and instant fine-grained updates.")
                                        .text_size(px(13.0))
                                        .text_color(Property::from_signal(muted_fg, |&c| c)),
                                ),
                        )
                        .child(
                            div()
                                .flex_shrink(0.0)
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(14.0))
                                .child(
                                    Segmented::new(
                                        [
                                            Segment::new("3", "3 cols"),
                                            Segment::new("4", "4 cols"),
                                        ],
                                        cols_key,
                                    )
                                    .size(ControlSize::Sm)
                                    .on_change(move |key, cx| cx.set(cols_key, key)),
                                )
                                .child(
                                    Segmented::new(
                                        [
                                            Segment::new("single", "Single"),
                                            Segment::new("range", "Range"),
                                        ],
                                        mode_key,
                                    )
                                    .size(ControlSize::Sm)
                                    .on_change({
                                        let state = state.clone();
                                        move |key, cx| {
                                            let next = if key.as_str() == "single" {
                                                CalendarSelectionMode::Single
                                            } else {
                                                CalendarSelectionMode::Range
                                            };
                                            cx.set(mode_sig, next)?;
                                            state.clear(cx)
                                        }
                                    }),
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
                                                .text_color(Property::from_signal(
                                                    muted_fg,
                                                    |&c| c,
                                                )),
                                        )
                                        .child(Switch::new(dark_mode).on_change(
                                            move |dark, cx| {
                                                cx.set(dark_mode, dark)?;
                                                runtime.set_mode(
                                                    cx,
                                                    if dark { "dark" } else { "light" },
                                                )?;
                                                Ok(())
                                            },
                                        )),
                                ),
                        ),
                )
                .child(calendar_host)
                .child(
                    div()
                        .w_full()
                        .px(px(14.0))
                        .py(px(10.0))
                        .rounded(px(10.0))
                        .border(px(1.0))
                        .border_style(BorderStyle::Solid)
                        .border_color(Property::from_signal(border_col, |&c| c))
                        .bg(Property::from_signal(card_bg, |&c| Background::from(c)))
                        .child(
                            text(readout_text)
                                .text_size(px(13.0))
                                .text_color(Property::from_signal(heading_fg, |&c| c)),
                        ),
                );

            provide_theme(runtime, body)
        }),
    )
}
